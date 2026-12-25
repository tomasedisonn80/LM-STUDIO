// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The plugins for other DAWs: the release's zip, unpacked, and its bundles put into the plugin folders.

use std::io;
use std::path::{Path, PathBuf};

use crate::manifest::Asset;
use crate::net::Net;

/// Downloads the plugins' zip into `to` (emptied first) and unpacks it: the folder that holds `VST3` and `CLAP`.
pub fn stage(net: &Net, asset: &Asset, to: &Path) -> Result<PathBuf, String> {
    let _ = std::fs::remove_dir_all(to);
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    let zip = to.join("plugins.zip");
    net.download(&asset.url, &zip, asset.size, &asset.sha256, |_, _| {})?;
    let dir = to.join("unpacked");
    unpack(&zip, &dir)?;
    let _ = std::fs::remove_file(&zip);
    root(&dir).ok_or_else(|| "the plugins' download holds no plugins".into())
}

fn unpack(zip: &Path, dir: &Path) -> Result<(), String> {
    // `ditto` keeps what the bundles' signatures cover.
    if cfg!(target_os = "macos") {
        let ok = std::process::Command::new("ditto").args(["-x", "-k"]).arg(zip).arg(dir).status().is_ok_and(|s| s.success());
        return if ok { Ok(()) } else { Err(format!("could not unpack {}", zip.display())) };
    }
    let file = std::fs::File::open(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    zip::ZipArchive::new(file).and_then(|mut z| z.extract(dir)).map_err(|e| format!("{}: {e}", zip.display()))
}

/// The folder with the plugins in it: `dir`, or the one folder a release's zip has around everything.
fn root(dir: &Path) -> Option<PathBuf> {
    let has = |d: &Path| d.join("VST3").is_dir() && d.join("CLAP").is_dir();
    if has(dir) {
        return Some(dir.to_path_buf());
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| has(p))
}

/// Puts the bundles in `from` (`stage`'s) into the two folders. Each replaces the one of its name; other plugins there
/// are not touched. One that fails doesn't keep the rest from being installed.
pub fn install(from: &Path, vst3: &Path, clap: &Path) -> Result<(), String> {
    let mut failed = Vec::new();
    // Only the Mac's zip has Audio Units; their folder is beside the VST3 one.
    let components = vst3.with_file_name("Components");
    let units = from.join("Components").is_dir().then_some(("Components", components.as_path()));
    for (kind, to) in [("VST3", vst3), ("CLAP", clap)].into_iter().chain(units) {
        std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
        let list = std::fs::read_dir(from.join(kind)).map_err(|e| format!("{kind}: {e}"))?;
        for bundle in list.flatten().map(|e| e.path()) {
            let Some(name) = bundle.file_name() else { continue };
            if let Err(e) = replace(&bundle, &to.join(name)) {
                failed.push(format!("{} ({e})", name.to_string_lossy()));
            }
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join(", ")) }
}

/// A bundle (a file or a folder) in place of another: the new one is written beside it first, and the old one comes
/// back should the last step fail.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let name = to.file_name().unwrap_or_default().to_string_lossy();
    // Not named like plugins, so that no DAW takes them for some.
    let (new, old) = (to.with_file_name(format!(".{name}.new")), to.with_file_name(format!(".{name}.old")));
    delete(&new)?;
    delete(&old)?;
    copy(from, &new).inspect_err(|_| {
        let _ = delete(&new);
    })?;
    let had = to.exists();
    if had {
        // Windows: refused while a DAW has the plugin loaded from a folder; a loaded file can be renamed.
        std::fs::rename(to, &old).inspect_err(|_| {
            let _ = delete(&new);
        })?;
    }
    if let Err(e) = std::fs::rename(&new, to) {
        if had {
            let _ = std::fs::rename(&old, to);
        }
        let _ = delete(&new);
        return Err(e);
    }
    // One still loaded stays until the next update.
    let _ = delete(&old);
    Ok(())
}

fn delete(p: &Path) -> io::Result<()> {
    let r = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
    r.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if cfg!(target_os = "macos") {
        let ok = std::process::Command::new("ditto").arg(from).arg(to).status()?.success();
        return if ok { Ok(()) } else { Err(io::Error::other("ditto failed")) };
    }
    if !from.is_dir() {
        return std::fs::copy(from, to).map(drop);
    }
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        copy(&e.path(), &to.join(e.file_name()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_releases_plugins_replace_the_installed_ones() {
        let d = std::env::temp_dir().join(format!("lemonstudio-updater-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let zip = d.join("p.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zip).unwrap());
        for (name, text) in [("P-1/VST3/A.vst3/Contents/x86_64-linux/A.so", "new"), ("P-1/CLAP/A.clap", "new"), ("P-1/README.txt", "read")] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        unpack(&zip, &d.join("unpacked")).unwrap();
        let from = root(&d.join("unpacked")).unwrap();
        let (vst3, clap) = (d.join("vst3"), d.join("clap"));
        std::fs::create_dir_all(vst3.join("A.vst3/Contents/gone")).unwrap();
        std::fs::create_dir_all(&clap).unwrap();
        std::fs::write(clap.join("A.clap"), "old").unwrap();
        std::fs::write(clap.join("Other.clap"), "other").unwrap();
        install(&from, &vst3, &clap).unwrap();
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap();
        assert_eq!(read(vst3.join("A.vst3/Contents/x86_64-linux/A.so")), "new");
        assert!(!vst3.join("A.vst3/Contents/gone").exists());
        assert_eq!((read(clap.join("A.clap")), read(clap.join("Other.clap"))), ("new".into(), "other".into()));
        assert_eq!(std::fs::read_dir(&clap).unwrap().count(), 2, "nothing left over");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
