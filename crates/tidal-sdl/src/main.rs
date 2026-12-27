//! Desktop simulator / platform layer.
//!
//! This is the *only* crate that knows about SDL2. The TV build replaces the
//! window/GL-context/input parts of this file; `tidal-core` and `tidal-gfx`
//! stay untouched. Keyboard emulates the remote:
//!   arrows = D-pad, Enter = OK, Esc/Backspace = Back, Space/P = Play/Pause,
//!   N/B = Next/Prev, Q = audio quality (green on the remote), F3 = fps HUD.
//! On the Search page the keyboard types instead; arrows, Enter and Esc stay the remote.

use std::{
    env,
    fs::{self, File},
    io::BufWriter,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant, SystemTime},
};

use sdl2::{
    event::{Event, WindowEvent},
    keyboard::Keycode,
    video::{GLProfile, SwapInterval},
};
use tidal_core::{
    app::{App, Start},
    draw::DrawList,
    input::Key,
    screens::sidebar::{LOGO_ICON_KEY, LOGO_WIDE_KEY},
    theme::Theme,
    H, W,
};
use tidal_gfx::Renderer;
use tidal_core::services::{channels, PlayerCmd, StreamSource, StreamSpec};

mod audio;
mod log;
mod remote;

/// Embedded so the TV package does not depend on a runtime asset path.
static FONT: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");
/// Symbol fallback: Inter has no glyph for the sidebar's gear (`⚙`). Only those chars use it.
static FONT_FALLBACK: &[u8] = include_bytes!("../../../assets/fonts/DejaVuSans.ttf");
/// Sidebar brand assets: white wordmark (rail open) and white icon (rail collapsed).
static LOGO_WIDE: &[u8] = include_bytes!("../../../assets/logo/tidal-wide-white-rgb.png");
static LOGO_ICON: &[u8] = include_bytes!("../../../assets/logo/icon-white-rgb.png");

/// Hand a PNG to the GPU under a fixed texture key; on failure the sidebar keeps its text fallback.
fn upload_logo(renderer: &mut Renderer, key: u64, png_bytes: &[u8], name: &str) {
    match rgba_png(png_bytes) {
        Ok((px, w, h)) => renderer.upload_rgba_image(key, &px, w, h),
        Err(e) => logf!("logo {name}: {e} (sidebar falls back to text)"),
    }
}

/// Decode an 8-bit PNG into tightly packed RGBA8. The logos are flat white masks, so colour
/// management is deliberately skipped.
fn rgba_png(bytes: &[u8]) -> Result<(Vec<u8>, u32, u32), String> {
    let mut reader = png::Decoder::new(bytes).read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width, info.height);
    if info.bit_depth != png::BitDepth::Eight || w == 0 || h == 0 {
        return Err(format!("unsupported PNG ({:?}, {:?})", info.color_type, info.bit_depth));
    }
    let need = (w as usize) * (h as usize) * info.color_type.samples();
    let px = buf.get(..need).ok_or_else(|| "truncated PNG".to_string())?;
    let rgba = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).filter(|p| p.len() == 3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px.chunks(2).filter(|p| p.len() == 2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        png::ColorType::Indexed => return Err("indexed PNG".to_string()),
    };
    Ok((rgba, w, h))
}

/// What the renderer did over one second, for the `perf:` log line. The renderer resets its own
/// counters every frame, so the frame loop adds them up here.
#[derive(Default)]
struct SecondStats {
    max_draws: u32,
    max_covers: u32,
    atlas_uploads: u32,
    atlas_kib: usize,
    glyphs: u32,
    cover_uploads: u32,
    cover_kib: usize,
}

impl SecondStats {
    fn add_frame(&mut self, r: &Renderer) {
        self.max_draws = self.max_draws.max(r.draw_calls);
        self.max_covers = self.max_covers.max(r.images_drawn);
        self.atlas_uploads += r.atlas_uploads;
        self.atlas_kib += r.atlas_kib;
        self.glyphs += r.glyphs;
    }
}

