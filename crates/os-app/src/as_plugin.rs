// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio as a plugin in another program, the app's side (`os_session::as_plugin` has the rest): the plugin's calls
//! are answered here, on the interface thread. The window opens from the plugin and only hides when it is closed. The
//! project is kept in the other program's song, so nothing asks to save it.

use std::path::PathBuf;

use os_engine::PlayMode;
pub use os_session::as_plugin::{ARG, Guest};
use os_session::as_plugin::{Call, Host, Saved, Status, set_format};
use os_session::transport::{Follow, Route};

use crate::app::{App, ProjectOrigin};
use crate::prefs;

/// Tells the plugin where this program is, in the user folder: each start of Lemon Studio by itself writes it, so of
/// several copies (a stable one and a nightly) the plugin plays the one used last.
pub fn remember_program() {
    #[cfg(target_os = "linux")]
    let program = crate::desktop_entry::appimage().filter(|p| p.is_file()).or_else(|| std::env::current_exe().ok());
    #[cfg(not(target_os = "linux"))]
    let program = std::env::current_exe().ok();
    // Not a place that is gone tomorrow: a disk image, macOS's read-only copy.
    #[cfg(target_os = "macos")]
    let program = program.filter(|p| !crate::mac_install::misplaced(p));
    let (Some(program), Some(file)) = (program, os_paths::user_file(os_paths::PROGRAM_FILE)) else { return };
    let text = program.to_string_lossy();
    if std::fs::read_to_string(&file).is_ok_and(|t| t == text) {
        return;
    }
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(file, text.as_bytes());
}

/// The links to the plugin that started this process (`args`: what follows [`ARG`]). Its rate is the output's from here
/// on, before anything asks.
pub fn join(args: &[String]) -> Result<Host, String> {
    let host = os_session::as_plugin::open(args)?;
    set_format(host.first.0);
    Ok(host)
}

/// A file for a project on its way from or to the other program.
fn passing_file() -> PathBuf {
    std::env::temp_dir().join(format!("lemonstudio-plugin-{}.lemon", std::process::id()))
}

impl App {
    /// From here on this is a plugin in `host`'s program, with the project its song has (none: a new one).
    pub fn play_in_host(&mut self, host: Host, wake: fn()) {
        let guest = Guest::new(host, &mut self.state.session, wake);
        let saved = guest.saved.clone();
        self.guest = Some(guest);
        if !self.load_saved(&saved) {
            self.startup_project();
        }
    }

    fn load_saved(&mut self, saved: &Saved) -> bool {
        if saved.project.is_empty() {
            return false;
        }
        let file = passing_file();
        if let Err(e) = std::fs::write(&file, &saved.project) {
            self.state.message = Some(os_lang::tr!("Could not open the project in the host's song: {}", e));
            return false;
        }
        let path = (!saved.path.is_empty()).then(|| PathBuf::from(&saved.path));
        let opened = self.open_project_file(&file, ProjectOrigin::Backup(path));
        let _ = std::fs::remove_file(&file);
        if let (true, Some(g)) = (opened, &mut self.guest) {
            g.saved = saved.clone();
        }
        opened
    }

    /// The project as the other program's song keeps it; as it was last, while it cannot be written (it is loading).
    fn saved_for_host(&mut self) -> Saved {
        let file = passing_file();
        let written = self.write_copy(file.clone(), &mut |_| {}, crate::project_io::WriteKind::Backup);
        if let Some(Ok(())) = written
            && let Ok(project) = std::fs::read(&file)
        {
            let path = self.state.session.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
            if let Some(g) = &mut self.guest {
                g.saved = Saved { path, project };
            }
        } else if let Some(Err(e)) = written {
            self.state.message = Some(os_lang::tr!("The project could not be saved in the host's song: {}", e));
        }
        let _ = std::fs::remove_file(&file);
        self.guest.as_ref().map(|g| g.saved.clone()).unwrap_or_default()
    }

