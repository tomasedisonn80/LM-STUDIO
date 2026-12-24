// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The multisampled instruments: a model of each played at keys a few semitones apart, written as one SoundFont each.

use std::f32::consts::{PI, TAU};

use crate::dsp::*;

/// One key's sound, and the part that repeats while the key is held.
pub struct Tone {
    pub audio: Audio,
    pub hold: Option<[usize; 2]>,
}

/// A multisampled instrument.
pub struct Instrument {
    pub folder: &'static str,
    pub name: &'static str,
    /// The first and last key recorded, and the step between them.
    keys: (u8, u8, u8),
    /// How hard each velocity layer is played (0..1), softest first.
    layers: &'static [f32],
    /// Seconds a released note takes to fall silent.
    release: f32,
    play: fn(f32, f32, &mut Rng) -> Tone,
}

pub const INSTRUMENTS: &[Instrument] = &[
    Instrument { folder: "Keys", name: "Studio Piano", keys: (28, 98, 5), layers: &[0.35, 0.85], release: 0.45, play: studio_piano },
    Instrument { folder: "Keys", name: "Felt Piano", keys: (31, 91, 6), layers: &[0.3], release: 0.6, play: felt_piano },
    Instrument { folder: "Keys", name: "Tine Electric Piano", keys: (31, 91, 6), layers: &[0.3, 0.9], release: 0.35, play: tine_piano },
    Instrument { folder: "Keys", name: "Reed Electric Piano", keys: (33, 87, 6), layers: &[0.3, 0.9], release: 0.3, play: reed_piano },
    Instrument { folder: "Keys", name: "Drawbar Organ", keys: (36, 96, 6), layers: &[1.0], release: 0.08, play: organ },
    Instrument { folder: "Mallets", name: "Vibraphone", keys: (53, 89, 6), layers: &[0.7], release: 1.2, play: vibraphone },
    Instrument { folder: "Mallets", name: "Music Box", keys: (60, 96, 6), layers: &[0.8], release: 1.5, play: music_box },
    Instrument { folder: "Mallets", name: "Marimba", keys: (45, 93, 6), layers: &[0.7], release: 0.6, play: marimba },
    Instrument { folder: "Guitars", name: "Nylon Guitar", keys: (40, 84, 4), layers: &[0.4, 0.9], release: 0.35, play: nylon },
    Instrument { folder: "Guitars", name: "Steel Guitar", keys: (40, 84, 4), layers: &[0.7], release: 0.4, play: steel },
    Instrument { folder: "Basses", name: "Finger Bass", keys: (28, 58, 5), layers: &[0.4, 0.9], release: 0.18, play: finger_bass },
    Instrument { folder: "Basses", name: "Pick Bass", keys: (28, 58, 5), layers: &[0.8], release: 0.15, play: pick_bass },
    Instrument { folder: "Basses", name: "Upright Bass", keys: (28, 58, 5), layers: &[0.6], release: 0.3, play: upright },
    Instrument { folder: "Basses", name: "Analog Bass", keys: (24, 60, 6), layers: &[0.9], release: 0.12, play: analog_bass },
    Instrument { folder: "Strings and Voices", name: "String Ensemble", keys: (36, 96, 6), layers: &[0.7], release: 0.7, play: ensemble },
    Instrument { folder: "Strings and Voices", name: "Choir", keys: (43, 85, 6), layers: &[0.7], release: 0.8, play: choir },
];

pub fn instrument(name: &str) -> Option<&'static Instrument> {
    INSTRUMENTS.iter().find(|i| i.name == name)
}

/// One recorded key and the keys and velocities it plays.
pub struct Zone {
    pub keys: [u8; 2],
    pub velocities: [u8; 2],
    pub root: u8,
    pub tone: Tone,
}

impl Instrument {
    /// The instrument as sampled, every zone at about the same level (the player's velocity sets how loud it is).
    pub fn zones(&self) -> Vec<Zone> {
        let (first, last, step) = self.keys;
        let roots: Vec<u8> = (first..=last).step_by(usize::from(step)).collect();
        let mut out = Vec::new();
        for (l, &hard) in self.layers.iter().enumerate() {
            let split = |k: usize| if k == 0 { 0 } else if k == self.layers.len() { 128 } else { 84u8 };
            for (i, &root) in roots.iter().enumerate() {
                let low = if i == 0 { 0 } else { root - (step - 1) / 2 };
                let high = if i + 1 == roots.len() { 127 } else { roots[i + 1] - (step - 1) / 2 - 1 };
                let mut rng = Rng::new(u64::from(root) * 131 + l as u64 * 7 + self.name.len() as u64);
                let mut tone = (self.play)(f32::from(root), hard, &mut rng);
                level(&mut tone.audio);
                out.push(Zone { keys: [low, high], velocities: [split(l), split(l + 1) - 1], root, tone });
            }
        }
        out
    }

