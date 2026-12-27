//! Search: one call brings the service's best hits of any kind (`topHits`, up to 100 whatever the
//! limit) and the first batch of artists, tracks, albums and playlists; later batches ask for one
//! kind at a time.
//!
//! Videos and uploads are not asked for: the app cannot play them, and a single item the typed
//! models do not expect fails the whole answer. Checked against the real service (2026-12-27):
//! `offset + limit` may not exceed [`WINDOW`], and the total of a section is sometimes 0 with items
//! in it, so a total only counts when it is not.

use super::{collection, describe, map};
use crate::diag;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tidal_core::model::{Card, CollectionRef, SearchBatch, SearchKind, SearchResults, Track};
use tidlers::client::models::search::config::{SearchConfig, SearchType};
use tidlers::client::models::search::{
    SearchAlbumHit, SearchArtistHit, SearchArtistSummary, SearchPlaylistHit, SearchResultSection,
    SearchResultsResponse, SearchTopHit, SearchTrackHit,
};
use tidlers::TidalClient;

const BATCH: u32 = 50;
/// The service answers 400 when `offset + limit` goes past this.
const WINDOW: u32 = 300;
const KINDS: [SearchKind; 4] = [SearchKind::Artists, SearchKind::Tracks, SearchKind::Albums, SearchKind::Playlists];

pub async fn fetch(client: &TidalClient, query: &str) -> Result<SearchResults, String> {
    let r = client.search(config(query, &KINDS, 0)).await.map_err(|e| describe(&e))?;
    Ok(results(query, r))
}

/// The batch of `kind` at `offset` (a `next` of an earlier answer).
pub async fn more(client: &TidalClient, query: &str, kind: SearchKind, offset: u32) -> Result<SearchBatch, String> {
    let r = client.search(config(query, &[kind], offset)).await.map_err(|e| describe(&e))?;
    let next = next(&r, kind, offset);
    let (tracks, cards) = match kind {
        SearchKind::Tracks => (tracks(&r), Vec::new()),
        _ => (Vec::new(), cards(&r, kind)),
    };
    Ok(SearchBatch { kind, offset, tracks, cards, next })
}

fn config(query: &str, kinds: &[SearchKind], offset: u32) -> SearchConfig {
    let types = kinds
        .iter()
        .map(|k| match k {
            SearchKind::Artists => SearchType::Artists,
            SearchKind::Tracks => SearchType::Tracks,
            SearchKind::Albums => SearchType::Albums,
            SearchKind::Playlists => SearchType::Playlists,
        })
        .collect();
    SearchConfig { query: query.to_string(), types, limit: BATCH, offset, ..SearchConfig::default() }
}

fn results(query: &str, r: SearchResultsResponse) -> SearchResults {
    let mut out = SearchResults {
        query: query.to_string(),
        top: r.top_hits.iter().flatten().filter_map(top_card).collect(),
        artists: cards(&r, SearchKind::Artists),
        tracks: tracks(&r),
        albums: cards(&r, SearchKind::Albums),
        playlists: cards(&r, SearchKind::Playlists),
        next: KINDS.into_iter().filter_map(|k| next(&r, k, 0).map(|n| (k, n))).collect(),
    };
    if out.top.is_empty() {
        out.top = best_of_each(&r);
    }
    out
}

fn items<T>(s: &Option<SearchResultSection<T>>) -> &[T] {
    s.as_ref().map_or(&[], |s| &s.items)
}

fn tracks(r: &SearchResultsResponse) -> Vec<Track> {
    items(&r.tracks).iter().map(track).collect()
}

fn cards(r: &SearchResultsResponse, kind: SearchKind) -> Vec<Card> {
    match kind {
        SearchKind::Artists => items(&r.artists).iter().map(artist_card).collect(),
        SearchKind::Albums => items(&r.albums).iter().map(album_card).collect(),
        SearchKind::Playlists => items(&r.playlists).iter().map(playlist_card).collect(),
        SearchKind::Tracks => Vec::new(),
    }
}

fn next(r: &SearchResultsResponse, kind: SearchKind, offset: u32) -> Option<u32> {
    fn size<T>(s: &Option<SearchResultSection<T>>) -> (usize, u32) {
        s.as_ref().map_or((0, 0), |s| (s.items.len(), s.total_number_of_items))
    }
    let (got, total) = match kind {
        SearchKind::Artists => size(&r.artists),
        SearchKind::Tracks => size(&r.tracks),
        SearchKind::Albums => size(&r.albums),
        SearchKind::Playlists => size(&r.playlists),
    };
    next_offset(offset, got, total)
}

fn next_offset(offset: u32, got: usize, total: u32) -> Option<u32> {
    let next = offset + BATCH;
    let ended = got == 0 || next + BATCH > WINDOW || (total > 0 && next >= total);
    (!ended).then_some(next)
}

