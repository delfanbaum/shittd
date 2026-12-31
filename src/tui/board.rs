//! The board: a column for each of the next few days, then later, then no date.

use jiff::{civil::Date, ToSpan};
use ratatui::{
    crossterm::event::KeyCode,
    layout::Rect,
    style::{Color, Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Padding, Paragraph},
    Frame,
};

use super::{
    ui::{clip, ends, project_color},
    App, Group,
};
use crate::{dates::day_name, task::Task, workload::overbooked};

/// Today and the three days after it, the same as `shittd soon`.
const DAYS: i32 = 4;
const LATER: usize = DAYS as usize;
const NO_DATE: usize = LATER + 1;
const COLUMNS: usize = NO_DATE + 1;
/// Four columns fit in 80, margins included.
const MIN_WIDTH: u16 = 17;
const MAX_WIDTH: u16 = 40;
/// The height of a card, borders included: two lines of name, and one for the project and date.
const CARD: u16 = 5;
/// The column's name and the line under it.
const HEADER: u16 = 2;
const GAP: u16 = 2;

/// How far the board is scrolled. Set by drawing.
#[derive(Default)]
pub(super) struct Scroll {
    /// The first column on screen.
    left: usize,
    /// The first card on screen in each column.
    tops: [usize; COLUMNS],
}

type Columns = [Vec<Task>; COLUMNS];

fn column_of(task: &Task, today: Date) -> usize {
    match task.due_date {
        None => NO_DATE,
        Some(day) => (0..DAYS)
            .position(|n| day <= today + n.days())
            .unwrap_or(LATER),
    }
}

fn columns(visible: Vec<Task>, today: Date) -> Columns {
    let mut columns = Columns::default();
    for task in visible {
        columns[column_of(&task, today)].push(task);
    }
    // Overdue ones are in with today's now, so put the finished ones last again
    columns[0].sort_by_key(|task| task.complete);
    columns
}

fn find(columns: &Columns, id: &str) -> Option<(usize, usize)> {
    columns.iter().enumerate().find_map(|(column, tasks)| {
        let row = tasks.iter().position(|task| task.id == id)?;
        Some((column, row))
    })
}

impl App {
    /// Handles the keys that move around the board. Returns whether `key` was one.
    pub(super) fn move_on_board(&mut self, key: KeyCode) -> bool {
        let columns = columns(self.visible(), self.today);
        let at = self.selected.as_ref().and_then(|id| find(&columns, id));
        let Some((column, row)) = at else {
            return false;
        };
        let full = |c: &usize| !columns[*c].is_empty();
        let last = columns[column].len() - 1;
        let (column, row) = match key {
            KeyCode::Left | KeyCode::Char('h') => match (0..column).rev().find(full) {
                Some(to) => (to, self.level(row, column, to)),
                None => (column, row),
            },
            KeyCode::Right | KeyCode::Char('l') => match (column + 1..COLUMNS).find(full) {
                Some(to) => (to, self.level(row, column, to)),
                None => (column, row),
            },
            KeyCode::Up | KeyCode::Char('k') => (column, row.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => (column, row + 1),
            KeyCode::Home | KeyCode::Char('g') => (column, 0),
            KeyCode::End | KeyCode::Char('G') => (column, last),
            _ => return false,
        };
        let row = row.min(columns[column].len() - 1);
        self.selected = Some(columns[column][row].id.clone());
        true
    }

    /// The row in column `to` that's level on the screen, though the columns scroll separately.
    fn level(&self, row: usize, from: usize, to: usize) -> usize {
        self.board.tops[to] + row.saturating_sub(self.board.tops[from])
    }
}

fn head(column: usize, today: Date) -> (String, Style) {
    match column {
        0 => ("Today".to_string(), Style::new().fg(Color::Yellow)),
        1 => ("Tomorrow".to_string(), Style::new().fg(Color::Cyan)),
        LATER => ("Later".to_string(), Style::new().fg(Color::Blue)),
        NO_DATE => ("No date".to_string(), Style::new()),
        n => {
            let day = today + (n as i32).days();
            (day_name(day, today), Style::new().fg(Color::Cyan))
        }
    }
}

fn draw_card(frame: &mut Frame, area: Rect, task: &Task, today: Date, style: Style, on: bool) {
    let overdue = Group::of(task, today) == Group::Overdue;
    let mut style = if overdue { Style::new().red() } else { style };
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .padding(Padding::horizontal(1));
    if on {
        style = style.add_modifier(Modifier::BOLD);
        block = block.border_type(BorderType::Thick);
    }
    block = block.border_style(style);
    if task.complete {
        block = block.style(Style::new().add_modifier(Modifier::DIM));
    }
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let width = usize::from(inner.width);
    let name = match task.complete {
        true => format!("[x] {}", task.name),
        false => task.name.clone(),
    };
    let mut lines: Vec<Line> = clip(&name, width, 2).into_iter().map(Line::from).collect();
    lines.resize(2, Line::default());
    // The other columns say which day it is
    let date = match task.due_date {
        Some(day) if overdue || column_of(task, today) == LATER => {
            let date = day.strftime("%b %-d").to_string();
            if overdue {
                date.red()
            } else {
                date.into()
            }
        }
        _ => Span::default(),
    };
    let room = width.saturating_sub(date.width() + 1);
    let project = task.project.as_deref();
    let color = project.map_or(Color::Reset, project_color);
    let project = clip(project.unwrap_or_default(), room, 1).remove(0);
    lines.push(ends(project.fg(color).into(), date, width));
    frame.render_widget(Paragraph::new(lines), inner);
}

pub(super) fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    let today = app.today;
    let columns = columns(app.visible(), today);
    let too_much = overbooked(&app.tasks, &app.tasks, app.config.task_load_warning);
    let at = app.selected.as_ref().and_then(|id| find(&columns, id));

