use super::Action;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::{Track, TrackPage};
use crate::paging::Paging;
use crate::screens::sidebar::COLLAPSED_W;
use crate::widgets::tracklist::{self, TrackList};
use crate::{Cx, H, W};

const LEFT: f32 = 168.0;
const LIST_TOP: f32 = 210.0;
const ROW_H: f32 = 104.0;

pub struct LikedScreen {
    tracks: Vec<Track>,
    list: TrackList,
    /// The first batch has arrived (an empty list then means no liked songs, not loading).
    loaded: bool,
    /// The service's count of liked songs, when it gave one.
    total: Option<u64>,
    paging: Paging,
}

impl Default for LikedScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl LikedScreen {
    pub fn new() -> Self {
        Self {
            tracks: Vec::new(),
            list: TrackList::new(LIST_TOP, ROW_H),
            loaded: false,
            total: None,
            paging: Paging::default(),
        }
    }

    /// A batch from the backend. The first one (offset 0) replaces the list, as on a new sign-in;
    /// a later one is added only if this page asked for it.
    pub fn add_page(&mut self, page: TrackPage) {
        if page.offset == 0 {
            self.tracks = page.tracks;
            self.paging = Paging::start(page.next);
            self.loaded = true;
            self.list.set_len(self.tracks.len());
        } else if self.paging.accept(page.offset, page.next) {
            self.tracks.extend(page.tracks);
            self.list.grow(self.tracks.len());
        } else {
            return;
        }
        self.total = page.total.or(self.total);
    }

    /// The batch at `offset` failed; the list keeps what it has.
    pub fn page_failed(&mut self, offset: u32) {
        self.paging.failed(offset);
    }

    /// The offset of the next batch, once the selection nears the end of what is loaded. Asked
    /// once per batch: the app sends it to the backend.
    pub fn want_more(&mut self) -> Option<u32> {
        if !self.loaded {
            return None;
        }
        self.paging.want(self.list.selected(), self.tracks.len())
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        self.list.set_bottom_inset(px);
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        self.paging.resume();
        match k {
            Key::Up => self.list.up(),
            // At the last loaded row with more on the way, Down waits for them instead of leaving.
            Key::Down => {
                if !self.list.down() && !self.paging.has_more() {
                    return Action::FocusBar;
                }
            }
            Key::Left | Key::Back => return Action::FocusSidebar,
            Key::Ok => {
                if let Some(t) = self.tracks.get(self.list.selected()) {
                    return Action::Play(t.clone());
                }
            }
            _ => {}
        }
        Action::None
    }

    pub fn update(&mut self, dt: f32) {
        self.list.update(dt);
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let t = &cx.theme;
        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H)));
        out.text(LEFT, 70.0, 56.0, t.text, "Liked songs");
        if self.loaded {
            // The service's count: the rows arrive in batches as the list is scrolled.
            let count = self.total.unwrap_or(self.tracks.len() as u64).max(self.tracks.len() as u64);
            out.text(LEFT, 148.0, 28.0, t.text_dim, &format!("{count} tracks"));
        }

        let list_w = W - LEFT - 96.0;
        out.clip(Some(Rect::new(COLLAPSED_W, LIST_TOP - 10.0, W - COLLAPSED_W, H - LIST_TOP + 10.0 - self.list.inset())));
        if self.tracks.is_empty() && self.loaded {
            out.text(LEFT, LIST_TOP + 32.0, 30.0, t.text_dim, "No liked songs");
            out.clip(None);
            return;
        }
        if self.tracks.is_empty() {
            let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
            for i in 0..6 {
                let y = LIST_TOP + i as f32 * ROW_H;
                out.rect(Rect::new(LEFT, y, list_w, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
            }
            out.clip(None);
            return;
        }

        if content_focused {
            out.rect(self.list.highlight(LEFT, list_w), t.surface_focus, 22.0);
        }
        for (i, tr) in self.tracks.iter().enumerate() {
            if !self.list.visible(i) {
                continue;
            }
            tracklist::row(out, cx, LEFT, self.list.row_y(i), list_w, tr, true);
        }
        // The next batch is on its way: a pulsing row where it will appear.
        let n = self.tracks.len();
        if self.paging.loading() && self.list.visible(n) {
            let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
            out.rect(Rect::new(LEFT, self.list.row_y(n), list_w, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
        }
        out.clip(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: u64) -> Vec<Track> {
        (0..n).map(|i| Track { id: i, title: "t".into(), artist: "a".into(), album: "b".into(), duration: 60.0, art: None, main_artist: None }).collect()
    }

    fn page(offset: u32, ids: std::ops::Range<u64>, next: Option<u32>) -> TrackPage {
        let tracks = ids.map(|i| Track { id: i, ..tracks(1).remove(0) }).collect();
        TrackPage { offset, tracks, next, total: Some(250) }
    }

    #[test]
    fn down_past_the_last_track_hands_focus_to_the_bar() {
        let mut l = LikedScreen::default();
        l.add_page(TrackPage { offset: 0, tracks: tracks(2), next: None, total: Some(2) });
        assert!(matches!(l.on_key(Key::Down), Action::None));
        assert!(matches!(l.on_key(Key::Down), Action::FocusBar));
        match l.on_key(Key::Ok) {
            Action::Play(t) => assert_eq!(t.id, 1, "OK plays the last row it reached"),
            other => panic!("expected a play action, got {other:?}"),
        }
    }

    /// A first batch of 97 (three of the 100 asked for were unavailable) is not the end of the list.
    #[test]
    fn a_short_batch_still_leads_to_the_next_one() {
        let mut l = LikedScreen::default();
        l.add_page(page(0, 0..97, Some(100)));
        assert_eq!(l.want_more(), None, "the selection is at the top");
        for _ in 0..80 {
            l.on_key(Key::Down);
        }
        assert_eq!(l.want_more(), Some(100));
        assert_eq!(l.want_more(), None, "asked once");
        l.add_page(page(100, 97..195, Some(200)));
        assert_eq!(l.tracks.len(), 195);
        l.add_page(page(100, 97..195, Some(200)));
        assert_eq!(l.tracks.len(), 195, "a batch nobody asked for is ignored");
    }

    #[test]
    fn a_new_first_batch_replaces_the_list() {
        let mut l = LikedScreen::default();
        l.add_page(page(0, 0..100, Some(100)));
        l.add_page(page(0, 500..510, None));
        assert_eq!(l.tracks.len(), 10);
        assert_eq!(l.tracks[0].id, 500);
    }
}
