//! Journal minimal : `ds4rust.log` à côté de l'exécutable (ou dans
//! `%APPDATA%\DS4Rust` si ce dossier n'est pas accessible en écriture), plus
//! les dernières lignes en mémoire pour la page « Journal ».
//! Seuls les évènements (connexion, erreurs…) sont écrits, jamais les entrées
//! de la manette, pour ne rien consommer pendant le jeu.

use std::collections::VecDeque;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const MAX_LOG_SIZE: u64 = 1024 * 1024;
const RECENT_LINES: usize = 300;

static FILE: OnceLock<Mutex<Option<(PathBuf, File)>>> = OnceLock::new();
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
static VERSION: AtomicU64 = AtomicU64::new(0);
static ECHO: AtomicBool = AtomicBool::new(false);

#[macro_export]
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::log::write("INFO", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::log::write("WARN", format_args!($($arg)*)) };
}

#[macro_export]
macro_rules! log_error {
    ($($arg:tt)*) => { $crate::log::write("ERREUR", format_args!($($arg)*)) };
}

pub fn init(echo_to_console: bool) {
    ECHO.store(echo_to_console, Ordering::Relaxed);
    let file = candidate_paths().into_iter().find_map(open_log);
    let _ = FILE.set(Mutex::new(file));
}

pub fn path() -> Option<PathBuf> {
    FILE.get()?.lock().ok()?.as_ref().map(|(p, _)| p.clone())
}

pub fn write(level: &str, args: fmt::Arguments) {
    let line = format!("{} [{}] {}", timestamp(), level, args);
    if ECHO.load(Ordering::Relaxed) {
        println!("{line}");
    }
    if let Some(lock) = FILE.get() {
        if let Ok(mut guard) = lock.lock() {
            if let Some((_, file)) = guard.as_mut() {
                let _ = file.write_all(line.as_bytes());
                let _ = file.write_all(b"\r\n");
            }
        }
    }
    if let Ok(mut recent) = RECENT.lock() {
        if recent.len() >= RECENT_LINES {
            recent.pop_front();
        }
        recent.push_back(line);
    }
    VERSION.fetch_add(1, Ordering::Release);
}

/// Les dernières lignes du journal, de la plus ancienne à la plus récente.
pub fn recent() -> Vec<String> {
    RECENT.lock().map(|r| r.iter().cloned().collect()).unwrap_or_default()
}

/// Augmente à chaque nouvelle ligne.
pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

fn candidate_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())) {
        paths.push(dir.join("ds4rust.log"));
    }
    if let Some(appdata) = std::env::var_os("APPDATA") {
        paths.push(PathBuf::from(appdata).join("DS4Rust").join("ds4rust.log"));
    }
    paths
}

fn open_log(path: PathBuf) -> Option<(PathBuf, File)> {
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::metadata(&path).map(|m| m.len() > MAX_LOG_SIZE).unwrap_or(false) {
        let _ = fs::rename(&path, path.with_extension("old.log"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path).ok()?;
    Some((path, file))
}

#[cfg(windows)]
fn timestamp() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    )
}

#[cfg(not(windows))]
fn timestamp() -> String {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let s = d.as_secs();
    format!("{:02}:{:02}:{:02}.{:03} UTC", (s / 3600) % 24, (s / 60) % 60, s % 60, d.subsec_millis())
}
