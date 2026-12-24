// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The bridge end to end: this program starts itself as the bridge process, on a plugin made here that also crashes,
//! hangs and dies on request. (No test harness: the process must be able to be the bridge.)

use std::ffi::c_void;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use os_bridge::server::Hooks;
use os_bridge::{BridgedLibrary, Program};
use os_engine::{HostedEffect, Instrument, NoteLevels, NoteOutput, TransportInfo};
use os_host::{guard, Attention, Descriptor, Format, Kind, Library, ParamEvent, ParamInfo, Plugin, SharedPlugin};

/// Plays each held key as a constant (key / 128 x velocity), doubles as an effect (x gain, plus its key input), and
/// writes down what it was told in its state.
struct Probe {
    desc: Descriptor,
    held: Vec<(u32, u8, f32)>,
    gain: f64,
    log: Vec<String>,
    rate: u32,
    events: Vec<ParamEvent>,
    attention: Arc<Attention>,
    size: Option<(u32, u32)>,
    big: Vec<u8>,
    notes: Vec<NoteOutput>,
}

const CRASH: u32 = 10;
const HANG: u32 = 11;
const EXIT: u32 = 12;
const EDIT: u32 = 13;
const CRASH_IN_BLOCK: u32 = 14;
const HANG_IN_BLOCK: u32 = 15;

impl Instrument for Probe {
    fn note_on(&mut self, at: u32, key: u8, v: f32) {
        self.held.push((at, key, v));
    }
    fn note_off(&mut self, _: u32, key: u8) {
        self.held.retain(|h| h.1 != key);
    }
    fn scheduled_note_start(&mut self, at: u32, key: u8, v: f32, start: f32, l: NoteLevels, id: u32) {
        self.log.push(format!("start {at} {key} {v} {start} {} {} {} {} {} {id}", l.pan, l.mod_x, l.mod_y, l.channel, l.reverse));
        self.note_on(at, key, v);
    }
    fn scheduled_note_off(&mut self, at: u32, key: u8, v: Option<u8>, id: u32) {
        self.log.push(format!("off {at} {key} {v:?} {id}"));
        self.note_off(at, key);
    }
    fn transport(&mut self, t: &TransportInfo) {
        self.log.push(format!("transport {} {} {:?}", t.tempo, t.bar, t.looping));
    }
    fn param(&mut self, at: u32, index: u32, v: f64) {
        self.log.push(format!("param {at} {index} {v}"));
        if index == CRASH_IN_BLOCK {
            self.rate = 0;
        }
        if index == HANG_IN_BLOCK {
            loop {
                std::thread::sleep(Duration::from_secs(1));
            }
        }
        self.gain = v;
    }
    fn param_range(&self, i: usize) -> Option<(f64, f64)> {
        (i == 0).then_some((-6.0, 6.0))
    }
    fn midi(&mut self, at: u32, b: [u8; 3]) {
        self.log.push(format!("midi {at} {b:?}"));
    }
    fn process(&mut self, _: u32, l: &mut [f32], r: &mut [f32]) {
        if self.rate == 0 {
            // A plugin that dies in the middle of a block, whatever guards it.
            std::process::abort();
        }
        l.fill(0.0);
        for &(at, key, v) in &self.held {
            let from = (at as usize).min(l.len());
            l[from..].iter_mut().for_each(|x| *x += f32::from(key) / 128.0 * v);
        }
        self.held.iter_mut().for_each(|h| h.0 = 0);
        r.copy_from_slice(l);
        self.notes.push(NoteOutput { offset: 1, key: 60, velocity: 0.5, on: true, voice: Some(-1), ..NoteOutput::default() });
    }
    fn process_checked(&mut self, rate: u32, l: &mut [f32], r: &mut [f32], extra: &mut [f32]) -> bool {
        if self.held.is_empty() {
            return false;
        }
        self.process(rate, l, r);
        extra.fill(0.25);
        true
    }
    fn extra_outputs(&self) -> usize {
        1
    }
    fn voices(&self) -> usize {
        self.held.len()
    }
    fn active(&self) -> bool {
        !self.held.is_empty()
    }
    fn reset(&mut self) {
        self.held.clear();
    }
    fn capture_note_output(&mut self, _: bool) -> bool {
        self.notes.clear();
        true
    }
    fn drain_note_output(&mut self, e: &mut Vec<NoteOutput>) -> bool {
        e.append(&mut self.notes);
        true
    }
}

