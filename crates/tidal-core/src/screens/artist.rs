//! The artist page: portrait, name and actions on top, then tabs (Popular, Albums, EPs & Singles,
//! Appears on, About) over the tab's content.
//!
//! Remote: the page has three bands, top to bottom: the action buttons, the tab row and the
//! content. Up/Down move between them; Left/Right move inside one. A tab shows as soon as it has the
//! focus (no OK needed, the usual TV pattern). Left on the first item of a band opens the sidebar,
//! Back returns to the page below (the artist page is stacked like a collection).
//!
//! The header collapses once the focus moves past the first row of the content (or the biography
//! scrolls): the portrait shrinks beside the name, the roles and buttons fade out and the tabs and
//! content move up into the room. Going back to the first row, the tabs or the buttons expands it.
//! Text keeps its size while it moves: the glyph atlas is keyed by size, so animating it would
//! rasterise every glyph again on each frame.

use super::Action;
use crate::anim::Smooth;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::{Artist, ArtistPreview, Card, CollectionPreview, CollectionRef, Track};
use crate::screens::sidebar::COLLAPSED_W;
use crate::text::{fit_text, wrap_text};
use crate::widgets::card;
use crate::widgets::cardgrid::CardGrid;
use crate::widgets::tracklist::{self, TrackList};
use crate::{ui, Cx, H, W};
use std::cell::{Cell, OnceCell};

const LEFT: f32 = 168.0;
const HEADER_TOP: f32 = 70.0;
const PORTRAIT: f32 = 200.0;
const BUTTONS_Y: f32 = 214.0;
const BUTTON_H: f32 = 60.0;
const TABS_Y: f32 = 318.0;
const CONTENT_TOP: f32 = 400.0;
// The collapsed header: a small portrait beside the name, the tabs right under it.
const COMPACT_TOP: f32 = 36.0;
const COMPACT_PORTRAIT: f32 = 88.0;
const COMPACT_TABS_Y: f32 = 150.0;
const COMPACT_CONTENT_TOP: f32 = 232.0;
/// The grids start a little below the content top (room for the focus ring).
const GRID_PAD: f32 = 8.0;
const ROW_H: f32 = 96.0;
const GRID_COLS: usize = 6;
const GRID_CARD: f32 = 232.0;
const GRID_GAP: f32 = 32.0;
const BIO_SIZE: f32 = 28.0;
const BIO_LINE: f32 = 44.0;
/// Lines Up/Down scroll the biography by.
const BIO_STEP: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Popular,
    Albums,
    Singles,
    AppearsOn,
    About,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Tab::Popular => "Popular",
            Tab::Albums => "Albums",
            Tab::Singles => "EPs & Singles",
            Tab::AppearsOn => "Appears on",
            Tab::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Play,
    Radio,
}