    let across = usize::from((area.width + GAP) / (MIN_WIDTH + GAP)).clamp(1, COLUMNS);
    let gaps = GAP * (across as u16 - 1);
    let width = (area.width.saturating_sub(gaps) / across as u16).min(MAX_WIDTH);
    // One line is kept for saying what's off the screen.
    let room = area.height.saturating_sub(HEADER + 1);
    let down = usize::from(room / CARD).max(1);

    // Scroll just far enough to show the selected card, and leave no gaps at the ends.
    let scroll = &mut app.board;
    if let Some((column, row)) = at {
        let first = (column + 1).saturating_sub(across);
        scroll.left = scroll.left.clamp(first, column);
        let top = &mut scroll.tops[column];
        *top = (*top).clamp((row + 1).saturating_sub(down), row);
    }
    scroll.left = scroll.left.min(COLUMNS - across);

    for slot in 0..across {
        let column = scroll.left + slot;
        let tasks = &columns[column];
        let top = scroll.tops[column].min(tasks.len().saturating_sub(down));
        scroll.tops[column] = top;
        let place = |y: u16, height: u16| {
            Rect {
                x: area.x + slot as u16 * (width + GAP),
                y: area.y + y,
                width,
                height,
            }
            .intersection(area)
        };

        let (name, style) = head(column, today);
        let over = too_much
            .iter()
            .find(|over| column < LATER && over.day == today + (column as i32).days());
        let count = match over {
            Some(over) => format!(" {} of {}", over.count, over.limit).red().bold(),
            None => format!(" {}", tasks.iter().filter(|t| !t.complete).count()).into(),
        };
        let mut line = Line::from(vec![
            Span::styled(name, style.add_modifier(Modifier::BOLD)),
            count,
        ]);
        // There are more columns this way.
        if slot == 0 && column > 0 {
            line.spans.insert(0, "‹ ".bold());
        }
        let more = slot + 1 == across && column + 1 < COLUMNS;
        let more = if more { "›" } else { "" };
        frame.render_widget(ends(line, more.bold(), width.into()), place(0, 1));
        let rule = Span::styled("━".repeat(width.into()), style);
        frame.render_widget(rule, place(1, 1));

        for (i, task) in tasks.iter().skip(top).take(down).enumerate() {
            let card = place(HEADER + i as u16 * CARD, CARD);
            draw_card(
                frame,
                card,
                task,
                today,
                style,
                at == Some((column, top + i)),
            );
        }
        let below = tasks.len().saturating_sub(top + down);
        let hidden: Vec<String> = [(top, "above"), (below, "below")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, side)| format!("{n} {side}"))
            .collect();
        let line = format!(" {}", hidden.join(" · ")).dim();
        frame.render_widget(line, place(HEADER + down as u16 * CARD, 1));
    }
}