    /// The instrument as a SoundFont file.
    pub fn soundfont(&self) -> Vec<u8> {
        soundfont(self.name, &self.zones(), self.release)
    }
}

/// Zones match by their loudest tenth of a second, which is what is heard as a note's level, without clipping.
fn level(a: &mut Audio) {
    let w = frames(0.1);
    let loud = |x: &[f32]| x.chunks(w).map(|c| c.iter().map(|v| v * v).sum::<f32>() / w as f32).fold(0.0, f32::max);
    let rms = ((loud(&a.l) + loud(&a.r)) / 2.0).sqrt().max(1e-6);
    a.gain((0.2 / rms).min(0.95 / a.peak().max(1e-6)));
}

/// A free sound: it dies away by itself.
fn free(mut audio: Audio, fade: f32) -> Tone {
    audio.low_cut(24.0);
    audio.fade_out(fade);
    Tone { audio, hold: None }
}

/// A frequency very near `f` with a whole, even number of cycles in a loop of about `seconds`, and that loop's frames.
fn whole_cycles(f: f32, seconds: f32) -> (f32, usize) {
    let m = (f * seconds / 2.0).round().max(1.0) * 2.0;
    let n = (m * SR / f).round();
    (m * SR / n, n as usize)
}

fn piano(key: f32, hard: f32, felt: bool, rng: &mut Rng) -> Tone {
    let f0 = hz(key);
    // Stiff strings: partial n lies a little above n times the pitch, more so in the treble.
    let stiff = 1.6e-4 * (0.072 * (key - 42.0).max(-4.0)).exp();
    let long = 11.0 * (-0.036 * (key - 33.0)).exp().min(1.3);
    let seconds = (long * 0.75).clamp(1.3, 6.5);
    let n = frames(seconds);
    // A harder hammer excites higher partials.
    let top = if felt { 420.0 + 5.0 * key } else { 500.0 + 3300.0 * hard * hard } + f0 * 0.9;
    let mut a = Audio::silent(n);
    let place = (key - 62.0) / 90.0;
    for k in 1..=70 {
        let h = k as f32;
        let f = f0 * h * ((1.0 + stiff * h * h) / (1.0 + stiff)).sqrt();
        if f > 15000.0 {
            break;
        }
        let strike = (PI * h * 0.122).sin().abs() + 0.06;
        let amp = strike * h.powf(-0.75) * (-(f - f0) / top).exp();
        if amp < 2e-5 {
            continue;
        }
        let t = long / (1.0 + (f / 1900.0).powf(0.9));
        let p = rng.unit();
        let lean = (place + 0.35 * rng.bi()).clamp(-0.7, 0.7);
        // Two strings a hair apart: together they fall fast, then the rest sings on.
        for (string, (share, fall)) in [(0.75, 0.38), (0.33, 1.0)].into_iter().enumerate() {
            let detune = 1.0 + string as f32 * 0.00022 * (1.0 + rng.unit());
            let sing = Partial::new(f * detune, t * fall, amp * share * (1.0 - lean), p);
            sing.add(&mut a.l);
            Partial::new(f * detune, t * fall, amp * share * (1.0 + lean), p + 0.08 * rng.bi()).add(&mut a.r);
        }
    }
    let knock = if felt { 0.16 } else { 0.05 + 0.12 * hard };
    let peak = a.peak();
    for x in [&mut a.l, &mut a.r] {
        let (mut wood, mut hammer) = (Svf::new(170.0, 1.0), Svf::new((f0 * 5.0).clamp(900.0, 5000.0), 0.7));
        let (mut e1, mut e2) = (Decay::new(0.16), Decay::new(0.03));
        for (i, v) in x.iter_mut().enumerate() {
            let w = rng.bi();
            *v = *v * attack(i, if felt { 0.006 } else { 0.0015 }) + peak * knock * (wood.band(w) * e1.next() * 1.8 + hammer.band(w) * e2.next() * hard);
        }
    }
    let mut a = room(&a, 1.1, 0.7, 3000.0, 0.09, 0.0);
    a.fade_out(0.02);
    free(a, seconds * 0.45)
}

fn studio_piano(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    piano(key, hard, false, rng)
}

fn felt_piano(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    piano(key, hard, true, rng)
}

