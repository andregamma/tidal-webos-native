//! Selection, vertical scrolling and focus animation of a grid of cards (an artist's albums,
//! singles...). The cells are drawn by the caller with `widgets::card`.

use crate::anim::Smooth;
use crate::geom::Rect;
use crate::widgets::card;
use crate::H;

pub struct CardGrid {
    /// Y of the first row and X of the first column, in logical px.
    top: f32,
    left: f32,
    cols: usize,
    size: f32,
    gap: f32,
    len: usize,
    sel: usize,
    scroll: Smooth,
    /// Per-cell focus animation 0..1 (drives the ring and the scale).
    focus: Vec<Smooth>,
    /// Bottom space the grid must stay clear of (the mini bar).
    inset: f32,
}

impl CardGrid {
    pub fn new(left: f32, top: f32, cols: usize, size: f32, gap: f32) -> Self {
        Self {
            top,
            left,
            cols: cols.max(1),
            size,
            gap,
            len: 0,
            sel: 0,
            scroll: Smooth::new(0.0),
            focus: Vec::new(),
            inset: 0.0,
        }
    }

    /// New contents: back to the first cell, with no scroll animation.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        self.sel = 0;
        self.focus = vec![Smooth::new(0.0); len];
        self.scroll.snap(0.0);
        self.retarget(true);
    }

    /// More cells were added at the end (the next batch): the selection and the scroll stay.
    pub fn grow(&mut self, len: usize) {
        self.len = len.max(self.len);
        self.focus.resize(self.len, Smooth::new(0.0));
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn selected(&self) -> usize {
        self.sel
    }

    fn pitch(&self) -> f32 {
        self.size + card::TEXT_H + self.gap
    }

    fn rows(&self) -> usize {
        self.len.div_ceil(self.cols)
    }

    /// `false` when already on the first row (the caller moves the focus up, out of the grid).
    pub fn up(&mut self) -> bool {
        if self.sel < self.cols {
            return false;
        }
        self.sel -= self.cols;
        self.retarget(false);
        true
    }

    /// `false` when already on the last row. From a row above it, Down lands on the last cell if the
    /// one straight below does not exist.
    pub fn down(&mut self) -> bool {
        if self.sel / self.cols + 1 >= self.rows() {
            return false;
        }
        self.sel = (self.sel + self.cols).min(self.len - 1);
        self.retarget(false);
        true
    }

    /// `false` on the first column (the caller hands the focus to the sidebar).
    pub fn left(&mut self) -> bool {
        if self.sel.is_multiple_of(self.cols) {
            return false;
        }
        self.sel -= 1;
        self.retarget(false);
        true
    }

    pub fn right(&mut self) {
        if self.sel % self.cols + 1 < self.cols && self.sel + 1 < self.len {
            self.sel += 1;
            self.retarget(false);
        }
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        if (px - self.inset).abs() > 0.5 {
            self.inset = px;
            self.retarget(false);
        }
    }

    /// Move the first row (a header above it that grows or shrinks). Keeps the selection in view.
    pub fn set_top(&mut self, y: f32) {
        if (y - self.top).abs() > 0.01 {
            self.top = y;
            self.retarget(false);
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.scroll.update(dt);
        for f in &mut self.focus {
            f.update(dt);
        }
    }

    /// Artwork square of cell `i` on screen.
    pub fn cell(&self, i: usize) -> Rect {
        let (r, c) = (i / self.cols, i % self.cols);
        Rect::new(
            self.left + c as f32 * (self.size + self.gap),
            self.top + r as f32 * self.pitch() - self.scroll.value,
            self.size,
            self.size,
        )
    }

    /// Whether cell `i` is on screen (cells are culled before drawing).
    pub fn visible(&self, i: usize) -> bool {
        let r = self.cell(i);
        r.y <= H && r.y + self.pitch() >= self.top - 20.0
    }

    pub fn focus(&self, i: usize) -> f32 {
        self.focus.get(i).map_or(0.0, |f| f.value)
    }

    fn retarget(&mut self, snap: bool) {
        let view_h = H - self.top - self.inset;
        let row_top = (self.sel / self.cols) as f32 * self.pitch();
        let cur = self.scroll.target;
        if row_top < cur {
            self.scroll.set(row_top);
        } else if row_top + self.pitch() > cur + view_h {
            self.scroll.set(row_top + self.pitch() - view_h);
        }
        for (i, f) in self.focus.iter_mut().enumerate() {
            f.set(if i == self.sel { 1.0 } else { 0.0 });
            if snap {
                f.snap(f.target);
            }
        }
        if snap {
            self.scroll.snap(self.scroll.target);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: usize) -> CardGrid {
        let mut g = CardGrid::new(168.0, 400.0, 4, 232.0, 32.0);
        g.set_len(n);
        g
    }

    #[test]
    fn moves_within_rows_and_columns_and_reports_the_edges() {
        let mut g = grid(10); // rows: 0..4, 4..8, 8..10
        assert!(!g.left(), "first column: the caller goes to the sidebar");
        assert!(!g.up(), "first row: the caller goes to the tabs");
        g.right();
        g.right();
        g.right();
        g.right();
        assert_eq!(g.selected(), 3, "right stops at the end of the row");
        assert!(g.down());
        assert_eq!(g.selected(), 7);
        assert!(g.down());
        assert_eq!(g.selected(), 9, "lands on the last cell when the one below is missing");
        assert!(!g.down(), "last row: the caller goes to the mini bar");
        assert!(g.up());
        assert_eq!(g.selected(), 5);
        assert!(g.left());
        assert_eq!(g.selected(), 4);
    }

    #[test]
    fn the_selected_row_is_scrolled_into_view() {
        let mut g = grid(40);
        for _ in 0..9 {
            g.down();
        }
        for _ in 0..120 {
            g.update(1.0 / 60.0);
        }
        let sel = g.selected();
        assert!(g.visible(sel));
        assert!(g.cell(sel).bottom() <= H, "the selected artwork is fully on screen");
        assert!(!g.visible(0), "the first row has left");
    }

    #[test]
    fn growing_keeps_the_selection() {
        let mut g = grid(8);
        g.down();
        g.right();
        g.grow(12);
        assert_eq!((g.len(), g.selected()), (12, 5));
        assert!(g.down());
        assert_eq!(g.selected(), 9);
    }

    #[test]
    fn an_empty_grid_never_moves() {
        let mut g = grid(0);
        assert!(!g.down());
        assert!(!g.up());
        g.right();
        assert_eq!(g.selected(), 0);
    }
}
