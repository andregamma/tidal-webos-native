# Building and running on the TV (M4)

Target tested here: LG C4 (webOS 24/26 firmware line). The app has since been built, installed and run on a
real TV. That run showed the session and the settings never coming back after a restart; the cause was where
they were kept (see "Session and settings on the TV" below). With DB8 plus the packaged `.tide-state` folder
both now survive a restart — confirmed on a real TV installed through webOS Dev Manager in Developer Mode,
where the `store: …` line of `tide.log` says which of the two stores served the run. Back is fixed and
confirmed on a real TV: the build claims the key with the `SDL_WEBOS_ACCESS_POLICY_KEYS_BACK` hint before
`SDL_Init` (without it webOS keeps Back for itself and opens its own exit popup on the first press), treats a
platform close request (`SDL_QUIT`) as a Back press, and asks before it closes (the app's own confirmation on
the sidebar — the platform's popup is a web-app API, `webOS.platformBack()`). Everything else below is still
unverified on hardware.
What *was* verified in the build sandbox: SDL-webOS cross-compiles with the NDK, and the Rust app
cross-compiles and links for `armv7-unknown-linux-gnueabi` (see "Build status").

## How the build works
* **NDK**: the x86_64 Linux buildroot SDK from `openlgtv/buildroot-nc4` (tag `webos-b17b4cc`; GCC 12.2,
  glibc 2.12 sysroot, default `-mcpu=cortex-a9 -mfloat-abi=softfp`). `ci/setup-ndk.sh` downloads and relocates it.
* **SDL**: built from `webosbrew/SDL-webOS` (SDL 2.30.12 + webOS Wayland driver + remote-key scancodes) with
  `SDL_WEBOS_BROKEN_ABI=OFF` and **bundled inside the .ipk** (`lib/libSDL2-2.0.so.0`, found through RPATH `$ORIGIN/lib`).
  Reason: some LG firmwares ship an SDL whose event structs differ from upstream (`inputSource` field); bundling
  our own removes that ABI question for the `sdl2` crate. Audio drivers inside: pulseaudio, alsa (loaded at runtime).
* **Rust**: target `armv7-unknown-linux-gnueabi`, linker = NDK gcc. The NDK's glibc 2.12 lacks `getauxval`
  (needed by std and `ring`): `ci/shims/getauxval.c` provides a weak fallback.
* **Package**: `packaging/mkipk.py` writes the `.ipk` (ar of `debian-binary`, `control.tar.gz`, `data.tar.gz`;
  `usr/palm/applications/<id>/` + `usr/palm/packages/<id>/packageinfo.json`). `packaging/appinfo.json`
  holds the app id (`dev.tidalwebos.app`; change it) and metadata.

## Get an .ipk
**Release** (simplest): download `tidal-webos.ipk` from the
[latest release](https://github.com/andregamma/tidal-webos-native/releases/latest).
**GitHub Actions** (a test build without a release; needs write access to the repo): *Actions -> webOS build ->
Run workflow*, then download the `tidal-webos-ipk` artifact. Pushes to `main` do not build; only `v*` tags do. It contains the real Tidal backend (`tidlers`); the TLS/C
dependencies (`aws-lc`) are the risky part of the cross-build.
**Locally** (Linux x86_64 or arm64 with cmake, ninja, python3, Rust + the `armv7-unknown-linux-gnueabi` target):
```
ci/setup-ndk.sh                       # once
ci/webos-build.sh                     # -> dist/tidal-webos.ipk
# without rustup's prebuilt std: BUILD_STD=1 (nightly features via RUSTC_BOOTSTRAP, needs rust-src)
```

## Publish a release
1. Set `version` in `packaging/appinfo.json` and get it into `main`.
2. Tag that commit with the same version and push the tag:
   ```
   git tag v0.4.0
   git push origin v0.4.0
   ```
The *webOS build* workflow then builds the `.ipk` and publishes it as a GitHub release with generated notes.
It fails early when the tag and `appinfo.json` disagree.

## Install (LG Developer Mode)
1. TV: install *Developer Mode* from the LG Content Store, sign in with a LG developer account, turn
   *Dev Mode Status* and *Key Server* on. The session expires periodically; renew it or LG removes the app.
2. PC: `npm i -g @webos-tools/cli`, then
   ```
   ares-setup-device --add tv -i "host=<TV IP>" -i "port=9922" -i "username=prisoner"
   ares-novacom --device tv --getkey        # passphrase shown in the Developer Mode app
   ares-install --device tv dist/tidal-webos.ipk
   ares-launch  --device tv dev.tidalwebos.app
   ```
   Or, in a GUI, with [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop): add the TV with
   *Use Developer Mode* (IP address + the passphrase from the Developer Mode app), then *Apps -> Install* and
   choose the `.ipk`. If the TV cannot be added, check that *Key Server* is on (it turns off when the TV
   restarts) and that both are on the same network.

## First run on the TV: what to look at
* The app starts with the **HUD on** (fps, draw calls, `key <scancode>`); the **red button** toggles it.
  Press every remote key and tell me which scancode shows up for OK, arrows and Back.
  Known from SDL-webOS: Back = 482, Home = 384, Exit = 505, Red = 486; Play/Stop/Prev/Next arrive as the
  standard audio keys; Rew/FF = 285/286.
* **Log**: `/media/developer/tidal-webos/tide.log` (the previous run is `tide.log.old`; falls back to `<app dir>/tide-data`, see `docs/auth.md`). Fetch with
  `ares-pull --device tv /media/developer/tidal-webos/tide.log .`; a run that cannot write the data dir puts it
  in `/tmp/dev.tidalwebos.app/tide.log` instead. It records which store served the run (`store: …`), the SDL
  video/audio driver chosen, panics and errors. On the TV the same lines are **also** written to
  `/tmp/dev.tidalwebos.app/tide.log` — the data dir lives inside the app folder, which Developer Mode cannot
  pull from, so that copy is the one to fetch: `ares-pull --device tv /tmp/dev.tidalwebos.app/tide.log .`.
  Frames are timed by the wall clock, buffer swap included. A frame over 400 ms is logged there as
  `frame: … ms (input …, update …, draw …, gl …, swap …, other …; …)`, which is where to look when the
  app stops answering for a while: `swap` is the time spent in `SDL_GL_SwapWindow` (where a GLES driver
  does deferred texture/shader work and waits for the compositor), `other` is wall time no phase
  accounts for. Once a second there is also a `perf: N fps, worst frame … ms (<phase> … ms); max N
  draws, N covers drawn; atlas N uploads/N KiB, N glyphs; N covers uploaded/N KiB` line: the worst
  frame of that second, its slowest phase, and what the second did in total (atlas and cover uploads
  are summed over the second, draws and covers drawn are the busiest frame's). A second with a low fps
  and no slow phase means the time went outside the frame loop's phases.
* **Credentials**: nothing to configure; sign-in uses the `tidlers` library's defaults (`docs/auth.md`).
* The backend is always `tidlers`; there is no backend switch.

## Session and settings on the TV (DB8)
A packaged app has no directory it can keep a file in: the app folder is replaced when a new `.ipk` is
installed over it (and comes back unwritable on webOS 3), `/tmp` is a tmpfs and `$HOME` does not survive a
reboot. That is why `tidlers-session.json` and `tide-settings.json` were never there on the next launch.
webOS's own answer for an app's small persistent state is **DB8**, the JSON database on the Luna bus, so the
TV build keeps both there:

* the Cargo feature `webos` (turned on by `ci/webos-build.sh`) builds `crates/tidal-api/src/db8.rs`;
* kind `dev.tidalwebos.app:1`, `owner` = the app id, `private: true` (removed when the app is uninstalled),
  with the objects `session` and `settings`, each holding the same JSON the desktop writes to its files;
* `packaging/appinfo.json` declares `requiredPermissions` and `requiredACG` = `["database.operation"]` —
  ACG is enforced from webOS 26 (`requiredACG`) and mandatory in 27, and without it DB8 answers
  `-3963 db: permission denied`;
* the bus is used through `libluna-service2` + `libglib-2.0`, opened with `dlopen` at run time, so the binary
  keeps no `DT_NEEDED` on a firmware library and still starts if one is missing;
* the file fallback is the folder the package carries: `packaging/mkipk.py` installs `<app>/.tide-state`
  with mode 1777 — the one place a jailed app may write — and its files stay across an install over the
  app. `tidal-sdl` probes each candidate with a real file write and points `TIDE_DATA_DIR` at the first
  that works (`.tide-state`, `/media/developer/tidal-webos`, `<app dir>/tide-data`, `$HOME/tide-data`);
* the log follows the data dir and falls back to `/tmp/dev.tidalwebos.app/tide.log`, so a run that cannot
  keep anything still says what it tried: `log: writing …`, then
  `store: files in … and db8: available` or `db8: unavailable: <reason>` (a missing library or a missing
  symbol). `ares-pull --device tv /tmp/dev.tidalwebos.app/tide.log .` gets it.

From a Developer Mode shell (impersonating the app, as DB8 checks the owner):
```
luna-send -n 1 -a dev.tidalwebos.app luna://com.palm.db/get '{"ids":["session"]}'
```
The app logs what it found and why a write failed (`session saved to DB8`, `session found in DB8`,
`db8 put: …`). DB8 is not a secret store: whoever can read the app's kind can read the refresh token — the
same exposure as the 0600 file on the desktop.

## Things most likely to go wrong (in order)
1. **Black screen / immediate exit**: the log shows why (SDL video init, GLES context, missing lib). GLES 2.0 is requested.
2. **Keys**: OK/arrows should work as standard keys. Back needs two things: the
   `SDL_WEBOS_ACCESS_POLICY_KEYS_BACK` hint set before `SDL_Init` — otherwise the TV keeps the key for
   itself and opens its own exit popup on the first press, whatever screen is open — and the raw watch
   in `remote.rs` for scancode 482. A platform close request (`SDL_QUIT`) is still treated as a Back
   press on the TV build (desktop: it exits), logged as `platform close request: treated as Back`.
   On the sidebar, Back opens the app's own "Fechar o aplicativo?" question; Back there cancels it.
   The HUD also shows `slow <phase> <ms>`: the slowest phase (`input`, `update`, `draw`, `gl`, `swap`,
   `other`) of the worst frame of the last second.
3. **Search keyboard**: the app draws its own and has only been used on the desktop. The TV's system keyboard is not used.
4. **No sound**: look for `audio: using driver ...` in the log; set `SDL_AUDIODRIVER` if SDL picked the wrong one.
5. **Out of memory** on long lossless tracks (the stream is held in RAM; `requiredMemory` in appinfo is a guess).
6. **`tidlers` / TLS**: `aws-lc` or glibc-2.12 symbol problems (more shims like `getauxval` may be needed),
   or runtime TLS/certificate paths on the TV.

## Build status (verified in the build sandbox, x86_64 Linux, Rust 1.91 + `-Z build-std`)
| | Result |
|---|---|
| SDL-webOS (NDK, `WEBOS=ON`, `BROKEN_ABI=OFF`) | builds; 1.3 MB stripped; audio drivers alsa + pulseaudio, video wayland |
| `tidal-webos` (reqwest + rustls + aws-lc) for `armv7-unknown-linux-gnueabi` | links; needs only glibc symbols up to 2.12; 10 MB (4.3 MB ipk) |
| `.ipk` packaging | produced; structure checked with `ar`/`tar` only |
| Running on a TV | runs; session/settings persist and Back-in-player goes back a screen (both confirmed on a real TV, Developer Mode + webOS Dev Manager) |

Needed fixes found along the way: `getauxval` shim (glibc 2.12), and the shim must be `-fPIC` (the binary is PIE).
GitHub Actions uses rustup's prebuilt std instead of `-Z build-std`; that path was not exercised here.
