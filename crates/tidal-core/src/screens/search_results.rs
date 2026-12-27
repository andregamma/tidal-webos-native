//! All the results of one search, in tabs: Top results, Profiles, Tracks, Albums, Playlists. Opened
//! from the Search page's quick answer, whose data already holds the first batch of every tab; the
//! next ones are asked for as a tab is scrolled.
//!
//! Remote: a tab shows as soon as it has the focus, like on the artist page. Up from the first row
//! returns to the tabs, Left on the first column opens the sidebar, Back returns to the search.

use super::Action;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::{SearchBatch, SearchKind, SearchResults};
use crate::paging::Paging;
use crate::screens::sidebar::COLLAPSED_W;
use crate::text::fit_text;
use crate::widgets::cardgrid::CardGrid;
use crate::widgets::tracklist::{self, TrackList};
use crate::widgets::{card, hitrow};
use crate::{Cx, H, W};

const LEFT: f32 = 168.0;
const TABS_Y: f32 = 166.0;
const CONTENT_TOP: f32 = 256.0;
/// The grids start a little below the content top (room for the focus ring).
const GRID_PAD: f32 = 8.0;
const ROW_H: f32 = 104.0;
const LIST_W: f32 = W - LEFT - 96.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tab {
    Top,
    Of(SearchKind),
}

impl Tab {
    fn label(self) -> &'static str {
        match self {
            Tab::Top => "Top results",
            Tab::Of(SearchKind::Artists) => "Profiles",
            Tab::Of(SearchKind::Tracks) => "Tracks",
            Tab::Of(SearchKind::Albums) => "Albums",
            Tab::Of(SearchKind::Playlists) => "Playlists",
        }
    }
}

/// The selection and scrolling of a tab: rows or a grid of cards.
enum List {
    Rows(TrackList),
    Grid(CardGrid),
}

impl List {
    fn selected(&self) -> usize {
        match self {
            List::Rows(l) => l.selected(),
            List::Grid(g) => g.selected(),
        }
    }

    fn grow(&mut self, len: usize) {
        match self {
            List::Rows(l) => l.grow(len),
            List::Grid(g) => g.grow(len),
        }
    }

    /// `false` on the first row.
    fn up(&mut self) -> bool {
        match self {
            List::Rows(l) if l.selected() == 0 => false,
            List::Rows(l) => {
                l.up();
                true
            }
            List::Grid(g) => g.up(),
        }
    }

    /// `false` on the last row.
    fn down(&mut self) -> bool {
        match self {
            List::Rows(l) => l.down(),
            List::Grid(g) => g.down(),
        }
    }
}

struct Pane {
    tab: Tab,
    list: List,
    paging: Paging,
}

pub struct SearchResultsScreen {
    results: SearchResults,
    /// Tabs with something in them, in display order.
    panes: Vec<Pane>,
    pane: usize,
    /// The focus is on the tab row (else on the tab's content).
    on_tabs: bool,
    inset: f32,
}

impl SearchResultsScreen {
    pub fn new(results: SearchResults) -> Self {
        let kinds = [SearchKind::Artists, SearchKind::Tracks, SearchKind::Albums, SearchKind::Playlists];
        let panes = std::iter::once(Tab::Top)
            .chain(kinds.into_iter().map(Tab::Of))
            .filter_map(|tab| {
                let (len, next) = match tab {
                    Tab::Top => (results.top.len(), None),
                    Tab::Of(k) => (results.len_of(k), results.next_of(k)),
                };
                let list = match tab {
                    Tab::Top | Tab::Of(SearchKind::Tracks) => {
                        let mut l = TrackList::new(CONTENT_TOP, ROW_H);
                        l.set_len(len);
                        List::Rows(l)
                    }
                    Tab::Of(_) => {
                        let mut g = CardGrid::new(LEFT, CONTENT_TOP + GRID_PAD, 6, 232.0, 32.0);
                        g.set_len(len);
                        List::Grid(g)
                    }
                };
                (len > 0).then(|| Pane { tab, list, paging: Paging::start(next) })
            })
            .collect();
        Self { results, panes, pane: 0, on_tabs: true, inset: 0.0 }
    }

    fn pane_of(&mut self, query: &str, kind: SearchKind) -> Option<&mut Pane> {
        if self.results.query != query {
            return None;
        }
        self.panes.iter_mut().find(|p| p.tab == Tab::Of(kind))
    }

    /// A later batch: added only if this page asked for it.
    pub fn add_batch(&mut self, query: &str, b: SearchBatch) {
        let Some(pane) = self.pane_of(query, b.kind) else { return };
        if !pane.paging.accept(b.offset, b.next) {
            return;
        }
        let kind = b.kind;
        self.results.extend(b);
        let len = self.results.len_of(kind);
        if let Some(pane) = self.panes.iter_mut().find(|p| p.tab == Tab::Of(kind)) {
            pane.list.grow(len);
        }
    }

