// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The host's side of the bridge: a [`Library`] whose instances live in bridge processes, one each.
//!
//! A bridge that ends, or does not answer in time, stops only its instance: an instrument then plays silence, an effect
//! passes the sound through, and the project keeps the last state it had (`os_host::Guarded` around it does that, as
//! for a plugin that crashed in this process).

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsString};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use os_engine::{EffectInput, MidiOutput, NoteLevels, NoteOutput, NoteOutputPort, TransportInfo};
use os_host::{guard, Attention, Descriptor, Format, HostedEffect, Instrument, Library, Menu, ParamEvent, ParamInfo, Plugin, SharedPlugin};

use crate::link::{self, Gone, Link, Links};
use crate::proto::{self, cmd, flag, mode, op, About, News, Param, Status};
use crate::wire::{Reader, Writer};

/// How long a bridge may take before it counts as hung: loading a file and creating an instance (sample libraries),
/// other calls, and a block (an export has no deadline to keep, so its blocks get as long as a call).
const LOAD_TIMEOUT: Duration = Duration::from_secs(120);
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
const BLOCK_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a look (a value, a text) may take. A plugin showing a dialog of its own answers nothing meanwhile: that is
/// no reason to stop it, nor to hold up Lemon Studio.
const LOOK_TIMEOUT: Duration = Duration::from_millis(500);
/// How long the list of parameters is answered from the copy here.
const PARAMS_FRESH: Duration = Duration::from_secs(1);
/// How long a bridge let go may take to end by itself.
const END_TIMEOUT: Duration = Duration::from_secs(10);

/// A program that is a bridge when started with `args` and [`crate::ARG`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub file: PathBuf,
    pub args: Vec<OsString>,
}

impl Program {
    /// This very program (it serves [`crate::ARG`]).
    pub fn own() -> Option<Program> {
        Some(Program { file: std::env::current_exe().ok()?, args: Vec::new() })
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A link's calling end: one request at a time, each with its answer. An answer that came too late is thrown away
/// before the next request.
struct Caller {
    link: Link,
    owed: Cell<bool>,
}

impl Caller {
    fn new(link: Link) -> Caller {
        Caller { link, owed: Cell::new(false) }
    }

    fn call(&self, msg: &[u8], out: &mut Vec<u8>, timeout: Duration, pump: bool) -> Result<(), Gone> {
        let recv = |out: &mut Vec<u8>, t| if pump { self.link.recv_pumping(out, Some(t)) } else { self.link.recv(out, Some(t)) };
        if self.owed.get() {
            // A look does not wait again for an instance known to be busy.
            recv(out, if timeout <= LOOK_TIMEOUT { Duration::ZERO } else { timeout })?;
            self.owed.set(false);
        }
        self.link.send(msg)?;
        self.owed.set(true);
        recv(out, timeout)?;
        self.owed.set(false);
        Ok(())
    }
}

/// What the instance's calls and its listening thread share.
struct Shared {
    child: Arc<Mutex<Child>>,
    news: Mutex<Vec<News>>,
    attention: Arc<Attention>,
    /// The plugin wants a block though it is silent (`HostedEffect::process_requested_fx`).
    requested: AtomicBool,
    /// The bridge is gone, or let go.
    gone: AtomicBool,
    /// Why (an exception code), once known.
    code: AtomicU32,
}

impl Shared {
    /// Stops the instance because of `code`; the first reason stays.
    fn stop(&self, code: u32) {
        let _ = self.code.compare_exchange(0, code.max(1), Ordering::AcqRel, Ordering::Acquire);
        self.gone.store(true, Ordering::Release);
        let _ = lock(&self.child).kill();
        self.attention.raise();
        os_host::wake();
    }

    /// Listens to the bridge until it ends, then sees the process off and learns why it ended.
    fn listen(&self, link: &Link) {
        let mut msg = Vec::new();
        while link.recv(&mut msg, None).is_ok() {
            let news = News::read(&mut Reader::new(&msg));
            self.requested.store(news.status.live.requested, Ordering::Release);
            lock(&self.news).push(news);
            if link.send(&[]).is_err() {
                break;
            }
            self.attention.raise();
            os_host::wake();
        }
        let end = Instant::now() + END_TIMEOUT;
        let status = loop {
            let mut child = lock(&self.child);
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if Instant::now() < end => {}
                _ => {
                    let _ = child.kill();
                    break child.wait().ok();
                }
            }
            drop(child);
            std::thread::sleep(Duration::from_millis(2));
        };
        self.stop(status.and_then(link::crash_code).unwrap_or(guard::PROCESS_ENDED));
    }
}

/// A started bridge with its file loaded, and no instance yet.
struct Bridge {
    control: Caller,
    audio: Caller,
    shared: Arc<Shared>,
}

impl Bridge {
    fn start(program: &Program) -> Result<Bridge, String> {
        let mut cmd = Command::new(&program.file);
        cmd.args(&program.args).arg(crate::ARG).stdin(Stdio::null()).stdout(Stdio::null());
        if !os_host::debug() {
            cmd.stderr(Stdio::null());
        }
        let (Links { control, audio, notify }, child) = link::spawn(cmd)?;
        let shared = Arc::new(Shared {
            child,
            news: Mutex::default(),
            attention: Arc::default(),
            requested: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            code: AtomicU32::new(0),
        });
        let listener = shared.clone();
        std::thread::Builder::new().name("plugin bridge".into()).spawn(move || listener.listen(&notify)).map_err(|e| e.to_string())?;
        Ok(Bridge { control: Caller::new(control), audio: Caller::new(audio), shared })
    }

