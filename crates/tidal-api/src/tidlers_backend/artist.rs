//! The artist page: header, top tracks, discography and biography, fetched concurrently.
//!
//! Everything goes through `tidlers`' typed calls. The v1 API gives the header (`get_artist`), the
//! popular tracks (`toptracks`, the only list in popularity order) and the discography by category
//! (`get_artist_albums_filtered`). The biography, follower count and official links come from the
//! OpenAPI v2 profile; when it has no biography (or the call fails, e.g. for a token the v2 API does
//! not accept) the v1 `bio` endpoint is tried, where "no biography" is a 404.
//!
//! Only the header is required: any other section that fails is logged and left empty, and the page
//! hides its tab.

use super::{describe, map};
use crate::diag;
use std::collections::HashMap;
use tidal_core::model::{Artist, ArtistAbout, Card, CollectionRef};
use tidlers::client::models::album::ArtistAlbum;
use tidlers::client::models::artist::{
    ArtistAlbumsFilter, OpenApiArtistIncludedAttributes, OpenApiArtistProfileResponse,
};
use tidlers::TidalClient;

/// Popular tracks shown on the page (the service ranks a couple of hundred).
const TOP_TRACKS: u32 = 20;
/// The discography endpoint's own limit per call.
const PAGE: u32 = 100;
/// Bound per category: a prolific artist can have thousands of "appears on" entries.
const MAX_RELEASES: usize = 300;

pub async fn fetch(client: &TidalClient, id: u64) -> Result<Artist, String> {
    let sid = id.to_string();
    let (header, top, albums, singles, appears_on, profile) = tokio::join!(
        client.get_artist(sid.clone()),
        client.get_artist_tracks(sid.clone(), Some(TOP_TRACKS), Some(0)),
        releases(client, id, ArtistAlbumsFilter::Albums),
        releases(client, id, ArtistAlbumsFilter::EpsAndSingles),
        releases(client, id, ArtistAlbumsFilter::Compilations),
        client.get_artist_profile(sid.clone()),
    );
    let header = header.map_err(|e| describe(&e))?;

    let mut a = Artist {
        name: header.name,
        art: header.picture.as_deref().filter(|p| !p.is_empty()).map(map::art_template),
        roles: roles_line(header.artist_roles.iter().map(|r| r.category.as_str())),
        mix: header.mixes.as_ref().and_then(|m| m.get("ARTIST_MIX")).cloned(),
        ..Artist::default()
    };
    match top {
        Ok(t) => a.top = t.items.iter().map(map::map_track).collect(),
        Err(e) => diag::log(&format!("artist {id}: top tracks failed: {}", describe(&e))),
    }
    a.albums = cards(albums, Section::Albums);
    a.singles = cards(singles, Section::Singles);
    a.appears_on = cards(appears_on, Section::AppearsOn);

    let mut about = match profile {
        Ok(p) => {
            let (followers, about) = from_profile(&p);
            a.followers = followers;
            about
        }
        Err(e) => {
            diag::log(&format!("artist {id}: v2 profile failed: {}", describe(&e)));
            ArtistAbout::default()
        }
    };
    if about.bio.is_empty() {
        match client.get_artist_bio(sid).await {
            Ok(b) => {
                about.bio = clean_bio(b.text.as_deref().unwrap_or_default());
                about.source = Some(b.source).filter(|s| !s.trim().is_empty());
            }
            // A 404 here is the normal "no biography" answer.
            Err(e) => diag::log(&format!("artist {id}: no v1 biography: {}", describe(&e))),
        }
    }
    if !about.bio.is_empty() || !about.links.is_empty() {
        a.about = Some(about);
    }
    Ok(a)
}

