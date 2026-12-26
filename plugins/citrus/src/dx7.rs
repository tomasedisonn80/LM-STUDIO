// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Yamaha DX7 voices as Kumquat patches: reads the synth's system exclusive dumps (one voice, or a bank of 32) and
//! sets six operators, their envelopes, scaling, LFO and algorithm to play close to it.
//!
//! The dump formats are in Yamaha's DX7 manual ("Data format"). The conversions are formulas fitted to widely
//! published measurements of the synth: a level step is 0.75 dB, an envelope rate doubles every four internal steps,
//! and a modulator at full level bends the phase by two cycles.
//!
//! What Kumquat has no equal for: the sample and hold LFO (a triangle plays), envelope rate scaling per key (the rates
//! are those of middle C), a feedback above one self modulation cell, and notes that never end (they end after their
//! release).

use crate::curve::{Curve, Point, GLOBAL};
use crate::preset::default_patch;
use crate::state::*;

/// A voice's settings as the single-voice dump holds them, one byte each.
const VOICE: usize = 155;
/// A voice as a bank packs it.
const PACKED: usize = 128;
const BANK: usize = 32 * PACKED;

/// The algorithms: which operator modulates which (from, to), the operators heard, and the feedback's path.
type Algorithm = (&'static [(u8, u8)], &'static [u8], (u8, u8));

const ALGORITHMS: [Algorithm; 32] = [
    (&[(2, 1), (6, 5), (5, 4), (4, 3)], &[1, 3], (6, 6)),
    (&[(2, 1), (6, 5), (5, 4), (4, 3)], &[1, 3], (2, 2)),
    (&[(3, 2), (2, 1), (6, 5), (5, 4)], &[1, 4], (6, 6)),
    (&[(3, 2), (2, 1), (6, 5), (5, 4)], &[1, 4], (4, 6)),
    (&[(2, 1), (4, 3), (6, 5)], &[1, 3, 5], (6, 6)),
    (&[(2, 1), (4, 3), (6, 5)], &[1, 3, 5], (5, 6)),
    (&[(2, 1), (4, 3), (5, 3), (6, 5)], &[1, 3], (6, 6)),
    (&[(2, 1), (4, 3), (5, 3), (6, 5)], &[1, 3], (4, 4)),
    (&[(2, 1), (4, 3), (5, 3), (6, 5)], &[1, 3], (2, 2)),
    (&[(3, 2), (2, 1), (5, 4), (6, 4)], &[1, 4], (3, 3)),
    (&[(3, 2), (2, 1), (5, 4), (6, 4)], &[1, 4], (6, 6)),
    (&[(2, 1), (4, 3), (5, 3), (6, 3)], &[1, 3], (2, 2)),
    (&[(2, 1), (4, 3), (5, 3), (6, 3)], &[1, 3], (6, 6)),
    (&[(2, 1), (4, 3), (5, 4), (6, 4)], &[1, 3], (6, 6)),
    (&[(2, 1), (4, 3), (5, 4), (6, 4)], &[1, 3], (2, 2)),
    (&[(2, 1), (3, 1), (5, 1), (4, 3), (6, 5)], &[1], (6, 6)),
    (&[(2, 1), (3, 1), (5, 1), (4, 3), (6, 5)], &[1], (2, 2)),
    (&[(2, 1), (3, 1), (4, 1), (5, 4), (6, 5)], &[1], (3, 3)),
    (&[(3, 2), (2, 1), (6, 4), (6, 5)], &[1, 4, 5], (6, 6)),
    (&[(3, 1), (3, 2), (5, 4), (6, 4)], &[1, 2, 4], (3, 3)),
    (&[(3, 1), (3, 2), (6, 4), (6, 5)], &[1, 2, 4, 5], (3, 3)),
    (&[(2, 1), (6, 3), (6, 4), (6, 5)], &[1, 3, 4, 5], (6, 6)),
    (&[(3, 2), (6, 4), (6, 5)], &[1, 2, 4, 5], (6, 6)),
    (&[(6, 3), (6, 4), (6, 5)], &[1, 2, 3, 4, 5], (6, 6)),
    (&[(6, 4), (6, 5)], &[1, 2, 3, 4, 5], (6, 6)),
    (&[(3, 2), (5, 4), (6, 4)], &[1, 2, 4], (6, 6)),
    (&[(3, 2), (5, 4), (6, 4)], &[1, 2, 4], (3, 3)),
    (&[(2, 1), (4, 3), (5, 4)], &[1, 3, 6], (5, 5)),
    (&[(4, 3), (6, 5)], &[1, 2, 3, 5], (6, 6)),
    (&[(4, 3), (5, 4)], &[1, 2, 3, 6], (5, 5)),
    (&[(6, 5)], &[1, 2, 3, 4, 5], (6, 6)),
    (&[], &[1, 2, 3, 4, 5, 6], (6, 6)),
];

