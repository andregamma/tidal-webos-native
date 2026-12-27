pub mod artist;
pub mod collection;
pub mod home;
pub mod liked;
pub mod login;
pub mod player;
pub mod search;
pub mod search_results;
pub mod settings;
pub mod sidebar;

use crate::model::{ArtistPreview, Card, CollectionPreview, SearchResults, Track};
use crate::quality::Quality;
use crate::services::PlayerCmd;

/// What a screen asks the app to do after handling a key.
#[derive(Debug)]
pub enum Action {
    None,
    FocusSidebar,
    /// Down ran off the end of the page: focus the mini bar (ignored when it is not shown).
    FocusBar,
    Back,
    RetryLogin,
    /// Sign in with the device-code fallback (CD quality) instead of PKCE.
    UseFallback,
    /// Stop waiting for the PKCE callback (closes the LAN server).
    CancelLogin,
    /// Signed in: go to the library.
    Continue,
    /// Show a short message.
    Toast(String),
    Play(Track),
    /// Play `tracks[index]` and keep going through the rest of the list when it ends.
    PlayFrom { tracks: Vec<Track>, index: usize },
    /// Open an album, a playlist or a mix from a card.
    OpenCollection(CollectionPreview),
    /// Open an artist page.
    OpenArtist(ArtistPreview),
    /// Open the page with all the results of a search.
    OpenSearchResults(Box<SearchResults>),
    /// Playback control to forward to the player.
    Transport(PlayerCmd),
    /// The user picked a language (code from `i18n::LANGUAGES`, e.g. `pt-BR`).
    SetLocale(String),
    /// The user picked a streaming quality (Settings page).
    SetQuality(Quality),
    /// Open Settings on the audio-quality field (the player's shortcut).
    OpenQuality,
}

impl Action {
    /// What activating a card does: open its page, or play its track.
    pub fn from_card(card: &Card) -> Action {
        if let Some(p) = CollectionPreview::from_card(card) {
            return Action::OpenCollection(p);
        }
        if let Some(p) = ArtistPreview::from_card(card) {
            return Action::OpenArtist(p);
        }
        card.play.clone().map_or(Action::None, Action::Play)
    }
}
