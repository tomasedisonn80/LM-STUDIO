// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's plugins for other DAWs (VST3 and CLAP), installed beside it (docs/installers.md). On Windows the
//! installer asks about them. macOS and Linux have no installer to ask, so Lemon Studio offers them once, and the
//! updater (`crate::update`) fetches the release's. Where they are installed, updates bring their new versions too.

use std::path::PathBuf;

pub const TITLE: &str = "Plugins for other DAWs";
/// In the settings file: `installed`, or `no` once the offer was declined.
const KEY: &str = "other_daw_plugins";

/// The per-user folders every DAW scans: VST3, CLAP.
pub fn folders() -> Option<(PathBuf, PathBuf)> {
    let dir = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) {
        let common = dir("LOCALAPPDATA")?.join("Programs").join("Common");
        Some((common.join("VST3"), common.join("CLAP")))
    } else if cfg!(target_os = "macos") {
        let plugins = dir("HOME")?.join("Library/Audio/Plug-Ins");
        Some((plugins.join("VST3"), plugins.join("CLAP")))
    } else {
        let home = dir("HOME")?;
        Some((home.join(".vst3"), home.join(".clap")))
    }
}

/// Where this copy's install put them, when it did.
pub fn installed() -> Option<(PathBuf, PathBuf)> {
    #[cfg(windows)]
    {
        use crate::file_assoc::{user_number, user_value};
        let record = if crate::version::NIGHTLY { "Nightly" } else { "Stable" };
        user_number(&format!(r"Software\Lemon Studio\Install\{record}"), "Plugins").filter(|&v| v == 1)?;
        let at = |kind| user_value(r"Software\Lemon Studio\Install\Plugins", kind).map(PathBuf::from);
        Some((at("VST3")?, at("CLAP")?))
    }
    #[cfg(not(windows))]
    crate::settings_file::get(KEY).filter(|v| v == "installed").and_then(|_| folders())
}

impl crate::app::App {
    /// At start on macOS and Linux: the offer, until it is answered once. Release builds only: others have no updater
    /// to fetch the plugins with.
    pub fn offer_other_daws(&mut self) {
        use crate::dialog::{spans, Answer, Kind, Msg, Then};
        if cfg!(windows) || !crate::update::enabled() || self.modal_open() || crate::settings_file::get(KEY).is_some() {
            return;
        }
        let text = "Install Lemon Studio's plugins for your other DAWs too, as VST3 and CLAP? Lemon Studio has them built in and doesn't need this.";
        self.show_msg(Msg::new(Kind::Info, TITLE, spans(&[text]), &[Answer::Yes, Answer::No], Then::OtherDaws).labelled(&["Install", "No"]));
    }

    /// The offer was answered.
    pub fn other_daws_answer(&mut self, answer: crate::dialog::Answer) {
        use crate::dialog::{spans, Answer, Kind, Msg, Then};
        if answer != Answer::Yes {
            crate::settings_file::write(KEY, "no");
            return;
        }
        // Fetched by the next tick that finds the updater free: the check at start may be on its way.
        self.updates.plugins_due = true;
        self.state.message = Some("Downloading the plugins for other DAWs".into());
    }

    /// Starts the download that was asked for, once the updater is free.
    pub fn other_daws_tick(&mut self) {
        use crate::dialog::{spans, Answer, Kind, Msg, Then};
        if !self.updates.plugins_due || self.updates.busy() {
            return;
        }
        self.updates.plugins_due = false;
        match self.updates.start_plugins() {
            Ok(()) => self.updates.plugins_asked = true,
            Err(e) => self.show_msg(Msg::new(Kind::Error, TITLE, spans(&[&e]), &[Answer::Ok], Then::Nothing)),
        }
    }

    /// The updater has installed them.
    pub fn other_daws_installed(&mut self) {
        self.updates.plugins_asked = false;
        crate::settings_file::write(KEY, "installed");
        self.state.message = Some("The plugins for other DAWs are installed: scan for plugins in your DAW".into());
    }
}
