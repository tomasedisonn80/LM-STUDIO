// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's voice tuner (Lemon Voice Tuner): one voice corrected to a scale or to played notes, or a chord of up
//! to nine, with formants, vibrato, spread and an arpeggiator.
//!
//! The controls, the five modes and what the numbers mean follow Image-Line's public manual page of PitchHiker. The
//! engine ([`super::voice`]) and every time the manual does not give are Lemon Studio's own.

use super::knob::*;
use super::parts::*;
use super::planar::Planar;
use super::voice::{note_of, ratio, Shifter, Sing};

pub const MODE: usize = 0;
pub const RANGE: usize = 1;
pub const SNAPPING: usize = 2;
pub const OCTAVE: usize = 3;
pub const ROOT: usize = 4;
pub const SCALE: usize = 5;
/// Twelve switches from C up, for the Custom scale.
pub const KEYS: usize = 6;
pub const SPEED: usize = 18;
pub const STABILIZATION: usize = 19;
pub const RESPONSE: usize = 20;
pub const AMOUNT: usize = 21;
pub const SIBILANTS: usize = 22;
pub const OCTAVE_FILTER: usize = 23;
pub const MIDI: usize = 24;
pub const GATE: usize = 25;
pub const VELOCITY: usize = 26;
pub const FORMANTS: usize = 27;
pub const PRESERVE: usize = 28;
pub const FOLLOW: usize = 29;
pub const GLIDE: usize = 30;
pub const HUMANIZE: usize = 31;
pub const DETUNE: usize = 32;
pub const SPREAD: usize = 33;
pub const VIBRATO: usize = 34;
pub const VIBRATO_RATE: usize = 35;
pub const LEAD: usize = 36;
pub const OFFSETS: usize = 37;
pub const ARP: usize = 45;
pub const PERIOD: usize = 46;
pub const TEMPO: usize = 47;
pub const INCREMENT: usize = 48;
pub const ADAPTIVE: usize = 49;
pub const BOUNDARY: usize = 50;
pub const SHAPE: usize = 51;
pub const PARAMS: usize = 52;

const HOLD: i32 = 1;
const PARALLEL: i32 = 2;
const UP: i32 = 3;
const DOWN: i32 = 4;
/// The most voices at once: eight sliders and the lead.
const VOICES: usize = 9;

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
/// The scales as bits from the root up; Custom reads the switches.
const SCALES: [(&str, u16); 18] = [
    ("Chromatic", 0xFFF),
    ("Major", bits(&[0, 2, 4, 5, 7, 9, 11])),
    ("Minor", bits(&[0, 2, 3, 5, 7, 8, 10])),
    ("Harmonic minor", bits(&[0, 2, 3, 5, 7, 8, 11])),
    ("Melodic minor", bits(&[0, 2, 3, 5, 7, 9, 11])),
    ("Dorian", bits(&[0, 2, 3, 5, 7, 9, 10])),
    ("Phrygian", bits(&[0, 1, 3, 5, 7, 8, 10])),
    ("Lydian", bits(&[0, 2, 4, 6, 7, 9, 11])),
    ("Mixolydian", bits(&[0, 2, 4, 5, 7, 9, 10])),
    ("Locrian", bits(&[0, 1, 3, 5, 6, 8, 10])),
    ("Major penta", bits(&[0, 2, 4, 7, 9])),
    ("Minor penta", bits(&[0, 3, 5, 7, 10])),
    ("Blues", bits(&[0, 3, 5, 6, 7, 10])),
    ("Whole tone", bits(&[0, 2, 4, 6, 8, 10])),
    ("Diminished", bits(&[0, 2, 3, 5, 6, 8, 9, 11])),
    ("Major triad", bits(&[0, 4, 7])),
    ("Minor triad", bits(&[0, 3, 7])),
    ("Custom", 0),
];
const SCALE_NAMES: [&str; SCALES.len()] = {
    let mut n = [""; SCALES.len()];
    let mut i = 0;
    while i < n.len() {
        n[i] = SCALES[i].0;
        i += 1;
    }
    n
};