fn tine_piano(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let f = hz(key);
    let long = 7.0 * (-0.028 * (key - 36.0)).exp();
    let n = frames((long * 0.7).clamp(1.2, 4.0));
    let (mut body, mut bark, mut tine) = (Decay::new(long), Decay::new(long * 0.4), Decay::new(0.35));
    let index = (0.35 + 1.5 * hard) * (1.0 - (key - 40.0).max(0.0) / 110.0);
    let (mut car, mut tip) = (0f32, 0f32);
    let mut thud = (Svf::new(260.0, 0.8), Decay::new(0.05));
    let x: Vec<f32> = (0..n)
        .map(|i| {
            car = (car + f / SR).fract();
            tip = (tip + (f * 6.27).min(9000.0) / SR).fract();
            let m = (car * TAU).sin();
            let y = (car * TAU + index * bark.next() * m).sin() * body.next();
            y * attack(i, 0.001) + (tip * TAU).sin() * tine.next() * 0.16 * hard + thud.0.band(rng.bi()) * thud.1.next() * 0.35
        })
        .collect();
    let mut a = Audio::mono(x);
    a.saturate(1.0 + 0.6 * hard);
    // The slow swing from side to side these pianos are known for.
    for i in 0..n {
        let s = (TAU * 4.4 * i as f32 / SR).sin() * 0.16;
        a.l[i] *= 1.0 + s;
        a.r[i] *= 1.0 - s;
    }
    let s = n as f32 / SR;
    free(a, s * 0.4)
}

fn reed_piano(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let f = hz(key);
    let long = 4.5 * (-0.03 * (key - 36.0)).exp();
    let n = frames((long * 0.75).clamp(0.9, 3.2));
    let (mut body, mut hit) = (Decay::new(long), Decay::new(0.04));
    let mut o = Osc(0.0);
    let mut lp = Svf::new(1500.0 + 3500.0 * hard, 0.7);
    let mut bp = Svf::new(1200.0, 0.8);
    let x = (0..n)
        .map(|i| {
            let e = body.next();
            // A reed swinging close to its pickup: one half of the wave is squeezed more than the other.
            let s = o.sine(f) * e * (0.7 + 1.6 * hard);
            let y = s / (1.0 + 0.55 * s).max(0.35);
            lp.low(y) * attack(i, 0.002) + bp.band(rng.bi()) * hit.next() * 0.18
        })
        .collect();
    let s = n as f32 / SR;
    free(Audio::mono(x), s * 0.4)
}

fn organ(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let (f, n) = whole_cycles(hz(key), 1.8);
    let start = frames(0.25);
    // Drawbars over a pitch an octave down: 16', 5 1/3', 8', 4', 2 2/3', 2'.
    let bars = [(1.0, 0.75), (3.0, 0.45), (2.0, 0.9), (4.0, 0.5), (6.0, 0.28), (8.0, 0.3)];
    let turns = (6.2 * n as f32 / SR).round();
    let mut click = Decay::new(0.012);
    let mut a = Audio::silent(start + n + 64);
    for i in 0..a.len() {
        // The speaker's horn turns a whole number of times in the loop.
        let turn = (TAU * turns * (i as f32 - start as f32) / n as f32).sin();
        let t = (i as f32 - start as f32) * f / SR;
        let y: f32 = bars.iter().filter(|(h, _)| f * h * 0.5 < 14000.0).map(|(h, l)| l * (TAU * (t * h * 0.5).fract() + 0.12 * turn * h.min(4.0) * 0.25).sin()).sum();
        let y = (y * 0.55).tanh() * attack(i, 0.004) + rng.bi() * click.next() * 0.08;
        a.l[i] = y * (1.0 + 0.13 * turn);
        a.r[i] = y * (1.0 - 0.13 * turn);
    }
    Tone { audio: a, hold: Some([start, start + n]) }
}

/// A struck bar: partials with level and fall, over a knock.
fn bar(key: f32, partials: &[(f32, f32, f32)], long: f32, knock: f32, rng: &mut Rng) -> Audio {
    let f = hz(key);
    let n = frames((long * 0.9).clamp(0.6, 4.0));
    let mut x = vec![0f32; n];
    for &(r, l, t) in partials {
        if f * r < 16000.0 {
            Partial::new(f * r, long * t, l, 0.0).add(&mut x);
        }
    }
    let (mut bp, mut e) = (Svf::new((f * 2.0).clamp(400.0, 3000.0), 0.8), Decay::new(0.025));
    x.iter_mut().enumerate().for_each(|(i, v)| *v = *v * attack(i, 0.0012) + bp.band(rng.bi()) * e.next() * knock);
    Audio::mono(x)
}

fn vibraphone(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let long = 6.0 * (-0.03 * (key - 53.0)).exp();
    let mut a = bar(key, &[(1.0, 1.0, 1.0), (4.0, 0.22, 0.45), (10.1, 0.06, 0.15)], long, 0.12, rng);
    for i in 0..a.len() {
        // The motor's fans open and close the tubes.
        let s = (TAU * 5.0 * i as f32 / SR).cos();
        a.l[i] *= 0.82 + 0.18 * s;
        a.r[i] *= 0.82 + 0.18 * (s * 0.8 + 0.2);
    }
    let s = a.len() as f32 / SR;
    free(a, s * 0.4)
}

fn music_box(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let long = 4.0 * (-0.02 * (key - 60.0)).exp();
    let a = bar(key, &[(1.0, 1.0, 1.0), (2.003, 0.25, 0.7), (6.27, 0.24, 0.22), (17.5, 0.05, 0.06)], long, 0.2, rng);
    let mut a = room(&a, 0.7, 0.8, 7000.0, 0.15, 0.0);
    a.fade_out(0.02);
    free(a, long * 0.35)
}