    /// A call whose answer is "ok" and more, or why not.
    fn ask(&self, w: &Writer) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        if let Err(g) = self.control.call(&w.0, &mut out, LOAD_TIMEOUT, true) {
            self.shared.stop_for(g);
            return Err(match g {
                Gone::Timeout => "the plugin did not answer".to_string(),
                Gone::Peer => format!("the plugin's process stopped after {}", guard::describe(self.shared.wait_code())),
            });
        }
        let mut r = Reader::new(&out);
        if r.bool() {
            out.remove(0);
            return Ok(out);
        }
        Err(r.str())
    }

    fn load(program: &Program, path: &Path, format: Format) -> Result<(Bridge, Vec<Descriptor>), String> {
        let b = Bridge::start(program)?;
        let mut w = Writer::default();
        w.u8(op::LOAD);
        w.str(format.as_str());
        w.str(&path.to_string_lossy());
        let out = b.ask(&w)?;
        let plugins = Reader::new(&out).list(|r| proto::read_desc(r, format, path));
        Ok((b, plugins))
    }
}

impl Shared {
    fn stop_for(&self, g: Gone) {
        match g {
            Gone::Timeout => self.stop(guard::HUNG),
            // The listening thread learns why.
            Gone::Peer => self.gone.store(true, Ordering::Release),
        }
    }

    /// Why the bridge is gone, waiting a moment for the listening thread to learn it.
    fn wait_code(&self) -> u32 {
        for _ in 0..200 {
            match self.code.load(Ordering::Acquire) {
                0 => std::thread::sleep(Duration::from_millis(2)),
                c => return c,
            }
        }
        guard::PROCESS_ENDED
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        // An instance that owes an answer cannot be asked to go: it is ended.
        if self.shared.gone.swap(true, Ordering::AcqRel) || self.control.owed.get() || self.control.link.send(&[op::BYE]).is_err() {
            let _ = lock(&self.shared.child).kill();
        }
    }
}

/// A plugin file loaded by a bridge program.
pub struct BridgedLibrary {
    program: Program,
    path: PathBuf,
    format: Format,
    plugins: Vec<Descriptor>,
    /// The bridge that listed the file, given to the first instance.
    spare: Mutex<Option<Bridge>>,
}

impl BridgedLibrary {
    /// Starts a bridge on plugin file `path` and lists its plugins.
    pub fn load(program: Program, path: &Path, format: Format) -> Result<Arc<BridgedLibrary>, String> {
        let (bridge, plugins) = Bridge::load(&program, path, format)?;
        Ok(Arc::new(BridgedLibrary { program, path: path.to_path_buf(), format, plugins, spare: Mutex::new(Some(bridge)) }))
    }

    /// A file whose plugins are known from the last scan: nothing starts until an instance is created.
    pub fn known(program: Program, path: &Path, format: Format, plugins: Vec<Descriptor>) -> Arc<BridgedLibrary> {
        Arc::new(BridgedLibrary { program, path: path.to_path_buf(), format, plugins, spare: Mutex::new(None) })
    }
}

