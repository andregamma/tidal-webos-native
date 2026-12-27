//! The on-screen keyboard of the Search page: a 6-column grid of letters and digits over a row of
//! wide keys (space, delete, clear). It only knows its focus and what a key means; the text belongs
//! to the screen.
//!
//! There are no accented keys: the service matches `coracao` and `coração` alike. A physical
//! keyboard types any character (`Key::Char`).

use crate::draw::DrawList;
use crate::geom::Rect;
use crate::{ui, Cx};

const COLS: usize = 6;
const CHARS: &str = "abcdefghijklmnopqrstuvwxyz1234567890";
const CHAR_ROWS: usize = CHARS.len() / COLS;
/// Columns one wide key spans.
const WIDE_SPAN: usize = 2;
const WIDE: [(&str, KeyPress); 3] =
    [("Space", KeyPress::Char(' ')), ("Delete", KeyPress::Erase), ("Clear", KeyPress::Clear)];

const KEY: f32 = 84.0;
const GAP: f32 = 10.0;
const PITCH: f32 = KEY + GAP;
pub const WIDTH: f32 = COLS as f32 * PITCH - GAP;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPress {
    Char(char),
    /// Delete the last character.
    Erase,
    /// Delete everything.
    Clear,
}

#[derive(Default)]
pub struct Keyboard {
    row: usize,
    /// Always a letter column: the wide row maps it to its key, so going down and up again returns
    /// to the same column.
    col: usize,
}

impl Keyboard {
    fn on_wide_row(&self) -> bool {
        self.row == CHAR_ROWS
    }

    /// `false` on the first column (the caller opens the sidebar).
    pub fn left(&mut self) -> bool {
        let step = if self.on_wide_row() { self.col % WIDE_SPAN + 1 } else { 1 };
        if self.col < step {
            return false;
        }
        self.col -= step;
        true
    }

    /// `false` on the last column (the caller moves to the results).
    pub fn right(&mut self) -> bool {
        let step = if self.on_wide_row() { WIDE_SPAN - self.col % WIDE_SPAN } else { 1 };
        if self.col + step >= COLS {
            return false;
        }
        self.col += step;
        true
    }

    pub fn up(&mut self) {
        self.row = self.row.saturating_sub(1);
    }

    /// `false` on the last row (the caller hands the focus to the mini bar).
    pub fn down(&mut self) -> bool {
        if self.on_wide_row() {
            return false;
        }
        self.row += 1;
        true
    }

    /// What OK types right now.
    pub fn press(&self) -> KeyPress {
        if self.on_wide_row() {
            return WIDE[self.col / WIDE_SPAN].1;
        }
        // ASCII only, so a byte is a character.
        KeyPress::Char(CHARS.as_bytes()[self.row * COLS + self.col] as char)
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, x: f32, y: f32, focused: bool) {
        let mut key = |r: Rect, on: bool, size: f32, label: &str| {
            let t = &cx.theme;
            let (bg, fg) = if on && focused { (t.accent, t.bg) } else { (t.surface, t.text) };
            out.rect(r, bg, 16.0);
            ui::text_centered(out, cx.m, r, size, fg, label);
        };
        for (i, c) in CHARS.chars().enumerate() {
            let (row, col) = (i / COLS, i % COLS);
            let r = Rect::new(x + col as f32 * PITCH, y + row as f32 * PITCH, KEY, KEY);
            key(r, row == self.row && col == self.col, 34.0, c.encode_utf8(&mut [0; 4]));
        }
        let wide_w = WIDE_SPAN as f32 * PITCH - GAP;
        for (i, (label, _)) in WIDE.iter().enumerate() {
            let r = Rect::new(x + (i * WIDE_SPAN) as f32 * PITCH, y + CHAR_ROWS as f32 * PITCH, wide_w, KEY);
            key(r, self.on_wide_row() && i == self.col / WIDE_SPAN, 28.0, label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_over_letters_and_reports_the_edges() {
        let mut k = Keyboard::default();
        assert_eq!(k.press(), KeyPress::Char('a'));
        assert!(!k.left());
        for _ in 0..5 {
            assert!(k.right());
        }
        assert_eq!(k.press(), KeyPress::Char('f'));
        assert!(!k.right());
        assert!(k.down());
        assert_eq!(k.press(), KeyPress::Char('l'));
        k.up();
        k.up();
        assert_eq!(k.press(), KeyPress::Char('f'), "up stops at the first row");
    }

    #[test]
    fn the_wide_row_moves_key_by_key() {
        let mut k = Keyboard::default();
        k.right();
        for _ in 0..CHAR_ROWS {
            assert!(k.down());
        }
        assert!(!k.down());
        assert_eq!(k.press(), KeyPress::Char(' '));
        assert!(k.right());
        assert_eq!(k.press(), KeyPress::Erase);
        assert!(k.right());
        assert_eq!(k.press(), KeyPress::Clear);
        assert!(!k.right());
        assert!(k.left());
        assert_eq!(k.press(), KeyPress::Erase);
        assert!(k.left());
        assert_eq!(k.press(), KeyPress::Char(' '));
        assert!(!k.left());
    }
}
