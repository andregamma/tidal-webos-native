use super::Action;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::Track;
use crate::screens::sidebar::COLLAPSED_W;
use crate::widgets::tracklist::{self, TrackList};
use crate::{Cx, H, W};

const LEFT: f32 = 168.0;
const LIST_TOP: f32 = 210.0;
const ROW_H: f32 = 104.0;

pub struct LikedScreen {
    tracks: Vec<Track>,
    list: TrackList,
}

impl Default for LikedScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl LikedScreen {
    pub fn new() -> Self {
        Self { tracks: Vec::new(), list: TrackList::new(LIST_TOP, ROW_H) }
    }

    pub fn set_tracks(&mut self, tracks: Vec<Track>) {
        self.list.set_len(tracks.len());
        self.tracks = tracks;
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        self.list.set_bottom_inset(px);
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        match k {
            Key::Up => self.list.up(),
            Key::Down => {
                if !self.list.down() {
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
        out.text(LEFT, 148.0, 28.0, t.text_dim, &format!("{} tracks", self.tracks.len()));

        let list_w = W - LEFT - 96.0;
        out.clip(Some(Rect::new(COLLAPSED_W, LIST_TOP - 10.0, W - COLLAPSED_W, H - LIST_TOP + 10.0 - self.list.inset())));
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
        out.clip(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracks(n: u64) -> Vec<Track> {
        (0..n).map(|i| Track { id: i, title: "t".into(), artist: "a".into(), album: "b".into(), duration: 60.0, art: None, main_artist: None }).collect()
    }

    #[test]
    fn down_past_the_last_track_hands_focus_to_the_bar() {
        let mut l = LikedScreen::default();
        l.set_tracks(tracks(2));
        assert!(matches!(l.on_key(Key::Down), Action::None));
        assert!(matches!(l.on_key(Key::Down), Action::FocusBar));
        match l.on_key(Key::Ok) {
            Action::Play(t) => assert_eq!(t.id, 1, "OK plays the last row it reached"),
            other => panic!("expected a play action, got {other:?}"),
        }
    }
}
