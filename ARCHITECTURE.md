# Architecture

```
            ┌────────────────────────── tidal-sdl (platform) ───────────────────────────┐
 remote ──► │ SDL events ─► map_key ─► Key ─┐                                          │
            │                               ▼                                          │
            │   loop:  app.update(dt, keys) ── pump Evt ◄───────────────┐              │
            │          app.view(&mut DrawList, &metrics)                │              │
            │          renderer.render(&DrawList)  ─► GLES2 ─► swap     │              │
            └───────────────┬───────────────────────────────────────────┼──────────────┘
                            │                                           │ mpsc
                  tidal-core │  App ─ Home/Search/Liked/Collection/Player│ Cmd ▲ ▼ Evt
                  (no GL,   │  Focus · Smooth anims · DrawList          │
                   no I/O)  └───────────────────────────────────────────┼──────────────┐
                                                                         │ tidal-api    │
                                                              backend thread (tidlers)
```

## 1. Crates
| crate | responsibility | knows about |
|---|---|---|
| `tidal-core` | state, navigation/focus, layout, animation, theme; emits `DrawList` | nothing external |
| `tidal-gfx` | GLES2 renderer: SDF rounded rects, glyph atlas, scissor clips | `glow`, `fontdue` |
| `tidal-api` | backend thread implementing `Cmd → Evt` on the `tidlers` crate | `tidal-core` types |
| `tidal-sdl` | window, GL context, input mapping, main loop, screenshots, theme hot-reload | SDL2 |

Rule: dependencies point inward. The TV build swaps only `tidal-sdl`'s window/input bits.

## 2. Frame loop
`update(dt, keys)` mutates state and advances animations; `view()` is a pure
function of state that appends to a `DrawList`; the renderer consumes it.
No retained widget tree: screens are small structs that draw themselves.
Why: trivial to reason about, allocation-light, easy to test headlessly
(`App::view` with `MonoMetrics` in `app.rs` tests).

## 3. Focus & motion (the part that makes it feel smooth)
* Three focus zones: **Sidebar**, **Content** and the **mini bar**. Screens return an `Action`
  (`FocusSidebar`, `FocusBar`, `Play(track)`, `OpenCollection`, `Back`) instead of mutating the app.
* Every moving value is a `Smooth` (exponential smoothing, frame-rate
  independent): scroll offsets, per-card focus (ring + 5% scale), sidebar
  expansion, highlight bar, lyric scroll, route fade.
* Sidebar expands as an **overlay**, so content never re-layouts.
* Lists cull off-screen rows/cards before emitting commands.

### Mini bar (persistent "now playing")
`widgets::minibar::MiniBar` is a component, not a page: it takes a borrowed `model::NowPlaying`, returns a
`BarAction` and knows nothing about routes or the backend. `App` draws it above the page (below the sidebar
overlay and the toast) on every route except Login and the full player, and acts on its actions
(play/pause, open the full player). Playback survives navigation: Back from the player no longer sends
`PlayerCmd::Stop`, and `PlayerScreen` keeps its clock running on every route.