impl Library for BridgedLibrary {
    fn path(&self) -> &Path {
        &self.path
    }

    fn plugins(&self) -> &[Descriptor] {
        &self.plugins
    }

    fn create(self: Arc<Self>, id: &str) -> Result<SharedPlugin, String> {
        let desc = self.plugins.iter().find(|d| d.id == id).ok_or("no such plugin")?.clone();
        let spare = lock(&self.spare).take().filter(|b| !b.shared.gone.load(Ordering::Acquire));
        let bridge = match spare {
            Some(b) => b,
            None => Bridge::load(&self.program, &self.path, self.format)?.0,
        };
        let mut w = Writer::default();
        w.u8(op::CREATE);
        w.str(id);
        let out = bridge.ask(&w)?;
        let mut r = Reader::new(&out);
        let (about, status) = (About::read(&mut r), Status::read(&mut r));
        let remote = Remote {
            desc,
            bridge,
            about,
            status: RefCell::new(status),
            params: RefCell::default(),
            commands: Writer::default(),
            msg: Writer::default(),
            answer: Vec::new(),
            events: Vec::new(),
            automate: Vec::new(),
            state_changed: false,
            menu: None,
            notes: Vec::new(),
            midi: Vec::new(),
            capture: false,
            going: false,
            offline: false,
        };
        Ok(os_host::share(remote, Arc::default()))
    }
}

/// An instance in a bridge process.
struct Remote {
    desc: Descriptor,
    bridge: Bridge,
    about: About,
    /// The instance's answers to the calls that only look, as it last told them.
    status: RefCell<Status>,
    params: RefCell<Option<(Instant, Vec<Param>)>>,
    /// What the engine told the instance since the last block.
    commands: Writer,
    msg: Writer,
    answer: Vec<u8>,
    events: Vec<ParamEvent>,
    automate: Vec<u32>,
    state_changed: bool,
    menu: Option<Menu>,
    /// Notes and messages the last blocks put out, while captured; `going` as `drain_note_output` answered.
    notes: Vec<NoteOutput>,
    midi: Vec<MidiOutput>,
    capture: bool,
    going: bool,
    offline: bool,
}

impl Remote {
    fn gone(&self) -> bool {
        self.bridge.shared.gone.load(Ordering::Acquire)
    }

    /// Makes control call `op` with what `f` writes; the answer's own part, `None` when there is none.
    fn control(&self, op: u8, timeout: Duration, f: impl FnOnce(&mut Writer)) -> Option<Vec<u8>> {
        if self.gone() {
            return None;
        }
        let (mut w, mut out) = (Writer::default(), Vec::new());
        w.u8(op);
        f(&mut w);
        match self.bridge.control.call(&w.0, &mut out, timeout, true) {
            Ok(()) => {}
            Err(Gone::Timeout) if timeout <= LOOK_TIMEOUT => return None,
            Err(g) => {
                self.bridge.shared.stop_for(g);
                return None;
            }
        }
        let mut r = Reader::new(&out);
        let status = Status::read(&mut r);
        if r.bad {
            self.bridge.shared.stop(guard::PROCESS_ENDED);
            return None;
        }
        self.take_status(status);
        Some(r.rest().to_vec())
    }

    fn call(&self, op: u8, f: impl FnOnce(&mut Writer)) -> Option<Vec<u8>> {
        self.control(op, CALL_TIMEOUT, f)
    }

    fn look(&self, op: u8, f: impl FnOnce(&mut Writer)) -> Option<Vec<u8>> {
        self.control(op, LOOK_TIMEOUT, f)
    }

    fn yes(answer: Option<Vec<u8>>) -> bool {
        answer.is_some_and(|a| Reader::new(&a).bool())
    }

    fn take_status(&self, s: Status) {
        self.bridge.shared.requested.store(s.live.requested, Ordering::Release);
        if let Some(code) = s.stopped {
            // The guard in the bridge caught a crash: the process is of no more use.
            self.bridge.shared.stop(code);
        }
        *self.status.borrow_mut() = s;
    }

    fn flag(&self, f: u32) -> bool {
        self.status.borrow().has(f)
    }