struct Opts {
    start: Start,
    size: Option<(u32, u32)>,
    screenshot: Option<PathBuf>,
    frames: Option<u32>,
    keys: Vec<Key>,
    theme: PathBuf,
    hud: bool,    vsync: bool,

    /// Debug: open this artist once signed in.
    artist: Option<u64>,
    /// Debug: play this URL directly, without any service (e.g. a local FLAC over http).
    play_url: Option<String>,
    mime: String,
    duration: f32,
}

fn parse_args() -> Opts {
    let mut o = Opts {
        start: Start::Login,
        size: None,
        screenshot: None,
        frames: None,
        keys: vec![],
        theme: PathBuf::from("assets/theme.json"),
        hud: false,
        vsync: true,
        artist: None,
        play_url: None,
        mime: String::new(),
        duration: 600.0,
    };
    for a in env::args().skip(1) {
        let (k, v) = a.split_once('=').unwrap_or((a.as_str(), ""));
        match k {
            "--screen" => {
                o.start = match v {
                    "home" => Start::Home,
                    "search" => Start::Search,
                    "liked" => Start::Liked,
                    "settings" => Start::Settings,
                    "collection" => Start::Collection,
                    "artist" => Start::Artist,
                    _ => Start::Login,
                }
            }
            "--size" => {
                if let Some((w, h)) = v.split_once('x') {
                    o.size = w.parse().ok().zip(h.parse().ok());
                }
            }
            "--screenshot" => o.screenshot = Some(PathBuf::from(v)),
            "--frames" => o.frames = v.parse().ok(),
            "--keys" => o.keys = v.split(',').filter_map(Key::parse).collect(),
            "--theme" => o.theme = PathBuf::from(v),
            "--hud" => o.hud = true,
            "--no-vsync" => o.vsync = false,
            "--artist" => o.artist = v.parse().ok(),
            "--play-url" => o.play_url = Some(v.to_string()),
            "--mime" => o.mime = v.to_string(),
            "--duration" => o.duration = v.parse().unwrap_or(600.0),
            "--help" | "-h" => {
                println!(
                    "tidal-webos [--screen=login|home|search|liked|settings|collection|artist] [--artist=ID] [--size=WxH] [--play-url=URL --mime=audio/flac] [--theme=path] [--hud] [--no-vsync]\n        \
                     [--screenshot=out.png [--frames=N] [--keys=down,right,ok,...]]"
                );
                std::process::exit(0);
            }
            _ => eprintln!("ignoring unknown argument {a}"),
        }
    }
    o
}

/// Single place that maps hardware keys to remote-control keys.
/// TODO(TV): verify what the webOS SDL build reports for the remote's buttons.
fn map_key(k: Keycode) -> Option<Key> {
    Some(match k {
        Keycode::Up => Key::Up,
        Keycode::Down => Key::Down,
        Keycode::Left => Key::Left,
        Keycode::Right => Key::Right,
        Keycode::Return | Keycode::KpEnter => Key::Ok,
        Keycode::Escape | Keycode::Backspace => Key::Back,
        Keycode::Space | Keycode::P => Key::PlayPause,
        Keycode::N | Keycode::AudioNext => Key::Next,
        Keycode::B | Keycode::AudioPrev => Key::Prev,
        Keycode::Q => Key::Quality,
        // Remote media buttons (webOS maps Play/Stop/Rew/FF to these).
        Keycode::AudioPlay => Key::PlayPause,
        Keycode::AudioStop => Key::Back,
        _ => return None,
    })
}

/// Keys that keep their remote meaning while the keyboard types (the Search page). The others
/// arrive as text (`Event::TextInput`).
fn map_typing_key(k: Keycode) -> Option<Key> {
    match k {
        Keycode::Backspace => Some(Key::Erase),
        Keycode::Space | Keycode::P | Keycode::N | Keycode::B | Keycode::Q => None,
        _ => map_key(k),
    }
}