/// A DX7 voice, in the order of the single-voice dump (operator 6 first), every value within its range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Voice([u8; VOICE]);

/// The voices of a file: every DX7 voice or bank dump in it, or a bank without its header.
pub fn read(b: &[u8]) -> Vec<Voice> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let at = &b[i..];
        // F0, Yamaha, the channel, the format (0 a voice, 9 a bank), the byte count in two 7-bit halves.
        let format = match at {
            [0xF0, 0x43, ch, f @ (0 | 9), _, _, ..] if *ch < 0x10 => *f,
            _ => {
                i += 1;
                continue;
            }
        };
        let n = if format == 9 { BANK } else { VOICE };
        let Some(data) = at.get(6..6 + n) else { break };
        if format == 9 {
            out.extend(data.chunks_exact(PACKED).map(Voice::unpack));
        } else {
            out.push(Voice::new(data));
        }
        i += 6 + n;
    }
    if out.is_empty() && b.len() == BANK && b.iter().all(|&x| x < 0x80) {
        out.extend(b.chunks_exact(PACKED).map(Voice::unpack));
    }
    out
}

impl Voice {
    fn new(data: &[u8]) -> Voice {
        let mut v = [0u8; VOICE];
        v.copy_from_slice(&data[..VOICE]);
        // The highest value of an operator's settings and of the voice's.
        const OP: [u8; 21] = [99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 3, 3, 7, 3, 7, 99, 1, 31, 99, 14];
        const COMMON: [u8; 19] = [99, 99, 99, 99, 99, 99, 99, 99, 31, 7, 1, 99, 99, 99, 99, 1, 5, 7, 48];
        for (x, most) in v.iter_mut().zip(OP.iter().cycle().take(126).chain(&COMMON)) {
            *x = (*x).min(*most);
        }
        Voice(v)
    }

    fn unpack(p: &[u8]) -> Voice {
        let mut v = [0u8; VOICE];
        for (from, to) in p[..102].chunks_exact(17).zip(v.chunks_exact_mut(21)) {
            to[..11].copy_from_slice(&from[..11]);
            (to[11], to[12]) = (from[11] & 3, from[11] >> 2 & 3);
            (to[13], to[20]) = (from[12] & 7, from[12] >> 3 & 15);
            (to[14], to[15]) = (from[13] & 3, from[13] >> 2 & 7);
            to[16] = from[14];
            (to[17], to[18]) = (from[15] & 1, from[15] >> 1 & 31);
            to[19] = from[16];
        }
        v[126..135].copy_from_slice(&p[102..111]);
        (v[135], v[136]) = (p[111] & 7, p[111] >> 3 & 1);
        v[137..141].copy_from_slice(&p[112..116]);
        (v[141], v[142], v[143]) = (p[116] & 1, p[116] >> 1 & 7, p[116] >> 4 & 7);
        v[144..155].copy_from_slice(&p[117..128]);
        Voice::new(&v)
    }

    pub fn name(&self) -> String {
        let text: String = self.0[145..].iter().map(|&c| if (0x20..0x7F).contains(&c) { char::from(c) } else { ' ' }).collect();
        let text = text.trim();
        if text.is_empty() { "DX7".into() } else { text.into() }
    }

