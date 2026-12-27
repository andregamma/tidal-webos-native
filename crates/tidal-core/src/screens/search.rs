//! The Search page: an on-screen keyboard on the left, the text and a quick answer (the service's
//! five best hits, of any kind) on the right, with a button to the full results page.
//!
//! It searches as you type: once the text has rested for [`DEBOUNCE`]. The backend runs one command
//! at a time, so only one search is ever out and the text typed meanwhile is searched when it comes
//! back; a queue of stale searches would hold up everything else, Play included.

use super::Action;
use crate::draw::DrawList;
use crate::geom::Rect;
use crate::input::Key;
use crate::model::{Card, SearchResults};
use crate::screens::sidebar::COLLAPSED_W;
use crate::text::fit_text;
use crate::widgets::hitrow;
use crate::widgets::keyboard::{self, KeyPress, Keyboard};
use crate::widgets::tracklist::TrackList;
use crate::{ui, Cx, H, W};

const LEFT: f32 = 168.0;
const FIELD: Rect = Rect::new(LEFT, 70.0, W - LEFT - 96.0, 84.0);
const TOP: f32 = 214.0;
const PANEL_X: f32 = LEFT + keyboard::WIDTH + 72.0;
const PANEL_W: f32 = W - PANEL_X - 96.0;
const ROWS_TOP: f32 = TOP + 56.0;
const ROW_H: f32 = 104.0;
const BUTTON_H: f32 = 64.0;

/// Hits in the quick answer.
const QUICK: usize = 5;
/// Shorter texts match everything: not worth a request.
const MIN_CHARS: usize = 2;
const MAX_CHARS: usize = 60;
/// Seconds without typing before the text is searched.
const DEBOUNCE: f32 = 0.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Keyboard,
    /// A hit, or the button under them.
    Panel,
}

/// The last answer, whatever has been typed since.
enum Answer {
    None,
    Found(Box<SearchResults>),
    Failed { query: String, message: String },
}

pub struct SearchScreen {
    text: String,
    keyboard: Keyboard,
    focus: Focus,
    /// The last key was a typed character: Enter then goes to the results instead of pressing the
    /// on-screen key that happens to have the focus.
    typing: bool,
    /// Seconds since the text last changed.
    idle: f32,
    /// The search that is out.
    pending: Option<String>,
    answer: Answer,
    rows: TrackList,
    on_button: bool,
}

impl Default for SearchScreen {
    fn default() -> Self {
        Self {
            text: String::new(),
            keyboard: Keyboard::default(),
            focus: Focus::Keyboard,
            typing: false,
            idle: 0.0,
            pending: None,
            answer: Answer::None,
            rows: TrackList::new(ROWS_TOP, ROW_H),
            on_button: false,
        }
    }
}

impl SearchScreen {
    /// The text as it is searched: outer and repeated spaces do not make another search.
    fn query(&self) -> String {
        self.text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The text to search now, if any. It is then pending, so it is asked for only once.
    pub fn want_search(&mut self) -> Option<String> {
        if self.pending.is_some() || self.idle < DEBOUNCE {
            return None;
        }
        let q = self.query();
        let answered = match &self.answer {
            Answer::None => false,
            Answer::Found(r) => r.query == q,
            Answer::Failed { query, .. } => *query == q,
        };
        if answered || q.chars().count() < MIN_CHARS {
            return None;
        }
        self.pending = Some(q.clone());
        Some(q)
    }

    pub fn set_results(&mut self, r: SearchResults) {
        if self.take_pending(&r.query) {
            self.set_answer(Answer::Found(Box::new(r)));
        }
    }

    pub fn set_failed(&mut self, query: String, message: String) {
        if self.take_pending(&query) {
            self.set_answer(Answer::Failed { query, message });
        }
    }

    /// `false` for an answer that is no longer wanted: nobody asked, or the text was cleared.
    fn take_pending(&mut self, query: &str) -> bool {
        if self.pending.as_deref() != Some(query) {
            return false;
        }
        self.pending = None;
        self.query().chars().count() >= MIN_CHARS
    }

    fn set_answer(&mut self, a: Answer) {
        self.answer = a;
        self.rows.set_len(self.hits().len());
        self.on_button = self.hits().is_empty();
        if self.button().is_none() {
            self.focus = Focus::Keyboard;
        }
    }

    fn hits(&self) -> &[Card] {
        match &self.answer {
            Answer::Found(r) => &r.top[..r.top.len().min(QUICK)],
            _ => &[],
        }
    }

    /// The button under the hits. `None` when the panel has nothing to focus.
    fn button(&self) -> Option<&'static str> {
        match &self.answer {
            Answer::Found(r) if !r.is_empty() => Some("See all results"),
            Answer::Failed { .. } => Some("Try again"),
            _ => None,
        }
    }

