// Copyright (C) 2026 OpenAI
// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The controller scripts of the MIDI input devices (docs/midi-controller-scripting.md). Each device that has a
//! controller type chosen in Settings > MIDI runs that script in an interpreter of its own (`os_script`), which stays
//! alive until the device goes or another type is chosen. A script gets its device's messages first; what it leaves
//! unhandled plays as from any keyboard. The functions it calls (`api`) act on the live project at once, and `watch`
//! tells it what changed.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use os_script::{Out, Script, Value};

use crate::app::App;
use crate::midi_cfg::{self as cfg, Switch};
use crate::midi_in::{self, Ev, Msg};
use crate::playlist::{Cmd, Mark, PItem, Popup};

mod api;
mod library;
#[cfg(test)]
mod tests;
mod watch;

use library::Kind;

const LOG: &str = "MIDI controller script";
/// How long one tick, or the arrival of messages, waits for the scripts. A script that needs longer goes on in the
/// next tick, and its device's messages wait for it in order.
const BUDGET: Duration = Duration::from_millis(6);
/// A callback that runs longer than this is taken for an endless loop, and its script is stopped.
const LIMIT: Duration = Duration::from_secs(10);
/// How often `OnIdle` runs, and meters and changes are looked at.
const IDLE: Duration = Duration::from_millis(20);
/// A script this many messages behind is too slow for its device: the oldest play without it.
const MAX_WAITING: usize = 1024;
/// The messages one script may pass to another before the receiver runs (`device.dispatch`), and the traces kept.
const MAX_DISPATCHED: usize = 256;

/// What the controller type menu does.
#[derive(Debug, Clone, PartialEq)]
pub enum ScriptCmd {
    /// Input `.0` takes controller type `.1` (a `Kind`'s key, "" for the generic controller).
    Choose(String, String),
    /// Pick a script file for the input.
    File(String),
    Reload,
    Folder,
}

/// The scripts running now.
#[derive(Default)]
pub(crate) struct Scripts {
    devices: Vec<Slot>,
    /// The inputs whose script stopped with an error: not started again until chosen again or reloaded.
    failed: BTreeSet<String>,
    /// The inputs told that a script for them exists.
    offered: BTreeSet<String>,
    seen: Option<watch::Seen>,
    looked: Option<Instant>,
    /// `transport.continuousMove`: beats per second, and when it last moved.
    moving: Option<(f64, Instant)>,
    /// Until when the channel rack's `ui.crDisplayRect` stands.
    highlight: Option<Instant>,
    /// Until when the mixer's frame stands (`ui.miDisplayRect`; its tracks are `MixerUi::framed`).
    frame: Option<Instant>,
    /// The display zone (`playlist.liveDisplayZone`): left, top, right, bottom and until when.
    zone: Option<([i64; 4], Option<Instant>)>,
    /// What the scripts sent: input device and message.
    #[cfg(test)]
    sent: std::cell::RefCell<Vec<(String, Vec<u8>)>>,
}

/// One input's script; `None` while `pump` has it out.
struct Slot {
    input: String,
    device: Option<Box<Device>>,
}

/// A device's script and what is kept for it.
struct Device {
    input: String,
    kind: Kind,
    script: Script,
    /// The callbacks it defines; `None` until its body has run.
    callbacks: Option<Vec<String>>,
    running: Option<(Job, Instant)>,
    queue: VecDeque<Job>,
    port: i16,
    opened: Instant,
    cancelled: Arc<AtomicBool>,
    /// Its first tick only opens the output.
    fresh: bool,
    idle_at: Instant,
    refresh: i64,
    meters: bool,
    /// `device.midiOutNewMsg`: the last message of each slot.
    slots: HashMap<i64, i64>,
    clicked: Option<(i64, Instant)>,
    repeat: Option<Repeat>,
    /// `pickupMode`: for each control (its event id) the last value the hardware sent, and the value it set.
    pickup: HashMap<u32, (f64, Option<f64>)>,
    /// `channels.setNoteFeedback`: for each channel (its index) whose notes the script follows, the keys that were
    /// playing already and have not ended since.
    feedback: HashMap<u16, Vec<u16>>,
    /// It set the playback speed, which ends with it.
    speed: bool,
    /// `launchMapPages`.
    maps: api::launch_map::Maps,
    /// A gamepad's: its dead zones and what was last sent.
    held: crate::gamepads::Held,
    /// The device's answer to the identity request.
    id: Vec<u8>,
}