fn marimba(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let long = 2.2 * (-0.032 * (key - 45.0)).exp();
    let a = bar(key, &[(1.0, 1.0, 1.0), (3.93, 0.2, 0.25), (9.6, 0.08, 0.1)], long, 0.28, rng);
    let mut a = room(&a, 0.8, 0.5, 4000.0, 0.08, 0.0);
    a.fade_out(0.02);
    free(a, long * 0.3)
}

/// A string on a body: `modes` are the body's own resonances.
fn plucked(key: f32, seconds: f32, t60: f32, bright: f32, at: f32, modes: &[(f32, f32, f32)], thump: f32, rng: &mut Rng) -> Audio {
    let f = hz(key);
    let x = string(f, seconds, t60, bright, at, rng);
    let top = x.iter().fold(1e-6f32, |m, v| m.max(v.abs()));
    let mut body: Vec<(Svf, f32)> = modes.iter().map(|&(f, q, g)| (Svf::new(f, q), g)).collect();
    let (mut e, mut lp) = (Decay::new(0.09), Svf::new(130.0, 0.9));
    let y = x
        .iter()
        .map(|v| {
            let v = v / top;
            let r: f32 = body.iter_mut().map(|(b, g)| b.band(v) * *g).sum();
            v * 0.8 + r + lp.low(rng.bi()) * e.next() * thump * 4.0
        })
        .collect();
    Audio::mono(y)
}

const GUITAR_BODY: &[(f32, f32, f32)] = &[(105.0, 6.0, 0.5), (205.0, 7.0, 0.45), (410.0, 4.0, 0.25)];

fn nylon(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let long = 5.0 * (-0.03 * (key - 40.0)).exp();
    let s = (long * 0.8).clamp(1.2, 3.6);
    let a = plucked(key, s, long, 0.28 + 0.3 * hard, 0.22, GUITAR_BODY, 0.12, rng);
    let mut a = room(&a, 0.8, 0.5, 4000.0, 0.08, 0.0);
    a.fade_out(0.02);
    free(a, s * 0.4)
}

fn steel(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let long = 7.0 * (-0.028 * (key - 40.0)).exp();
    let s = (long * 0.7).clamp(1.4, 3.8);
    let mut a = plucked(key, s, long, 0.6 + 0.35 * hard, 0.13, GUITAR_BODY, 0.05, rng);
    // A second, slightly different pick on the other side widens it.
    let b = plucked(key, s, long * 0.95, 0.6 + 0.3 * hard, 0.16, GUITAR_BODY, 0.05, rng);
    for i in 0..a.len() {
        let (x, y) = (a.l[i], b.l[i]);
        a.l[i] = x + 0.3 * y;
        a.r[i] = 0.55 * x + 0.75 * y;
    }
    free(a, s * 0.4)
}

fn finger_bass(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let long = 6.0 * (-0.03 * (key - 28.0)).exp();
    let mut a = plucked(key, 3.0, long, 0.16 + 0.26 * hard, 0.2, &[(90.0, 2.0, 0.3), (700.0, 1.5, 0.25)], 0.1, rng);
    a.saturate(1.3);
    free(a, 1.2)
}

fn pick_bass(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let long = 6.0 * (-0.03 * (key - 28.0)).exp();
    let mut a = plucked(key, 2.8, long, 0.45 + 0.35 * hard, 0.1, &[(100.0, 2.0, 0.3), (1100.0, 1.5, 0.3)], 0.05, rng);
    a.saturate(1.7);
    free(a, 1.1)
}

fn upright(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    let long = 2.6 * (-0.025 * (key - 28.0)).exp();
    let a = plucked(key, 2.2, long, 0.08 + 0.2 * hard, 0.3, &[(62.0, 4.0, 0.7), (110.0, 5.0, 0.6), (210.0, 4.0, 0.3)], 0.28, rng);
    let mut a = room(&a, 0.9, 0.4, 2500.0, 0.1, 0.0);
    a.fade_out(0.02);
    free(a, 0.9)
}

fn analog_bass(key: f32, hard: f32, _: &mut Rng) -> Tone {
    let (f, n) = whole_cycles(hz(key), 0.8);
    let start = frames(1.3);
    let (mut saw, mut sub) = (Osc(0.0), Osc(0.0));
    let (mut f1, mut f2, mut env) = (Svf::default(), Svf::default(), Decay::new(1.1));
    let x = (0..start + n + 64)
        .map(|i| {
            let e = env.next();
            if i % 8 == 0 {
                let c = f * 3.0 + 150.0 + 3200.0 * hard * if i < start { e } else { 0.0 };
                f1.set(c, 0.9);
                f2.set(c, 0.6);
            }
            let y = saw.saw(f) * 0.6 + sub.pulse(f * 0.5, 0.5) * 0.35;
            f2.low((f1.low(y) * 1.6).tanh()) * attack(i, 0.002)
        })
        .collect();
    let mut a = Audio::mono(x);
    // The filter still settles a little inside the loop: a short cross-fade of in-phase sound hides it.
    let over = frames(0.1);
    for i in 0..over {
        let t = (i + 1) as f32 / over as f32;
        let (from, to) = (start + n - over + i, start - over + i);
        a.l[from] = a.l[from] * (1.0 - t) + a.l[to] * t;
        a.r[from] = a.l[from];
    }
    Tone { audio: a, hold: Some([start, start + n]) }
}

