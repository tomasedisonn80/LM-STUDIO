// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The bridge process: loads one plugin file, holds one instance, and serves the host's calls on it until the host lets
//! it go or ends.
//!
//! The main thread serves the control link and, between calls, does what the app's UI thread does for a plugin of its
//! own (`Plugin::idle`, the editor's run loop, window messages), telling the host what changed. A second thread serves
//! the audio link.

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use os_host::{Format, Library, Plugin, SharedPlugin};

use crate::link::{self, Gone, Link};
use crate::proto::{self, mode, op, About, Live, News, Status};
use crate::wire::{Reader, Writer};

/// What the program a bridge runs in brings.
#[derive(Clone, Copy)]
pub struct Hooks {
    /// Loads a plugin file (every format the program hosts).
    pub load: fn(&std::path::Path, Format) -> Result<Arc<dyn Library>, String>,
    /// Called once on the thread that processes: raise its priority.
    pub audio_thread: fn(),
    /// Runs the system's own event loop for a moment, where it has one that is neither the window messages nor the
    /// plugins' run loop (macOS).
    pub pump: fn(),
}

/// How often the main thread looks after its plugin while the host is quiet: with an editor open, and without.
const TICK_OPEN: Duration = Duration::from_millis(10);
const TICK: Duration = Duration::from_millis(30);

/// The instance, once created; taken out when the host lets it go.
type Slot = Arc<Mutex<Option<SharedPlugin>>>;

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ends the process without running anything else: a plugin's clean-up code can crash, and nobody is left to care.
fn end(code: i32) -> ! {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
        TerminateProcess(GetCurrentProcess(), code as u32);
    }
    #[cfg(unix)]
    // SAFETY: ends this process.
    unsafe {
        libc::_exit(code)
    }
    #[allow(unreachable_code)]
    std::process::exit(code)
}

/// Runs the bridge; `args` are the program's arguments after [`crate::ARG`].
pub fn run(args: &[String], hooks: Hooks) -> ! {
    let links = match link::open(args) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{e}");
            end(2);
        }
    };
    let slot = Slot::default();
    let audio_slot = slot.clone();
    let audio = links.audio;
    std::thread::Builder::new()
        .name("bridge audio".into())
        .spawn(move || {
            (hooks.audio_thread)();
            serve_audio(&audio, &audio_slot);
        })
        .expect("the bridge's audio thread");
    let mut main = Main { hooks, slot, notify: links.notify, library: None, told: None, seen: None };
    let mut msg = Vec::new();
    loop {
        let wait = if main.library.is_none() { None } else { Some(if main.editor_open() { TICK_OPEN } else { TICK }) };
        match links.control.recv(&mut msg, wait) {
            Ok(()) => {
                let mut out = Writer::default();
                main.serve(&msg, &mut out);
                if links.control.send(&out.0).is_err() {
                    end(0);
                }
            }
            Err(Gone::Timeout) => {}
            // The host ended.
            Err(Gone::Peer) => end(0),
        }
        main.tick();
    }
}

struct Main {
    hooks: Hooks,
    slot: Slot,
    notify: Link,
    library: Option<Arc<dyn Library>>,
    /// The status the host has.
    told: Option<Status>,
    /// The instance's attention count when last looked after.
    seen: Option<u64>,
}

impl Main {
    fn plugin(&self) -> Option<SharedPlugin> {
        lock(&self.slot).clone()
    }

    fn editor_open(&self) -> bool {
        self.told.as_ref().is_some_and(|s| s.has(proto::flag::EDITOR_OPEN))
    }

