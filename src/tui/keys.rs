//! The `?` list and the footer.

use ratatui::{
    style::Stylize,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use super::{
    ui::{dialog, ACCENT},
    App, View,
};

const KEY_WIDTH: usize = 11;
const WHAT_WIDTH: usize = 40;

pub(super) fn draw_help(frame: &mut Frame, view: View) {
    let moves = match view {
        View::List => "j k",
        View::Board => "h j k l",
    };
    let keys = [
        (moves, "move"),
        ("g G", "first and last"),
        ("v", "list or board"),
        ("space", "finish or reopen"),
        ("a", "add a task"),
        ("e", "edit its name, project and date"),
        ("t T", "move it to today or tomorrow"),
        ("H L", "move it a day earlier or later"),
        ("f", "show the next project, or all of them"),
        ("D", "show or hide finished tasks"),
        ("S", "sync"),
        ("r", "reload"),
        ("?", "this list"),
        ("q esc", "quit"),
    ];
    let lines: Vec<Line> = keys
        .iter()
        .map(|(key, what)| {
            let mut line = Line::from(format!("{key:<KEY_WIDTH$}").fg(ACCENT).bold());
            line.push_span(*what);
            line
        })
        .collect();
    // The border and padding take 4.
    let width = (KEY_WIDTH + WHAT_WIDTH) as u16 + 4;
    let area = dialog(frame, "keys", width, lines.len() as u16);
    frame.render_widget(Paragraph::new(lines), area);
}

/// The main keys, as many as fit in `width`. `?` and `q` always come last, so that a narrow
/// terminal still says where to find the rest.
pub(super) fn footer(app: &App, width: u16) -> Line<'static> {
    const LAST: &str = "? more · q quit";
    let view = format!("v {}", app.view.next().name());
    let mut keys = vec![
        view.as_str(),
        "space finish",
        "a add",
        "e edit",
        "t today",
        "f project",
        "S sync",
    ];
    if app.view == View::Board {
        keys.insert(1, "H/L day");
    }
    let mut line = String::new();
    for key in keys {
        let longer = format!("{line}{key} · ");
        if Line::from(longer.as_str()).width() + Line::from(LAST).width() > usize::from(width) {
            break;
        }
        line = longer;
    }
    styled(&(line + LAST))
}

/// Makes the key in each `key what` stand out from what it does.
fn styled(footer: &str) -> Line<'static> {
    let mut spans = Vec::new();
    for (i, part) in footer.split(" · ").enumerate() {
        if i > 0 {
            spans.push(Span::from(" · ").dim());
        }
        let (key, what) = part.split_once(' ').unwrap_or((part, ""));
        spans.push(key.to_string().fg(ACCENT));
        spans.push(format!(" {what}").dim());
    }
    Line::from(spans)
}