impl Button {
    fn label(self) -> &'static str {
        match self {
            Button::Play => "Play",
            // The service's name for the artist mix ("Artist Radio" in its own apps).
            Button::Radio => "Artist radio",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Band {
    Buttons,
    Tabs,
    Content,
}

pub struct ArtistScreen {
    /// Header from whatever opened the page: drawn at once, replaced by the loaded one.
    preview: Option<ArtistPreview>,
    artist: Option<Artist>,
    loading: bool,
    failed: Option<String>,
    /// Tabs with something in them, in display order.
    tabs: Vec<Tab>,
    tab: usize,
    buttons: Vec<Button>,
    button: usize,
    band: Band,
    top: TrackList,
    albums: CardGrid,
    singles: CardGrid,
    appears_on: CardGrid,
    /// First biography line on screen.
    bio_line: usize,
    /// The biography wrapped to the page width (needs the font, so done once in `view`).
    bio_wrapped: OnceCell<Vec<String>>,
    /// How far the biography can scroll, learnt when it is wrapped.
    bio_max: Cell<usize>,
    /// Underline under the focused tab: x and width.
    tab_x: Smooth,
    tab_w: Smooth,
    /// 0 = full header, 1 = collapsed.
    collapse: Smooth,
}

impl Default for ArtistScreen {
    fn default() -> Self {
        Self::new()
    }
}

impl ArtistScreen {
    pub fn new() -> Self {
        let grid = || CardGrid::new(LEFT, CONTENT_TOP + GRID_PAD, GRID_COLS, GRID_CARD, GRID_GAP);
        Self {
            preview: None,
            artist: None,
            loading: false,
            failed: None,
            tabs: Vec::new(),
            tab: 0,
            buttons: Vec::new(),
            button: 0,
            band: Band::Tabs,
            top: TrackList::new(CONTENT_TOP, ROW_H),
            albums: grid(),
            singles: grid(),
            appears_on: grid(),
            bio_line: 0,
            bio_wrapped: OnceCell::new(),
            bio_max: Cell::new(0),
            tab_x: Smooth::new(LEFT),
            tab_w: Smooth::new(0.0),
            collapse: Smooth::new(0.0),
        }
    }

    /// Open a page: the header from the card shows at once, the rest is still loading.
    pub fn open(&mut self, preview: ArtistPreview) {
        *self = Self::new();
        self.preview = Some(preview);
        self.loading = true;
    }

    /// Still waiting for the backend's answer.
    pub fn is_loading(&self) -> bool {
        self.loading
    }

    /// The load failed (the page shows the message).
    pub fn is_failed(&self) -> bool {
        self.failed.is_some()
    }

    /// The artist this page was opened for (backend answers are matched against it).
    pub fn showing(&self) -> Option<u64> {
        self.preview.as_ref().map(|p| p.id)
    }

    pub fn set_artist(&mut self, a: Artist) {
        if let Some(p) = self.preview.as_mut() {
            if !a.name.trim().is_empty() {
                p.name = a.name.clone();
            }
            if a.art.is_some() {
                p.art = a.art.clone();
            }
        }
        self.tabs = [
            (Tab::Popular, !a.top.is_empty()),
            (Tab::Albums, !a.albums.is_empty()),
            (Tab::Singles, !a.singles.is_empty()),
            (Tab::AppearsOn, !a.appears_on.is_empty()),
            (Tab::About, a.about.as_ref().is_some_and(|b| !b.bio.is_empty() || !b.links.is_empty())),
        ]
        .into_iter()
        .filter_map(|(t, has)| has.then_some(t))
        .collect();
        self.buttons = [(Button::Play, !a.top.is_empty()), (Button::Radio, a.mix.is_some())]
            .into_iter()
            .filter_map(|(b, has)| has.then_some(b))
            .collect();
        self.top.set_len(a.top.len());
        self.albums.set_len(a.albums.len());
        self.singles.set_len(a.singles.len());
        self.appears_on.set_len(a.appears_on.len());
        self.tab = 0;
        self.button = 0;
        self.bio_line = 0;
        self.bio_wrapped = OnceCell::new();
        // The focus starts on Play, like the service's own TV app.
        self.band = if self.buttons.is_empty() { Band::Tabs } else { Band::Buttons };
        self.artist = Some(a);
        self.loading = false;
        self.failed = None;
    }

    pub fn set_failed(&mut self, message: String) {
        self.loading = false;
        self.failed = Some(message);
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        self.top.set_bottom_inset(px);
        self.albums.set_bottom_inset(px);
        self.singles.set_bottom_inset(px);
        self.appears_on.set_bottom_inset(px);
    }

    pub fn update(&mut self, dt: f32) {
        self.top.update(dt);
        self.albums.update(dt);
        self.singles.update(dt);
        self.appears_on.update(dt);
        self.tab_x.update(dt);
        self.tab_w.update(dt);
        self.collapse.set(if self.wants_collapse() { 1.0 } else { 0.0 });
        self.collapse.update(dt);
        let top = self.content_top();
        self.top.set_top(top);
        for g in [&mut self.albums, &mut self.singles, &mut self.appears_on] {
            g.set_top(top + GRID_PAD);
        }
    }

    /// The header collapses while the focus is past the first row of the content.
    fn wants_collapse(&self) -> bool {
        if self.band != Band::Content {
            return false;
        }
        match self.current() {
            Some(Tab::Popular) => self.top.selected() > 0,
            Some(Tab::About) => self.bio_line > 0,
            Some(tab) => self.grid(tab).is_some_and(|(g, _)| g.selected() >= GRID_COLS),
            None => false,
        }
    }

    fn lerp(&self, full: f32, compact: f32) -> f32 {
        full + (compact - full) * self.collapse.value
    }

    fn content_top(&self) -> f32 {
        self.lerp(CONTENT_TOP, COMPACT_CONTENT_TOP)
    }

    fn tabs_y(&self) -> f32 {
        self.lerp(TABS_Y, COMPACT_TABS_Y)
    }

    fn current(&self) -> Option<Tab> {
        self.tabs.get(self.tab).copied()
    }

    fn grid_mut(&mut self, tab: Tab) -> Option<&mut CardGrid> {
        match tab {
            Tab::Albums => Some(&mut self.albums),
            Tab::Singles => Some(&mut self.singles),
            Tab::AppearsOn => Some(&mut self.appears_on),
            Tab::Popular | Tab::About => None,
        }
    }

    fn grid(&self, tab: Tab) -> Option<(&CardGrid, &[Card])> {
        let a = self.artist.as_ref()?;
        match tab {
            Tab::Albums => Some((&self.albums, &a.albums)),
            Tab::Singles => Some((&self.singles, &a.singles)),
            Tab::AppearsOn => Some((&self.appears_on, &a.appears_on)),
            Tab::Popular | Tab::About => None,
        }
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        if self.preview.is_none() {
            return Action::None;
        }
        if k == Key::Back {
            return Action::Back;
        }
        if self.artist.is_none() || self.tabs.is_empty() {
            return match k {
                Key::Left => Action::FocusSidebar,
                Key::Down => Action::FocusBar,
                _ => Action::None,
            };
        }
        match self.band {
            Band::Buttons => self.on_buttons(k),
            Band::Tabs => self.on_tabs(k),
            Band::Content => self.on_content(k),
        }
    }

    fn on_buttons(&mut self, k: Key) -> Action {
        match k {
            Key::Left if self.button == 0 => return Action::FocusSidebar,
            Key::Left => self.button -= 1,
            Key::Right => self.button = (self.button + 1).min(self.buttons.len().saturating_sub(1)),
            Key::Down => self.band = Band::Tabs,
            Key::Ok => return self.press_button(),
            _ => {}
        }
        Action::None
    }

    fn press_button(&self) -> Action {
        let (Some(a), Some(p)) = (&self.artist, &self.preview) else { return Action::None };
        match self.buttons.get(self.button) {
            Some(Button::Play) if !a.top.is_empty() => Action::PlayFrom { tracks: a.top.clone(), index: 0 },
            Some(Button::Radio) => match &a.mix {
                Some(id) => Action::OpenCollection(CollectionPreview {
                    r: CollectionRef::Mix(id.clone()),
                    title: p.name.clone(),
                    subtitle: "Artist radio".into(),
                    art: p.art.clone(),
                    art_seed: p.art_seed,
                }),
                None => Action::None,
            },
            _ => Action::None,
        }
    }

    fn on_tabs(&mut self, k: Key) -> Action {
        match k {
            Key::Left if self.tab == 0 => return Action::FocusSidebar,
            Key::Left => self.tab -= 1,
            Key::Right => self.tab = (self.tab + 1).min(self.tabs.len() - 1),
            Key::Up if !self.buttons.is_empty() => self.band = Band::Buttons,
            Key::Down | Key::Ok => self.band = Band::Content,
            _ => {}
        }
        Action::None
    }

    fn on_content(&mut self, k: Key) -> Action {
        let Some(tab) = self.current() else { return Action::None };
        match tab {
            Tab::Popular => match k {
                Key::Up if self.top.selected() == 0 => self.band = Band::Tabs,
                Key::Up => self.top.up(),
                Key::Down if !self.top.down() => return Action::FocusBar,
                Key::Left => return Action::FocusSidebar,
                Key::Ok => {
                    let tracks: Vec<Track> = self.artist.as_ref().map(|a| a.top.clone()).unwrap_or_default();
                    return Action::PlayFrom { tracks, index: self.top.selected() };
                }
                _ => {}
            },
            Tab::About => match k {
                Key::Up if self.bio_line == 0 => self.band = Band::Tabs,
                Key::Up => self.bio_line = self.bio_line.saturating_sub(BIO_STEP),
                Key::Down if self.bio_line >= self.bio_max.get() => return Action::FocusBar,
                Key::Down => self.bio_line = (self.bio_line + BIO_STEP).min(self.bio_max.get()),
                Key::Left => return Action::FocusSidebar,
                _ => {}
            },
            grid_tab => {
                let Some(grid) = self.grid_mut(grid_tab) else { return Action::None };
                match k {
                    Key::Up => {
                        if !grid.up() {
                            self.band = Band::Tabs;
                        }
                    }
                    Key::Down if !grid.down() => return Action::FocusBar,
                    Key::Left if !grid.left() => return Action::FocusSidebar,
                    Key::Right => grid.right(),
                    Key::Ok => {
                        let i = grid.selected();
                        return self
                            .grid(grid_tab)
                            .and_then(|(_, cards)| cards.get(i))
                            .and_then(CollectionPreview::from_card)
                            .map_or(Action::None, Action::OpenCollection);
                    }
                    _ => {}
                }
            }
        }
        Action::None
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let Some(p) = &self.preview else { return };
        let t = &cx.theme;
        let inset = self.top.inset();
        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H - inset)));
        self.header(out, cx, p, content_focused);