impl HostedEffect for Probe {
    fn process_fx(&mut self, _: u32, l: &mut [f32], r: &mut [f32]) {
        l.iter_mut().chain(r).for_each(|v| *v *= self.gain as f32);
    }
    fn process_fx_buses(&mut self, rate: u32, l: &mut [f32], r: &mut [f32], inputs: &[Option<(&[f32], &[f32])>], extra: &mut [f32]) -> bool {
        self.process_fx(rate, l, r);
        for (k, i) in inputs.iter().enumerate() {
            if let Some((a, b)) = i {
                l.iter_mut().zip(*a).for_each(|(x, y)| *x += y * (k + 1) as f32);
                r.iter_mut().zip(*b).for_each(|(x, y)| *x += y * (k + 1) as f32);
            }
        }
        extra.fill(0.75);
        true
    }
}

impl Plugin for Probe {
    fn desc(&self) -> &Descriptor {
        &self.desc
    }
    fn activate(&mut self, rate: u32) -> bool {
        self.rate = rate;
        true
    }
    fn idle(&mut self) {}
    fn has_editor(&self) -> bool {
        true
    }
    fn editor_open(&self) -> bool {
        self.size.is_some()
    }
    fn open_editor(&mut self, parent: *mut c_void, scale: f32) -> Result<(u32, u32), String> {
        if parent.is_null() {
            return Err("no parent".into());
        }
        self.size = Some((parent as usize as u32, (100.0 * scale) as u32));
        Ok(self.size.unwrap())
    }
    fn editor_size(&self) -> Option<(u32, u32)> {
        self.size
    }
    fn close_editor(&mut self) {
        self.size = None;
    }
    fn save_state(&self) -> Option<Vec<u8>> {
        Some(if self.big.is_empty() { self.log.join("\n").into_bytes() } else { self.big.clone() })
    }
    fn load_state(&mut self, d: &[u8]) -> bool {
        self.big = d.to_vec();
        true
    }
    fn latency(&self) -> u32 {
        17
    }
    fn param_count(&self) -> usize {
        1
    }
    fn param_info(&self, i: usize) -> Option<ParamInfo> {
        (i == 0).then(|| ParamInfo {
            id: 5,
            name: "Gain".into(),
            unit: "dB".into(),
            group: "Main".into(),
            min: -6.0,
            max: 6.0,
            default: 0.5,
            steps: 0,
            automatable: true,
            read_only: false,
            hidden: false,
            bypass: false,
            enumerated: false,
        })
    }
    fn param_value(&self, id: u32) -> Option<f64> {
        (id == 5).then_some(self.gain)
    }
    fn param_text(&self, _: u32, v: f64) -> Option<String> {
        Some(format!("{v:.2} dB"))
    }
    fn set_param(&mut self, id: u32, v: f64) -> bool {
        match id {
            // SAFETY: deliberately not.
            CRASH => unsafe { std::ptr::write_volatile(8 as *mut u32, 1) },
            HANG => std::thread::sleep(Duration::from_secs(3)),
            EXIT => std::process::exit(3),
            EDIT => {
                // Its editor moves a control a little later, on a thread of its own.
                self.events = vec![ParamEvent::Begin(5), ParamEvent::Value(5, v), ParamEvent::End(5)];
                self.attention.raise();
            }
            _ => self.gain = v,
        }
        id == 5
    }
    fn take_param_events(&mut self) -> Vec<ParamEvent> {
        std::mem::take(&mut self.events)
    }
    fn attention(&self) -> Option<Arc<Attention>> {
        Some(self.attention.clone())
    }
}

struct Lib(Vec<Descriptor>);

