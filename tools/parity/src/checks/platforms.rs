// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Where FL Studio runs and how it gets there. What a release holds is read from the release workflow, which is what
//! builds it: these checks say that a platform is built for, not that it was tried on one.

use super::{Check, Outcome, behaves, exists};

const AREA: &str = "Platforms and delivery";
const DOWNLOAD: &str = "https://www.image-line.com/fl-studio/download";
const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");
const BUNDLE: &str = include_str!("../../../bundle-app/src/main.rs");
const WINDOWS_INSTALLER: &str = include_str!("../../../package/windows/Package.wxs");
const PLUGINS: &str = include_str!("../../../bundle-plugins/src/main.rs");
const PROGRAM: &str = include_str!("../../../../crates/lemonstudio/src/main.rs");
const UPDATER: &str = include_str!("../../../../crates/os-app/src/update.rs");

/// A check whose source is not the manual.
fn from(source: &str, check: Check) -> Check {
    Check { source: source.into(), ..check }
}

/// The oldest macOS the app says it runs on.
fn oldest_macos() -> Option<(u32, u32)> {
    let after = BUNDLE.split_once("<key>LSMinimumSystemVersion</key>")?.1;
    let v = after.split_once("<string>")?.1.split_once("</string>")?.0;
    let (a, b) = v.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

pub fn checks() -> Vec<Check> {
    let built = |id: &str, expected: &str, marks: &'static [&'static str]| {
        from(DOWNLOAD, exists(id, AREA, "", expected, move |_| {
            let missing: Vec<&str> = marks.iter().copied().filter(|m| !RELEASE.contains(m)).collect();
            Ok(Outcome { pass: missing.is_empty(), measured: if missing.is_empty() { "built by the release workflow".into() } else { format!("the release workflow has no {}", missing.join(", ")) } })
        }))
    };
    vec![
        built("platform.windows", "runs on Windows 10 and 11, 64 bit", &["windows-x86_64"]),
        built("platform.macos", "runs on Macs with Apple silicon and with Intel, both natively", &["macos-universal", "aarch64-apple-darwin", "x86_64-apple-darwin"]),
        from(DOWNLOAD, exists("platform.macos-10-15", AREA, "", "runs on macOS 10.15 and later", |_| {
            let v = oldest_macos().ok_or("the bundle names no oldest macOS: update this check")?;
            Ok(Outcome { pass: v <= (10, 15), measured: format!("macOS {}.{} and later", v.0, v.1) })
        })),
        from(DOWNLOAD, exists("platform.installers", AREA, "", "installs with an installer on Windows and a disk image on macOS", |_| {
            let (windows, mac) = (WINDOWS_INSTALLER.contains("<Package"), RELEASE.contains("tools/package/dmg.sh"));
            Ok(Outcome { pass: windows && mac, measured: format!("Windows installer: {windows}, macOS disk image: {mac}") })
        })),
        exists("platform.updates", AREA, "envsettings_general.htm", "looks for updates", |_| {
            let there = UPDATER.contains("pub fn check_updates_now") && super::in_menu("Check for updates");
            Ok(Outcome { pass: there, measured: if there { "Help > Check for updates, and at the start" } else { "no update check" }.into() })
        }),
        behaves("platform.languages", AREA, "envsettings_general.htm", "the interface comes in five languages", |_| {
            let all = os_lang::languages();
            let names: Vec<String> = all.iter().map(|l| l.label()).collect();
            // One that is only listed would leave the words as they are.
            let empty = all.iter().filter(|l| !l.is_english() && l.catalog().is_none()).count();
            Ok(Outcome { pass: all.len() >= 5 && empty == 0, measured: names.join(", ") })
        }),
        exists("platform.plugin", AREA, "flstudio_vst_plugin.htm", "runs inside another DAW as a VST or Audio Units plugin", |_| {
            // How it plays there is tested in os-session: `tests/as_plugin.rs` and `tests/lemon_studio_plugin.rs`.
            let there = PLUGINS.contains("\"lemon-studio\"") && PROGRAM.contains("as_plugin::ARG");
            Ok(Outcome { pass: there, measured: if there { "VST3 and CLAP, with 1 or 16 stereo outputs, and Audio Units on macOS" } else { "runs by itself only" }.into() })
        }),
        from(DOWNLOAD, exists("platform.signed", AREA, "", "opens without a warning from Windows or macOS", |_| {
            Ok(Outcome { pass: false, measured: "not there: needs a Windows signing certificate and an Apple developer membership; the release workflow uses them once set".into() })
        })),
    ]
}