To use it from a new page: (1) call `set_bottom_inset(minibar::RESERVED)`-style handling like `HomeScreen`
does, so content stays clear of the bar; (2) return `Action::FocusBar` when Down runs off the end of the page.
The bar is reached **only** that way (or via the sidebar's "Reproduzindo agora" entry), so the arrow keys keep
their normal meaning everywhere else. Up/Back leaves the bar; Left/Right pick play/pause or the chevron.
A finished or failed stream is flagged (`PlayerScreen::is_dead`): play then reloads it with a new `Cmd::Play`,
because a `Resume` would reach no stream. Selecting the track that is already playing only shows the player.

### Queue (continuous playback)
The list a track was started from lives in `App` (`tidal_core::queue::Queue`), not in the backend and not in a
`Cmd`/`Evt`: a collection page returns `Action::PlayFrom { tracks, index }`, and on `Evt::TrackEnded` the app
loads the next track with the same `Cmd::Play` a click uses, **without navigating** — the user stays on whatever
page they were on and the mini bar follows. The end of the list keeps the old stopped state (no looping), and
playing a single track (Home, Liked) clears the queue. The UI deliberately does not show the queue position
(the service's own client does not either). Manual "add to queue" is not implemented; Next/Prev keep their
existing transport meaning.

### Collection pages
An album, a playlist and a mix share `screens/collection.rs`: the same header and track rows, with
`Route::Collection` and one `Cmd::LoadCollection(CollectionRef)` — the ref says which backend path to
take (`Album(u64)`, `Playlist(uuid)`, `Mix(id)`). The list itself (selection, smooth scroll, focus
highlight, row layout, culling, bottom inset) is `widgets/tracklist.rs`, shared with Liked songs; the
screens differ only in their header, their empty state and what Back does. The page opens **immediately** with the header from
the card (a `CollectionPreview`) and a skeleton list; `Evt::Collection` fills the tracks and only
overwrites a header field the service actually sent (`set_collection`). A mix's header comes from
`get_mix_info` (tidlers 0.7.0); when that call fails, the card's title, subtitle and image stay. Pages opened from content (collections, and the artist page) are
**stacked** on the sidebar page they started from (`App::pages` over `App::base`): each keeps its own
screen, so Back pops to the page below exactly as it was left, without reloading it. Choosing
another sidebar entry (or OK on the one under the stack) drops the stack; Right or Back from the
sidebar only returns to the page. It is capped at 8 pages (the oldest is forgotten). "Go to artist"
(the player's artist line, an album's header) goes back to that artist's page when it is already in
the stack instead of opening a copy; from the player a new page goes on top of the pages it covered. Backend answers
carry the ref they were asked for (`Evt::Collection(ref, ..)`) and land on the page showing it, even
when it is no longer on top. Left still goes to the sidebar; playing a row sends `Cmd::Play` and sets
`return_to = Collection`, so Back from the player comes back here.

Long track lists (a collection, Liked songs) load in batches of 100 (the API's limit): the page
opens with the first, and `paging::Paging` asks for the next one (`Cmd::LoadCollectionTracks`,
`Cmd::LoadLiked { offset }`) once the selection is within 20 rows of the end, so the list scrolls on
without a cap. Offsets are the service's, carried back in `TrackPage::next`: a batch can hold fewer
tracks than asked for (the service drops unavailable ones), so a short batch is not the end — only
the service's total or an empty batch is. A batch that fails keeps what is loaded, toasts, and is
asked again on the next key press. A queue started from a page holds the rows loaded at that moment.

### Search
`screens/search.rs` (a sidebar page) has an on-screen keyboard (`widgets/keyboard.rs`) and the quick
answer: the service's five best hits plus "See all results". It searches 0.4 s after the last key, from
two characters on, and keeps **one search out at a time**: the backend runs commands one by one, so
queued stale searches would delay everything else, Play included. Text typed meanwhile is searched when
the answer arrives. `Evt::Search` carries its query, and an answer nobody waits for is dropped.

One call brings the mixed top hits and the first batch of every kind, so "See all results" opens
`screens/search_results.rs` (a stacked page, `Route::SearchResults`) with no request. Its tabs are Top
results, Profiles (artists only), Tracks, Albums and Playlists, empty ones hidden; there is no Videos tab
because the app cannot play them. Later batches use `paging::Paging` and `Cmd::SearchMore`, up to the
service's limit of 300 per kind.

A physical keyboard types only while `App::wants_text()`: `tidal-sdl` then sends `Key::Char`/`Key::Erase`
instead of the remote shortcuts. SDL text input is left off on the TV, so the system's keyboard never
opens over the app's own.

## 4. Rendering
* Logical canvas is 1920×1080; `Renderer::set_drawable_size` scales it
  (letterboxed). Rendering at 3840×2160 only changes the framebuffer and glyph
  raster size, not the layout: `make sim-4k` lets you measure the cost. Two things *do* adapt to it:
above 1.5× scale the glyph atlas doubles to 2048² (glyphs are rasterised per physical px, so 4K needs ~4×
the area), and covers are requested at their physical size (`Images::density` in `ui::cover`), with the
texture cache trimmed to 32 entries to keep the extra memory bounded.
* One shader, one dynamic VBO, one A8 atlas ⇒ draw calls only break at `Clip`.
  Check `--hud` for the count.
* Text: `fontdue` rasterises per (char, physical px) into the atlas; glyphs are
  pixel-snapped. No kerning/shaping yet (no RTL, no ligatures, no emoji).
* Known cheap-but-suboptimal spots (fix when profiling says so): `String`
  per text command, whole-atlas re-upload when dirty, `fit_text` recomputed per
  frame, 6 vertices per quad instead of indices/instancing.

## 5. Service seam
Protocol (M1, plus collections and artists): `Cmd::{Boot, StartLogin, StartLoginFallback,
CancelLogin, Logout, LoadHome, LoadLiked{offset}, LoadCollection, LoadCollectionTracks, LoadArtist, Search, SearchMore, LoadLyrics, LoadAccount,
SetLocale, SetQuality, Play}`, `Evt::{LoginRequired, PkceLogin, FallbackOffered, LoginCancelled,
LoginCode, LoggedIn{max_quality}, LoginFailed, Home, Liked, LikedFailed, Collection, CollectionFailed,
CollectionTracks, CollectionTracksFailed, Artist,
ArtistFailed, Search, SearchFailed, SearchMore, SearchMoreFailed, Account, Lyrics, Error}`.
`tidal-api::tidlers_backend` adapts the `tidlers` crate (async, own tokio runtime) to this protocol.

`services.rs` defines `Cmd` (UI → backend) and `Evt` (backend → UI). The UI
never blocks and never sees HTTP. The only backend is `tidal-api::tidlers_backend::run(BackendSide)`
with the same contract (sign-in, token refresh/storage, home, favourites, lyrics, playback URLs);
`tidal-sdl` always starts it and there is no mock or fallback backend. See `docs/tidlers-poc.md`
for findings and status.

Settings & language: the Settings page (`screens/settings.rs`, with the reusable `widgets/select.rs`) shows the
account (`Evt::Account`: name, e-mail, plan), an **audio quality** select (`tidal_core::quality::Quality`:
Low/High/Lossless/Max, Max = HiRes) and a language select fed by `tidal_core::i18n::LANGUAGES` (codes like
`pt-BR`). Up/Down move between the two fields; OK opens a list. Picking a language sends `Cmd::SetLocale`, picking
a quality `Cmd::SetQuality`; the backend stores both, applies them to the live client and every later one
(`new_client`), and persists them through `tidal_api::settings` (`tide-settings.json` on the desktop, DB8 on the
TV — `tidal-api/src/db8.rs` — kept across logout). `tidal-sdl` loads them at start and gives them to `App::with_locale` /
`App::with_quality`; `App::locale()` is the key for the app's own i18n texts. The quality is a *ceiling request*:
the backend caps it by the account's `highestSoundQuality` at play time, so the default `max` means "the best this
account can stream". `TIDAL_QUALITY` still overrides both, for debugging.

Player shortcut: `Key::Quality` (keyboard `Q`, the remote's green button, scancode 487) opens Settings with the
focus on the audio-quality field (`Action::OpenQuality`).

Audio: `tidal-player` (decode + PCM queue) with SDL output in `tidal-sdl`; see `docs/audio.md`. The player shows one
quality badge with the stream's own specs (`FLAC · 24-bit / 96 kHz`), coloured by tier (grey/low, cyan/high,
white/lossless, amber/max); the device format is only logged (`audio: device opened at ...`).

## 6. Roadmap
* **M1 Auth (done; signs in against the real service, and the saved session survives a restart on a real TV — DB8 or the packaged `.tide-state` folder)**: PKCE (HiRes) whose callback comes back through
  a small Worker relay — nothing is served from the TV, so any network works — and the device-code flow as
  fallback (CD), real QR, token persistence + refresh. See `docs/auth.md` and `docs/relay.md`.
* **M2 Data**: real Home/Liked; async image loading → textures (add an `Image`
  command + texture cache with LRU; replace `ui::art`).
* **M3 Player (first cut done, see docs/audio.md)**: new `tidal-player` crate/thread (HTTP range streamer + decoder
  + audio out). It owns the clock and sends `Evt::Position`; `PlayerScreen`
  stops simulating. Add `Cmd::Play/Pause/Seek`.
* **M4 TV (build + ipk done and installed on a TV, see docs/webos.md; performance and most keys still unmeasured)**: webOS NDK cross-build, SDL/GL context on the TV, key mapping, `.ipk`,
  fps/memory measurements on real hardware; `packaging/appinfo.json` declares `3840x2160`, and what that
  costs in fill rate still has to be measured on the TV.

## 7. Testing
* `cargo test --workspace`: navigation, text fitting, headless frame + route flow.
* Visual, without an account: `--screen=` draws one route and skips the boot, so the image is the empty
  layout (no content, no covers). `make shots` does it for Home on a headless Linux box (xvfb + Mesa llvmpipe).
  ```
  cargo run -p tidal-sdl -- --screen=home --keys=down,right,ok --screenshot=out.png
  ```
* Visual, signed in: `make shots-live` rebuilds the README images (`docs/home.png`, `artist.png`, `player.png`)
  with the saved session, in English and without sound. It leaves the saved session and settings untouched.
  `SHOT_ARTIST=<id>` picks another artist.
* `assets/theme.json` reloads live while the simulator runs.
