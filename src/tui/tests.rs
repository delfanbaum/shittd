//! Drives the TUI with key presses against a temporary folder, and draws it to a test backend.

use std::{fs, num::NonZeroUsize};

use ratatui::{backend::TestBackend, Terminal};
use tempfile::TempDir;

use super::*;

struct Fixture {
    tmp: TempDir,
    limit: Option<NonZeroUsize>,
}

impl Fixture {
    fn new() -> Fixture {
        Fixture {
            tmp: tempfile::tempdir().unwrap(),
            limit: None,
        }
    }

    fn config(&self) -> Config {
        Config {
            tasks_dir: self.tmp.path().join("tasks"),
            preserve_history: false,
            task_load_warning: self.limit,
            sync: None,
        }
    }

    /// The tasks, as something else would change them.
    fn store(&self) -> Store {
        Store::at(&self.config())
    }

    /// Adds a task due this many days from today.
    fn add(&self, name: &str, project: Option<&str>, days: Option<i32>) -> String {
        let due = days.map(|n| today() + n.days());
        let project = project.map(String::from);
        let added = self.store().add(&[name.to_string()], project, due);
        added.unwrap()[0].id.clone()
    }

    fn app(&self) -> App {
        App::new(self.config(), self.store()).unwrap()
    }

    fn task(&self, id: &str) -> Task {
        let tasks = self.store().load().unwrap().tasks;
        tasks.into_iter().find(|task| task.id == id).unwrap()
    }

    fn due(&self, id: &str) -> Option<i32> {
        let due = self.task(id).due_date?;
        Some((due - today()).get_days())
    }
}

fn press(app: &mut App, code: KeyCode) {
    app.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

fn keys(app: &mut App, text: &str) {
    for c in text.chars() {
        press(app, KeyCode::Char(c));
    }
}

fn clear(app: &mut App) {
    app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
}

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| ui::draw(frame, app)).unwrap();
    let buffer = terminal.backend().buffer();
    buffer
        .content()
        .chunks(width as usize)
        .map(|row| {
            let line: String = row.iter().map(|cell| cell.symbol()).collect();
            format!("{}\n", line.trim_end())
        })
        .collect()
}

fn message(app: &App) -> &str {
    app.message.as_ref().map_or("", |m| m.text.as_str())
}

/// Checks that these appear in this order.
fn in_order(shown: &str, texts: &[&str]) {
    let mut from = 0;
    for text in texts {
        let at = shown[from..].find(text);
        from += at.unwrap_or_else(|| panic!("no `{text}` in its place in\n{shown}"));
    }
}

#[test]
fn the_list_is_grouped_by_day() {
    let f = Fixture::new();
    f.add("someday", None, None);
    f.add("in ten", Some("winter-break"), Some(10));
    f.add("now", None, Some(0));
    f.add("late", None, Some(-3));
    let old = f.add("old", None, Some(-5));
    f.store().change(&[old], Task::finish).unwrap();
    let mut app = f.app();
    let shown = screen(&mut app, 80, 30);
    in_order(
        &shown,
        &[
            "4 to do  ·  2 due by today  ·  all projects",
            "Overdue",
            "> [ ] late",
            "Today ·",
            "  [ ] now",
            &day_name(today() + 10.days(), today()),
            "in ten",
            "winter-break",
            "No date",
            "someday",
            "Finished earlier",
            "[x] old",
        ],
    );
}

#[test]
fn space_finishes_and_reopens() {
    let f = Fixture::new();
    let a = f.add("a", None, Some(0));
    f.add("b", None, Some(0));
    let mut app = f.app();
    keys(&mut app, " ");
    assert!(f.task(&a).complete);
    assert_eq!(app.selected.as_ref(), Some(&a));
    assert_eq!(message(&app), "a: finished.");
    keys(&mut app, " ");
    assert!(!f.task(&a).complete);

    // Once they're hidden, finishing one moves on to the next
    keys(&mut app, "Dg ");
    assert!(f.task(&a).complete);
    assert_eq!(app.selected_task().unwrap().name, "b");
    assert!(!screen(&mut app, 80, 20).contains("[ ] a"));
    keys(&mut app, " ");
    assert_eq!(app.selected, None);
    assert!(screen(&mut app, 80, 20).contains("D shows finished"));
    keys(&mut app, "D");
    assert!(app.selected.is_some());
}

