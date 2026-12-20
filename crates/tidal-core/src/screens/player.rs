use super::Action;
use crate::anim::Smooth;
use crate::draw::DrawList;
use crate::geom::{Color, Rect};
use crate::input::Key;
use crate::model::{ArtistPreview, LyricLine, NowPlaying, Track};
use crate::quality::Quality;
use crate::services::{PlayerCmd, StreamInfo};
use crate::text::{fit_text, wrap_text};
use crate::{ui, Cx, H, W};

const LYRIC_SIZE: f32 = 44.0;
/// Distance between the rows of one lyric line that wraps.
const LYRIC_ROW: f32 = 56.0;
/// Extra space between two lyric lines (on top of the row height).
const LYRIC_GAP: f32 = 30.0;
/// A lyric line wraps instead of being cut; this only bounds a pathological one.
const LYRIC_MAX_ROWS: usize = 6;
const LYRIC_X: f32 = 960.0;
const LYRIC_W: f32 = 860.0;

/// Now-playing screen with synced lyrics.
///
/// M0: playback position is *simulated* here (`pos += dt`). In M3 a player
/// thread (decoder + audio output) owns the clock and sends `Evt::Position`;
/// this struct then only mirrors it.
pub struct PlayerScreen {
    track: Option<Track>,
    pos: f32,
    playing: bool,
    /// `None` = still loading, `Some(empty)` = no lyrics.
    lyrics: Option<Vec<LyricLine>>,
    /// False when the lyrics have no usable timestamps (shown static, Up/Down scroll).
    synced: bool,
    lyric_scroll: Smooth,
    /// Measured format of the stream being played (None until the player reports it).
    info: Option<StreamInfo>,
    /// The stream finished or failed: nothing is playing any more, so play must start it again
    /// (a Resume would go nowhere).
    dead: bool,
    /// Set while a seek is in flight: the time the user asked for. Position reports are ignored
    /// until the player confirms where playback resumed (`on_seeked`); otherwise the bar jumps
    /// back to the old spot while the new segment is being fetched, fighting the key presses.
    seek_to: Option<f32>,
    /// The artist line has the focus (Up from the transport): OK opens the track's artist.
    on_artist: bool,
}

impl PlayerScreen {
    pub fn new() -> Self {
        Self {
            track: None,
            pos: 0.0,
            playing: false,
            lyrics: None,
            synced: true,
            lyric_scroll: Smooth::new(0.0).with_rate(9.0),
            info: None,
            dead: false,
            on_artist: false,
            seek_to: None,
        }
    }

    pub fn open(&mut self, track: Track) {
        self.track = Some(track);
        self.pos = 0.0;
        self.playing = true;
        self.lyrics = None;
        self.info = None;
        self.dead = false;
        self.seek_to = None;
        self.on_artist = false;
        self.lyric_scroll.snap(0.0);
    }

