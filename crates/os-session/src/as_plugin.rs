// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio runs as a plugin: a small plugin in another program started this process (`os_bridge::studio`) and plays
//! what it renders. One thread here renders that program's blocks (`transport::HostPlayer`), another takes the
//! plugin's calls and hands them to the interface thread (`Guest::take`).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, channel, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub use os_bridge::studio::{ARG, Call, Format, Host, Options, Saved, Status, open};

use crate::device::host_out;
use crate::transport::HostTime;

/// The longest an export in the other program waits for the project to load.
const LOADING: Duration = Duration::from_secs(120);
/// The name its MIDI goes by in the MIDI settings and in links to controllers.
pub const DEVICE: &str = "Host";

/// Whether `d` is the plugin (`plugins/lemon-studio`), in either version.
pub(crate) fn is_it(d: &os_host::Descriptor) -> bool {
    d.vendor == "Lemon Studio" && matches!(d.name.as_str(), "Lemon Studio" | "Lemon Studio Multi")
}

#[derive(Default)]
struct Shared {
    /// The project has loaded and its playback knows it.
    ready: Mutex<bool>,
    told: Condvar,
    gone: AtomicBool,
    /// The other program's tempo in the last block (0: none).
    tempo: Mutex<f64>,
}

/// The program that Lemon Studio is a plugin in, for the interface thread.
pub struct Guest {
    calls: Receiver<(Call, SyncSender<Vec<u8>>)>,
    shared: Arc<Shared>,
    pub options: Options,
    /// The project as it was given to the other program last.
    pub saved: Saved,
    /// It said goodbye; not so when it crashed or was ended.
    pub quit: bool,
    /// Whether the main window shows. The user closes it; the plugin opens it again.
    pub shown: bool,
}

/// Opens the output into the other program: before the transport or a plugin asks for the rate.
pub fn set_format(f: Format) {
    host_out::set(host_out::Config { rate: f.rate, block: f.block, pairs: f.pairs as usize });
}

impl Guest {
    /// Starts serving `host`: the session's transport plays into it, and what it sends that no channel plays arrives as
    /// a MIDI device's (`DEVICE`). The session is the process's own for good.
    pub fn new(host: Host, session: &mut crate::session::Session, wake: fn()) -> Guest {
        let Host { mut calls, mut blocks, first: (_, options, saved) } = host;
        let shared = Arc::new(Shared::default());
        session.midi = crate::midi_in::MidiIn::hosted(wake, DEVICE);
        let midi = session.midi.sender(DEVICE);
        let mut player = session.transport.join_host();
        let s = shared.clone();
        let audio = move || {
            crate::transport::raise_bridge_priority();
            let mut mix = Vec::new();
            loop {
                let pairs = host_out::config().map_or(1, |c| c.pairs);
                let served = blocks.serve(pairs, &mut mix, |time, notes, out| {
                    if let Ok(mut t) = s.tempo.lock() {
                        *t = time.tempo;
                    }
                    if time.offline && let Ok(ready) = s.ready.lock() {
                        let _ = s.told.wait_timeout_while(ready, LOADING, |r| !*r && !s.gone.load(Ordering::Acquire));
                    }
                    let time = HostTime { playing: time.playing, beats: time.beats, tempo: time.tempo, offline: time.offline };
                    player.block(time, notes, out, 2 * pairs, &midi);
                });
                if served.is_err() {
                    return;
                }
            }
        };
        let (tx, rx) = channel();
        let s = shared.clone();
        let control = move || {
            while let Ok(call) = calls.next() {
                let Some(call) = call else { continue };
                let (answer, answered) = sync_channel::<Vec<u8>>(1);
                if tx.send((call, answer)).is_err() {
                    break;
                }
                wake();
                // The interface thread may drop a call unanswered: the plugin still gets an answer.
                let data = answered.recv().unwrap_or_default();
                if calls.answer(&data).is_err() {
                    break;
                }
            }
            s.gone.store(true, Ordering::Release);
            s.told.notify_all();
            wake();
        };
        let spawn = |name: &str, f: Box<dyn FnOnce() + Send>| std::thread::Builder::new().name(name.into()).spawn(f).expect("spawn a thread");
        spawn("host-audio", Box::new(audio));
        spawn("host-calls", Box::new(control));
        Guest { calls: rx, shared, options, saved, quit: false, shown: false }
    }

    /// The plugin's next call and where its answer goes.
    pub fn take(&self) -> Option<(Call, SyncSender<Vec<u8>>)> {
        self.calls.try_recv().ok()
    }

    /// The plugin or its program is gone.
    pub fn gone(&self) -> bool {
        self.quit || self.shared.gone.load(Ordering::Acquire)
    }

    /// Whether the project can play: an export in the other program waits until it can.
    pub fn set_ready(&self, on: bool) {
        if let Ok(mut r) = self.shared.ready.lock()
            && *r != on
        {
            *r = on;
            self.shared.told.notify_all();
        }
    }

    pub fn tempo(&self) -> Option<f64> {
        self.shared.tempo.lock().ok().map(|t| *t).filter(|t| *t > 0.0)
    }
}
