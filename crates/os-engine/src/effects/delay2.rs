// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's tempo delay (Lemon Tempo Delay), configured from a Fruity Delay 2 saved state.
//!
//! From the public manual: the time in 48ths of a step, the three ways the feedback treats the channels, a feedback
//! that never fades at its maximum, the cutoff in the feedback, an offset of either channel. The volume knobs follow
//! the level curve of the other effects. The cutoff's scale is Lemon Studio's choice.

use super::planar::{at, Glide, Planar};
use os_dsp::level::curve;

pub const PARAMS: usize = 8;
pub const PAN: usize = 0;
pub const VOLUME: usize = 1;
pub const DRY: usize = 2;
pub const FEEDBACK: usize = 3;
pub const TIME: usize = 4;
pub const OFFSET: usize = 5;
pub const MODE: usize = 6;
pub const CUTOFF: usize = 7;

pub const RANGES: [(i32, i32); PARAMS] = [(-128, 128), (0, 160), (0, 160), (0, 127), (0, 768), (-512, 512), (0, 2), (0, 128)];
pub const DEFAULTS: [i32; PARAMS] = [0, 100, 128, 64, 144, 0, 0, 128];
pub const MODES: [&str; 3] = ["Normal", "Inverted", "Ping pong"];

/// The slowest tempo the longest time is played whole at.
const SLOWEST: f64 = 30.0;

/// The offset's time in seconds, up to half a second at either end.
pub fn offset_seconds(v: i32) -> f64 {
    (1001f64.powf(f64::from(v.unsigned_abs()) / 512.0) - 1.0) / 2000.0
}

/// The feedback filter's cutoff, `None` at the knob's end (no filter).
pub fn cutoff_hz(v: i32) -> Option<f32> {
    (v < 128).then(|| 20.0 * 1000f32.powf(v as f32 / 128.0))
}

/// Steps the delay lasts.
pub fn steps(v: i32) -> f64 {
    f64::from(v) / 48.0
}

pub struct Delay2 {
    rate: u32,
    bpm: f64,
    v: [i32; PARAMS],
    line: [Vec<f32>; 2],
    pos: usize,
    /// The delays being played, in frames, and where they are going.
    now: [f32; 2],
    to: [f32; 2],
    slide: f32,
    lp: [f32; 2],
    lp_k: f32,
    input: [Glide; 2],
    dry: Glide,
    feedback: Glide,
}

impl Delay2 {
    pub fn new(rate: u32, v: &[i32]) -> Delay2 {
        let g = Glide::new(rate, 0.0);
        let mut d = Delay2 {
            rate,
            bpm: 140.0,
            v: std::array::from_fn(|k| v[k]),
            line: [Vec::new(), Vec::new()],
            pos: 0,
            now: [1.0; 2],
            to: [1.0; 2],
            slide: 0.0,
            lp: [0.0; 2],
            lp_k: 1.0,
            input: [g; 2],
            dry: g,
            feedback: g,
        };
        d.allocate();
        d.derive();
        d.reset();
        d
    }

    fn allocate(&mut self) {
        let seconds = 16.0 * 60.0 / SLOWEST / 4.0 + 0.5;
        let n = ((seconds * f64::from(self.rate)) as usize + 4).next_power_of_two();
        self.line = [vec![0.0; n], vec![0.0; n]];
        self.slide = 1.0 - (-1.0 / (0.05 * self.rate as f32)).exp();
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        let rate = f64::from(self.rate);
        let base = steps(v[TIME]) * 15.0 / self.bpm.max(1.0) * rate;
        let offset = offset_seconds(v[OFFSET]) * rate;
        let longest = (self.line[0].len() - 4) as f64;
        for (side, to) in self.to.iter_mut().enumerate() {
            let late = if (v[OFFSET] < 0) == (side == 0) { offset } else { 0.0 };
            *to = (base + late).round().clamp(1.0, longest) as f32;
        }
        let volume = curve(v[VOLUME] as f32 / 128.0);
        let pan = v[PAN] as f32 / 128.0;
        self.input[0].set(volume * (1.0 - pan).min(1.0));
        self.input[1].set(volume * (1.0 + pan).min(1.0));
        self.dry.set(curve(v[DRY] as f32 / 128.0));
        self.feedback.set(v[FEEDBACK] as f32 / 127.0);
        self.lp_k = cutoff_hz(v[CUTOFF]).map_or(1.0, |hz| 1.0 - (-std::f32::consts::TAU * hz / self.rate as f32).exp());
    }

    /// The line's value `d` frames ago.
    #[inline]
    fn read(line: &[f32], pos: usize, d: f32) -> f32 {
        let mask = line.len() - 1;
        let whole = d as usize;
        let part = d - whole as f32;
        let a = line[pos.wrapping_sub(whole) & mask];
        if part == 0.0 { a } else { a + (line[pos.wrapping_sub(whole + 1) & mask] - a) * part }
    }
}