/// A hit of the mixed list, its subtitle starting with what it is. `None` (logged) for a kind the
/// app does not have or a shape it does not know: one odd hit must not cost the others.
fn top_card(h: &SearchTopHit) -> Option<Card> {
    fn parse<T: DeserializeOwned>(kind: &str, v: &Value) -> Option<T> {
        let mut v = v.clone();
        // The service leaves this field out of top hits only, and the crate's models require it.
        if let Some(o) = v.as_object_mut() {
            o.entry("artifactType").or_insert_with(|| kind.into());
        }
        serde_json::from_value(v)
            .map_err(|e| diag::log(&format!("search: skipped a top hit ({kind}): {e}")))
            .ok()
    }
    let kind = h.hit_type.as_str();
    match kind {
        "ARTISTS" => parse(kind, &h.value).map(|a| top_artist(&a)),
        "TRACKS" => parse(kind, &h.value).map(|t| top_track(&t)),
        "ALBUMS" => parse(kind, &h.value).map(|a| top_album(&a)),
        "PLAYLISTS" => parse(kind, &h.value).map(|p| top_playlist(&p)),
        _ => {
            diag::log(&format!("search: skipped a top hit of kind {kind}"));
            None
        }
    }
}

/// Stands in for a missing `topHits`: the first artist, album, playlist and tracks.
fn best_of_each(r: &SearchResultsResponse) -> Vec<Card> {
    let mut out: Vec<Card> = items(&r.artists).iter().take(1).map(top_artist).collect();
    out.extend(items(&r.tracks).iter().take(2).map(top_track));
    out.extend(items(&r.albums).iter().take(1).map(top_album));
    out.extend(items(&r.playlists).iter().take(1).map(top_playlist));
    out
}

fn top_artist(a: &SearchArtistHit) -> Card {
    Card { subtitle: "Artist".into(), ..artist_card(a) }
}

fn top_track(t: &SearchTrackHit) -> Card {
    let t = track(t);
    Card {
        title: t.title.clone(),
        subtitle: join_dot(&["Track", &t.artist]),
        art_seed: t.id,
        art: t.art.clone(),
        play: Some(t),
        ..Card::default()
    }
}

fn top_album(a: &SearchAlbumHit) -> Card {
    let kind = match a.album_type.as_deref() {
        Some("EP") => "EP",
        Some("SINGLE") => "Single",
        _ => "Album",
    };
    let c = album_card(a);
    Card { subtitle: join_dot(&[kind, &c.subtitle]), ..c }
}

fn top_playlist(p: &SearchPlaylistHit) -> Card {
    let c = playlist_card(p);
    Card { subtitle: join_dot(&["Playlist", &c.subtitle]), ..c }
}

fn track(t: &SearchTrackHit) -> Track {
    Track {
        id: t.id,
        title: titled(&t.title, t.version.as_deref()),
        artist: names(&t.artists),
        album: t.album.as_ref().map(|a| a.title.clone()).unwrap_or_default(),
        duration: t.duration as f32,
        art: t.album.as_ref().and_then(|a| art(&a.cover)),
        main_artist: t.artists.iter().find_map(|a| map::artist_ref(a.id?, a.name.as_deref()?)),
    }
}

fn artist_card(a: &SearchArtistHit) -> Card {
    Card { title: a.name.clone(), art_seed: a.id, art: art(&a.picture), artist: Some(a.id), ..Card::default() }
}

fn album_card(a: &SearchAlbumHit) -> Card {
    let year = a.release_date.as_deref().and_then(collection::year_of).unwrap_or_default();
    Card {
        title: titled(&a.title, a.version.as_deref()),
        subtitle: join_dot(&[&names(&a.artists), &year]),
        art_seed: a.id,
        art: art(&a.cover),
        open: Some(CollectionRef::Album(a.id)),
        ..Card::default()
    }
}

fn playlist_card(p: &SearchPlaylistHit) -> Card {
    Card {
        title: p.title.clone(),
        subtitle: match p.number_of_tracks {
            Some(1) => "1 track".into(),
            Some(n) => format!("{n} tracks"),
            None => String::new(),
        },
        art_seed: map::seed(&p.uuid),
        // `image` is a landscape one, in other sizes.
        art: art(&p.square_image),
        open: Some(CollectionRef::Playlist(p.uuid.clone())),
        ..Card::default()
    }
}

fn art(id: &Option<String>) -> Option<String> {
    id.as_deref().and_then(collection::cover_url)
}

fn names(artists: &[SearchArtistSummary]) -> String {
    map::join_names(artists.iter().filter_map(|a| a.name.as_deref()))
}

fn titled(title: &str, version: Option<&str>) -> String {
    match version.map(str::trim) {
        Some(v) if !v.is_empty() => format!("{title} ({v})"),
        _ => title.to_string(),
    }
}

