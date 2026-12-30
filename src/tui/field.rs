//! A small text field: one paragraph that wraps, with a cursor that can go anywhere in it.
//!
//! Copied from bartleby-prefers, so fixes may be worth making in both.

use std::ops::Range;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::Rect;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;
use ratatui::Frame;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Debug, Default)]
pub(crate) struct Field {
    text: String,
    /// Where typing goes, in bytes. Always between two characters.
    cursor: usize,
    /// How wide it was last time. Set by drawing, and used to move up and down.
    width: u16,
}

impl Field {
    /// A field holding `text`, with the cursor at its end.
    pub(super) fn new(text: String) -> Self {
        Field {
            cursor: text.len(),
            text,
            width: 0,
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// Types, deletes or moves the cursor. Other keys do nothing.
    pub(super) fn handle_key(&mut self, key: KeyEvent) {
        // Some keyboards type characters with `ctrl` and `alt` held together.
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Left => self.cursor = self.before(),
            KeyCode::Right => self.cursor = self.after(),
            KeyCode::Up => self.step_row(-1),
            KeyCode::Down => self.step_row(1),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            KeyCode::Backspace => self.delete(self.before()..self.cursor),
            KeyCode::Delete => self.delete(self.cursor..self.after()),
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.text.len(),
            KeyCode::Char('u') if ctrl => self.delete(0..self.text.len()),
            KeyCode::Char('w') if ctrl => self.delete(self.word_start()..self.cursor),
            KeyCode::Char(c) if !ctrl => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            _ => {}
        }
    }

    fn delete(&mut self, range: Range<usize>) {
        self.cursor = range.start;
        self.text.drain(range);
    }

    fn before(&self) -> usize {
        let last = self.text[..self.cursor].chars().next_back();
        self.cursor - last.map_or(0, char::len_utf8)
    }

    fn after(&self) -> usize {
        let next = self.text[self.cursor..].chars().next();
        self.cursor + next.map_or(0, char::len_utf8)
    }

    /// The start of the word the cursor is in or just after.
    fn word_start(&self) -> usize {
        let word = self.text[..self.cursor].trim_end();
        word.char_indices()
            .rev()
            .find(|(_, c)| c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8())
    }

    /// The part of the text on each row. Unlike `wrap`, which is for text that is only shown,
    /// this keeps every space, so that each place in the text has a place on screen.
    fn rows(&self, width: u16) -> Vec<Range<usize>> {
        // The cursor needs a column after the last character.
        let room = usize::from(width).saturating_sub(1).max(1);
        let mut rows = Vec::new();
        let (mut start, mut used, mut word) = (0, 0, None);
        for (i, c) in self.text.char_indices() {
            let wide = c.width().unwrap_or(0);
            // Spaces that don't fit stay at the end of the row, out of sight.
            if used + wide > room && c != ' ' && i > start {
                let at = word.take().unwrap_or(i);
                rows.push(start..at);
                start = at;
                used = self.text[start..i].width();
            }
            used += wide;
            if c == ' ' {
                word = Some(i + 1);
            }
        }
        rows.push(start..self.text.len());
        rows
    }

    /// The row the cursor is on. Where two rows meet, it is on the second.
    fn cursor_row(&self, rows: &[Range<usize>]) -> usize {
        rows.iter()
            .rposition(|row| row.start <= self.cursor)
            .unwrap_or(0)
    }

    /// Moves up or down a row, staying as near as it can to the same column.
    fn step_row(&mut self, dir: isize) {
        let rows = self.rows(self.width);
        let row = self.cursor_row(&rows);
        let Some(to) = row.checked_add_signed(dir).and_then(|r| rows.get(r)) else {
            return;
        };
        let column = self.text[rows[row].start..self.cursor].width();
        let text = &self.text[to.clone()];
        let end = if to.end == self.text.len() {
            text.len()
        } else {
            // The very end of a row is the start of the next.
            text.char_indices().next_back().map_or(0, |(i, _)| i)
        };
        let within = text
            .char_indices()
            .map(|(i, _)| i)
            .take_while(|&i| i <= end && text[..i].width() <= column)
            .last()
            .unwrap_or(0);
        self.cursor = to.start + if text.width() <= column { end } else { within };
    }

    /// How many rows the text takes in `width` columns.
    pub(super) fn height(&self, width: u16) -> u16 {
        self.rows(width).len().try_into().unwrap_or(u16::MAX)
    }

    /// Draws the field with the cursor in it, scrolled so that the cursor shows.
    pub(super) fn draw(&mut self, frame: &mut Frame, area: Rect) {
        self.width = area.width;
        if area.is_empty() {
            return;
        }
        let rows = self.rows(area.width);
        let row = self.cursor_row(&rows);
        let top = (row + 1).saturating_sub(area.height.into());
        let shown: Vec<Line> = rows
            .iter()
            .skip(top)
            .take(area.height.into())
            .map(|r| Line::from(&self.text[r.clone()]))
            .collect();
        frame.render_widget(Paragraph::new(shown), area);
        let column = self.text[rows[row].start..self.cursor].width();
        let column = column.min(usize::from(area.width) - 1) as u16;
        frame.set_cursor_position((area.x + column, area.y + (row - top) as u16));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(field: &mut Field, code: KeyCode) {
        field.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn ctrl(field: &mut Field, c: char) {
        field.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    fn rows(text: &str, width: u16) -> Vec<String> {
        let field = Field::new(text.into());
        let rows = field.rows(width);
        rows.into_iter().map(|r| text[r].to_string()).collect()
    }

    #[test]
    fn typing_and_deleting_happen_at_the_cursor() {
        let mut field = Field::new("the séa".into());
        press(&mut field, KeyCode::Left);
        press(&mut field, KeyCode::Backspace);
        press(&mut field, KeyCode::Char('e'));
        assert_eq!(field.text(), "the sea");
        press(&mut field, KeyCode::Home);
        press(&mut field, KeyCode::Delete);
        press(&mut field, KeyCode::Char('T'));
        assert_eq!(field.text(), "The sea");
        // At either end there is nothing more to delete.
        ctrl(&mut field, 'a');
        press(&mut field, KeyCode::Backspace);
        ctrl(&mut field, 'e');
        press(&mut field, KeyCode::Delete);
        assert_eq!(field.text(), "The sea");
        ctrl(&mut field, 'w');
        assert_eq!(field.text(), "The ");
        ctrl(&mut field, 'x');
        assert_eq!(field.text(), "The ");
        ctrl(&mut field, 'u');
        assert_eq!(field.text(), "");
    }

    #[test]
    fn wrapping_breaks_at_spaces_and_loses_nothing() {
        assert_eq!(rows("", 10), [""]);
        assert_eq!(rows("one two three", 9), ["one two ", "three"]);
        assert_eq!(rows("abcdefgh", 5), ["abcd", "efgh"]);
        assert_eq!(rows("one     two", 5), ["one     ", "two"]);
        for width in 0..12 {
            let text = "a  longer 日本語 line, unbreakablyso ";
            assert_eq!(rows(text, width).concat(), text);
        }
    }

    #[test]
    fn up_and_down_move_between_rows() {
        let mut field = Field::new("one two three four".into());
        // "one two ", "three ", "four"
        field.width = 9;
        press(&mut field, KeyCode::Up);
        press(&mut field, KeyCode::Char('|'));
        assert_eq!(field.text(), "one two thre|e four");
        press(&mut field, KeyCode::Backspace);
        press(&mut field, KeyCode::Up);
        press(&mut field, KeyCode::Up);
        press(&mut field, KeyCode::Char('|'));
        assert_eq!(field.text(), "one |two three four");
        press(&mut field, KeyCode::Backspace);
        press(&mut field, KeyCode::Down);
        press(&mut field, KeyCode::Down);
        press(&mut field, KeyCode::Down);
        press(&mut field, KeyCode::Char('|'));
        assert_eq!(field.text(), "one two three four|");
    }
}
