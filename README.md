# tidal-webos

A native (no Chromium) music client for LG webOS TVs: Rust + SDL2 + OpenGL ES 2.0, drawn
directly on the GPU. Sign-in, Home, Liked songs, a persistent player with lyrics, and a
Settings page for audio quality and language. Every screen talks to the real service through the
`tidlers` crate, the only backend (there is nothing to fall back to and no mock mode).

![home](docs/home.png)

## About this project

This is a **personal project**. I was inspired by the native Rust applications that have been
coming out lately and decided to try building one myself: a TIDAL client for the TV, without a
browser engine in the middle.

### Disclaimer

This repository is in a **preliminary stage of development** and is being built with the help of
AI tools. I am a professional software developer, but I have **no previous experience with Rust**,
and none with native/GPU application development either. Expect rough edges, changing structure and
code that a seasoned Rust developer would write differently.

Because of that, **constructive criticism, suggestions and pull requests are very welcome** — they
are the main reason this is public.

## Status: what works today

* **Sign-in** — PKCE authorization code through a small Worker relay (QR code on the TV, code
  pasted back from the phone), with the device-code flow as a CD-quality fallback, plus token
  refresh and a persisted session. See `docs/auth.md` and `docs/relay.md`.
* **Library** — Home shelves and Liked songs come from the real API. Cover art is downloaded and
  decoded on worker threads into a small GPU texture cache (LRU); see `docs/covers-and-quality.md`.