    /// The plugin's calls, and what the other program's clock and MIDI channels play now: on every tick.
    pub(crate) fn guest_tick(&mut self) {
        while let Some((call, answer)) = self.guest.as_ref().and_then(Guest::take) {
            let data = self.guest_call(call);
            let _ = answer.send(data);
        }
        let Some(guest) = &self.guest else { return };
        if guest.gone() && !self.want_exit {
            // Nobody took the last changes: they go to a backup.
            if !guest.quit && self.unsaved() {
                let _ = self.write_backup(chrono::Local::now().naive_local());
            }
            self.want_exit = true;
            return;
        }
        let ses = &mut self.state.session;
        let ready = ses.loading.is_none();
        if ready {
            ses.sync_live();
            let settings = &ses.settings;
            let slave_tempo = settings.check(&prefs::SLAVE_TEMPO);
            let special = [&prefs::OMNI_CHANNEL, &prefs::MARKER_CHANNEL, &prefs::PERFORMANCE_CHANNEL, &prefs::MUTING_CHANNEL].map(|c| settings.number(c));
            // What is recorded or put in steps goes the way a keyboard's notes do.
            let writes = ses.rec.armed || crate::step_edit::on(settings);
            let (rows, selected) = (ses.project.channels.len(), self.state.selected_channel);
            let routes = std::array::from_fn(|ch| match guest.options.selected {
                _ if special.iter().any(|&s| s as usize == ch + 1) => Route::Device,
                true if writes => Route::Device,
                true => Route::Row(selected),
                false if ch < rows => Route::Row(ch),
                false => Route::None,
            });
            let ppq = ses.project.ppq.max(1);
            let bar = f64::from(ses.project.bar_ticks()) / f64::from(ppq);
            let mode = if ses.song_mode() { PlayMode::Song } else { PlayMode::Pattern(ses.pattern()) };
            ses.transport.host_follow(&Follow { mode, ppq, slave_tempo, ahead: f64::from(guest.options.offset) * bar, routes });
            // The project shows the tempo it plays at.
            if slave_tempo && !ses.transport.playing()
                && let Some(t) = guest.tempo()
                && crate::midi_play::ext_tempo_in(ses, t)
            {
                self.invalidate();
            }
        }
        // After the transport has the project: an export in the other program starts then.
        if let Some(g) = &self.guest {
            g.set_ready(ready);
        }
    }

    fn guest_call(&mut self, call: Call) -> Vec<u8> {
        match call {
            Call::Start(..) => {}
            Call::Format(f) => {
                set_format(f);
                self.state.session.transport.reopen();
            }
            Call::Options(o) => {
                if let Some(g) = &mut self.guest {
                    g.options = o;
                }
            }
            Call::Show => {
                self.show = Some(true);
                if let Some(g) = &mut self.guest {
                    g.shown = true;
                }
            }
            Call::Save => return self.saved_for_host().to_bytes(),
            Call::Load(saved) => {
                self.state.session.live_synced = false;
                if let Some(g) = &self.guest {
                    g.set_ready(false);
                }
                self.load_saved(&saved);
            }
            Call::Status => {
                let (shown, loaded) = (self.guest.as_ref().is_some_and(|g| g.shown), self.state.session.loading.is_none());
                return Status { title: self.title(), shown, loaded }.to_bytes();
            }
            Call::Quit => {
                if let Some(g) = &mut self.guest {
                    g.quit = true;
                }
            }
        }
        Vec::new()
    }

    /// As a plugin: the window is closed, the project plays on.
    pub(crate) fn hide_window(&mut self) {
        if let Some(g) = &mut self.guest {
            g.shown = false;
            self.show = Some(false);
        }
    }

    /// Whether the main window is to be shown (`true`) or hidden now.
    pub fn take_shown(&mut self) -> Option<bool> {
        self.show.take()
    }

    pub fn running_as_plugin(&self) -> bool {
        self.guest.is_some()
    }

    /// Running as a plugin with its window closed.
    pub fn window_hidden(&self) -> bool {
        self.guest.as_ref().is_some_and(|g| !g.shown)
    }
}
