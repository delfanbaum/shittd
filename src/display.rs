use std::io::{stdout, IsTerminal};

use crate::{dates::today, task::Task};
use jiff::civil::Date;
use tabled::{
    builder::Builder,
    settings::{style::BorderColor, Color, Style as TabledStyle},
    Table,
};
use terminal_size::{terminal_size, Width};
use textwrap::core::display_width;

/// The widest the project column gets. Longer names wrap.
const MAX_PROJECT_WIDTH: usize = 20;

/// Only the terminal's own colors are used, so that they follow its theme. None of them is red or
/// yellow, which mean something here. The TUI's are in the same order.
const PROJECT_COLORS: [Color; 6] = [
    Color::FG_GREEN,
    Color::FG_BLUE,
    Color::FG_MAGENTA,
    Color::FG_CYAN,
    Color::FG_BRIGHT_BLUE,
    Color::FG_BRIGHT_MAGENTA,
];

/// Which of the project colors a project gets, which is the same every time.
pub(crate) fn project_color_index(project: &str) -> usize {
    let hash = project.bytes().fold(0_usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte.into())
    });
    hash % PROJECT_COLORS.len()
}

/// Wide enough for the longest project, but no more than a quarter of the table.
pub(crate) fn project_width(tasks: &[Task], table_width: usize) -> usize {
    let heading = "Project".len();
    let longest = tasks
        .iter()
        .filter_map(|task| task.project.as_deref())
        .map(display_width)
        .max()
        .unwrap_or(0);
    let limit = (table_width / 4).clamp(heading, MAX_PROJECT_WIDTH);
    longest.clamp(heading, limit)
}

pub fn list_std(tasks: &[Task]) -> String {
    // term info
    let width = terminal_size().map_or(80, |(Width(width), _)| usize::from(width).min(100));
    // https://no-color.org
    let color = stdout().is_terminal()
        && std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && std::env::var_os("TERM").is_none_or(|value| value != "dumb");
    let mut table = table_with_width(tasks, width);
    if color {
        colorize(&mut table, tasks, today());
    }
    table.to_string()
}

/// Colors the table to match the TUI. This changes nothing about its layout.
fn colorize(table: &mut Table, tasks: &[Task], today: Date) {
    table.with(BorderColor::filled(Color::DIMMED));
    for column in 0..5 {
        table.modify((0, column), Color::FG_CYAN | Color::BOLD);
    }
    let mut row = 1;
    let mut group_date = today;
    for task in tasks {
        // step over the separator between days
        if starts_day(task, &mut group_date) {
            row += 1;
        }
        if task.complete {
            for column in 0..5 {
                table.modify((row, column), Color::DIMMED);
            }
        } else {
            table.modify((row, 0), Color::FG_CYAN);
            match task.due_date {
                Some(date) if date < today => {
                    table.modify((row, 3), Color::FG_RED);
                }
                Some(date) if date == today => {
                    table.modify((row, 3), Color::FG_YELLOW);
                }
                _ => {}
            }
        }
        if let Some(project) = &task.project {
            let color = PROJECT_COLORS[project_color_index(project)].clone();
            let color = if task.complete {
                color | Color::DIMMED
            } else {
                color
            };
            table.modify((row, 2), color);
        }
        row += 1;
    }
}

/// Whether there's a separator above this task, because it's due later than those before it.
fn starts_day(task: &Task, group_date: &mut Date) -> bool {
    match task.due_date {
        Some(date) if date > *group_date => {
            *group_date = date;
            true
        }
        _ => false,
    }
}