    /// Snapshot for widgets (the mini bar); `None` until something was opened.
    pub fn now_playing(&self) -> Option<NowPlaying<'_>> {
        Some(NowPlaying { track: self.track.as_ref()?, pos: self.pos, playing: self.playing, quality: self.info.as_ref() })
    }

    /// True when the stream ended or failed and play has to load it again.
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    /// Flip play/pause; returns the command for the player thread.
    pub fn toggle(&mut self) -> PlayerCmd {
        self.playing = !self.playing;
        if self.playing {
            PlayerCmd::Resume
        } else {
            PlayerCmd::Pause
        }
    }

    /// Prepare to play the current track again from the start (lyrics are kept).
    /// Returns `(track id, duration)` for the `Cmd::Play` the caller must send.
    pub fn restart(&mut self) -> Option<(u64, f32)> {
        let t = self.track.as_ref()?;
        let out = (t.id, t.duration);
        self.pos = 0.0;
        self.playing = true;
        self.dead = false;
        self.seek_to = None;
        Some(out)
    }

    pub fn on_failed(&mut self) {
        self.playing = false;
        self.dead = true;
        self.seek_to = None;
    }

    pub fn set_stream_info(&mut self, info: StreamInfo) {
        self.info = Some(info);
    }

    /// Authoritative position from the player.
    pub fn set_position(&mut self, secs: f32) {
        // While a seek is in flight the player is still on the old position (or still fetching the
        // new one): its reports would drag the bar back, so the seek target wins until it lands.
        if self.seek_to.is_some() {
            return;
        }
        self.pos = secs;
    }

    /// The seek landed: playback resumes here (a segment boundary, not exactly what was asked).
    pub fn on_seeked(&mut self, secs: f32) {
        self.seek_to = None;
        self.pos = secs;
    }

    pub fn set_playing(&mut self, playing: bool) {
        self.playing = playing;
    }

    pub fn on_ended(&mut self) {
        self.playing = false;
        self.dead = true;
        self.pos = 0.0;
        self.seek_to = None;
    }

    pub fn track_id(&self) -> Option<u64> {
        self.track.as_ref().map(|t| t.id)
    }

    pub fn set_lyrics(&mut self, track_id: u64, lines: Vec<LyricLine>, synced: bool) {
        if self.track_id() == Some(track_id) {
            self.lyrics = Some(lines);
            self.synced = synced;
            self.lyric_scroll.snap(0.0);
        }
    }

    fn active_line(&self) -> usize {
        match &self.lyrics {
            Some(l) if self.synced => l.partition_point(|x| x.t <= self.pos).saturating_sub(1),
            _ => 0,
        }
    }

    pub fn on_key(&mut self, k: Key) -> Action {
        let dur = self.track.as_ref().map_or(0.0, |t| t.duration);
        if self.on_artist {
            match k {
                Key::Ok => {
                    if let Some(a) = self.track.as_ref().and_then(|t| t.main_artist.as_ref()) {
                        return Action::OpenArtist(ArtistPreview::from_ref(a));
                    }
                }
                Key::Down => self.on_artist = false,
                Key::Back => return Action::Back,
                Key::PlayPause => return Action::Transport(self.toggle()),
                Key::Quality => return Action::OpenQuality,
                // Left/Right would seek from a spot that does not look like the transport.
                _ => {}
            }
            return Action::None;
        }
        let has_artist = self.track.as_ref().is_some_and(|t| t.main_artist.is_some());
        match k {
            Key::Ok | Key::PlayPause => return Action::Transport(self.toggle()),
            Key::Left | Key::Right | Key::Prev => {
                self.pos = match k {
                    Key::Left => (self.pos - 10.0).max(0.0),
                    Key::Right => (self.pos + 10.0).min(dur),
                    _ => 0.0,
                };
                self.seek_to = Some(self.pos);
                return Action::Transport(PlayerCmd::Seek(self.pos));
            }
            // Up goes to the artist line once there is no lyric left to scroll back to.
            Key::Up if has_artist && (self.synced || self.lyric_scroll.target <= 0.0) => self.on_artist = true,
            Key::Up | Key::Down if !self.synced => {
                let n = self.lyrics.as_ref().map_or(0, |l| l.len()) as f32;
                let d = if k == Key::Down { 1.0 } else { -1.0 };
                self.lyric_scroll.set((self.lyric_scroll.target + d).clamp(0.0, (n - 6.0).max(0.0)));
            }
            // Back only leaves the player: on the desktop the key, on the TV the platform's close
            // request (see `tidal-sdl/src/main.rs`). `App` maps it to the page it came from.
            Key::Back => return Action::Back,
            // Straight to Settings, on the quality field.
            Key::Quality => return Action::OpenQuality,
            _ => {}
        }
        Action::None
    }

    pub fn update(&mut self, dt: f32) {
        let dur = self.track.as_ref().map_or(0.0, |t| t.duration);
        // Extrapolate between the player's position reports so the bar moves smoothly — but not
        // while a seek is in flight: the bar must stay where the user put it.
        if self.playing && dur > 0.0 && self.seek_to.is_none() {
            self.pos = (self.pos + dt).min(dur);
        }
        if self.synced {
            self.lyric_scroll.set(self.active_line() as f32);
        }
        self.lyric_scroll.update(dt);
    }

    pub fn view(&self, out: &mut DrawList, cx: &Cx) {
        let t = &cx.theme;
        let Some(track) = &self.track else { return };

        // Soft colour wash derived from the cover.
        out.rect(
            Rect::new(-300.0, -300.0, 1300.0, 1300.0),
            ui::art_color(track.id, 0.30).with_alpha(0.16),
            650.0,
        );

        // Cover + metadata.
        let cover = Rect::new(180.0, 140.0, 600.0, 600.0);
        ui::cover(out, cx, cover, track.id, track.art.as_deref(), 640, 28.0);
        let title = fit_text(cx.m, &track.title, 46.0, 640.0);
        out.text(180.0, 780.0, 46.0, t.text, &title);
        let sub = fit_text(cx.m, &format!("{} · {}", track.artist, track.album), 28.0, 640.0);
        if self.on_artist {
            // The line is the link to the artist: highlighted like a focused row while it has the focus.
            let w = cx.m.text_width(&sub, 28.0);
            out.rect(Rect::new(164.0, 832.0, w + 32.0, 52.0), t.surface_focus, 26.0);
        }
        out.text(180.0, 842.0, 28.0, if self.on_artist { t.text } else { t.text_dim }, &sub);

        // One badge with what is actually playing (codec, bit depth, rate), coloured by the tier:
        // grey/low, cyan/high, white/lossless, amber/max, as in the official client. The device's
        // own format stays in the log (`audio: device opened at ...`).
        if let Some(i) = &self.info {
            if let Some(specs) = Quality::specs(i) {
                let (bg, fg) = Quality::of_stream(i).map_or((t.surface_focus, t.text_dim), |q| (q.chip_bg(), q.color()));
                ui::chip(out, cx.m, 180.0, 84.0, &specs, 22.0, bg, fg);
            }
        }

        // Progress bar.
        let (bx, by, bw) = (180.0, 920.0, 600.0);
        out.rect(Rect::new(bx, by, bw, 8.0), t.surface_focus, 4.0);
        let frac = if track.duration > 0.0 { (self.pos / track.duration).clamp(0.0, 1.0) } else { 0.0 };
        out.rect(Rect::new(bx, by, bw * frac, 8.0), t.accent, 4.0);
        out.rect(Rect::new(bx + bw * frac - 12.0, by - 8.0, 24.0, 24.0), t.text, 12.0);
        out.text(bx, by + 28.0, 24.0, t.text_dim, &ui::fmt_time(self.pos));
        ui::text_right(out, cx.m, bx + bw, by + 28.0, 24.0, t.text_dim, &ui::fmt_time(track.duration));

        // Play/pause glyph (shapes, so no font dependency).
        let c = Rect::new(bx + bw / 2.0 - 36.0, by + 70.0, 72.0, 72.0);
        out.rect(c, t.surface, 36.0);
        if self.playing {
            out.rect(Rect::new(c.x + 24.0, c.y + 22.0, 8.0, 28.0), t.text, 3.0);
            out.rect(Rect::new(c.x + 40.0, c.y + 22.0, 8.0, 28.0), t.text, 3.0);
        } else {
            ui::text_centered(out, cx.m, c, 30.0, t.text, "▶");
        }
        // Beside the transport button (444..516), not across it.
        let hint = if self.on_artist {
            "OK  go to artist  ·  ▼  back"
        } else if track.main_artist.is_some() {
            "◀ ▶  seek 10s  ·  ▲  artist  ·  Q  quality"
        } else {
            "◀ ▶  seek 10s  ·  Q  audio quality"
        };
        out.text(bx + 360.0, by + 96.0, 22.0, t.text_dim, hint);

        // Lyrics.
        out.clip(Some(Rect::new(LYRIC_X - 20.0, 60.0, LYRIC_W + 60.0, H - 120.0)));
        match &self.lyrics {
            None => out.text(LYRIC_X, 500.0, 36.0, t.text_dim, "Loading lyrics…"),
            Some(l) if l.is_empty() => out.text(LYRIC_X, 500.0, 36.0, t.text_dim, "No lyrics available"),
            Some(lines) => {
                if !self.synced {
                    out.text(LYRIC_X, 70.0, 24.0, t.text_dim, "Lyrics are not time-synced · Up/Down to scroll");
                }
                // Long lines wrap (as in the official apps), so every line is a block of its own
                // height and the scroll position (a line index) maps to a y through their tops.
                // PERF NOTE: wraps every line each frame; fine for a song's few dozen lines.
                let rows: Vec<Vec<String>> =
                    lines.iter().map(|l| wrap_text(cx.m, &l.text, LYRIC_SIZE, LYRIC_W, LYRIC_MAX_ROWS)).collect();
                let height = |i: usize| rows[i].len().max(1) as f32 * LYRIC_ROW;
                let mut tops = Vec::with_capacity(rows.len());
                let mut y = 0.0;
                for i in 0..rows.len() {
                    tops.push(y);
                    y += height(i) + LYRIC_GAP;
                }
                // Synced: the middle of the current line sits at the centre of the screen.
                // Unsynced: the top of the first visible line sits under the hint.
                let (origin, mid) = if self.synced { (H / 2.0 - 30.0, 0.5) } else { (150.0, 0.0) };
                let anchor_of = |i: usize| tops[i] + height(i) * mid;
                let v = self.lyric_scroll.value.clamp(0.0, (rows.len() - 1) as f32);
                let (a, b) = (v.floor() as usize, (v.ceil() as usize).min(rows.len() - 1));
                let anchor = anchor_of(a) + (anchor_of(b) - anchor_of(a)) * (v - a as f32);
                let active = if self.synced { self.active_line() } else { usize::MAX };
                for (i, block) in rows.iter().enumerate() {
                    let y = origin + tops[i] - anchor;
                    if y + height(i) < 0.0 || y > H {
                        continue;
                    }
                    // Only the current line stands out; every other line is the same dim colour.
                    let col: Color = if i == active || !self.synced { t.text } else { t.text_dim };
                    for (r, row) in block.iter().enumerate() {
                        out.text(LYRIC_X, y + r as f32 * LYRIC_ROW, LYRIC_SIZE, col, row);
                    }
                }
            }
        }
        out.clip(None);
        let _ = W;
    }
}

