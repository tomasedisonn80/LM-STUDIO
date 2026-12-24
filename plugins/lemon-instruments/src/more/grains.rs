// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Grains: a sample cut into overlapping grains, so its time and its pitch go their own ways.
//!
//! It plays the channels of FL's Fruity Granulizer. The controls follow its manual page and their order in the saved
//! state is DawVert's, with most of their ranges. What a stored number means in milliseconds or percent is not public:
//! the lengths are taken as milliseconds and both spacings as thousandths of 300 %. The file's sample is loaded when the
//! channel names one.

use std::sync::Arc;

use super::tape::{self, Tape};
use crate::def::{def, line, names, sec, switch, Def, Page, Unit};
use crate::instrument;
use crate::parts::{semitones, sine, Noise, Phase};
use crate::state::{int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound};

const ATTACK: usize = 0;
const HOLD: usize = 1;
const SPACING: usize = 2;
const WAVE: usize = 3;
const DEPTH: usize = 4;
const SPEED: usize = 5;
const RAND: usize = 6;
const PAN: usize = 7;
const LOOP: usize = 8;
const FREEZE: usize = 9;
const START: usize = 10;
const T_HOLD: usize = 11;
const T_MODE: usize = 12;
const KEY_TO: usize = 13;

fn millis(v: i32) -> f64 {
    f64::from(v) / 1000.0
}

fn sway_hz(v: i32) -> f64 {
    0.05 * 400f64.powf(f64::from(v) / 200.0)
}

const DEFS: [Def; 14] = [
    def("attack", "Grain attack", "ATTACK", Unit::Time(millis), (0, 500), 25),
    def("hold", "Grain hold", "HOLD", Unit::Time(millis), (0, 500), 50),
    // 333 is as recorded.
    def("grain_spacing", "Grain spacing", "GR.SPACING", Unit::Percent(333), (0, 1000), 333),
    def("wave_spacing", "Wave spacing", "WAVE SP.", Unit::Signed(333), (-1000, 1000), 333),
    def("depth", "Wave spacing LFO depth", "DEPTH", Unit::Percent(128), (0, 384), 0),
    def("speed", "Wave spacing LFO speed", "SPEED", Unit::Hertz(sway_hz), (0, 200), 80),
    def("random", "Random grain order", "RAND", Unit::Percent(256), (0, 256), 0),
    def("pan", "Grain panning", "PAN", Unit::Percent(64), (0, 64), 0),
    switch("loop", "Loop", "LOOP", true),
    switch("freeze", "Hold the position", "HOLD", false),
    def("start", "Start", "START", Unit::Percent(4096), (0, 4096), 0),
    def("transient_hold", "Transient grain hold", "HOLD", Unit::Time(millis), (0, 500), 80),
    names("transients", "Transients", &["Off", "Use regions", "Detect"], 0),
    names("key_to", "Key to", &["Pitch", "Percent", "Step", "Transient"], 0),
];

const PAGE: Page = Page {
    name: "Lemon Grains",
    word: "GRAINS",
    about: "Lemon Studio's granular sample player",
    secs: &[line("GRAINS", 1, 4), sec("EFFECTS", 1, 4), line("TIME", 1, 3), sec("TRANSIENTS", 1, 2), sec("KEY TO", 1, 1)],
    picture: None,
    text: Some(tape::file_line::<14>()),
};

const GRAINS: usize = 12;

#[derive(Clone, Copy, Default)]
struct Grain {
    on: bool,
    /// Where it reads, frames, and how far it is, seconds.
    at: f64,
    t: f32,
    fade: f32,
    hold: f32,
    pan: f32,
}

pub struct Voice {
    grains: [Grain; GRAINS],
    /// Where the next grain reads, and the seconds until it starts.
    place: f64,
    due: f32,
    count: u32,
    gate: f32,
    over: bool,
}

pub struct Cloud {
    tape: Option<Arc<Tape>>,
    own: Arc<Tape>,
    lfo: Phase,
    sway: f32,
    noise: Noise,
}