impl Library for Lib {
    fn path(&self) -> &Path {
        Path::new("probe")
    }
    fn plugins(&self) -> &[Descriptor] {
        &self.0
    }
    fn create(self: Arc<Self>, id: &str) -> Result<SharedPlugin, String> {
        if id != "probe" {
            return Err("this one does not start".into());
        }
        let p = Probe {
            desc: self.0[0].clone(),
            held: vec![],
            gain: 0.5,
            log: vec![],
            rate: 0,
            events: vec![],
            attention: Arc::default(),
            size: None,
            big: vec![],
            notes: vec![],
        };
        Ok(Arc::new(Mutex::new(p)))
    }
}

fn load(path: &Path, format: Format) -> Result<Arc<dyn Library>, String> {
    match path.to_str() {
        Some("probe é") => {}
        Some("crash") => std::process::abort(),
        _ => return Err("no such file".into()),
    }
    let d = |id: &str| Descriptor {
        format,
        id: id.into(),
        name: "Probe".into(),
        vendor: "V".into(),
        version: "1".into(),
        features: vec!["a".into(), "b".into()],
        kind: Kind::Effect,
        path: path.into(),
    };
    Ok(Arc::new(Lib(vec![d("probe"), d("dud")])))
}

fn library() -> Arc<BridgedLibrary> {
    BridgedLibrary::load(Program::own().unwrap(), Path::new("probe é"), Format::Clap).expect("the bridge starts")
}

