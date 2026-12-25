// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The controller types: the scripts that come with Lemon Studio (`devices/`), those in the user folder's
//! `Hardware/<folder>/device_<name>.py`, and files picked one by one. The comments at a script's top name it and its
//! devices: `# name=My pad`, `# supportedDevices=Pad One,Pad Two`, `# receiveFrom=Another script's name`.

use std::path::{Path, PathBuf};

use os_script::Source;

/// What the keys of the three kinds start with.
pub(super) const BUNDLED: &str = "bundled:";
const USER: &str = "user:";
pub(super) const FILE: &str = "file:";
/// A gamepad script, bundled or in the user's folder.
const PAD: &str = "bundled-gamepad:";
const USER_PAD: &str = "gamepad:";

/// The modules beside a script, at most this many and this long.
const MAX_MODULES: usize = 128;
const MAX_MODULE: u64 = 1 << 20;

macro_rules! bundled {
    ($($id:literal),* $(,)?) => { &[$(($id, include_str!(concat!("devices/device_", $id, ".py")))),*] };
}

const SCRIPTS: &[(&str, &str)] = bundled![
    "akai_apc_key25", "akai_apc_mini", "akai_mpd218", "akai_mpk_mini", "arturia_minilab", "generic_controls",
    "korg_nanokontrol2", "launchkey_mini", "launchpad_mini", "mackie_control",
];

const PADS: &[(&str, &str)] = &[("gamepad", include_str!("devices/device_gamepad.py"))];

/// What the bundled scripts share.
const SURFACE: &str = include_str!("devices/surface.py");

/// A controller type.
#[derive(Debug, Clone)]
pub(super) struct Kind {
    /// What the settings keep.
    pub key: String,
    pub name: String,
    pub devices: Vec<String>,
    pub receive_from: Option<String>,
}

/// The value of header line `# key=` among the comments at the top.
fn header(text: &str, key: &str) -> Option<String> {
    text.lines()
        .take_while(|l| l.trim().is_empty() || l.starts_with('#'))
        .find_map(|l| {
            let (k, v) = l.trim_start_matches('#').split_once('=')?;
            k.trim().eq_ignore_ascii_case(key).then(|| v.trim().to_string())
        })
        .filter(|v| !v.is_empty())
}

/// The scripts folder, in the user's data folder.
pub(super) fn folder() -> Option<PathBuf> {
    Some(crate::user_dir::theme_dir()?.join("Hardware"))
}

/// The gamepad scripts' folder.
pub(super) fn pad_folder() -> Option<PathBuf> {
    Some(crate::user_dir::theme_dir()?.join("Gamepad scripts"))
}

/// The gamepad scripts: the bundled one, then the user's files, by name.
pub(super) fn pads() -> Vec<Kind> {
    let mut own = Vec::new();
    for f in pad_folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.ends_with(".py")
            && let Ok(text) = crate::script_python::load(&f.path())
        {
            own.push(Kind::new(format!("{USER_PAD}{name}"), &text));
        }
    }
    own.sort_by_key(|k| k.name.to_lowercase());
    PADS.iter().map(|(id, text)| Kind::new(format!("{PAD}{id}"), text)).chain(own).collect()
}

/// The text of bundled script `key`.
fn bundled(key: &str) -> Option<(&'static str, &'static str)> {
    let (all, id) = match key.strip_prefix(PAD) {
        Some(id) => (PADS, id),
        None => (SCRIPTS, key.strip_prefix(BUNDLED)?),
    };
    all.iter().find(|s| s.0 == id).copied()
}

impl Kind {
    fn new(key: String, text: &str) -> Kind {
        let name = header(text, "name").unwrap_or_else(|| {
            let file = key.rsplit(['/', '\\', ':']).next().unwrap_or(&key);
            file.trim_start_matches("device_").trim_end_matches(".py").replace('_', " ")
        });
        let devices = header(text, "supportedDevices").map(|l| l.split(',').map(|d| d.trim().to_string()).filter(|d| !d.is_empty()).collect());
        Kind { name, devices: devices.unwrap_or_default(), receive_from: header(text, "receiveFrom"), key }
    }

