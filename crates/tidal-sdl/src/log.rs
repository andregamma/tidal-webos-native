//! Tiny file logger: on the TV stderr goes nowhere, so everything useful is also written to
//! `<data dir>/tide.log` (previous run kept as `tide.log.old`).
//!
//! The first directory in the list that accepts the file wins, so a TV run that cannot keep its state
//! still leaves an account of what it tried in `/tmp` (tmpfs, gone on the next boot).

use std::{
    fs::{self, File},
    io::Write,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::Instant,
};

static FILE: OnceLock<Mutex<File>> = OnceLock::new();
/// Second copy of the same lines, when a second directory was offered (see [`init`]).
static MIRROR: OnceLock<Mutex<File>> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

pub fn init(dirs: &[PathBuf]) {
    START.get_or_init(Instant::now);
    let mut primary: Option<PathBuf> = None;
    for dir in dirs {
        let _ = fs::create_dir_all(dir);
        let path = dir.join("tide.log");
        let _ = fs::rename(&path, dir.join("tide.log.old"));
        if let Ok(f) = File::create(&path) {
            let _ = FILE.set(Mutex::new(f));
            primary = Some(path.clone());
            line(&format!("log: writing {}", path.display()));
            break;
        }
    }
    // On the TV the data dir lives inside the app folder, which Developer Mode cannot pull from; the
    // last directory offered is `/tmp`, which `ares-pull` can read. Same lines, both places.
    if cfg!(target_arch = "arm") {
        if let Some(dir) = dirs.last() {
            let path = dir.join("tide.log");
            if primary.as_deref() != Some(path.as_path()) {
                let _ = fs::create_dir_all(dir);
                if let Ok(f) = File::create(&path) {
                    let _ = MIRROR.set(Mutex::new(f));
                    line(&format!("log: mirroring to {}", path.display()));
                }
            }
        }
    }
    std::panic::set_hook(Box::new(|info| {
        line(&format!("PANIC: {info}"));
    }));
}

pub fn line(msg: &str) {
    let t = START.get().map_or(0.0, |s| s.elapsed().as_secs_f32());
    let text = format!("[{t:8.3}] {msg}");
    eprintln!("{text}");
    for f in [FILE.get(), MIRROR.get()].into_iter().flatten() {
        if let Ok(mut f) = f.lock() {
            let _ = writeln!(f, "{text}");
            let _ = f.flush();
        }
    }
}

#[macro_export]
macro_rules! logf {
    ($($arg:tt)*) => { $crate::log::line(&format!($($arg)*)) };
}