    /// Operator `o`'s 21 settings, operator 1 being 0.
    fn op(&self, o: usize) -> &[u8] {
        let at = (OPERATORS - 1 - o) * 21;
        &self.0[at..at + 21]
    }

    /// The voice as a Kumquat patch.
    pub fn patch(&self) -> State {
        let v = &self.0;
        let mut st = default_patch();
        st.name = self.name();
        st.matrix = [0; 81];
        st.master_lfo = 128;
        st.main_pitch = i32::from(v[144]) - 24;
        // The master envelope knobs in the middle: they leave the envelopes as they are.
        st.s[..8].copy_from_slice(&[128, 128, 0, 128, 128, 128, 0, 128]);
        let lfo = self.lfo();
        let pitch = self.pitch_envelope();
        // Pitch modulation's reach in cents: an octave at full depth and sensitivity.
        const SENSITIVITY: [f32; 8] = [0.0, 0.04, 0.08, 0.13, 0.22, 0.36, 0.6, 1.0];
        let vibrato = 1200.0 * SENSITIVITY[usize::from(v[143])] * f32::from(v[139]) / 99.0;
        let mut peaks = [0f32; OPERATORS];
        for o in 0..OPERATORS {
            let p = self.op(o);
            let m = &mut st.modules[o];
            m.header[1] = 256;
            m.header[2] = PITCH_RANGE;
            m.op.levels[0] = 1.0;
            m.op.flags[FREE_RUN] = u8::from(v[136] == 0);
            (m.op.ratio, m.op.offset) = frequency(p);
            let (key, vel, mut peak) = levels(p);
            // Tremolo only lowers the level; Kumquat's goes both ways round the middle.
            let depth = [0.0, 0.26, 0.43, 1.0][usize::from(p[14])] * f32::from(v[140]) / 99.0 * 12.0;
            let low = (-depth).exp2();
            peak *= (1.0 + low) / 2.0;
            peaks[o] = if p[16] == 0 { 0.0 } else { peak };
            let volume = &mut m.arts[OP_VOLUME];
            volume.env = envelope(p);
            volume.env_amount = 1.0;
            (volume.maps[MAP_KEY], volume.maps[MAP_VEL]) = (key, vel);
            if depth > 0.0 {
                volume.lfo = at_depth(&lfo, (1.0 - low) / (1.0 + low));
            }
            let art = &mut m.arts[OP_PITCH];
            art.env_amount = 1.0;
            if let Some(env) = &pitch {
                art.env = env.clone();
            }
            if vibrato > 0.0 {
                art.lfo = at_depth(&lfo, vibrato / PITCH_RANGE as f32);
            }
        }
        let (paths, heard, (from, to)) = ALGORITHMS[usize::from(v[134])];
        let op = |o: u8| usize::from(o) - 1;
        for &(from, to) in paths {
            st.matrix[op(to) * 9 + op(from)] = cell(peaks[op(from)] * 0.5);
        }
        for &o in heard {
            st.matrix[op(o) * 9 + COL_OUT] = cell(0.7 * peaks[op(o)] / (heard.len() as f32).sqrt());
        }
        if v[135] > 0 {
            // The feedback's reach in cycles; a cell reaches 4 of them, one on the diagonal 35 / 128.
            let cycles = (f32::from(v[135]) - 7.0).exp2() * peaks[op(from)];
            let reach = if from == to { 35.0 / 128.0 } else { 4.0 };
            st.matrix[op(to) * 9 + op(from)] = cell((cycles / reach).min(1.0));
        }
        st
    }

