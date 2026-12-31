//! The parts of the screen around the list or board, and what they all draw with.

use ratatui::{
    layout::{Constraint, Layout, Margin, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Borders, Clear, Padding, Paragraph},
    Frame,
};
use textwrap::core::display_width;

use super::{board, form, keys, list, when, App, Modal, View};

/// Only the terminal's own colors are used, so that they follow its theme.
pub(super) const ACCENT: Color = Color::Cyan;
/// The space left at each side of the screen.
const MARGIN: u16 = 2;
/// None of red or yellow, which mean something here.
const PROJECT_COLORS: [Color; 6] = [
    Color::Green,
    Color::Blue,
    Color::Magenta,
    Color::Cyan,
    Color::LightBlue,
    Color::LightMagenta,
];

/// A project's color, which is the same every time.
pub(super) fn project_color(project: &str) -> Color {
    let hash = project.bytes().fold(0_usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte.into())
    });
    PROJECT_COLORS[hash % PROJECT_COLORS.len()]
}

pub(super) fn draw(frame: &mut Frame, app: &mut App) {
    let screen = frame.area().inner(Margin::new(MARGIN, 0));
    let [header, _, body, detail, footer] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(2),
        Constraint::Length(1),
    ])
    .areas(screen);
    draw_header(frame, header, app);
    if app.selected.is_none() {
        draw_empty(frame, body, app);
    } else if app.view == View::Board {
        board::draw(frame, body, app);
    } else {
        list::draw(frame, body, app);
    }
    draw_detail(frame, detail, app);
    draw_footer(frame, footer, app);
    match &mut app.modal {
        Some(Modal::Form(form)) => form::draw(frame, form),
        Some(Modal::Notice { text, top }) => draw_notice(frame, text, top),
        Some(Modal::Help) => keys::draw_help(frame, app.view),
        None => {}
    }
}

fn draw_notice(frame: &mut Frame, text: &str, top: &mut usize) {
    let width = usize::from(typing_room(frame));
    let lines: Vec<Line> = text
        .trim()
        .lines()
        .flat_map(|line| clip(line, width, usize::MAX))
        .map(Line::from)
        .collect();
    let count = lines.len();
    let area = dialog(frame, "problem", TYPING_WIDTH, count as u16 + 2);
    let [body, _, help] = Layout::vertical([
        Constraint::Min(0),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let hidden = count.saturating_sub(body.height.into());
    *top = (*top).min(hidden);
    let shown: Vec<Line> = lines.into_iter().skip(*top).collect();
    frame.render_widget(Paragraph::new(shown), body);
    let hint = match hidden {
        0 => "any key closes this".to_string(),
        _ => format!(
            "j k scroll, {} more below · other keys close",
            hidden - *top
        ),
    };
    frame.render_widget(hint.dim(), help);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let due: Vec<_> = app
        .visible()
        .into_iter()
        .filter(|task| !task.complete)
        .map(|task| task.due_date)
        .collect();
    let mut parts = vec![format!("{} to do", due.len())];
    // How many are due by the next day that has any
    let next = due.iter().flatten().filter(|day| **day >= app.today).min();
    if let Some(next) = next {
        let count = due.iter().flatten().filter(|day| *day <= next).count();
        parts.push(format!("{count} due by {}", when(*next, app.today)));
    }
    parts.push(app.project.clone().unwrap_or("all projects".to_string()));
    if !app.show_finished {
        parts.push("finished hidden".to_string());
    }
    let mut line = Line::from(vec!["shittd".fg(ACCENT).bold(), "  ".into()]);
    line.push_span(parts.join("  ·  "));
    if !app.problems.is_empty() {
        let count = app.problems.len();
        line.push_span(format!("  ·  {count} unreadable, see `shittd check`").red());
    }
    let block = Block::new()
        .borders(Borders::BOTTOM)
        .border_style(Style::new().dim());
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn draw_empty(frame: &mut Frame, area: Rect, app: &App) {
    let text = if app.tasks.is_empty() {
        "Nothing to do."
    } else {
        "Nothing to show. D shows finished tasks."
    };
    let lines = vec![Line::from(text), Line::from("Press a to add a task.").dim()];
    frame.render_widget(Paragraph::new(lines), area);
}

fn draw_detail(frame: &mut Frame, area: Rect, app: &App) {
    let task = app.selected_task();
    let text = task.map(|task| list::detail(task, app, area.width.into()));
    let block = Block::new()
        .borders(Borders::TOP)
        .border_style(Style::new().dim());
    let line = Line::from(text.unwrap_or_default()).dim();
    frame.render_widget(Paragraph::new(line).block(block), area);
}

fn draw_footer(frame: &mut Frame, area: Rect, app: &App) {
    let line: Line = match &app.message {
        Some(message) => {
            let color = if message.warn {
                Color::Red
            } else {
                Color::Green
            };
            let text = clip(&message.text, area.width.into(), 1).remove(0);
            Span::styled(text, Style::new().fg(color)).into()
        }
        None => keys::footer(app, area.width),
    };
    frame.render_widget(line, area);
}

/// What a dialog's border and padding take from its width.
const DIALOG_SIDES: u16 = 4;
/// The width of a dialog to type in.
pub(super) const TYPING_WIDTH: u16 = 72;

/// How much of a typing dialog's width there is to type in.
pub(super) fn typing_room(frame: &Frame) -> u16 {
    TYPING_WIDTH
        .min(frame.area().width)
        .saturating_sub(DIALOG_SIDES)
}

/// A titled box in the middle of the screen with room for `rows` lines, or as much of one as
/// fits, and the area inside it.
pub(super) fn dialog(frame: &mut Frame, title: &str, width: u16, rows: u16) -> Rect {
    let screen = frame.area();
    let width = width.min(screen.width);
    let height = rows.saturating_add(2).min(screen.height);
    let area = Rect {
        x: screen.x + (screen.width - width) / 2,
        y: screen.y + (screen.height - height) / 2,
        width,
        height,
    };
    frame.render_widget(Clear, area);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .title(format!(" {title} ").fg(ACCENT).bold())
        .padding(Padding::horizontal(1));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    inner
}

/// `text` wrapped to `width`, on at least one line and at most `rows`, with a `…` if there's more.
pub(super) fn clip(text: &str, width: usize, rows: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines: Vec<String> = textwrap::wrap(text, width)
        .into_iter()
        .map(|line| line.into_owned())
        .collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    if lines.len() > rows.max(1) {
        lines.truncate(rows.max(1));
        let last = lines.last_mut().expect("there is always a line");
        while display_width(last) >= width && last.pop().is_some() {}
        last.push('…');
    }
    lines
}

/// `text` with spaces after it, to fill `width`.
pub(super) fn pad(text: &str, width: usize) -> String {
    let spaces = width.saturating_sub(display_width(text));
    format!("{text}{}", " ".repeat(spaces))
}

/// `left` and `right` at the two ends of a line, or only `left` if they don't both fit.
pub(super) fn ends(mut left: Line<'static>, right: Span<'static>, width: usize) -> Line<'static> {
    let used = left.width() + right.width();
    if right.width() > 0 && used < width {
        left.push_span(" ".repeat(width - used));
        left.push_span(right);
    }
    left
}