impl Default for PlayerScreen {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draw::DrawList;
    use crate::text::MonoMetrics;
    use crate::theme::Theme;

    fn track() -> Track {
        Track { id: 1, title: "T".into(), artist: "A".into(), album: "B".into(), duration: 100.0, art: None, main_artist: None }
    }

    fn lines(n: usize) -> Vec<LyricLine> {
        (0..n).map(|i| LyricLine { t: i as f32 * 5.0, text: format!("line {i}") }).collect()
    }

    fn with_artist() -> Track {
        Track { main_artist: Some(crate::model::ArtistRef { id: 42, name: "A".into() }), ..track() }
    }

    #[test]
    fn up_then_ok_opens_the_tracks_artist() {
        let mut p = PlayerScreen::new();
        p.open(with_artist());
        assert!(matches!(p.on_key(Key::Up), Action::None));
        match p.on_key(Key::Ok) {
            Action::OpenArtist(a) => assert_eq!((a.id, a.name.as_str()), (42, "A")),
            other => panic!("expected the artist page, got {other:?}"),
        }
        // Down returns to the transport: OK plays/pauses again.
        p.on_key(Key::Down);
        assert!(matches!(p.on_key(Key::Ok), Action::Transport(_)));
    }

    #[test]
    fn the_artist_line_does_not_seek_and_a_track_without_artist_has_none() {
        let mut p = PlayerScreen::new();
        p.open(with_artist());
        p.on_key(Key::Up);
        assert!(matches!(p.on_key(Key::Right), Action::None), "no seek from the artist line");
        let mut p = PlayerScreen::new();
        p.open(track());
        p.on_key(Key::Up);
        assert!(matches!(p.on_key(Key::Ok), Action::Transport(_)), "nothing to go to");
    }