/// One discography category, page by page up to [`MAX_RELEASES`]. Only a failing first page is an
/// error; a later one keeps what arrived.
async fn releases(
    client: &TidalClient,
    id: u64,
    filter: ArtistAlbumsFilter,
) -> Result<Vec<ArtistAlbum>, String> {
    let mut out = Vec::new();
    let mut offset = 0u32;
    while out.len() < MAX_RELEASES {
        let page = match client
            .get_artist_albums_filtered(id.to_string(), filter.clone(), Some(PAGE), Some(offset))
            .await
        {
            Ok(p) => p,
            Err(e) if out.is_empty() => return Err(describe(&e)),
            Err(e) => {
                diag::log(&format!("artist {id}: {filter} stopped after {}: {}", out.len(), describe(&e)));
                break;
            }
        };
        let got = page.items.len();
        out.extend(page.items);
        if got < PAGE as usize || out.len() >= page.total_number_of_items as usize {
            break;
        }
        offset += PAGE;
    }
    Ok(out)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Albums,
    Singles,
    AppearsOn,
}

fn cards(r: Result<Vec<ArtistAlbum>, String>, section: Section) -> Vec<Card> {
    match r {
        Ok(list) => {
            let items: Vec<Release> = list.iter().map(Release::from).collect();
            dedupe(items).into_iter().map(|r| r.card(section)).collect()
        }
        Err(e) => {
            diag::log(&format!("artist: discography section failed: {e}"));
            Vec::new()
        }
    }
}

/// What the page needs from a release, kept apart from the crate's type so the grouping is testable.
#[derive(Clone, Debug, PartialEq)]
struct Release {
    id: u64,
    title: String,
    version: Option<String>,
    date: String,
    kind: String,
    cover: String,
    artist: String,
    explicit: bool,
    hi_res: bool,
    popularity: u32,
}

impl From<&ArtistAlbum> for Release {
    fn from(a: &ArtistAlbum) -> Self {
        Release {
            id: a.id.max(0) as u64,
            title: a.title.clone(),
            version: a.version.clone().filter(|v| !v.trim().is_empty()),
            date: a.release_date.clone(),
            kind: a.album_type.clone(),
            cover: a.cover.clone(),
            artist: a.artist.name.clone(),
            explicit: a.explicit,
            hi_res: a.media_metadata.tags.iter().any(|t| t == "HIRES_LOSSLESS"),
            popularity: a.popularity,
        }
    }
}

impl Release {
    fn card(self, section: Section) -> Card {
        let year = year_of(&self.date);
        let subtitle = match section {
            Section::Albums => year.unwrap_or_default(),
            Section::Singles => join_dot([year, kind_label(&self.kind)]),
            Section::AppearsOn => join_dot([Some(self.artist.clone()), year]),
        };
        let title = match &self.version {
            Some(v) => format!("{} ({v})", self.title),
            None => self.title.clone(),
        };
        Card {
            title,
            subtitle,
            art_seed: self.id,
            art: Some(self.cover.trim())
                .filter(|c| !c.is_empty())
                .map(|c| if c.starts_with("http") { c.to_string() } else { map::art_template(c) }),
            play: None,
            open: Some(CollectionRef::Album(self.id)),
            artist: None,
        }
    }

    /// Editions the service lists separately (explicit/clean, quality variants) share these.
    fn edition_key(&self) -> (String, String, String) {
        (
            self.title.trim().to_lowercase(),
            self.version.as_deref().unwrap_or_default().trim().to_lowercase(),
            self.date.clone(),
        )
    }

    /// Which edition of a group to show: Hi-Res first, then explicit (the original), then the most
    /// played.
    fn rank(&self) -> (bool, bool, u32) {
        (self.hi_res, self.explicit, self.popularity)
    }
}

/// One entry per edition group, at the place of the group's first entry (the service's order).
fn dedupe(items: Vec<Release>) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::new();
    let mut seen: HashMap<(String, String, String), usize> = HashMap::new();
    for r in items {
        match seen.get(&r.edition_key()) {
            Some(&i) => {
                if r.rank() > out[i].rank() {
                    out[i] = r;
                }
            }
            None => {
                seen.insert(r.edition_key(), out.len());
                out.push(r);
            }
        }
    }
    out
}