    fn edit(&mut self, press: KeyPress) {
        match press {
            KeyPress::Char(c) if self.text.chars().count() < MAX_CHARS => self.text.push(c),
            KeyPress::Char(_) => {}
            KeyPress::Erase => {
                self.text.pop();
            }
            KeyPress::Clear => self.text.clear(),
        }
        self.idle = 0.0;
        if self.query().chars().count() < MIN_CHARS {
            self.set_answer(Answer::None);
        }
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        let typed = match k {
            Key::Char(c) => Some(KeyPress::Char(c)),
            Key::Erase => Some(KeyPress::Erase),
            _ => None,
        };
        if let Some(press) = typed {
            self.focus = Focus::Keyboard;
            self.typing = true;
            self.edit(press);
            return Action::None;
        }
        let was_typing = std::mem::take(&mut self.typing);
        match self.focus {
            Focus::Keyboard => self.on_keyboard(k, was_typing),
            Focus::Panel => self.on_panel(k),
        }
    }

    fn on_keyboard(&mut self, k: Key, was_typing: bool) -> Action {
        match k {
            Key::Ok if was_typing => {
                self.enter_panel();
                // Not there yet: Enter again must still not press an on-screen key.
                self.typing = self.focus == Focus::Keyboard;
            }
            Key::Ok => self.edit(self.keyboard.press()),
            Key::Up => self.keyboard.up(),
            Key::Down if !self.keyboard.down() => return Action::FocusBar,
            Key::Left if !self.keyboard.left() => return Action::FocusSidebar,
            Key::Right if !self.keyboard.right() => self.enter_panel(),
            Key::Back => return Action::FocusSidebar,
            _ => {}
        }
        Action::None
    }

    fn enter_panel(&mut self) {
        if self.button().is_some() {
            self.focus = Focus::Panel;
        }
    }

    fn on_panel(&mut self, k: Key) -> Action {
        match k {
            Key::Left | Key::Back => self.focus = Focus::Keyboard,
            Key::Up if self.on_button => self.on_button = self.hits().is_empty(),
            Key::Up => self.rows.up(),
            Key::Down if self.on_button => return Action::FocusBar,
            Key::Down => self.on_button = !self.rows.down(),
            Key::Ok if self.on_button => return self.press_button(),
            Key::Ok => return self.hits().get(self.rows.selected()).map_or(Action::None, Action::from_card),
            _ => {}
        }
        Action::None
    }

    fn press_button(&mut self) -> Action {
        match &self.answer {
            Answer::Found(r) => Action::OpenSearchResults(r.clone()),
            // With no answer the text counts as not searched yet, so it is asked for again.
            _ => {
                self.set_answer(Answer::None);
                Action::None
            }
        }
    }

    pub fn update(&mut self, dt: f32) {
        self.idle += dt;
        self.rows.update(dt);
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        out.clip(Some(Rect::new(COLLAPSED_W, 0.0, W - COLLAPSED_W, H)));
        self.field(out, cx, content_focused);
        self.keyboard.view(out, cx, LEFT, TOP, content_focused && self.focus == Focus::Keyboard);
        self.panel(out, cx, content_focused && self.focus == Focus::Panel);
        out.clip(None);
    }