struct Repeat {
    bytes: [u8; 3],
    next: Instant,
    every: Duration,
}

enum Job {
    /// The script's body.
    Load,
    /// A message: `play` plays it when the script leaves it unhandled.
    Midi { bytes: [u8; 3], at: Instant, play: Option<Ev> },
    SysEx(Vec<u8>, Instant),
    Call(&'static str, Vec<Value>),
}

impl Drop for Device {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        if self.speed {
            crate::transport::speed_flag().store(1.0f32.to_bits(), Ordering::Relaxed);
        }
    }
}

/// The bytes of a channel message; `None` for the system's (clock, start, stop), which scripts don't get.
fn bytes(m: Msg) -> Option<[u8; 3]> {
    Some(match m {
        Msg::On { ch, key, vel } => [0x90 | ch, key, vel],
        Msg::Off { ch, key, vel } => [0x80 | ch, key, vel],
        Msg::Cc { ch, n, v } => [0xb0 | ch, n, v],
        Msg::Bend { ch, v } => [0xe0 | ch, (v & 127) as u8, (v >> 7) as u8 & 127],
        Msg::Program { ch, p } => [0xc0 | ch, p, 0],
        Msg::Pressure { ch, v } => [0xd0 | ch, v, 0],
        Msg::Poly { ch, key, v } => [0xa0 | ch, key, v],
        _ => return None,
    })
}

impl Device {
    fn start(input: &str, kind: Kind, port: i16) -> Result<Device, String> {
        let script = Script::start(kind.source()?).map_err(|e| e.to_string())?;
        let now = Instant::now();
        Ok(Device {
            input: input.into(), kind, script, callbacks: None, running: Some((Job::Load, now)), queue: VecDeque::new(), port,
            opened: now, cancelled: Arc::default(), fresh: true, idle_at: now, refresh: 0, meters: false,
            slots: HashMap::new(), clicked: None, repeat: None, pickup: HashMap::new(),
            feedback: HashMap::new(), speed: false, maps: Default::default(), held: Default::default(), id: Vec::new(),
        })
    }

    fn defines(&self, name: &str) -> bool {
        self.callbacks.as_ref().is_some_and(|c| c.iter().any(|c| c == name))
    }

    /// Whether the script wants its device's messages.
    fn takes_midi(&self) -> bool {
        const CALLBACKS: [&str; 10] = [
            "OnMidiIn", "OnMidiMsg", "on_midi", "OnNoteOn", "OnNoteOff", "OnControlChange", "OnProgramChange", "OnPitchBend",
            "OnKeyPressure", "OnChannelPressure",
        ];
        CALLBACKS.iter().any(|c| self.defines(c))
    }

    /// Queues callback `name`, when the script has it.
    fn call(&mut self, name: &'static str, args: Vec<Value>) {
        if self.defines(name) {
            self.queue.push_back(Job::Call(name, args));
        }
    }

    fn waiting(&self) -> usize {
        self.queue.iter().filter(|j| matches!(j, Job::Midi { .. } | Job::SysEx(..))).count()
    }

    /// The device's messages that have not reached the script, or that it was working on.
    fn unplayed(&mut self) -> Vec<Ev> {
        let running = self.running.take().map(|r| r.0);
        running.into_iter().chain(self.queue.drain(..)).filter_map(|j| if let Job::Midi { play, .. } = j { play } else { None }).collect()
    }