fn kind_label(kind: &str) -> Option<String> {
    match kind {
        "EP" => Some("EP".into()),
        "SINGLE" => Some("Single".into()),
        _ => None,
    }
}

fn join_dot<const N: usize>(parts: [Option<String>; N]) -> String {
    parts.into_iter().flatten().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// `2026-05-01` -> `2026`.
fn year_of(date: &str) -> Option<String> {
    let year: String = date.chars().take(4).collect();
    (year.len() == 4 && year.chars().all(|c| c.is_ascii_digit())).then_some(year)
}

/// `Artist · Songwriter · Producer`: the first few distinct roles, without the catch-all `Misc`.
fn roles_line<'a>(roles: impl Iterator<Item = &'a str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    for r in roles.map(str::trim) {
        if !r.is_empty() && !r.eq_ignore_ascii_case("misc") && !out.contains(&r) {
            out.push(r);
        }
        if out.len() == 3 {
            break;
        }
    }
    out.join(" · ")
}

/// Followers and the About contents of the v2 profile.
fn from_profile(p: &OpenApiArtistProfileResponse) -> (Option<u64>, ArtistAbout) {
    let attrs = p.data.attributes.as_ref();
    let mut about = ArtistAbout {
        links: attrs
            .map(|a| {
                a.external_links
                    .iter()
                    .filter(|l| !l.href.trim().is_empty())
                    .map(|l| (link_label(&l.meta.link_type), l.href.clone()))
                    .collect()
            })
            .unwrap_or_default(),
        ..ArtistAbout::default()
    };
    for inc in &p.included {
        if let Some(OpenApiArtistIncludedAttributes::Biography(b)) = &inc.attributes {
            about.bio = clean_bio(b.text.as_deref().unwrap_or_default());
            about.source = b.source.clone().filter(|s| !s.trim().is_empty());
        }
    }
    (attrs.and_then(|a| a.number_of_followers), about)
}

/// `OFFICIAL_HOMEPAGE` -> `Official homepage`.
fn link_label(kind: &str) -> String {
    let words = kind.trim().to_lowercase().replace('_', " ");
    let mut c = words.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => "Link".into(),
    }
}

