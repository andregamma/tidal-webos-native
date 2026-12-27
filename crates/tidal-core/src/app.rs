use crate::anim::Smooth;
use crate::draw::DrawList;
use crate::geom::{Color, Rect};
use crate::i18n;
use crate::images::Images;
use crate::input::Key;
use crate::quality::Quality;
use crate::model::{ArtistPreview, CollectionPreview, CollectionRef, Track};
use crate::queue::Queue;
use crate::screens::{
    artist::ArtistScreen, collection::CollectionScreen, home::HomeScreen, liked::LikedScreen, login::LoginScreen,
    player::PlayerScreen, search::SearchScreen, search_results::SearchResultsScreen, settings::SettingsScreen,
    sidebar::{self, Sidebar, NOW_PLAYING}, Action,
};
use crate::services::{AppSide, Cmd, Evt};
use crate::text::{fit_text, TextMetrics};
use crate::theme::Theme;
use crate::widgets::minibar::{self, BarAction, MiniBar};
use crate::{ui, Cx, H, W};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Login,
    Home,
    Search,
    Liked,
    /// An album, a playlist or a mix, opened from a card.
    Collection,
    /// An artist's page, opened from a card.
    Artist,
    /// All the results of a search, opened from the Search page.
    SearchResults,
    Player,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Sidebar,
    Content,
    /// The mini bar (play/pause, open player).
    Bar,
}

/// A page pushed on top of a sidebar page (an album, an artist...). Each keeps its own screen, so
/// Back shows the page below exactly as it was left, without loading it again.
/// Boxed: a screen is large, and the stack moves them around.
enum Page {
    Collection(Box<CollectionScreen>),
    Artist(Box<ArtistScreen>),
    SearchResults(Box<SearchResultsScreen>),
}

impl Page {
    fn route(&self) -> Route {
        match self {
            Page::Collection(_) => Route::Collection,
            Page::Artist(_) => Route::Artist,
            Page::SearchResults(_) => Route::SearchResults,
        }
    }

    fn on_key(&mut self, k: Key) -> Action {
        match self {
            Page::Collection(c) => c.on_key(k),
            Page::Artist(a) => a.on_key(k),
            Page::SearchResults(s) => s.on_key(k),
        }
    }

    fn update(&mut self, dt: f32) {
        match self {
            Page::Collection(c) => c.update(dt),
            Page::Artist(a) => a.update(dt),
            Page::SearchResults(s) => s.update(dt),
        }
    }

    fn set_bottom_inset(&mut self, px: f32) {
        match self {
            Page::Collection(c) => c.set_bottom_inset(px),
            Page::Artist(a) => a.set_bottom_inset(px),
            Page::SearchResults(s) => s.set_bottom_inset(px),
        }
    }

    fn view(&self, out: &mut DrawList, cx: &Cx, content_focused: bool) {
        match self {
            Page::Collection(c) => c.view(out, cx, content_focused),
            Page::Artist(a) => a.view(out, cx, content_focused),
            Page::SearchResults(s) => s.view(out, cx, content_focused),
        }
    }
}

/// Deepest the page stack gets; opening one more forgets the oldest (Back then reaches the sidebar
/// page sooner). Each page holds its loaded list, so this bounds memory on a TV.
const MAX_PAGES: usize = 8;

/// The "close the app?" question Back opens on the sidebar.
///
/// webOS's own exit popup belongs to the platform and cannot be asked for: for a web app it is
/// `webOS.platformBack()`, and for a native one it is what the TV does when the app does *not* claim
/// the remote's Back key (`SDL_WEBOS_ACCESS_POLICY_KEYS_BACK`, see `tidal-sdl`). This app claims the
/// key, so it draws the same question itself.
struct ExitDialog {
    /// Which answer has the focus: `false` = stay (the safe default), `true` = close.
    quit_focused: bool,
}

/// Where the app begins (handy for the simulator / screenshots).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Login,
    Home,
    Search,
    Liked,
    Settings,
    /// The empty collection layout (for `--screen=collection`).
    Collection,
    /// The artist page while it loads (for `--screen=artist`).
    Artist,
}

pub struct App {
    pub theme: Theme,
    route: Route,
    /// Where Back from the player returns to.
    return_to: Route,
    focus: Focus,
    sidebar: Sidebar,
    login: LoginScreen,
    home: HomeScreen,
    search: SearchScreen,
    liked: LikedScreen,
    /// Pages stacked on `base` (albums, playlists, mixes...), the last one on screen. Back pops one.
    pages: Vec<Page>,
    /// The sidebar page (Home, Search, Liked, Settings) under the stack: where Back from the last page goes.
    base: Route,
    /// The list the current track was started from; playback continues through it.
    queue: Option<Queue>,
    player: PlayerScreen,
    settings: SettingsScreen,
    minibar: MiniBar,
    /// Current language (`pt-BR`): the key for the app's own texts once i18n lands, and what the
    /// backend was told to ask the service for.
    locale: String,
    svc: AppSide,
    time: f32,
    fade: Smooth,
    toast: Option<(String, f32)>,
    quit: bool,
    /// Streaming quality the user asked for (Settings). The backend caps it by the account's
    /// ceiling; `Max` (the default) means "the best available".
    quality: Quality,
    /// Back presses before this time are ignored (key repeat / duplicate events).
    back_guard: f32,
    /// Set while Back on the sidebar is asking whether to close the app (see [`ExitDialog`]).
    exit_dialog: Option<ExitDialog>,
    /// Debug (`--artist=ID`): the artist page to open once signed in.
    open_artist: Option<u64>,
}

impl App {
    pub fn new(svc: AppSide, theme: Theme, start: Start) -> Self {
        let mut app = App {
            theme,
            route: Route::Login,
            return_to: Route::Home,
            focus: Focus::Content,
            sidebar: Sidebar::new(),
            login: LoginScreen::default(),
            home: HomeScreen::default(),
            search: SearchScreen::default(),
            liked: LikedScreen::default(),
            pages: Vec::new(),
            base: Route::Home,
            queue: None,
            player: PlayerScreen::new(),
            settings: SettingsScreen::default(),
            minibar: MiniBar::new(),
            locale: i18n::DEFAULT_LOCALE.to_string(),
            svc,
            time: 0.0,
            fade: Smooth::new(0.0).with_rate(10.0),
            toast: None,
            quit: false,
            quality: Quality::default(),
            back_guard: 0.0,
            exit_dialog: None,
            open_artist: None,
        };
        app.settings.set_quality(app.quality);
        match start {
            Start::Login => {
                app.fade.snap(1.0);
                app.send(Cmd::Boot);
            }
            Start::Home => app.enter_main(Route::Home),
            Start::Search => app.enter_main(Route::Search),
            Start::Liked => app.enter_main(Route::Liked),
            Start::Settings => app.enter_main(Route::Settings),
            Start::Collection => {
                let mut page = CollectionScreen::default();
                page.open(CollectionPreview {
                    r: crate::model::CollectionRef::Album(0),
                    title: "Album".into(),
                    subtitle: String::new(),
                    art: None,
                    art_seed: 0,
                });
                app.push_page(Page::Collection(Box::new(page)));
            }
            Start::Artist => {
                let mut page = ArtistScreen::default();
                page.open(ArtistPreview { id: 0, name: "Artist".into(), art: None, art_seed: 0 });
                app.push_page(Page::Artist(Box::new(page)));
            }
        }
        app
    }

    /// Start with the saved language. Only sets what is shown: the backend reads the same saved
    /// value on its own, so no command is sent.
    pub fn with_locale(mut self, code: &str) -> Self {
        self.locale = i18n::resolve(code).to_string();
        self.settings.set_locale(&self.locale);
        self
    }

    /// Current language code (`pt-BR`).
    pub fn locale(&self) -> &str {
        &self.locale
    }

    /// Start with the saved audio quality. Only sets what is shown, like [`App::with_locale`]: the
    /// backend reads the same saved value on its own, so no command is sent.
    pub fn with_quality(mut self, quality: Quality) -> Self {
        self.quality = quality;
        self.settings.set_quality(quality);
        self
    }

    /// Streaming quality the user chose (`Max` = best the account allows).
    pub fn quality(&self) -> Quality {
        self.quality
    }

