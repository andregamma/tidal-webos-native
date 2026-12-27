//! Album, playlist and mix pages.
//!
//! The three look the same in the UI and are fetched differently: an album by its numeric id, a
//! playlist by UUID in index order, and a mix by its hexadecimal id. A mix's header comes from its
//! page (`get_mix_info`, since tidlers 0.7.0) and its tracks from `get_mix_tracks`; when the header
//! call fails the page keeps the one it was opened with (a Home card, or the artist page).
//!
//! The page opens with its header and the first batch of tracks; the later batches are fetched one
//! at a time as the list is scrolled (`tracks`, `Cmd::LoadCollectionTracks`).
//!
//! Everything here goes through the crate's own client: no raw requests, unlike `home::fetch`,
//! because the models for these three are stable enough (`Track` is what the UI needs).

use super::{describe, map, next_offset, PAGE};
use crate::diag;
use tidal_core::model::{ArtistRef, Collection, CollectionRef, TrackPage};
use tidlers::client::models::{
    playlist::{PlaylistItemsOrder, PlaylistMedia},
    OrderDirection,
};
use tidlers::TidalClient;

/// The header and the first batch, fetched at once. A header the service did not send (its call
/// failed) is left empty, and the page keeps the one it was opened with; a first batch that fails
/// fails the page.
pub async fn fetch(client: &TidalClient, r: CollectionRef) -> Result<Collection, String> {
    let (h, first) = tokio::join!(header(client, &r), tracks(client, &r, 0));
    let first = first?;
    let shown = first.tracks.len();
    Ok(Collection {
        title: h.title,
        subtitle: h.subtitle,
        art: h.art,
        meta: meta_line(h.lead.as_deref(), first.total, h.secs, shown),
        tracks: first.tracks,
        artist: h.artist,
        next: first.next,
    })
}

#[derive(Default)]
struct Header {
    title: String,
    subtitle: String,
    art: Option<String>,
    artist: Option<ArtistRef>,
    /// What leads the meta line (an album's year).
    lead: Option<String>,
    secs: Option<u64>,
}

async fn header(client: &TidalClient, r: &CollectionRef) -> Header {
    let mut h = Header::default();
    match r {
        CollectionRef::Album(id) => match client.get_album(id.to_string()).await {
            Ok(a) => {
                h.title = a.title;
                h.artist = map::artist_ref(a.artist.id, &a.artist.name);
                h.subtitle = map::join_names(a.artists.iter().map(|x| x.name.as_str()));
                if h.subtitle.is_empty() {
                    h.subtitle = a.artist.name;
                }
                h.art = cover_url(&a.cover);
                h.lead = year_of(&a.release_date);
                h.secs = Some(a.duration);
            }
            // A missing header is not fatal: the card already gave the page a title and a cover.
            Err(e) => diag::log(&format!("collection: album {id} header failed: {}", describe(&e))),
        },
        CollectionRef::Playlist(uuid) => match client.get_playlist(uuid.clone()).await {
            Ok(p) => {
                h.title = p.title;
                h.subtitle = "Playlist".into();
                h.art = cover_url(&p.square_image)
                    .or_else(|| cover_url(&p.image))
                    .or_else(|| p.custom_image_url.as_deref().and_then(cover_url));
                h.secs = Some(p.duration);
            }
            Err(e) => diag::log(&format!("collection: playlist {uuid} header failed: {}", describe(&e))),
        },
        // The mix's header comes from its page; a missing one keeps the card's (a Home card).
        CollectionRef::Mix(id) => match client.get_mix_info(id.clone()).await {
            Ok(m) => {
                h.title = m.title;
                h.subtitle = m.sub_title.unwrap_or_default();
                h.art = m.image.as_deref().and_then(cover_url);
            }
            Err(e) => diag::log(&format!("collection: mix {id} header failed: {}", describe(&e))),
        },
    }
    h
}

/// One batch of a collection's tracks, from the service offset `offset`.
pub async fn tracks(client: &TidalClient, r: &CollectionRef, offset: u32) -> Result<TrackPage, String> {
    // `got` counts what the service sent, before anything is left out here: the next offset
    // follows the service's items, not the rows shown.
    let (tracks, got, total) = match r {
        CollectionRef::Album(id) => {
            let page = client
                .get_album_items(id.to_string(), Some(PAGE), Some(offset))
                .await
                .map_err(|e| describe(&e))?;
            let tracks = page.items.iter().map(|e| map::map_track(&e.item)).collect();
            (tracks, page.items.len(), page.total_number_of_items.max(0) as u64)
        }
        CollectionRef::Playlist(uuid) => {
            let page = client
                .get_playlist_items(
                    uuid.clone(),
                    Some(PAGE),
                    Some(offset),
                    Some(PlaylistItemsOrder::Index),
                    Some(OrderDirection::Ascending),
                )
                .await
                .map_err(|e| describe(&e))?;
            // A playlist can hold videos too; this app only plays audio, so they are skipped.
            let tracks = page
                .items
                .iter()
                .filter_map(|e| match &e.item {
                    PlaylistMedia::Track(t) => Some(map::map_track(t)),
                    PlaylistMedia::Video(_) => None,
                })
                .collect();
            (tracks, page.items.len(), page.total_number_of_items)
        }
        CollectionRef::Mix(id) => {
            let page = client
                .get_mix_tracks(id.clone(), Some(PAGE), Some(offset))
                .await
                .map_err(|e| describe(&e))?;
            let tracks = page.items.iter().map(map::map_track).collect();
            (tracks, page.items.len(), page.total_number_of_items as u64)
        }
    };
    Ok(TrackPage { offset, tracks, next: next_offset(offset, got, Some(total)), total: Some(total) })
}

/// `2024 · 12 tracks · 48 min`. The count is the service's total (the rest of the tracks arrive as
/// the list is scrolled); `shown` only stands in when the service gave none.
fn meta_line(lead: Option<&str>, total: Option<u64>, secs: Option<u64>, shown: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(l) = lead.map(str::trim).filter(|l| !l.is_empty()) {
        parts.push(l.to_string());
    }
    match total {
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
pub(super) fn year_of(date: &str) -> Option<String> {
    let year: String = date.chars().take(4).collect();
    (year.len() == 4 && year.chars().all(|c| c.is_ascii_digit())).then_some(year)
}

/// A cover as a URL template (`{px}`), which is what `ui::cover` fills in. The service sometimes
/// hands over a full URL (a playlist's custom image): it is kept as it is.
pub(super) fn cover_url(raw: &str) -> Option<String> {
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

    #[test]
    fn album_meta_has_year_count_and_duration() {
        assert_eq!(meta_line(Some("2024"), Some(12), Some(2980), 12), "2024 · 12 tracks · 49 min");
    }

    #[test]
    fn the_count_is_the_whole_list_not_the_first_batch() {
        assert_eq!(meta_line(None, Some(900), None, 100), "900 tracks");
        assert_eq!(meta_line(None, None, None, 97), "97 tracks");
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
}