    fn begin(&mut self, job: Job, flags: i64) {
        let ms = |at: Instant| Value::Int(at.saturating_duration_since(self.opened).as_millis() as i64);
        match &job {
            Job::Load => {}
            Job::Midi { bytes, at, .. } => {
                let b = |i: usize| Value::Int(bytes[i].into());
                self.script.call("@midi", vec![b(0), b(1), b(2), Value::Int(self.port.into()), ms(*at), Value::None, Value::Int(flags)]);
            }
            Job::SysEx(data, at) => {
                let zero = || Value::Int(0);
                let args = vec![Value::Int(0xf0), zero(), zero(), Value::Int(self.port.into()), ms(*at), Value::Bytes(data.clone()), Value::Int(flags)];
                self.script.call("@midi", args);
            }
            Job::Call(name, args) => self.script.call(name, args.clone()),
        }
        self.running = Some((job, Instant::now()));
    }
}

impl Scripts {
    /// Whether a script is at work or wants its regular callbacks, so that ticks must keep coming.
    pub(crate) fn busy(&self) -> bool {
        self.moving.is_some()
            || self.frame.is_some()
            || self.devices.iter().filter_map(|s| s.device.as_ref()).any(|d| {
                d.fresh || d.running.is_some() || !d.queue.is_empty() || d.refresh != 0 || d.repeat.is_some() || d.defines("OnIdle")
            })
    }

    fn device(&self, input: &str) -> Option<&Device> {
        self.devices.iter().find(|s| s.input == input)?.device.as_deref()
    }

    /// The name of input `input`'s running script.
    pub(crate) fn name(&self, input: &str) -> Option<&str> {
        self.device(input).map(|d| d.kind.name.as_str())
    }

    fn each(&mut self) -> impl Iterator<Item = &mut Device> {
        self.devices.iter_mut().filter_map(|s| s.device.as_deref_mut())
    }
}

/// The input devices that scripts can have: open while Enable MIDI remote control is on.
fn inputs(app: &App) -> Vec<String> {
    if !Switch::Remote.on(&app.state.session.settings) {
        return Vec::new();
    }
    app.state.midi.inputs.iter().filter(|i| i.open).map(|i| i.name.clone()).collect()
}

/// The output that input `input`'s script sends to: the one with the same port number, else the one with the same
/// name. `None` while MIDI output is off.
fn output(app: &App, input: &str) -> Option<String> {
    let st = &app.state.session.settings;
    if !Switch::Output.on(st) {
        return None;
    }
    let outputs = &app.state.midi.outputs;
    match cfg::input(st, input).port {
        Some(p) => outputs.iter().find(|o| cfg::output(st, o).port == Some(p)).cloned(),
        None => outputs.iter().find(|o| *o == input || device_name(o) == device_name(input)).cloned(),
    }
}

/// A device's name without what tells its input from its output.
fn device_name(n: &str) -> String {
    let mut n = n.to_lowercase();
    for word in [" midi in", " midi out", " input", " output", " in", " out"] {
        if let Some(cut) = n.strip_suffix(word) {
            n.truncate(cut.len());
        }
    }
    n
}

/// The outputs the scripts send to (`midi_out::Config::scripts`).
pub(crate) fn outputs(app: &App) -> Vec<String> {
    let all: BTreeSet<String> = app.midi_script.devices.iter().filter_map(|s| output(app, &s.input)).collect();
    all.into_iter().collect()
}

/// Sends `message` to the output of `d`; whether it has one.
fn send(app: &App, d: &Device, message: Vec<u8>) -> bool {
    let Some(port) = output(app, &d.input) else { return false };
    #[cfg(test)]
    app.midi_script.sent.borrow_mut().push((d.input.clone(), message.clone()));
    app.state.session.midi_out.script_feedback(port, vec![message], d.cancelled.clone());
    true
}