    /// The user picked a quality: tell the backend (applies + persists it).
    fn change_quality(&mut self, quality: Quality) {
        if quality == self.quality {
            return;
        }
        self.quality = quality;
        self.settings.set_quality(quality);
        self.send(Cmd::SetQuality(quality));
        self.toast = Some((format!("Audio quality: {}", quality.label()), 3.0));
    }

    /// The user picked a language: tell the backend (applies + persists it) and refetch what the
    /// service localises.
    fn change_locale(&mut self, code: String) {
        let code = i18n::resolve(&code).to_string();
        if code == self.locale {
            return;
        }
        self.locale = code.clone();
        self.settings.set_locale(&code);
        self.send(Cmd::SetLocale(code.clone()));
        self.send(Cmd::LoadHome);
        self.toast = Some((format!("Language: {}", i18n::language_name(&code)), 3.0));
    }

    pub fn route(&self) -> Route {
        self.route
    }

    /// Set when the user pressed Back on the root of the app.
    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// True while the mini bar is (or is sliding) on screen.
    pub fn mini_bar_visible(&self) -> bool {
        self.minibar.is_shown()
    }

    /// The page Back in the player returns to. Never the player itself or login: a stale value
    /// would make Back go nowhere (or ask for a sign-in), so it falls back to Home. A stacked page
    /// that is gone (the stack was left meanwhile) means the page under it.
    fn back_target(&self) -> Route {
        match self.return_to {
            Route::Player | Route::Login => Route::Home,
            r if is_stacked(r) => self.top_route(),
            r => r,
        }
    }

    /// What is on screen when no full-screen route (player, login) covers it.
    fn top_route(&self) -> Route {
        self.pages.last().map_or(self.base, Page::route)
    }

    /// Open a page on top of the current one. From a sidebar page the stack starts afresh; from the
    /// player it goes on top of the pages the player was covering.
    fn push_page(&mut self, page: Page) {
        if !is_stacked(self.route) && !matches!(self.route, Route::Player | Route::Login) {
            self.pages.clear();
            self.base = self.route;
        }
        if self.pages.len() >= MAX_PAGES {
            self.pages.remove(0);
        }
        let route = page.route();
        self.pages.push(page);
        self.goto(route);
        self.focus = Focus::Content;
    }

    /// Open an artist's page. One already in the stack is gone back to instead (with its tab and
    /// scroll), so artist → album → "Go to artist" does not pile up copies of the same page.
    fn open_artist_page(&mut self, p: ArtistPreview) {
        let open = self.pages.iter().rposition(|pg| matches!(pg, Page::Artist(a) if a.showing() == Some(p.id)));
        if let Some(i) = open {
            self.pages.truncate(i + 1);
            // A page that failed to load is asked for again: going back to it is the retry.
            let id = p.id;
            let retry = match self.pages.last_mut() {
                Some(Page::Artist(a)) if a.is_failed() => {
                    a.open(p);
                    true
                }
                _ => false,
            };
            if retry {
                self.send(Cmd::LoadArtist(id));
            }
            self.goto(Route::Artist);
            self.focus = Focus::Content;
            return;
        }
        let id = p.id;
        let mut page = ArtistScreen::default();
        page.open(p);
        self.send(Cmd::LoadArtist(id));
        self.push_page(Page::Artist(Box::new(page)));
    }

    /// The sidebar entry a page belongs to: a stacked page belongs to the one under the stack.
    fn section(&self) -> Route {
        if is_stacked(self.route) {
            self.base
        } else {
            self.route
        }
    }

    /// Back from a stacked page: the one below, or the sidebar page under the stack.
    fn pop_page(&mut self) {
        self.pages.pop();
        let route = self.top_route();
        self.goto(route);
    }

    /// Where a loaded collection goes: every page showing it that is still waiting (it may no
    /// longer be on top, and the same album can be stacked twice). A page already filled keeps its
    /// list and selection.
    fn collections_for<'a>(&'a mut self, r: &'a CollectionRef) -> impl Iterator<Item = &'a mut CollectionScreen> {
        self.pages.iter_mut().filter_map(move |p| match p {
            Page::Collection(c) if c.is_loading() && c.showing() == Some(r) => Some(c.as_mut()),
            _ => None,
        })
    }

    /// Every page showing this collection, loaded or not.
    fn collections_showing<'a>(&'a mut self, r: &'a CollectionRef) -> impl Iterator<Item = &'a mut CollectionScreen> {
        self.pages.iter_mut().filter_map(move |p| match p {
            Page::Collection(c) if c.showing() == Some(r) => Some(c.as_mut()),
            _ => None,
        })
    }

    /// Where a loaded artist goes: every page showing it that is still waiting.
    fn artists_for(&mut self, id: u64) -> impl Iterator<Item = &mut ArtistScreen> {
        self.pages.iter_mut().filter_map(move |p| match p {
            Page::Artist(a) if a.is_loading() && a.showing() == Some(id) => Some(a.as_mut()),
            _ => None,
        })
    }

    /// Every results page on the stack; each takes only the batches it asked for.
    fn search_pages(&mut self) -> impl Iterator<Item = &mut SearchResultsScreen> {
        self.pages.iter_mut().filter_map(|p| match p {
            Page::SearchResults(s) => Some(s.as_mut()),
            _ => None,
        })
    }

    /// Whether a physical keyboard should type (`Key::Char`, `Key::Erase`) instead of standing in
    /// for the remote.
    pub fn wants_text(&self) -> bool {
        self.route == Route::Search && self.focus == Focus::Content && self.exit_dialog.is_none()
    }

    fn has_track(&self) -> bool {
        self.player.track_id().is_some()
    }

    /// The bar shows on every page except full-screen ones (login, the player itself).
    fn bar_available(&self) -> bool {
        self.has_track() && !matches!(self.route, Route::Login | Route::Player)
    }

    /// Open the full player for what is already playing (from the sidebar or the mini bar).
    fn open_player(&mut self) {
        if matches!(self.route, Route::Login | Route::Player) {
            return;
        }
        if !self.has_track() {
            self.toast = Some(("Nothing is playing".into(), 3.0));
            return;
        }
        self.return_to = self.route;
        self.goto(Route::Player);
        self.focus = Focus::Content;
    }

    /// Play/pause from any page. A finished or failed stream is loaded again instead.
    fn toggle_playback(&mut self) {
        if !self.has_track() {
            return;
        }
        if self.player.is_dead() {
            self.restart_playback();
        } else {
            let c = self.player.toggle();
            let _ = self.svc.player.send(c);
        }
    }

    fn restart_playback(&mut self) {
        if let Some((track_id, duration)) = self.player.restart() {
            self.send(Cmd::Play { track_id, duration });
        }
    }

    /// Hand a track to the backend and the player. Navigating is the caller's business: continuing
    /// a list must not pull the user out of the page they are on.
    fn load_track(&mut self, track: Track) {
        if self.player.track_id() == Some(track.id) {
            // Same track: only a finished/failed one is reloaded.
            if self.player.is_dead() {
                self.restart_playback();
            }
            return;
        }
        self.send(Cmd::LoadLyrics(track.id));
        self.send(Cmd::Play { track_id: track.id, duration: track.duration });
        self.player.open(track);
    }

    fn send(&self, c: Cmd) {
        let _ = self.svc.tx.send(c);
    }

    /// Back on the sidebar asks instead of closing: the sidebar is one press away from a page and
    /// the remote's Back sits under the thumb.
    fn open_exit_dialog(&mut self) {
        self.exit_dialog = Some(ExitDialog { quit_focused: false });
    }

    /// Keys while the question is open: Left/Right pick an answer, OK takes it, Back stays.
    fn on_exit_dialog(&mut self, k: Key) {
        let Some(d) = self.exit_dialog.as_mut() else { return };
        match k {
            Key::Left | Key::Right | Key::Up | Key::Down => d.quit_focused = !d.quit_focused,
            Key::Ok => {
                let quit = d.quit_focused;
                self.exit_dialog = None;
                self.quit = quit;
            }
            Key::Back => self.exit_dialog = None,
            _ => {}
        }
    }