/// Players that each drift around the pitch, held in a loop.
fn section(key: f32, players: usize, cents: f32, attack_time: f32, rng: &mut Rng, mut voice: impl FnMut(&mut Osc, f32) -> f32) -> (Audio, [usize; 2]) {
    let f = hz(key);
    let (start, end) = (frames(1.5), frames(4.1));
    let mut a = Audio::silent(end + 64);
    // Low players keep closer together, where the same cents beat too slowly to blend.
    let near = ((key - 24.0) / 36.0).clamp(0.35, 1.0);
    for p in 0..players {
        // The players sit from left to right, their tunings mixed among the seats; both sides hear every one of them, so
        // the section holds together in mono.
        let seat = 2.0 * p as f32 / (players - 1) as f32 - 1.0;
        let (sin, cos) = ((0.8 * seat + 1.0) * TAU / 8.0).sin_cos();
        let off = near * (cents * (2.0 * ((p * 5 + 2) % players) as f32 / (players - 1) as f32 - 1.0) + 2.0 * rng.bi());
        let mut o = Osc(rng.unit());
        let (rate, depth, phase) = (rng.range(4.6, 6.0), near * rng.range(2.0, 6.0), rng.unit());
        let late = rng.range(0.0, 0.05);
        let mut ratio = 1.0;
        for (i, (l, r)) in a.l.iter_mut().zip(&mut a.r).enumerate() {
            let t = i as f32 / SR;
            if i % 32 == 0 {
                ratio = ((off + depth * (TAU * (rate * t + phase)).sin() * (t * 1.2).min(1.0)) / 1200.0).exp2();
            }
            let up = ((t - late) / attack_time).clamp(0.0, 1.0);
            let y = voice(&mut o, f * ratio) * up * up * (3.0 - 2.0 * up);
            *l += y * cos;
            *r += y * sin;
        }
    }
    (a, [start, end])
}

fn ensemble(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let (mut a, hold) = section(key, 12, 9.0, 0.16, rng, |o, f| o.saw(f));
    let f = hz(key);
    for x in [&mut a.l, &mut a.r] {
        let (mut lp, mut lp2, mut b1, mut b2, mut hp) =
            (Svf::new(2600.0 + f, 0.6), Svf::new(6500.0, 0.7), Svf::new(480.0, 1.2), Svf::new(1250.0, 1.4), Svf::new(f * 0.7, 0.7));
        let mut bow = Svf::new(3800.0, 0.8);
        for v in x.iter_mut() {
            let y = hp.high(*v);
            *v = lp2.low(lp.low(y)) + 0.5 * b1.band(y) + 0.35 * b2.band(y) + bow.band(rng.bi()) * 0.05;
        }
    }
    let mut audio = room(&a, 1.3, 1.1, 4500.0, 0.16, 0.0);
    audio.cross_loop(hold[0], hold[1], frames(1.2));
    Tone { audio, hold: Some(hold) }
}

fn choir(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let (mut a, hold) = section(key, 9, 11.0, 0.22, rng, |o, f| o.pulse(f, 0.22) + 0.3 * o.0 - 0.15);
    // An open "ah", a little higher for the higher voices.
    let up = 1.0 + ((key - 55.0) / 90.0).clamp(-0.1, 0.35);
    let formants = [(690.0, 7.0, 1.0), (1130.0, 9.0, 0.65), (2500.0, 11.0, 0.3), (3300.0, 12.0, 0.2)];
    for x in [&mut a.l, &mut a.r] {
        let mut fs: Vec<(Svf, f32)> = formants.iter().map(|&(f, q, g)| (Svf::new(f * up, q), g)).collect();
        let (mut hp, mut low, mut air) = (Svf::new(hz(key) * 0.6, 0.7), Svf::new(hz(key) * 1.6, 0.7), Svf::new(3000.0, 0.7));
        for v in x.iter_mut() {
            // The pulse stands off zero, which the low part would keep.
            let y = hp.high(*v) + rng.bi() * 0.12;
            *v = fs.iter_mut().map(|(b, g)| b.band(y) * *g).sum::<f32>() + 0.35 * low.low(y) + air.band(rng.bi()) * 0.03;
        }
    }
    let mut audio = room(&a, 1.6, 1.8, 4000.0, 0.25, 0.0);
    audio.cross_loop(hold[0], hold[1], frames(1.2));
    Tone { audio, hold: Some(hold) }
}