        if let Some(msg) = &self.failed {
            out.text(LEFT, CONTENT_TOP, 30.0, t.text, &fit_text(cx.m, msg, 30.0, W - LEFT - 96.0));
            out.text(LEFT, CONTENT_TOP + 48.0, 24.0, t.text_dim, "Back to go back");
            out.clip(None);
            return;
        }
        if self.loading {
            let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
            for i in 0..4 {
                out.rect(Rect::new(LEFT + i as f32 * 220.0, TABS_Y, 180.0, 36.0), t.surface.mul_alpha(a), 12.0);
            }
            for i in 0..5 {
                let y = CONTENT_TOP + i as f32 * ROW_H;
                out.rect(Rect::new(LEFT, y, W - LEFT - 96.0, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
            }
            out.clip(None);
            return;
        }
        if self.tabs.is_empty() {
            out.text(LEFT, CONTENT_TOP, 30.0, t.text_dim, "Nothing to show for this artist");
            out.clip(None);
            return;
        }

        self.tab_row(out, cx, content_focused);
        let top = self.content_top();
        out.clip(Some(Rect::new(COLLAPSED_W, top - 16.0, W - COLLAPSED_W, H - top + 16.0 - inset)));
        let focused = content_focused && self.band == Band::Content;
        match self.current() {
            Some(Tab::Popular) => self.popular(out, cx, focused),
            Some(Tab::About) => self.about(out, cx),
            Some(tab) => {
                if let Some((grid, cards)) = self.grid(tab) {
                    for (i, c) in cards.iter().enumerate() {
                        if grid.visible(i) {
                            card::draw(out, cx, grid.cell(i), c, grid.focus(i), focused);
                        }
                    }
                }
            }
            None => {}
        }
        out.clip(None);
    }

    fn header(&self, out: &mut DrawList, cx: &Cx, p: &ArtistPreview, content_focused: bool) {
        let t = &cx.theme;
        // Nothing of the header may spill over the tabs while it collapses.
        let page_clip = Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H - self.top.inset());
        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, self.tabs_y() - 14.0)));
        let size = self.lerp(PORTRAIT, COMPACT_PORTRAIT);
        let y0 = self.lerp(HEADER_TOP, COMPACT_TOP);
        let photo = Rect::new(LEFT, y0, size, size);
        ui::portrait(out, cx, photo, p.art_seed, p.art.as_deref(), PORTRAIT as u32);
        let x = LEFT + size + self.lerp(44.0, 32.0);
        let w = W - x - 96.0;
        // Beside the portrait: at its top when full, centred on it when collapsed.
        let name_y = self.lerp(HEADER_TOP + 4.0, COMPACT_TOP + (COMPACT_PORTRAIT - 56.0) / 2.0 - 6.0);
        out.text(x, name_y, 56.0, t.text, &fit_text(cx.m, &p.name, 56.0, w));
        let fade = 1.0 - self.collapse.value;
        if fade < 0.02 {
            out.clip(Some(page_clip));
            return;
        }
        let dy = name_y - (HEADER_TOP + 4.0);
        if let Some(a) = &self.artist {
            let line = [Some(a.roles.clone()), a.followers.map(|n| format!("{} followers", fmt_count(n)))]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
            out.text(x, HEADER_TOP + 82.0 + dy, 26.0, t.text_dim.mul_alpha(fade), &fit_text(cx.m, &line, 26.0, w));
        }
        let mut bx = x;
        for (i, b) in self.buttons.iter().enumerate() {
            let label = b.label();
            let bw = cx.m.text_width(label, 28.0) + 72.0;
            let r = Rect::new(bx, BUTTONS_Y + dy, bw, BUTTON_H);
            let focused = content_focused && self.band == Band::Buttons && i == self.button;
            // The focused button is the inverted one: with a white Play always on, a focused "Artist
            // mix" would look exactly like Play.
            let (bg, fg) = if focused { (t.text, t.bg) } else { (t.surface_focus, t.text) };
            out.rect(r, bg.mul_alpha(fade), BUTTON_H / 2.0);
            ui::text_centered(out, cx.m, r, 28.0, fg.mul_alpha(fade), label);
            bx += bw + 24.0;
        }
        out.clip(Some(page_clip));
    }

    fn tab_row(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let t = &cx.theme;
        let mut x = LEFT;
        let tabs_focused = content_focused && self.band == Band::Tabs;
        let tabs_y = self.tabs_y();
        for (i, tab) in self.tabs.iter().enumerate() {
            let label = tab.label();
            let w = cx.m.text_width(label, 30.0);
            let r = Rect::new(x - 20.0, tabs_y - 10.0, w + 40.0, 56.0);
            if tabs_focused && i == self.tab {
                out.rect(r, t.surface_focus, 28.0);
            }
            let color = if i == self.tab { t.text } else { t.text_dim };
            out.text(x, tabs_y, 30.0, color, label);
            if i == self.tab {
                out.rect(Rect::new(x, tabs_y + 52.0, w, 4.0), t.accent, 2.0);
            }
            x += w + 64.0;
        }
    }

    fn popular(&self, out: &mut DrawList, cx: &Cx, focused: bool) {
        let Some(a) = &self.artist else { return };
        let list_w = W - LEFT - 96.0;
        if focused {
            out.rect(self.top.highlight(LEFT, list_w), cx.theme.surface_focus, 22.0);
        }
        for (i, tr) in a.top.iter().enumerate() {
            if self.top.visible(i) {
                tracklist::row(out, cx, LEFT, self.top.row_y(i), list_w, tr, true);
            }
        }
    }

    fn about(&self, out: &mut DrawList, cx: &Cx) {
        let t = &cx.theme;
        let Some(about) = self.artist.as_ref().and_then(|a| a.about.as_ref()) else { return };
        let width = (W - LEFT - 96.0).min(1320.0);
        let lines = self.bio_wrapped.get_or_init(|| {
            let mut lines = Vec::new();
            for para in about.bio.split("\n\n") {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                lines.extend(wrap_text(cx.m, para, BIO_SIZE, width, usize::MAX));
            }
            if let Some(src) = &about.source {
                lines.push(String::new());
                lines.push(format!("Source: {src}"));
            }
            for (name, url) in &about.links {
                lines.push(format!("{name}: {url}"));
            }
            lines
        });
        let top = self.content_top();
        let visible = ((H - top - self.top.inset()) / BIO_LINE).floor().max(1.0) as usize;
        self.bio_max.set(lines.len().saturating_sub(visible));
        let first = self.bio_line.min(self.bio_max.get());
        for (i, line) in lines.iter().skip(first).take(visible + 1).enumerate() {
            let y = top + i as f32 * BIO_LINE;
            let dim = line.starts_with("Source: ") || about.links.iter().any(|(n, _)| line.starts_with(n.as_str()));
            out.text(LEFT, y, BIO_SIZE, if dim { t.text_dim } else { t.text }, line);
        }
    }

    #[cfg(test)]
    fn band(&self) -> Band {
        self.band
    }
}

