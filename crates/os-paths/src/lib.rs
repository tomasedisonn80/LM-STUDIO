// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Where Lemon Studio keeps its own files: settings, the remembered theme and design, presets, browser folders.
//!
//! One folder per user, shared by the application and its own plugins (a plugin runs in its own module and reads the
//! theme from here itself):
//!
//! - Windows: `%APPDATA%\Lemon Studio`
//! - macOS: `~/Library/Application Support/Lemon Studio`
//! - Linux and other Unix: `$XDG_CONFIG_HOME/Lemon Studio`, else `~/.config/Lemon Studio`
//!
//! `OPENSTUDIO_USER_DIR` overrides the folder on every platform. Targets without a file system (the web) have none.

use std::path::PathBuf;

/// The folder's own name inside the platform's per-user settings folder.
const APP: &str = "Lemon Studio";
/// Its name before the rename to Lemon Studio (`legacy_dir`).
const LEGACY: &str = "OpenStudio";

/// Lemon Studio's per-user folder, or `None` when the platform has none (or its variables are not set). It may not
/// exist yet: writers create it.
pub fn user_dir() -> Option<PathBuf> {
    if let Some(d) = var("OPENSTUDIO_USER_DIR") {
        return Some(d);
    }
    platform_dir().map(|d| d.join(APP))
}

/// The per-user folder from before the rename to Lemon Studio (`OpenStudio` in the same place), which the app moves to
/// [`user_dir`] once. `None` when `OPENSTUDIO_USER_DIR` chooses the folder.
pub fn legacy_dir() -> Option<PathBuf> {
    if var("OPENSTUDIO_USER_DIR").is_some() {
        return None;
    }
    platform_dir().map(|d| d.join(LEGACY))
}

/// A file or folder inside [`user_dir`].
pub fn user_file(name: &str) -> Option<PathBuf> {
    user_dir().map(|d| d.join(name))
}

/// The file in the user folder that names the Lemon Studio program that started last: what runs when Lemon Studio is
/// loaded as a plugin in another program.
pub const PROGRAM_FILE: &str = "program";

/// Lemon Studio's folder for what can be fetched again (downloads): the system's local one, which is not carried to the
/// user's other computers or backed up. `OPENSTUDIO_USER_DIR` moves it too.
///
/// - Windows: `%LOCALAPPDATA%\\Lemon Studio`
/// - macOS: `~/Library/Caches/Lemon Studio`
/// - Linux and other Unix: `$XDG_CACHE_HOME/Lemon Studio`, else `~/.cache/Lemon Studio`
pub fn cache_dir() -> Option<PathBuf> {
    if let Some(d) = var("OPENSTUDIO_USER_DIR") {
        return Some(d);
    }
    let dir = if cfg!(windows) {
        var("LOCALAPPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Caches"))
    } else {
        var("XDG_CACHE_HOME").or_else(|| var("HOME").map(|h| h.join(".cache")))
    };
    dir.map(|d| d.join(APP))
}

/// A set, absolute environment variable (empty and relative values are ignored, as XDG asks).
fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute())
}

#[cfg(windows)]
fn platform_dir() -> Option<PathBuf> {
    var("APPDATA")
}

