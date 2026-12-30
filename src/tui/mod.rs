//! `shittd` with no command: tasks as a list by day, or on a board.
//!
//! It does nothing the commands can't. Each change is saved at once, and then the tasks are read
//! again.

mod board;
mod field;
mod form;
mod keys;
mod list;
mod ui;

#[cfg(test)]
mod tests;

use anyhow::Result;
use jiff::{civil::Date, ToSpan};
use ratatui::{
    crossterm::{
        event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
        execute,
        terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
    },
    DefaultTerminal,
};

use self::form::Form;
use crate::{
    config::Config,
    dates::{day_name, today},
    store::{Problem, Store},
    sync::{sync, Synced},
    task::{Changes, Task},
    workload::overbooked,
};

pub fn run(config: Config, store: Store) -> Result<()> {
    let mut app = App::new(config, store)?;
    ratatui::run(|terminal| app.run(terminal))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    List,
    Board,
}

impl View {
    fn next(self) -> View {
        match self {
            View::List => View::Board,
            View::Board => View::List,
        }
    }

    fn name(self) -> &'static str {
        match self {
            View::List => "list",
            View::Board => "board",
        }
    }
}

/// Where a task goes in the list, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Overdue,
    Day(Date),
    NoDate,
    /// Finished, and due before today
    Past,
}

impl Group {
    fn of(task: &Task, today: Date) -> Group {
        match task.due_date {
            None => Group::NoDate,
            Some(day) if day >= today => Group::Day(day),
            Some(_) if task.complete => Group::Past,
            Some(_) => Group::Overdue,
        }
    }
}

/// What has the keyboard, besides the view itself.
enum Modal {
    /// Adding or editing a task.
    Form(Box<Form>),
    /// Something too long for the footer, and how far it's scrolled.
    Notice { text: String, top: usize },
    /// The list of keys. Any key closes it.
    Help,
}

struct Message {
    text: String,
    warn: bool,
}

struct App {
    config: Config,
    store: Store,
    today: Date,
    /// Every task, whether or not it's on show
    tasks: Vec<Task>,
    problems: Vec<Problem>,
    view: View,
    /// Only show this project
    project: Option<String>,
    show_finished: bool,
    /// The ID of the selected task. Always one that's on show, if any are.
    selected: Option<String>,
    /// The first line of the list on screen. Set by drawing.
    top: usize,
    board: board::Scroll,
    modal: Option<Modal>,
    message: Option<Message>,
    /// Syncing needs the terminal, so the run loop does it.
    sync: bool,
    quit: bool,
}

/// `today`, `tomorrow` or `Mon, Jan 4`.
fn when(day: Date, today: Date) -> String {
    if day == today {
        "today".to_string()
    } else if day == today + 1.day() {
        "tomorrow".to_string()
    } else {
        day_name(day, today)
    }
}

impl App {
    fn new(config: Config, store: Store) -> Result<App> {
        let loaded = store.load()?;
        let mut app = App {
            config,
            store,
            today: today(),
            tasks: loaded.tasks,
            problems: loaded.problems,
            view: View::List,
            project: None,
            show_finished: true,
            selected: None,
            top: 0,
            board: board::Scroll::default(),
            modal: None,
            message: None,
            sync: false,
            quit: false,
        };
        app.select_near(0);
        if let Some(problem) = app.problems.first() {
            app.warn(problem.to_string());
        }
        Ok(app)
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<()> {
        while !self.quit {
            terminal.draw(|frame| ui::draw(frame, self))?;
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press {
                    self.handle_key(key);
                }
            }
            if std::mem::take(&mut self.sync) {
                let (synced, restored) = with_terminal_released(terminal, || {
                    println!("Syncing...");
                    sync(&self.config)
                });
                self.synced(synced);
                restored?;
            }
        }
        Ok(())
    }

    fn info(&mut self, text: impl Into<String>) {
        self.message = Some(Message {
            text: text.into(),
            warn: false,
        });
    }

    /// Warns in the footer, or in a dialog if it's more than a line.
    fn warn(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text.trim().contains('\n') {
            self.modal = Some(Modal::Notice { text, top: 0 });
        } else {
            self.message = Some(Message { text, warn: true });
        }
    }