/// Starts and stops scripts so that each open input has the one chosen for it.
fn sync(app: &mut App) {
    let open = inputs(app);
    let mut gone = Vec::new();
    for s in &app.midi_script.devices {
        let chosen = cfg::controller(&app.state.session.settings, &s.input).unwrap_or_default();
        if !open.contains(&s.input) || s.device.as_ref().is_some_and(|d| !chosen.is_empty() && d.kind.key != chosen) || chosen.is_empty() {
            gone.push(s.input.clone());
        }
    }
    for input in gone {
        stop(app, &input);
    }
    for input in open {
        if app.midi_script.failed.contains(&input) || app.midi_script.devices.iter().any(|s| s.input == input) {
            continue;
        }
        let kind = match cfg::controller(&app.state.session.settings, &input) {
            Some(key) if key.is_empty() => continue,
            Some(key) => library::find(&key),
            None => {
                if !app.state.gamepads.has(&input)
                    && app.midi_script.offered.insert(input.clone())
                    && let Some(kind) = library::for_device(&input)
                {
                    app.say(format!("{input}: a controller script is available ({}). Choose it in Settings > MIDI", kind.name));
                }
                continue;
            }
        };
        let port = cfg::input(&app.state.session.settings, &input).port.map_or(-1, i16::from);
        match kind.ok_or_else(|| "The chosen controller script is missing".to_string()).and_then(|k| Device::start(&input, k, port)) {
            Ok(d) => app.midi_script.devices.push(Slot { input, device: Some(Box::new(d)) }),
            Err(e) => fail(app, &input, &e),
        }
        app.invalidate();
    }
}

/// Ends the script of `input`, giving it a moment for `OnDeInit`; messages it had not looked at play.
fn stop(app: &mut App, input: &str) {
    let Some(i) = app.midi_script.devices.iter().position(|s| s.input == input) else { return };
    if let Some(d) = app.midi_script.devices[i].device.as_mut()
        && d.running.is_none()
        && d.defines("OnDeInit")
    {
        let left: Vec<Job> = d.queue.drain(..).collect();
        d.call("OnDeInit", vec![]);
        pump(app, input, Instant::now() + Duration::from_millis(200));
        if let Some(d) = app.midi_script.devices.iter_mut().find(|s| s.input == input).and_then(|s| s.device.as_mut()) {
            d.queue.extend(left);
        }
    }
    let Some(i) = app.midi_script.devices.iter().position(|s| s.input == input) else { return };
    let unplayed = app.midi_script.devices.remove(i).device.map(|mut d| d.unplayed()).unwrap_or_default();
    app.midi_ordinary(unplayed);
    app.invalidate();
}

/// Ends every script (Enable MIDI remote control switched off).
pub(crate) fn disable(app: &mut App) {
    let all: Vec<String> = app.midi_script.devices.iter().map(|s| s.input.clone()).collect();
    for input in all {
        stop(app, &input);
    }
    app.midi_script.moving = None;
}

fn fail(app: &mut App, input: &str, error: &str) {
    app.midi_script.failed.insert(input.into());
    app.append_script_output(LOG, &format!("{input}: {error}"));
    app.say(format!("The controller script of {input} stopped. See View > Script output"));
    app.invalidate();
}

/// Another project takes the place of the open one.
pub(crate) fn project_loading(app: &mut App) {
    // `midi.PL_Start` and `PL_LoadOk`: the scripts only run again with the new project there.
    for d in app.midi_script.each() {
        d.pickup.clear();
        d.call("OnProjectLoad", vec![Value::Int(0)]);
        d.call("OnProjectLoad", vec![Value::Int(100)]);
        d.refresh = watch::ALL;
    }
    app.midi_script.moving = None;
}

/// The messages that no script takes: those of devices without one. The others wait for theirs, in order, and those
/// it leaves unhandled play when it is done with them, with the time they arrived.
pub(crate) fn observe(app: &mut App, evs: Vec<Ev>) -> Vec<Ev> {
    if app.midi_script.devices.is_empty() {
        return evs;
    }
    let mut ordinary = Vec::with_capacity(evs.len());
    let mut taken = BTreeSet::new();
    for ev in evs {
        let device = app.midi_script.each().find(|d| d.input == *ev.dev && d.takes_midi());
        match (device, bytes(ev.msg)) {
            (Some(d), Some(bytes)) => {
                if d.waiting() >= MAX_WAITING
                    && let Some(i) = d.queue.iter().position(|j| matches!(j, Job::Midi { .. } | Job::SysEx(..)))
                    && let Some(Job::Midi { play: Some(old), .. }) = d.queue.remove(i)
                {
                    ordinary.push(old);
                }
                taken.insert(d.input.clone());
                d.queue.push_back(Job::Midi { bytes, at: ev.at, play: Some(ev) });
            }
            _ => ordinary.push(ev),
        }
    }
    let until = Instant::now() + BUDGET;
    for input in taken {
        pump(app, &input, until);
    }
    ordinary
}