/// Instruments a General MIDI bank needs besides, for Lemon MIDI Synth. They are no files of the starter library.
pub const MORE: &[Instrument] = &[
    Instrument { folder: "Winds", name: "Brass", keys: (40, 88, 6), layers: &[0.45, 1.0], release: 0.18, play: brass },
    Instrument { folder: "Winds", name: "Reed", keys: (40, 94, 6), layers: &[0.8], release: 0.14, play: reed },
    Instrument { folder: "Winds", name: "Flute", keys: (55, 97, 6), layers: &[0.7], release: 0.16, play: flute },
    Instrument { folder: "Synths", name: "Square Lead", keys: (36, 96, 6), layers: &[0.8], release: 0.1, play: square },
    Instrument { folder: "Synths", name: "Saw Lead", keys: (36, 96, 6), layers: &[0.8], release: 0.1, play: sawtooth },
    Instrument { folder: "Synths", name: "Warm Pad", keys: (36, 96, 6), layers: &[0.7], release: 0.9, play: pad },
];

/// The instrument that plays a General MIDI program (0 to 127): one of its kind, seldom the very one.
pub fn for_program(program: u8) -> &'static Instrument {
    let name = match program {
        0..=3 => "Studio Piano",
        4 => "Tine Electric Piano",
        5 => "Reed Electric Piano",
        6 | 7 | 15 | 25 | 104..=107 => "Steel Guitar",
        8..=10 | 14 | 112 => "Music Box",
        11 | 98 => "Vibraphone",
        12 | 13 | 45 | 47 | 108 | 113..=118 => "Marimba",
        16..=20 => "Drawbar Organ",
        21..=23 | 64..=71 | 109 | 111 => "Reed",
        24 | 26..=28 | 46 => "Nylon Guitar",
        29..=31 | 81 | 84 | 86 | 87 => "Saw Lead",
        32 | 43 => "Upright Bass",
        33 | 35..=37 => "Finger Bass",
        34 => "Pick Bass",
        38 | 39 => "Analog Bass",
        52..=54 | 85 | 91 => "Choir",
        55..=63 => "Brass",
        72..=79 | 82 | 83 | 121..=123 => "Flute",
        80 => "Square Lead",
        88..=90 | 92..=97 | 99..=103 | 119.. => "Warm Pad",
        _ => "String Ensemble",
    };
    INSTRUMENTS.iter().chain(MORE).find(|i| i.name == name).expect("a named instrument")
}

/// A held tone of harmonics, `level` giving each one's (counted from 1), with `shake` cents of vibrato that comes in
/// late and `air` of breath.
fn held(key: f32, rise: f32, shake: f32, air: f32, rng: &mut Rng, level: impl Fn(f32, f32) -> f32) -> Tone {
    let (f, n) = whole_cycles(hz(key), 1.0);
    let start = frames(0.6);
    let bars: Vec<(f32, f32)> = (1..=40).map(|h| h as f32).filter(|h| f * h < 13000.0).map(|h| (h, level(h, f))).filter(|b| b.1 > 1e-4).collect();
    // The loop holds a whole number of turns of the vibrato.
    let turns = (5.0 * n as f32 / SR).round().max(1.0);
    let depth = f * (2f32.powf(shake / 1200.0) - 1.0) / (TAU * turns * SR / n as f32);
    let mut breath = Svf::new((f * 3.0).min(7000.0), 0.8);
    let x = (0..start + n + 64)
        .map(|i| {
            let t = (i as f32 - start as f32) / SR;
            let bend = depth * (TAU * turns * (i as f32 - start as f32) / n as f32).sin() * attack(i, 0.5);
            // High harmonics speak a little after the low ones, as in a blown pipe.
            let y: f32 = bars.iter().map(|&(h, l)| l * attack(i, rise * (0.6 + 0.05 * h)) * (TAU * ((t * f * h).fract() + h * bend)).sin()).sum();
            y * 0.4 + air * breath.band(rng.bi()) * attack(i, 0.5 * rise)
        })
        .collect();
    let mut audio = Audio::mono(x);
    audio.cross_loop(start, start + n, frames(0.2));
    Tone { audio, hold: Some([start, start + n]) }
}

fn brass(key: f32, hard: f32, rng: &mut Rng) -> Tone {
    held(key, 0.06, 6.0, 0.01, rng, |h, f| (1.0 / h.powf(0.7)) * (-(f * h) / (900.0 + 2600.0 * hard)).exp())
}

fn reed(key: f32, _: f32, rng: &mut Rng) -> Tone {
    held(key, 0.035, 8.0, 0.02, rng, |h, f| (if h as i32 % 2 == 1 { 1.0 } else { 0.45 }) / h * (1.0 + 1.2 * (-((f * h - 1300.0) / 600.0).powi(2)).exp()))
}