const fn bits(steps: &[u16]) -> u16 {
    let (mut i, mut b) = (0, 0);
    while i < steps.len() {
        b |= 1 << steps[i];
        i += 1;
    }
    b
}

const SEMITONES: Unit = Unit::Linear(0.01, 2, " st");
const WHOLE: Unit = Unit::Linear(1.0, 0, " st");
const fn key(id: &'static str, name: &'static str, cap: &'static str, on: i32) -> Knob {
    switch(id, name, cap, on)
}
const fn offset(id: &'static str, name: &'static str, cap: &'static str) -> Knob {
    knob(id, name, cap, (-12, 12), 0, WHOLE)
}

pub const KNOBS: [Knob; PARAMS] = [
    choice("mode", "Mode", "MODE", &["Mono", "Hold", "Parallel", "Rotate Up", "Rotate Down"], 0),
    choice("vocal-range", "Vocal range", "RANGE", &["Bass", "Bari/Tenor", "Alto/Soprano"], 1),
    choice("snapping", "Snapping", "SNAPPING", &["Relative", "Absolute"], 0),
    knob("octave", "Octave", "OCTAVE", (0, 9), 5, Unit::Linear(1.0, 0, "")),
    choice("root", "Root", "ROOT", &NOTES, 0),
    choice("scale", "Scale", "SCALE", &SCALE_NAMES, 0),
    key("key-c", "C", "C", 1),
    key("key-c-sharp", "C sharp", "C#", 0),
    key("key-d", "D", "D", 1),
    key("key-d-sharp", "D sharp", "D#", 0),
    key("key-e", "E", "E", 1),
    key("key-f", "F", "F", 1),
    key("key-f-sharp", "F sharp", "F#", 0),
    key("key-g", "G", "G", 1),
    key("key-g-sharp", "G sharp", "G#", 0),
    key("key-a", "A", "A", 1),
    key("key-a-sharp", "A sharp", "A#", 0),
    key("key-b", "B", "B", 1),
    percent("speed", "Correction speed", "SPEED", 500),
    percent("stabilization", "Stabilization", "STABILIZE", 250),
    percent("response", "Response", "RESPONSE", 500),
    percent("amount", "Amount", "AMOUNT", 1000),
    knob("sibilants", "Sibilant pass", "SIBILANTS", (0, 2000), 1000, PERCENT),
    switch("octave-filter", "Octave filter", "OCT FILTER", 0),
    switch("midi", "MIDI", "MIDI", 0),
    switch("gate", "Gate", "GATE", 1),
    switch("velocity", "Velocity", "VELOCITY", 0),
    choice("formants", "Formants", "FORMANTS", &["Preserve", "Follow"], 0),
    knob("preserve", "Formant shift", "SHIFT", (-1200, 1200), 0, SEMITONES),
    knob("follow", "Formant follow", "FOLLOW", (-1000, 1000), 1000, PERCENT),
    percent("glide", "Gliding speed", "GLIDE", 700),
    percent("humanize", "Humanization", "HUMANIZE", 0),
    knob("detune", "Detuning", "DETUNE", (-1200, 1200), 0, SEMITONES),
    knob("spread", "Spread", "SPREAD", (-1000, 1000), 0, PERCENT),
    percent("vibrato", "Vibrato amount", "AMOUNT", 0),
    knob("vibrato-rate", "Vibrato rate", "RATE", (0, 1000), 440, Unit::Log(2.0, 20.0, "Hz")),
    switch("lead", "Lead voice", "LEAD", 1),
    offset("offset-1", "Offset 1", "1"),
    offset("offset-2", "Offset 2", "2"),
    offset("offset-3", "Offset 3", "3"),
    offset("offset-4", "Offset 4", "4"),
    offset("offset-5", "Offset 5", "5"),
    offset("offset-6", "Offset 6", "6"),
    offset("offset-7", "Offset 7", "7"),
    offset("offset-8", "Offset 8", "8"),
    switch("arpeggiator", "Arpeggiator", "ENABLE", 0),
    knob("period", "Arpeggiator period", "PERIOD", (1, 160), 5, Unit::Linear(0.1, 1, "")),
    switch("tempo", "Arpeggiator tempo sync", "TEMPO", 1),
    knob("increment", "Increment", "INCREMENT", (-12, 12), 2, WHOLE),
    choice("adaptive", "Increment from", "STEP", &["Manual", "Adaptive"], 0),
    choice("boundary", "Boundary", "BOUNDARY", &["Wrap", "Fold"], 0),
    choice("shape", "Arpeggiator shape", "SHAPE", &["Linear", "Sine", "Random", "Runs", "Shuffle", "Wanderer"], 0),
];