#[cfg(target_os = "macos")]
fn platform_dir() -> Option<PathBuf> {
    var("HOME").map(|h| h.join("Library").join("Application Support"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_dir() -> Option<PathBuf> {
    var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
}

#[cfg(not(any(windows, unix)))]
fn platform_dir() -> Option<PathBuf> {
    None
}

/// Default FL Studio install folder (data path): `OPENSTUDIO_FACTORY` if set, else the usual path.
pub fn default_fl_dir() -> PathBuf {
    std::env::var_os("OPENSTUDIO_FACTORY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\Image-Line\FL Studio 2026"))
}

/// The server a Windows network path (`\\\\server\\share\\file`, with either slash) names when it is one out on the
/// internet: a name with a dot in it that is not a home network's, or an address that is not a private one.
fn internet_server(path: &str) -> Option<String> {
    let path = path.trim_start().replace('/', "\\");
    let rest = path.strip_prefix("\\\\")?;
    // `\\?\UNC\server\share` is the same place; other `\\?\` and `\\.\` paths are this computer's.
    let rest = match rest.split_once('\\') {
        Some(("?" | ".", more)) => more.get(..4).filter(|p| p.eq_ignore_ascii_case("UNC\\")).map(|_| &more[4..])?,
        _ => rest,
    };
    // `server@SSL@8080` is a web folder's server and port.
    let server = rest.split(['\\', '@']).next()?.trim_end_matches('.').to_ascii_lowercase();
    let near = if let Ok(v4) = server.parse::<std::net::Ipv4Addr>() {
        v4.is_private() || v4.is_loopback() || v4.is_link_local()
    } else if server.starts_with(|c: char| c.is_ascii_digit()) && server.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, 'x' | '.')) {
        // An address written as one number, or in hexadecimal.
        false
    } else {
        !server.contains(['.', ':']) || [".local", ".lan", ".home", ".internal", ".home.arpa"].iter().any(|end| server.ends_with(end))
    };
    (!near && !server.is_empty()).then_some(server)
}

/// The internet servers the user chose themselves ([`trust`]).
static TRUSTED: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// The user chose `path` themselves (a project they open, a folder in their browser): files on its server are read.
pub fn trust(path: &std::path::Path) {
    if let Some(server) = internet_server(&path.to_string_lossy())
        && let Ok(mut t) = TRUSTED.write()
        && !t.contains(&server)
    {
        t.push(server);
    }
}

/// Whether a path out of a project, preset or theme leads to a server on the internet that the user did not choose.
/// Windows signs in to such a server just to look whether the file is there, which tells it the user's name and a
/// scrambled password, so these paths are never touched. Other systems do not connect by a path.
pub fn stranger(path: &std::path::Path) -> bool {
    cfg!(windows)
        && internet_server(&path.to_string_lossy()).is_some_and(|s| !TRUSTED.read().is_ok_and(|t| t.contains(&s)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_named_after_the_app() {
        // Whatever the platform resolves to, the last part is ours (unless overridden).
        if std::env::var_os("OPENSTUDIO_USER_DIR").is_none() {
            if let Some(d) = user_dir() {
                assert_eq!(d.file_name().and_then(|n| n.to_str()), Some(APP));
                assert!(d.is_absolute());
            }
        }
        assert_eq!(user_file("monitor.txt").map(|f| f.file_name().unwrap().to_owned()), user_dir().map(|_| "monitor.txt".into()));
        // The old folder sits next to it.
        if let (Some(old), Some(new)) = (legacy_dir(), user_dir()) {
            assert_eq!(old.parent(), new.parent());
            assert_eq!(old.file_name().and_then(|n| n.to_str()), Some(LEGACY));
        }
    }

    #[test]
    fn servers_on_the_internet_are_told_from_the_home_network() {
        for (path, server) in [
            (r"\\files.example.com\a\kick.wav", "files.example.com"), ("//Files.Example.com/a.wav", "files.example.com"),
            (r"\\?\UNC\example.com\a\b.wav", "example.com"), (r"\\example.com@SSL@443\a", "example.com"), (r"\\8.8.8.8\a", "8.8.8.8"),
            (r"\\134744072\a", "134744072"), (r"\\0x08080808\a", "0x08080808"), (r"\\2001-db8--1.ipv6-literal.net\a", "2001-db8--1.ipv6-literal.net"),
        ] {
            assert_eq!(internet_server(path).as_deref(), Some(server), "{path}");
        }
        for path in [r"\\NAS\Samples\a.wav", r"\\nas.local\a", r"\\192.168.1.4\a", r"\\?\C:\a.wav", r"C:\a.b\c.wav", "/home/a.b/c.wav", "a.wav", ""] {
            assert_eq!(internet_server(path), None, "{path}");
        }
    }
}
