# Backend on `tidlers`

The `tidlers` crate is the **only** backend: every build and every platform runs it. The mock
backend and the hand-written `real` module were removed, and there is no cargo feature or
`--backend` switch to disable it.

Run (`TIDAL_CLIENT_ID`/`TIDAL_CLIENT_SECRET` are optional, see `docs/auth.md`):
```
make sim
# = cargo run --release -p tidal-sdl   (boots, then Home or sign-in)
```
Code: `crates/tidal-api/src/tidlers_backend/` (`mod.rs` adapter, `map.rs` pure mappings).

## What the adapter does
| Cmd | Implementation |
|---|---|
| `Boot` | Read saved refresh token → one **forced** refresh (also fills the user info the library needs for favourites). Rejected (400/401/403) → delete + `LoginRequired`; other errors → `LoginFailed`. |
| `StartLogin` | PKCE: the relay builds the sign-in page around the crate's own client and `redirect_uri` → `Evt::PkceLogin` (two QR codes) → the phone signs in and pastes the resulting address on the relay → `finish_pkce_login(...)`, then `subscription()` for the quality. Any failure → `Evt::FallbackOffered`. |
| `StartLoginFallback` | `get_oauth_link()` → `Evt::LoginCode` (QR) → `wait_for_oauth(...)`. Library timeout → new code automatically (max 6). |
| `CancelLogin` | Taken inside the PKCE wait: stops polling the relay without waiting for the timeout. |
| `LoadLiked { offset }` | `get_collection_track_favorites`, one batch of 100 from `offset` → `TrackPage` of `Track` (artists joined, version appended). The next offset is `offset + 100` until the service's total: a batch can come back short (unavailable tracks are left out) without being the last. |
| `LoadHome` | Raw `/home/feed/static` (see `home.rs`) → horizontal lists → shelves. Album/playlist/mix cards carry a `CollectionRef`, artist cards an artist id. |
| `LoadCollection` | Album: `get_album` (header and the artist "Go to artist" opens, not fatal) + `get_album_items`. Playlist: `get_playlist` + `get_playlist_items(INDEX, ASC)`. Mix: `get_mix_info` (header, not fatal) + `get_mix_tracks`. Header and the first batch of 100 concurrently; `LoadCollectionTracks` fetches each later batch as the page scrolls (no cap). |
| `LoadArtist` | Concurrently: `get_artist` (header, required), `get_artist_tracks(20)`, `get_artist_albums_filtered` × `ALBUMS`/`EPSANDSINGLES`/`COMPILATIONS` (pages of 100, up to 300 each, editions collapsed) and the v2 `get_artist_profile` (followers, links, biography); `get_artist_bio` (v1) only when v2 has no biography. Any section but the header may fail and is left empty. |
| `Search` | `search` with artists, tracks, albums and playlists, 50 of each: the mixed `topHits` and the first batch of every tab in one call (see `search.rs`). |
| `SearchMore` | The same call for one kind from `offset`. |
| `LoadLyrics` | `get_track_lyrics` → `subtitles` (LRC) else `lyrics` → LRC parser. Timestamps ⇒ synced; otherwise "unsynced" mode (static text, Up/Down scroll). No lyrics / error ⇒ empty list. |
| `Logout` | Delete session file. |

Core changes this required: `Card.play` is now `Option<Track>` (+ `art_url`), `Evt::Lyrics`
gained `synced`, `Action::Toast`, and the player has an unsynced lyrics mode. Collections added
`Card.open: Option<CollectionRef>`, `Cmd::LoadCollection`, `Evt::{Collection, CollectionFailed}` and
the single `Collection` screen (album/playlist/mix).

## Findings from reading the crate (0.5.0, updated for 0.7.0)
1. **It embeds default client credentials** (base64-obfuscated in `auth/credentials.rs`), and two different
   pairs: one for `with_oauth()` (device code) and one inside `PkceConfig::try_default()` (PKCE). The device
   flow keeps the embedded pair. The PKCE flow is switched to the client named by `TIDAL_CLIENT_ID` /
   `TIDAL_CLIENT_SECRET` in `auth_for`, because the code is authorized for the relay's client and every later
   refresh has to authenticate as that same client (see `docs/auth.md` §Credentials); without the variables
   the embedded PKCE pair is used and a notice says so in `tide.log`.
2. `TidalClient` is `Serialize` **including `client_secret` and tokens**: never dump it to
   disk. The adapter persists only the refresh token (`tidlers-session.json`, mode 0600).
3. `wait_for_oauth` treats `slow_down` as fatal (the hand-written backend backs off instead).
   Expect an occasional "try again" on slow polling; fixing it means patching/forking.
4. Scope is hard-coded to `r_usr w_usr w_sub` (matches what we used).
5. Home feed models have many **required** fields. A real response may fail to
   deserialize; then you get a toast "Could not load Home" and the skeleton stays.
   Album/playlist/mix cards now open a `Collection` page (see `LoadCollection`); **artist** cards
   still only toast, since there is no artist page.
6. `LyricsResponse` (0.7.0) has `subtitles` (timed LRC) and `lyrics` (plain text), both optional.
   The backend parses `subtitles` first and falls back to `lyrics`; 0.5.0 exposed only `lyrics`, so
   synced lyrics rarely showed up before the upgrade. Seen working on the desktop with the real service
   (2026-12-27): the player follows the timed lines.
7. TLS: `reqwest 0.13` default features ⇒ rustls + **aws-lc-rs** (C build). It compiles
   natively here. Cross-compiling to the webOS ARM target is **not tested** and is the
   main M4 risk. The crate is edition 2024 (Rust ≥ 1.85; our lockfile needs ≥ 1.88).
