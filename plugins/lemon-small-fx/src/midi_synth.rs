// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon MIDI Synth: a General MIDI module with sixteen channels in a mixer slot, in the manner of Fruity LSD. Notes come
//! from the MIDI port set in the slot's menu. It plays a SoundFont, or without one the instruments Lemon Studio makes
//! itself (`os_library`), by the engine of Lemon SoundFont Player.

use std::collections::HashMap;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};

use lemon_soundfont::dsp::{Engine, Patch};
use lemon_soundfont::effects::{reverb_gain, Chorus, Reverb};
use lemon_soundfont::profile::Mode;
use lemon_soundfont::sf2::{general_midi_preset, Font};
use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_ui::Rect;

use crate::page::{described, Part};
use crate::planar::{kind, silent};
use crate::{Control, Sound};

const CHANNELS: usize = 16;
/// The channel the drums are on, from 0.
const DRUMS: usize = 9;

/// The General MIDI program names, patch 1 to 128.
pub const GM_NAMES: [&str; 128] = [
    "Acoustic Grand Piano", "Bright Acoustic Piano", "Electric Grand Piano", "Honky-tonk Piano", "Electric Piano 1", "Electric Piano 2", "Harpsichord", "Clavinet",
    "Celesta", "Glockenspiel", "Music Box", "Vibraphone", "Marimba", "Xylophone", "Tubular Bells", "Dulcimer",
    "Drawbar Organ", "Percussive Organ", "Rock Organ", "Church Organ", "Reed Organ", "Accordion", "Harmonica", "Tango Accordion",
    "Acoustic Guitar (nylon)", "Acoustic Guitar (steel)", "Electric Guitar (jazz)", "Electric Guitar (clean)", "Electric Guitar (muted)", "Overdriven Guitar", "Distortion Guitar", "Guitar Harmonics",
    "Acoustic Bass", "Electric Bass (finger)", "Electric Bass (pick)", "Fretless Bass", "Slap Bass 1", "Slap Bass 2", "Synth Bass 1", "Synth Bass 2",
    "Violin", "Viola", "Cello", "Contrabass", "Tremolo Strings", "Pizzicato Strings", "Orchestral Harp", "Timpani",
    "String Ensemble 1", "String Ensemble 2", "Synth Strings 1", "Synth Strings 2", "Choir Aahs", "Voice Oohs", "Synth Voice", "Orchestra Hit",
    "Trumpet", "Trombone", "Tuba", "Muted Trumpet", "French Horn", "Brass Section", "Synth Brass 1", "Synth Brass 2",
    "Soprano Sax", "Alto Sax", "Tenor Sax", "Baritone Sax", "Oboe", "English Horn", "Bassoon", "Clarinet",
    "Piccolo", "Flute", "Recorder", "Pan Flute", "Blown Bottle", "Shakuhachi", "Whistle", "Ocarina",
    "Lead 1 (square)", "Lead 2 (sawtooth)", "Lead 3 (calliope)", "Lead 4 (chiff)", "Lead 5 (charang)", "Lead 6 (voice)", "Lead 7 (fifths)", "Lead 8 (bass + lead)",
    "Pad 1 (new age)", "Pad 2 (warm)", "Pad 3 (polysynth)", "Pad 4 (choir)", "Pad 5 (bowed)", "Pad 6 (metallic)", "Pad 7 (halo)", "Pad 8 (sweep)",
    "FX 1 (rain)", "FX 2 (soundtrack)", "FX 3 (crystal)", "FX 4 (atmosphere)", "FX 5 (brightness)", "FX 6 (goblins)", "FX 7 (echoes)", "FX 8 (sci-fi)",
    "Sitar", "Banjo", "Shamisen", "Koto", "Kalimba", "Bagpipe", "Fiddle", "Shanai",
    "Tinkle Bell", "Agogo", "Steel Drums", "Woodblock", "Taiko Drum", "Melodic Tom", "Synth Drum", "Reverse Cymbal",
    "Guitar Fret Noise", "Breath Noise", "Seashore", "Bird Tweet", "Telephone Ring", "Helicopter", "Applause", "Gunshot",
];

/// The drum kits and the programs that choose them (General MIDI 2's).
const KITS: [&str; 9] = ["Standard kit", "Room kit", "Power kit", "Electronic kit", "Analog kit", "Jazz kit", "Brush kit", "Orchestra kit", "Sound effects"];
const KIT_PROGRAMS: [u8; 9] = [0, 8, 16, 24, 25, 32, 40, 48, 56];

