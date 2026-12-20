//! Album, playlist and mix pages.
//!
//! The three look the same in the UI and are fetched differently: an album by its numeric id, a
//! playlist by UUID in index order, and a mix by its hexadecimal id. A mix's header comes from its
//! page (`get_mix_info`, since tidlers 0.7.0) and its tracks from `get_mix_tracks`; when the header
//! call fails the page keeps the one it was opened with (a Home card, or the artist page).
//!
//! Everything here goes through the crate's own client: no raw requests, unlike `home::fetch`,
//! because the models for these three are stable enough (`Track` is what the UI needs).

use super::{describe, map};
use crate::diag;
use tidal_core::model::{Collection, CollectionRef};
use tidlers::client::models::{
    playlist::{PlaylistItemsOrder, PlaylistMedia},
    OrderDirection,
};
use tidlers::TidalClient;

/// The API rejects limits above 100 (both `get_album_items` and `get_playlist_items`).
const PAGE: u32 = 100;
/// Enough for a long playlist, and bounded: a TV should never loop over a huge collection.
const MAX_TRACKS: usize = 500;

pub async fn fetch(client: &TidalClient, r: CollectionRef) -> Result<Collection, String> {
    match r {
        CollectionRef::Album(id) => album(client, id).await,
        CollectionRef::Playlist(uuid) => playlist(client, uuid).await,
        CollectionRef::Mix(id) => mix(client, id).await,
    }
}

fn empty() -> Collection {
    Collection {
        title: String::new(),
        subtitle: String::new(),
        art: None,
        meta: String::new(),
        tracks: Vec::new(),
        artist: None,
    }
}

async fn album(client: &TidalClient, id: u64) -> Result<Collection, String> {
    let mut c = empty();
    let mut lead = None;
    let mut total = None;
    let mut secs = None;

    match client.get_album(id.to_string()).await {
        Ok(a) => {
            c.title = a.title;
            c.artist = map::artist_ref(a.artist.id, &a.artist.name);
            c.subtitle = map::join_names(a.artists.iter().map(|x| x.name.as_str()));
            if c.subtitle.is_empty() {
                c.subtitle = a.artist.name;
            }
            c.art = cover_url(&a.cover);
            lead = year_of(&a.release_date);
            secs = Some(a.duration);
        }
        // A missing header is not fatal: the card already gave the page a title and a cover.
        Err(e) => diag::log(&format!("collection: album {id} header failed: {}", describe(&e))),
    }

    let mut offset = 0u32;
    let mut error = None;
    while c.tracks.len() < MAX_TRACKS {
        let page = match client.get_album_items(id.to_string(), Some(PAGE), Some(offset)).await {
            Ok(p) => p,
            Err(e) => {
                error = Some(describe(&e));
                break;
            }
        };
        let got = page.items.len();
        total = Some(page.total_number_of_items.max(0) as u64);
        c.tracks.extend(page.items.iter().map(|e| map::map_track(&e.item)));
        if is_last_page(offset, got, total) {
            break;
        }
        offset += PAGE;
    }
    finish("album", c, lead, total, secs, error)
}