impl Planar for Delay2 {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        if rate != self.rate {
            self.rate = rate;
            self.allocate();
            for g in self.input.iter_mut().chain([&mut self.dry, &mut self.feedback]) {
                g.set_rate(rate);
            }
            self.derive();
        }
        self.reset();
    }
    fn reset(&mut self) {
        for l in &mut self.line {
            l.fill(0.0);
        }
        (self.lp, self.now) = ([0.0; 2], self.to);
        for g in self.input.iter_mut().chain([&mut self.dry, &mut self.feedback]) {
            g.end();
        }
    }
    fn set_tempo(&mut self, bpm: f64) {
        if bpm != self.bpm && bpm > 0.0 {
            self.bpm = bpm;
            self.derive();
        }
    }
    fn hold(&self) -> f32 {
        1.0 + self.line[0].len() as f32 / self.rate as f32
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mode = at(&self.v, MODE, RANGES[MODE]);
        let mask = self.line[0].len() - 1;
        for (l, r) in left.iter_mut().zip(right) {
            let mut wet = [0.0; 2];
            for (c, w) in wet.iter_mut().enumerate() {
                let d = self.to[c] - self.now[c];
                self.now[c] = if d.abs() < 0.01 { self.to[c] } else { self.now[c] + d * self.slide };
                *w = Delay2::read(&self.line[c], self.pos, self.now[c]);
                self.lp[c] += (*w - self.lp[c]) * self.lp_k;
                if self.lp[c].abs() < 1e-15 {
                    self.lp[c] = 0.0;
                }
            }
            let mut x = [*l * self.input[0].next(), *r * self.input[1].next()];
            // Inverted: the echoes are on the other side. Ping pong: each on the other side of the one before.
            if mode != 0 {
                x.swap(0, 1);
            }
            let mut back = self.lp;
            if mode == 2 {
                back.swap(0, 1);
            }
            let f = self.feedback.next();
            for c in 0..2 {
                self.line[c][self.pos] = x[c] + back[c] * f;
            }
            self.pos = (self.pos + 1) & mask;
            let dry = self.dry.next();
            (*l, *r) = (*l * dry + wet[0], *r * dry + wet[1]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    /// A click on the left at 120 BPM (a step = 6000 frames), one step of delay.
    fn echoes(change: &[(usize, i32)]) -> (Vec<f32>, Vec<f32>) {
        let mut v = DEFAULTS;
        (v[VOLUME], v[DRY], v[TIME]) = (128, 0, 48);
        for &(k, x) in change {
            v[k] = x;
        }
        let mut d = Delay2::new(RATE, &v);
        d.set_tempo(120.0);
        d.reset();
        let mut l = vec![0.0; 30000];
        l[0] = 1.0;
        run(&mut d, &l, &vec![0.0; 30000])
    }

    #[test]
    fn echoes_come_every_step_and_fade_by_the_feedback() {
        let (l, r) = echoes(&[]);
        assert!((l[6000] - 1.0).abs() < 1e-6);
        assert!((l[12000] - 64.0 / 127.0).abs() < 1e-6);
        assert!(r.iter().all(|&x| x == 0.0));
        let (l, _) = echoes(&[(FEEDBACK, 127)]);
        assert!((l[24000] - 1.0).abs() < 1e-5, "full feedback never fades");
        assert!(echoes(&[(FEEDBACK, 0)]).0[12000] == 0.0);
    }

    #[test]
    fn the_modes_put_the_echoes_on_their_sides() {
        let sides = |mode| {
            let (l, r) = echoes(&[(MODE, mode)]);
            [6000, 12000, 18000].map(|i| if l[i] > r[i] { 'L' } else { 'R' })
        };
        assert_eq!(sides(0), ['L', 'L', 'L']);
        assert_eq!(sides(1), ['R', 'R', 'R']);
        assert_eq!(sides(2), ['R', 'L', 'R']);
    }

    #[test]
    fn the_offset_delays_the_side_it_points_to_and_the_cutoff_dulls_later_echoes() {
        let (l, _) = echoes(&[(OFFSET, -512)]);
        assert!(l[6000] == 0.0 && l[30000 - 1] == 0.0 && l[6000 + 24000 - 1] == 0.0);
        assert!((echoes(&[(OFFSET, 512)]).0[6000] - 1.0).abs() < 1e-6);
        let (l, _) = echoes(&[(CUTOFF, 80)]);
        assert!((l[6000] - 1.0).abs() < 1e-6 && l[12000] < 0.2);
    }
}