fn mtime(p: &Path) -> Option<SystemTime> {
    fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn save_png(path: &Path, rgba: &[u8], w: u32, h: u32) -> Result<(), Box<dyn std::error::Error>> {
    let mut enc = png::Encoder::new(BufWriter::new(File::create(path)?), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    Ok(())
}

/// True when `dir` exists (or can be created) and a file can be written in it.
fn writable_dir(dir: &Path) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(".write-test");
    let ok = std::fs::write(&probe, b"ok").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let opts = parse_args();

    // Where state may be written. Off the TV the XDG-style default is kept so existing files keep
    // working. On the TV a packaged app cannot write its own directory at all, so the first candidate
    // is the folder the package itself carries: `packaging/mkipk.py` installs `.tide-state` with mode
    // 1777, which is what lets the jailed app write there, and it keeps its files through an update.
    // Each candidate is probed with a real file write, not just a `mkdir`.
    let on_tv = cfg!(target_arch = "arm");
    if on_tv && std::env::var_os("TIDE_DATA_DIR").is_none() {
        let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let mut candidates = Vec::new();
        if let Some(dir) = &exe_dir {
            candidates.push(dir.join(".tide-state"));
        }
        candidates.push(std::path::PathBuf::from("/media/developer/tidal-webos"));
        if let Some(dir) = &exe_dir {
            candidates.push(dir.join("tide-data"));
        }
        candidates.push(std::path::Path::new(&std::env::var_os("HOME").unwrap_or_default()).join("tide-data"));
        if let Some(dir) = candidates.iter().find(|d| writable_dir(d)) {
            std::env::set_var("TIDE_DATA_DIR", dir);
        }
    }
    let log_dir = tidal_api::paths::data_dir();
    // A run that cannot keep its state still has to explain itself: `/tmp` is always writable on the
    // TV (tmpfs, so it survives until the next boot, which is enough to pull the log).
    let tmp_log_dir = env::temp_dir().join(tidal_api::db8::APP_ID);
    log::init(&[log_dir.clone(), tmp_log_dir]);
    tidal_api::diag::set_sink(log::line);
    logf!("tidal-webos {} starting (tv build: {on_tv}, data dir: {})", env!("CARGO_PKG_VERSION"), log_dir.display());
    // Whether the file store can actually be written is the other half of the answer to "why is my
    // session gone": this line says it instead of leaving it to be guessed.
    logf!(
        "store: files in {} (writable: {}), db8: {}",
        log_dir.display(),
        writable_dir(&log_dir),
        tidal_api::db8::status()
    );
    // Saved app settings (language). The backend reads the same file on its own thread; the core does
    // no I/O, so it is handed the value here.
    let saved = tidal_api::settings::Settings::load();
    let saved_quality = tidal_core::quality::Quality::parse(&saved.audio_quality).unwrap_or_default();
    logf!("language: {}, audio quality: {}", saved.locale, saved_quality.label());
    let shot = opts.screenshot.is_some();
    // On the TV the window is the design canvas itself: webOS draws app graphics at 1080p and the
    // display engine scales that plane to the panel, 4K included, so the platform is the upscaler.
    // The desktop keeps 720p (a resizable window there, not a screen) unless `--size` says otherwise.
    let (win_w, win_h) = opts.size.unwrap_or(if shot || on_tv { (1920, 1080) } else { (1280, 720) });

    // webOS keeps the remote's Back key for itself unless the app asks for it, and then the TV shows
    // its own "close the app?" popup on the first Back press, on whatever screen is open — that popup
    // is the platform's, so no amount of in-app Back handling can prevent it. Claiming the key makes
    // it arrive as scancode 482 (see `remote.rs`) and the app decides what Back does. Both hints are
    // plain strings that a firmware without them simply ignores. Order matters: before `SDL_Init`.
    if cfg!(feature = "webos") {
        let claimed = sdl2::hint::set("SDL_WEBOS_ACCESS_POLICY_KEYS_BACK", "true");
        logf!("webos: claimed the remote's Back key (hint accepted: {claimed})");
    }
    let sdl = sdl2::init()?;
    let video = sdl.video()?;
    remote::install();
    logf!("video driver: {}", video.current_video_driver());
    {
        // GLES 2.0 is the lowest common denominator across LG TV generations.
        let a = video.gl_attr();
        a.set_context_profile(GLProfile::GLES);
        a.set_context_version(2, 0);
        a.set_double_buffer(true);
    }
    let window = video.window("tidal-webos", win_w, win_h).opengl().position_centered().resizable().build()?;
    let _ctx = window.gl_create_context()?;
    window.gl_make_current(&_ctx)?;
    let _ = video.gl_set_swap_interval(if opts.vsync && !shot { SwapInterval::VSync } else { SwapInterval::Immediate });

    let gl = unsafe { glow::Context::from_loader_function(|s| video.gl_get_proc_address(s) as *const _) };
    let mut renderer = Renderer::new(gl, FONT, FONT_FALLBACK, (W, H))?;
    upload_logo(&mut renderer, LOGO_WIDE_KEY, LOGO_WIDE, "wordmark");
    upload_logo(&mut renderer, LOGO_ICON_KEY, LOGO_ICON, "icon");
    let (pw, ph) = window.drawable_size();
    renderer.set_drawable_size(pw, ph);
    // What the platform gave us, for the record: at 1920x1080 the UI is drawn at its design size and
    // the TV scales it; a larger drawable means the TV handed over a bigger plane and glyphs follow it.
    logf!("renderer: {pw}x{ph} drawable, scale {:.2}, atlas {}", renderer.scale(), renderer.atlas_size());

    let theme = Theme::load(&opts.theme).unwrap_or_else(|e| {
        logf!("theme {}: {e} (using defaults)", opts.theme.display());
        Theme::default()
    });
    let mut theme_stamp = mtime(&opts.theme);

    let ch = channels();
    let player_tx = ch.app.player.clone();
    let port = tidal_player::PcmPort::new();
    tidal_player::spawn(ch.player, port.clone());
    let mut audio = audio::AudioOut::new(&sdl, port);
    tidal_api::spawn(ch.backend);
    if let Some(url) = &opts.play_url {
        let _ = player_tx.send(PlayerCmd::Load(StreamSpec {
            track_id: 0,
            mime: opts.mime.clone(),
            duration: opts.duration,
            source: StreamSource::Single(url.clone()),
            tier: None,
        }));
    }
    let mut app = App::new(ch.app, theme, opts.start)
        .with_locale(&saved.locale)
        .with_quality(saved_quality);
    if let Some(id) = opts.artist {
        app = app.with_artist_on_start(id);
    }
    let mut list = DrawList::new();
    let loader = tidal_img::Loader::new(2);
    let mut events = sdl.event_pump()?;
    // SDL turns text input on by itself where there is a physical keyboard. On the TV it stays off
    // (it would open the system's keyboard over the app's own), so there keys are always the remote.
    let text_input = video.text_input();

    // On the TV the HUD (fps + last key code) starts on; the red button toggles it.
    let mut hud = opts.hud || on_tv;
    let (mut last, mut fps_t, mut fps_n, mut fps) = (Instant::now(), Instant::now(), 0u32, 0.0f32);
    // Worst frame of the last second, `(phase, phase ms, frame ms)`: what "the app froze" has to be
    // measured to be diagnosed, and on the TV the HUD is the only readout that needs no log. The
    // frame time is wall clock (swap included), so a stall no phase accounts for still shows up.
    let mut worst = ("input", 0.0f32, 0.0f32);
    let mut second = SecondStats::default();
    let mut frame = 0u32;
    let mut theme_poll = 0.0f32;
    let key_start = 40u32; // frames to wait for the first responses before scripted keys
    let total_frames = opts.frames.unwrap_or(key_start + opts.keys.len() as u32 * 10 + 70);

    'main: loop {
        let t_input = Instant::now();
        let mut keys: Vec<Key> = Vec::new();
        let typing = app.wants_text() && text_input.is_active();
        for e in events.poll_iter() {
            match e {
                // webOS has no window to close: the remote's Back (the platform's close
                // request) arrives as SDL_QUIT. Quitting here skipped the screen's own Back
                // handling — in the player it closed the app instead of returning to the page
                // underneath. On the TV it is a Back press; the app still exits once Back runs
                // out of screens (player → page → sidebar → quit).
                Event::Quit { .. } => {
                    if cfg!(feature = "webos") {
                        logf!("platform close request: treated as Back");
                        keys.push(Key::Back);
                    } else {
                        break 'main;
                    }
                }
                Event::Window { win_event: WindowEvent::SizeChanged(..), .. } => {
                    let (w, h) = window.drawable_size();
                    renderer.set_drawable_size(w, h);
                }
                Event::KeyDown { keycode: Some(Keycode::F3), repeat: false, .. } => hud = !hud,
                Event::KeyDown { keycode: Some(k), repeat, .. } => {
                    if let Some(key) = if typing { map_typing_key(k) } else { map_key(k) } {
                        // Auto-repeat helps scrolling but is harmful for Back/OK/Play.
                        let repeatable = matches!(key, Key::Up | Key::Down | Key::Left | Key::Right | Key::Erase);
                        if !repeat || repeatable {
                            keys.push(key);
                        }
                    }
                }
                Event::TextInput { text, .. } if typing => {
                    keys.extend(text.chars().filter(|c| !c.is_control()).map(Key::Char));
                }
                _ => {}
            }
        }

        keys.extend(remote::drain());
        if keys.contains(&Key::Back) {
            logf!("input: {keys:?}");
        }
        if remote::take_hud_toggles() % 2 == 1 {
            hud = !hud;
        }
        let ms_input = t_input.elapsed().as_secs_f32() * 1000.0;
        let t_update = Instant::now();

        let now = Instant::now();
        let dt = if shot { 1.0 / 60.0 } else { (now - last).as_secs_f32().min(0.05) };
        last = now;

        if shot && frame >= key_start && (frame - key_start) % 10 == 0 {
            if let Some(k) = opts.keys.get(((frame - key_start) / 10) as usize) {
                keys.push(*k);
            }
        }

        // Live theme reload. Not on the TV: the theme is baked into the package and nobody edits it
        // there, so the stat every half second only put a file operation on the frame thread.
        theme_poll += dt;
        if !on_tv && theme_poll > 0.5 {
            theme_poll = 0.0;
            let stamp = mtime(&opts.theme);
            if stamp != theme_stamp {
                theme_stamp = stamp;
                match Theme::load(&opts.theme) {
                    Ok(t) => {
                        app.theme = t;
                        logf!("theme reloaded");
                    }
                    Err(e) => logf!("theme error: {e}"),
                }
            }
        }

        // Hand decoded covers to the GPU (a couple per frame keeps frames smooth).
        for _ in 0..2 {
            match loader.poll() {
                Some(tidal_img::Loaded::Ok { key, w, h, rgb, source }) => {
                    // Only when the image arrived larger than the card: that is the case worth seeing
                    // in the log, because the excess pixels were the ones the GPU had to hold.
                    if source != (w, h) {
                        logf!("image {key:#x}: {}x{} decoded, stored {w}x{h}", source.0, source.1);
                    }
                    second.cover_uploads += 1;
                    second.cover_kib += rgb.len().div_ceil(1024);
                    renderer.upload_image(key, &rgb, w, h)
                }
                Some(tidal_img::Loaded::Failed { key, why }) => {
                    logf!("image {key:#x} failed: {why}");
                    renderer.mark_failed(key);
                }
                None => break,
            }
        }

        audio.poll();
        app.update(dt, &keys);
        if app.should_quit() && !shot {
            logf!("quit requested by the app (Back on the root screen)");
            break;
        }
        let ms_update = t_update.elapsed().as_secs_f32() * 1000.0;
        let t_draw = Instant::now();

        list.clear();
        app.view(&mut list, &renderer, &renderer);
        for (key, url, px) in list.requests.drain(..) {
            if renderer.mark_pending(key) {
                loader.request(key, url, px);
            }
        }
        if hud {
            let t = &app.theme;
            let sc = remote::LAST_SCANCODE.load(std::sync::atomic::Ordering::Relaxed);
            list.text(
                W - 780.0,
                16.0,
                22.0,
                t.accent,
                &format!(
                    "{fps:.0} fps  {} calls  key {sc}  slow {} {:.0}ms",
                    renderer.draw_calls, worst.0, worst.1
                ),
            );
        }
        let ms_draw = t_draw.elapsed().as_secs_f32() * 1000.0;
        let t_gl = Instant::now();
        renderer.render(&list, app.theme.bg);
        let ms_gl = t_gl.elapsed().as_secs_f32() * 1000.0;
        second.add_frame(&renderer);

        frame += 1;
        let mut ms_sleep = 0.0;
        if shot {
            if frame >= total_frames {
                let (px, w, h) = renderer.read_rgba();
                let path = opts.screenshot.as_ref().unwrap();
                save_png(path, &px, w, h)?;
                println!("saved {} ({}x{}, {} draw calls)", path.display(), w, h, renderer.draw_calls);
                break;
            }
            let t_sleep = Instant::now();
            thread::sleep(Duration::from_millis(16)); // keep real time for the backend
            ms_sleep = t_sleep.elapsed().as_secs_f32() * 1000.0;
        }
        // The swap is where a GLES driver does the work it deferred (texture conversion, shader
        // variants) and where it waits for the compositor, so it is a phase of its own.
        let t_swap = Instant::now();
        window.gl_swap_window();
        let ms_swap = t_swap.elapsed().as_secs_f32() * 1000.0;

        // A frame that takes a large part of a second is what a frozen app looks like from the sofa:
        // it goes to the log with the breakdown, and the HUD keeps the phase of the worst frame of
        // the last second. The frame is wall clock; `other` is whatever no phase accounts for.
        let frame_ms = t_input.elapsed().as_secs_f32() * 1000.0 - ms_sleep;
        let ms_other = (frame_ms - (ms_input + ms_update + ms_draw + ms_gl + ms_swap)).max(0.0);
        let slow = [
            ("input", ms_input),
            ("update", ms_update),
            ("draw", ms_draw),
            ("gl", ms_gl),
            ("swap", ms_swap),
            ("other", ms_other),
        ]
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .unwrap_or(("input", 0.0));
        if frame_ms > worst.2 {
            worst = (slow.0, slow.1, frame_ms);
        }
        if frame_ms >= 400.0 {
            logf!(
                "frame: {frame_ms:.0} ms (input {ms_input:.0}, update {ms_update:.0}, draw {ms_draw:.0}, gl {ms_gl:.0}, swap {ms_swap:.0}, other {ms_other:.0}; {} keys, {} draws, {} glyphs, {} atlas KiB)",
                keys.len(),
                renderer.draw_calls,
                renderer.glyphs,
                renderer.atlas_kib
            );
        }

        fps_n += 1;
        if fps_t.elapsed() >= Duration::from_secs(1) {
            fps = fps_n as f32 / fps_t.elapsed().as_secs_f32();
            if opts.hud || hud {
                println!("{fps:.1} fps");
            }
            // The HUD names the phase a slow frame went to; this says what the second was doing.
            // Counts are totals over the second (the renderer's own counters are per frame), except
            // draws and covers, which are the busiest frame's. One line a second is cheap enough.
            logf!(
                "perf: {fps:.1} fps, worst frame {:.0} ms ({} {:.0} ms); max {} draws, {} covers drawn; atlas {} uploads/{} KiB, {} glyphs; {} covers uploaded/{} KiB",
                worst.2,
                worst.0,
                worst.1,
                second.max_draws,
                second.max_covers,
                second.atlas_uploads,
                second.atlas_kib,
                second.glyphs,
                second.cover_uploads,
                second.cover_kib
            );
            worst = ("input", 0.0, 0.0);
            second = SecondStats::default();
            fps_n = 0;
            fps_t = Instant::now();
        }
    }
    Ok(())
}