/// What gamepad `input` did, for its script.
pub(crate) fn gamepad(app: &mut App, input: &str, e: os_gamepad::Event) {
    let Some(kind) = app.state.gamepads.get(input).map(|p| p.kind) else { return };
    if app.modal_open() && !matches!(e, os_gamepad::Event::Button(_, false)) {
        return;
    }
    let Some(d) = app.midi_script.each().find(|d| d.input == input && d.callbacks.is_some()) else { return };
    for (name, args) in d.held.calls(kind, e) {
        // A script too slow for a stick loses its moves, never a button.
        if name == "OnAxisChange" && d.queue.len() >= 256 {
            continue;
        }
        d.call(name, args);
    }
    pump(app, input, Instant::now() + BUDGET);
}

/// On every tick: the scripts that should run do, and get what happened since.
pub(crate) fn tick(app: &mut App) {
    sync(app);
    if app.midi_script.frame.is_some_and(|t| t <= Instant::now()) {
        app.midi_script.frame = None;
        app.state.mixer.framed.clear();
        app.invalidate();
    }
    let sysex = app.state.session.midi.poll_sysex();
    if app.midi_script.devices.is_empty() || app.loading() {
        return;
    }
    let now = Instant::now();
    for m in sysex {
        let Some(d) = app.midi_script.each().find(|d| d.input == *m.dev) else { continue };
        // The answer to the identity request (`device.getDeviceID`), which the device got when its script started.
        if let [0xf0, 0x7e, _, 0x06, 0x02, id @ .., 0xf7] = m.bytes.as_slice() {
            d.id = id.to_vec();
        }
        if (d.defines("OnSysEx") || d.defines("OnMidiIn")) && d.waiting() < MAX_WAITING {
            d.queue.push_back(Job::SysEx(m.bytes, m.at));
        }
    }
    api::transport::keep_moving(app);
    if app.midi_script.looked.is_none_or(|t| now - t >= IDLE) {
        app.midi_script.looked = Some(now);
        watch::look(app, now);
    }
    let all: Vec<String> = app.midi_script.devices.iter().map(|s| s.input.clone()).collect();
    for d in app.midi_script.each() {
        if let Some(r) = d.repeat.as_mut().filter(|r| now >= r.next) {
            r.next = now + r.every;
            let ev = midi_in::parse(&r.bytes).map(|msg| Ev { dev: Arc::from(d.input.as_str()), msg, at: now });
            d.queue.push_back(Job::Midi { bytes: r.bytes, at: now, play: ev });
        }
        if d.running.is_none() && d.queue.is_empty() && now - d.idle_at >= IDLE {
            d.idle_at = now;
            let flags = std::mem::take(&mut d.refresh);
            if flags != 0 {
                d.call("OnRefresh", vec![Value::Int(flags)]);
            }
            d.call("OnIdle", vec![]);
        }
    }
    // Each gets an equal part of the time, so that a slow one does not hold up the rest.
    let share = BUDGET / all.len() as u32;
    for input in all {
        let ready = app.midi_script.each().find(|d| d.input == input).is_some_and(|d| !std::mem::take(&mut d.fresh));
        if ready {
            pump(app, &input, Instant::now() + share);
        }
    }
}