    /// The parameters, asked for again when `fresh` and the copy is old.
    fn with_params<R>(&self, fresh: bool, f: impl FnOnce(&[Param]) -> R) -> R {
        let old = self.params.borrow().as_ref().is_none_or(|(t, _)| fresh && t.elapsed() > PARAMS_FRESH);
        if old {
            if let Some(a) = self.look(op::PARAMS, |_| {}) {
                *self.params.borrow_mut() = Some((Instant::now(), proto::read_params(&mut Reader::new(&a))));
            }
        }
        f(self.params.borrow().as_ref().map_or(&[], |p| &p.1))
    }

    fn tell(&mut self, tag: u8, offset: u32) -> &mut Writer {
        // Commands no block will ever take (a stopped instance).
        if self.gone() {
            self.commands.0.clear();
        }
        self.commands.u8(tag);
        self.commands.u32(offset);
        &mut self.commands
    }

    /// Runs one block in the bridge. `false`: it gave nothing, and the buffers are as they were.
    fn block(&mut self, mode: u8, rate: u32, left: &mut [f32], right: &mut [f32], keys: &[Option<EffectInput<'_>>], extra: &mut [f32]) -> bool {
        if self.gone() {
            self.commands.0.clear();
            return false;
        }
        let n = left.len();
        let w = &mut self.msg;
        w.0.clear();
        w.u8(mode);
        w.u32(rate);
        w.u32(n as u32);
        w.u32(extra.len() as u32);
        w.bool(self.capture);
        w.bytes(&self.commands.0);
        self.commands.0.clear();
        w.list(keys, |w, k| w.bool(k.is_some()));
        if mode >= mode::FX {
            w.samples(left);
            w.samples(right);
            for (l, r) in keys.iter().flatten() {
                w.samples(l);
                w.samples(r);
            }
        }
        let timeout = if self.offline { CALL_TIMEOUT } else { BLOCK_TIMEOUT };
        if let Err(g) = self.bridge.audio.call(&self.msg.0, &mut self.answer, timeout, false) {
            self.bridge.shared.stop_for(g);
            return false;
        }
        let mut r = Reader::new(&self.answer);
        let stopped = r.opt(|r| r.u32());
        let live = proto::Live::read(&mut r);
        let going = r.bool();
        let (notes, midi) = (proto::read_notes(&mut r), proto::read_midi(&mut r));
        let produced = r.bool();
        if r.bad || stopped.is_some() {
            self.bridge.shared.stop(stopped.unwrap_or(guard::PROCESS_ENDED));
            return false;
        }
        self.bridge.shared.requested.store(live.requested, Ordering::Release);
        self.status.get_mut().live = live;
        self.going = going;
        self.notes.extend(notes);
        self.midi.extend(midi);
        if !(produced || mode >= mode::FX) || !r.has_samples(2 * n + extra.len()) {
            return false;
        }
        r.samples(left);
        r.samples(right);
        r.samples(extra);
        produced
    }
}

fn silence(buffers: [&mut [f32]; 3]) {
    buffers.into_iter().for_each(|b| b.fill(0.0));
}

impl Instrument for Remote {
    fn note_on(&mut self, offset: u32, key: u8, velocity: f32) {
        let w = self.tell(cmd::NOTE_ON, offset);
        w.u8(key);
        w.f32(velocity);
    }
    fn note_off(&mut self, offset: u32, key: u8) {
        self.tell(cmd::NOTE_OFF, offset).u8(key);
    }
    fn note_release(&mut self, offset: u32, key: u8, velocity: u8) {
        let w = self.tell(cmd::NOTE_RELEASE, offset);
        w.u8(key);
        w.u8(velocity);
    }
    fn scheduled_note_off(&mut self, offset: u32, key: u8, velocity: Option<u8>, id: u32) {
        let w = self.tell(cmd::SCHEDULED_OFF, offset);
        w.u8(key);
        w.opt(velocity, Writer::u8);
        w.u32(id);
    }
    fn note_on_from(&mut self, offset: u32, key: u8, velocity: f32, start: f32) {
        let w = self.tell(cmd::NOTE_ON_FROM, offset);
        w.u8(key);
        w.f32(velocity);
        w.f32(start);
    }
    fn note_start(&mut self, offset: u32, key: u8, velocity: f32, start: f32, levels: NoteLevels) {
        let w = self.tell(cmd::NOTE_START, offset);
        w.u8(key);
        w.f32(velocity);
        w.f32(start);
        proto::write_levels(w, &levels);
    }
    fn scheduled_note_start(&mut self, offset: u32, key: u8, velocity: f32, start: f32, levels: NoteLevels, id: u32) {
        let w = self.tell(cmd::SCHEDULED_START, offset);
        w.u8(key);
        w.f32(velocity);
        w.f32(start);
        proto::write_levels(w, &levels);
        w.u32(id);
    }
    fn choke(&mut self, offset: u32, key: u8) {
        self.tell(cmd::CHOKE, offset).u8(key);
    }
    fn voice_start(&mut self, offset: u32, key: u8, velocity: f32, start: f32, end: f32, levels: NoteLevels, voice: u32) {
        let w = self.tell(cmd::VOICE_START, offset);
        w.u8(key);
        w.f32(velocity);
        w.f32(start);
        w.f32(end);
        proto::write_levels(w, &levels);
        w.u32(voice);
    }
    fn voice_ends(&self) -> bool {
        self.flag(flag::VOICE_ENDS)
    }
    fn voice_gains(&self) -> bool {
        self.flag(flag::VOICE_GAINS)
    }
    fn voice_gain(&mut self, offset: u32, voice: u32, gain: f32) {
        let w = self.tell(cmd::VOICE_GAIN, offset);
        w.u32(voice);
        w.f32(gain);
    }
    fn voice_choke(&mut self, offset: u32, key: u8, voice: u32) {
        let w = self.tell(cmd::VOICE_CHOKE, offset);
        w.u8(key);
        w.u32(voice);
    }
    fn tune(&mut self, offset: u32, key: u8, semitones: f32) {
        let w = self.tell(cmd::TUNE, offset);
        w.u8(key);
        w.f32(semitones);
    }
    fn tunes_scheduled(&self) -> bool {
        self.flag(flag::TUNES_SCHEDULED)
    }
    fn tune_scheduled(&mut self, offset: u32, key: u8, semitones: f32, id: u32) {
        let w = self.tell(cmd::TUNE_SCHEDULED, offset);
        w.u8(key);
        w.f32(semitones);
        w.u32(id);
    }
    fn set_bend_range(&mut self, semitones: u32) {
        self.tell(cmd::BEND_RANGE, semitones);
    }
    fn takes_tuning(&self) -> bool {
        self.flag(flag::TAKES_TUNING)
    }
    fn tunes_by_bend(&self) -> bool {
        self.flag(flag::TUNES_BY_BEND)
    }
    fn process(&mut self, rate: u32, left: &mut [f32], right: &mut [f32]) {
        if !self.block(mode::PLAY, rate, left, right, &[], &mut []) {
            silence([left, right, &mut []]);
        }
    }
    fn extra_outputs(&self) -> usize {
        self.status.borrow().extra_outputs as usize
    }
    fn process_extra(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], extra: &mut [f32]) {
        if !self.block(mode::PLAY_EXTRA, rate, left, right, &[], extra) {
            silence([left, right, extra]);
        }
    }
    fn process_checked(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], extra: &mut [f32]) -> bool {
        self.block(mode::PLAY_CHECKED, rate, left, right, &[], extra)
    }
    fn note_only(&self) -> bool {
        self.flag(flag::NOTE_ONLY)
    }
    fn active(&self) -> bool {
        !self.gone() && self.status.borrow().live.active
    }
    fn voices(&self) -> usize {
        if self.gone() { 0 } else { self.status.borrow().live.voices as usize }
    }
    fn reset(&mut self) {
        let commands = std::mem::take(&mut self.commands.0);
        self.call(op::RESET, |w| w.bytes(&commands));
        self.notes.clear();
        self.midi.clear();
    }
    fn param(&mut self, offset: u32, index: u32, value: f64) {
        let w = self.tell(cmd::PARAM, offset);
        w.u32(index);
        w.f64(value);
    }
    fn param_range(&self, index: usize) -> Option<(f64, f64)> {
        self.with_params(false, |p| p.get(index).and_then(|p| p.range))
    }
    fn tick_params(&self) -> bool {
        self.flag(flag::TICK_PARAMS)
    }
    fn transport(&mut self, info: &TransportInfo) {
        proto::write_transport(self.tell(cmd::TRANSPORT, 0), info);
    }
    fn midi(&mut self, offset: u32, bytes: [u8; 3]) {
        let w = self.tell(cmd::MIDI, offset);
        bytes.iter().for_each(|b| w.u8(*b));
    }
    fn note_output_ports(&self) -> Vec<NoteOutputPort> {
        self.about.note_ports.clone()
    }
    fn capture_note_output(&mut self, enabled: bool) -> bool {
        let has = Self::yes(self.call(op::CAPTURE_OUTPUT, |w| w.bool(enabled)));
        self.capture = enabled && has;
        self.going = self.capture;
        self.notes.clear();
        self.midi.clear();
        has
    }
    fn drain_note_output(&mut self, events: &mut Vec<NoteOutput>) -> bool {
        events.append(&mut self.notes);
        self.going && !self.gone()
    }
    fn drain_midi_output(&mut self, events: &mut Vec<MidiOutput>) {
        events.append(&mut self.midi);
    }
}