    #[test]
    fn unsynced_lyrics_scroll_back_before_up_reaches_the_artist() {
        let mut p = PlayerScreen::new();
        p.open(with_artist());
        p.set_lyrics(1, lines(20), false);
        p.on_key(Key::Down);
        p.on_key(Key::Up);
        assert!(matches!(p.on_key(Key::Ok), Action::Transport(_)), "first Up scrolled the lyrics");
        p.on_key(Key::Up);
        assert!(matches!(p.on_key(Key::Ok), Action::OpenArtist(_)));
    }

    #[test]
    fn position_reports_do_not_drag_the_bar_back_while_a_seek_is_in_flight() {
        let mut p = PlayerScreen::new();
        p.open(track());
        p.on_key(Key::Right); // ask for 10 s, the player is still at 0
        p.set_position(0.2); // report from the old position: ignored
        assert_eq!(p.pos, 10.0);
        p.update(1.0 / 60.0); // no extrapolation while the seek is pending
        assert_eq!(p.pos, 10.0);
        p.on_seeked(8.0); // landed on the segment that starts at 8 s
        assert_eq!(p.pos, 8.0);
        p.set_position(8.4); // the clock is authoritative again
        assert_eq!(p.pos, 8.4);
    }

    #[test]
    fn synced_lyrics_follow_playback_position() {
        let mut p = PlayerScreen::new();
        p.open(track());
        p.set_lyrics(1, lines(10), true);
        for _ in 0..(12 * 60) {
            p.update(1.0 / 60.0);
        }
        assert_eq!(p.active_line(), 2); // 12 s in, lines every 5 s
        assert!(p.lyric_scroll.target >= 2.0);
    }