    fn enter_main(&mut self, route: Route) {
        self.send(Cmd::LoadHome);
        self.send(Cmd::LoadLiked { offset: 0 });
        self.send(Cmd::LoadAccount);
        self.goto(route);
        self.focus = Focus::Content;
        if let Some(id) = self.open_artist.take() {
            let mut page = ArtistScreen::default();
            page.open(ArtistPreview { id, name: String::new(), art: None, art_seed: id });
            self.send(Cmd::LoadArtist(id));
            self.push_page(Page::Artist(Box::new(page)));
        }
    }

    /// Debug: open this artist's page as soon as the app is signed in (the simulator's
    /// `--artist=ID`, for looking at a live artist page without navigating to one).
    pub fn with_artist_on_start(mut self, id: u64) -> Self {
        self.open_artist = Some(id);
        self
    }

    fn goto(&mut self, route: Route) {
        // A sidebar page is a new root: whatever was stacked on the old one is dropped.
        if let Some(entry) = sidebar_entry(route) {
            self.pages.clear();
            self.base = route;
            self.sidebar.select(entry);
        }
        self.route = route;
        self.fade.snap(0.0);
        self.fade.set(1.0);
    }

    fn pump_events(&mut self) {
        while let Ok(evt) = self.svc.rx.try_recv() {
            match evt {
                Evt::LoginRequired => {
                    self.settings.clear_account();
                    self.search = SearchScreen::default();
                    self.login.set_checking();
                    self.send(Cmd::StartLogin);
                }
                Evt::PkceLogin { qr_url, paste_url, expires_in } => {
                    self.login.set_pkce(&qr_url, paste_url.as_deref(), expires_in, self.time)
                }
                Evt::FallbackOffered(reason) => self.login.set_offer(reason),
                Evt::LoginCancelled => self.login.set_idle(),
                Evt::LoginCode { user_code, verify_url, qr_url, expires_in } => {
                    self.login.set_code(user_code, verify_url, &qr_url, expires_in, self.time)
                }
                Evt::LoggedIn { max_quality } => match max_quality {
                    // The service says the account cannot stream HiRes (the fallback never does):
                    // say so before dropping the user into the library.
                    Some(q) if !is_hi_res(&q) => {
                        self.goto(Route::Login);
                        self.login.set_reduced_quality(q);
                    }
                    _ => self.enter_main(Route::Home),
                },
                Evt::LoginFailed(msg) => {
                    if self.route != Route::Login {
                        self.goto(Route::Login);
                    }
                    self.login.set_failed(msg);
                }
                Evt::Home(shelves) => self.home.set_shelves(shelves),
                Evt::Liked(page) => self.liked.add_page(page),
                Evt::LikedFailed { offset, message } => {
                    self.liked.page_failed(offset);
                    self.toast = Some((format!("Could not load liked songs: {message}"), 4.0));
                }
                Evt::Collection(r, c) => {
                    for page in self.collections_for(&r) {
                        page.set_collection(c.clone());
                    }
                }
                Evt::CollectionFailed(r, m) => {
                    for page in self.collections_for(&r) {
                        page.set_failed(m.clone());
                    }
                }
                // Each copy of the page takes the batch only if it asked for it.
                Evt::CollectionTracks(r, batch) => {
                    for page in self.collections_showing(&r) {
                        page.add_tracks(batch.clone());
                    }
                }
                Evt::CollectionTracksFailed { r, offset, message } => {
                    for page in self.collections_showing(&r) {
                        page.tracks_failed(offset);
                    }
                    self.toast = Some((format!("Could not load more tracks: {message}"), 4.0));
                }
                Evt::Artist(id, a) => {
                    for page in self.artists_for(id) {
                        page.set_artist(a.clone());
                    }
                }
                Evt::ArtistFailed(id, m) => {
                    for page in self.artists_for(id) {
                        page.set_failed(m.clone());
                    }
                }
                Evt::Search(r) => self.search.set_results(r),
                Evt::SearchFailed { query, message } => self.search.set_failed(query, message),
                Evt::SearchMore(query, batch) => {
                    for page in self.search_pages() {
                        page.add_batch(&query, batch.clone());
                    }
                }
                Evt::SearchMoreFailed { query, kind, offset, message } => {
                    for page in self.search_pages() {
                        page.batch_failed(&query, kind, offset);
                    }
                    self.toast = Some((message, 4.0));
                }
                Evt::Account(account) => self.settings.set_account(account),
                Evt::Lyrics { track_id, lines, synced } => self.player.set_lyrics(track_id, lines, synced),
                Evt::StreamInfo(i) => self.player.set_stream_info(i),
                Evt::Position(s) => self.player.set_position(s),
                Evt::Seeked(s) => self.player.on_seeked(s),
                // Continue through the list this track came from; at its end, the old stopped state.
                Evt::TrackEnded => match self.queue.as_mut().and_then(Queue::advance) {
                    Some(track) => self.load_track(track),
                    None => self.player.on_ended(),
                },
                Evt::PlaybackError(m) => {
                    self.player.on_failed();
                    self.toast = Some((m, 5.0));
                }
                Evt::Error(e) => self.toast = Some((e, 4.0)),
            }
        }
    }

    pub fn on_key(&mut self, k: Key) {
        if k == Key::Back {
            if self.time < self.back_guard {
                return;
            }
            self.back_guard = self.time + 0.35;
        }
        // The exit question owns every key while it is open.
        if self.exit_dialog.is_some() {
            self.on_exit_dialog(k);
            return;
        }
        // Play/pause works on every page that shows the bar (the player screen handles it itself).
        if k == Key::PlayPause && !matches!(self.route, Route::Login | Route::Player) {
            self.toggle_playback();
            return;
        }
        match self.route {
            Route::Login => match self.login.on_key(k) {
                Action::Back => self.quit = true,
                Action::RetryLogin => self.send(Cmd::StartLogin),
                Action::UseFallback => self.send(Cmd::StartLoginFallback),
                Action::CancelLogin => self.send(Cmd::CancelLogin),
                Action::Continue => self.enter_main(Route::Home),
                _ => {}
            },
            Route::Player => {
                if matches!(k, Key::Ok | Key::PlayPause) && self.player.is_dead() {
                    self.restart_playback();
                    return;
                }
                match self.player.on_key(k) {
                    // Leaving the player never stops the music: the mini bar takes over.
                    // Back never quits from here, whatever the platform sent (on the TV the
                    // remote's Back arrives as a close request, see `tidal-sdl/src/main.rs`).
                    Action::Back => {
                        let r = self.back_target();
                        self.goto(r);
                        self.focus = Focus::Content;
                    }
                    Action::Transport(c) => {
                        let _ = self.svc.player.send(c);
                    }
                    // "Go to artist": the page opens over the ones the player was covering.
                    Action::OpenArtist(p) => self.open_artist_page(p),
                    // Shortcut from the player: Settings, on the quality field.
                    Action::OpenQuality => {
                        self.goto(Route::Settings);
                        self.focus = Focus::Content;
                        self.settings.focus_quality();
                    }
                    _ => {}
                }
            }
            Route::Home
            | Route::Search
            | Route::Liked
            | Route::Settings
            | Route::Collection
            | Route::Artist
            | Route::SearchResults => match self.focus {
                Focus::Sidebar => match k {
                    Key::Up => self.sidebar.move_sel(-1),
                    Key::Down => self.sidebar.move_sel(1),
                    Key::Ok | Key::Right if self.sidebar.sel == NOW_PLAYING => self.open_player(),
                    Key::Ok | Key::Right => {
                        let r = match self.sidebar.sel {
                            sidebar::HOME => Route::Home,
                            sidebar::SEARCH => Route::Search,
                            sidebar::LIKED => Route::Liked,
                            _ => Route::Settings,
                        };
                        // Right on the entry the page belongs to only closes the sidebar: on an
                        // artist or album page opened from Home it must not drop back to Home. OK
                        // on that entry, or any key on another one, goes to that page.
                        let stay = r == self.section() && (k == Key::Right || r == self.route);
                        if !stay {
                            self.goto(r);
                        }
                        self.focus = Focus::Content;
                    }
                    // On a stacked page Back just closes the sidebar: the page is still there to go
                    // back from. On a sidebar page there is nothing under it but leaving the app.
                    Key::Back if is_stacked(self.route) => {
                        self.sidebar.select(sidebar_entry(self.base).unwrap_or(sidebar::HOME));
                        self.focus = Focus::Content;
                    }
                    Key::Back => self.open_exit_dialog(),
                    _ => {}
                },
                Focus::Content => {
                    let action = match self.route {
                        Route::Home => self.home.on_key(k),
                        Route::Search => self.search.on_key(k),
                        Route::Settings => self.settings.on_key(k),
                        Route::Collection | Route::Artist | Route::SearchResults => match self.pages.last_mut() {
                            Some(page) => page.on_key(k),
                            None => Action::None,
                        },
                        _ => self.liked.on_key(k),
                    };
                    match action {
                        Action::None
                        | Action::RetryLogin
                        | Action::UseFallback
                        | Action::CancelLogin
                        | Action::Continue
                        | Action::Transport(_) => {}
                        // Only a stacked page returns this: Back pops it instead of opening the sidebar.
                        Action::Back => {
                            if is_stacked(self.route) {
                                self.pop_page();
                            }
                        }
                        Action::OpenCollection(p) => {
                            let r = p.r.clone();
                            let mut page = CollectionScreen::default();
                            page.open(p);
                            self.send(Cmd::LoadCollection(r));
                            self.push_page(Page::Collection(Box::new(page)));
                        }
                        Action::OpenArtist(p) => self.open_artist_page(p),
                        Action::OpenSearchResults(r) => {
                            self.push_page(Page::SearchResults(Box::new(SearchResultsScreen::new(*r))));
                        }
                        Action::Toast(m) => self.toast = Some((m, 3.0)),
                        Action::SetLocale(code) => self.change_locale(code),
                        Action::SetQuality(q) => self.change_quality(q),
                        Action::OpenQuality => {
                            self.goto(Route::Settings);
                            self.focus = Focus::Content;
                            self.settings.focus_quality();
                        }
                        Action::FocusSidebar => self.focus = Focus::Sidebar,
                        Action::FocusBar => {
                            if self.has_track() {
                                self.focus = Focus::Bar;
                                self.minibar.focus();
                            }
                        }
                        Action::Play(track) => {
                            // A single track has nothing behind it.
                            self.queue = None;
                            self.return_to = self.route;
                            self.load_track(track);
                            self.goto(Route::Player);
                        }
                        Action::PlayFrom { tracks, index } => {
                            let Some(queue) = Queue::new(tracks, index) else { return };
                            let track = queue.current().clone();
                            self.queue = Some(queue);
                            self.return_to = self.route;
                            self.load_track(track);
                            self.goto(Route::Player);
                        }
                    }
                }
                Focus::Bar => match self.minibar.on_key(k) {
                    BarAction::None => {}
                    BarAction::Leave => self.focus = Focus::Content,
                    BarAction::TogglePlay => self.toggle_playback(),
                    BarAction::OpenPlayer => self.open_player(),
                },
            },
        }
    }