async fn playlist(client: &TidalClient, uuid: String) -> Result<Collection, String> {
    let mut c = empty();
    let mut total = None;
    let mut secs = None;

    match client.get_playlist(uuid.clone()).await {
        Ok(p) => {
            c.title = p.title;
            c.subtitle = "Playlist".into();
            c.art = cover_url(&p.square_image).or_else(|| cover_url(&p.image)).or_else(|| {
                p.custom_image_url.as_deref().and_then(cover_url)
            });
            secs = Some(p.duration);
        }
        Err(e) => diag::log(&format!("collection: playlist {uuid} header failed: {}", describe(&e))),
    }

    let mut offset = 0u32;
    let mut error = None;
    while c.tracks.len() < MAX_TRACKS {
        let page = client
            .get_playlist_items(
                uuid.clone(),
                Some(PAGE),
                Some(offset),
                Some(PlaylistItemsOrder::Index),
                Some(OrderDirection::Ascending),
            )
            .await;
        let page = match page {
            Ok(p) => p,
            Err(e) => {
                error = Some(describe(&e));
                break;
            }
        };
        let got = page.items.len();
        total = Some(page.total_number_of_items);
        // A playlist can hold videos too; this app only plays audio, so they are skipped.
        c.tracks.extend(page.items.iter().filter_map(|e| match &e.item {
            PlaylistMedia::Track(t) => Some(map::map_track(t)),
            PlaylistMedia::Video(_) => None,
        }));
        if is_last_page(offset, got, total) {
            break;
        }
        offset += PAGE;
    }
    finish("playlist", c, None, total, secs, error)
}

async fn mix(client: &TidalClient, id: String) -> Result<Collection, String> {
    // The header comes from the mix page; the tracks from the items call. Both run at once, and a
    // missing header only means the page keeps the one it was opened with (a Home card).
    let (info, tracks) = tokio::join!(client.get_mix_info(id.clone()), mix_tracks(client, &id));
    let (mut c, total, error) = tracks;
    match info {
        Ok(m) => {
            c.title = m.title;
            c.subtitle = m.sub_title.unwrap_or_default();
            c.art = m.image.as_deref().and_then(cover_url);
        }
        Err(e) => diag::log(&format!("collection: mix {id} header failed: {}", describe(&e))),
    }
    finish("mix", c, None, total, None, error)
}

async fn mix_tracks(client: &TidalClient, id: &str) -> (Collection, Option<u64>, Option<String>) {
    let mut c = empty();
    let mut total = None;
    let mut offset = 0u32;
    let mut error = None;
    while c.tracks.len() < MAX_TRACKS {
        let page = match client.get_mix_tracks(id.to_string(), Some(PAGE), Some(offset)).await {
            Ok(p) => p,
            Err(e) => {
                error = Some(describe(&e));
                break;
            }
        };
        let got = page.items.len();
        total = Some(page.total_number_of_items as u64);
        c.tracks.extend(page.items.iter().map(map::map_track));
        if is_last_page(offset, got, total) {
            break;
        }
        offset += PAGE;
    }
    (c, total, error)
}

/// Whether the page at `offset` holding `got` items was the last one. A short page ends the list,
/// and so does reaching the service's own total: the mix endpoint ignores `offset` and would hand
/// back the same full page forever.
fn is_last_page(offset: u32, got: usize, total: Option<u64>) -> bool {
    got < PAGE as usize || total.is_some_and(|t| u64::from(offset) + got as u64 >= t)
}

/// Fill the meta line and decide whether a failure still leaves a usable page.
///
/// A page with at least one track is always shown: a later page failing only truncates the list,
/// and the meta says how many tracks arrived.
fn finish(
    kind: &str,
    mut c: Collection,
    lead: Option<String>,
    total: Option<u64>,
    secs: Option<u64>,
    error: Option<String>,
) -> Result<Collection, String> {
    // The last page can overshoot the cap by up to one page.
    c.tracks.truncate(MAX_TRACKS);
    c.meta = meta_line(lead.as_deref(), total, secs, c.tracks.len());
    match error {
        Some(e) if c.tracks.is_empty() => Err(e),
        Some(e) => {
            diag::log(&format!("collection: {kind} stopped after {} tracks: {e}", c.tracks.len()));
            Ok(c)
        }
        None => Ok(c),
    }
}