    #[test]
    fn unsynced_lyrics_scroll_with_up_down_and_ignore_position() {
        let mut p = PlayerScreen::new();
        p.open(track());
        p.set_lyrics(1, lines(20), false);
        for _ in 0..(30 * 60) {
            p.update(1.0 / 60.0);
        }
        assert_eq!(p.active_line(), 0);
        assert_eq!(p.lyric_scroll.target, 0.0);
        p.on_key(Key::Down);
        p.on_key(Key::Down);
        assert_eq!(p.lyric_scroll.target, 2.0);
        for _ in 0..40 {
            p.on_key(Key::Down);
        }
        assert_eq!(p.lyric_scroll.target, 14.0); // clamped to n - 6
        p.on_key(Key::Up);
        assert_eq!(p.lyric_scroll.target, 13.0);
    }

    #[test]
    fn the_quality_badge_shows_the_specs_and_no_device_line() {
        let mut p = PlayerScreen::new();
        p.open(track());
        p.set_stream_info(StreamInfo {
            codec: "FLAC".into(),
            src_rate: 96_000,
            src_bits: Some(24),
            src_channels: 2,
            dev_rate: 48_000,
            dev_channels: 2,
            driver: "pulseaudio".into(),
            tier: Some("HI_RES".into()),
        });
        let (theme, m) = (Theme::default(), MonoMetrics);
        let cx = Cx { theme: &theme, m: &m, images: &crate::images::NoImages, time: 0.0 };
        let mut out = DrawList::new();
        p.view(&mut out, &cx);
        let texts: Vec<String> = out
            .cmds
            .iter()
            .filter_map(|c| if let crate::draw::Cmd::Text { text, .. } = c { Some(text.clone()) } else { None })
            .collect();
        assert!(texts.iter().any(|s| s == "FLAC · 24-bit / 96 kHz"), "{texts:?}");
        // The device's own format is logged, not drawn.
        assert!(!texts.iter().any(|s| s.contains("SDL output")), "{texts:?}");
    }