/// The mark at or before `at`, and the next after it.
fn around(marks: &[u32], at: f64) -> (Option<u32>, Option<u32>) {
    let k = marks.partition_point(|&m| f64::from(m) <= at);
    (k.checked_sub(1).map(|k| marks[k]), marks.get(k).copied())
}

fn marks<'a>(t: &'a Tape, mode: i32) -> &'a [u32] {
    match mode {
        0 => &[],
        1 if !t.marks.is_empty() => &t.marks,
        1 => &[],
        _ => &t.jumps[1],
    }
}

impl Sound for Cloud {
    type Voice = Voice;
    type Bank = Tape;

    fn new(_rate: f32) -> Cloud {
        Cloud { tape: None, own: Arc::new(tape::chord()), lfo: Phase(0.0), sway: 0.0, noise: Noise::new(77) }
    }
    fn load(text: &str) -> Option<Tape> {
        Tape::read(text)
    }
    fn take(&mut self, bank: Option<Arc<Tape>>) -> Option<Arc<Tape>> {
        std::mem::replace(&mut self.tape, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(16)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let t = self.tape.as_ref().unwrap_or(&self.own);
        let len = t.len() as f64;
        let above = (i32::from(n.key) - 60).max(0);
        let from = match c.v[KEY_TO] {
            1 => len * f64::from(above) / 24.0,
            2 => f64::from(above) * 15.0 / f64::from(c.tempo) * f64::from(t.rate),
            3 => {
                let m = if t.marks.is_empty() { &t.jumps[1] } else { &t.marks };
                m.get(above as usize).map_or(len, |&m| f64::from(m))
            }
            _ => 0.0,
        };
        let place = from + len * f64::from(c.v[START]) / 4096.0;
        // Read backwards, a sample starts at its end.
        let place = if c.v[WAVE] < 0 && place == 0.0 { len } else { place };
        Voice { grains: [Grain::default(); GRAINS], place, due: 0.0, count: 0, gate: 1.0, over: false }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let t = self.tape.as_ref().unwrap_or(&self.own);
        let len = t.len() as f64;
        let bent = n.pitch - if c.v[KEY_TO] == 0 { 60.0 } else { f32::from(n.key) };
        let step = f64::from(semitones(bent) * t.rate / c.rate);
        let dt = 1.0 / c.rate;
        // A grain never is shorter than a millisecond or two.
        let fade = (millis(c.v[ATTACK]) as f32).max(0.001);
        let hold = (millis(c.v[HOLD]) as f32).max(0.001);
        let marks = marks(t, c.v[T_MODE]);
        let spacing = c.v[SPACING] as f32 / 333.0;
        let wave = (c.v[WAVE] as f32 / 333.0 + self.sway) * if c.on(FREEZE) { 0.0 } else { 1.0 };
        let random = c.v[RAND] as f32 / 256.0;
        let wide = c.v[PAN] as f32 / 64.0;
        let shut = 1.0 / (0.012 * c.rate);
        let mut alive = false;
        for (a, b) in l.iter_mut().zip(r) {
            v.due -= dt;
            if v.due <= 0.0 && !v.over {
                if c.on(LOOP) {
                    v.place = v.place.rem_euclid(len);
                } else if !(0.0..=len).contains(&v.place) {
                    v.over = true;
                }
                let mut at = v.place + f64::from(random * self.noise.next()) * 0.5 * len;
                if random > 0.0 {
                    at = at.rem_euclid(len);
                }
                let (mut held, mut every) = (hold, fade + hold);
                // A grain over a transient starts on it, with a length of its own.
                let reach = f64::from((fade + hold) * t.rate);
                if let (_, Some(m)) = around(marks, at - 1.0) {
                    if f64::from(m) < at + reach {
                        at = f64::from(m);
                        held = (millis(c.v[T_HOLD]) as f32).max(0.001);
                        every = fade + held;
                        v.place = at;
                    }
                }
                let side = if v.count % 2 == 0 { -wide } else { wide };
                let k = v.grains.iter().position(|g| !g.on).unwrap_or((v.count as usize) % GRAINS);
                v.grains[k] = Grain { on: !v.over, at, t: 0.0, fade, hold: held, pan: side };
                v.count = v.count.wrapping_add(1);
                v.place += f64::from(every * wave * t.rate);
                // As many as there is room for.
                v.due += (every * spacing).max((2.0 * fade + held) / (GRAINS - 1) as f32);
            }
            let (mut x, mut y) = (0.0, 0.0);
            for g in v.grains.iter_mut().filter(|g| g.on) {
                let e = (g.t / g.fade).min((2.0 * g.fade + g.hold - g.t) / g.fade).min(1.0);
                if e < 0.0 {
                    g.on = false;
                    continue;
                }
                let (p, q) = t.at(if c.on(LOOP) && g.at >= len { g.at - len } else { g.at });
                x += p * e * (1.0 - g.pan).min(1.0);
                y += q * e * (1.0 + g.pan).min(1.0);
                g.at += step;
                g.t += dt;
                alive = true;
            }
            if !n.on {
                v.gate -= shut;
            }
            let g = v.gate.max(0.0) * n.velocity;
            *a += x * g;
            *b += y * g;
        }
        v.gate > 0.0 && (alive || !v.over)
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], _r: &mut [f32]) {
        let t = self.lfo.step(sway_hz(c.v[SPEED]) as f32 * l.len() as f32 / c.rate);
        self.sway = c.v[DEPTH] as f32 / 128.0 * sine(t);
    }
}