    /// The LFO at full depth: its wave, speed and delay.
    fn lfo(&self) -> Curve {
        let v = &self.0;
        let speed = f64::from(v[137]);
        let hz = if speed <= 64.0 { 0.0625 + speed * 0.166 } else { 10.7 * ((speed - 64.0) * 0.0436).exp() };
        let mut c = Curve::default_of(crate::curve::LFO);
        c.enabled = true;
        // Kumquat's speed knob, the other way round: (10001 ^ knob - 1) * 0.0032 Hz.
        c.lfo[0] = ((hz / 0.0032 + 1.0).ln() / 10001f64.ln() * 65536.0).round().min(65536.0) as i32;
        match v[142] {
            1 => c.lfo[2] = -128,
            2 => c.lfo[2] = 128,
            3 => c.lfo[1] = 128,
            4 => c.lfo[1] = SINE,
            _ => {}
        }
        if v[141] == 0 {
            c.flags |= GLOBAL;
        }
        c.points = vec![Point { level: 1.0, ..Point::default() }];
        if v[138] > 0 {
            // Silent for a time, then in over the same time again.
            let k = u32::from(99 - v[138]);
            let wait = 85.2 / f64::from((16 + (k & 15)) << (1 + (k >> 4)));
            c.points = [(0.0, 0.5), (wait, 0.5), (wait, 1.0)].map(|(t, level)| point(t, level)).to_vec();
        }
        c
    }

    /// The pitch envelope, `None` when it stays in the middle.
    fn pitch_envelope(&self) -> Option<Curve> {
        let (rates, levels) = (&self.0[126..130], &self.0[130..134]);
        if levels.iter().all(|&l| l == 50) {
            return None;
        }
        // Octaves: 1/32 a step near the middle, up to 4 at the ends.
        let octaves = |l: u8| {
            let d = f64::from(l) - 50.0;
            let far = (d.abs() - 33.0).max(0.0);
            (d.abs() + far * far * 0.27).min(128.0).copysign(d) / 32.0
        };
        let speed = |r: u8| {
            let r = f64::from(r);
            (if r <= 25.0 { 1.0 + r * 0.52 } else { 14.0 * ((r - 25.0) * 0.0392).exp() }) / 21.3
        };
        let level = |l: u8| (0.5 + octaves(l) * 1200.0 / (2.0 * f64::from(PITCH_RANGE))) as f32;
        let mut points = vec![point(0.0, level(levels[3]))];
        let mut from = levels[3];
        for (&to, &rate) in levels.iter().zip(rates) {
            points.push(point((octaves(to) - octaves(from)).abs() / speed(rate), level(to)));
            from = to;
        }
        Some(envelope_of(points, 1, 3))
    }
}

/// The pitch articulators' range in cents each way: what a full DX7 pitch envelope reaches.
const PITCH_RANGE: i32 = 4800;

/// The LFO tension that rounds the triangle to nearly a sine.
const SINE: i32 = 26;

/// A point `seconds` after the one before (a curve counts half seconds).
fn point(seconds: f64, level: f32) -> Point {
    Point { dist: (seconds * 2.0) as f32, level, ..Point::default() }
}

fn envelope_of(points: Vec<Point>, decay: i32, sustain: i32) -> Curve {
    let mut c = Curve::default_of(crate::curve::ENVELOPE);
    (c.points, c.enabled, c.decay, c.sustain) = (points, true, decay, sustain);
    c.prepare();
    c
}

/// `lfo` reaching `depth` (0..1) of its articulator each way.
fn at_depth(lfo: &Curve, depth: f32) -> Curve {
    let mut c = lfo.clone();
    for p in c.points.iter_mut() {
        p.level = 0.5 + (p.level - 0.5) * depth.min(1.0);
    }
    c.prepare();
    c
}

/// The matrix cell of gain `g`: the level curve the other way round.
fn cell(g: f32) -> i32 {
    ((g * 10.0 + 1.0).ln() / 11f32.ln() * 256.0).round() as i32
}