* **Collections** — album, playlist and mix cards on Home open a page with the collection header and
  its tracks (the first 100 at once, the rest in batches of 100 as the list is scrolled; the
  count shown is the service's total). Liked songs load the same way. A mix's header comes
  from its own page (the Home card's is kept if that call fails). Playing a track opens the
  player, and playback continues through the rest of the page; Back returns to the collection.
* **Artists** — artist cards open a page with the portrait, roles and follower count, **Play**
  (the popular tracks) and **Artist radio**, and tabs for Popular, Albums, EPs & Singles, Appears on
  and About (the biography, in paragraphs). A tab shows as soon as it has the focus; empty sections
  have no tab. The header collapses once the focus moves past the first row. Albums are collapsed
  to one entry per release (the service lists every edition). The player (Up to the artist line)
  and an album's header (**Go to artist**) open the artist too; one already open is returned to
  instead of opened again. Pages opened from content stack, so Back from an album returns to its
  artist, and the sidebar only leaves the page when another entry is chosen.
* **Player** — `tidal-player` streams the track over HTTP, decodes it with symphonia and feeds a
  PCM queue that `tidal-sdl` plays through SDL. Play/pause, seek, a quality badge with the stream's
  real specs (`FLAC · 24-bit / 96 kHz`) and lyrics. The lyrics are **plain text you scroll with
  Up/Down**: the player does parse LRC timestamps and follows the position when they are present,
  but the text the backend receives from the service carries none, so the synced mode does not
  engage in practice (`docs/tidlers-poc.md`). A mini bar keeps "now playing" visible on every
  screen. See `docs/audio.md`.
* **Settings** — account (name, e-mail, plan), audio quality (Low / High / Lossless / Max, capped by
  what the account can stream) and interface language. `Q` (the remote's green button) jumps
  straight to the quality field.
* **TV build** — NDK cross-build and `.ipk` packaging are automated in CI. See `docs/webos.md`.
* **Persistence on the TV** — the saved session, the language and the audio quality survive a
  restart. They live in
  DB8 (`luna://com.palm.db`) with the packaged `.tide-state` folder as the file fallback; the
  `store: …` line in `tide.log` says which one served the run.

## Roadmap

- [x] **Albums, playlists and mixes**: browse and open album pages, playlists and the mixes the
      service recommends. (A collection is a page, not a queue: playing one row does not continue
      through the list yet — see *Playback queue*.)
- [x] **UI/UX fixes and improvements**: first pass — black theme like the service's own client,
      labels and chips that no longer overlap (player hint, mini-bar quality chip, Home/Liked
      spacing) and consistent margins. Transitions and further focus polish stay open.
- [ ] **Synced lyrics**: make the lyrics scroll with the track. The LRC parser and the scrolling
      code exist, but the service delivers untimed text, so today the player shows a static list and
      asks you to scroll with Up/Down. Also polish that layout (the header line collides with the
      text — see *Known issues*).
- [ ] **Quality switch in the player**: change the audio quality without leaving the player
      (`Q` currently opens Settings on the quality field).
- [ ] **Playback queue**: continuous playback across a list is done (a collection keeps playing
      after each track); manual "add to queue" is still open.
- [ ] **i18n from the service's own files**: replace the hand-kept `i18n::LANGUAGES` list with the
      language JSON the service already ships.

## Known issues

These are reproduced on a real TV, so they are the current priority:

* **Overlapping elements**: the quality badge and the elapsed time collide in the mini bar, the
  quality badge overlaps other content in the player, and the lyrics area collides with the header
  text at the top of the player.
* **Back**: fixed and confirmed on a real TV. webOS keeps the remote's Back for itself unless a
  native SDL app claims it, and then opens its own "close the app?" popup on the first press. The TV
  build sets the `SDL_WEBOS_ACCESS_POLICY_KEYS_BACK` hint before `SDL_Init` (what the webOS Homebrew
  native fixtures do), so Back arrives as scancode 482 and the app handles it: it goes back a screen,
  and on the sidebar it opens the app's own "Fechar o aplicativo?" question — the platform's exit
  popup cannot be asked for by a native app (it is `webOS.platformBack()`, a web-app API). A
  platform close request (`SDL_QUIT`) is still treated as a Back press.
* **A freeze of some seconds right after Home loads: under investigation.** Nothing on the frame
  thread blocks by design (network, decode and storage all run off it), so the TV build now measures
  itself: the HUD shows `slow <phase> <ms>` — the worst of `input`, `update`, `draw`, `gl`, `swap`
  (the buffer swap, where a GLES driver does deferred texture/shader work and waits for the
  compositor) or `other` (wall time no phase accounts for) in the last second. Frames are timed by
  the wall clock, and any frame over 400 ms goes to the log as `frame: … ms (input …, update …,
  draw …, gl …, swap …, other …)`. The `perf:` line once a second adds up atlas uploads, glyphs
  and cover uploads over that second. Those lines, plus the phase the HUD names, say which side to
  fix.
* **Lyrics do not follow playback**: the player only auto-scrolls when the lines carry LRC
  timestamps, and the service sends none, so the screen shows "Lyrics are not time-synced ·
  Up/Down to scroll" and stays still until you scroll it yourself.

## Run the simulator

```
sudo apt install libsdl2-dev libgles2-mesa-dev   # Debian/Ubuntu (+ Rust >= 1.88 via rustup)
make sim            # boots: restored session goes to Home, otherwise sign-in; F3 = fps HUD
make check          # unit tests (core is GPU-free)
```

`TIDAL_CLIENT_ID`/`TIDAL_CLIENT_SECRET` in `.env` are optional: without them the client embedded
in `tidlers` is used (see `docs/auth.md`).

Keys: arrows = D-pad, Enter = OK, Esc/Backspace = Back, Space/P = play/pause, N/B = next/previous,
Q = audio quality, F3 = HUD. On the TV the red button toggles the HUD.
Edit `assets/theme.json` while the simulator runs: colours reload live.

## Screenshots

`--screen=` draws one route without the boot sequence, so a screenshot needs no account:

```
cargo run -p tidal-sdl -- --screen=home --screenshot=out.png
cargo run -p tidal-sdl -- --screen=home --keys=down,right,ok --screenshot=out.png
cargo run -p tidal-sdl -- --screen=collection --screenshot=out.png   # the empty collection layout
```

The image is the layout only — empty shelves instead of real content, and no cover art.
`make shots` does the same for Home on a headless Linux box (xvfb + Mesa llvmpipe).
`docs/home.png`, `docs/liked.png` and `docs/login.png` were captured this way; `docs/player.png` and
`docs/login_failed.png` are older, from a build that still had a mock backend, and show content that
no longer exists (they will be replaced once a signed-in capture is possible).

## Layout

See ARCHITECTURE.md. Short version: `tidal-core` (pure UI logic, testable) →
`DrawList` → `tidal-gfx` (GLES renderer); `tidal-api` (backend thread on `tidlers`);
`tidal-sdl` (window/input/loop; the only SDL-aware crate). The sidebar logo is uploaded by
`tidal-sdl` from `assets/logo` (wordmark when the rail is open, icon when it is collapsed).

## Docs

`docs/auth.md` (sign-in), `docs/relay.md` (the Worker), `docs/audio.md` (player and quality),
`docs/covers-and-quality.md`, `docs/tidlers-poc.md`, `docs/webos.md` (build, package, install).

## Not done / unverified (be honest with yourself)

* Everything TV-specific beyond a first install: key scancodes for every remote button, fps and
  memory on real hardware, and `packaging/appinfo.json` (copy the real fields from PlxNative's
  `ipkroot`/appinfo).
* The relay (`crates/tidal-relay`) builds and is unit-tested, but whether the service accepts its
  redirect still depends on the client id you use (see `docs/relay.md`).
* Protected streams are not played: tracks the service marks as encrypted fail with a message
  instead of being decrypted (see `docs/audio.md`).
* No search yet and no manual add-to-queue: Home, Liked, the album/playlist/mix pages and the
  artist pages are the whole library. The device-code (fallback) sign-in is untested against the OpenAPI v2 profile
  the About tab uses; the backend falls back to the v1 biography if it is refused.
* Font is Inter (SIL OFL, see `assets/fonts`), with DejaVu Sans kept as a fallback for the few
  symbols Inter lacks (the sidebar's gear). No shaping, kerning, RTL or emoji.

Check the service's terms before shipping anything built from this.