    /// The batch at `offset` failed; the tab keeps what it has.
    pub fn batch_failed(&mut self, query: &str, kind: SearchKind, offset: u32) {
        if let Some(pane) = self.pane_of(query, kind) {
            pane.paging.failed(offset);
        }
    }

    /// The next batch of the tab on screen, once its selection nears the end of what is loaded.
    pub fn want_more(&mut self) -> Option<(String, SearchKind, u32)> {
        let pane = self.panes.get_mut(self.pane)?;
        let Tab::Of(kind) = pane.tab else { return None };
        let offset = pane.paging.want(pane.list.selected(), self.results.len_of(kind))?;
        Some((self.results.query.clone(), kind, offset))
    }

    pub fn set_bottom_inset(&mut self, px: f32) {
        self.inset = px;
        for p in &mut self.panes {
            match &mut p.list {
                List::Rows(l) => l.set_bottom_inset(px),
                List::Grid(g) => g.set_bottom_inset(px),
            }
        }
    }

    pub fn update(&mut self, dt: f32) {
        for p in &mut self.panes {
            match &mut p.list {
                List::Rows(l) => l.update(dt),
                List::Grid(g) => g.update(dt),
            }
        }
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        if k == Key::Back {
            return Action::Back;
        }
        let last = self.panes.len().saturating_sub(1);
        let Some(pane) = self.panes.get_mut(self.pane) else { return Action::None };
        if self.on_tabs {
            match k {
                Key::Left if self.pane == 0 => return Action::FocusSidebar,
                Key::Left => self.pane -= 1,
                Key::Right => self.pane = (self.pane + 1).min(last),
                Key::Down | Key::Ok => self.on_tabs = false,
                _ => {}
            }
            return Action::None;
        }
        pane.paging.resume();
        match k {
            Key::Up => self.on_tabs = !pane.list.up(),
            // At the last loaded row with more on the way, Down waits for them instead of leaving.
            Key::Down if !pane.list.down() && !pane.paging.has_more() => return Action::FocusBar,
            Key::Left => {
                let moved = match &mut pane.list {
                    List::Grid(g) => g.left(),
                    List::Rows(_) => false,
                };
                if !moved {
                    return Action::FocusSidebar;
                }
            }
            Key::Right => {
                if let List::Grid(g) = &mut pane.list {
                    g.right();
                }
            }
            Key::Ok => {
                let (tab, i) = (pane.tab, pane.list.selected());
                return self.open(tab, i);
            }
            _ => {}
        }
        Action::None
    }