fn join_dot(parts: &[&str]) -> String {
    parts.iter().copied().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn track_json(id: u64) -> Value {
        json!({
            "artifactType": "x", "id": id, "editable": false, "title": "Get Lucky", "version": "Radio Edit",
            "album": {"id": 9, "title": "RAM", "cover": "aa-bb", "upload": false},
            "artists": [{"id": 8847, "name": "Daft Punk"}, {"id": 5, "name": "Pharrell Williams"}],
            "duration": 248, "popularity": 1, "doublePopularity": 0.5, "explicit": false, "replayGain": -9.1
        })
    }

    fn album_json() -> Value {
        json!({
            "artifactType": "x", "id": 9, "title": "RAM", "artists": [{"id": 8847, "name": "Daft Punk"}],
            "cover": "aa-bb", "releaseDate": "2013-05-20", "type": "ALBUM"
        })
    }

    fn artist_json() -> Value {
        json!({"artifactType": "x", "id": 8847, "name": "Daft Punk", "picture": null})
    }

    fn playlist_json() -> Value {
        json!({
            "artifactType": "x", "uuid": "u-1", "title": "Essentials", "numberOfTracks": 25,
            "image": "wide", "squareImage": "cc-dd"
        })
    }

    fn section(items: Vec<Value>, total: u32) -> Value {
        json!({"items": items, "totalNumberOfItems": total})
    }

    /// As the service sends it: a top hit has no `artifactType`.
    fn hit(kind: &str, mut value: Value) -> Value {
        value.as_object_mut().unwrap().remove("artifactType");
        json!({"type": kind, "value": value})
    }

    fn answer(top: Value) -> SearchResults {
        let r = serde_json::from_value(json!({
            "topHits": top,
            "artists": section(vec![artist_json()], 1),
            "tracks": section(vec![track_json(1), track_json(2)], 270),
            "albums": section(vec![album_json()], 0),
            "playlists": section(vec![], 0),
        }))
        .expect("the fixture matches the tidlers search model");
        results("daft punk", r)
    }

    #[test]
    fn top_hits_keep_their_order_and_say_what_they_are() {
        let r = answer(json!([
            hit("ARTISTS", artist_json()),
            hit("ALBUMS", album_json()),
            hit("TRACKS", track_json(1)),
            hit("PLAYLISTS", playlist_json()),
        ]));
        let got: Vec<_> = r.top.iter().map(|c| (c.title.as_str(), c.subtitle.as_str())).collect();
        assert_eq!(
            got,
            vec![
                ("Daft Punk", "Artist"),
                ("RAM", "Album · Daft Punk · 2013"),
                ("Get Lucky (Radio Edit)", "Track · Daft Punk, Pharrell Williams"),
                ("Essentials", "Playlist · 25 tracks"),
            ]
        );
        assert_eq!(r.top[0].artist, Some(8847));
        assert_eq!(r.top[1].open, Some(CollectionRef::Album(9)));
        assert_eq!(r.top[2].play.as_ref().map(|t| t.id), Some(1));
        assert_eq!(r.top[3].open, Some(CollectionRef::Playlist("u-1".into())));
        assert!(r.top[3].art.as_deref().is_some_and(|a| a.contains("cc/dd")), "the square image");
    }

    #[test]
    fn an_unknown_or_broken_hit_is_skipped() {
        let r = answer(json!([
            {"type": "VIDEOS", "value": {}},
            {"type": "TRACKS", "value": {"id": "not a track"}},
            hit("ARTISTS", artist_json()),
        ]));
        assert_eq!(r.top.len(), 1);
    }

    #[test]
    fn without_top_hits_the_best_of_each_kind_stands_in() {
        let titles: Vec<_> = answer(Value::Null).top.into_iter().map(|c| c.title).collect();
        assert_eq!(titles, vec!["Daft Punk", "Get Lucky (Radio Edit)", "Get Lucky (Radio Edit)", "RAM"]);
    }

    #[test]
    fn tracks_carry_what_the_player_needs() {
        let r = answer(Value::Null);
        let t = &r.tracks[0];
        assert_eq!((t.album.as_str(), t.duration), ("RAM", 248.0));
        assert_eq!(t.main_artist.as_ref().map(|a| a.id), Some(8847));
        assert!(r.next.contains(&(SearchKind::Tracks, 50)));
        assert!(!r.next.iter().any(|(k, _)| *k == SearchKind::Artists), "the total says it is complete");
    }

    #[test]
    fn paging_stops_at_the_total_and_inside_the_window() {
        assert_eq!(next_offset(0, 50, 316), Some(50));
        assert_eq!(next_offset(200, 50, 316), Some(250));
        assert_eq!(next_offset(250, 50, 316), None, "offset 300 is refused");
        assert_eq!(next_offset(50, 50, 100), None);
        assert_eq!(next_offset(0, 50, 0), Some(50), "a zero total says nothing");
        assert_eq!(next_offset(50, 0, 0), None);
    }
}