/// Runs the script of `input` until its queue is empty or it is `until`.
fn pump(app: &mut App, input: &str, until: Instant) {
    let taken = app.midi_script.devices.iter_mut().find(|s| s.input == input).and_then(|s| s.device.take());
    // A function the script calls can end up here again: the script is at work already.
    let Some(mut d) = taken else { return };
    let end = drive(app, &mut d, until);
    let slot = app.midi_script.devices.iter().position(|s| s.input == input);
    match (end, slot) {
        (Ok(()), Some(i)) => app.midi_script.devices[i].device = Some(d),
        (end, slot) => {
            // Stopped by an error, or while one of its own calls ran.
            if let Some(i) = slot {
                app.midi_script.devices.remove(i);
            }
            let unplayed = d.unplayed();
            app.midi_ordinary(unplayed);
            if let Err(e) = end {
                fail(app, input, &e);
            }
        }
    }
}

fn drive(app: &mut App, d: &mut Device, until: Instant) -> Result<(), String> {
    loop {
        if d.running.is_none() {
            let Some(job) = d.queue.pop_front() else { return Ok(()) };
            d.begin(job, api::pme_flags(app));
        }
        let left = until.saturating_duration_since(Instant::now());
        let out = if left.is_zero() { None } else { d.script.wait(left).ok().flatten() };
        let out = match out {
            Some(o) => Some(o),
            None => d.script.poll().map_err(|()| "The script's interpreter stopped".to_string())?,
        };
        let Some(out) = out else {
            if d.running.as_ref().is_some_and(|r| r.1.elapsed() > LIMIT) {
                return Err(format!("A callback ran for more than {} seconds", LIMIT.as_secs()));
            }
            return Ok(());
        };
        match out {
            Out::Loaded(callbacks) => {
                d.running = None;
                loaded(app, d, callbacks);
            }
            Out::Request { name, args } => {
                let answer = api::call(app, d, &name, &args);
                d.script.reply(answer);
            }
            Out::Print(text) => app.follow_script_output(&d.kind.name, &text),
            Out::Done(value) => {
                let job = d.running.take().map(|r| r.0);
                if let (Some(Job::Midi { bytes, play: Some(ev), .. }), Value::Tuple(event)) = (job, value) {
                    left_over(app, bytes, ev, &event);
                }
            }
            Out::Error(trace) => {
                let job = d.running.take().map(|r| r.0);
                if matches!(job, Some(Job::Load)) {
                    return Err(trace);
                }
                app.follow_script_output(&d.kind.name, &trace);
                app.say(format!("{}: error in the controller script. See View > Script output", d.kind.name));
                if let Some(Job::Midi { play: Some(ev), .. }) = job {
                    app.midi_ordinary(vec![ev]);
                }
            }
        }
    }
}

/// The script's body ran: `OnInit`, then everything is new to it.
fn loaded(app: &mut App, d: &mut Device, callbacks: Vec<String>) {
    d.callbacks = Some(callbacks);
    let pad = app.state.gamepads.get(&d.input).map(|p| p.name.clone());
    match pad {
        Some(name) => d.call("OnInit", vec![name.as_str().into()]),
        None => {
            send(app, d, vec![0xf0, 0x7e, 0x7f, 0x06, 0x01, 0xf7]);
            d.call("OnInit", vec![]);
        }
    }
    let seen = format!("midi_seen:{}", d.input);
    if app.state.session.settings.get(&seen).as_deref() != Some(d.kind.key.as_str()) {
        app.state.session.settings.write(&seen, &d.kind.key);
        d.call("OnFirstConnect", vec![]);
    }
    d.refresh = watch::ALL;
    app.say(format!("{}: {}", d.input, d.kind.name));
    app.invalidate();
}

/// A message the script is done with plays unless it handled it, as the script left it.
fn left_over(app: &mut App, sent: [u8; 3], mut ev: Ev, event: &[Value]) {
    let field = |i: usize| event.get(i).and_then(Value::int).unwrap_or(0);
    if field(0) != 0 {
        return;
    }
    let now = [field(1) as u8, field(2).clamp(0, 127) as u8, field(3).clamp(0, 127) as u8];
    if now != sent {
        let Some(msg) = midi_in::parse(&now).filter(|m| bytes(*m).is_some()) else { return };
        ev.msg = msg;
    }
    app.midi_ordinary(vec![ev]);
}