    #[test]
    fn the_transport_hint_sits_beside_the_play_button() {
        let mut p = PlayerScreen::new();
        p.open(track());
        let (theme, m) = (Theme::default(), MonoMetrics);
        let cx = Cx { theme: &theme, m: &m, images: &crate::images::NoImages, time: 0.0 };
        let mut out = DrawList::new();
        p.view(&mut out, &cx);
        let hint = out
            .cmds
            .iter()
            .find_map(|c| match c {
                crate::draw::Cmd::Text { x, text, .. } if text.contains("seek 10s") => Some(*x),
                _ => None,
            })
            .expect("the hint is drawn");
        // The transport circle is 72px wide, centred on the progress bar (x = 444..516).
        assert!(hint >= 540.0, "the hint at {hint} would sit on the button");
    }

    #[test]
    fn lyrics_for_another_track_are_ignored_and_view_renders() {
        let mut p = PlayerScreen::new();
        p.open(track());
        p.set_lyrics(999, lines(3), true);
        assert!(p.lyrics.is_none());
        let (theme, m) = (Theme::default(), MonoMetrics);
        let cx = Cx { theme: &theme, m: &m, images: &crate::images::NoImages, time: 0.0 };
        let mut out = DrawList::new();
        p.set_lyrics(1, lines(3), false);
        p.view(&mut out, &cx);
        assert!(!out.cmds.is_empty());
    }

    #[test]
    fn long_lyric_lines_wrap_and_only_the_current_line_is_bright() {
        let mut p = PlayerScreen::new();
        p.open(track());
        // MonoMetrics: 22px per char at 44px, so 860px holds 39 chars.
        let long = "one two three four five six seven eight nine ten eleven twelve".to_string();
        let mut l = lines(6);
        l[1].text = long.clone();
        p.set_lyrics(1, l, true);
        for _ in 0..(6 * 60) {
            p.update(1.0 / 60.0); // 6 s in: line 1 (the long one) is current
        }
        assert_eq!(p.active_line(), 1);
        let (theme, m) = (Theme::default(), MonoMetrics);
        let cx = Cx { theme: &theme, m: &m, images: &crate::images::NoImages, time: 0.0 };
        let mut out = DrawList::new();
        p.view(&mut out, &cx);
        let lyrics: Vec<(f32, Color, String)> = out
            .cmds
            .iter()
            .filter_map(|c| match c {
                crate::draw::Cmd::Text { x, y, color, text, .. } if *x == LYRIC_X => Some((*y, *color, text.clone())),
                _ => None,
            })
            .collect();
        assert!(lyrics.iter().all(|(_, _, s)| !s.contains('…')), "{lyrics:?}");
        let bright: Vec<&(f32, Color, String)> = lyrics.iter().filter(|(_, c, _)| *c == theme.text).collect();
        assert_eq!(bright.len(), 2, "both rows of the current line, nothing else: {lyrics:?}");
        let joined = bright.iter().map(|(_, _, s)| s.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(joined, long);
        assert!(bright[1].0 > bright[0].0, "the second row is below the first");
        assert!(lyrics.iter().filter(|(_, c, _)| *c != theme.text).all(|(_, c, _)| *c == theme.text_dim));
        // The next line starts below both rows of the wrapped one.
        let next = lyrics.iter().find(|(_, _, s)| s == "line 2").expect("line 2 is drawn");
        assert!(next.0 >= bright[1].0 + LYRIC_ROW, "{lyrics:?}");
    }
}
