//! The app's persistent settings ("storage").
//!
//! Today that is the language and the streaming quality. On the TV it lives in DB8 (see [`crate::db8`]) —
//! a packaged app has no directory that survives a restart — and on the desktop in `tide-settings.json`,
//! next to the saved session, written atomically (temp file, fsync, rename) to every location that
//! accepts it. Reads take DB8 first, then the first file that parses, so one value is the truth: the
//! one that is still there on the next boot.
//!
//! Deliberately separate from the session: signing out deletes the session but keeps the settings.
//! Both backends call [`save_locale`]/[`save_quality`] on `Cmd::SetLocale`/`Cmd::SetQuality`, and
//! `tidal-sdl` calls [`Settings::load`] at start so `tidal-core` (which does no I/O) is handed the value
//! instead of reading it.

use crate::{db8, diag, paths};
use serde::{Deserialize, Serialize};
use tidal_core::quality::Quality;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tidal_core::i18n;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Always a code from `i18n::LANGUAGES` (`pt-BR`).
    pub locale: String,
    /// One of `tidal_core::quality::Quality::id` (`low`|`high`|`lossless`|`max`). `max` means
    /// "the best the account can stream", which is the behaviour the app had before it was a choice.
    pub audio_quality: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            locale: i18n::DEFAULT_LOCALE.to_string(),
            audio_quality: Quality::default().id().to_string(),
        }
    }
}

impl Settings {
    /// From the usual locations; defaults when there is none.
    pub fn load() -> Self {
        Self::load_from(&paths::settings_files())
    }

    /// From DB8 first (the copy that survives a restart on the TV), then the first readable file.
    pub fn load_from(files: &[PathBuf]) -> Self {
        db8::load(db8::SETTINGS_KEY)
            .as_deref()
            .and_then(parse)
            .or_else(|| files.iter().find_map(|p| read(p)))
            .unwrap_or_default()
    }

    /// Write to every usual location; returns how many copies were written.
    pub fn save(&self) -> usize {
        self.save_to(&paths::settings_files())
    }

    pub fn save_to(&self, files: &[PathBuf]) -> usize {
        let Ok(data) = serde_json::to_vec_pretty(self) else { return 0 };
        let mut written = 0;
        // Also into DB8: on the TV it is the only copy that is still there on the next boot.
        if db8::save(db8::SETTINGS_KEY, &data) {
            written += 1;
        }
        for p in files {
            match write_atomic(p, &data) {
                Ok(()) => written += 1,
                Err(e) => diag::log(&format!("could not save the settings to {}: {e}", p.display())),
            }
        }
        written
    }
}

/// Persist a new language, keeping whatever else is stored. Returns how many copies were written.
pub fn save_locale(code: &str) -> usize {
    let mut s = Settings::load();
    s.locale = i18n::resolve(code).to_string();
    s.save()
}

/// Persist a new streaming quality, keeping whatever else is stored. Returns how many copies were
/// written.
pub fn save_quality(id: &str) -> usize {
    let mut s = Settings::load();
    s.audio_quality = Quality::parse(id).unwrap_or_default().id().to_string();
    s.save()
}

fn read(path: &Path) -> Option<Settings> {
    parse(&fs::read(path).ok()?)
}

fn parse(bytes: &[u8]) -> Option<Settings> {
    let mut s: Settings = serde_json::from_slice(bytes).ok()?;
    // Whatever it says, only known values get through.
    s.locale = i18n::resolve(&s.locale).to_string();
    s.audio_quality = Quality::parse(&s.audio_quality).unwrap_or_default().id().to_string();
    Some(s)
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}
