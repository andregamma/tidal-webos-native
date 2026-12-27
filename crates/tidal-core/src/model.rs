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
    /// The track's main artist ("Go to artist" from the player); `artist` above joins them all.
    pub main_artist: Option<ArtistRef>,
}

/// An artist that can be opened: enough to start its page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtistRef {
    pub id: u64,
    pub name: String,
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

/// A tile on the Home screen or in an artist's discography. Activating it plays `play` when
/// present (a track), opens `open` (an album, a playlist, a mix) or opens `artist`.
#[derive(Clone, Debug, Default)]
pub struct Card {
    pub title: String,
    pub subtitle: String,
    pub art_seed: u64,
    /// Cover image URL template (see `Track::art`); placeholder art until it loads.
    pub art: Option<String>,
    pub play: Option<Track>,
    /// Set on album/playlist/mix cards: the page opening it.
    pub open: Option<CollectionRef>,
    /// Set on artist cards: the artist page to open.
    pub artist: Option<u64>,
}

/// The header a collection page shows the moment it opens, taken from the card.
///
/// It is shown until the backend answers, and it stays when the service sends no header (a mix
/// whose page call failed).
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
    /// An album's main artist (its header links to the artist page); `None` for playlists and mixes.
    pub artist: Option<ArtistRef>,
    /// Where the next batch of tracks starts (`Cmd::LoadCollectionTracks`); `None` when `tracks`
    /// is the whole list.
    pub next: Option<u32>,
}

/// One batch of a long track list (liked songs, a collection's tracks).
#[derive(Clone, Debug, PartialEq)]
pub struct TrackPage {
    /// The service offset this batch was asked for.
    pub offset: u32,
    pub tracks: Vec<Track>,
    /// Service offset of the next batch, `None` at the end. Not `offset + tracks.len()`: the
    /// service leaves unavailable tracks out of a batch, so one can be shorter than asked for
    /// without being the last.
    pub next: Option<u32>,
    /// How many items the service says the whole list has, when it says.
    pub total: Option<u64>,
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

/// The header an artist page shows the moment it opens, taken from whatever opened it.
#[derive(Clone, Debug, PartialEq)]
pub struct ArtistPreview {
    pub id: u64,
    pub name: String,
    /// Portrait URL template (`{px}`); artist images only come in 160/320/480/750.
    pub art: Option<String>,
    pub art_seed: u64,
}

impl ArtistPreview {
    /// A page for `r`, with no portrait until it loads.
    pub fn from_ref(r: &ArtistRef) -> Self {
        ArtistPreview { id: r.id, name: r.name.clone(), art: None, art_seed: r.id }
    }

    /// `None` for cards that are not artists.
    pub fn from_card(card: &Card) -> Option<Self> {
        Some(ArtistPreview {
            id: card.artist?,
            name: card.title.clone(),
            art: card.art.clone(),
            art_seed: card.art_seed,
        })
    }
}

/// An artist page once the backend has answered. Sections the service did not return are empty
/// (the page hides their tabs).
#[derive(Clone, Debug, Default)]
pub struct Artist {
    pub name: String,
    pub art: Option<String>,
    /// `Artist · Songwriter · Producer`.
    pub roles: String,
    pub followers: Option<u64>,
    /// The artist's radio-style mix, opened as a collection.
    pub mix: Option<String>,
    /// Most popular tracks, in the service's order.
    pub top: Vec<Track>,
    pub albums: Vec<Card>,
    pub singles: Vec<Card>,
    /// Other artists' releases this one takes part in (the service's `COMPILATIONS` filter).
    pub appears_on: Vec<Card>,
    pub about: Option<ArtistAbout>,
}

/// The About tab: biography as plain paragraphs (the service's markup removed).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ArtistAbout {
    pub bio: String,
    /// Who wrote it, e.g. `TiVo`.
    pub source: Option<String>,
    /// Official links: (site name, URL).
    pub links: Vec<(String, String)>,
}

/// The kinds of result a search lists (each is a tab of the results page).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchKind {
    Artists,
    Tracks,
    Albums,
    Playlists,
}

/// The answer to a search.
#[derive(Clone, Debug, Default)]
pub struct SearchResults {
    pub query: String,
    /// The service's best hits, of any kind, in its order. The subtitle names the kind.
    pub top: Vec<Card>,
    pub artists: Vec<Card>,
    pub tracks: Vec<Track>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    /// Where the second batch of each kind starts; a kind that is complete is not listed.
    pub next: Vec<(SearchKind, u32)>,
}

impl SearchResults {
    pub fn is_empty(&self) -> bool {
        self.top.is_empty()
            && self.artists.is_empty()
            && self.tracks.is_empty()
            && self.albums.is_empty()
            && self.playlists.is_empty()
    }

    /// The cards of a kind; none for tracks, which are rows.
    pub fn cards_of(&self, kind: SearchKind) -> &[Card] {
        match kind {
            SearchKind::Artists => &self.artists,
            SearchKind::Albums => &self.albums,
            SearchKind::Playlists => &self.playlists,
            SearchKind::Tracks => &[],
        }
    }

    pub fn len_of(&self, kind: SearchKind) -> usize {
        match kind {
            SearchKind::Tracks => self.tracks.len(),
            _ => self.cards_of(kind).len(),
        }
    }

    pub fn next_of(&self, kind: SearchKind) -> Option<u32> {
        self.next.iter().find(|(k, _)| *k == kind).map(|(_, offset)| *offset)
    }

    /// Append a later batch to its kind.
    pub fn extend(&mut self, b: SearchBatch) {
        match b.kind {
            SearchKind::Tracks => self.tracks.extend(b.tracks),
            SearchKind::Artists => self.artists.extend(b.cards),
            SearchKind::Albums => self.albums.extend(b.cards),
            SearchKind::Playlists => self.playlists.extend(b.cards),
        }
    }
}

/// One later batch of a kind of result: `tracks` for tracks, `cards` for the others.
#[derive(Clone, Debug)]
pub struct SearchBatch {
    pub kind: SearchKind,
    /// The service offset this batch was asked for.
    pub offset: u32,
    pub tracks: Vec<Track>,
    pub cards: Vec<Card>,
    /// Service offset of the next batch, `None` at the end.
    pub next: Option<u32>,
}