const KNOBS: [Knob; CHANNELS + 3] = [
    percent("volume", "Volume", "VOL", 800),
    switch("reverb", "Reverb", "REVERB", 1),
    switch("chorus", "Chorus", "CHORUS", 0),
    choice("p1", "Channel 1 instrument", "1", &GM_NAMES, 0),
    choice("p2", "Channel 2 instrument", "2", &GM_NAMES, 0),
    choice("p3", "Channel 3 instrument", "3", &GM_NAMES, 0),
    choice("p4", "Channel 4 instrument", "4", &GM_NAMES, 0),
    choice("p5", "Channel 5 instrument", "5", &GM_NAMES, 0),
    choice("p6", "Channel 6 instrument", "6", &GM_NAMES, 0),
    choice("p7", "Channel 7 instrument", "7", &GM_NAMES, 0),
    choice("p8", "Channel 8 instrument", "8", &GM_NAMES, 0),
    choice("p9", "Channel 9 instrument", "9", &GM_NAMES, 0),
    choice("p10", "Channel 10 drums", "10", &KITS, 0),
    choice("p11", "Channel 11 instrument", "11", &GM_NAMES, 0),
    choice("p12", "Channel 12 instrument", "12", &GM_NAMES, 0),
    choice("p13", "Channel 13 instrument", "13", &GM_NAMES, 0),
    choice("p14", "Channel 14 instrument", "14", &GM_NAMES, 0),
    choice("p15", "Channel 15 instrument", "15", &GM_NAMES, 0),
    choice("p16", "Channel 16 instrument", "16", &GM_NAMES, 0),
];
const FIRST: usize = 3;