    /// The tasks on show, in the order of the list.
    fn visible(&self) -> Vec<Task> {
        let mut visible: Vec<Task> = self
            .tasks
            .iter()
            .filter(|task| self.show_finished || !task.complete)
            .filter(|task| self.project.is_none() || task.project == self.project)
            .cloned()
            .collect();
        // Stable, so finished tasks stay after the others in each group
        visible.sort_by_key(|task| Group::of(task, self.today));
        visible
    }

    fn selected_task(&self) -> Option<&Task> {
        let id = self.selected.as_ref()?;
        self.tasks.iter().find(|task| task.id == *id)
    }

    /// Where the selection is in `visible`.
    fn position(&self, visible: &[Task]) -> Option<usize> {
        let id = self.selected.as_ref()?;
        visible.iter().position(|task| task.id == *id)
    }

    /// Selects the task in this place, or the last one.
    fn select_near(&mut self, place: usize) {
        let visible = self.visible();
        let last = visible.len().saturating_sub(1);
        self.selected = visible.get(place.min(last)).map(|task| task.id.clone());
    }

    /// Does something that may change what's on show, and keeps the selection if it can. If not,
    /// it goes to whatever took its place.
    fn keeping_selection<T>(&mut self, change: impl FnOnce(&mut App) -> T) -> T {
        let place = self.position(&self.visible()).unwrap_or(0);
        let result = change(self);
        if self.position(&self.visible()).is_none() {
            self.select_near(place);
        }
        result
    }

    /// Reads the tasks again.
    fn reload(&mut self) -> Result<()> {
        let loaded = self.store.load()?;
        self.keeping_selection(|app| {
            app.today = today();
            app.tasks = loaded.tasks;
            app.problems = loaded.problems;
            let project = app.project.take();
            app.project = project.filter(|p| app.projects().contains(p));
        });
        Ok(())
    }

    fn projects(&self) -> Vec<String> {
        let mut projects: Vec<String> = self
            .tasks
            .iter()
            .filter(|task| self.show_finished || !task.complete)
            .filter_map(|task| task.project.clone())
            .collect();
        projects.sort();
        projects.dedup();
        projects
    }

    /// After a change was saved: reads the tasks again, and says what happened. If tasks were
    /// `moved` to a day that's now overbooked, it says that too.
    fn saved(&mut self, said: String, moved: &[Task]) {
        if let Err(e) = self.reload() {
            return self.warn(format!("{e:#}"));
        }
        let limit = self.config.task_load_warning;
        match overbooked(&self.tasks, moved, limit).first() {
            Some(day) => self.warn(format!("{said} {day}")),
            None => self.info(said),
        }
    }

    /// Changes the selected task, unless it's no longer as it is on the screen.
    fn change(&mut self, mut change: impl FnMut(&mut Task), say: impl FnOnce(&Task) -> String) {
        let Some(shown) = self.selected_task().cloned() else {
            return;
        };
        let mut stale = false;
        let changed = self.store.change(std::slice::from_ref(&shown.id), |task| {
            stale = *task != shown;
            if !stale {
                change(task);
            }
        });
        match changed {
            Ok(_) if stale => match self.reload() {
                Ok(()) => self.warn(format!(
                    "{}: it was changed somewhere else, so look again first.",
                    shown.name
                )),
                Err(e) => self.warn(format!("{e:#}")),
            },
            Ok(changed) => self.saved(say(&changed[0]), &changed),
            Err(e) => {
                // It may have been changed or removed somewhere else
                let reloaded = self.reload();
                self.warn(format!("{:#}", reloaded.err().unwrap_or(e)));
            }
        }
    }

    fn move_to(&mut self, day: Date) {
        let today = self.today;
        self.change(
            |task| task.update(&Changes::due(day)),
            |task| format!("{}: due {}.", task.name, when(day, today)),
        );
    }

    /// Moves the selected task a day earlier or later, but never into the past.
    fn shift(&mut self, days: i32) {
        let Some(task) = self.selected_task() else {
            return;
        };
        let Some(due) = task.due_date else {
            return self.info("It has no date yet. t, T or e gives it one.");
        };
        if days < 0 && due <= self.today {
            return self.info("It can't go any earlier than today.");
        }
        if let Ok(day) = due.max(self.today).checked_add(days.days()) {
            self.move_to(day);
        }
    }

