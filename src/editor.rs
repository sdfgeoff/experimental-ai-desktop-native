//! Small UTF-8 editor shared by the native composer and source inspector.
#[derive(Default, Debug)]
pub struct Editor {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
}
impl Editor {
    pub fn set(&mut self, text: String) {
        self.text = text;
        self.cursor = self.text.len();
        self.anchor = None;
    }
    pub fn selection(&self) -> std::ops::Range<usize> {
        let a = self.anchor.unwrap_or(self.cursor);
        a.min(self.cursor)..a.max(self.cursor)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }
    pub fn position(&mut self, mut at: usize, extend: bool) {
        at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        if extend {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = at;
    }
    pub fn insert(&mut self, s: &str) {
        let range = self.selection();
        self.cursor = range.start + s.len();
        self.text.replace_range(range, s);
        self.anchor = None;
    }
    /// Insert a finished speech segment at the current selection, preserving typed text.
    pub fn dictate(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let range = self.selection();
        let before = self.text[..range.start].chars().next_back();
        let after = self.text[range.end..].chars().next();
        let prefix = if before.is_some_and(|c| !c.is_whitespace()) {
            " "
        } else {
            ""
        };
        let suffix = if after.is_some_and(|c| !c.is_whitespace()) {
            " "
        } else {
            ""
        };
        self.insert(&format!("{prefix}{text}{suffix}"));
    }
    pub fn backspace(&mut self) {
        if self.selection().is_empty() && self.cursor > 0 {
            self.anchor = Some(self.text[..self.cursor].char_indices().last().unwrap().0);
        }
        self.insert("");
    }
    pub fn delete(&mut self) {
        if self.selection().is_empty() && self.cursor < self.text.len() {
            self.anchor =
                Some(self.cursor + self.text[self.cursor..].chars().next().unwrap().len_utf8());
        }
        self.insert("");
    }
    pub fn horizontal(&mut self, right: bool, extend: bool) {
        if !extend && !self.selection().is_empty() {
            self.position(
                if right {
                    self.selection().end
                } else {
                    self.selection().start
                },
                false,
            );
            return;
        }
        let next = if right {
            self.text[self.cursor..]
                .chars()
                .next()
                .map(|c| self.cursor + c.len_utf8())
                .unwrap_or(self.cursor)
        } else {
            self.text[..self.cursor]
                .char_indices()
                .last()
                .map(|(i, _)| i)
                .unwrap_or(0)
        };
        self.position(next, extend);
    }
    pub fn line_edge(&mut self, end: bool, extend: bool) {
        let at = if end {
            self.cursor
                + self.text[self.cursor..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.cursor)
        } else {
            self.text[..self.cursor]
                .rfind('\n')
                .map(|i| i + 1)
                .unwrap_or(0)
        };
        self.position(at, extend);
    }
    pub fn vertical(&mut self, down: bool, extend: bool) {
        let start = self.text[..self.cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let col = self.text[start..self.cursor].chars().count();
        let target = if down {
            let Some(end) = self.text[self.cursor..].find('\n') else {
                return;
            };
            self.cursor + end + 1
        } else {
            if start == 0 {
                return;
            }
            self.text[..start - 1]
                .rfind('\n')
                .map(|i| i + 1)
                .unwrap_or(0)
        };
        let line = self.text[target..].split('\n').next().unwrap_or("");
        let bytes = line.chars().take(col).map(char::len_utf8).sum::<usize>();
        self.position(target + bytes, extend);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dictation_preserves_typed_text_and_unicode_selection() {
        let mut e = Editor::default();
        e.insert("café tail");
        e.position(5, false);
        e.dictate("Hello.");
        assert_eq!(e.text, "café Hello. tail");
        e.dictate("Next.");
        assert_eq!(e.text, "café Hello. Next. tail");
        e.position(0, false);
        e.position(5, true);
        e.dictate("Replacement");
        assert_eq!(e.text, "Replacement Hello. Next. tail");
        e.dictate("  ");
        assert_eq!(e.text, "Replacement Hello. Next. tail");
    }
    #[test]
    fn unicode_selection_and_deletion() {
        let mut e = Editor::default();
        e.insert("aé→b");
        e.horizontal(false, false);
        e.backspace();
        assert_eq!(e.text, "aéb");
        e.horizontal(false, true);
        assert_eq!(e.selected(), "é");
        e.insert("ø");
        assert_eq!(e.text, "aøb");
        e.delete();
        assert_eq!(e.text, "aø");
    }
    #[test]
    fn line_navigation_and_select_all() {
        let mut e = Editor::default();
        e.insert("one\ntwø\nthree");
        e.position(2, false);
        e.vertical(true, false);
        assert_eq!(e.cursor, 6);
        e.line_edge(true, true);
        assert_eq!(e.selected(), "ø");
        e.position(0, false);
        e.position(e.text.len(), true);
        assert_eq!(e.selected(), e.text);
    }
}
