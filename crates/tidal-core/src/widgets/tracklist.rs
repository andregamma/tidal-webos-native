//! Selection, scrolling and the focus highlight of a track list, plus the rows themselves.
//!
//! Liked songs and a collection page are the same list with a different header, so they share this
//! instead of keeping two copies of the scroll maths and the row layout.

use crate::anim::Smooth;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::model::Track;
use crate::text::fit_text;
use crate::{ui, Cx, H};

pub struct TrackList {
    /// Y of the first row, in logical px.
    top: f32,
    row_h: f32,
    len: usize,
    sel: usize,
    scroll: Smooth,
    hl_y: Smooth,
    /// Bottom space the list must stay clear of (the mini bar).
    inset: f32,
}

impl TrackList {
    pub fn new(top: f32, row_h: f32) -> Self {
        Self {
            top,
            row_h,
            len: 0,
            sel: 0,
            scroll: Smooth::new(0.0),
            hl_y: Smooth::new(0.0),
            inset: 0.0,
        }
    }

    /// New contents: back to the first row, with no scroll animation.
    pub fn set_len(&mut self, len: usize) {
        self.len = len;
        self.sel = 0;
        self.scroll.snap(0.0);
        self.hl_y.snap(0.0);
    }

    /// More rows were added at the end (the next batch): the selection and the scroll stay.
    pub fn grow(&mut self, len: usize) {
        self.len = len.max(self.len);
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

    pub fn up(&mut self) {
        self.sel = self.sel.saturating_sub(1);
        self.retarget();
    }

    /// Moves down; `false` when it was already on the last row (the caller hands focus to the bar).
    pub fn down(&mut self) -> bool {
        if self.sel + 1 >= self.len {
            return false;
        }
        self.sel += 1;
        self.retarget();
        true
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        if (px - self.inset).abs() > 0.5 {
            self.inset = px;
            self.retarget();
        }
    }

    pub fn inset(&self) -> f32 {
        self.inset
    }

    /// Move the first row (a header above it that grows or shrinks). Keeps the selection in view.
    pub fn set_top(&mut self, y: f32) {
        if (y - self.top).abs() > 0.01 {
            self.top = y;
            self.retarget();
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.scroll.update(dt);
        self.hl_y.update(dt);
    }

    /// Y of row `i` on screen.
    pub fn row_y(&self, i: usize) -> f32 {
        self.top + i as f32 * self.row_h - self.scroll.value
    }

    /// Whether row `i` is on screen (rows are culled before drawing).
    pub fn visible(&self, i: usize) -> bool {
        let y = self.row_y(i);
        y <= H && y + self.row_h >= self.top - 10.0
    }

    /// The focus highlight, drawn behind the rows.
    pub fn highlight(&self, left: f32, width: f32) -> Rect {
        Rect::new(left - 24.0, self.top + self.hl_y.value - self.scroll.value, width + 24.0, self.row_h - 8.0)
    }

    fn retarget(&mut self) {
        let view_h = H - self.top - 24.0 - self.inset;
        let top = self.sel as f32 * self.row_h;
        let cur = self.scroll.target;
        if top < cur {
            self.scroll.set(top);
        } else if top + self.row_h > cur + view_h {
            self.scroll.set(top + self.row_h - view_h);
        }
        self.hl_y.set(top);
    }
}

/// One row: cover, title, artist, album (when it says something) and duration, right-aligned to the
/// row's width. `x` is the left edge of the cover.
pub fn row(out: &mut DrawList, cx: &Cx, x: f32, y: f32, w: f32, tr: &Track, album: bool) {
    let t = &cx.theme;
    ui::cover(out, cx, Rect::new(x, y + 8.0, 76.0, 76.0), tr.id, tr.art.as_deref(), 160, 12.0);
    let title = fit_text(cx.m, &tr.title, 30.0, 640.0);
    out.text(x + 104.0, y + 12.0, 30.0, t.text, &title);
    let artist = fit_text(cx.m, &tr.artist, 24.0, 640.0);
    out.text(x + 104.0, y + 54.0, 24.0, t.text_dim, &artist);
    if album {
        let name = fit_text(cx.m, &tr.album, 26.0, 480.0);
        out.text(x + 860.0, y + 30.0, 26.0, t.text_dim, &name);
    }
    ui::text_right(out, cx.m, x + w - 24.0, y + 30.0, 26.0, t.text_dim, &ui::fmt_time(tr.duration));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(n: usize) -> TrackList {
        let mut l = TrackList::new(210.0, 104.0);
        l.set_len(n);
        l
    }

    #[test]
    fn down_stops_at_the_last_row() {
        let mut l = list(2);
        assert!(l.down());
        assert_eq!(l.selected(), 1);
        assert!(!l.down(), "the caller hands focus to the bar instead");
        assert_eq!(l.selected(), 1);
        l.up();
        assert_eq!(l.selected(), 0);
        l.up();
        assert_eq!(l.selected(), 0, "up does not wrap");
    }

    #[test]
    fn new_contents_start_at_the_top_again() {
        let mut l = list(10);
        for _ in 0..5 {
            l.down();
        }
        l.set_len(3);
        assert_eq!(l.selected(), 0);
        for _ in 0..30 {
            l.update(1.0 / 60.0);
        }
        assert_eq!(l.row_y(0), 210.0);
    }

    #[test]
    fn bottom_inset_keeps_the_selection_above_the_bar() {
        let mut l = list(30);
        for _ in 0..29 {
            l.down();
        }
        let without = l.scroll.target;
        l.set_bottom_inset(164.0);
        assert!((l.scroll.target - without - 164.0).abs() < 0.01);
    }

    #[test]
    fn rows_off_screen_are_not_visible() {
        let mut l = list(30);
        assert!(l.visible(0));
        assert!(!l.visible(29), "a row far below the viewport is culled");
        for _ in 0..29 {
            l.down();
        }
        for _ in 0..90 {
            l.update(1.0 / 60.0);
        }
        assert!(l.visible(29), "the selected row is scrolled into view");
        assert!(!l.visible(0), "and the first one leaves");
    }
}
