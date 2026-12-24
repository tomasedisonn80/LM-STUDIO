// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Windows: Add and Remove Programs shows the version the `.msi` installed; after an update it gets the new one.

use std::path::Path;

use windows_sys::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn read(key: &str, name: &str) -> Option<String> {
    let (key, name) = (wide(key), wide(name));
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    // SAFETY: terminated strings, and a buffer of the size given.
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(size as usize / 2).saturating_sub(1)]))
}

/// `version` for the install whose record (docs/installers.md) says it put `target` there; a program that no installer
/// put there has no entry.
pub fn show_version(target: &Path, version: &str) {
    for channel in ["Stable", "Nightly"] {
        let record = format!(r"Software\Lemon Studio\Install\{channel}");
        let here = read(&record, "Path").is_some_and(|p| {
            let same = |a: &Path, b: &Path| a.to_string_lossy().trim_end_matches('\\').eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches('\\'));
            target.parent().is_some_and(|dir| same(dir, Path::new(&p)))
        });
        let Some(product) = here.then(|| read(&record, "Product")).flatten() else { continue };
        let entry = format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{product}");
        // Only an entry that is there: writing would make one.
        if read(&entry, "DisplayVersion").is_some() {
            let (entry, name, value) = (wide(&entry), wide("DisplayVersion"), wide(version));
            // SAFETY: terminated strings, the value's with its size in bytes.
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, entry.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32) };
        }
    }
}