/// The controller type menu of the selected input (Settings > MIDI).
pub(crate) fn menu(app: &mut App, x: f32, y: f32) {
    let Some(input) = app.state.midi.selected_input().map(|i| i.name.clone()) else { return };
    let now = cfg::controller(&app.state.session.settings, &input).unwrap_or_default();
    let item = |key: &str, name: &str| {
        PItem::new(name.to_string(), Cmd::MidiScript(ScriptCmd::Choose(input.clone(), key.into()))).mark(Mark::Radio(now == key))
    };
    let mut items;
    if app.state.gamepads.has(&input) {
        items = vec![item("", NO_PAD_SCRIPT), PItem::sep()];
        items.extend(library::pads().iter().map(|k| item(&k.key, &k.name)));
    } else {
        items = vec![item("", GENERIC), PItem::sep()];
        let (own, bundled): (Vec<Kind>, Vec<Kind>) = library::all().into_iter().partition(|k| !k.key.starts_with(library::BUNDLED));
        items.extend(bundled.iter().map(|k| item(&k.key, &k.name)));
        items.push(PItem::sep());
        items.extend(own.iter().map(|k| item(&k.key, &k.name)));
    }
    if now.starts_with(library::FILE) {
        items.push(item(&now, &library::name_of(&now)));
    }
    items.push(PItem::new("Load script file...", Cmd::MidiScript(ScriptCmd::File(input.clone()))));
    items.push(PItem::new("Open the scripts folder", Cmd::MidiScript(ScriptCmd::Folder)));
    items.push(PItem::new("Reload the scripts", Cmd::MidiScript(ScriptCmd::Reload)));
    app.state.playlist.popup = Some(Popup { x, y: y + 1.0, items, sub: None, scroll: [0; 2] });
    app.invalidate();
}

/// The type of a gamepad without a script.
pub(crate) const NO_PAD_SCRIPT: &str = "(no gamepad script)";

/// The type of an input without a script.
pub(crate) const GENERIC: &str = "(generic controller)";

/// The controller type of input `input`, as Settings > MIDI shows it.
pub(crate) fn type_name(s: &crate::app::State, input: &str) -> String {
    match cfg::controller(&s.session.settings, input) {
        Some(key) if !key.is_empty() => library::name_of(&key),
        _ if s.gamepads.has(input) => NO_PAD_SCRIPT.into(),
        _ => GENERIC.into(),
    }
}

pub(crate) fn run(app: &mut App, c: ScriptCmd) -> Option<String> {
    match c {
        ScriptCmd::Choose(input, key) => {
            choose(app, &input, &key);
            Some(format!("{input}: {}", type_name(&app.state, &input)))
        }
        ScriptCmd::File(input) => {
            use crate::filedlg::{FileDlg, Mode};
            let pick = FileDlg::new(Mode::Open, "Load MIDI controller script", "midi-controller-script", crate::dialog::Then::MidiScript(input));
            app.file_dialog(pick.filter("Python script", &["py"]));
            None
        }
        ScriptCmd::Reload => {
            disable(app);
            app.midi_script.failed.clear();
            Some("The controller scripts start again".into())
        }
        ScriptCmd::Folder => {
            let pad = app.state.midi.selected_input().is_some_and(|i| app.state.gamepads.has(&i.name));
            let dir = if pad { library::pad_folder()? } else { library::folder()? };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                return Some(format!("{}: {e}", dir.display()));
            }
            crate::theme_library::show_in_folder(&dir);
            None
        }
    }
}

/// Input `input` takes controller type `key` from now on, also in later sessions.
pub fn choose(app: &mut App, input: &str, key: &str) {
    stop(app, input);
    app.midi_script.failed.remove(input);
    cfg::set_controller(&app.state.session.settings, input, key);
    app.invalidate();
}

/// The file picked for input `input` (`ScriptCmd::File`).
pub(crate) fn file_chosen(app: &mut App, input: &str, path: &std::path::Path) {
    choose(app, input, &format!("{}{}", library::FILE, path.display()));
}