/// `2024 · 12 tracks · 48 min`; a truncated list says `500 of 900 tracks`.
fn meta_line(lead: Option<&str>, total: Option<u64>, secs: Option<u64>, shown: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = lead.map(str::trim).filter(|l| !l.is_empty()) {
        parts.push(l.to_string());
    }
    match total {
        Some(n) if n as usize > shown => parts.push(format!("{shown} of {n} tracks")),
        Some(n) => parts.push(format!("{n} tracks")),
        None if shown > 0 => parts.push(format!("{shown} tracks")),
        None => {}
    }
    if let Some(s) = secs.filter(|s| *s > 0) {
        parts.push(minutes(s));
    }
    parts.join(" · ")
}

fn minutes(secs: u64) -> String {
    let m = secs / 60;
    if m >= 60 {
        format!("{} h {} min", m / 60, m % 60)
    } else {
        format!("{m} min")
    }
}

/// `2026-05-01` -> `2026`.
fn year_of(date: &str) -> Option<String> {
    let year: String = date.chars().take(4).collect();
    (year.len() == 4 && year.chars().all(|c| c.is_ascii_digit())).then_some(year)
}

/// A cover as a URL template (`{px}`), which is what `ui::cover` fills in. The service sometimes
/// hands over a full URL (a playlist's custom image): it is kept as it is.
fn cover_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if raw.starts_with("http") {
        return Some(raw.to_string());
    }
    Some(map::art_template(raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tidal_core::model::Track;

    #[test]
    fn paging_stops_at_a_short_page_or_at_the_total() {
        assert!(is_last_page(0, 40, Some(40)));
        assert!(!is_last_page(0, 100, Some(250)));
        assert!(is_last_page(200, 50, Some(250)));
        // A full page that already reaches the total: a mix of exactly 100 asks no second page.
        assert!(is_last_page(0, 100, Some(100)));
        assert!(!is_last_page(0, 100, None));
    }

    #[test]
    fn album_meta_has_year_count_and_duration() {
        assert_eq!(meta_line(Some("2024"), Some(12), Some(2980), 12), "2024 · 12 tracks · 49 min");
    }

    #[test]
    fn a_truncated_list_says_how_many_were_loaded() {
        assert_eq!(meta_line(None, Some(900), None, 500), "500 of 900 tracks");
        assert_eq!(meta_line(None, Some(500), None, 500), "500 tracks");
    }

    #[test]
    fn a_mix_has_no_lead_and_no_duration() {
        assert_eq!(meta_line(None, Some(40), None, 40), "40 tracks");
        assert_eq!(meta_line(None, None, None, 0), "");
    }

    #[test]
    fn long_durations_read_in_hours() {
        assert_eq!(minutes(3600), "1 h 0 min");
        assert_eq!(minutes(59), "0 min");
    }

    #[test]
    fn a_release_date_yields_its_year_only_when_it_has_one() {
        assert_eq!(year_of("2024-04-19").as_deref(), Some("2024"));
        assert_eq!(year_of("unknown"), None);
        assert_eq!(year_of(""), None);
    }

    #[test]
    fn covers_are_templates_unless_the_service_sent_a_full_url() {
        assert_eq!(cover_url("aaaa-bbbb").as_deref(), Some(map::art_template("aaaa-bbbb").as_str()));
        assert_eq!(cover_url("https://x/y.jpg").as_deref(), Some("https://x/y.jpg"));
        assert_eq!(cover_url("  "), None);
    }

    #[test]
    fn a_page_with_no_tracks_reports_the_failure_instead_of_showing_empty() {
        let c = empty();
        assert!(finish("mix", c, None, None, None, Some("boom".into())).is_err());
    }

    #[test]
    fn a_page_that_failed_after_some_tracks_is_still_shown() {
        let mut c = empty();
        c.tracks.push(Track {
            id: 1,
            title: "t".into(),
            artist: "a".into(),
            album: "b".into(),
            duration: 1.0,
            art: None,
            main_artist: None,
        });
        let page = finish("album", c, None, Some(400), None, Some("boom".into())).unwrap();
        assert_eq!(page.tracks.len(), 1);
        assert_eq!(page.meta, "1 of 400 tracks");
    }
}
