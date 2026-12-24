// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The Audio Unit host (macOS): version 2 units, the `.component` bundles in the `Audio/Plug-Ins/Components` folders,
//! through Apple's AudioToolbox C interface as its public headers and the Audio Unit Programming Guide describe it.
//!
//! [`sys`] is that interface. Tests on other systems put a small Audio Unit of their own in its place (`mock`), so all
//! of the host's own work (channel layouts, block splitting, notes, automation, state) is checked everywhere; what
//! only a Mac can show is Apple's side and the editor windows ([`view`]).
//!
//! Not hosted: version 3 units that exist only as app extensions (their interface is asynchronous and Objective-C
//! only), and MIDI processors, converters and offline units, which have no place in a channel or a mixer slot.

mod abi;
mod id;
#[cfg(any(target_os = "macos", test))]
mod plugin;
#[cfg(target_os = "macos")]
mod sys;
#[cfg(all(test, not(target_os = "macos")))]
#[path = "mock.rs"]
mod sys;
#[cfg(all(test, not(target_os = "macos")))]
mod tests;
#[cfg(all(test, target_os = "macos"))]
mod mac_tests;
#[cfg(target_os = "macos")]
mod view;

use std::path::{Path, PathBuf};

pub use id::Code;
#[cfg(any(target_os = "macos", test))]
pub use plugin::{Component, Plugin};

/// The folders Audio Units are installed in: every user's, this user's, and the system's own units.
pub fn standard_dirs() -> Vec<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    let sub = "Library/Audio/Plug-Ins/Components";
    let mut v = vec![Path::new("/").join(sub)];
    v.extend(std::env::var_os("HOME").map(|h| Path::new(&h).join(sub)));
    v.push("/System/Library/Components".into());
    v
}

/// Whether `p` is an Audio Unit bundle.
pub fn is_plugin(p: &Path) -> bool {
    cfg!(target_os = "macos") && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("component")) && p.is_dir()
}

/// The file with the code of bundle `path`.
pub fn module_file(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    return os_host::bundle::module_file(path);
    #[cfg(not(target_os = "macos"))]
    path.to_path_buf()
}