/// The ratio (10000 = 1) and the offset (0.01 Hz) of an operator.
fn frequency(p: &[u8]) -> (i32, i32) {
    let (coarse, fine) = (f64::from(p[18]), f64::from(p[19]));
    if p[17] == 1 {
        let hz = 10f64.powf(f64::from(p[18] & 3) + fine / 100.0);
        return (0, (hz * 100.0).round() as i32);
    }
    let ratio = if p[18] == 0 { 0.5 } else { coarse } * (1.0 + fine / 100.0);
    // A detune step is about a cent.
    let detune = ((f64::from(p[20]) - 7.0) / 1200.0).exp2();
    ((ratio * detune * 10000.0).round() as i32, 0)
}

/// An output or envelope level 0..99 in steps of 0.75 dB, 127 the loudest.
fn steps(level: u8) -> f64 {
    let l = f64::from(level);
    // Straight from 20 up; below, the steps grow towards 0.
    if level >= 20 { l + 28.0 } else { 48.0 * (l / 20.0).powf(0.63) }
}

/// Keyboard level scaling at `key`, in level steps.
fn scaling(p: &[u8], key: i32) -> f64 {
    // The break point counts from A-1 (key 21); keys go in groups of three.
    let away = key - i32::from(p[8]) - 17;
    let (group, depth, shape) = if away >= 0 { ((away + 1) / 3, p[10], p[12]) } else { ((1 - away) / 3, p[9], p[11]) };
    let g = f64::from(group);
    // Shapes: 0 falls straight, 1 falls ever faster, 2 rises ever faster, 3 rises straight.
    let by = if matches!(shape, 0 | 3) {
        g * f64::from(depth) * 0.08
    } else {
        let x = if g < 10.0 { g } else if g <= 24.0 { 11.0 * ((g - 10.0) / 4.0).exp2() } else { 124.0 + 16.0 * (g - 24.0) };
        x.min(250.0) * f64::from(depth) * 0.01
    };
    if shape < 2 { -by } else { by }
}

/// The key and velocity maps of an operator's volume, each at 1 where it is loudest, and the gain they leave out.
fn levels(p: &[u8]) -> (Curve, Curve, f32) {
    let map = |gain: &dyn Fn(f64) -> f64, n: usize| {
        let v: Vec<f64> = (0..=n).map(|k| gain(k as f64 / n as f64)).collect();
        let peak = v.iter().copied().fold(1e-9, f64::max);
        let mut c = Curve::default_of(crate::curve::MAP);
        c.points = v
            .iter()
            .enumerate()
            .map(|(k, x)| Point { dist: if k == 0 { 0.0 } else { 1.0 / n as f32 }, level: (x / peak) as f32, ..Point::default() })
            .collect();
        c.prepare();
        (c, peak)
    };
    let key = |x: f64| (((steps(p[16]) + scaling(p, (x * 120.0).round() as i32)).clamp(0.0, 127.0) - 127.0) / 8.0).exp2();
    // Velocity 100 is the level set.
    let velocity = |x: f64| (x * 1.28).powf(0.34 * f64::from(p[15]));
    let (keys, a) = map(&key, 40);
    let (velocities, b) = map(&velocity, 16);
    (keys, velocities, (a * b) as f32)
}

/// An operator's volume envelope. Levels fall evenly in dB and rise fast at first, so each stage is drawn with a point
/// about every 6 dB.
fn envelope(p: &[u8]) -> Curve {
    // The level the synth counts with, in doublings: 15 at full output and envelope level.
    let full = 15.0 + (steps(p[16]) - 127.0) / 8.0;
    let doublings = |l: u8| full + (steps(l) - 127.0) / 8.0;
    let level = |d: f64| if d - full < -13.0 { 0.0 } else { (d - full).exp2() as f32 };
    // Rate scaling as middle C has it.
    let faster = usize::from(p[13]) * 13 / 8;
    let speed = |rate: u8| {
        let q = (usize::from(rate) * 41 / 64 + faster).min(63);
        689.0 * (4 + q % 4) as f64 * ((q / 4) as f64 - 16.0).exp2()
    };
    let mut at = doublings(p[7]).max(0.0);
    let mut points = vec![point(0.0, level(at))];
    let mut marks = [0i32; 4];
    for k in 0..4 {
        let (to, speed) = (doublings(p[4 + k]).max(0.0), speed(p[k]));
        if to > at {
            // A rise starts from about -50 dB and closes in on a level two doublings over the top.
            let from = at.max(6.7).min(to);
            let n = ((to - from).ceil() as usize).max(1);
            let time = |d: f64| ((17.0 - from) / (17.0 - d)).ln() / speed;
            for j in 1..=n {
                let (a, b) = (from + (to - from) * (j - 1) as f64 / n as f64, from + (to - from) * j as f64 / n as f64);
                points.push(point(time(b) - time(a), level(b)));
            }
        } else {
            let n = ((at - to).ceil() as usize).max(1);
            for j in 1..=n {
                points.push(point((at - to) / n as f64 / speed, level(at - (at - to) * j as f64 / n as f64)));
            }
        }
        at = to;
        marks[k] = points.len() as i32 - 1;
    }
    if points[points.len() - 1].level > 0.0 {
        points.push(point(0.02, 0.0));
    }
    envelope_of(points, marks[0], marks[2])
}

