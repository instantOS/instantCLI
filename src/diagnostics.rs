//! Process-wide diagnostics for work that runs without owning the terminal.
//!
//! Interactive menus and progress renderers own the terminal. Background
//! discovery and repository work must not write there, even when it starts or
//! outlives a menu. Those paths log through the `log` facade; this module
//! installs a file-backed logger once at startup.
//!
//! Read `$XDG_CACHE_HOME/instant/log/ins.log` when debugging. The log is
//! best-effort and capped: logging can never affect a scan or a menu. Set
//! `RUST_LOG` to adjust the level.

use std::fs::{self, OpenOptions};
use std::path::PathBuf;

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) fn init(debug: bool) {
    let target = log_file()
        .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok())
        .map(|file| env_logger::Target::Pipe(Box::new(file)))
        .unwrap_or_else(|| env_logger::Target::Pipe(Box::new(std::io::sink())));

    let mut builder = env_logger::Builder::new();
    builder.target(target).format_timestamp_secs();
    // RUST_LOG remains an explicit override for bug reports and development.
    if std::env::var_os("RUST_LOG").is_some() {
        builder.parse_default_env();
    } else {
        builder.filter_level(if debug {
            log::LevelFilter::Debug
        } else {
            log::LevelFilter::Warn
        });
    }
    let _ = builder.try_init();
}

fn log_file() -> Option<PathBuf> {
    let directory = dirs::cache_dir()?.join("instant").join("log");
    fs::create_dir_all(&directory).ok()?;
    let path = directory.join("ins.log");
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > MAX_LOG_BYTES) {
        let _ = fs::remove_file(&path);
    }
    Some(path)
}
