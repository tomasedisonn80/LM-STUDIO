// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's stacked flangers (Lemon Unison Flanger): up to nine short swept delays, each with its own speed,
//! depth and start, so that one voice sounds like several.
//!
//! The controls and what they do follow Image-Line's public manual page of Fruity Flangus, and the order and ranges of
//! the settings the open-source converter DawVert. The seconds and Hz behind them are Lemon Studio's own.

use std::f32::consts::TAU;

use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const ORDER: usize = 0;
pub const DEPTH: usize = 1;
pub const SPEED: usize = 2;
pub const DELAY: usize = 3;
pub const SPREAD: usize = 4;
pub const CROSS: usize = 5;
pub const DRY: usize = 6;
pub const WET: usize = 7;
pub const PARAMS: usize = 8;

const SIGNED: Unit = Unit::Linear(100.0 / 128.0, 1, "%");

pub const KNOBS: [Knob; PARAMS] = [
    knob("order", "Order", "ORD", (0, 9), 4, Unit::Linear(1.0, 0, "")),
    knob("depth", "Depth", "DEPTH", (0, 1024), 256, Unit::Curve(|x| 8.0 * x * x, "ms")),
    knob("speed", "Speed", "SPD", (0, 1024), 256, Unit::Curve(|x| 8.0 * x * x, "Hz")),
    knob("delay", "Delay", "DEL", (0, 128), 32, Unit::Linear(20.0 / 128.0, 2, " ms")),
    knob("spread", "Spread", "SPRD", (0, 128), 64, SIGNED),
    knob("cross", "Stereo cross", "CROSS", (-128, 128), 0, SIGNED),
    knob("dry", "Dry", "DRY", (-128, 128), 0, SIGNED),
    knob("wet", "Wet", "WET", (-128, 128), 128, SIGNED),
];

pub const MOST: usize = 9;

pub struct UnisonFlanger {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    lines: [Line; 2],
    phases: [f32; MOST],
    /// How loud each flanger is, so that one comes and goes softly.
    on: [Glide; MOST],
    depth: Glide,
    delay: Glide,
    cross: Glide,
    dry: Glide,
    wet: Glide,
}

/// Where flanger `k` of `n` stands among them, -1 to 1.
fn place(k: usize, n: usize) -> f32 {
    if n < 2 { 0.0 } else { 2.0 * k as f32 / (n - 1) as f32 - 1.0 }
}

impl UnisonFlanger {
    pub fn new(rate: u32, v: &[i32]) -> UnisonFlanger {
        let r = rate as f32;
        let g = Glide::new(rate, 0.0);
        let mut f = UnisonFlanger {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            lines: std::array::from_fn(|_| Line::new((0.08 * r) as usize)),
            // The golden ratio keeps every start apart from the rest.
            phases: std::array::from_fn(|k| (k as f32 * 0.618_034).fract()),
            on: [g; MOST],
            depth: g,
            delay: g,
            cross: g,
            dry: g,
            wet: g,
        };
        f.derive();
        f.on.iter_mut().chain([&mut f.depth, &mut f.delay, &mut f.cross, &mut f.dry, &mut f.wet]).for_each(Glide::end);
        f
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let n = self.v[ORDER];
        for (k, on) in self.on.iter_mut().enumerate() {
            on.set(if (k as f32) < n { 1.0 / n.sqrt() } else { 0.0 });
        }
        self.depth.set(self.v[DEPTH] / 1000.0 * self.rate);
        self.delay.set(self.v[DELAY] / 1000.0 * self.rate);
        self.cross.set(self.v[CROSS] / 100.0);
        self.dry.set(self.v[DRY] / 100.0);
        self.wet.set(self.v[WET] / 100.0);
    }
}

impl Planar for UnisonFlanger {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = UnisonFlanger::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = UnisonFlanger::new(self.rate as u32, &self.ints);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = self.v[ORDER] as usize;
        let spread = self.v[SPREAD] / 100.0;
        let step: [f32; MOST] = std::array::from_fn(|k| self.v[SPEED] / self.rate * 2f32.powf(place(k, n) * spread));
        for (l, r) in left.iter_mut().zip(right) {
            let (depth, delay) = (self.depth.next(), self.delay.next());
            let (cross, dry, wet) = (self.cross.next(), self.dry.next(), self.wet.next());
            self.lines[0].write(*l);
            self.lines[1].write(*r);
            let mut out = [0.0; 2];
            for k in 0..MOST {
                let on = self.on[k].next();
                if on == 0.0 {
                    continue;
                }
                let p = place(k, n) * spread;
                self.phases[k] = (self.phases[k] + step[k]).fract();
                let deep = depth * (1.0 + 0.5 * p);
                let base = 1.0 + delay * (1.0 + 0.7 * p);
                for (side, y) in out.iter_mut().enumerate() {
                    // The right one a quarter turn on: a wide image from a mono sound.
                    let lfo = 0.5 + 0.5 * (TAU * (self.phases[k] + 0.25 * side as f32)).sin();
                    *y += on * self.lines[side].read(base + deep * lfo);
                }
            }
            let [a, b] = out;
            *l = *l * dry + (a + b * cross) * wet;
            *r = *r * dry + (b + a * cross) * wet;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> UnisonFlanger {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        UnisonFlanger::new(RATE, &v)
    }

    #[test]
    fn dry_passes_and_a_negative_one_inverts() {
        let x = sine(440.0, 0.5, 4800);
        assert_eq!(run(&mut with(&[(DRY, 128), (WET, 0)]), &x, &x).0, x);
        let flipped: Vec<f32> = x.iter().map(|v| -v).collect();
        assert_eq!(run(&mut with(&[(DRY, -128), (WET, 0)]), &x, &x).0, flipped);
        assert!(run(&mut with(&[(ORDER, 0)]), &x, &x).0.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn a_still_flanger_is_a_delay_and_the_stack_spreads_the_pitch() {
        let x = sine(1000.0, 0.5, 48000);
        let still = [(ORDER, 1), (DEPTH, 0), (DELAY, 128)];
        let (l, _) = run(&mut with(&still), &x, &x);
        // 20 ms and the frame every read is late by.
        assert!((l[20000] - x[20000 - 961]).abs() < 1e-3);
        // Moving, the tone's level at its own pitch falls.
        let moving = steady(&mut with(&[(ORDER, 9), (DEPTH, 700), (SPEED, 500)]), 1000.0, 0.5);
        assert!(moving < 0.4, "{moving}");
    }

    #[test]
    fn cross_adds_the_other_side() {
        let (x, quiet) = (sine(300.0, 0.5, 9600), vec![0.0; 9600]);
        assert!(run(&mut with(&[]), &x, &quiet).1.iter().all(|x| *x == 0.0));
        let (l, r) = run(&mut with(&[(CROSS, -128)]), &x, &quiet);
        assert!(l.iter().zip(&r).all(|(a, b)| (a + b).abs() < 1e-6) && level(&r, 300.0) > 0.05);
    }
}
