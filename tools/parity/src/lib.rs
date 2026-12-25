// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! How closely Lemon Studio matches FL Studio, in numbers. Two kinds of evidence, never mixed:
//!
//! - [`references`]: projects exported by FL Studio itself, exported again here and compared. A pass is proof.
//! - [`checks`]: what Image-Line's public documentation says, measured here. A pass is agreement with a description.
//!
//! `docs/fl-parity.md` describes how to use them.

pub mod checks;
pub mod compare;
pub mod desk;
pub mod lab;
pub mod live;
pub mod load;
pub mod player;
pub mod preset_map;
pub mod presets;
pub mod references;
pub mod report;
pub mod song;

/// Gives the session a settings folder of its own under `out`, so that a render does not depend on this machine's
/// settings. Call it before any render and before starting threads.
pub fn own_settings(out: &std::path::Path) {
    // The app takes only a whole path.
    let settings = std::path::absolute(out.join("settings")).unwrap_or_else(|_| out.join("settings"));
    // SAFETY: called at the start of the program, while it has one thread.
    unsafe { std::env::set_var("OPENSTUDIO_USER_DIR", settings) };
}