    pub fn update(&mut self, dt: f32, keys: &[Key]) {
        self.time += dt;
        self.pump_events();
        for &k in keys {
            self.on_key(k);
        }
        self.fade.update(dt);
        self.sidebar.update(dt, self.focus == Focus::Sidebar && self.route != Route::Player);
        // The player keeps its clock running on every page: the mini bar mirrors it.
        self.player.update(dt);
        match self.route {
            Route::Home => self.home.update(dt),
            Route::Search => self.search.update(dt),
            Route::Liked => self.liked.update(dt),
            Route::Collection | Route::Artist | Route::SearchResults => self.update_top_page(dt),
            Route::Settings => self.settings.update(dt),
            Route::Player | Route::Login => {}
        }
        let inset = if self.has_track() { minibar::RESERVED } else { 0.0 };
        self.home.set_bottom_inset(inset);
        self.liked.set_bottom_inset(inset);
        for page in &mut self.pages {
            page.set_bottom_inset(inset);
        }
        self.settings.set_bottom_inset(inset);
        self.minibar.update(dt, self.bar_available());
        if self.focus == Focus::Bar && !self.bar_available() {
            self.focus = Focus::Content;
        }
        // Keep list screens animating even when hidden behind the player.
        if self.route == Route::Player {
            self.home.update(dt);
            self.liked.update(dt);
            self.update_top_page(dt);
        }
        self.load_more();
        if let Some((_, t)) = &mut self.toast {
            *t -= dt;
            if *t <= 0.0 {
                self.toast = None;
            }
        }
    }

    /// The Search page asks for the typed text. Infinite scroll: the list on screen asks for its next batch when the selection nears the end
    /// of what is loaded.
    fn load_more(&mut self) {
        match self.route {
            Route::Search => {
                if let Some(query) = self.search.want_search() {
                    self.send(Cmd::Search(query));
                }
            }
            Route::SearchResults => {
                if let Some(Page::SearchResults(s)) = self.pages.last_mut() {
                    if let Some((query, kind, offset)) = s.want_more() {
                        self.send(Cmd::SearchMore { query, kind, offset });
                    }
                }
            }
            Route::Liked => {
                if let Some(offset) = self.liked.want_more() {
                    self.send(Cmd::LoadLiked { offset });
                }
            }
            Route::Collection => {
                if let Some(Page::Collection(c)) = self.pages.last_mut() {
                    if let Some((r, offset)) = c.want_more() {
                        self.send(Cmd::LoadCollectionTracks { r, offset });
                    }
                }
            }
            _ => {}
        }
    }

    fn update_top_page(&mut self, dt: f32) {
        if let Some(page) = self.pages.last_mut() {
            page.update(dt);
        }
    }

    pub fn view(&self, out: &mut DrawList, m: &dyn TextMetrics, images: &dyn Images) {
        let cx = Cx { theme: &self.theme, m, images, time: self.time };
        let content_focused = self.focus == Focus::Content;

        out.set_alpha(self.fade.value);
        match self.route {
            Route::Login => self.login.view(out, &cx),
            Route::Home => self.home.view(out, &cx, content_focused),
            Route::Search => self.search.view(out, &cx, content_focused),
            Route::Liked => self.liked.view(out, &cx, content_focused),
            Route::Collection | Route::Artist | Route::SearchResults => {
                if let Some(page) = self.pages.last() {
                    page.view(out, &cx, content_focused);
                }
            }
            Route::Player => self.player.view(out, &cx),
            Route::Settings => self.settings.view(out, &cx, content_focused),
        }
        out.set_alpha(1.0);

        // Above the page, below the sidebar overlay and the toast.
        if let Some(np) = self.player.now_playing() {
            self.minibar.view(out, &cx, &np, self.focus == Focus::Bar);
        }

        if !matches!(self.route, Route::Login | Route::Player) {
            // A stacked page is not a sidebar entry: the rail shows with nothing selected.
            let current = sidebar_entry(self.route).unwrap_or(usize::MAX);
            self.sidebar.view(out, &cx, current);
        }

        if let Some((msg, _)) = &self.toast {
            let s = fit_text(m, msg, 28.0, 1200.0);
            let w = m.text_width(&s, 28.0) + 64.0;
            let lift = if self.bar_available() { minibar::RESERVED } else { 0.0 };
            let r = Rect::new((W - w) / 2.0, H - 140.0 - lift, w, 64.0);
            out.rect(r, Color::BLACK.with_alpha(0.85), 20.0);
            ui::text_centered(out, m, r, 28.0, self.theme.text, &s);
        }

        // Above everything else: it is the only thing that can be acted on while it is open.
        self.exit_dialog_view(out, &cx);
    }

    fn exit_dialog_view(&self, out: &mut DrawList, cx: &Cx) {
        let Some(d) = &self.exit_dialog else { return };
        let t = cx.theme;
        let (w, h) = (820.0, 360.0);
        let box_ = Rect::new((W - w) / 2.0, (H - h) / 2.0, w, h);
        out.rect(Rect::new(0.0, 0.0, W, H), Color::BLACK.with_alpha(0.6), 0.0);
        out.rect(box_, t.surface, 28.0);
        let title = Rect::new(box_.x, box_.y + 64.0, w, 48.0);
        ui::text_centered(out, cx.m, title, 38.0, t.text, "Close the app?");
        let hint = Rect::new(box_.x, box_.y + 132.0, w, 36.0);
        ui::text_centered(out, cx.m, hint, 24.0, t.text_dim, "Back keeps the app open.");

        let (bw, bh, gap) = (300.0, 76.0, 40.0);
        let x0 = box_.x + (w - (bw * 2.0 + gap)) / 2.0;
        let y = box_.bottom() - 56.0 - bh;
        for (i, label) in ["Cancel", "Quit"].iter().enumerate() {
            let r = Rect::new(x0 + i as f32 * (bw + gap), y, bw, bh);
            let focused = d.quit_focused == (i == 1);
            let bg = if focused { t.accent } else { t.surface_focus };
            let fg = if focused { t.bg } else { t.text };
            out.rect(r, bg, bh / 2.0);
            ui::text_centered(out, cx.m, r, 28.0, fg, label);
        }
    }
}

