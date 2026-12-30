use crate::{dates::today, task::Task};
use tabled::{builder::Builder, settings::Style as TabledStyle};
use terminal_size::{terminal_size, Width};
use textwrap::core::display_width;

/// The widest the project column gets. Longer names wrap.
const MAX_PROJECT_WIDTH: usize = 20;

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
    list_with_width(tasks, width)
}

fn list_with_width(tasks: &[Task], width: usize) -> String {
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
        let display_date = match task.due_date {
            Some(date) => {
                // if needed, reset group date and add seperator
                if date > group_date {
                    group_date = date;
                    builder.push_record(["", "", "", "", ""]);
                }
                // bind date to variable
                date.to_string()
            }
            None => "".into(),
        };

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

    builder.build().with(TabledStyle::modern()).to_string()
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
        list_with_width(&[task], width)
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