fn table_with_width(tasks: &[Task], width: usize) -> Table {
    let mut builder = Builder::new();

    let (date_len, done_len) = (" %Y-%m-%d ".len(), " Done ".len());
    let project_width = project_width(tasks, width);

    // header style TK
    builder.push_record([
        "ID".to_string(),
        "Task".to_string(),
        "Project".to_string(),
        "Date".to_string(),
        "Done".to_string(),
    ]);

    let text_width = {
        let others = 3 // ID plus
            + 12 // the separators
            + project_width + 2 // and its padding
            + date_len
            + done_len;
        // however narrow the terminal, leave some room for the task
        width.saturating_sub(others).max(10)
    };

    let mut group_date = today();

    for task in tasks.iter() {
        let mut wrapped_text = String::new();
        let wrapped_lines = textwrap::wrap(task.name.as_str(), text_width);
        for line in wrapped_lines {
            let whitespace = " ".repeat(text_width.saturating_sub(display_width(&line)));
            wrapped_text.push_str(&format!("{line}{whitespace}\n"));
        }
        // remove trailing newline
        wrapped_text
            .pop()
            .expect("Error popping training newline char");
        wrapped_text = wrapped_text.to_string();

        let complete = match task.complete {
            true => " [x]".to_string(),
            false => " [ ]".to_string(),
        };

        // separate days
        if starts_day(task, &mut group_date) {
            builder.push_record(["", "", "", "", ""]);
        }
        let display_date = task.due_date.map_or(String::new(), |date| date.to_string());

        let display_project: String = match &task.project {
            Some(project) => textwrap::wrap(project, project_width).join("\n"),
            None => "".into(),
        };

        builder.push_record([
            task.id.clone(),
            wrapped_text,
            display_project,
            display_date,
            complete,
        ])
    }

    let mut table = builder.build();
    table.with(TabledStyle::modern_rounded());
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(project: &str, width: usize) -> String {
        let task = Task {
            id: "k3f".to_string(),
            name: "a task with a name long enough to need wrapping".to_string(),
            project: Some(project.to_string()),
            due_date: Some(today()),
            invalid_date: None,
            complete: false,
            created: jiff::Timestamp::UNIX_EPOCH,
        };
        table_with_width(&[task], width).to_string()
    }

    /// Drops the escape codes, leaving what's seen.
    fn plain(text: &str) -> String {
        let mut parts = text.split('\u{1b}');
        let mut plain = parts.next().unwrap_or_default().to_string();
        for part in parts {
            plain.push_str(part.split_once('m').map_or(part, |(_, rest)| rest));
        }
        plain
    }

    #[test]
    fn color_changes_nothing_but_color() {
        let task = |id: &str, days: i64, complete| Task {
            id: id.to_string(),
            name: "a task with a name long enough to need wrapping".to_string(),
            project: Some("a-project-with-a-really-long-name".to_string()),
            due_date: Some(today() + jiff::Span::new().days(days)),
            invalid_date: None,
            complete,
            created: jiff::Timestamp::UNIX_EPOCH,
        };
        let tasks = [
            task("old", -1, false),
            task("now", 0, false),
            task("fin", 1, true),
        ];
        let mut table = table_with_width(&tasks, 60);
        let before = table.to_string();
        colorize(&mut table, &tasks, today());
        let after = table.to_string();
        assert_eq!(plain(&after), before);
        let line = |id| after.lines().find(|line| line.contains(id)).unwrap();
        assert!(line("old").contains("\u{1b}[31m"), "{after}");
        assert!(line("now").contains("\u{1b}[33m"), "{after}");
        // the row after a day's separator, not the separator
        assert!(line("fin").contains("\u{1b}[2mfin"), "{after}");
    }

    fn widest(table: &str) -> usize {
        table.lines().map(display_width).max().unwrap()
    }

    #[test]
    fn shows_the_whole_project() {
        let table = table("winter-break", 80);
        assert!(table.contains(" winter-break "), "{table}");
        assert!(widest(&table) <= 80, "{table}");
    }

    #[test]
    fn wraps_long_projects_to_fit() {
        for width in [60, 80, 100] {
            let table = table("a-project-with-a-really-long-name", width);
            assert!(widest(&table) <= width, "{table}");
            assert!(table.contains("name"), "{table}");
        }
    }
}
