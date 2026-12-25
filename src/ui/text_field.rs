//! Lightweight UTF-8-safe single-line text editor with selection, cursor, clipboard, and undo.

use crate::theme::ThemeColors;
use gpui::{div, px, Modifiers, ParentElement, Styled};
use std::ops::Range;

#[derive(Clone, Debug, Default)]
pub struct TextField {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
}

impl TextField {
    pub fn new(text: impl Into<String>) -> Self {
        let text = text.into();
        let cursor = text.len();
        Self {
            text,
            cursor,
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.text.len();
        self.anchor = None;
        self.undo.clear();
        self.redo.clear();
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    /// Select filename stem without extension (keeps dotfiles like `.gitignore` fully selected).
    pub fn select_stem(&mut self, is_directory: bool) {
        if is_directory {
            self.select_all();
            return;
        }
        let stem_end = match self.text.rfind('.') {
            Some(dot) if dot > 0 => dot,
            _ => self.text.len(),
        };
        self.anchor = Some(0);
        self.cursor = stem_end;
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        let anchor = self.anchor?;
        if anchor == self.cursor {
            None
        } else {
            Some(anchor.min(self.cursor)..anchor.max(self.cursor))
        }
    }

    fn snapshot(&mut self) {
        self.undo.push((self.text.clone(), self.cursor));
        if self.undo.len() > 64 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    fn delete_selection(&mut self) -> bool {
        if let Some(range) = self.selection() {
            self.text.replace_range(range.clone(), "");
            self.cursor = range.start;
            self.anchor = None;
            true
        } else {
            false
        }
    }

    fn prev_char(&self, idx: usize) -> usize {
        self.text[..idx]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_char(&self, idx: usize) -> usize {
        self.text[idx..]
            .chars()
            .next()
            .map(|c| idx + c.len_utf8())
            .unwrap_or(self.text.len())
    }

    fn prev_word(&self, mut idx: usize) -> usize {
        while idx > 0 {
            let p = self.prev_char(idx);
            let ch = self.text[p..idx].chars().next().unwrap();
            if ch.is_alphanumeric() {
                break;
            }
            idx = p;
        }
        while idx > 0 {
            let p = self.prev_char(idx);
            let ch = self.text[p..idx].chars().next().unwrap();
            if !ch.is_alphanumeric() {
                break;
            }
            idx = p;
        }
        idx
    }

    fn next_word(&self, mut idx: usize) -> usize {
        while idx < self.text.len() {
            let ch = self.text[idx..].chars().next().unwrap();
            if ch.is_alphanumeric() {
                break;
            }
            idx += ch.len_utf8();
        }
        while idx < self.text.len() {
            let ch = self.text[idx..].chars().next().unwrap();
            if !ch.is_alphanumeric() {
                break;
            }
            idx += ch.len_utf8();
        }
        idx
    }

    fn move_cursor(&mut self, next: usize, extend: bool) {
        if extend {
            if self.anchor.is_none() {
                self.anchor = Some(self.cursor);
            }
        } else {
            self.anchor = None;
        }
        self.cursor = next.min(self.text.len());
    }

    /// Handle one keystroke. Returns true if the field handled it.
    pub fn handle_key(
        &mut self,
        key: &str,
        key_char: Option<&str>,
        modifiers: Modifiers,
        read_clipboard: impl FnOnce() -> Option<String>,
        write_clipboard: impl FnOnce(String),
    ) -> bool {
        match key {
            "left" => {
                if !modifiers.shift && self.anchor.is_some() {
                    let start = self.selection().map(|r| r.start).unwrap_or(self.cursor);
                    self.move_cursor(start, false);
                } else {
                    let next = if modifiers.control {
                        self.prev_word(self.cursor)
                    } else {
                        self.prev_char(self.cursor)
                    };
                    self.move_cursor(next, modifiers.shift);
                }
                true
            }
            "right" => {
                if !modifiers.shift && self.anchor.is_some() {
                    let end = self.selection().map(|r| r.end).unwrap_or(self.cursor);
                    self.move_cursor(end, false);
                } else {
                    let next = if modifiers.control {
                        self.next_word(self.cursor)
                    } else {
                        self.next_char(self.cursor)
                    };
                    self.move_cursor(next, modifiers.shift);
                }
                true
            }
            "home" => {
                self.move_cursor(0, modifiers.shift);
                true
            }
            "end" => {
                self.move_cursor(self.text.len(), modifiers.shift);
                true
            }
            "a" if modifiers.control => {
                self.select_all();
                true
            }
            "c" if modifiers.control => {
                if let Some(range) = self.selection() {
                    write_clipboard(self.text[range].to_string());
                }
                true
            }
            "x" if modifiers.control => {
                if let Some(range) = self.selection() {
                    let copied = self.text[range].to_string();
                    self.snapshot();
                    self.delete_selection();
                    write_clipboard(copied);
                }
                true
            }
            "v" if modifiers.control => {
                if let Some(raw) = read_clipboard() {
                    let cleaned: String = raw.chars().filter(|c| !matches!(c, '\r' | '\n')).collect();
                    if !cleaned.is_empty() {
                        self.snapshot();
                        self.delete_selection();
                        self.text.insert_str(self.cursor, &cleaned);
                        self.cursor += cleaned.len();
                    }
                }
                true
            }
            "z" if modifiers.control && modifiers.shift => {
                if let Some((text, cursor)) = self.redo.pop() {
                    self.undo.push((self.text.clone(), self.cursor));
                    self.text = text;
                    self.cursor = cursor.min(self.text.len());
                    self.anchor = None;
                }
                true
            }
            "z" if modifiers.control => {
                if let Some((text, cursor)) = self.undo.pop() {
                    self.redo.push((self.text.clone(), self.cursor));
                    self.text = text;
                    self.cursor = cursor.min(self.text.len());
                    self.anchor = None;
                }
                true
            }
            "backspace" => {
                self.snapshot();
                if !self.delete_selection() && self.cursor > 0 {
                    let start = if modifiers.control {
                        self.prev_word(self.cursor)
                    } else {
                        self.prev_char(self.cursor)
                    };
                    self.text.replace_range(start..self.cursor, "");
                    self.cursor = start;
                }
                true
            }
            "delete" => {
                self.snapshot();
                if !self.delete_selection() && self.cursor < self.text.len() {
                    let end = if modifiers.control {
                        self.next_word(self.cursor)
                    } else {
                        self.next_char(self.cursor)
                    };
                    self.text.replace_range(self.cursor..end, "");
                }
                true
            }
            _ if !modifiers.control && !modifiers.platform && !modifiers.alt => {
                if let Some(ch) = key_char.or_else(|| (key.chars().count() == 1).then_some(key)) {
                    self.snapshot();
                    self.delete_selection();
                    self.text.insert_str(self.cursor, ch);
                    self.cursor += ch.len();
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub fn render_contents(&self, placeholder: &str, size: f32, theme: &ThemeColors) -> gpui::Div {
        if self.text.is_empty() {
            return div()
                .flex()
                .items_center()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(size))
                .text_color(theme.text_muted)
                .child(div().w(px(1.5)).h(px(size + 2.)).bg(theme.accent))
                .child(placeholder.to_string());
        }
        let cursor = self.cursor.min(self.text.len());
        let caret = || div().w(px(1.5)).h(px(size + 2.)).flex_shrink_0().bg(theme.accent);
        if let Some(range) = self.selection() {
            let before = self.text[..range.start].to_string();
            let selected = self.text[range.start..range.end].to_string();
            let after = self.text[range.end..].to_string();
            div()
                .flex()
                .items_center()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(size))
                .text_color(theme.text_primary)
                .child(before)
                .child(div().bg(theme.selection).text_color(theme.text_primary).child(selected))
                .child(after)
        } else {
            let before = self.text[..cursor].to_string();
            let after = self.text[cursor..].to_string();
            div()
                .flex()
                .items_center()
                .min_w_0()
                .overflow_hidden()
                .text_size(px(size))
                .text_color(theme.text_primary)
                .child(before)
                .child(caret())
                .child(after)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_supports_stem_select_cursor_word_delete_and_undo() {
        let mut field = TextField::new("report.final.pdf");
        field.select_stem(false);
        assert_eq!(field.selection().map(|r| &field.text[r]), Some("report.final"));

        let mut clip = String::new();
        field.handle_key("c", None, Modifiers::control(), || None, |s| clip = s);
        assert_eq!(clip, "report.final");

        field.handle_key("a", Some("a"), Modifiers::none(), || None, |_| {});
        assert_eq!(field.text, "a.pdf");

        field.handle_key("z", None, Modifiers::control(), || None, |_| {});
        assert_eq!(field.text, "report.final.pdf");

        field.handle_key("home", None, Modifiers::none(), || None, |_| {});
        field.handle_key("delete", None, Modifiers::control(), || None, |_| {});
        assert_eq!(field.text, ".final.pdf");

        field.handle_key("v", None, Modifiers::control(), || Some("new\nname".into()), |_| {});
        assert_eq!(field.text, "newname.final.pdf");
    }
}