fn probe() -> SharedPlugin {
    let p = library().create("probe").expect("an instance");
    assert!(p.lock().unwrap().activate(48000));
    p
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn lists_and_describes() {
    let l = library();
    let d = &l.plugins()[0];
    assert_eq!((l.plugins().len(), d.id.as_str(), d.features.len(), d.kind, d.format), (2, "probe", 2, Kind::Effect, Format::Clap));
    assert_eq!(l.clone().create("dud").err().as_deref(), Some("this one does not start"));
    assert_eq!(l.create("nobody").err().as_deref(), Some("no such plugin"));
    let e = BridgedLibrary::load(Program::own().unwrap(), Path::new("other"), Format::Clap).err();
    assert_eq!(e.as_deref(), Some("no such file"));
    let e = BridgedLibrary::load(Program::own().unwrap(), Path::new("crash"), Format::Clap).err().unwrap();
    assert!(e.contains("stopped after"), "{e}");
}

/// Notes, automation, transport and MIDI arrive in order with their block, and the sound, voices and extra outputs
/// come back.
fn plays() {
    let p = probe();
    let mut p = p.lock().unwrap();
    let levels = NoteLevels { pan: -0.5, mod_x: 0.25, mod_y: 0.125, channel: 3, reverse: true };
    p.transport(&TransportInfo { playing: true, tempo: 140.0, frame: 9, beats: 1.0, bar_start: 0.0, bar: -2, numerator: 3, denominator: 4, looping: Some((0.0, 4.0)) });
    p.scheduled_note_start(2, 64, 0.5, 0.75, levels, 9);
    p.param(1, 0, 0.375);
    p.midi(3, [0xB0, 1, 2]);
    let (mut l, mut r) = ([9.0f32; 4], [9.0f32; 4]);
    let mut extra = [0.0f32; 8];
    assert!(p.process_checked(48000, &mut l, &mut r, &mut extra));
    assert_eq!((l, r, extra), ([0.0, 0.0, 0.25, 0.25], [0.0, 0.0, 0.25, 0.25], [0.25; 8]));
    assert_eq!((p.voices(), p.active(), p.extra_outputs(), p.reported_delay()), (1, true, 1, 17));
    p.scheduled_note_off(0, 64, Some(64), 9);
    l = [9.0; 4];
    assert!(!p.process_checked(48000, &mut l, &mut r, &mut extra), "asleep");
    assert_eq!(l, [9.0; 4], "left untouched");
    p.process(48000, &mut l, &mut r);
    assert_eq!(l, [0.0; 4]);
    assert_eq!(
        String::from_utf8(p.save_state().unwrap()).unwrap(),
        "transport 140 -2 Some((0.0, 4.0))\nstart 2 64 0.5 0.75 -0.5 0.25 0.125 3 true 9\nparam 1 0 0.375\nmidi 3 [176, 1, 2]\noff 0 64 Some(64) 9"
    );
    // Stop.
    p.note_on(0, 60, 1.0);
    p.reset();
    p.process(48000, &mut l, &mut r);
    assert_eq!((l, p.voices()), ([0.0; 4], 0));
    // Notes of its own.
    assert!(p.capture_note_output(true));
    p.process(48000, &mut l, &mut r);
    let mut notes = vec![];
    assert!(p.drain_note_output(&mut notes));
    assert_eq!((notes.len(), notes[0].key, notes[0].voice), (1, 60, Some(-1)));
}

fn processes_effects() {
    let p = probe();
    let mut p = p.lock().unwrap();
    let (mut l, mut r) = ([1.0f32; 3], [2.0f32; 3]);
    p.process_fx(48000, &mut l, &mut r);
    assert_eq!((l, r), ([0.5; 3], [1.0; 3]));
    let (a, b, c) = ([1.0f32; 3], [2.0f32; 3], [4.0f32; 3]);
    let mut extra = [0.0; 6];
    assert!(p.process_fx_buses(48000, &mut l, &mut r, &[Some((&a, &b)), None, Some((&c, &c))], &mut extra));
    assert_eq!((l, r, extra), ([13.25; 3], [14.5; 3], [0.75; 6]));
}

fn parameters_state_and_editor() {
    let p = probe();
    let mut g = p.lock().unwrap();
    let i = g.param_info(0).unwrap();
    assert_eq!((g.param_count(), i.id, i.name.as_str(), i.group.as_str(), i.min, i.automatable), (1, 5, "Gain", "Main", -6.0, true));
    assert_eq!(g.param_range(0), Some((-6.0, 6.0)));
    assert!(g.set_param(5, 0.25));
    assert_eq!(g.param_values(&[5, 6]), [Some(0.25), None]);
    assert_eq!(g.param_text(5, 0.5).as_deref(), Some("0.50 dB"));
    // A state far larger than a socket's buffer or the shared memory's window.
    let big: Vec<u8> = (0..20_000_000u32).map(|i| (i % 251) as u8).collect();
    assert!(g.load_state(&big));
    assert!(g.save_state_now().as_deref() == Some(&big[..]));
    assert!(g.has_editor() && !g.editor_open());
    if !cfg!(target_os = "macos") {
        assert_eq!(g.open_editor(std::ptr::null_mut(), 1.0), Err("no parent".into()));
        assert_eq!(g.open_editor(300 as *mut c_void, 1.5), Ok((300, 150)));
        assert_eq!((g.editor_open(), g.editor_size()), (true, Some((300, 150))));
        g.close_editor();
        assert!(!g.editor_open());
    }
    // An edit the plugin makes by itself reaches the host, which is told to look.
    let attention = g.attention().unwrap();
    let before = attention.count();
    g.set_param(EDIT, 0.75);
    drop(g);
    until("the edit is announced", || attention.count() > before);
    let mut events = vec![];
    until("the edit arrives", || {
        let mut g = p.lock().unwrap();
        g.idle();
        events.extend(g.take_param_events());
        events.len() == 3
    });
    assert_eq!(events, [ParamEvent::Begin(5), ParamEvent::Value(5, 0.75), ParamEvent::End(5)]);
}

/// Whatever ends the bridge, the host goes on: silence, sound passed through, the last state kept, and the reason.
fn contains_crashes() {
    for (how, code) in [(CRASH, 0xC000_0005), (EXIT, guard::PROCESS_ENDED)] {
        let p = probe();
        let other = probe();
        let mut p = p.lock().unwrap();
        assert!(p.load_state(b"kept"));
        assert!(!p.set_param(how, 1.0));
        assert_eq!(p.stopped(), Some(code), "{how}");
        let (mut l, mut r) = ([0.5f32; 4], [0.5f32; 4]);
        p.process_fx(48000, &mut l, &mut r);
        assert_eq!(l, [0.5; 4], "passed through");
        p.note_on(0, 60, 1.0);
        p.process(48000, &mut l, &mut r);
        assert_eq!((l, r), ([0.0; 4], [0.0; 4]), "silent");
        assert_eq!(p.save_state().as_deref(), Some(&b"kept"[..]));
        // Another instance of the same file lives on: each has its own process.
        let mut o = other.lock().unwrap();
        assert_eq!(o.stopped(), None);
        o.note_on(0, 64, 1.0);
        o.process(48000, &mut l, &mut r);
        assert_eq!(l, [0.5; 4]);
    }
    // In the middle of a block, on the audio thread.
    let p = probe();
    let mut p = p.lock().unwrap();
    let attention = p.attention().unwrap();
    let before = attention.count();
    p.param(0, CRASH_IN_BLOCK, 1.0);
    let (mut l, mut r) = ([0.5f32; 4], [0.5f32; 4]);
    p.process(48000, &mut l, &mut r);
    assert_eq!(l, [0.0; 4]);
    until("the stop is announced", || attention.count() > before);
    assert!(p.stopped().is_some());
}

/// A block that never ends stops the instance after a few seconds.
fn ends_a_hung_plugin() {
    let p = probe();
    let mut p = p.lock().unwrap();
    p.param(0, HANG_IN_BLOCK, 1.0);
    let (mut l, mut r) = ([0.5f32; 4], [0.5f32; 4]);
    let t = Instant::now();
    p.process(48000, &mut l, &mut r);
    assert!(t.elapsed() < Duration::from_secs(7));
    assert_eq!((l, p.stopped()), ([0.0; 4], Some(guard::HUNG)));
}

/// A plugin slow in one call (a few seconds) is not taken for a hung one, and answers again afterwards.
fn waits_out_a_busy_plugin() {
    let p = probe();
    let other = p.clone();
    // The bridge's main thread sleeps 3 s; this side waits for its call.
    let t = std::thread::spawn(move || other.lock().unwrap().set_param(HANG, 0.0));
    t.join().unwrap();
    let mut g = p.lock().unwrap();
    assert_eq!(g.stopped(), None);
    assert!(g.set_param(5, 0.125));
    assert_eq!(g.param_value(5), Some(0.125));
}

/// How long a block takes through the bridge.
fn is_quick() {
    let p = probe();
    let mut p = p.lock().unwrap();
    let (mut l, mut r) = ([0.5f32; 128], [0.5f32; 128]);
    let mut times: Vec<_> = (0..2000)
        .map(|_| {
            let t = Instant::now();
            p.process_fx(48000, &mut l, &mut r);
            t.elapsed()
        })
        .collect();
    times.sort();
    println!("  128 frames through the bridge: median {:?}, 99% {:?}, worst {:?}", times[1000], times[1980], times[1999]);
    assert!(times[1000] < Duration::from_millis(2), "median {:?}", times[1000]);
}

/// Dropped instances leave no process behind.
#[cfg(target_os = "linux")]
fn leaves_nothing_behind() {
    let children = || {
        let me = std::process::id().to_string();
        let ppid = |s: &str| s.rsplit(')').next().and_then(|r| r.split_whitespace().nth(1)).map(String::from);
        std::fs::read_dir("/proc").unwrap().flatten().filter_map(|e| std::fs::read_to_string(e.path().join("stat")).ok()).filter(|s| ppid(s).as_ref() == Some(&me)).count()
    };
    let p = probe();
    assert!(children() > 0);
    drop(p);
    until("the bridges end", || children() == 0);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some(os_bridge::ARG) {
        os_bridge::server::run(&args[1..], Hooks { load, audio_thread: || {}, pump: || {} });
    }
    let tests: &[(&str, fn())] = &[
        ("lists_and_describes", lists_and_describes),
        ("plays", plays),
        ("processes_effects", processes_effects),
        ("parameters_state_and_editor", parameters_state_and_editor),
        ("contains_crashes", contains_crashes),
        ("ends_a_hung_plugin", ends_a_hung_plugin),
        ("waits_out_a_busy_plugin", waits_out_a_busy_plugin),
        ("is_quick", is_quick),
        #[cfg(target_os = "linux")]
        ("leaves_nothing_behind", leaves_nothing_behind),
    ];
    let only = args.iter().find(|a| !a.starts_with('-'));
    for (name, f) in tests.iter().filter(|t| only.is_none_or(|o| t.0.contains(o.as_str()))) {
        println!("test {name} ...");
        f();
        println!("test {name} ... ok");
    }
}