/// The notes the settings make active, as bits from C up.
pub fn active(v: &[i32]) -> u16 {
    let k = v[SCALE].clamp(0, SCALES.len() as i32 - 1) as usize;
    if k == SCALES.len() - 1 {
        return (0..12).fold(0, |b, i| b | u16::from(v[KEYS + i] != 0) << i);
    }
    let (b, root) = (SCALES[k].1, v[ROOT].clamp(0, 11) as u16);
    ((b << root) | (b >> (12 - root))) & 0xFFF
}

/// The active note nearest `note`; with none active, the note itself.
fn nearest(note: f32, active: u16) -> f32 {
    let from = note.round() as i32;
    (from - 7..=from + 7)
        .filter(|n| active >> n.rem_euclid(12) & 1 == 1)
        .map(|n| n as f32)
        .min_by(|a, b| (a - note).abs().total_cmp(&(b - note).abs()))
        .unwrap_or(note)
}

/// The arpeggiator's walk through the active notes.
#[derive(Clone, Copy, Default)]
struct Walk {
    /// Where it is, in semitones above the root's octave, or in steps for the shapes with a course of their own.
    place: f32,
    back: bool,
    run: f32,
    step: u32,
    clock: f64,
    order: [u8; 12],
}

/// How often the voices' pitches are worked out, in frames.
const TICK: u32 = 32;

pub struct VoiceTuner {
    rate: u32,
    bpm: f64,
    beats: Option<f64>,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    shifter: Shifter,
    tick: u32,
    sing: [Sing; VOICES],
    count: usize,
    /// The pitch sung as the octave filter lets it through, the note it is drawn to and one that may replace it.
    sung: f32,
    jump: u32,
    note: Option<f32>,
    next: f32,
    waited: f32,
    /// The voices' notes on their way, and the correction.
    gliding: [Option<f32>; VOICES],
    correction: f32,
    easing: f32,
    vibrato: f32,
    phase: f32,
    held: [f32; 128],
    drift: [(f32, f32, f32); VOICES],
    noise: Noise,
    walk: Walk,
    open: Pole,
    silent: bool,
    shown: [f32; 3],
}

fn window(rate: u32, range: i32) -> usize {
    // 43, 21 and 11 ms at 44.1 and 48 kHz, as long at twice the rate.
    let base = [2048, 1024, 512][range.clamp(0, 2) as usize];
    base * ((rate as usize + 24000) / 48000).clamp(1, 4)
}