#[test]
fn adding_fills_in_the_selected_day() {
    let f = Fixture::new();
    f.add("a", None, Some(5));
    let mut app = f.app();
    keys(&mut app, "aquit smoking");
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "health");
    assert!(screen(&mut app, 80, 20).contains("New task"));
    press(&mut app, KeyCode::Enter);
    assert!(app.modal.is_none());
    let added = app.selected_task().unwrap();
    assert_eq!(added.name, "quit smoking");
    assert_eq!(added.project.as_deref(), Some("health"));
    assert_eq!(f.due(&added.id), Some(5));
}

#[test]
fn a_form_that_cannot_be_saved_stays_open() {
    let f = Fixture::new();
    let mut app = f.app();
    assert!(screen(&mut app, 80, 20).contains("Nothing to do."));
    keys(&mut app, "a");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 80, 20).contains("a task needs a name"));
    keys(&mut app, "a");
    press(&mut app, KeyCode::BackTab);
    keys(&mut app, "whenever");
    press(&mut app, KeyCode::Enter);
    assert!(screen(&mut app, 80, 20).contains("isn't a date"));
    assert!(f.store().load().unwrap().tasks.is_empty());
    clear(&mut app);
    keys(&mut app, "tomorrow");
    press(&mut app, KeyCode::Enter);
    let id = app.selected.clone().unwrap();
    assert_eq!(f.due(&id), Some(1));

    keys(&mut app, "azzz");
    press(&mut app, KeyCode::Esc);
    assert_eq!(f.store().load().unwrap().tasks.len(), 1);
}

#[test]
fn editing_saves_only_what_was_changed() {
    let f = Fixture::new();
    let id = f.add("a", Some("p"), Some(3));
    let mut app = f.app();
    keys(&mut app, "e");
    clear(&mut app);
    keys(&mut app, "b");
    // Meanwhile, somewhere else
    let later = Changes::due(today() + 9.days());
    f.store()
        .change(std::slice::from_ref(&id), |task| task.update(&later))
        .unwrap();
    press(&mut app, KeyCode::Enter);
    let task = f.task(&id);
    assert_eq!((task.name.as_str(), f.due(&id)), ("b", Some(9)));

    // Emptying the others removes them
    keys(&mut app, "e");
    press(&mut app, KeyCode::Tab);
    clear(&mut app);
    press(&mut app, KeyCode::Tab);
    clear(&mut app);
    press(&mut app, KeyCode::Enter);
    let task = f.task(&id);
    assert_eq!((task.project, task.due_date), (None, None));
    assert_eq!(task.name, "b");
}

#[test]
fn moving_between_days() {
    let f = Fixture::new();
    let id = f.add("a", None, None);
    let mut app = f.app();
    keys(&mut app, "L");
    assert!(message(&app).contains("no date yet"));
    keys(&mut app, "T");
    assert_eq!(f.due(&id), Some(1));
    keys(&mut app, "LL");
    assert_eq!(f.due(&id), Some(3));
    // Into Later, and on
    keys(&mut app, "vLL");
    assert_eq!(f.due(&id), Some(5));
    keys(&mut app, "tH");
    assert_eq!(f.due(&id), Some(0));
    assert!(message(&app).contains("any earlier"));

    let late = f.add("late", None, Some(-4));
    keys(&mut app, "r");
    app.selected = Some(late.clone());
    keys(&mut app, "H");
    assert_eq!(f.due(&late), Some(-4));
    keys(&mut app, "L");
    assert_eq!(f.due(&late), Some(1));
}

