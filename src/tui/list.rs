//! The list: every task on show, under the day it's due.

use ratatui::{
    layout::Rect,
    style::{Modifier, Style, Stylize},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};
use textwrap::core::display_width;

use super::{
    ui::{clip, ends, pad, project_color, ACCENT},
    when, App, Group,
};
use crate::{
    dates::day_name,
    display::project_width,
    task::Task,
    workload::{overbooked, Overbooked},
};

/// `▌ [ ] `
const MARK: usize = 6;
const GAP: usize = 2;

fn heading(
    group: Group,
    count: usize,
    app: &App,
    too_much: Option<&Overbooked>,
    width: usize,
) -> Line<'static> {
    let name = match group {
        Group::Overdue => "Overdue".red(),
        Group::Day(day) => {
            let (name, date) = (when(day, app.today), day_name(day, app.today));
            if name == date {
                date.fg(ACCENT)
            } else if name == "today" {
                format!("Today · {date}").yellow()
            } else {
                format!("Tomorrow · {date}").fg(ACCENT)
            }
        }
        Group::NoDate => "No date".into(),
        Group::Past => "Finished earlier".dim(),
    };
    let line = Line::from(vec![name.bold(), format!("  {count}").dim()]);
    let over = too_much.map(|day| format!("{} tasks, limit {}", day.count, day.limit));
    ends(line, over.unwrap_or_default().red(), width)
}

/// A task on as many lines as its name needs.
fn rows(task: &Task, selected: bool, width: usize, project_width: usize) -> Vec<Line<'static>> {
    let room = width.saturating_sub(MARK + GAP + project_width).max(4);
    let names = clip(&task.name, room, usize::MAX);
    let projects = match &task.project {
        Some(project) => clip(project, project_width, names.len()),
        None => Vec::new(),
    };
    let color = task.project.as_deref().map(project_color);
    let mut style = Style::new();
    if task.complete {
        style = style.add_modifier(Modifier::DIM);
    } else if selected {
        style = style.add_modifier(Modifier::BOLD);
    }
    names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let bar = if selected { "▌ " } else { "  " };
            let check = match (i, task.complete) {
                (0, false) => "[ ] ",
                (0, true) => "[x] ",
                _ => "    ",
            };
            let mut spans = vec![
                bar.fg(ACCENT),
                Span::styled(format!("{check}{}  ", pad(name, room)), style),
            ];
            if let (Some(project), Some(color)) = (projects.get(i), color) {
                spans.push(Span::styled(project.clone(), style.fg(color)));
            }
            Line::from(spans)
        })
        .collect()
}

pub(super) fn draw(frame: &mut Frame, area: Rect, app: &mut App) {
    let visible = app.visible();
    let width = usize::from(area.width);
    let project_width = match visible.iter().any(|task| task.project.is_some()) {
        true => project_width(&visible, width),
        false => 0,
    };
    let too_much = overbooked(&app.tasks, &app.tasks, app.config.task_load_warning);

    let mut lines: Vec<Line> = Vec::new();
    // The lines that have to be on screen
    let mut keep = 0..0;
    let mut last = None;
    for task in &visible {
        let group = Group::of(task, app.today);
        let start = lines.len();
        if last != Some(group) {
            if last.is_some() {
                lines.push(Line::default());
            }
            // Overdue tasks count towards today, so say so even if nothing else is due today
            let day = match group {
                Group::Day(day) => Some(day),
                Group::Overdue
                    if !visible
                        .iter()
                        .any(|task| Group::of(task, app.today) == Group::Day(app.today)) =>
                {
                    Some(app.today)
                }
                _ => None,
            };
            let too_much = too_much.iter().find(|over| Some(over.day) == day);
            // What's left to do, except where it's all finished
            let count = visible
                .iter()
                .filter(|task| Group::of(task, app.today) == group)
                .filter(|task| group == Group::Past || !task.complete)
                .count();
            lines.push(heading(group, count, app, too_much, width));
            last = Some(group);
        }
        let selected = app.selected.as_ref() == Some(&task.id);
        lines.extend(rows(task, selected, width, project_width));
        if selected {
            keep = start..lines.len();
        }
    }

    // Scroll just far enough to show the selected task, and leave no gap at the end
    let height = usize::from(area.height);
    app.top = app
        .top
        .min(keep.start)
        .max(keep.end.saturating_sub(height))
        .min(lines.len().saturating_sub(height));
    let shown: Vec<Line> = lines.into_iter().skip(app.top).take(height).collect();
    frame.render_widget(Paragraph::new(shown), area);
}

/// For the line under the list: when it was added, and its due date in full.
pub(super) fn detail(task: &Task, app: &App, width: usize) -> String {
    let zone = jiff::tz::TimeZone::system();
    let added = task.created.to_zoned_datetime(zone).date();
    let mut parts = vec![task.id.clone()];
    if app.view == super::View::Board {
        // Cards may cut these short
        parts.push(task.name.clone());
        parts.extend(task.project.clone());
    }
    parts.extend(
        task.due_date
            .map(|day| format!("due {}", when(day, app.today))),
    );
    parts.push(format!("added {}", added.strftime("%b %-d, %Y")));
    let mut text = parts.join("  ·  ");
    if display_width(&text) > width {
        text = clip(&text, width, 1).remove(0);
    }
    text
}
