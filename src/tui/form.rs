//! The dialog for adding a task or editing one.

use anyhow::{Error, Result};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent},
    layout::{Constraint, Layout},
    style::Stylize,
    text::Line,
    widgets::Paragraph,
    Frame,
};

use super::{
    field::Field,
    ui::{clip, dialog, typing_room, ACCENT, TYPING_WIDTH},
    App, Modal,
};
use crate::task::{parse_date, Changes};

const LABELS: [&str; 3] = ["task:", "project:", "due:"];
const LABEL_WIDTH: u16 = 9;

pub(super) struct Form {
    /// The task being edited, or `None` for a new one
    id: Option<String>,
    /// Name, project and due date
    fields: [Field; 3],
    /// What the fields said to begin with
    before: [String; 3],
    /// The field being typed in
    at: usize,
    error: Option<String>,
}

impl Form {
    fn new(id: Option<String>, text: [String; 3]) -> Form {
        Form {
            id,
            fields: text.clone().map(Field::new),
            before: text,
            at: 0,
            error: None,
        }
    }

    /// Only what was changed, so that nothing done elsewhere in the meantime is undone.
    fn changes(&self) -> Result<Changes> {
        let changed = |i: usize| {
            let text = self.fields[i].text().trim();
            (text != self.before[i].trim()).then(|| text.to_string())
        };
        let filled = |text: String| (!text.is_empty()).then_some(text);
        Ok(Changes {
            name: changed(0),
            project: changed(1).map(filled),
            due_date: changed(2)
                .map(|text| filled(text).map(|text| parse_date(&text)).transpose())
                .transpose()
                .map_err(Error::msg)?,
        })
    }
}

impl App {
    /// Starts a task on the same day as the selected one.
    pub(super) fn start_adding(&mut self) {
        let due = self.selected_task().and_then(|task| task.due_date);
        let due = due.map(|day| day.max(self.today).to_string());
        let project = self.project.clone().unwrap_or_default();
        let mut form = Form::new(None, [String::new(), project, due.unwrap_or_default()]);
        // It's all new, even what's filled in already
        form.before = Default::default();
        self.modal = Some(Modal::Form(Box::new(form)));
    }

    pub(super) fn start_editing(&mut self) {
        if let Some(task) = self.selected_task() {
            let text = [
                task.name.clone(),
                task.project.clone().unwrap_or_default(),
                task.due_date.map(|d| d.to_string()).unwrap_or_default(),
            ];
            self.modal = Some(Modal::Form(Box::new(Form::new(
                Some(task.id.clone()),
                text,
            ))));
        }
    }

    pub(super) fn handle_form_key(&mut self, key: KeyEvent) {
        let Some(Modal::Form(form)) = self.modal.as_mut() else {
            return;
        };
        let count = form.fields.len();
        match key.code {
            KeyCode::Esc => self.modal = None,
            KeyCode::Tab => form.at = (form.at + 1) % count,
            KeyCode::BackTab => form.at = (form.at + count - 1) % count,
            KeyCode::Enter => self.save_form(),
            _ => {
                form.error = None;
                form.fields[form.at].handle_key(key);
            }
        }
    }

    /// Saves and closes the form. If that fails it stays open, so that nothing typed is lost.
    fn save_form(&mut self) {
        let Some(Modal::Form(form)) = self.modal.as_mut() else {
            return;
        };
        let saved = form.changes().and_then(|changes| match &form.id {
            Some(_) if changes == Changes::default() => Ok(None),
            Some(id) => {
                let changed = self
                    .store
                    .change(std::slice::from_ref(id), |task| task.update(&changes))?;
                let moved = changes.due_date.is_some();
                Ok(Some((changed, moved, "saved")))
            }
            None => {
                let name = changes.name.unwrap_or_default();
                let project = changes.project.flatten();
                let due = changes.due_date.flatten();
                Ok(Some((
                    self.store.add(&[name], project, due)?,
                    true,
                    "added",
                )))
            }
        });
        match saved {
            Err(e) => form.error = Some(format!("{e:#}")),
            Ok(None) => self.modal = None,
            Ok(Some((tasks, moved, what))) => {
                self.modal = None;
                let task = &tasks[0];
                if self.project.is_some() && self.project != task.project {
                    // Or it would vanish
                    self.project = None;
                }
                self.selected = Some(task.id.clone());
                let said = format!("{}: {what}.", task.name);
                self.saved(said, if moved { &tasks } else { &[] });
            }
        }
    }
}

pub(super) fn draw(frame: &mut Frame, form: &mut Form) {
    let room = typing_room(frame);
    let typing = room.saturating_sub(LABEL_WIDTH);
    let heights = [0, 1, 2].map(|i| form.fields[i].height(typing).clamp(1, 4));
    let error = form.error.as_ref();
    let error = error.map_or(vec![], |e| clip(e, room.into(), 3));
    let title = match &form.id {
        Some(id) => format!("Edit {id}"),
        None => "New task".to_string(),
    };
    let rows = heights.iter().sum::<u16>() + error.len() as u16 + 2;
    let inner = dialog(frame, &title, TYPING_WIDTH, rows);
    let [name, project, due, problem, _, help] = Layout::vertical([
        Constraint::Length(heights[0]),
        Constraint::Length(heights[1]),
        Constraint::Length(heights[2]),
        Constraint::Length(error.len() as u16),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    // The one being typed in goes last, as each puts the cursor in itself
    let areas = [name, project, due];
    for i in (0..3).filter(|i| *i != form.at).chain([form.at]) {
        let [label, area] =
            Layout::horizontal([Constraint::Length(LABEL_WIDTH), Constraint::Min(0)])
                .areas(areas[i]);
        let text = Line::from(LABELS[i]);
        let text = if i == form.at {
            text.fg(ACCENT).bold()
        } else {
            text
        };
        frame.render_widget(text, label);
        form.fields[i].draw(frame, area);
    }
    let error: Vec<Line> = error.into_iter().map(Line::from).collect();
    frame.render_widget(Paragraph::new(error).red(), problem);
    let hint = "tab next field · enter save · esc cancel";
    frame.render_widget(Paragraph::new(hint.dim()), help);
}