#[test]
fn overbooked_days_stand_out() {
    let mut f = Fixture::new();
    f.limit = NonZeroUsize::new(1);
    f.add("a", None, Some(1));
    f.add("b", None, Some(2));
    let mut app = f.app();
    assert!(!screen(&mut app, 80, 20).contains("limit"));
    keys(&mut app, "GH");
    let said = "is overbooked: 2 tasks (your limit is 1)";
    assert!(message(&app).contains(said), "{}", message(&app));
    assert!(screen(&mut app, 80, 20).contains("2 tasks, limit 1"));
    keys(&mut app, "v");
    assert!(screen(&mut app, 80, 20).contains("Tomorrow 2 of 1"));

    // Even if everything that counts today is overdue
    f.add("c", None, Some(-1));
    f.add("d", None, Some(-1));
    keys(&mut app, "rv");
    in_order(&screen(&mut app, 80, 20), &["Overdue", "2 tasks, limit 1"]);
}

#[test]
fn the_board_has_a_column_for_each_day() {
    let f = Fixture::new();
    let late = f.add("late", None, Some(-1));
    let now = f.add("now", Some("p"), Some(0));
    let next = f.add("next", None, Some(1));
    let far = f.add("far", None, Some(30));
    let none = f.add("none", None, None);
    let mut app = f.app();
    keys(&mut app, "v");
    let shown = screen(&mut app, 130, 24);
    in_order(&shown, &["Today 2", "Tomorrow 1", "Later 1", "No date 1"]);
    assert!(!shown.contains('›'), "{shown}");

    assert_eq!(app.selected.as_ref(), Some(&late));
    let mut at = |key: char| {
        keys(&mut app, &key.to_string());
        screen(&mut app, 80, 24);
        app.selected.clone().unwrap()
    };
    assert_eq!(at('j'), now);
    // Skips the empty columns
    assert_eq!(
        [at('l'), at('l'), at('l'), at('l')],
        [&next, &far, &none, &none].map(String::clone)
    );
    assert_eq!(at('h'), far);
    let shown = screen(&mut app, 80, 24);
    assert!(shown.contains("‹ "), "{shown}");
}

#[test]
fn long_columns_and_lists_scroll_to_the_selection() {
    let f = Fixture::new();
    for i in 0..40 {
        f.add(&format!("task {i:02}"), None, Some(0));
    }
    let mut app = f.app();
    for _ in 0..2 {
        assert!(screen(&mut app, 80, 24).contains("task 00"));
        press(&mut app, KeyCode::End);
        let shown = screen(&mut app, 80, 24);
        assert!(shown.contains("task 39") && !shown.contains("task 00"));
        press(&mut app, KeyCode::Home);
        keys(&mut app, "v");
    }
}

#[test]
fn projects_can_be_shown_one_at_a_time() {
    let f = Fixture::new();
    f.add("a", Some("x"), None);
    let b = f.add("b", Some("y"), None);
    f.add("c", None, None);
    let mut app = f.app();
    keys(&mut app, "f");
    assert_eq!(app.visible().len(), 1);
    keys(&mut app, "f");
    assert_eq!(app.selected.as_ref(), Some(&b));
    // Adding starts in the same project, and a task in another is still shown
    keys(&mut app, "ad");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.selected_task().unwrap().project.as_deref(), Some("y"));
    keys(&mut app, "e");
    press(&mut app, KeyCode::Tab);
    keys(&mut app, "z");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.project, None);
    assert_eq!(app.selected_task().unwrap().project.as_deref(), Some("yz"));
    keys(&mut app, "ffff");
    assert_eq!(app.project, None);
}