8. **PKCE**: `initiate_pkce_login()` / `finish_pkce_login()` exist, but `PkceConfig::try_default()`
   pins `redirect_uri` to `https://tidal.com/android/login/auth` and the URL carries no `state`;
   this app overrides the redirect (to the TV's LAN address) and appends its own `state`, because
   both live outside the library's API. `client_unique_key` is regenerated on every
   `TidalAuth::with_pkce()`, and `refresh_access_token` only uses the PKCE credentials while
   `pkce_login` is set — hence the flow is saved with the token (`docs/auth.md`).
9. **DASH manifests (HiRes)**: up to 0.5.0 the crate kept the *raw* MPD attribute values, so the
   URLs arrived with `&amp;` still in them (0.7.0 decodes the entities; our unescape is now a no-op
   kept as a guard). They are still relative to `<BaseURL>`;
   `get_init_url()` also falls back to `urls[0]`, which is that `<BaseURL>` (a directory).
   Fetching either one earns `HTTP 403`. `tidal-api` unescapes the entities, joins the relative
   paths and never fetches a bare directory (`dash_url`/`dash_base` in `tidlers_backend`).
10. **Mix headers**: 0.5.0 had only `get_mix_tracks`, so a mix page lived on the Home card's
    header. 0.7.0 adds `get_mix_info` (read from the mix's page). It runs alongside the tracks; if it
    fails, the card's header stays (`CollectionScreen::set_collection` never overwrites a header
    field with an empty one), which also covers a mix opened from somewhere without a card.
11. **DASH means FLAC-in-fMP4**: for these tracks the service answers `audio/mp4` with
    `codecs="flac"` (init segment + `moof`/`mdat` fragments) even at `LOSSLESS`. The crate has no
    stream helper at all, so the app concatenates init + segments and symphonia's `isomp4`
    demuxes them. A `MediaSource` must not report `is_seekable` while the length is unknown —
    `isomp4` fails the whole stream with `seek error: stream is not seekable`. TidaLuna does the
    same by hand (`parseDasha(xml, "https://sp-ad-cf.audio.tidal.com")` plus a segment list with
    `init` flags), so this is not something the API gives us for free.

## Verification status
| | Status |
|---|---|
| Builds (native x86_64) | yes |
| Unit tests (LRC parsing, Track mapping, rejection classification, session file, **PKCE server**: state, 404/405, `/auth`, one-shot, timeout, request cap) | 31 pass |
| PKCE sign-in against the real service | **never run**; depends on the service accepting the LAN `redirect_uri` (else the fallback is used) |
| Home mapping | **not unit-tested** (needs huge fixtures); compiled only |
| Login / refresh / favourites / lyrics against the real service | **never run** |
| Cross-compile for webOS | **not tried** |

## Next steps
1. Confirm the first real login works with your credentials (`make sim`).
2. Confirm Liked songs and Lyrics load and Home deserializes (toasts tell you).
3. Confirm the crate cross-compiles with the NDK (aws-lc, `docs/webos.md`). If it does not, fork it
   with another TLS backend rather than reintroducing a local-only backend.

## Upgrade 0.5.0 → 0.7.0

Checked by building `tidal-api` (also with `--features webos`) against 0.7.0 and by a read-only
spike against the real service (three artists, PKCE session, country BR). What changed for us:

* **Breaking, fixed:** pagination arguments are `u32` (were `u64`); playlist items are
  `PlaylistMedia::{Track, Video}` (videos are skipped); `LyricsResponse` fields are optional.
* **Behaviour:** a 401 now arrives as `RequestClientError::StatusCode` with the response body, no
  longer as `Unauthorized`; `is_rejected` already treated both as a refusal. A playbackinfo answer
  without `manifest` is an error instead of a panic in the backend thread. The favourites call
  sends `offset` (0.5.0 misspelled it `ofset`, so paging was ignored). A new session's
  `timeOffset` is the local UTC offset instead of `+00:00`.
* **Unchanged:** auth flows, the saved-session format, reqwest/TLS. The lockfile only gains
  `chrono` and `iana-time-zone`.
* **New and used here:** `get_artist_albums_filtered` (`ALBUMS`, `EPSANDSINGLES`,
  `COMPILATIONS`), `get_mix_info`, and the OpenAPI v2 `get_artist_profile`.

Findings of the artist spike (real service, not re-checked on every run):

* `get_artist_albums` without a filter returns albums only. `COMPILATIONS` is what the web app
  calls "Appears on" (other artists' releases), not the artist's own compilations.
* The `ALBUMS` list repeats editions (explicit/clean, quality variants, deluxe) with the same
  title and date; the backend collapses them.
* v1 `/artists/{id}/bio` answers 404 when there is no biography. v2 `get_artist_profile` returns
  the same text (with `[wimpLink]` markup) and simply omits it when there is none.
* v2 `relationships/tracks` is not in popularity order, so top tracks stay on v1 `toptracks`.
* Not tested: the device-code token against OpenAPI v2 (the backend falls back to v1).

Findings of the search spike (real service, PKCE session, country BR, 2026-12-27):

* `topHits` holds up to 100 mixed hits whatever the `limit`, typed only by a `type` string (`ARTISTS`,
  `TRACKS`, `ALBUMS`, `PLAYLISTS`); each `value` is the crate's own hit struct **without `artifactType`**,
  which that struct requires: the backend fills it in before parsing.
* `offset + limit` above 300 is a 400.
* `totalNumberOfItems` was 0 for albums, artists and playlists asked for alone, with items present.
* Accents do not matter much: `coracao` and `coração` find largely the same things.
* A call took 0.3 to 1.2 s.