    fn toggle_finished(&mut self) {
        let Some(finished) = self.selected_task().map(|task| task.complete) else {
            return;
        };
        if finished {
            self.change(Task::reopen, |task| format!("{}: reopened.", task.name));
        } else {
            self.change(Task::finish, |task| format!("{}: finished.", task.name));
        }
    }

    fn next_project(&mut self) {
        let projects = self.projects();
        if projects.is_empty() {
            return self.info("No tasks have a project yet.");
        }
        self.keeping_selection(|app| {
            app.project = match &app.project {
                None => projects.first().cloned(),
                Some(current) => projects.iter().find(|p| *p > current).cloned(),
            };
        });
    }

    fn synced(&mut self, result: Result<Synced>) {
        let reloaded = self.reload();
        match (result, reloaded) {
            (Ok(synced), Ok(())) => self.info(format!("{synced}.")),
            (Err(e), _) | (_, Err(e)) => self.warn(format!("{e:#}")),
        }
    }

    fn handle_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        match self.modal {
            Some(Modal::Form(_)) => return self.handle_form_key(key),
            Some(Modal::Notice { ref mut top, .. }) => {
                match key.code {
                    // Drawing stops it at the end
                    KeyCode::Down | KeyCode::Char('j') => *top += 1,
                    KeyCode::Up | KeyCode::Char('k') => *top = top.saturating_sub(1),
                    _ => self.modal = None,
                }
                return;
            }
            Some(Modal::Help) => {
                self.modal = None;
                return;
            }
            None => {}
        }
        self.message = None;
        if !ctrl {
            self.handle_view_key(key.code);
        }
    }

    fn handle_view_key(&mut self, key: KeyCode) {
        // It may have been left open overnight
        if self.today != today() {
            self.keeping_selection(|app| app.today = today());
        }
        if self.view == View::Board && self.move_on_board(key) {
            return;
        }
        let visible = self.visible();
        let place = self.position(&visible).unwrap_or(0);
        match key {
            KeyCode::Down | KeyCode::Char('j') => self.select_near(place + 1),
            KeyCode::Up | KeyCode::Char('k') => self.select_near(place.saturating_sub(1)),
            KeyCode::Home | KeyCode::Char('g') => self.select_near(0),
            KeyCode::End | KeyCode::Char('G') => self.select_near(usize::MAX),
            KeyCode::Char('v') => self.view = self.view.next(),
            KeyCode::Char(' ') => self.toggle_finished(),
            KeyCode::Char('a') => self.start_adding(),
            KeyCode::Char('e') => self.start_editing(),
            KeyCode::Char('t') => self.move_to(self.today),
            KeyCode::Char('T') => self.move_to(self.today + 1.day()),
            KeyCode::Char('H') => self.shift(-1),
            KeyCode::Char('L') => self.shift(1),
            KeyCode::Char('f') => self.next_project(),
            KeyCode::Char('D') => {
                self.keeping_selection(|app| app.show_finished = !app.show_finished);
                self.info(if self.show_finished {
                    "Showing finished tasks."
                } else {
                    "Hiding finished tasks."
                });
            }
            KeyCode::Char('S') => self.sync = true,
            KeyCode::Char('r') => match self.reload() {
                Ok(()) => self.info("Reloaded."),
                Err(e) => self.warn(format!("{e:#}")),
            },
            KeyCode::Char('?') => self.modal = Some(Modal::Help),
            KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
            _ => {}
        }
    }
}

/// Gives the terminal back while `work` runs, in case it asks for something such as a password.
/// Returns what `work` did, and whether the terminal could be taken again.
fn with_terminal_released<T>(
    terminal: &mut DefaultTerminal,
    work: impl FnOnce() -> T,
) -> (T, Result<()>) {
    let _ = disable_raw_mode();
    let _ = execute!(std::io::stdout(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    let done = work();
    let mut restore = || -> Result<()> {
        enable_raw_mode()?;
        execute!(std::io::stdout(), EnterAlternateScreen)?;
        terminal.clear()?;
        Ok(())
    };
    (done, restore())
}