fn flute(key: f32, _: f32, rng: &mut Rng) -> Tone {
    held(key, 0.06, 10.0, 0.08, rng, |h, _| [1.0, 0.35, 0.12, 0.04, 0.015].get(h as usize - 1).copied().unwrap_or(0.0))
}

fn square(key: f32, _: f32, rng: &mut Rng) -> Tone {
    held(key, 0.004, 0.0, 0.0, rng, |h, _| if h as i32 % 2 == 1 { 1.0 / h } else { 0.0 })
}

fn sawtooth(key: f32, _: f32, rng: &mut Rng) -> Tone {
    held(key, 0.004, 4.0, 0.0, rng, |h, f| 1.0 / h * (-(f * h) / 9000.0).exp())
}

fn pad(key: f32, _: f32, rng: &mut Rng) -> Tone {
    let one = held(key, 0.35, 9.0, 0.0, rng, |h, f| 1.0 / h.powf(1.2) * (-(f * h) / 2500.0).exp());
    let hold = one.hold;
    let mut audio = one.audio;
    // The other side a quarter of a turn behind makes it wide.
    let late = frames(0.004);
    audio.r = (0..audio.l.len()).map(|i| if i >= late { audio.l[i - late] } else { 0.0 }).collect();
    if let Some([a, b]) = hold {
        audio.cross_loop(a, b, frames(0.2));
    }
    Tone { audio, hold }
}

/// A drum kit as a SoundFont, General MIDI's drums on keys 35 to 81.
pub fn drum_kit() -> Vec<u8> {
    const KEYS: [&str; 47] = [
        "Kick Acoustic", "Kick Studio", "Rim Click", "Snare Studio", "Clap Classic", "Snare Tight", "Tom Floor", "Hat Closed", "Tom Floor", "Hat Pedal", "Tom Low",
        "Open Hat", "Tom Mid", "Tom Mid", "Crash Bright", "Tom High", "Ride", "China", "Ride Bell", "Tambourine", "Splash", "Cowbell", "Crash Dark", "Shaker Long",
        "Ride Dark", "Bongo High", "Bongo Low", "Conga Slap", "Conga High", "Conga Low", "Tom Machine High", "Tom Machine Low", "Agogo High", "Agogo Low", "Cabasa", "Maraca",
        "Blip", "Blip", "Shaker Short", "Shaker", "Clave", "Wood Block High", "Wood Block Low", "Conga Slap", "Conga Low", "Triangle Muted", "Triangle",
    ];
    let zones: Vec<Zone> = KEYS
        .iter()
        .zip(35u8..)
        .map(|(name, key)| {
            let mut audio = crate::drums::render(crate::drums::shot(name).expect("a named drum"));
            audio.gain(0.6);
            Zone { keys: [key; 2], velocities: [0, 127], root: key, tone: Tone { audio, hold: None } }
        })
        .collect();
    // A drum rings out whatever the key does.
    soundfont("Drums", &zones, 4.0)
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], body: &[u8]) {
    out.extend(id);
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    if body.len() % 2 == 1 {
        out.push(0);
    }
}

fn label(text: &str) -> [u8; 20] {
    let mut b = [0; 20];
    text.bytes().take(19).enumerate().for_each(|(i, c)| b[i] = c);
    b
}