    fn path(&self) -> Option<PathBuf> {
        if let Some(file) = self.key.strip_prefix(USER_PAD) {
            return Some(pad_folder()?.join(file));
        }
        match self.key.strip_prefix(USER) {
            Some(rel) => Some(folder()?.join(rel)),
            None => self.key.strip_prefix(FILE).map(PathBuf::from),
        }
    }

    /// The script with the modules beside it, read now.
    pub(super) fn source(&self) -> Result<Source, String> {
        if self.key.starts_with(BUNDLED) || self.key.starts_with(PAD) {
            let (id, text) = bundled(&self.key).ok_or("No such controller script")?;
            return Ok(Source { file: format!("device_{id}.py"), text: (*text).into(), modules: vec![("surface".into(), SURFACE.into())] });
        }
        let path = self.path().ok_or("The user folder is not known")?;
        let text = crate::script_python::load(&path)?;
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut modules = Vec::new();
        if let Some(dir) = path.parent() {
            read_modules(dir, "", &path, &mut modules);
        }
        Ok(Source { file, text: text.to_string(), modules })
    }
}

/// The modules in `dir` (`__init__.py` makes a folder a package), but for the script itself.
fn read_modules(dir: &Path, package: &str, script: &Path, out: &mut Vec<(String, String)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if out.len() >= MAX_MODULES {
            return;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else { continue };
        if p.is_dir() {
            if p.join("__init__.py").is_file() && package.len() < 200 {
                read_modules(&p, &format!("{package}{stem}."), script, out);
            }
            continue;
        }
        if p == script || p.extension().is_none_or(|e| e != "py") || p.metadata().map_or(true, |m| m.len() > MAX_MODULE) {
            continue;
        }
        let name = if stem == "__init__" { package.trim_end_matches('.').to_string() } else { format!("{package}{stem}") };
        if let Ok(text) = std::fs::read_to_string(&p)
            && !name.is_empty()
        {
            out.push((name, text.trim_start_matches('\u{feff}').to_string()));
        }
    }
}

/// Every controller type there is: the bundled ones, then the user's, by name.
pub(super) fn all() -> Vec<Kind> {
    let mut list: Vec<Kind> = SCRIPTS.iter().map(|(id, text)| Kind::new(format!("{BUNDLED}{id}"), text)).collect();
    list.sort_by_key(|k| k.name.to_lowercase());
    let mut own = Vec::new();
    let dirs = folder().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten();
    for dir in dirs.filter(|d| d.path().is_dir()) {
        for f in std::fs::read_dir(dir.path()).into_iter().flatten().flatten() {
            let name = f.file_name().to_string_lossy().into_owned();
            if !name.starts_with("device_") || !name.ends_with(".py") {
                continue;
            }
            if let Ok(text) = crate::script_python::load(&f.path()) {
                own.push(Kind::new(format!("{USER}{}/{name}", dir.file_name().to_string_lossy()), &text));
            }
        }
    }
    own.sort_by_key(|k| k.name.to_lowercase());
    list.extend(own);
    list
}

pub(super) fn find(key: &str) -> Option<Kind> {
    if key.starts_with(BUNDLED) || key.starts_with(PAD) {
        return bundled(key).map(|s| Kind::new(key.into(), s.1));
    }
    let path = Kind::new(key.into(), "").path()?;
    crate::script_python::load(&path).ok().map(|text| Kind::new(key.into(), &text))
}

/// The name shown for `key`, without reading a file.
pub(super) fn name_of(key: &str) -> String {
    match bundled(key) {
        Some(s) => Kind::new(key.into(), s.1).name,
        None => Kind::new(key.into(), "").name,
    }
}

/// The script made for device `input`: the user's own before a bundled one.
pub(super) fn for_device(input: &str) -> Option<Kind> {
    let input = input.to_lowercase();
    all().into_iter().rev().find(|k| k.devices.iter().any(|d| input.contains(&d.to_lowercase())))
}