#[test]
fn a_task_removed_elsewhere_is_explained() {
    let f = Fixture::new();
    let a = f.add("a", None, Some(0));
    f.add("b", None, Some(0));
    let mut app = f.app();
    let ids = [a];
    f.store().change(&ids, Task::finish).unwrap();
    f.store().clean().unwrap();
    keys(&mut app, " ");
    assert!(message(&app).contains("no task"), "{}", message(&app));
    assert_eq!(app.selected_task().unwrap().name, "b");
}

#[test]
fn unreadable_files_are_mentioned() {
    let f = Fixture::new();
    f.add("a", None, None);
    fs::write(f.config().tasks_dir.join("bad.toml"), "nope").unwrap();
    let mut app = f.app();
    let shown = screen(&mut app, 100, 20);
    assert!(shown.contains("1 unreadable"), "{shown}");
    assert!(message(&app).contains("bad.toml"));
}

#[test]
fn sync_reports_how_it_went() {
    let f = Fixture::new();
    f.add("a", None, None);
    let mut app = f.app();
    keys(&mut app, "S");
    assert!(app.sync);
    f.add("from elsewhere", None, None);
    let synced = Synced {
        received: 1,
        ..Synced::default()
    };
    app.synced(Ok(synced));
    assert_eq!(message(&app), "Synced: 1 in, 0 out.");
    assert_eq!(app.visible().len(), 2);
    app.synced(Err(anyhow::anyhow!("git push failed:\nno network")));
    let shown = screen(&mut app, 80, 20);
    in_order(&shown, &["problem", "git push failed:", "no network"]);
    keys(&mut app, "q");
    assert!(app.modal.is_none() && !app.quit);
    keys(&mut app, "q");
    assert!(app.quit);
}

#[test]
fn a_change_made_elsewhere_is_not_overwritten() {
    let f = Fixture::new();
    let id = f.add("a", None, Some(1));
    let mut app = f.app();
    for key in ["L", "t"] {
        f.store()
            .change(std::slice::from_ref(&id), |task| {
                task.due_date = Some(task.due_date.unwrap() + 30.days());
            })
            .unwrap();
        let due = f.due(&id);
        keys(&mut app, key);
        assert!(message(&app).contains("somewhere else"));
        assert_eq!(f.due(&id), due);
    }
    // Now it's as shown
    keys(&mut app, "L");
    assert_eq!(f.due(&id), Some(62));
}

#[test]
fn long_problems_scroll() {
    let f = Fixture::new();
    let mut app = f.app();
    let lines: Vec<String> = (0..40).map(|i| format!("line {i:02}")).collect();
    app.warn(lines.join("\n"));
    let shown = screen(&mut app, 80, 20);
    assert!(
        shown.contains("line 00") && shown.contains("more below"),
        "{shown}"
    );
    keys(&mut app, &"j".repeat(60));
    assert!(screen(&mut app, 80, 20).contains("line 39"));
    keys(&mut app, "k");
    assert!(!screen(&mut app, 80, 20).contains("line 39"));
    keys(&mut app, "x");
    assert!(app.modal.is_none());
}

#[test]
fn fits_any_terminal() {
    let f = Fixture::new();
    let long = "é".repeat(60) + " ☕ 日本語 and quite a few more words after that";
    f.add(&long, Some("a-really-long-project-name-日本語"), Some(-1));
    f.add("two\nlines\tand a tab", None, Some(0));
    f.add("short", Some("p"), None);
    let mut app = f.app();
    for start in ["", "v", "?", "xe", "\u{1b}v"] {
        for c in start.chars() {
            match c {
                '\u{1b}' => press(&mut app, KeyCode::Esc),
                c => keys(&mut app, &c.to_string()),
            }
        }
        for width in [1, 2, 5, 10, 20, 37, 80, 200] {
            for height in [1, 2, 4, 9, 24, 60] {
                screen(&mut app, width, height);
            }
        }
    }
    let shown = screen(&mut app, 60, 30);
    assert!(shown.contains("after that"), "{shown}");
}