/// A SoundFont 2 file with one program: a left and a right sample per zone.
fn soundfont(name: &str, zones: &[Zone], release: f32) -> Vec<u8> {
    let half = |out: &mut Vec<u8>, v: usize| out.extend((v as u16).to_le_bytes());
    let mut info = b"INFO".to_vec();
    chunk(&mut info, b"ifil", &[2, 0, 1, 0]);
    chunk(&mut info, b"isng", b"EMU8000\0");
    let text = |s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.resize(b.len() + 2 - b.len() % 2, 0);
        b
    };
    chunk(&mut info, b"INAM", &text(name));
    chunk(&mut info, b"ICOP", &text(crate::LICENCE));

    let (mut samples, mut headers, mut bags, mut gens) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let mut at = 0u32;
    for (z, zone) in zones.iter().enumerate() {
        for (side, x) in [&zone.tone.audio.l, &zone.tone.audio.r].into_iter().enumerate() {
            let index = 2 * z + side;
            let end = at + x.len() as u32;
            let [from, to] = zone.tone.hold.unwrap_or([0, x.len()]).map(|v| at + v as u32);
            headers.extend(label(&format!("K{} V{} {}", zone.root, zone.velocities[1], ["L", "R"][side])));
            for v in [at, end, from, to, RATE] {
                headers.extend(v.to_le_bytes());
            }
            headers.extend([zone.root, 0]);
            half(&mut headers, index ^ 1);
            half(&mut headers, [4, 2][side]);
            for v in x {
                samples.extend(((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes());
            }
            samples.extend([0; 92]);
            at = end + 46;

            half(&mut bags, gens.len() / 4);
            half(&mut bags, 0);
            let timecents = (1200.0 * release.log2()).round() as i16;
            let mut generator = |id: usize, amount: u16| {
                half(&mut gens, id);
                gens.extend(amount.to_le_bytes());
            };
            generator(43, u16::from_le_bytes(zone.keys));
            generator(44, u16::from_le_bytes(zone.velocities));
            generator(17, [-500i16, 500][side] as u16);
            generator(38, timecents as u16);
            generator(54, u16::from(zone.tone.hold.is_some()));
            generator(53, index as u16);
        }
    }
    headers.extend(label("EOS"));
    headers.extend([0; 26]);
    let instrument_bags = bags.len() / 4;
    half(&mut bags, gens.len() / 4);
    half(&mut bags, 0);
    gens.extend([0; 4]);

    let mut data = b"sdta".to_vec();
    chunk(&mut data, b"smpl", &samples);
    let mut p = b"pdta".to_vec();
    let mut presets = label(name).to_vec();
    presets.extend([0; 18]);
    presets.extend(label("EOP"));
    presets.extend([0, 0, 0, 0, 1, 0]);
    presets.extend([0; 12]);
    chunk(&mut p, b"phdr", &presets);
    chunk(&mut p, b"pbag", &[0, 0, 0, 0, 1, 0, 0, 0]);
    chunk(&mut p, b"pmod", &[0; 10]);
    chunk(&mut p, b"pgen", &[41, 0, 0, 0, 0, 0, 0, 0]);
    let mut inst = label(name).to_vec();
    half(&mut inst, 0);
    inst.extend(label("EOI"));
    half(&mut inst, instrument_bags);
    chunk(&mut p, b"inst", &inst);
    chunk(&mut p, b"ibag", &bags);
    chunk(&mut p, b"imod", &[0; 10]);
    chunk(&mut p, b"igen", &gens);
    chunk(&mut p, b"shdr", &headers);

    let mut body = b"sfbk".to_vec();
    chunk(&mut body, b"LIST", &info);
    chunk(&mut body, b"LIST", &data);
    chunk(&mut body, b"LIST", &p);
    let mut out = Vec::with_capacity(body.len() + 8);
    chunk(&mut out, b"RIFF", &body);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_cover_every_key_and_velocity_once() {
        for i in INSTRUMENTS {
            let (first, last, step) = i.keys;
            assert_eq!((last - first) % step, 0, "{}", i.name);
        }
        let z = INSTRUMENTS[0].zones();
        for key in 0..=127u8 {
            for v in [1u8, 60, 83, 84, 127] {
                let n = z.iter().filter(|z| (z.keys[0]..=z.keys[1]).contains(&key) && (z.velocities[0]..=z.velocities[1]).contains(&v)).count();
                assert_eq!(n, 1, "key {key} velocity {v}");
            }
        }
    }

    #[test]
    fn every_program_has_an_instrument_and_the_drums_their_keys() {
        (0..128).for_each(|p| assert!(!for_program(p).name.is_empty()));
        assert_eq!((for_program(0).name, for_program(48).name, for_program(127).name), ("Studio Piano", "String Ensemble", "Warm Pad"));
        assert!(drum_kit().len() > 1_000_000);
    }

    /// Every instrument sounds, at its pitch, evenly over its keys, and its loops close.
    #[test]
    fn instruments_are_in_tune_and_even() {
        for i in INSTRUMENTS.iter().chain(MORE) {
            for z in i.zones() {
                let a = &z.tone.audio;
                assert!(a.l.iter().chain(&a.r).all(|x| x.is_finite() && x.abs() <= 1.0), "{} {}", i.name, z.root);
                let f = hz(f32::from(z.root));
                let part = &a.l[frames(0.25)..frames(0.25) + frames(0.5).min(a.len() - frames(0.3))];
                let power = |f: f32| {
                    let mut c = (0f64, 0f64);
                    for (n, x) in part.iter().enumerate() {
                        let w = std::f64::consts::TAU * f64::from(f) * n as f64 / f64::from(SR);
                        let win = 0.5 - 0.5 * (std::f64::consts::TAU * n as f64 / part.len() as f64).cos();
                        c.0 += f64::from(*x) * w.cos() * win;
                        c.1 += f64::from(*x) * w.sin() * win;
                    }
                    c.0 * c.0 + c.1 * c.1
                };
                let best: i32 = (-60..=60).step_by(5).max_by(|a, b| power(f * (*a as f32 / 1200.0).exp2()).total_cmp(&power(f * (*b as f32 / 1200.0).exp2()))).unwrap();
                assert!(best.abs() <= 15, "{} key {}: {best} cents", i.name, z.root);
                if let Some([s, e]) = z.tone.hold {
                    let jump = (a.l[e - 1] - a.l[s - 1]).abs();
                    assert!(jump < 0.03, "{} key {}: loop jumps {jump}", i.name, z.root);
                }
            }
        }
    }
}
