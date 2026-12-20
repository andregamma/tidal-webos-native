use super::Action;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::{
    ArtistPreview, ArtistRef, Collection, CollectionKind, CollectionPreview, CollectionRef, Track, TrackPage,
};
use crate::paging::Paging;
use crate::screens::sidebar::COLLAPSED_W;
use crate::text::fit_text;
use crate::widgets::tracklist::{self, TrackList};
use crate::{ui, Cx, H, W};

const LEFT: f32 = 168.0;
const HEADER_TOP: f32 = 78.0;
const COVER: f32 = 200.0;
const LIST_TOP: f32 = 340.0;
const ROW_H: f32 = 96.0;
/// The "Go to artist" button under an album's meta line, above the list.
const ARTIST_BTN_Y: f32 = HEADER_TOP + 158.0;
const ARTIST_BTN_H: f32 = 48.0;
const ARTIST_LABEL: &str = "Go to artist";

/// One page for the three kinds of collection. They look the same and behave the same; only the
/// backend that fills them differs (album, playlist, recommended mix).
pub struct CollectionScreen {
    /// Header taken from the card: drawn immediately, and never overwritten with an empty value.
    preview: Option<CollectionPreview>,
    tracks: Vec<Track>,
    meta: String,
    loading: bool,
    failed: Option<String>,
    list: TrackList,
    /// An album's artist, once loaded: the header gets a "Go to artist" button.
    artist: Option<ArtistRef>,
    /// That button has the focus (Up from the first track).
    on_artist: bool,
    /// The tracks after the first batch, loaded as the list is scrolled.
    paging: Paging,
}

impl Default for CollectionScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl CollectionScreen {
    pub fn new() -> Self {
        Self {
            preview: None,
            tracks: Vec::new(),
            meta: String::new(),
            loading: false,
            failed: None,
            list: TrackList::new(LIST_TOP, ROW_H),
            artist: None,
            on_artist: false,
            paging: Paging::default(),
        }
    }

    /// Open a page: the header from the card shows at once, the tracks are still loading.
    pub fn open(&mut self, preview: CollectionPreview) {
        self.preview = Some(preview);
        self.tracks.clear();
        self.meta.clear();
        self.loading = true;
        self.failed = None;
        self.list.set_len(0);
        self.artist = None;
        self.on_artist = false;
        self.paging = Paging::default();
    }

    /// Merge what the backend loaded. A field the service did not send (a header call that failed)
    /// keeps what the card gave the page.
    pub fn set_collection(&mut self, c: Collection) {
        if let Some(p) = self.preview.as_mut() {
            if !c.title.trim().is_empty() {
                p.title = c.title;
            }
            if !c.subtitle.trim().is_empty() {
                p.subtitle = c.subtitle;
            }
            if c.art.is_some() {
                p.art = c.art;
            }
        }
        self.meta = c.meta;
        self.tracks = c.tracks;
        self.artist = c.artist;
        self.loading = false;
        self.failed = None;
        self.paging = Paging::start(c.next);
        self.list.set_len(self.tracks.len());
    }

    /// A later batch of tracks. Only the one this page asked for is added (the same album stacked
    /// twice: the copy below did not ask).
    pub fn add_tracks(&mut self, page: TrackPage) {
        if self.loading || !self.paging.accept(page.offset, page.next) {
            return;
        }
        self.tracks.extend(page.tracks);
        self.list.grow(self.tracks.len());
    }

    /// The batch at `offset` failed: the page keeps what it has.
    pub fn tracks_failed(&mut self, offset: u32) {
        self.paging.failed(offset);
    }

    /// The next batch to ask for, once the selection nears the end of what is loaded.
    pub fn want_more(&mut self) -> Option<(CollectionRef, u32)> {
        if self.loading || self.failed.is_some() {
            return None;
        }
        let r = self.preview.as_ref()?.r.clone();
        self.paging.want(self.list.selected(), self.tracks.len()).map(|o| (r, o))
    }

    pub fn set_failed(&mut self, message: String) {
        self.loading = false;
        self.failed = Some(message);
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        self.list.set_bottom_inset(px);
    }

    /// Still waiting for the backend's answer.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The collection this page was opened for (backend answers are matched against it).
    pub fn showing(&self) -> Option<&CollectionRef> {
        self.preview.as_ref().map(|p| &p.r)
    }