/// The int each setting is in the file.
const PLACES: [usize; 14] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14];

instrument!(Grains, Cloud, PAGE, self::DEFS, "lemon-grains", b"LemonStudioGrain", [Sampler], &["Fruity Granulizer"],
    const LAYOUT_KNOWN: bool = true;,
    const FILE_SAMPLE: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        for (v, k) in v.iter_mut().zip(PLACES) {
            *v = int(own, 4 * k).unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; 4 * 15]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        put_int(own, 4 * PLACES[k], v);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        let on = [("depth", 100), ("start", 3950)];
        // The chord it starts with has no transients.
        check::every_setting_counts::<Grains>(&on, &["transient_hold", "transients"], 1.0);
    }

    #[test]
    fn transients_start_a_grain_of_their_own() {
        let play = |set: &[(&str, i32)]| {
            let mut v: Vec<i32> = DEFS.iter().map(|d| d.start).collect();
            for (id, x) in set {
                v[check::place::<Grains>(id)] = *x;
            }
            let mut voices = crate::voices::Voices::<Grains>::new(44100.0);
            voices.sound.tape = Some(Arc::new(tape::loop_of_drums()));
            voices.note_on(60, 0.8, None, &v);
            let (mut l, mut r) = (vec![0.0; 88200], vec![0.0; 88200]);
            voices.render(&mut l, &mut r, &v);
            l
        };
        let (plain, regions, found) = (play(&[]), play(&[("transients", 1)]), play(&[("transients", 2)]));
        assert!(plain != regions && regions != found && plain != found);
        assert!(play(&[("transients", 1), ("transient_hold", 300)]) != regions);
    }

    #[test]
    fn a_key_moves_the_pitch_and_the_wave_spacing_the_time() {
        let len = tape::shout().len() as f32 / 44100.0;
        let ends = |set: &[(&str, i32)], key: u8| {
            let mut v: Vec<i32> = DEFS.iter().map(|d| d.start).collect();
            v[LOOP] = 0;
            for (id, x) in set {
                v[check::place::<Grains>(id)] = *x;
            }
            let mut voices = crate::voices::Voices::<Grains>::new(44100.0);
            voices.sound.tape = Some(Arc::new(tape::shout()));
            voices.note_on(key, 0.8, None, &v);
            let mut t = 0;
            while voices.has_voices() && t < 10000 {
                voices.render(&mut [0.0; 32], &mut [0.0; 32], &v);
                t += 1;
            }
            t as f32 * 32.0 / 44100.0
        };
        assert!((ends(&[], 60) - len).abs() < 0.2, "{} {len}", ends(&[], 60));
        assert!((ends(&[], 72) - len).abs() < 0.2);
        assert!((ends(&[("wave_spacing", 166)], 60) - 2.0 * len).abs() < 0.3);
    }
}