impl VoiceTuner {
    pub fn new(rate: u32, v: &[i32]) -> VoiceTuner {
        let ints: [i32; PARAMS] = std::array::from_fn(|k| v[k]);
        VoiceTuner {
            rate,
            bpm: 120.0,
            beats: None,
            ints,
            v: values(&KNOBS, &ints),
            shifter: Shifter::new(rate, window(rate, ints[RANGE]), VOICES),
            tick: 0,
            sing: [Sing { ratio: 1.0, formant: 1.0, gain: 0.0, pan: 0.0, width: 0.0 }; VOICES],
            count: 0,
            sung: 60.0,
            jump: 0,
            note: None,
            next: 0.0,
            waited: 0.0,
            gliding: [None; VOICES],
            correction: 0.0,
            easing: 1.0,
            vibrato: 0.0,
            phase: 0.0,
            held: [0.0; 128],
            drift: [(0.0, 0.0, 0.0); VOICES],
            noise: Noise::default(),
            walk: Walk { order: std::array::from_fn(|i| i as u8), ..Walk::default() },
            open: Pole(0.0),
            silent: false,
            shown: [0.0; 3],
        }
    }

    fn played(&self) -> impl Iterator<Item = usize> + '_ {
        (0..128).filter(|&n| self.held[n] > 0.0)
    }

    /// The step the arpeggiator takes now, if it takes one.
    fn steps(&mut self, seconds: f64) -> bool {
        let period = f64::from(self.v[PERIOD]);
        let was = self.walk.clock;
        self.walk.clock = match (self.v[TEMPO] > 0.5, self.beats) {
            (true, Some(beats)) => beats / period,
            (true, None) => was + seconds * self.bpm / 60.0 / period,
            _ => was + seconds / period,
        };
        self.walk.clock.floor() != was.floor()
    }

    /// The arpeggiator's note for the note sung.
    fn arpeggio(&mut self, sung: f32, active: u16, seconds: f64) -> f32 {
        let root = self.ints[ROOT] as f32;
        let count = active.count_ones().max(1);
        if self.steps(seconds) {
            let v = &self.v;
            let w = &mut self.walk;
            let mut step = v[INCREMENT];
            if v[ADAPTIVE] > 0.5 {
                let above = |n: i32| (n - self.ints[ROOT]).rem_euclid(12) as f32;
                let mean = (0..12).filter(|n| active >> n & 1 == 1).map(above).sum::<f32>() / count as f32;
                step = (sung - root).rem_euclid(12.0) - mean;
            }
            let any = 0.5 + 0.5 * self.noise.next();
            w.step = w.step.wrapping_add(1);
            let fold = v[BOUNDARY] > 0.5;
            let mut go = match v[SHAPE] as i32 {
                2 => step * any,
                3 => {
                    if w.run <= 0.0 {
                        w.run = 12.0 * any;
                        w.place = 12.0 * (0.5 + 0.5 * self.noise.next());
                    }
                    w.run -= step.abs().max(0.5);
                    step
                }
                4 => {
                    // A new order each time round; folding, every other round goes back through the same one.
                    let n = count;
                    let at = w.step % n;
                    if at == 0 && (!fold || w.step / n % 2 == 0) {
                        for i in (1..n as usize).rev() {
                            let j = ((0.5 + 0.5 * self.noise.next()) * (i + 1) as f32) as usize;
                            w.order.swap(i, j.min(i));
                        }
                    }
                    let k = if fold && w.step / n % 2 == 1 { n - 1 - at } else { at };
                    let nth = w.order[..].iter().filter(|&&o| u32::from(o) < n).nth(k as usize).copied().unwrap_or(0);
                    let above = (0..12).filter(|s| active >> (s + self.ints[ROOT]).rem_euclid(12) & 1 == 1).nth(nth as usize);
                    w.place = above.unwrap_or(0) as f32;
                    0.0
                }
                5 => {
                    let lean = (0.5 + step.abs() / 24.0).min(1.0);
                    if any < lean { step } else { -step }
                }
                _ => step,
            };
            if w.back {
                go = -go;
            }
            w.place += go;
            if fold && !(0.0..12.0).contains(&w.place) && v[SHAPE] as i32 != 4 {
                w.back = !w.back;
                w.place = (if w.place < 0.0 { -w.place } else { 24.0 - w.place }).clamp(0.0, 11.99);
            }
            w.place = w.place.rem_euclid(12.0);
        }
        let place = if self.v[SHAPE] as i32 == 1 {
            // Slower towards both ends.
            6.0 - 6.0 * (std::f32::consts::PI * self.walk.place / 12.0).cos()
        } else {
            self.walk.place
        };
        // In the octave sung in, from the root up.
        let octave = ((sung - root) / 12.0).floor() * 12.0;
        nearest(octave + root + place, active)
    }

    /// The voices' pitches for the sound that comes out now.
    fn control(&mut self) {
        let v = self.v;
        let seconds = TICK as f32 / self.rate as f32;
        let midi = v[MIDI] > 0.5;
        let absolute = v[SNAPPING] > 0.5;
        let played = self.played().next().is_some();
        self.silent = midi && v[GATE] > 0.5 && !played;
        let Some(hz) = self.shifter.pitch() else {
            // A pause: the next note starts afresh.
            self.easing = 1.0 - v[HUMANIZE] / 100.0;
            self.vibrato = 0.0;
            self.shown = [0.0; 3];
            return;
        };
        let mut sung = note_of(hz);
        if v[OCTAVE_FILTER] > 0.5 && ((sung - self.sung).abs() - 12.0).abs() < 1.5 && self.jump < (0.08 / seconds) as u32 {
            self.jump += 1;
            sung += if sung > self.sung { -12.0 } else { 12.0 };
        } else {
            self.jump = 0;
        }
        self.sung = sung;
        let free = midi && !played;
        let mask = if midi { self.played().fold(0u16, |b, n| b | 1 << (n % 12)) } else { active(&self.ints) };
        let low = self.played().next().unwrap_or(0) as f32;
        // The note the lead voice is drawn to.
        let want = if free {
            sung
        } else if v[ARP] > 0.5 {
            self.arpeggio(sung, mask, f64::from(seconds))
        } else if midi && absolute && v[MODE] == 0.0 {
            self.played().map(|n| n as f32).min_by(|a, b| (a - sung).abs().total_cmp(&(b - sung).abs())).unwrap_or(sung)
        } else {
            nearest(sung, mask)
        };
        let firm = v[STABILIZATION] / 100.0;
        let note = match self.note {
            _ if free => sung,
            Some(old) if v[ARP] < 0.5 && old != want && mask >> (old as i32).rem_euclid(12) & 1 == 1 => {
                // Held until the voice is well past the middle, for as long as a slow response asks.
                self.waited = if self.next == want { self.waited + seconds } else { 0.0 };
                self.next = want;
                let past = (sung - old).abs() - (sung - want).abs();
                let wait = 0.12 * (1.0 - v[RESPONSE] / 100.0);
                if (past > firm && self.waited >= wait) || past > 3.0 { want } else { old }
            }
            _ => want,
        };
        if self.note != Some(note) && !free {
            self.easing = 1.0 - v[HUMANIZE] / 100.0;
            self.vibrato = 0.0;
            self.waited = 0.0;
        }
        self.note = Some(note);
        self.easing += (1.0 - self.easing) * settle(0.05 + 0.5 * v[HUMANIZE] / 100.0, 1.0 / seconds);
        self.vibrato += (1.0 - self.vibrato) * settle(0.4, 1.0 / seconds);
        // The correction without glides: from nearly half a second to at once.
        let speed = 0.4 * (1.0 - v[SPEED] / 100.0).powi(2);
        self.correction += (note - sung - self.correction) * settle(speed, 1.0 / seconds);
        let lead = sung + self.correction * v[AMOUNT] / 100.0 * self.easing;

        // The voices' notes: how far each is from the lead's.
        let mut notes = [(0.0f32, 1.0f32); VOICES];
        let mut n = 0;
        let mut add = |note: f32, gain: f32| {
            if n < VOICES {
                notes[n] = (note, gain);
                n += 1;
            }
        };
        let loud = |held: &[f32; 128], class: i32| {
            if v[VELOCITY] < 0.5 || !midi {
                return 1.0;
            }
            // 127 is full, 64 is -12 dB, 32 is -24 dB (manual).
            let k = held.iter().enumerate().filter(|(n, h)| **h > 0.0 && (class < 0 || *n as i32 % 12 == class)).map(|(_, h)| *h).fold(0.0, f32::max);
            k * k
        };
        let octave = 12.0 * ((note / 12.0).floor());
        match v[MODE] as i32 {
            _ if free => add(note, 1.0),
            HOLD if midi && absolute => self.played().take(8).for_each(|k| add(k as f32, loud(&self.held, k as i32 % 12))),
            HOLD => (0..12).filter(|k| mask >> k & 1 == 1).take(8).for_each(|k| add(octave + k as f32, loud(&self.held, k))),
            PARALLEL => {
                let mut led = v[LEAD] < 0.5;
                for k in 0..8 {
                    let off = v[OFFSETS + k];
                    if off != 0.0 {
                        let to = nearest(note + off, mask);
                        add(to, loud(&self.held, to as i32 % 12));
                    } else if !led {
                        led = true;
                        add(note, loud(&self.held, (note as i32).rem_euclid(12)));
                    }
                }
                if !led {
                    add(note, 1.0);
                }
            }
            m @ (UP | DOWN) => {
                // Each note of the chord above the lead's, or below it, in keyboard order.
                for k in (0..12).filter(|k| mask >> k & 1 == 1).take(8) {
                    let off = (k as f32 - note).rem_euclid(12.0);
                    let off = if m == DOWN && off > 0.0 { off - 12.0 } else { off };
                    add(note + off, loud(&self.held, k));
                }
            }
            _ => add(note, loud(&self.held, if absolute { -1 } else { (note as i32).rem_euclid(12) })),
        }
        if n == 0 {
            (notes[0], n) = ((note, 1.0), 1);
        }
        // Absolute: a fixed register.
        if absolute && !free {
            let least = notes[..n].iter().map(|x| x.0).fold(f32::MAX, f32::min);
            let floor = if midi { low } else { 12.0 * v[OCTAVE] };
            let own = midi && matches!(v[MODE] as i32, 0 | HOLD);
            if !own {
                let move_by = ((floor - least) / 12.0).ceil() * 12.0;
                notes[..n].iter_mut().for_each(|x| x.0 += move_by);
            }
        }
        // Detuning: one voice is moved, several are drawn together or apart.
        let detune = v[DETUNE];
        if n == 1 {
            notes[0].0 += if free { 0.0 } else { detune };
        } else {
            let mean = notes[..n].iter().map(|x| x.0).sum::<f32>() / n as f32;
            notes[..n].iter_mut().for_each(|x| x.0 += (mean - x.0) * detune / 12.0);
        }
        self.phase = (self.phase + v[VIBRATO_RATE] * (1.0 + 0.08 * self.drift[0].1) * seconds).fract();
        let vibrato = (std::f32::consts::TAU * self.phase).sin() * v[VIBRATO] / 100.0 * self.vibrato * if free { 0.0 } else { 1.0 };
        let glide = settle(0.5 * (1.0 - v[GLIDE] / 100.0).powi(2), 1.0 / seconds);
        let spread = v[SPREAD] / 100.0;
        let level = 1.0 / (n as f32).sqrt();
        for k in 0..VOICES {
            if k >= n {
                self.sing[k].gain = 0.0;
                self.gliding[k] = None;
                continue;
            }
            let from = self.gliding[k].unwrap_or(notes[k].0);
            let to = from + (notes[k].0 - from) * glide;
            self.gliding[k] = Some(to);
            // The voice's own scoops come along: what the correction leaves of them is the lead's.
            let out = to + (lead - note) + vibrato;
            let shift = out - sung;
            // A slow walk through the stereo field, its speed changing all the time.
            let d = &mut self.drift[k];
            d.1 += (self.noise.next() - d.1) * settle(0.02, 1.0);
            d.2 = (d.2 + (0.09 + 0.6 * d.1) * seconds).rem_euclid(1.0);
            d.0 = (std::f32::consts::TAU * d.2).sin();
            let row = if n > 1 { 2.0 * k as f32 / (n - 1) as f32 - 1.0 } else { 0.0 };
            let formant = if free {
                1.0
            } else if v[FORMANTS] > 0.5 {
                ratio(shift * v[FOLLOW] / 100.0)
            } else {
                ratio(v[PRESERVE])
            };
            self.sing[k] = Sing {
                ratio: ratio(shift),
                formant: formant.clamp(0.25, 4.0),
                gain: notes[k].1 * level,
                pan: if spread >= 0.0 { row * spread } else { d.0 * -spread },
                width: if spread < 0.0 && n == 1 { 0.0 } else { spread.abs() },
            };
        }
        self.count = n;
        self.shown = [sung, note, lead + vibrato];
    }
}