/// `HI_RES_LOSSLESS` is the tier this app exists for: anything else is "not HiRes".
/// Routes that live on the page stack (as opposed to the sidebar pages and full-screen routes).
/// The sidebar entry of a sidebar page, `None` for the other routes.
fn sidebar_entry(route: Route) -> Option<usize> {
    match route {
        Route::Home => Some(sidebar::HOME),
        Route::Search => Some(sidebar::SEARCH),
        Route::Liked => Some(sidebar::LIKED),
        Route::Settings => Some(sidebar::SETTINGS),
        _ => None,
    }
}

fn is_stacked(route: Route) -> bool {
    matches!(route, Route::Collection | Route::Artist | Route::SearchResults)
}

fn is_hi_res(quality: &str) -> bool {
    let q = quality.to_ascii_uppercase();
    q.contains("HI_RES") || q.contains("HIRES")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Card, Collection, CollectionRef, Shelf, Track, TrackPage};
    use crate::draw::Cmd as Draw;
    use crate::services::{channel_pair, channels, PlayerCmd, PlayerSide, BackendSide};
    use crate::text::MonoMetrics;

    #[test]
    fn headless_frame_and_flow() {
        let (app_side, backend) = channel_pair();
        let mut app = App::new(app_side, Theme::default(), Start::Home);
        let track = Track { id: 7, title: "T".into(), artist: "A".into(), album: "B".into(), duration: 60.0, art: None, main_artist: None };
        let shelf = Shelf {
            title: "S".into(),
            cards: vec![Card { title: "c".into(), subtitle: "s".into(), art_seed: 1, art: None, play: Some(track), open: None, artist: None }],
        };
        backend.tx.send(Evt::Home(vec![shelf])).unwrap();

        let mut list = DrawList::new();
        app.update(1.0 / 60.0, &[]);
        list.clear();
        app.view(&mut list, &MonoMetrics, &crate::images::NoImages);
        assert!(!list.cmds.is_empty());

        // OK on the focused card opens the player and requests lyrics.
        app.update(1.0 / 60.0, &[Key::Ok]);
        assert_eq!(app.route(), Route::Player);
        let cmds: Vec<Cmd> = backend.rx.try_iter().collect();
        assert!(cmds.iter().any(|c| matches!(c, Cmd::LoadLyrics(7))));
        assert!(cmds.iter().any(|c| matches!(c, Cmd::Play { track_id: 7, .. })));

        // Back returns to Home.
        app.update(1.0 / 60.0, &[Key::Back]);
        assert_eq!(app.route(), Route::Home);
    }

    // ---- mini bar / persistent playback ------------------------------------------------

    fn track(id: u64) -> Track {
        Track { id, title: format!("Title{id}"), artist: "A".into(), album: "B".into(), duration: 60.0, art: None, main_artist: None }
    }

    fn shelf_of(ids: &[u64]) -> Shelf {
        Shelf {
            title: "S".into(),
            cards: ids
                .iter()
                .map(|&i| Card { title: "c".into(), subtitle: "s".into(), art_seed: i, art: None, play: Some(track(i)), open: None, artist: None })
                .collect(),
        }
    }

    /// Home with one shelf of playable cards (ids 1, 2, ...), plus the channel ends a test inspects.
    fn home_app(ids: &[u64]) -> (App, BackendSide, PlayerSide) {
        let c = channels();
        let mut app = App::new(c.app, Theme::default(), Start::Home);
        c.backend.tx.send(Evt::Home(vec![shelf_of(ids)])).unwrap();
        app.update(1.0 / 60.0, &[]);
        (app, c.backend, c.player)
    }

    /// Advance past the 0.35 s Back debounce and the bar's slide animation.
    fn settle(app: &mut App) {
        for _ in 0..90 {
            app.update(1.0 / 60.0, &[]);
        }
    }

    fn press(app: &mut App, k: Key) {
        settle(app);
        app.update(1.0 / 60.0, &[k]);
    }

    fn player_cmds(p: &PlayerSide) -> Vec<PlayerCmd> {
        p.rx.try_iter().collect()
    }

    fn texts(app: &App) -> Vec<String> {
        let mut list = DrawList::new();
        app.view(&mut list, &MonoMetrics, &crate::images::NoImages);
        list.cmds.iter().filter_map(|c| if let Draw::Text { text, .. } = c { Some(text.clone()) } else { None }).collect()
    }

    #[test]
    fn back_from_player_keeps_the_music_playing() {
        let (mut app, _be, player) = home_app(&[1]);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
        assert!(!player_cmds(&player).iter().any(|c| matches!(c, PlayerCmd::Stop)), "Back must not stop playback");
        assert!(app.player.now_playing().unwrap().playing);
    }

    #[test]
    fn back_in_the_player_only_leaves_the_player() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);

        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
        assert!(!app.should_quit(), "Back in the player must not ask the app to quit");
        let mut list = DrawList::new();
        app.view(&mut list, &MonoMetrics, &crate::images::NoImages);
        assert!(!list.cmds.is_empty(), "the page underneath is drawn");
    }

    /// The TV delivers the remote's Back both as the raw scancode and as a platform close
    /// request: two Backs in one frame must still leave the player exactly once.
    #[test]
    fn duplicate_back_presses_in_one_frame_leave_the_player_once() {
        let (mut app, _be, player) = home_app(&[1]);
        press(&mut app, Key::Ok);
        settle(&mut app);
        app.update(1.0 / 60.0, &[Key::Back, Key::Back]);
        assert_eq!(app.route(), Route::Home);
        assert!(!app.should_quit());
        assert!(player_cmds(&player).is_empty(), "a second Back must not reach the player");
        assert!(app.player.now_playing().unwrap().playing);
    }

    #[test]
    fn back_in_the_player_returns_to_the_page_it_was_opened_from() {
        let c = channels();
        let mut app = App::new(c.app, Theme::default(), Start::Liked);
        c.backend.tx.send(Evt::Liked(TrackPage { offset: 0, tracks: vec![track(1)], next: None, total: Some(1) })).unwrap();
        app.update(1.0 / 60.0, &[]);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Liked);
        assert!(!app.should_quit());
    }

    #[test]
    fn mini_bar_shows_after_leaving_the_player_and_not_before_playing() {
        let (mut app, _be, _p) = home_app(&[1]);
        settle(&mut app);
        assert!(!app.mini_bar_visible());
        assert!(!texts(&app).contains(&"Title1".to_string()));

        press(&mut app, Key::Ok);
        settle(&mut app);
        assert!(!app.mini_bar_visible(), "hidden behind the full player");
        press(&mut app, Key::Back);
        settle(&mut app);
        assert!(app.mini_bar_visible());
        assert!(texts(&app).contains(&"Title1".to_string()), "bar draws the playing title on Home");
    }

    #[test]
    fn reselecting_the_playing_track_does_not_restart_it() {
        let (mut app, be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let before: Vec<Cmd> = be.rx.try_iter().collect();
        assert_eq!(before.iter().filter(|c| matches!(c, Cmd::Play { .. })).count(), 1);

        // Let the position advance, then pick the same card again.
        for _ in 0..120 {
            app.update(1.0 / 60.0, &[]);
        }
        let pos = app.player.now_playing().unwrap().pos;
        assert!(pos > 1.0);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        assert!(!be.rx.try_iter().any(|c| matches!(c, Cmd::Play { .. } | Cmd::LoadLyrics(_))), "no reload");
        assert!(app.player.now_playing().unwrap().pos >= pos, "position kept");
    }

    #[test]
    fn selecting_another_track_replaces_the_current_one() {
        let (mut app, be, _p) = home_app(&[1, 2]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let _ = be.rx.try_iter().count();
        press(&mut app, Key::Right);
        press(&mut app, Key::Ok);
        let cmds: Vec<Cmd> = be.rx.try_iter().collect();
        assert!(cmds.iter().any(|c| matches!(c, Cmd::Play { track_id: 2, .. })));
        assert_eq!(app.player.track_id(), Some(2));
    }

    #[test]
    fn play_pause_key_works_on_home_and_toggles() {
        let (mut app, _be, player) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let _ = player_cmds(&player);
        press(&mut app, Key::PlayPause);
        assert!(matches!(player_cmds(&player)[..], [PlayerCmd::Pause]));
        assert!(!app.player.now_playing().unwrap().playing);
        press(&mut app, Key::PlayPause);
        assert!(matches!(player_cmds(&player)[..], [PlayerCmd::Resume]));
    }

    #[test]
    fn play_pause_with_nothing_loaded_does_nothing() {
        let (mut app, be, player) = home_app(&[1]);
        press(&mut app, Key::PlayPause);
        assert!(player_cmds(&player).is_empty());
        assert!(be.rx.try_iter().all(|c| !matches!(c, Cmd::Play { .. })));
    }

    #[test]
    fn chevron_opens_the_full_player_and_back_returns_to_the_same_page() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        // Down off the last row focuses the bar (it does not open the player).
        press(&mut app, Key::Down);
        assert_eq!(app.route(), Route::Home);
        assert_eq!(app.focus, Focus::Bar);
        // Up goes back to the page; Down again, then Right to the chevron, OK opens the player.
        press(&mut app, Key::Up);
        assert_eq!(app.focus, Focus::Content);
        press(&mut app, Key::Down);
        press(&mut app, Key::Right);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
        assert_eq!(app.focus, Focus::Content);
    }

    #[test]
    fn bar_play_button_toggles_playback() {
        let (mut app, _be, player) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let _ = player_cmds(&player);
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok);
        assert!(matches!(player_cmds(&player)[..], [PlayerCmd::Pause]));
    }

    #[test]
    fn down_does_not_focus_the_bar_when_nothing_is_playing() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Down);
        assert_eq!(app.focus, Focus::Content);
    }

    #[test]
    fn sidebar_now_playing_opens_the_player() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        press(&mut app, Key::Left); // first card: Left moves to the sidebar
        assert_eq!(app.focus, Focus::Sidebar);
        press(&mut app, Key::Down);
        press(&mut app, Key::Down);
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home, "returns to the page it was opened from");
    }

    #[test]
    fn sidebar_now_playing_with_nothing_playing_only_toasts() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Left);
        press(&mut app, Key::Down);
        press(&mut app, Key::Down);
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Home);
        assert_eq!(app.focus, Focus::Sidebar);
        assert!(app.toast.is_some());
    }

    #[test]
    fn a_finished_track_is_played_again_from_the_bar_key_and_the_player() {
        let (mut app, be, player) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let _ = be.rx.try_iter().count();
        be.tx.send(Evt::TrackEnded).unwrap();
        settle(&mut app);
        assert!(app.mini_bar_visible(), "bar stays after the track ends");
        let _ = player_cmds(&player);

        press(&mut app, Key::PlayPause);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::Play { track_id: 1, .. })), "reloads instead of a dead Resume");
        assert!(player_cmds(&player).is_empty());
        assert!(app.player.now_playing().unwrap().playing);
    }

    #[test]
    fn back_on_the_sidebar_asks_before_closing_the_app() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Left); // first card: Left opens the sidebar
        assert_eq!(app.focus, Focus::Sidebar);

        press(&mut app, Key::Back);
        assert!(!app.should_quit(), "the first Back only asks");
        assert!(texts(&app).iter().any(|s| s.contains("Close the app?")));

        // Back on the question keeps the app open, still on the sidebar.
        press(&mut app, Key::Back);
        assert!(!app.should_quit());
        assert!(!texts(&app).iter().any(|s| s.contains("Close the app?")));
        assert_eq!(app.focus, Focus::Sidebar);
    }

    #[test]
    fn the_exit_question_closes_the_app_only_when_answered_yes() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Left);
        press(&mut app, Key::Back);
        press(&mut app, Key::Right); // "Quit"
        press(&mut app, Key::Ok);
        assert!(app.should_quit());
    }

    #[test]
    fn ok_on_the_cancel_answer_stays_in_the_app() {
        let (mut app, _be, _p) = home_app(&[1]);
        press(&mut app, Key::Left);
        press(&mut app, Key::Back);
        press(&mut app, Key::Ok); // "Cancel" is the default
        assert!(!app.should_quit());
        assert!(!texts(&app).iter().any(|s| s.contains("Close the app?")));
    }

    // ---- collections: albums, playlists and mixes ---------------------------------------

    fn album_card(id: u64) -> Card {
        Card {
            title: "Alb".into(),
            subtitle: "Band".into(),
            art_seed: id,
            art: None,
            play: None,
            open: Some(CollectionRef::Album(id)),
            artist: None,
        }
    }

    fn collection_app() -> (App, BackendSide) {
        let (app_side, backend) = channel_pair();
        let mut app = App::new(app_side, Theme::default(), Start::Home);
        backend
            .tx
            .send(Evt::Home(vec![Shelf { title: "S".into(), cards: vec![album_card(9)] }]))
            .unwrap();
        app.update(1.0 / 60.0, &[]);
        (app, backend)
    }

    fn album_page(n: u64) -> Collection {
        Collection {
            title: "Alb".into(),
            subtitle: "Band".into(),
            art: None,
            meta: format!("{n} tracks"),
            tracks: (0..n).map(|i| track(i + 1)).collect(),
            artist: None,
            next: None,
        }
    }

    #[test]
    fn scrolling_a_collection_asks_for_its_next_batch_once() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::Collection(CollectionRef::Album(9), Collection { next: Some(100), ..album_page(30) })).unwrap();
        settle(&mut app);
        let _ = be.rx.try_iter().count();
        for _ in 0..15 {
            press(&mut app, Key::Down);
        }
        let asked: Vec<_> = be
            .rx
            .try_iter()
            .filter(|c| matches!(c, Cmd::LoadCollectionTracks { r: CollectionRef::Album(9), offset: 100 }))
            .collect();
        assert_eq!(asked.len(), 1);
    }

    #[test]
    fn ok_on_an_album_card_opens_its_page_and_asks_the_backend_for_it() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Collection);
        assert!(be
            .rx
            .try_iter()
            .any(|c| matches!(c, Cmd::LoadCollection(CollectionRef::Album(9)))));
    }

    #[test]
    fn a_collection_page_lists_plays_and_goes_back() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(2))).unwrap();
        settle(&mut app);
        assert!(texts(&app).contains(&"Title1".to_string()), "tracks are drawn");

        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Player);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::Play { track_id: 1, .. })));

        // Back from the player returns to the page it was played from, then to its opener.
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Collection);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn a_failed_collection_shows_the_message_and_still_goes_back() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::CollectionFailed(CollectionRef::Album(9), "Could not open this collection".into())).unwrap();
        settle(&mut app);
        assert!(texts(&app).iter().any(|s| s.contains("Could not open this collection")));
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
    }

    // ---- the page stack ------------------------------------------------------------------

    /// Push a collection page the way an artist page will (there is no in-page link yet).
    fn push_playlist(app: &mut App, uuid: &str) {
        let mut page = CollectionScreen::default();
        page.open(CollectionPreview {
            r: CollectionRef::Playlist(uuid.into()),
            title: uuid.into(),
            subtitle: String::new(),
            art: None,
            art_seed: 0,
        });
        app.push_page(Page::Collection(Box::new(page)));
    }

    fn top_title(app: &App) -> Option<String> {
        match app.pages.last() {
            Some(Page::Collection(c)) => c.showing().map(|r| format!("{r:?}")),
            Some(Page::Artist(a)) => a.showing().map(|id| format!("Artist({id})")),
            Some(Page::SearchResults(_)) | None => None,
        }
    }

    #[test]
    fn back_walks_down_the_page_stack_to_the_sidebar_page() {
        let (mut app, _be) = collection_app();
        press(&mut app, Key::Ok);
        push_playlist(&mut app, "p1");
        assert_eq!(top_title(&app).as_deref(), Some(r#"Playlist("p1")"#));
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Collection);
        assert_eq!(top_title(&app).as_deref(), Some("Album(9)"));
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
        assert!(app.pages.is_empty());
    }

    #[test]
    fn an_answer_for_a_page_below_lands_there_and_survives_going_back() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        push_playlist(&mut app, "p1");
        // The album's tracks arrive while the playlist is on top: they must not fill it.
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(2))).unwrap();
        settle(&mut app);
        assert!(!texts(&app).iter().any(|s| s == "Title1"));
        press(&mut app, Key::Back);
        settle(&mut app);
        assert!(texts(&app).iter().any(|s| s == "Title1"), "the album page kept its tracks");
    }

    #[test]
    fn a_sidebar_page_drops_the_stack() {
        let (mut app, _be) = collection_app();
        press(&mut app, Key::Ok);
        push_playlist(&mut app, "p1");
        press(&mut app, Key::Left); // sidebar
        press(&mut app, Key::Down);
        press(&mut app, Key::Down); // Liked
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Liked);
        assert!(app.pages.is_empty());
    }

    #[test]
    fn the_stack_is_bounded_and_forgets_the_oldest_page() {
        let (mut app, _be) = collection_app();
        press(&mut app, Key::Ok);
        for i in 0..MAX_PAGES + 3 {
            push_playlist(&mut app, &format!("p{i}"));
        }
        assert_eq!(app.pages.len(), MAX_PAGES);
        for _ in 0..MAX_PAGES {
            app.back_guard = 0.0;
            press(&mut app, Key::Back);
        }
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn artist_card_opens_the_artist_whose_album_stacks_on_top_and_back_unwinds() {
        let (app_side, be) = channel_pair();
        let mut app = App::new(app_side, Theme::default(), Start::Home);
        let artist_card = Card { title: "Band".into(), subtitle: "Artist".into(), art_seed: 5, artist: Some(5), ..Card::default() };
        be.tx.send(Evt::Home(vec![Shelf { title: "S".into(), cards: vec![artist_card] }])).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Artist);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::LoadArtist(5))));

        let album = Card { title: "Record".into(), open: Some(CollectionRef::Album(9)), ..Card::default() };
        let loaded = crate::model::Artist { name: "Band".into(), albums: vec![album], ..Default::default() };
        // An answer for another artist is ignored; this one fills the page.
        be.tx.send(Evt::Artist(6, crate::model::Artist { name: "Other".into(), ..Default::default() })).unwrap();
        be.tx.send(Evt::Artist(5, loaded)).unwrap();
        settle(&mut app);
        assert!(texts(&app).iter().any(|s| s == "Record"));
        assert!(!texts(&app).iter().any(|s| s == "Other"));

        press(&mut app, Key::Down); // the only tab (Albums) -> the grid
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Collection);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::LoadCollection(CollectionRef::Album(9)))));
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Artist);
        assert!(texts(&app).iter().any(|s| s == "Record"), "the artist page is as it was left");
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
    }

    /// Home with one artist card (id 5), its page opened and loaded with one album (9).
    fn artist_page_app() -> (App, BackendSide) {
        let (app_side, be) = channel_pair();
        let mut app = App::new(app_side, Theme::default(), Start::Home);
        let artist_card = Card { title: "Band".into(), art_seed: 5, artist: Some(5), ..Card::default() };
        be.tx.send(Evt::Home(vec![Shelf { title: "S".into(), cards: vec![artist_card] }])).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok);
        let album = Card { title: "Record".into(), open: Some(CollectionRef::Album(9)), ..Card::default() };
        be.tx.send(Evt::Artist(5, crate::model::Artist { name: "Band".into(), albums: vec![album], ..Default::default() })).unwrap();
        settle(&mut app);
        (app, be)
    }

    #[test]
    fn leaving_the_sidebar_returns_to_the_stacked_page() {
        let (mut app, _be) = artist_page_app();
        for leave in [Key::Right, Key::Back] {
            press(&mut app, Key::Left); // sidebar, on Home: the page belongs to it
            press(&mut app, leave);
            assert_eq!(app.route(), Route::Artist, "{leave:?} left the artist page");
            assert_eq!(app.pages.len(), 1);
        }
        // OK on Home, though, goes Home.
        press(&mut app, Key::Left);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Home);
        assert!(app.pages.is_empty());
    }

    #[test]
    fn go_to_artist_from_its_album_returns_to_the_open_page() {
        let (mut app, be) = artist_page_app();
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok); // the album
        let mut page = album_page(2);
        page.artist = Some(crate::model::ArtistRef { id: 5, name: "Band".into() });
        be.tx.send(Evt::Collection(CollectionRef::Album(9), page)).unwrap();
        settle(&mut app);
        let _ = be.rx.try_iter().count();
        press(&mut app, Key::Up); // "Go to artist"
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Artist);
        assert_eq!(app.pages.len(), 1, "the album was closed, no second artist page");
        assert!(!be.rx.try_iter().any(|c| matches!(c, Cmd::LoadArtist(_))), "the page was not loaded again");
    }

    #[test]
    fn going_back_to_an_artist_that_failed_loads_it_again() {
        let (app_side, be) = channel_pair();
        let mut app = App::new(app_side, Theme::default(), Start::Home);
        let artist_card = Card { title: "Band".into(), art_seed: 5, artist: Some(5), ..Card::default() };
        be.tx.send(Evt::Home(vec![Shelf { title: "S".into(), cards: vec![artist_card] }])).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok);
        be.tx.send(Evt::ArtistFailed(5, "boom".into())).unwrap();
        settle(&mut app);
        push_playlist(&mut app, "p1");
        let _ = be.rx.try_iter().count();
        app.open_artist_page(crate::model::ArtistPreview { id: 5, name: "Band".into(), art: None, art_seed: 5 });
        assert_eq!(app.pages.len(), 1);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::LoadArtist(5))), "asked again");
        be.tx.send(Evt::Artist(5, crate::model::Artist { name: "Band".into(), top: vec![track(1)], ..Default::default() })).unwrap();
        settle(&mut app);
        assert!(!texts(&app).iter().any(|s| s.contains("boom")));
    }

    #[test]
    fn the_same_album_stacked_twice_fills_both_copies() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok); // album 9, loading
        let mut again = CollectionScreen::default();
        again.open(CollectionPreview { r: CollectionRef::Album(9), title: "A".into(), subtitle: String::new(), art: None, art_seed: 9 });
        app.push_page(Page::Collection(Box::new(again)));
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(3))).unwrap();
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(3))).unwrap();
        settle(&mut app);
        for p in &app.pages {
            match p {
                Page::Collection(c) => assert!(!c.is_loading(), "a copy was left loading"),
                _ => unreachable!(),
            }
        }
    }

    #[test]
    fn go_to_artist_from_the_player_stacks_over_the_covered_page() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        let mut page = album_page(2);
        page.tracks[0].main_artist = Some(crate::model::ArtistRef { id: 7, name: "Solo".into() });
        be.tx.send(Evt::Collection(CollectionRef::Album(9), page)).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok); // play: the player covers the album
        assert_eq!(app.route(), Route::Player);
        press(&mut app, Key::Up);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Artist);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::LoadArtist(7))));
        assert_eq!(app.pages.len(), 2, "the album is still under the artist");
        app.back_guard = 0.0;
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Collection);
    }

    #[test]
    fn back_from_the_player_skips_a_page_that_is_gone() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(2))).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok); // play: the player opens over the album
        assert_eq!(app.route(), Route::Player);
        app.pages.clear(); // as if the stack had been left from the player
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn down_past_the_last_track_of_a_collection_reaches_the_mini_bar() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(1))).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok); // play the only track
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Collection);
        press(&mut app, Key::Down);
        assert_eq!(app.focus, Focus::Bar);
    }

    #[test]
    fn a_collection_keeps_playing_after_the_track_ends() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok); // open the album page
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(3))).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok); // play the first row
        assert_eq!(app.player.track_id(), Some(1));
        press(&mut app, Key::Back); // back to the page it was played from
        let _ = be.rx.try_iter().count();

        be.tx.send(Evt::TrackEnded).unwrap();
        settle(&mut app);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::Play { track_id: 2, .. })));
        assert_eq!(app.player.track_id(), Some(2));
        assert_eq!(app.route(), Route::Collection, "continuing must not navigate");
    }

    #[test]
    fn the_last_track_of_a_collection_ends_playback() {
        let (mut app, be) = collection_app();
        press(&mut app, Key::Ok);
        be.tx.send(Evt::Collection(CollectionRef::Album(9), album_page(1))).unwrap();
        settle(&mut app);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        let _ = be.rx.try_iter().count();

        be.tx.send(Evt::TrackEnded).unwrap();
        settle(&mut app);
        assert!(!be.rx.try_iter().any(|c| matches!(c, Cmd::Play { .. })), "no loop");
        assert!(app.player.is_dead());
    }

    #[test]
    fn a_single_track_does_not_continue_through_the_last_list() {
        let (mut app, be, _p) = home_app(&[7, 8]);
        press(&mut app, Key::Ok); // play 7 on its own
        press(&mut app, Key::Back);
        press(&mut app, Key::Right);
        press(&mut app, Key::Ok); // play 8 on its own
        press(&mut app, Key::Back);
        let _ = be.rx.try_iter().count();

        be.tx.send(Evt::TrackEnded).unwrap();
        settle(&mut app);
        assert!(!be.rx.try_iter().any(|c| matches!(c, Cmd::Play { .. })));
        assert!(app.player.is_dead());
    }

    // ---- audio quality ----------------------------------------------------------------

    fn quality_app() -> (App, BackendSide) {
        let (app_side, backend) = channel_pair();
        let app = App::new(app_side, Theme::default(), Start::Settings);
        (app, backend)
    }

    #[test]
    fn the_settings_quality_select_sends_and_keeps_the_choice() {
        let (mut app, be) = quality_app();
        settle(&mut app);
        let _ = be.rx.try_iter().count();

        press(&mut app, Key::Ok); // open the list, on the current choice (Max)
        press(&mut app, Key::Up); // Lossless
        press(&mut app, Key::Ok);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::SetQuality(q) if q == Quality::Lossless)));
        assert_eq!(app.quality(), Quality::Lossless);

        // Re-picking the same value sends nothing.
        press(&mut app, Key::Ok);
        press(&mut app, Key::Ok);
        assert!(!be.rx.try_iter().any(|c| matches!(c, Cmd::SetQuality(_))));
    }

    #[test]
    fn the_player_quality_key_opens_settings_on_the_quality_field() {
        let (mut app, be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok); // play, go to the player
        assert_eq!(app.route(), Route::Player);

        press(&mut app, Key::Quality);
        assert_eq!(app.route(), Route::Settings);

        // The focus is on the quality field: OK opens its list and Up + OK picks Lossless.
        let _ = be.rx.try_iter().count();
        press(&mut app, Key::Ok);
        press(&mut app, Key::Up);
        press(&mut app, Key::Ok);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::SetQuality(q) if q == Quality::Lossless)));
    }

    #[test]
    fn selecting_a_finished_track_again_reloads_it() {
        let (mut app, be, _p) = home_app(&[1]);
        press(&mut app, Key::Ok);
        press(&mut app, Key::Back);
        be.tx.send(Evt::TrackEnded).unwrap();
        settle(&mut app);
        let _ = be.rx.try_iter().count();
        press(&mut app, Key::Ok);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::Play { track_id: 1, .. })));
    }
    // ---- sign-in: PKCE first, device-code fallback ---------------------------------------

    /// A login screen that already asked the backend for a sign-in (`Start::Login` sends `Boot`).
    fn login_app() -> (App, BackendSide) {
        let (app_side, backend) = channel_pair();
        let app = App::new(app_side, Theme::default(), Start::Login);
        (app, backend)
    }

    fn pkce_event() -> Evt {
        Evt::PkceLogin {
            qr_url: "https://login.tidal.com/authorize?client_id=x&state=y".into(),
            paste_url: Some("https://tidal-relay.andregama.dev/paste/abc".into()),
            expires_in: 180,
        }
    }

    #[test]
    fn the_pkce_screen_walks_through_both_qr_codes_and_back_cancels_it() {
        let (mut app, be) = login_app();
        settle(&mut app);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::Boot)));

        be.tx.send(pkce_event()).unwrap();
        settle(&mut app);
        let shown = texts(&app);
        assert!(shown.iter().any(|s| s.contains("Scan the left code")));
        assert!(shown.iter().any(|s| s.contains("paste it there")));
        // No address on screen: a hand-off id is not something anyone types on a remote.
        assert!(!shown.iter().any(|s| s.contains("tidal-relay")), "{shown:?}");

        // Back on this screen hangs up the phone link instead of quitting the app.
        press(&mut app, Key::Back);
        assert!(!app.should_quit());
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::CancelLogin)));

        // The backend confirms; OK starts a fresh attempt.
        be.tx.send(Evt::LoginCancelled).unwrap();
        press(&mut app, Key::Ok);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::StartLogin)));
    }

    #[test]
    fn a_failed_pkce_offers_the_device_code_fallback() {
        let (mut app, be) = login_app();
        settle(&mut app);
        let _ = be.rx.try_iter().count();

        be.tx.send(Evt::FallbackOffered("No phone opened the link in time.".into())).unwrap();
        settle(&mut app);
        assert!(texts(&app).iter().any(|s| s.contains("Could not finish signing in")));

        press(&mut app, Key::Right); // focus "Use the common QR code"
        press(&mut app, Key::Ok);
        assert!(be.rx.try_iter().any(|c| matches!(c, Cmd::StartLoginFallback)));
    }

    #[test]
    fn a_reduced_quality_sign_in_warns_before_the_library() {
        let (mut app, be) = login_app();
        settle(&mut app);

        be.tx.send(Evt::LoggedIn { max_quality: Some("LOSSLESS".into()) }).unwrap();
        settle(&mut app);
        assert_eq!(app.route(), Route::Login);
        assert!(texts(&app).iter().any(|s| s.contains("Lossless CD")));

        press(&mut app, Key::Ok); // "Continue anyway"
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn a_hires_sign_in_goes_straight_to_the_library() {
        let (mut app, be) = login_app();
        settle(&mut app);
        be.tx.send(Evt::LoggedIn { max_quality: Some("HI_RES_LOSSLESS".into()) }).unwrap();
        settle(&mut app);
        assert_eq!(app.route(), Route::Home);
    }

    #[test]
    fn an_unknown_quality_does_not_block_the_library() {
        let (mut app, be) = login_app();
        settle(&mut app);
        be.tx.send(Evt::LoggedIn { max_quality: None }).unwrap();
        settle(&mut app);
        assert_eq!(app.route(), Route::Home);
    }

    // ---- search --------------------------------------------------------------------------

    #[test]
    fn search_opens_from_the_sidebar_and_back_keeps_the_text_and_the_hits() {
        use crate::model::SearchResults;
        let (mut app, be, _p) = home_app(&[1]);
        press(&mut app, Key::Left);
        assert!(!app.wants_text());
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Search);
        assert!(app.wants_text());
        press(&mut app, Key::Char('d'));
        press(&mut app, Key::Char('a'));
        settle(&mut app);
        let asked = be.rx.try_iter().filter(|c| matches!(c, Cmd::Search(q) if q == "da")).count();
        assert_eq!(asked, 1);

        let top = vec![Card { title: "Daft Punk".into(), artist: Some(8847), ..Card::default() }];
        be.tx.send(Evt::Search(SearchResults { query: "da".into(), top, ..SearchResults::default() })).unwrap();
        settle(&mut app);
        assert!(texts(&app).contains(&"Daft Punk".to_string()));
        app.on_key(Key::Char('f'));
        app.on_key(Key::Erase);
        app.on_key(Key::Ok); // Enter after typing: the first hit
        press(&mut app, Key::Down); // the button
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::SearchResults);
        assert!(!app.wants_text());
        press(&mut app, Key::Down);
        press(&mut app, Key::Ok);
        assert_eq!(app.route(), Route::Artist);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::SearchResults);
        press(&mut app, Key::Back);
        assert_eq!(app.route(), Route::Search);
        let t = texts(&app);
        assert!(t.contains(&"da".to_string()) && t.contains(&"Daft Punk".to_string()), "{t:?}");
    }
}