    fn open(&self, tab: Tab, i: usize) -> Action {
        let cards = match tab {
            // The tracks go on one after the other, like an artist's popular ones.
            Tab::Of(SearchKind::Tracks) => {
                return Action::PlayFrom { tracks: self.results.tracks.clone(), index: i };
            }
            Tab::Top => &self.results.top,
            Tab::Of(k) => self.results.cards_of(k),
        };
        cards.get(i).map_or(Action::None, Action::from_card)
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let t = &cx.theme;
        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H - self.inset)));
        let title = format!("Results for “{}”", self.results.query);
        out.text(LEFT, 70.0, 56.0, t.text, &fit_text(cx.m, &title, 56.0, LIST_W));
        self.tab_row(out, cx, content_focused);

        let Some(pane) = self.panes.get(self.pane) else {
            out.clip(None);
            return;
        };
        out.clip(Some(Rect::new(COLLAPSED_W, CONTENT_TOP - 16.0, W - COLLAPSED_W, H - CONTENT_TOP + 16.0 - self.inset)));
        let focused = content_focused && !self.on_tabs;
        match &pane.list {
            List::Rows(l) => {
                if focused {
                    out.rect(l.highlight(LEFT, LIST_W), t.surface_focus, 22.0);
                }
                for i in (0..l.len()).filter(|&i| l.visible(i)) {
                    let y = l.row_y(i);
                    if pane.tab == Tab::Top {
                        hitrow::draw(out, cx, LEFT, y, LIST_W, &self.results.top[i]);
                    } else {
                        tracklist::row(out, cx, LEFT, y, LIST_W, &self.results.tracks[i], true);
                    }
                }
                // The next batch is on its way: a pulsing row where it will appear.
                if pane.paging.loading() && l.visible(l.len()) {
                    let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
                    let r = Rect::new(LEFT, l.row_y(l.len()), LIST_W, ROW_H - 12.0);
                    out.rect(r, t.surface.mul_alpha(a), 20.0);
                }
            }
            List::Grid(g) => {
                let Tab::Of(kind) = pane.tab else { return };
                for (i, c) in self.results.cards_of(kind).iter().enumerate() {
                    if g.visible(i) {
                        card::draw(out, cx, g.cell(i), c, g.focus(i), focused);
                    }
                }
            }
        }
        out.clip(None);
    }

    fn tab_row(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let t = &cx.theme;
        let mut x = LEFT;
        for (i, p) in self.panes.iter().enumerate() {
            let label = p.tab.label();
            let w = cx.m.text_width(label, 30.0);
            let current = i == self.pane;
            if current && content_focused && self.on_tabs {
                out.rect(Rect::new(x - 20.0, TABS_Y - 10.0, w + 40.0, 56.0), t.surface_focus, 28.0);
            }
            out.text(x, TABS_Y, 30.0, if current { t.text } else { t.text_dim }, label);
            if current {
                out.rect(Rect::new(x, TABS_Y + 52.0, w, 4.0), t.accent, 2.0);
            }
            x += w + 64.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::Cmd as Draw;
    use crate::images::NoImages;
    use crate::model::{Card, CollectionRef, Track};
    use crate::text::MonoMetrics;
    use crate::theme::Theme;

    fn track(id: u64) -> Track {
        Track { id, title: format!("Song{id}"), artist: "A".into(), album: "B".into(), duration: 60.0, art: None, main_artist: None }
    }

    fn album(id: u64) -> Card {
        Card { title: format!("Album{id}"), open: Some(CollectionRef::Album(id)), ..Card::default() }
    }

    fn page() -> SearchResultsScreen {
        SearchResultsScreen::new(SearchResults {
            query: "love".into(),
            top: vec![album(1)],
            tracks: (0..50).map(track).collect(),
            albums: (0..50).map(album).collect(),
            next: vec![(SearchKind::Tracks, 50), (SearchKind::Albums, 50)],
            ..SearchResults::default()
        })
    }

    fn texts(s: &SearchResultsScreen) -> Vec<String> {
        let theme = Theme::default();
        let cx = Cx { theme: &theme, m: &MonoMetrics, images: &NoImages, time: 0.0 };
        let mut out = DrawList::new();
        s.view(&mut out, &cx, true);
        out.cmds.iter().filter_map(|c| if let Draw::Text { text, .. } = c { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn empty_kinds_have_no_tab() {
        let t = texts(&page());
        assert!(t.contains(&"Tracks".to_string()) && t.contains(&"Top results".to_string()));
        assert!(!t.contains(&"Profiles".to_string()) && !t.contains(&"Playlists".to_string()));
    }

    #[test]
    fn tracks_play_on_through_the_list_and_albums_open() {
        let mut s = page();
        s.on_key(Key::Right);
        s.on_key(Key::Down);
        s.on_key(Key::Down);
        match s.on_key(Key::Ok) {
            Action::PlayFrom { tracks, index } => assert_eq!((tracks.len(), index), (50, 1)),
            other => panic!("expected playback, got {other:?}"),
        }
        s.on_key(Key::Up);
        s.on_key(Key::Up);
        s.on_key(Key::Right);
        s.on_key(Key::Down);
        s.on_key(Key::Right);
        match s.on_key(Key::Ok) {
            Action::OpenCollection(p) => assert_eq!(p.r, CollectionRef::Album(1)),
            other => panic!("expected the album, got {other:?}"),
        }
    }

    #[test]
    fn a_tab_grows_near_its_end_and_ignores_other_searches() {
        let mut s = page();
        assert_eq!(s.want_more(), None, "Top results is one list");
        s.on_key(Key::Right);
        assert_eq!(s.want_more(), None, "the selection is at the top");
        s.on_key(Key::Down);
        for _ in 0..40 {
            s.on_key(Key::Down);
        }
        assert_eq!(s.want_more(), Some(("love".into(), SearchKind::Tracks, 50)));
        assert_eq!(s.want_more(), None, "asked once");
        let batch = |ids: std::ops::Range<u64>| SearchBatch {
            kind: SearchKind::Tracks,
            offset: 50,
            tracks: ids.map(track).collect(),
            cards: vec![],
            next: None,
        };
        s.add_batch("other", batch(50..60));
        assert_eq!(s.results.tracks.len(), 50);
        s.add_batch("love", batch(50..60));
        assert_eq!(s.results.tracks.len(), 60);
        for _ in 0..19 {
            assert!(matches!(s.on_key(Key::Down), Action::None));
        }
        assert!(matches!(s.on_key(Key::Down), Action::FocusBar), "the end of the complete list");
    }
}
