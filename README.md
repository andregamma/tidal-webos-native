# tidal-webos

A native TIDAL client for LG webOS TVs, written in Rust. It draws straight on the GPU with
SDL2 and OpenGL ES 2.0, with no browser engine in the middle.

![Home screen](docs/home.png)

| Artist | Player |
|---|---|
| ![Artist page](docs/artist.png) | ![Player with lyrics](docs/player.png) |

> [!NOTE]
> This is an unofficial personal project, not affiliated with TIDAL or LG. It is at an early stage
> and built with the help of AI tools. I am a professional developer, but new to Rust and to
> native/GPU apps, so **feedback and pull requests are very welcome**.

## Features

- **Sign-in** with a QR code; the session is kept between restarts.
- **Home and Liked songs** from your own account.
- **Search** for artists, tracks, albums and playlists, with quick results as you type.
- **Album, playlist and mix pages**.
- **Artist pages** with popular tracks, releases, biography and artist radio.
- **Player** with seek, lyrics and the real stream quality (e.g. `FLAC · 24-bit / 96 kHz`).
- **Mini player** on every main screen.
- **Settings** for audio quality (up to Max, if your plan allows it) and language.

## Run on your computer

You need Rust 1.88 or newer and, on Debian/Ubuntu:

```bash
sudo apt install libsdl2-dev libgles2-mesa-dev
```

Then:

```bash
make sim      # run the app; the keyboard acts as the remote
make check    # run tests and lints
```

No credentials are needed. To use your own TIDAL client, see [Authentication](docs/auth.md).

### Controls

| Key | Action |
|---|---|
| Arrows | Move; in the player, Left/Right seek 10 s |
| Enter | OK |
| Esc / Backspace | Back |
| Space / P | Play or pause |
| B | Restart the track (in the player) |
| Q (green button on the remote) | Audio quality |
| F3 (red button on the remote) | Show or hide the performance overlay |

On the Search page the keyboard types text instead: the letter keys, Space and Backspace edit the
search, Enter goes to the results and Esc is Back.

## Install on a TV

### 1. Get the `.ipk`

Download `tidal-webos.ipk` from the
[latest release](https://github.com/andregamma/tidal-webos-native/releases/latest), or
[build it yourself](docs/webos.md#get-an-ipk).

### 2. Turn on Developer Mode

1. Create an [LG developer account](https://webostv.developer.lge.com/).
2. On the TV, install **Developer Mode** from the LG Content Store and sign in.
3. Turn on **Dev Mode Status**. The TV restarts.
4. Open the app again and turn on **Key Server**.

Developer Mode expires. Renew it in the same app, or the TV removes what you installed.

### 3. Install the app

**With webOS Dev Manager** (graphical, recommended)

1. Install [webOS Dev Manager](https://github.com/webosbrew/dev-manager-desktop/releases/latest)
   on a computer in the same network as the TV.
2. Add the TV: choose **Use Developer Mode**, then enter the TV's IP address and the passphrase
   shown in the Developer Mode app.
3. Open **Apps**, click **Install** and choose `tidal-webos.ipk`.
4. Open the app from the TV's launcher.

**With the command line**

```bash
npm i -g @webos-tools/cli
ares-setup-device --add tv -i "host=<TV IP>" -i "port=9922" -i "username=prisoner"
ares-novacom --device tv --getkey      # asks for the passphrase
ares-install --device tv tidal-webos.ipk
ares-launch --device tv dev.tidalwebos.app
```

Something went wrong? See [Building and running on the TV](docs/webos.md).

## Status

The app runs on a real TV (LG C4). Performance and most remote buttons are not measured there yet.

**Known issues**

- The TV app can freeze for a few seconds right after Home loads (under investigation).
- Encrypted tracks do not play; the app shows a message instead.
- Emoji and some scripts, such as Japanese, show as empty boxes.

**Planned**

- [ ] Videos (including their search tab)
- [ ] Add to queue, and next/previous track
- [ ] Change the quality without leaving the player
- [ ] Translations from the service's own language files

## Documentation

| Document | About |
|---|---|
| [Architecture](ARCHITECTURE.md) | Crates, rendering, navigation, testing and screenshots |
| [Authentication](docs/auth.md) | Sign-in, credentials and stored data |
| [Relay](docs/relay.md) | The small Worker used by the QR code sign-in |
| [Audio](docs/audio.md) | Playback, quality and limits |
| [Covers and quality](docs/covers-and-quality.md) | Cover images and the quality badge |
| [TIDAL backend](docs/tidlers-poc.md) | How the app uses the `tidlers` crate |
| [webOS](docs/webos.md) | Build, install, logs and troubleshooting |

## License

No license has been chosen yet. The bundled fonts keep [their own](assets/fonts). Check TIDAL's
terms of service before you distribute anything built from this project.