    /// Looks after the instance and tells the host what it did by itself.
    fn tick(&mut self) {
        #[cfg(unix)]
        os_host::runloop::dispatch();
        (self.hooks.pump)();
        let Some(p) = self.plugin() else { return };
        // Processing goes first: a busy instance is looked after on the next round.
        let Ok(mut p) = p.try_lock() else { return };
        let count = p.attention().map(|a| a.count());
        if count.is_none() || count != self.seen || self.editor_open() {
            self.seen = count;
            p.idle();
        }
        let news = News { status: Status::of(&*p), events: p.take_param_events(), automate: p.take_automation_requests(), state_changed: p.take_state_changed(), menu: p.take_menu() };
        drop(p);
        // The voices change with every block, which tells them itself.
        let same = self.told.as_ref().is_some_and(|t| {
            let live = Live { voices: news.status.live.voices, active: news.status.live.active, ..t.live };
            Status { live, ..t.clone() } == news.status
        });
        if same && news.events.is_empty() && news.automate.is_empty() && !news.state_changed && news.menu.is_none() {
            return;
        }
        let mut w = Writer::default();
        news.write(&mut w);
        self.told = Some(news.status);
        if self.notify.send(&w.0).and_then(|()| self.notify.recv(&mut Vec::new(), None)).is_err() {
            end(0);
        }
    }

    /// Answers one call.
    fn serve(&mut self, msg: &[u8], w: &mut Writer) {
        let mut r = Reader::new(msg);
        let r = &mut r;
        let call = r.u8();
        match call {
            op::BYE => {
                let p = lock(&self.slot).take();
                drop(p);
                end(0);
            }
            op::LOAD => {
                let (format, path) = (Format::parse(&r.str()), PathBuf::from(r.str()));
                match format.ok_or_else(|| "an unknown plugin format".to_string()).and_then(|f| (self.hooks.load)(&path, f)) {
                    Ok(lib) => {
                        w.bool(true);
                        w.list(lib.plugins(), proto::write_desc);
                        self.library = Some(lib);
                    }
                    Err(e) => {
                        w.bool(false);
                        w.str(&e);
                    }
                }
                return;
            }
            op::CREATE => {
                let id = r.str();
                match self.library.clone().ok_or_else(|| "nothing is loaded".to_string()).and_then(|l| l.create(&id)) {
                    Ok(p) => {
                        {
                            let g = lock(&p);
                            w.bool(true);
                            About::of(&*g).write(w);
                            Status::of(&*g).write(w);
                        }
                        *lock(&self.slot) = Some(p);
                    }
                    Err(e) => {
                        w.bool(false);
                        w.str(&e);
                    }
                }
                return;
            }
            _ => {}
        }
        let Some(p) = self.plugin() else { return };
        let mut p = lock(&p);
        // Every answer leads with the status after the call.
        let mut out = Writer::default();
        self.call(call, r, &mut *p, &mut out);
        let status = Status::of(&*p);
        status.write(w);
        w.0.append(&mut out.0);
        self.told = Some(status);
    }

    fn call(&mut self, call: u8, r: &mut Reader, p: &mut dyn Plugin, w: &mut Writer) {
        match call {
            op::ACTIVATE => {
                let ok = p.activate(r.u32());
                w.bool(ok);
            }
            op::RESET | op::RESET_FX => {
                proto::run_commands(r.bytes(), p);
                if call == op::RESET { p.reset() } else { p.reset_fx() }
            }
            op::SAVE | op::SAVE_NOW => {
                let s = if call == op::SAVE { p.save_state() } else { p.save_state_now() };
                w.opt(s.as_deref(), |w, s| w.bytes(s));
            }
            op::LOAD_STATE => {
                let ok = p.load_state(r.bytes());
                w.bool(ok);
            }
            op::PARAMS => proto::write_params(w, p),
            op::PARAM_VALUES => {
                let ids = r.list(|r| r.u32());
                w.list(&p.param_values(&ids), |w, v| w.opt(*v, Writer::f64));
            }
            op::PARAM_TEXT => {
                let t = p.param_text(r.u32(), r.f64());
                w.opt(t.as_deref(), |w, t| w.str(t));
            }
            op::SET_PARAM => {
                let ok = p.set_param(r.u32(), r.f64());
                w.bool(ok);
            }
            op::OPEN_EDITOR => {
                let (parent, scale) = (r.u64(), r.f32());
                match p.open_editor(parent as usize as *mut c_void, scale) {
                    Ok((a, b)) => {
                        w.bool(true);
                        w.u32(a);
                        w.u32(b);
                    }
                    Err(e) => {
                        w.bool(false);
                        w.str(&e);
                    }
                }
            }
            op::CLOSE_EDITOR => p.close_editor(),
            op::MENU_DONE => {
                let (id, pick) = (r.u64(), r.opt(|r| r.u32() as usize));
                p.menu_done(id, pick);
            }
            op::OFFLINE => p.set_offline(r.bool()),
            op::START_PARAM => {
                let ok = p.use_start_param(&r.str());
                w.bool(ok);
            }
            op::CAPTURE_NOTES => p.capture_notes(r.bool()),
            op::TAKE_NOTES => proto::write_notes(w, &p.take_notes_out()),
            op::CAPTURE_OUTPUT => {
                let ok = p.capture_note_output(r.bool());
                w.bool(ok);
            }
            _ => {}
        }
    }
}

