/// Domain types shared by UI and backend. Deliberately small: the backend maps
/// whatever the service returns into these.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub id: u64,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: f32,
    /// Cover image URL template; `{px}` is replaced by the wanted size (e.g. `.../{px}x{px}.jpg`).
    pub art: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LyricLine {
    /// Start time in seconds.
    pub t: f32,
    pub text: String,
}

/// What a Home card opens when it is a collection.
///
/// The kinds are not interchangeable: an album is a numeric id, a playlist a UUID and a mix a
/// hexadecimal id, and the backend uses a different call for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollectionRef {
    Album(u64),
    Playlist(String),
    Mix(String),
}

impl CollectionRef {
    pub fn kind(&self) -> CollectionKind {
        match self {
            CollectionRef::Album(_) => CollectionKind::Album,
            CollectionRef::Playlist(_) => CollectionKind::Playlist,
            CollectionRef::Mix(_) => CollectionKind::Mix,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CollectionKind {
    Album,
    Playlist,
    Mix,
}

/// A tile on the Home screen. Activating it plays `play` when present (a track) or opens
/// `open` (an album, a playlist, a mix).
#[derive(Clone, Debug)]
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub art_seed: u64,
    /// Cover image URL template (see `Track::art`); placeholder art until it loads.
    pub art: Option<String>,
    pub play: Option<Track>,
    /// Set on album/playlist/mix cards: the page opening it.
    pub open: Option<CollectionRef>,
}

/// The header a collection page shows the moment it opens, taken from the card.
///
/// It matters most for a mix: the service has no metadata call for mixes, so this is the only
/// title and cover the page will ever have.
#[derive(Clone, Debug)]
pub struct CollectionPreview {
    pub r: CollectionRef,
    pub title: String,
    pub subtitle: String,
    pub art: Option<String>,
    pub art_seed: u64,
}

impl CollectionPreview {
    /// `None` for cards that are not collections (a track, an artist).
    pub fn from_card(card: &Card) -> Option<Self> {
        Some(CollectionPreview {
            r: card.open.clone()?,
            title: card.title.clone(),
            subtitle: card.subtitle.clone(),
            art: card.art.clone(),
            art_seed: card.art_seed,
        })
    }
}

/// A collection page once the backend has answered.
#[derive(Clone, Debug)]
pub struct Collection {
    pub title: String,
    pub subtitle: String,
    pub art: Option<String>,
    /// Short line under the title: `2024 · 12 tracks · 48 min`.
    pub meta: String,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug)]
pub struct Shelf {
    pub title: String,
    pub cards: Vec<Card>,
}

/// Read-only view of what is playing right now, borrowed from the player state.
/// Widgets that show playback (the mini bar, future overlays) take this instead of
/// reaching into a screen, so they stay independent of every page.
#[derive(Clone, Copy, Debug)]
pub struct NowPlaying<'a> {
    pub track: &'a Track,
    /// Seconds into the track.
    pub pos: f32,
    pub playing: bool,
    /// What the decoder actually got (None until the player reports it).
    pub quality: Option<&'a crate::services::StreamInfo>,
}

/// The signed-in account, as shown on the Settings page.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Account {
    /// Full name, else nickname, else username (whatever the service has).
    pub name: String,
    pub email: String,
    /// `None` when the subscription could not be fetched.
    pub plan: Option<Plan>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Display name, e.g. `HiFi`.
    pub name: String,
    /// The service's own status word, e.g. `ACTIVE`.
    pub status: String,
    /// `YYYY-MM-DD` the subscription is paid up to.
    pub valid_until: Option<String>,
    /// Best quality the plan allows, as the service labels it (e.g. `HI_RES_LOSSLESS`).
    pub max_quality: Option<String>,
}