    fn field(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        let t = &cx.theme;
        out.rect(FIELD, t.surface, FIELD.h / 2.0);
        let (x, y, size) = (FIELD.x + 40.0, FIELD.y + 18.0, 38.0);
        if self.text.is_empty() {
            out.text(x + 12.0, y, size, t.text_dim, "Search artists, tracks, albums and playlists");
        }
        // A long text keeps its end, where the typing happens, in view.
        let max_w = FIELD.w - 96.0;
        let mut shown = self.text.as_str();
        while cx.m.text_width(shown, size) > max_w {
            let mut rest = shown.chars();
            rest.next();
            shown = rest.as_str();
        }
        out.text(x, y, size, t.text, shown);
        if content_focused && ((cx.time * 2.0) as u32).is_multiple_of(2) {
            let cx_x = x + cx.m.text_width(shown, size) + 3.0;
            out.rect(Rect::new(cx_x, FIELD.y + 20.0, 3.0, FIELD.h - 40.0), t.accent, 1.5);
        }
    }

    fn panel(&self, out: &mut DrawList, cx: &Cx, focused: bool) {
        let t = &cx.theme;
        let line = |out: &mut DrawList, s: &str| out.text(PANEL_X, TOP, 30.0, t.text_dim, &fit_text(cx.m, s, 30.0, PANEL_W));
        match &self.answer {
            Answer::None if self.pending.is_some() => {
                let a = 0.55 + 0.25 * (cx.time * 3.0).sin();
                for i in 0..QUICK {
                    let y = ROWS_TOP + i as f32 * ROW_H;
                    out.rect(Rect::new(PANEL_X, y, PANEL_W, ROW_H - 12.0), t.surface.mul_alpha(a), 20.0);
                }
            }
            Answer::None if self.text.trim().is_empty() => {}
            Answer::None if self.query().chars().count() < MIN_CHARS => line(out, "Type at least 2 characters"),
            Answer::None => {}
            Answer::Failed { message, .. } => line(out, message),
            Answer::Found(r) if r.is_empty() => line(out, &format!("No results for “{}”", r.query)),
            // The heading names the text the hits belong to: they stay while the next search is out.
            Answer::Found(r) => line(out, &format!("Top results for “{}”", r.query)),
        }
        if focused && !self.on_button {
            out.rect(self.rows.highlight(PANEL_X, PANEL_W), t.surface_focus, 22.0);
        }
        for (i, c) in self.hits().iter().enumerate() {
            hitrow::draw(out, cx, PANEL_X, self.rows.row_y(i), PANEL_W, c);
        }
        if let Some(label) = self.button() {
            let y = ROWS_TOP + self.hits().len() as f32 * ROW_H + 12.0;
            let r = Rect::new(PANEL_X, y, cx.m.text_width(label, 28.0) + 72.0, BUTTON_H);
            let (bg, fg) = if focused && self.on_button { (t.text, t.bg) } else { (t.surface_focus, t.text) };
            out.rect(r, bg, BUTTON_H / 2.0);
            ui::text_centered(out, cx.m, r, 28.0, fg, label);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn results(query: &str, n: u64) -> SearchResults {
        let top = (1..=n).map(|i| Card { title: format!("Hit{i}"), artist: Some(i), ..Card::default() }).collect();
        SearchResults { query: query.into(), top, ..SearchResults::default() }
    }

    fn type_text(s: &mut SearchScreen, text: &str) {
        for c in text.chars() {
            s.on_key(Key::Char(c));
        }
    }

    /// Typed, rested and answered.
    fn answered(query: &str, n: u64) -> SearchScreen {
        let mut s = SearchScreen::default();
        type_text(&mut s, query);
        s.update(1.0);
        assert_eq!(s.want_search().as_deref(), Some(query));
        s.set_results(results(query, n));
        s
    }

    #[test]
    fn searches_once_the_text_has_rested() {
        let mut s = SearchScreen::default();
        type_text(&mut s, "da");
        assert_eq!(s.want_search(), None, "still typing");
        s.update(0.3);
        type_text(&mut s, "f");
        s.update(0.3);
        assert_eq!(s.want_search(), None, "typing starts the wait again");
        s.update(0.2);
        assert_eq!(s.want_search().as_deref(), Some("daf"));
        assert_eq!(s.want_search(), None, "asked once");
    }

    #[test]
    fn one_character_and_extra_spaces_are_not_searches() {
        let mut s = SearchScreen::default();
        type_text(&mut s, " a ");
        s.update(1.0);
        assert_eq!(s.want_search(), None);
        let mut s = answered("daft punk", 3);
        type_text(&mut s, "  ");
        s.update(1.0);
        assert_eq!(s.want_search(), None, "the same search");
    }

    #[test]
    fn text_typed_during_a_search_is_searched_after_it() {
        let mut s = SearchScreen::default();
        type_text(&mut s, "da");
        s.update(1.0);
        s.want_search();
        type_text(&mut s, "ft");
        s.update(1.0);
        assert_eq!(s.want_search(), None, "one at a time");
        s.set_results(results("da", 2));
        assert_eq!(s.want_search().as_deref(), Some("daft"));
    }

    #[test]
    fn answers_nobody_waits_for_are_dropped() {
        let mut s = SearchScreen::default();
        s.set_results(results("old", 3));
        assert!(s.hits().is_empty());
        type_text(&mut s, "daft");
        s.update(1.0);
        s.want_search();
        for _ in 0..4 {
            s.on_key(Key::Erase);
        }
        s.set_results(results("daft", 3));
        assert!(s.hits().is_empty(), "the text was cleared meanwhile");
    }

    #[test]
    fn the_quick_answer_has_five_hits_and_then_the_button() {
        let mut s = answered("daft", 12);
        assert_eq!(s.hits().len(), 5);
        s.on_key(Key::Ok); // Enter after typing: to the results
        assert_eq!(s.focus, Focus::Panel);
        match s.on_key(Key::Ok) {
            Action::OpenArtist(p) => assert_eq!(p.id, 1),
            other => panic!("expected the first hit to open, got {other:?}"),
        }
        for _ in 0..5 {
            assert!(matches!(s.on_key(Key::Down), Action::None));
        }
        match s.on_key(Key::Ok) {
            Action::OpenSearchResults(r) => assert_eq!((r.query.as_str(), r.top.len()), ("daft", 12)),
            other => panic!("expected the results page, got {other:?}"),
        }
        assert!(matches!(s.on_key(Key::Down), Action::FocusBar));
        s.on_key(Key::Up);
        assert!(!s.on_button);
        s.on_key(Key::Back);
        assert_eq!(s.focus, Focus::Keyboard, "Back returns to the keyboard first");
        assert!(matches!(s.on_key(Key::Back), Action::FocusSidebar));
    }

    #[test]
    fn the_on_screen_keyboard_types_deletes_and_clears() {
        let mut s = SearchScreen::default();
        s.on_key(Key::Ok);
        s.on_key(Key::Right);
        s.on_key(Key::Ok);
        assert_eq!(s.text, "ab");
        for _ in 0..6 {
            s.on_key(Key::Down);
        }
        s.on_key(Key::Right);
        s.on_key(Key::Ok);
        assert_eq!(s.text, "a");
        s.on_key(Key::Right);
        s.on_key(Key::Ok);
        assert_eq!(s.text, "");
    }

    #[test]
    fn enter_after_typing_never_presses_an_on_screen_key() {
        let mut s = SearchScreen::default();
        type_text(&mut s, "daft");
        s.on_key(Key::Ok);
        s.on_key(Key::Ok);
        assert_eq!(s.text, "daft");
    }

    #[test]
    fn nothing_found_leaves_nothing_to_focus() {
        let mut s = answered("zzz", 0);
        s.on_key(Key::Ok);
        assert_eq!(s.focus, Focus::Keyboard);
    }

    #[test]
    fn a_failed_search_is_only_repeated_on_request() {
        let mut s = SearchScreen::default();
        type_text(&mut s, "daft");
        s.update(1.0);
        s.want_search();
        s.set_failed("daft".into(), "no network".into());
        s.update(1.0);
        assert_eq!(s.want_search(), None, "no request loop");
        s.on_key(Key::Ok);
        s.on_key(Key::Ok);
        assert_eq!(s.want_search().as_deref(), Some("daft"));
    }
}