/// The buffers a processing thread keeps between blocks.
#[derive(Default)]
struct Buffers {
    left: Vec<f32>,
    right: Vec<f32>,
    extra: Vec<f32>,
    keys: Vec<f32>,
    notes: Vec<os_engine::NoteOutput>,
    midi: Vec<os_engine::MidiOutput>,
}

fn serve_audio(link: &Link, slot: &Slot) {
    let (mut msg, mut w, mut b) = (Vec::new(), Writer::default(), Buffers::default());
    loop {
        if link.recv(&mut msg, None).is_err() {
            // The main thread sees the host's end too, and ends the process.
            return;
        }
        w.0.clear();
        let p = lock(slot).clone();
        if let Some(p) = p {
            process(&msg, &mut *lock(&p), &mut w, &mut b);
        }
        if link.send(&w.0).is_err() {
            return;
        }
    }
}

/// Runs one block: the commands gathered for it, then the plugin. The answer is empty when the message is damaged.
fn process(msg: &[u8], p: &mut dyn Plugin, w: &mut Writer, b: &mut Buffers) {
    let mut r = Reader::new(msg);
    let (mode, rate, n, extra, capture) = (r.u8(), r.u32(), r.u32() as usize, r.u32() as usize, r.bool());
    let commands = r.bytes();
    let keys: Vec<bool> = r.list(|r| r.bool());
    let fx = mode >= mode::FX;
    let sent = if fx { 2 + 2 * keys.iter().filter(|k| **k).count() } else { 0 };
    if r.bad || !r.has_samples(n.saturating_mul(sent)) || n > 1 << 20 || extra > 1 << 26 {
        return;
    }
    for v in [&mut b.left, &mut b.right] {
        v.clear();
        v.resize(n, 0.0);
    }
    b.extra.clear();
    b.extra.resize(extra, 0.0);
    if fx {
        r.samples(&mut b.left);
        r.samples(&mut b.right);
        b.keys.clear();
        b.keys.resize(n * (sent - 2), 0.0);
        r.samples(&mut b.keys);
    }
    proto::run_commands(commands, p);
    let (left, right, extra) = (&mut b.left[..], &mut b.right[..], &mut b.extra[..]);
    let mut pairs = b.keys.chunks_exact((2 * n).max(1)).map(|k| k.split_at(n));
    let produced = match mode {
        mode::PLAY => {
            p.process(rate, left, right);
            true
        }
        mode::PLAY_EXTRA => {
            p.process_extra(rate, left, right, extra);
            true
        }
        mode::PLAY_CHECKED => p.process_checked(rate, left, right, extra),
        mode::FX_KEYED if keys == [true] && n > 0 => {
            p.process_fx_keyed(rate, left, right, pairs.next().expect("the key's samples"));
            true
        }
        mode::FX_BUSES => {
            let inputs: Vec<_> = keys.iter().map(|k| if *k { pairs.next() } else { None }).collect();
            p.process_fx_buses(rate, left, right, &inputs, extra)
        }
        _ => {
            p.process_fx(rate, left, right);
            true
        }
    };
    w.opt(p.stopped(), Writer::u32);
    Live::of(p).write(w);
    b.notes.clear();
    b.midi.clear();
    let going = capture && p.drain_note_output(&mut b.notes);
    if capture {
        p.drain_midi_output(&mut b.midi);
    }
    w.bool(going);
    proto::write_notes(w, &b.notes);
    proto::write_midi(w, &b.midi);
    w.bool(produced);
    if produced || fx {
        w.samples(left);
        w.samples(right);
        w.samples(extra);
    }
}