    pub fn update(&mut self, dt: f32) {
        self.list.update(dt);
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        if self.preview.is_none() {
            return Action::None;
        }
        self.paging.resume();
        if self.on_artist {
            return match k {
                Key::Ok => self.artist.as_ref().map_or(Action::None, |a| Action::OpenArtist(ArtistPreview::from_ref(a))),
                Key::Down => {
                    self.on_artist = false;
                    Action::None
                }
                Key::Left => Action::FocusSidebar,
                Key::Back => Action::Back,
                _ => Action::None,
            };
        }
        if self.list.is_empty() {
            return match k {
                Key::Left => Action::FocusSidebar,
                Key::Back => Action::Back,
                Key::Down => Action::FocusBar,
                _ => Action::None,
            };
        }
        match k {
            Key::Up if self.list.selected() == 0 && self.artist.is_some() => self.on_artist = true,
            Key::Up => self.list.up(),
            // At the last loaded row with more on the way, Down waits for them instead of leaving.
            Key::Down => {
                if !self.list.down() && !self.paging.has_more() {
                    return Action::FocusBar;
                }
            }
            // The collection is a page pushed on top of another one: Back returns to it, while Left
            // goes to the sidebar like on every other content page.
            Key::Left => return Action::FocusSidebar,
            Key::Back => return Action::Back,
            // The empty page returned above, so there is always a list to hand over.
            Key::Ok => return Action::PlayFrom { tracks: self.tracks.clone(), index: self.list.selected() },
            _ => {}
        }
        Action::None
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let Some(p) = &self.preview else { return };
        let t = &cx.theme;

        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H - self.list.inset())));
        self.header(out, cx, p, content_focused);

        let list_w = W - LEFT - 96.0;
        out.clip(Some(Rect::new(
            COLLAPSED_W,
            LIST_TOP - 10.0,
            W - COLLAPSED_W,
            H - LIST_TOP + 10.0 - self.list.inset(),
        )));
        if let Some(msg) = &self.failed {
            out.text(LEFT, LIST_TOP + 32.0, 30.0, t.text, &fit_text(cx.m, msg, 30.0, list_w));
            out.text(LEFT, LIST_TOP + 80.0, 24.0, t.text_dim, "Back to go back");
            out.clip(None);
            return;
        }

        if self.tracks.is_empty() {
            if self.loading {
                let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
                for i in 0..6 {
                    let y = LIST_TOP + i as f32 * ROW_H;
                    out.rect(Rect::new(LEFT, y, list_w, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
                }
            } else {
                out.text(LEFT, LIST_TOP + 32.0, 30.0, t.text_dim, "No tracks");
            }
            out.clip(None);
            return;
        }

        if content_focused && !self.on_artist {
            out.rect(self.list.highlight(LEFT, list_w), t.surface_focus, 22.0);
        }
        // An album page does not repeat the album name on every row.
        let album_column = p.r.kind() != CollectionKind::Album;
        for (i, tr) in self.tracks.iter().enumerate() {
            if !self.list.visible(i) {
                continue;
            }
            tracklist::row(out, cx, LEFT, self.list.row_y(i), list_w, tr, album_column);
        }
        // The next batch is on its way: a pulsing row where it will appear.
        let n = self.tracks.len();
        if self.paging.loading() && self.list.visible(n) {
            let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
            out.rect(Rect::new(LEFT, self.list.row_y(n), list_w, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
        }
        out.clip(None);
    }

    fn header(&self, out: &mut DrawList, cx: &Cx, p: &CollectionPreview, content_focused: bool) {
        let t = &cx.theme;
        ui::cover(
            out,
            cx,
            Rect::new(LEFT, HEADER_TOP, COVER, COVER),
            p.art_seed,
            p.art.as_deref(),
            320,
            t.card_radius,
        );
        let x = LEFT + COVER + 44.0;
        let w = W - x - 96.0;
        let title = fit_text(cx.m, &p.title, 46.0, w);
        out.text(x, HEADER_TOP + 8.0, 46.0, t.text, &title);
        let subtitle = fit_text(cx.m, &p.subtitle, 26.0, w);
        out.text(x, HEADER_TOP + 72.0, 26.0, t.text_dim, &subtitle);
        if !self.meta.is_empty() {
            let meta = fit_text(cx.m, &self.meta, 22.0, w);
            out.text(x, HEADER_TOP + 116.0, 22.0, t.text_dim, &meta);
        }
        if self.artist.is_some() {
            // Inverted when focused, like the artist page's buttons.
            let focused = content_focused && self.on_artist;
            let (bg, fg) = if focused { (t.text, t.bg) } else { (t.surface_focus, t.text) };
            let r = Rect::new(x, ARTIST_BTN_Y, cx.m.text_width(ARTIST_LABEL, 24.0) + 56.0, ARTIST_BTN_H);
            out.rect(r, bg, ARTIST_BTN_H / 2.0);
            ui::text_centered(out, cx.m, r, 24.0, fg, ARTIST_LABEL);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CollectionRef;

    fn track(id: u64) -> Track {
        Track { id, title: format!("T{id}"), artist: "A".into(), album: "The album".into(), duration: 60.0, art: None, main_artist: None }
    }

    fn preview(r: CollectionRef) -> CollectionPreview {
        CollectionPreview { r, title: "From the card".into(), subtitle: "Artist".into(), art: None, art_seed: 1 }
    }

    #[test]
    fn up_from_the_first_track_reaches_the_album_artist() {
        let mut s = CollectionScreen::new();
        s.open(preview(CollectionRef::Album(9)));
        s.set_collection(Collection { artist: Some(ArtistRef { id: 5, name: "Ar".into() }), ..loaded(3) });
        s.on_key(Key::Down);
        s.on_key(Key::Up);
        assert!(matches!(s.on_key(Key::Ok), Action::PlayFrom { index: 0, .. }), "first Up only moved up the list");
        s.on_key(Key::Up);
        match s.on_key(Key::Ok) {
            Action::OpenArtist(a) => assert_eq!(a.id, 5),
            other => panic!("expected the artist page, got {other:?}"),
        }
        s.on_key(Key::Down);
        assert!(matches!(s.on_key(Key::Ok), Action::PlayFrom { index: 0, .. }));
    }

    #[test]
    fn a_playlist_has_no_artist_button() {
        let mut s = CollectionScreen::new();
        s.open(preview(CollectionRef::Album(9)));
        s.set_collection(loaded(3));
        s.on_key(Key::Up);
        assert!(matches!(s.on_key(Key::Ok), Action::PlayFrom { index: 0, .. }));
    }

    fn loaded(n: u64) -> Collection {
        Collection {
            title: String::new(),
            subtitle: String::new(),
            art: None,
            meta: format!("{n} tracks"),
            tracks: (0..n).map(track).collect(),
            artist: None,
            next: None,
        }
    }

    #[test]
    fn the_next_batch_is_asked_for_near_the_end_and_appended() {
        let mut s = CollectionScreen::default();
        let r = CollectionRef::Playlist("p".into());
        s.open(preview(r.clone()));
        s.set_collection(Collection { next: Some(100), ..loaded(98) });
        assert_eq!(s.want_more(), None);
        for _ in 0..90 {
            s.on_key(Key::Down);
        }
        assert_eq!(s.want_more(), Some((r.clone(), 100)));
        assert_eq!(s.want_more(), None, "asked once");
        s.add_tracks(TrackPage { offset: 100, tracks: (98..120).map(track).collect(), next: None, total: Some(120) });
        assert_eq!(s.tracks.len(), 120);
        assert_eq!(s.list.selected(), 90, "the selection stays where it was");
        for _ in 0..40 {
            s.on_key(Key::Down);
        }
        assert!(matches!(s.on_key(Key::Down), Action::FocusBar), "the list is complete");
    }

    fn texts(s: &CollectionScreen) -> Vec<String> {
        let mut list = DrawList::new();
        let theme = crate::theme::Theme::default();
        let cx = Cx { theme: &theme, m: &crate::text::MonoMetrics, images: &crate::images::NoImages, time: 0.0 };
        s.view(&mut list, &cx, true);
        list.cmds
            .iter()
            .filter_map(|c| if let crate::draw::Cmd::Text { text, .. } = c { Some(text.clone()) } else { None })
            .collect()
    }

    #[test]
    fn back_leaves_the_page_instead_of_going_to_the_sidebar() {
        let mut s = CollectionScreen::default();
        s.open(preview(CollectionRef::Album(1)));
        assert!(matches!(s.on_key(Key::Back), Action::Back));
        assert!(matches!(s.on_key(Key::Left), Action::FocusSidebar));
    }

    #[test]
    fn down_past_the_last_track_hands_focus_to_the_bar() {
        let mut s = CollectionScreen::default();
        s.open(preview(CollectionRef::Playlist("p".into())));
        s.set_collection(loaded(2));
        assert!(matches!(s.on_key(Key::Down), Action::None));
        assert!(matches!(s.on_key(Key::Down), Action::FocusBar));
        match s.on_key(Key::Ok) {
            Action::PlayFrom { tracks, index } => {
                assert_eq!(index, 1);
                assert_eq!(tracks.len(), 2, "the page hands over the list, not just the row");
                assert_eq!(tracks[index].id, 1);
            }
            other => panic!("expected a play-from action, got {other:?}"),
        }
    }

    /// A header call that failed: the header the page was opened with is the one it keeps.
    #[test]
    fn loading_never_erases_the_header_the_card_gave() {
        let mut s = CollectionScreen::default();
        s.open(preview(CollectionRef::Mix("m".into())));
        s.set_collection(loaded(3));
        let shown = texts(&s);
        assert!(shown.contains(&"From the card".to_string()), "{shown:?}");
        assert!(shown.contains(&"3 tracks".to_string()), "{shown:?}");
    }

    #[test]
    fn a_service_title_replaces_the_card_one() {
        let mut s = CollectionScreen::default();
        s.open(preview(CollectionRef::Album(1)));
        let mut c = loaded(1);
        c.title = "Real title".into();
        assert!(texts(&s).contains(&"From the card".to_string()));

        s.set_collection(c);
        assert!(texts(&s).contains(&"Real title".to_string()));
    }

    /// The album column only says something on a playlist or a mix.
    #[test]
    fn an_album_page_does_not_repeat_the_album_name() {
        let mut album = CollectionScreen::default();
        album.open(preview(CollectionRef::Album(1)));
        album.set_collection(loaded(1));
        assert!(!texts(&album).contains(&"The album".to_string()));

        let mut playlist = CollectionScreen::default();
        playlist.open(preview(CollectionRef::Playlist("p".into())));
        playlist.set_collection(loaded(1));
        assert!(texts(&playlist).contains(&"The album".to_string()));
    }

    #[test]
    fn frame_without_a_preview_draws_nothing() {
        let s = CollectionScreen::default();
        assert!(texts(&s).is_empty());
    }
}