/// The biography as plain text: `[wimpLink ...]Name[/wimpLink]` keeps `Name`, other tags go and the
/// common entities are decoded. The service separates paragraphs with a single `<br/>` (or a line
/// break), so every break, single or repeated, becomes one blank line between paragraphs.
pub(super) fn clean_bio(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(i) = rest.find(['[', '<', '&']) {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        if rest.starts_with("[wimpLink") || rest.starts_with("[/wimpLink") {
            rest = rest.find(']').map_or("", |j| &rest[j + 1..]);
        } else if rest.starts_with('<') {
            let end = rest.find('>');
            let tag = end.map_or("", |j| &rest[1..j]).trim().to_lowercase();
            if tag.starts_with("br") || tag == "p" || tag == "/p" {
                out.push('\n');
            }
            rest = end.map_or("", |j| &rest[j + 1..]);
        } else if rest.starts_with('&') {
            let ent = [("&amp;", "&"), ("&quot;", "\""), ("&apos;", "'"), ("&#39;", "'"), ("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", " ")]
                .into_iter()
                .find(|(e, _)| rest.starts_with(e));
            match ent {
                Some((e, s)) => {
                    out.push_str(s);
                    rest = &rest[e.len()..];
                }
                None => {
                    out.push('&');
                    rest = &rest[1..];
                }
            }
        } else {
            out.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    out.push_str(rest);

    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(id: u64, title: &str, date: &str, explicit: bool, hi_res: bool) -> Release {
        Release {
            id,
            title: title.into(),
            version: None,
            date: date.into(),
            kind: "ALBUM".into(),
            cover: "ab-cd".into(),
            artist: "Bo Burnham".into(),
            explicit,
            hi_res,
            popularity: 0,
        }
    }

    #[test]
    fn editions_of_one_release_collapse_to_the_best_at_the_first_place() {
        // Shape of the real ALBUMS answer for Bo Burnham: five editions of one release, then others.
        let items = vec![
            rel(1, "THE INSIDE OUTTAKES", "2022-06-02", false, false),
            rel(2, "THE INSIDE OUTTAKES", "2022-06-02", true, false),
            rel(3, "THE INSIDE OUTTAKES", "2022-06-02", true, true),
            rel(4, "INSIDE (DELUXE)", "2021-06-11", true, false),
            rel(5, "INSIDE", "2021-06-11", false, false),
            rel(6, "Inside (Deluxe)", "2021-06-11", false, false),
            rel(7, "What.", "2013-12-03", true, false),
        ];
        let ids: Vec<u64> = dedupe(items).iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![3, 4, 5, 7]);
    }

    #[test]
    fn a_reissue_on_another_date_is_its_own_entry() {
        let items = vec![rel(1, "Album", "2010-01-01", true, false), rel(2, "Album", "2020-01-01", true, false)];
        assert_eq!(dedupe(items).len(), 2);
    }

    #[test]
    fn cards_say_year_kind_or_artist_by_section() {
        let mut r = rel(9, "Song", "2024-03-01", false, false);
        r.kind = "SINGLE".into();
        assert_eq!(r.clone().card(Section::Albums).subtitle, "2024");
        assert_eq!(r.clone().card(Section::Singles).subtitle, "2024 · Single");
        assert_eq!(r.clone().card(Section::AppearsOn).subtitle, "Bo Burnham · 2024");
        let c = r.card(Section::Albums);
        assert_eq!(c.open, Some(CollectionRef::Album(9)));
        assert!(c.art.as_deref().is_some_and(|a| a.contains("{px}")));
    }

    #[test]
    fn a_version_is_part_of_the_title() {
        let mut r = rel(1, "Album", "2024-01-01", false, false);
        r.version = Some("Live".into());
        assert_eq!(r.card(Section::Albums).title, "Album (Live)");
    }

    #[test]
    fn roles_skip_misc_and_repeats_and_stop_at_three() {
        let roles = ["Artist", "Songwriter", "Misc", "Artist", "Producer", "Engineer"];
        assert_eq!(roles_line(roles.into_iter()), "Artist · Songwriter · Producer");
        assert_eq!(roles_line([].into_iter()), "");
    }

    #[test]
    fn bio_markup_is_removed_and_links_keep_their_text() {
        let raw = "[wimpLink artistId=\"4844164\"]Kaytranada[/wimpLink] is known for a colorful array \
                   of sounds that veers from [wimpLink artistId=\"3638684\"]J Dilla[/wimpLink]-inspired \
                   beats.<br/><br/><br/>R&amp;B &quot;roots&quot;.";
        assert_eq!(
            clean_bio(raw),
            "Kaytranada is known for a colorful array of sounds that veers from J Dilla-inspired \
             beats.\n\nR&B \"roots\"."
        );
    }

    #[test]
    fn a_single_break_separates_paragraphs() {
        // The service's own shape: one `<br/>` between paragraphs, no newline characters.
        assert_eq!(clean_bio("First paragraph.<br/>Second one.<br />Third."), "First paragraph.\n\nSecond one.\n\nThird.");
        assert_eq!(clean_bio("Line one.\nLine two."), "Line one.\n\nLine two.");
    }

    #[test]
    fn bio_keeps_unknown_brackets_and_ampersands() {
        assert_eq!(clean_bio("Rock & roll [live]  "), "Rock & roll [live]");
        assert_eq!(clean_bio(""), "");
        assert_eq!(clean_bio("unterminated [wimpLink artistId=\"1\""), "unterminated");
    }

    #[test]
    fn link_labels_read_as_words() {
        assert_eq!(link_label("OFFICIAL_HOMEPAGE"), "Official homepage");
        assert_eq!(link_label(""), "Link");
    }
}