/// A dump of one voice for tests: algorithm 32 with only operator 1 heard, a plain organ-like sine, changed by `edit`
/// (the voice's 155 settings, operator 6 first).
#[doc(hidden)]
pub fn test_voice(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut v = [0u8; VOICE];
    for op in v[..126].chunks_exact_mut(21) {
        op[..8].copy_from_slice(&[99, 99, 99, 99, 99, 99, 99, 0]);
        (op[18], op[20]) = (1, 7);
    }
    v[5 * 21 + 16] = 99;
    v[126..134].copy_from_slice(&[99, 99, 99, 99, 50, 50, 50, 50]);
    (v[134], v[136], v[144]) = (31, 1, 24);
    v[145..].copy_from_slice(b"TEST TONE ");
    edit(&mut v);
    let sum = v.iter().fold(0u8, |s, x| s.wrapping_add(*x));
    let mut out = vec![0xF0, 0x43, 0, 0, 1, 27];
    out.extend(v);
    out.extend([sum.wrapping_neg() & 0x7F, 0xF7]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Kumquat, NoteOn};
    use crate::voice::Levels;

    fn voice(edit: impl FnOnce(&mut [u8])) -> Voice {
        read(&test_voice(edit)).remove(0)
    }

    /// Plays the voice for `n` samples at 48 kHz, released half way.
    fn play(v: &Voice, velocity: f32, n: usize) -> Vec<f32> {
        // As a project keeps it.
        let st = State::from_bytes(&v.patch().to_bytes(None)).expect("the patch reads back");
        let mut c = Kumquat::new(48000);
        c.set_state(st);
        let levels = Levels { vol: 1.0, pan: 0.0, pitch: 0.0, mod_x: 0.0, mod_y: 0.0 };
        c.note_on(NoteOn { levels, velocity, release: 0.5 });
        let (mut l, mut r) = (vec![0.0f32; n], vec![0.0f32; n]);
        c.render(&mut l, &mut r);
        l
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Packs a voice the way a bank holds it.
    fn pack(v: &Voice) -> Vec<u8> {
        let v = &v.0;
        let mut p = Vec::new();
        for o in v[..126].chunks_exact(21) {
            p.extend(&o[..11]);
            p.extend([o[11] | o[12] << 2, o[13] | o[20] << 3, o[14] | o[15] << 2, o[16], o[17] | o[18] << 1, o[19]]);
        }
        p.extend(&v[126..135]);
        p.push(v[135] | v[136] << 3);
        p.extend(&v[137..141]);
        p.push(v[141] | v[142] << 1 | v[143] << 4);
        p.extend(&v[144..]);
        p
    }

    /// A single voice, a bank and a bank without a header give the same voices; anything else gives none.
    #[test]
    fn dumps_read() {
        let one = voice(|v| {
            for (k, x) in v[..145].iter_mut().enumerate() {
                *x = (k * 7 % 128) as u8;
            }
        });
        assert_eq!(one.name(), "TEST TONE");
        let packed = pack(&one);
        assert_eq!(packed.len(), PACKED);
        let bare = packed.repeat(32);
        let mut bank = vec![0xF0, 0x43, 0, 9, 32, 0];
        bank.extend(&bare);
        bank.extend([0, 0xF7]);
        for b in [bare, bank.clone()] {
            let got = read(&b);
            assert_eq!(got.len(), 32);
            assert!(got.iter().all(|v| *v == one));
        }
        assert!(read(&bank[..200]).is_empty() && read(b"no dump").is_empty() && read(&[]).is_empty());
    }

    /// Every algorithm uses each operator once as a source or as a heard one, and never a heard one as a modulator.
    #[test]
    fn algorithms_hold_together() {
        for (n, (paths, heard, (from, to))) in ALGORITHMS.iter().enumerate() {
            for o in 1..=6u8 {
                let modulates = paths.iter().any(|p| p.0 == o);
                assert!(modulates != heard.contains(&o), "algorithm {}: operator {o}", n + 1);
            }
            assert!(from <= to, "algorithm {}", n + 1);
        }
    }

    /// Any voice gives a patch that plays without a bad number.
    #[test]
    fn odd_voices_play() {
        for seed in 0..24usize {
            let v = voice(|v| {
                for (k, x) in v[..145].iter_mut().enumerate() {
                    *x = ((k * 37 + seed * 91) * (seed + 3) % 100) as u8;
                }
            });
            assert!(play(&v, 0.8, 4800).iter().all(|x| x.is_finite() && x.abs() < 8.0), "voice {seed}");
        }
    }

    /// Output level steps are 0.75 dB, velocity acts by its sensitivity, and a decay falls at the rate set.
    #[test]
    fn levels_and_rates_follow_the_settings() {
        let at = |level: u8, sense: u8, velocity: f32| {
            let v = voice(|v| (v[5 * 21 + 16], v[5 * 21 + 15]) = (level, sense));
            rms(&play(&v, velocity, 9600)[4800..])
        };
        let db = |a: f32, b: f32| 20.0 * (a / b).log10();
        assert!((db(at(99, 0, 0.78), at(79, 0, 0.78)) - 15.05).abs() < 0.3);
        assert!(db(at(99, 0, 0.9), at(99, 0, 0.2)).abs() < 0.05);
        assert!(db(at(99, 7, 0.78), at(99, 7, 0.39)) > 12.0);
        // Rate 50 is internal rate 32: 689 * 4 / 2^8 doublings a second.
        let v = voice(|v| (v[5 * 21 + 1], v[5 * 21 + 5], v[5 * 21 + 6]) = (50, 0, 0));
        let x = play(&v, 0.78, 24000);
        let fall = db(rms(&x[2400..4800]), rms(&x[7200..9600]));
        assert!((fall - 0.1 * 6.02 * 10.77).abs() < 0.8, "{fall} dB in 0.1 s");
    }

    /// The LFO's square is one, its saws go the way their names say.
    #[test]
    fn lfo_waves() {
        use crate::curve::LfoShape;
        let wave = |k: u8| {
            let shape = LfoShape::new(&voice(|v| v[142] = k).lfo(), 0.001);
            [0.1f64, 0.4, 0.6, 0.9].map(|x| shape.wave((x * 4_294_967_295.0) as u32))
        };
        let square = wave(3);
        assert!(square.iter().all(|x| x.abs() > 0.95), "{square:?}");
        // The sine leaves the triangle's straight line by as much as a sine does half way up.
        let half = {
            let shape = LfoShape::new(&voice(|v| v[142] = 4).lfo(), 0.001);
            shape.wave((0.125 * 4_294_967_295.0) as u32)
        };
        assert!((half - 0.707).abs() < 0.03, "{half}");
        let (down, up) = (wave(1), wave(2));
        assert!(down.windows(2).all(|w| w[1] < w[0]) && up.windows(2).all(|w| w[1] > w[0]), "{down:?} {up:?}");
    }
}