described!(
    "Lemon MIDI Synth", "MIDI SYNTH", "Lemon Studio's General MIDI module", KNOBS,
    page 640.0 [
        Part::Knobs("OUTPUT", 3),
        Part::Own("BANK", 400.0, 78.0, &[Control::File { id: "bank", x0: 12.0, y0: 18.0, x1: 388.0, y1: 38.0, show: bank_shown, edit: with_bank }]), Part::Row,
        Part::Own("CHANNELS", 624.0, 206.0, &[
            Control::Label { x: 36.0, y: 14.0, text: "1" },
            Control::List { id: "p1", rect: Rect::new(60.0, 10.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 38.0, text: "2" },
            Control::List { id: "p2", rect: Rect::new(60.0, 34.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 62.0, text: "3" },
            Control::List { id: "p3", rect: Rect::new(60.0, 58.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 86.0, text: "4" },
            Control::List { id: "p4", rect: Rect::new(60.0, 82.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 110.0, text: "5" },
            Control::List { id: "p5", rect: Rect::new(60.0, 106.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 134.0, text: "6" },
            Control::List { id: "p6", rect: Rect::new(60.0, 130.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 158.0, text: "7" },
            Control::List { id: "p7", rect: Rect::new(60.0, 154.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 36.0, y: 182.0, text: "8" },
            Control::List { id: "p8", rect: Rect::new(60.0, 178.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 14.0, text: "9" },
            Control::List { id: "p9", rect: Rect::new(360.0, 10.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 38.0, text: "10" },
            Control::List { id: "p10", rect: Rect::new(360.0, 34.0, 220.0, 19.0), names: &KITS },
            Control::Label { x: 336.0, y: 62.0, text: "11" },
            Control::List { id: "p11", rect: Rect::new(360.0, 58.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 86.0, text: "12" },
            Control::List { id: "p12", rect: Rect::new(360.0, 82.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 110.0, text: "13" },
            Control::List { id: "p13", rect: Rect::new(360.0, 106.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 134.0, text: "14" },
            Control::List { id: "p14", rect: Rect::new(360.0, 130.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 158.0, text: "15" },
            Control::List { id: "p15", rect: Rect::new(360.0, 154.0, 220.0, 19.0), names: &GM_NAMES },
            Control::Label { x: 336.0, y: 182.0, text: "16" },
            Control::List { id: "p16", rect: Rect::new(360.0, 178.0, 220.0, 19.0), names: &GM_NAMES },
        ]),
    ],
    sound |rate, v| Box::new(Synth::new(rate, v)),
    with { rings: true }
);

kind!(LemonMidiSynth, MidiSynthKind, "lemon-midi-synth", b"LemonStudioMidSy", [Synthesizer], Generator,
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
);

/// Where the bank's path starts: after the version and the settings.
const AT: usize = 4 * (1 + KNOBS.len());

pub(crate) fn bank(raw: &[u8]) -> String {
    raw.get(AT..).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

pub(crate) fn with_bank(raw: &[u8], path: &str) -> Vec<u8> {
    let mut b = raw.to_vec();
    b.resize(AT, 0);
    b.extend(path.trim().as_bytes());
    b
}

fn bank_shown(raw: &[u8]) -> (String, String) {
    let path = bank(raw);
    if path.is_empty() {
        return ("Lemon Studio's own".into(), "Click to open a SoundFont (.sf2), right-click to type a path or clear it".into());
    }
    let name = Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    (name, if Path::new(&path).is_file() { path } else { format!("Not found: {path}") })
}

type Patches = [Option<Arc<Patch>>; CHANNELS];

/// What the channels are to play: the bank and each one's program.
#[derive(Clone, Debug, PartialEq)]
struct Order {
    bank: String,
    programs: [u8; CHANNELS],
}

/// The fonts open anywhere: several synths share them.
static FONTS: Mutex<Option<HashMap<String, Weak<Font>>>> = Mutex::new(None);

fn font(name: &str, make: impl FnOnce() -> Option<Font>) -> Option<Arc<Font>> {
    let known = |n: &str| FONTS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default().get(n).and_then(Weak::upgrade);
    known(name).or_else(|| {
        let f = Arc::new(make()?);
        let mut fonts = FONTS.lock().unwrap_or_else(|e| e.into_inner());
        let fonts = fonts.get_or_insert_default();
        fonts.retain(|_, w| w.strong_count() > 0);
        fonts.insert(name.into(), Arc::downgrade(&f));
        Some(f)
    })
}

/// Finds the channels' instruments, opening or making their fonts.
fn filled(order: &Order) -> Patches {
    let whole = if order.bank.is_empty() { None } else { font(&format!("file {}", order.bank), || Font::open(Path::new(&order.bank)).ok()) };
    let ids: Vec<(u16, u16)> = whole.iter().flat_map(|f| f.presets.iter().map(|p| (p.bank, p.program))).collect();
    std::array::from_fn(|ch| {
        let program = order.programs[ch];
        if let Some(f) = &whole {
            let (b, p) = general_midi_preset(&ids, if ch == DRUMS { 128 } else { 0 }, program.into())?;
            return Some(Arc::new(Patch { font: f.clone(), preset: f.find(b, p), overrides: Default::default() }));
        }
        let f = if ch == DRUMS {
            font("drums", || Font::parse(&os_library::drum_kit()).ok())
        } else {
            let i = os_library::for_program(program);
            font(i.name, || Font::parse(&i.soundfont()).ok())
        }?;
        Some(Arc::new(Patch { font: f, preset: Some(0), overrides: Default::default() }))
    })
}

/// To the thread that opens fonts: an order, or patches to let go of there.
enum Job {
    Fill(Box<Order>),
    Free(#[allow(dead_code)] Box<Patches>),
}

struct Synth {
    rate: u32,
    volume: f32,
    reverb_on: bool,
    chorus_on: bool,
    parts: Vec<Engine>,
    order: Order,
    /// The settings' programs: a program change counts until its setting moves.
    set: [i32; CHANNELS],
    asked: Option<Order>,
    jobs: Sender<Job>,
    made: Receiver<Box<Patches>>,
    /// Notes that came before the first fonts did.
    waiting: Vec<(u8, u8, f32)>,
    ready: bool,
    /// Channels at volume 0 or expression 0: the player only makes those very quiet.
    shut: [[bool; 2]; CHANNELS],
    wet: [Vec<f32>; 2],
    unheard: [Vec<f32>; 2],
    reverb: Reverb,
    chorus: Chorus,
    silent: u64,
}

impl Synth {
    fn new(rate: u32, v: &[i32]) -> Synth {
        let (jobs, todo) = channel::<Job>();
        let (done, made) = channel();
        std::thread::spawn(move || {
            while let Ok(first) = todo.recv() {
                // Only the newest order counts.
                let order = std::iter::once(first).chain(todo.try_iter()).filter_map(|j| if let Job::Fill(o) = j { Some(o) } else { None }).last();
                if order.is_some_and(|o| done.send(Box::new(filled(&o))).is_err()) {
                    return;
                }
            }
        });
        let mut s = Synth {
            rate,
            volume: 1.0,
            reverb_on: false,
            chorus_on: false,
            parts: (0..CHANNELS)
                .map(|_| {
                    let mut e = Engine::new(rate as f32);
                    e.mode = Mode::Modern;
                    e
                })
                .collect(),
            order: Order { bank: String::new(), programs: [0; CHANNELS] },
            set: [-1; CHANNELS],
            asked: None,
            jobs,
            made,
            waiting: Vec::with_capacity(64),
            ready: false,
            shut: Default::default(),
            wet: Default::default(),
            unheard: Default::default(),
            reverb: Reverb::new(f64::from(rate)),
            chorus: Chorus::new(f64::from(rate)),
            silent: u64::MAX / 2,
        };
        s.take(v);
        s
    }

    fn take(&mut self, v: &[i32]) {
        // The knob's square: half way is a quarter of the level.
        self.volume = (v[0] as f32 / 1000.0).powi(2);
        (self.reverb_on, self.chorus_on) = (v[1] != 0, v[2] != 0);
        for ch in 0..CHANNELS {
            let p = v[FIRST + ch];
            if p != self.set[ch] {
                self.set[ch] = p;
                self.order.programs[ch] = if ch == DRUMS { KIT_PROGRAMS[p.clamp(0, 8) as usize] } else { p.clamp(0, 127) as u8 };
            }
        }
    }

    /// Asks for the instruments when others are wanted, and takes those that are ready.
    fn refill(&mut self) {
        // Nothing is opened before a note or a sound needs it to be: a synth that only sits in a project is light.
        if self.asked.as_ref() != Some(&self.order) {
            self.asked = Some(self.order.clone());
            let _ = self.jobs.send(Job::Fill(Box::new(self.order.clone())));
        }
        while let Ok(patches) = self.made.try_recv() {
            for (e, p) in self.parts.iter_mut().zip(patches.iter()) {
                e.set_patch(p.clone());
            }
            let _ = self.jobs.send(Job::Free(patches));
            self.ready = true;
            for (ch, key, velocity) in std::mem::take(&mut self.waiting) {
                self.parts[usize::from(ch)].note_on(key, velocity, None);
            }
        }
    }
}

impl Sound for Synth {
    fn set(&mut self, v: &[i32]) {
        self.take(v);
    }
    fn set_state(&mut self, raw: &[u8]) {
        self.order.bank = bank(raw);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.parts.iter_mut().for_each(|e| e.set_rate(rate as f32));
        (self.reverb, self.chorus) = (Reverb::new(f64::from(rate)), Chorus::new(f64::from(rate)));
    }
    fn reset(&mut self) {
        self.waiting.clear();
        for e in &mut self.parts {
            e.reset();
            e.take_ended();
        }
        (self.reverb, self.chorus) = (Reverb::new(f64::from(self.rate)), Chorus::new(f64::from(self.rate)));
    }
    fn is_quiet(&self) -> bool {
        self.waiting.is_empty() && self.silent > 4 * u64::from(self.rate)
    }
    fn event(&mut self, event: &NoteEvent<()>) {
        match *event {
            NoteEvent::NoteOn { channel, note, velocity, .. } => {
                self.silent = 0;
                let ch = channel & 15;
                if self.ready {
                    self.parts[usize::from(ch)].note_on(note, velocity, None);
                } else if self.waiting.len() < 64 {
                    self.waiting.push((ch, note, velocity));
                }
            }
            NoteEvent::NoteOff { channel, note, .. } | NoteEvent::Choke { channel, note, .. } => {
                self.waiting.retain(|w| (w.0, w.1) != (channel & 15, note));
                self.parts[usize::from(channel & 15)].note_off(note, None);
            }
            NoteEvent::MidiProgramChange { channel, program, .. } => self.order.programs[usize::from(channel & 15)] = program & 127,
            NoteEvent::MidiPitchBend { channel, value, .. } => self.parts[usize::from(channel & 15)].edit_controls(|c| c.bend = 2.0 * value - 1.0),
            NoteEvent::MidiChannelPressure { channel, pressure, .. } => self.parts[usize::from(channel & 15)].edit_controls(|c| c.pressure = pressure),
            NoteEvent::MidiCC { channel, cc, value, .. } => {
                let e = &mut self.parts[usize::from(channel & 15)];
                let shut = &mut self.shut[usize::from(channel & 15)];
                match cc {
                    7 => shut[0] = value <= 0.0,
                    11 => shut[1] = value <= 0.0,
                    121 => shut[1] = false,
                    _ => {}
                }
                match cc {
                    7 | 10 | 11 | 74 => e.set_channel_control(0, cc, value),
                    64 => e.set_sustain(0, value >= 0.5),
                    66 => e.set_sostenuto(0, value >= 0.5),
                    120 => e.reset(),
                    121 => {
                        e.edit_controls(|c| (c.bend, c.pressure, c.cc[1]) = (0.0, 0.0, 0.0));
                        e.set_channel_control(0, 11, 1.0);
                        e.set_sustain(0, false);
                    }
                    123..=127 => (0..128).for_each(|k| e.note_off(k, None)),
                    _ => e.edit_controls(|c| c.cc[usize::from(cc & 127)] = value),
                }
            }
            _ => {}
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.refill();
        let n = left.len();
        self.wet.iter_mut().chain(&mut self.unheard).for_each(|w| {
            w.clear();
            w.resize(n, 0.0);
        });
        let [l, r] = &mut self.wet;
        let [no_l, no_r] = &mut self.unheard;
        for (e, shut) in self.parts.iter_mut().zip(&self.shut).filter(|p| p.0.has_voices()) {
            if shut[0] || shut[1] {
                e.render(no_l, no_r);
            } else {
                e.render(l, r);
            }
            e.take_ended();
        }
        self.silent = if silent(l, r) { self.silent.saturating_add(n as u64) } else { 0 };
        if self.silent > 4 * u64::from(self.rate) {
            return;
        }
        let (rt, energy) = Reverb::settings(128);
        let wet = reverb_gain(rt, energy) as f32;
        for i in 0..n {
            let x = 0.5 * (l[i] + r[i]);
            if self.chorus_on {
                self.chorus.run(x, Chorus::gain(128), &mut l[i], &mut r[i]);
            }
            if self.reverb_on {
                self.reverb.run(x, rt, wet, &mut l[i], &mut r[i]);
            }
            left[i] += l[i] * self.volume;
            right[i] += r[i] * self.volume;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(channel: u8, note: u8) -> NoteEvent<()> {
        NoteEvent::NoteOn { timing: 0, voice_id: None, channel, note, velocity: 0.8 }
    }

    /// Plays until the first fonts are there, then half a second; the peak and how loud it is at the end.
    fn heard(s: &mut Synth, events: &[NoteEvent<()>]) -> f32 {
        events.iter().for_each(|e| s.event(e));
        for _ in 0..3000 {
            s.process(&mut [0.0; 64], &mut [0.0; 64]);
            if s.ready {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(s.ready);
        let (mut l, mut r) = (vec![0.0; 24000], vec![0.0; 24000]);
        s.process(&mut l, &mut r);
        l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn channels_play_their_own_instruments() {
        let mut s = Synth::new(48000, &SPEC.start());
        assert!(s.is_quiet());
        // A note that comes before its instrument is ready still sounds.
        assert!(heard(&mut s, &[on(0, 60)]) > 0.01);
        s.event(&NoteEvent::NoteOff { timing: 0, voice_id: None, channel: 0, note: 60, velocity: 0.0 });
        assert!(heard(&mut s, &[on(9, 38)]) > 0.01);
        // Silenced by the channel's volume.
        s.reset();
        s.event(&NoteEvent::MidiCC { timing: 0, channel: 2, cc: 7, value: 0.0 });
        let left = heard(&mut s, &[on(2, 60)]);
        assert!(left < 1e-3, "{left}");
        let mut long = vec![0.0; 6 * 48000];
        s.reset();
        s.process(&mut long.clone(), &mut long);
        assert!(s.is_quiet());
    }

    #[test]
    fn a_program_change_counts_until_the_setting_moves() {
        let mut v = SPEC.start();
        let mut s = Synth::new(48000, &v);
        s.event(&NoteEvent::MidiProgramChange { timing: 0, channel: 3, program: 40 });
        s.set(&v);
        assert_eq!(s.order.programs[3], 40);
        v[FIRST + 3] = 12;
        s.set(&v);
        assert_eq!(s.order.programs[3], 12);
        v[FIRST + DRUMS] = 4;
        s.set(&v);
        assert_eq!(s.order.programs[DRUMS], 25);
    }

    #[test]
    fn a_bank_is_kept_and_a_missing_one_falls_back() {
        let b = with_bank(&crate::params::default_state(SPEC), " /nowhere/a.sf2 ");
        assert_eq!(bank(&b), "/nowhere/a.sf2");
        assert!(bank_shown(&b).1.starts_with("Not found"));
        assert_eq!(bank(&with_bank(&b, "")), "");
        assert!(filled(&Order { bank: "/nowhere/a.sf2".into(), programs: [0; 16] })[DRUMS].is_some());
    }
}