/// `67304` -> `67,304`.
fn fmt_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Cmd as Draw;
    use crate::images::NoImages;
    use crate::model::ArtistAbout;
    use crate::text::MonoMetrics;
    use crate::theme::Theme;

    fn track(id: u64) -> Track {
        Track { id, title: format!("Song{id}"), artist: "A".into(), album: "B".into(), duration: 60.0, art: None, main_artist: None }
    }

    fn album(id: u64) -> Card {
        Card {
            title: format!("Album{id}"),
            subtitle: "2024".into(),
            art_seed: id,
            open: Some(CollectionRef::Album(id)),
            ..Card::default()
        }
    }

    fn artist(top: usize, albums: usize, singles: usize, bio: &str) -> Artist {
        Artist {
            name: "Band".into(),
            roles: "Artist".into(),
            followers: Some(1234),
            mix: Some("mix1".into()),
            top: (1..=top as u64).map(track).collect(),
            albums: (1..=albums as u64).map(album).collect(),
            singles: (100..100 + singles as u64).map(album).collect(),
            about: (!bio.is_empty()).then(|| ArtistAbout { bio: bio.into(), source: Some("TiVo".into()), links: vec![] }),
            ..Artist::default()
        }
    }

    fn page(a: Artist) -> ArtistScreen {
        let mut s = ArtistScreen::new();
        s.open(ArtistPreview { id: 7, name: "From card".into(), art: None, art_seed: 7 });
        s.set_artist(a);
        s
    }

    fn texts(s: &ArtistScreen) -> Vec<String> {
        let theme = Theme::default();
        let cx = Cx { theme: &theme, m: &MonoMetrics, images: &NoImages, time: 0.0 };
        let mut out = DrawList::new();
        s.view(&mut out, &cx, true);
        out.cmds.iter().filter_map(|c| if let Draw::Text { text, .. } = c { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn empty_sections_have_no_tab() {
        let s = page(artist(3, 0, 2, ""));
        assert_eq!(s.tabs, vec![Tab::Popular, Tab::Singles]);
        let s = page(artist(0, 1, 0, "Bio"));
        assert_eq!(s.tabs, vec![Tab::Albums, Tab::About]);
        assert!(s.buttons.iter().all(|b| *b != Button::Play), "nothing to play: no Play button");
    }

    #[test]
    fn focus_starts_on_play_and_play_queues_the_top_tracks() {
        let mut s = page(artist(3, 1, 0, ""));
        assert_eq!(s.band(), Band::Buttons);
        match s.on_key(Key::Ok) {
            Action::PlayFrom { tracks, index } => {
                assert_eq!(tracks.len(), 3);
                assert_eq!(index, 0);
            }
            other => panic!("expected PlayFrom, got {other:?}"),
        }
    }

    #[test]
    fn the_radio_button_opens_the_artist_radio() {
        let mut s = page(artist(3, 1, 0, ""));
        s.on_key(Key::Right);
        match s.on_key(Key::Ok) {
            Action::OpenCollection(p) => {
                assert_eq!(p.r, CollectionRef::Mix("mix1".into()));
                assert_eq!((p.title.as_str(), p.subtitle.as_str()), ("Band", "Artist radio"));
            }
            other => panic!("expected OpenCollection, got {other:?}"),
        }
    }

    fn settle(s: &mut ArtistScreen) {
        for _ in 0..120 {
            s.update(1.0 / 60.0);
        }
    }

    #[test]
    fn the_header_collapses_past_the_first_row_and_expands_back() {
        let mut s = page(artist(10, 0, 0, ""));
        s.on_key(Key::Down); // Play -> tabs
        s.on_key(Key::Down); // tabs -> first track
        settle(&mut s);
        assert_eq!(s.content_top(), CONTENT_TOP, "the first row keeps the full header");
        s.on_key(Key::Down);
        settle(&mut s);
        assert!((s.content_top() - COMPACT_CONTENT_TOP).abs() < 1.0);
        assert!((s.top.row_y(0) - COMPACT_CONTENT_TOP).abs() < 1.0, "the list moved up with it");
        s.on_key(Key::Up);
        settle(&mut s);
        assert!((s.content_top() - CONTENT_TOP).abs() < 1.0, "back on the first row it expands");
    }

    #[test]
    fn the_buttons_band_always_shows_the_full_header() {
        let mut s = page(artist(10, 0, 0, ""));
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        settle(&mut s);
        s.on_key(Key::Up);
        s.on_key(Key::Up); // tabs
        settle(&mut s);
        assert!((s.content_top() - CONTENT_TOP).abs() < 1.0);
    }

    #[test]
    fn a_tab_shows_when_focused_and_ok_opens_an_album() {
        let mut s = page(artist(3, 8, 0, ""));
        s.on_key(Key::Down); // buttons -> tabs
        s.on_key(Key::Right); // Popular -> Albums, shown at once
        assert_eq!(s.current(), Some(Tab::Albums));
        assert!(texts(&s).iter().any(|t| t == "Album1"));
        s.on_key(Key::Down); // into the grid
        s.on_key(Key::Down); // second row (6 columns)
        match s.on_key(Key::Ok) {
            Action::OpenCollection(p) => assert_eq!(p.r, CollectionRef::Album(7)),
            other => panic!("expected OpenCollection, got {other:?}"),
        }
    }

    #[test]
    fn edges_hand_the_focus_out_and_up_climbs_back_to_the_tabs() {
        let mut s = page(artist(2, 0, 0, ""));
        s.on_key(Key::Down);
        assert!(matches!(s.on_key(Key::Left), Action::FocusSidebar));
        s.on_key(Key::Down); // into the list
        assert_eq!(s.band(), Band::Content);
        s.on_key(Key::Down);
        assert!(matches!(s.on_key(Key::Down), Action::FocusBar), "past the last track: the mini bar");
        s.on_key(Key::Up);
        s.on_key(Key::Up);
        assert_eq!(s.band(), Band::Tabs);
        s.on_key(Key::Up);
        assert_eq!(s.band(), Band::Buttons);
        assert!(matches!(s.on_key(Key::Back), Action::Back));
    }

    #[test]
    fn ok_on_a_popular_track_plays_the_list_from_it() {
        let mut s = page(artist(4, 0, 0, ""));
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        match s.on_key(Key::Ok) {
            Action::PlayFrom { index, .. } => assert_eq!(index, 2),
            other => panic!("expected PlayFrom, got {other:?}"),
        }
    }

    #[test]
    fn the_biography_scrolls_and_says_where_it_comes_from() {
        let bio = (0..80).map(|i| format!("Paragraph {i} text.")).collect::<Vec<_>>().join("\n\n");
        let mut a = artist(0, 0, 0, &bio);
        a.mix = None;
        let mut s = page(a);
        assert_eq!(s.tabs, vec![Tab::About]);
        s.on_key(Key::Down); // tabs -> content (no buttons: focus started on the tabs)
        let first = texts(&s);
        assert!(first.iter().any(|t| t == "Paragraph 0 text."));
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        let later = texts(&s);
        assert!(!later.iter().any(|t| t == "Paragraph 0 text."), "scrolled past the first lines");
        for _ in 0..200 {
            s.on_key(Key::Down);
            texts(&s);
        }
        assert!(texts(&s).iter().any(|t| t == "Source: TiVo"), "the end of the text is reachable");
    }

    #[test]
    fn the_header_shows_roles_and_followers_and_a_failure_replaces_the_content() {
        let s = page(artist(1, 0, 0, ""));
        let t = texts(&s);
        assert!(t.iter().any(|t| t == "Band"));
        assert!(t.iter().any(|t| t == "Artist · 1,234 followers"));
        let mut s = ArtistScreen::new();
        s.open(ArtistPreview { id: 7, name: "From card".into(), art: None, art_seed: 7 });
        s.set_failed("Could not open this artist".into());
        let t = texts(&s);
        assert!(t.iter().any(|t| t == "From card"));
        assert!(t.iter().any(|t| t.contains("Could not open this artist")));
    }

    #[test]
    fn counts_have_thousands_separators() {
        assert_eq!(fmt_count(0), "0");
        assert_eq!(fmt_count(999), "999");
        assert_eq!(fmt_count(67304), "67,304");
        assert_eq!(fmt_count(1234567), "1,234,567");
    }
}