impl HostedEffect for Remote {
    fn process_requested_fx(&self) -> bool {
        !self.gone() && self.bridge.shared.requested.load(Ordering::Acquire)
    }
    fn process_fx(&mut self, rate: u32, left: &mut [f32], right: &mut [f32]) {
        self.block(mode::FX, rate, left, right, &[], &mut []);
    }
    fn process_fx_keyed(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], key: (&[f32], &[f32])) {
        self.block(mode::FX_KEYED, rate, left, right, &[Some(key)], &mut []);
    }
    fn key_from_main_fx(&self) -> bool {
        self.flag(flag::KEY_FROM_MAIN)
    }
    fn extra_outputs_fx(&self) -> usize {
        if self.gone() { 0 } else { self.status.borrow().extra_outputs_fx as usize }
    }
    fn process_fx_extra(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], key: Option<(&[f32], &[f32])>, extra: &mut [f32]) -> bool {
        self.block(mode::FX_BUSES, rate, left, right, &[key], extra)
    }
    fn process_fx_buses(&mut self, rate: u32, left: &mut [f32], right: &mut [f32], inputs: &[Option<EffectInput<'_>>], extra: &mut [f32]) -> bool {
        self.block(mode::FX_BUSES, rate, left, right, inputs, extra)
    }
    fn reset_fx(&mut self) {
        let commands = std::mem::take(&mut self.commands.0);
        self.call(op::RESET_FX, |w| w.bytes(&commands));
    }
    fn param_fx(&mut self, offset: u32, index: u32, value: f64) {
        let w = self.tell(cmd::PARAM_FX, offset);
        w.u32(index);
        w.f64(value);
    }
    fn param_range_fx(&self, index: usize) -> Option<(f64, f64)> {
        self.with_params(false, |p| p.get(index).and_then(|p| p.range_fx))
    }
    fn tick_params_fx(&self) -> bool {
        self.flag(flag::TICK_PARAMS_FX)
    }
    fn transport_fx(&mut self, info: &TransportInfo) {
        proto::write_transport(self.tell(cmd::TRANSPORT_FX, 0), info);
    }
}