impl Planar for VoiceTuner {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            let range = self.ints[RANGE];
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.v = values(&KNOBS, &self.ints);
            if self.ints[RANGE] != range {
                self.shifter = Shifter::new(self.rate, window(self.rate, self.ints[RANGE]), VOICES);
            }
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = VoiceTuner { bpm: self.bpm, ..VoiceTuner::new(rate, &self.ints) };
    }
    fn reset(&mut self) {
        *self = VoiceTuner { bpm: self.bpm, ..VoiceTuner::new(self.rate, &self.ints) };
    }
    fn set_tempo(&mut self, bpm: f64) {
        self.bpm = bpm;
    }
    fn set_beats(&mut self, beats: Option<f64>) {
        self.beats = beats;
    }
    fn latency(&self) -> usize {
        self.shifter.latency()
    }
    fn note(&mut self, key: u8, velocity: Option<f32>) {
        if let Some(k) = self.held.get_mut(usize::from(key)) {
            *k = velocity.map_or(0.0, |v| v.max(1.0 / 127.0));
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let k = settle(0.004, self.rate as f32);
        for (l, r) in left.iter_mut().zip(right) {
            if self.tick == 0 {
                self.tick = TICK;
                self.control();
                // The song goes on inside a block.
                if let Some(b) = &mut self.beats {
                    *b += f64::from(TICK) / f64::from(self.rate) * self.bpm / 60.0;
                }
            }
            self.tick -= 1;
            let (wet, dry, air) = self.shifter.next([*l, *r], &self.sing[..self.count.max(1)]);
            let open = self.open.low(if self.silent { 0.0 } else { 1.0 }, k);
            // The sibilants pass by the voices; what is not passed is sung like the rest.
            let pass = self.v[SIBILANTS] / 100.0;
            let share = air * pass.min(1.0);
            (*l, *r) = (
                (wet[0] * (1.0 - share) + dry[0] * air * pass) * open,
                (wet[1] * (1.0 - share) + dry[1] * air * pass) * open,
            );
        }
    }
    /// The notes sung, drawn to and put out, and how many voices sing.
    fn show(&self, values: &mut [f32]) {
        values[..3].copy_from_slice(&self.shown);
        values[3] = self.count as f32;
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn sung(hz: f64) -> Vec<f32> {
        let parts: Vec<Vec<f32>> = (1..=8).map(|k| sine(hz * f64::from(k), 0.3 / k as f32, 72000)).collect();
        (0..72000).map(|i| parts.iter().map(|p| p[i]).sum()).collect()
    }

    fn with(set: &[(usize, i32)]) -> VoiceTuner {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        VoiceTuner::new(RATE, &v)
    }

    fn hz(note: f32) -> f64 {
        440.0 * 2f64.powf((f64::from(note) - 69.0) / 12.0)
    }

    /// The end of what a tuner makes of a tone.
    fn end(t: &mut VoiceTuner, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (l, r) = run(t, x, x);
        (l[48000..].to_vec(), r[48000..].to_vec())
    }

    #[test]
    fn a_flat_note_is_put_right() {
        // 40 cents under A3.
        let x = sung(hz(56.6));
        let mut t = with(&[(SPEED, 1000)]);
        assert_eq!(t.latency(), 1024);
        let (y, _) = end(&mut t, &x);
        assert!(level(&y, hz(57.0)) > 0.2, "{}", level(&y, hz(57.0)));
        assert!(level(&y, hz(56.6)) < 0.05);
        // No correction: as sung.
        let (y, _) = end(&mut with(&[(AMOUNT, 0)]), &x);
        assert!(level(&y, hz(56.6)) > 0.2);
    }

    #[test]
    fn a_scale_draws_to_its_own_notes_and_custom_to_the_switches() {
        let mut v = starts(&KNOBS);
        (v[SCALE], v[ROOT]) = (1, 2);
        // D major.
        assert_eq!(active(&v), bits(&[1, 2, 4, 6, 7, 9, 11]));
        v[SCALE] = SCALES.len() as i32 - 1;
        assert_eq!(active(&v), bits(&[0, 2, 4, 5, 7, 9, 11]));
        assert_eq!(nearest(61.2, active(&v)), 62.0);
        assert_eq!(nearest(61.2, 0), 61.2);
    }

    #[test]
    fn held_keys_make_a_chord_and_no_key_is_silence() {
        let x = sung(hz(60.0));
        let mut t = with(&[(MIDI, 1), (MODE, HOLD), (SNAPPING, 1), (SPREAD, 1000)]);
        let (y, _) = end(&mut t, &x);
        assert!(y.iter().all(|v| v.abs() < 1e-3));
        t.note(60, Some(1.0));
        t.note(67, Some(1.0));
        let (l, r) = end(&mut t, &x);
        assert!(level(&l, hz(60.0)) > 0.1 && level(&l, hz(67.0)) < 0.03);
        assert!(level(&r, hz(67.0)) > 0.06 && level(&r, hz(60.0)) < 0.03);
        t.note(60, None);
        assert_eq!(t.played().count(), 1);
    }

    #[test]
    fn parallel_voices_follow_the_scale_and_detuning_draws_them_together() {
        let x = sung(hz(60.0));
        let set = [(MODE, PARALLEL), (SCALE, 1), (OFFSETS, 3), (OFFSETS + 1, 7)];
        let (y, _) = end(&mut with(&set), &x);
        // Three semitones up is not in C major: the D below it is played.
        assert!(level(&y, hz(62.0)) > 0.04 && level(&y, hz(67.0)) > 0.04 && level(&y, hz(63.0)) < 0.03);
        let mut all = set.to_vec();
        all.push((DETUNE, 1200));
        let mut t = with(&all);
        end(&mut t, &x);
        let r: Vec<f32> = t.sing[..3].iter().map(|s| s.ratio).collect();
        assert!((r[0] - r[2]).abs() < 1e-3, "{r:?}");
    }

    #[test]
    fn the_arpeggiator_walks_and_every_shape_stays_in_the_scale() {
        for shape in 0..6 {
            for fold in 0..2 {
                let mut t = with(&[(ARP, 1), (PERIOD, 1), (TEMPO, 0), (SHAPE, shape), (BOUNDARY, fold), (SCALE, 10)]);
                let mut notes = std::collections::BTreeSet::new();
                for _ in 0..2000 {
                    let n = t.arpeggio(62.0, active(&t.ints.clone()), 0.05);
                    assert!(active(&t.ints) >> (n as i32).rem_euclid(12) & 1 == 1);
                    notes.insert(n as i32);
                }
                assert!(notes.len() >= 3, "{shape} {fold} {notes:?}");
            }
        }
    }
}
