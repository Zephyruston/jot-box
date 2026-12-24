//! Multiline editor buffer backed by `tui_textarea::TextArea`.

use tui_textarea::{CursorMove, TextArea};

use crate::model::MoveDir;

pub struct EditBuffer {
    textarea: TextArea<'static>,
}

impl EditBuffer {
    /// Create a buffer pre-filled with `initial` (empty string starts one blank line).
    pub fn new(initial: &str) -> Self {
        let lines: Vec<String> = initial.split('\n').map(str::to_owned).collect();
        Self {
            textarea: TextArea::new(lines),
        }
    }

    /// Current text with lines joined by `\n`.
    pub fn text(&self) -> String {
        self.textarea.lines().join("\n")
    }

    /// Compare the current buffer text with the text it was opened with.
    pub fn is_dirty(&self, original: &str) -> bool {
        self.text() != original
    }

    pub fn insert_char(&mut self, c: char) {
        self.textarea.insert_char(c);
    }

    pub fn newline(&mut self) {
        self.textarea.insert_newline();
    }

    pub fn backspace(&mut self) {
        let _ = self.textarea.delete_char();
    }

    pub fn delete(&mut self) {
        let _ = self.textarea.delete_next_char();
    }

    /// Move the cursor; PageUp/PageDown move a fixed five lines (12 §5 contract).
    pub fn move_cursor(&mut self, dir: MoveDir) {
        match dir {
            MoveDir::Up => self.textarea.move_cursor(CursorMove::Up),
            MoveDir::Down => self.textarea.move_cursor(CursorMove::Down),
            MoveDir::Left => self.textarea.move_cursor(CursorMove::Back),
            MoveDir::Right => self.textarea.move_cursor(CursorMove::Forward),
            MoveDir::First => self.textarea.move_cursor(CursorMove::Top),
            MoveDir::Last => self.textarea.move_cursor(CursorMove::Bottom),
            MoveDir::PageUp => {
                for _ in 0..5 {
                    self.textarea.move_cursor(CursorMove::Up);
                }
            }
            MoveDir::PageDown => {
                for _ in 0..5 {
                    self.textarea.move_cursor(CursorMove::Down);
                }
            }
        }
    }

    pub fn home(&mut self) {
        self.textarea.move_cursor(CursorMove::Head);
    }

    pub fn end(&mut self) {
        self.textarea.move_cursor(CursorMove::End);
    }

    pub fn cursor(&self) -> (usize, usize) {
        self.textarea.cursor()
    }

    /// Character count using the same trimmed scope as `IdeaDraft` validation.
    pub fn char_count(&self) -> usize {
        self.text().trim().chars().count()
    }

    pub fn textarea(&self) -> &TextArea<'static> {
        &self.textarea
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_and_edit_operations() {
        let mut buffer = EditBuffer::new("");
        assert_eq!(buffer.text(), "");
        buffer.insert_char('灵');
        buffer.insert_char('感');
        buffer.newline();
        buffer.insert_char('x');
        assert_eq!(buffer.text(), "灵感\nx");
        assert_eq!(buffer.char_count(), 4);
        assert!(buffer.is_dirty(""));
        buffer.backspace();
        assert_eq!(buffer.text(), "灵感\n");
        buffer.delete();
        assert_eq!(buffer.text(), "灵感\n");
    }

    #[test]
    fn move_cursor_and_home_end() {
        let mut buffer = EditBuffer::new("abc\ndef");
        buffer.end();
        buffer.insert_char('!');
        assert_eq!(buffer.text(), "abc!\ndef");
        buffer.home();
        buffer.move_cursor(MoveDir::Down);
        buffer.insert_char('?');
        assert_eq!(buffer.text(), "abc!\n?def");
        buffer.move_cursor(MoveDir::Right);
        buffer.move_cursor(MoveDir::Left);
        buffer.move_cursor(MoveDir::Up);
        let _ = buffer.cursor();
        buffer.move_cursor(MoveDir::First);
        buffer.move_cursor(MoveDir::Last);
        buffer.move_cursor(MoveDir::PageUp);
        buffer.move_cursor(MoveDir::PageDown);
        assert_eq!(buffer.text(), "abc!\n?def");
    }

    #[test]
    fn dirty_detection_compares_exact_text() {
        let buffer = EditBuffer::new("hello");
        assert!(!buffer.is_dirty("hello"));
        assert!(buffer.is_dirty("hello "));
    }

    #[test]
    fn char_count_ignores_surrounding_whitespace_like_validation() {
        assert_eq!(EditBuffer::new("  灵感\n想法  ").char_count(), 5);
        assert_eq!(EditBuffer::new("   \n ").char_count(), 0);
    }

    #[test]
    fn trailing_newline_roundtrip_and_empty_buffer_delete_are_safe() {
        let buffer = EditBuffer::new("a\n");
        assert_eq!(buffer.text(), "a\n");
        assert!(!buffer.is_dirty("a\n"));
        assert_eq!(buffer.char_count(), 1);

        let mut empty = EditBuffer::new("");
        empty.backspace();
        empty.delete();
        assert_eq!(empty.text(), "");
        assert!(!empty.is_dirty(""));

        let mut lines = EditBuffer::new("ab\ncd");
        lines.move_cursor(MoveDir::Up);
        lines.home();
        lines.backspace();
        assert_eq!(lines.text(), "ab\ncd");
        lines.end();
        lines.delete();
        assert_eq!(lines.text(), "abcd");
    }

    #[test]
    fn line_boundary_backspace_and_delete_join_lines() {
        let mut buffer = EditBuffer::new("ab\ncd");
        buffer.move_cursor(MoveDir::Down);
        buffer.home();
        buffer.backspace();
        assert_eq!(buffer.text(), "abcd");
        buffer.home();
        buffer.backspace();
        assert_eq!(buffer.text(), "abcd");

        let mut forward = EditBuffer::new("ab\ncd");
        forward.end();
        forward.delete();
        assert_eq!(forward.text(), "abcd");
        forward.end();
        forward.delete();
        assert_eq!(forward.text(), "abcd");
    }

    #[test]
    fn cursor_tracks_cjk_newlines_and_movement() {
        let mut buffer = EditBuffer::new("灵感");
        assert_eq!(buffer.cursor(), (0, 0));
        buffer.end();
        assert_eq!(buffer.cursor(), (0, 2));
        buffer.newline();
        buffer.insert_char('想');
        assert_eq!(buffer.cursor(), (1, 1));
        buffer.home();
        assert_eq!(buffer.cursor(), (1, 0));
        buffer.move_cursor(MoveDir::Up);
        assert_eq!(buffer.cursor(), (0, 0));
        buffer.move_cursor(MoveDir::Last);
        assert_eq!(buffer.cursor(), (1, 0));
    }
}