impl Plugin for Remote {
    fn desc(&self) -> &Descriptor {
        &self.desc
    }
    fn help_url(&self) -> Option<String> {
        self.about.help.clone()
    }
    fn activate(&mut self, rate: u32) -> bool {
        let ok = Self::yes(self.call(op::ACTIVATE, |w| w.u32(rate)));
        // The engine reads the ranges on the audio thread: have them.
        *self.params.get_mut() = None;
        self.with_params(false, |_| {});
        ok
    }
    fn idle(&mut self) {
        let news = std::mem::take(&mut *lock(&self.bridge.shared.news));
        for n in news {
            self.take_status(n.status);
            self.events.extend(n.events);
            self.automate.extend(n.automate);
            self.state_changed |= n.state_changed;
            self.menu = n.menu.or(self.menu.take());
        }
    }
    fn has_editor(&self) -> bool {
        self.flag(flag::HAS_EDITOR)
    }
    fn editor_open(&self) -> bool {
        !self.gone() && self.flag(flag::EDITOR_OPEN)
    }
    fn open_editor(&mut self, parent: *mut c_void, scale: f32) -> Result<(u32, u32), String> {
        if cfg!(target_os = "macos") {
            // A view belongs to one process there: such an editor opens in a window of its own (`os_app::editor_host`).
            return Err(format!("{} runs in its own process: its editor opens in a separate window", self.desc.name));
        }
        let a = self
            .call(op::OPEN_EDITOR, |w| {
                w.u64(parent as usize as u64);
                w.f32(scale);
            })
            .ok_or_else(|| format!("{} has stopped", self.desc.name))?;
        let mut r = Reader::new(&a);
        if r.bool() { Ok((r.u32(), r.u32())) } else { Err(r.str()) }
    }
    fn editor_size(&self) -> Option<(u32, u32)> {
        self.status.borrow().editor_size.filter(|_| self.editor_open())
    }
    fn close_editor(&mut self) {
        self.call(op::CLOSE_EDITOR, |_| {});
    }
    fn save_state(&self) -> Option<Vec<u8>> {
        let a = self.call(op::SAVE, |_| {})?;
        Reader::new(&a).opt(|r| r.bytes().to_vec())
    }
    fn save_state_now(&mut self) -> Option<Vec<u8>> {
        let a = self.call(op::SAVE_NOW, |_| {})?;
        Reader::new(&a).opt(|r| r.bytes().to_vec())
    }
    fn load_state(&mut self, data: &[u8]) -> bool {
        *self.params.get_mut() = None;
        Self::yes(self.call(op::LOAD_STATE, |w| w.bytes(data)))
    }
    fn latency(&self) -> u32 {
        if self.gone() { 0 } else { self.status.borrow().live.latency }
    }
    fn use_start_param(&mut self, name: &str) -> bool {
        Self::yes(self.call(op::START_PARAM, |w| w.str(name)))
    }
    fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
        self.call(op::OFFLINE, |w| w.bool(offline));
    }
    fn param_count(&self) -> usize {
        self.with_params(true, |p| p.len())
    }
    fn param_info(&self, index: usize) -> Option<ParamInfo> {
        self.with_params(true, |p| p.get(index).and_then(|p| p.info.clone()))
    }
    fn param_value(&self, id: u32) -> Option<f64> {
        self.param_values(&[id]).pop().flatten()
    }
    fn param_values(&self, ids: &[u32]) -> Vec<Option<f64>> {
        let a = self.look(op::PARAM_VALUES, |w| w.list(ids, |w, id| w.u32(*id)));
        let mut v = a.map(|a| Reader::new(&a).list(|r| r.opt(|r| r.f64()))).unwrap_or_default();
        v.resize(ids.len(), None);
        v
    }
    fn param_text(&self, id: u32, value: f64) -> Option<String> {
        let a = self.look(op::PARAM_TEXT, |w| {
            w.u32(id);
            w.f64(value);
        })?;
        Reader::new(&a).opt(|r| r.str())
    }
    fn set_param(&mut self, id: u32, value: f64) -> bool {
        Self::yes(self.call(op::SET_PARAM, |w| {
            w.u32(id);
            w.f64(value);
        }))
    }
    fn take_param_events(&mut self) -> Vec<ParamEvent> {
        std::mem::take(&mut self.events)
    }
    fn take_state_changed(&mut self) -> bool {
        std::mem::take(&mut self.state_changed)
    }
    fn take_automation_requests(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.automate)
    }
    fn take_menu(&mut self) -> Option<Menu> {
        self.menu.take()
    }
    fn menu_done(&mut self, id: u64, pick: Option<usize>) {
        self.call(op::MENU_DONE, |w| {
            w.u64(id);
            w.opt(pick, |w, p| w.u32(p as u32));
        });
    }
    fn stopped(&self) -> Option<u32> {
        self.gone().then(|| self.bridge.shared.wait_code())
    }
    fn attention(&self) -> Option<Arc<Attention>> {
        Some(self.bridge.shared.attention.clone())
    }
    fn capture_notes(&mut self, on: bool) {
        self.call(op::CAPTURE_NOTES, |w| w.bool(on));
    }
    fn puts_out_notes(&self) -> bool {
        self.flag(flag::NOTES_OUT)
    }
    fn extra_output_names(&self) -> Vec<String> {
        self.status.borrow().extra_output_names.clone()
    }
    fn has_main_input(&self) -> bool {
        self.flag(flag::MAIN_INPUT)
    }
    fn extra_input_names(&self) -> Vec<Option<String>> {
        self.status.borrow().extra_input_names.clone()
    }
    fn take_notes_out(&mut self) -> Vec<NoteOutput> {
        self.call(op::TAKE_NOTES, |_| {}).map(|a| proto::read_notes(&mut Reader::new(&a))).unwrap_or_default()
    }
}
