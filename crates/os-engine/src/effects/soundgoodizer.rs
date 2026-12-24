// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's one-knob enhancer (Lemon Sweetener), configured from a Soundgoodizer saved state.
//!
//! As the public manual describes it: four fixed settings of the maximizer ([`super::maximus`]) and a knob that is its
//! mix of the three bands. What the four settings are is not published, so these are Lemon Studio's own; they aim at
//! what the letters are known for and will not sound the same as the originals.

use super::maximus::state::{self as st, Map, MapPoint, State};
use super::maximus::Maximus;
use super::planar::{at, Planar};

pub const PARAMS: usize = 2;
pub const MODE: usize = 0;
pub const AMOUNT: usize = 1;
pub const RANGES: [(i32, i32); PARAMS] = [(0, 3), (0, 1000)];
pub const DEFAULTS: [i32; PARAMS] = [0, 600];
pub const VERSION: i32 = 3;
pub const MODES: [&str; 4] = ["A", "B", "C", "D"];

/// A band: the input and output gain in dB, and the level above which it compresses (dB) with the ratio.
struct Band {
    pre: f64,
    post: f64,
    from: f64,
    ratio: f64,
}

const fn band(pre: f64, post: f64, from: f64, ratio: f64) -> Band {
    Band { pre, post, from, ratio }
}

/// Low, middle and high of each setting: A lifts everything, B leans on the lows and highs, C brings the middle
/// forward, D is the hardest and heaviest.
const PRESETS: [[Band; 3]; 4] = [
    [band(6.0, 0.0, -18.0, 3.0), band(6.0, -1.0, -20.0, 3.0), band(7.0, 0.0, -24.0, 3.0)],
    [band(8.0, 0.5, -16.0, 4.0), band(4.0, -2.0, -18.0, 2.5), band(9.0, 0.5, -24.0, 4.0)],
    [band(4.0, -1.0, -18.0, 3.0), band(8.0, 0.5, -20.0, 4.0), band(6.0, -1.0, -24.0, 3.0)],
    [band(10.0, 1.0, -14.0, 6.0), band(8.0, -0.5, -18.0, 5.0), band(10.0, 0.0, -24.0, 5.0)],
];

fn knob(db: f64) -> i32 {
    // The inverse of the maximizer's gain knob, (7^x - 1) / 6.
    ((1.0 + 6.0 * 10f64.powf(db / 20.0)).ln() / 7f64.ln() * 1000.0).round() as i32
}

/// A level in dB on a map's scale.
fn place(db: f64) -> f64 {
    (1.0 + 2.0 * 10f64.powf(db / 20.0)).ln() / 3f64.ln() / 2.0
}

fn map(b: &Band) -> Map {
    let mut m = Map::default_map();
    let out = |db: f64| b.from + (db - b.from) / b.ratio;
    let mut at = 0.0;
    let mut points = vec![MapPoint::new(0.0, 0.0)];
    for db in [b.from, b.from * 0.6, b.from * 0.3, 0.0, 6.0] {
        let x = place(db);
        points.push(MapPoint::new(x - at, place(out(db))));
        at = x;
    }
    points.push(MapPoint::new(1.0 - at, place(out(6.0))));
    m.points = points;
    m
}

/// The maximizer's state for the settings.
pub fn state(v: &[i32]) -> State {
    let mut s = State::new_default();
    // 0 dB stays 0 dB, so that the knob at 0 leaves the level alone.
    if let Some(ext) = &mut s.ext {
        ext[8] |= st::FLAG_FULL_CEILING;
    }
    for (b, p) in PRESETS[at(v, MODE, RANGES[MODE]) as usize].iter().enumerate() {
        s.params[st::band(b, st::B_PRE)] = knob(p.pre);
        s.params[st::band(b, st::B_POST)] = knob(p.post);
        s.maps[2 * b] = map(p);
    }
    s.params[st::P_LMH_MIX] = at(v, AMOUNT, RANGES[AMOUNT]);
    s
}

pub struct Sweetener {
    v: [i32; PARAMS],
    rate: u32,
    max: Maximus,
}

impl Sweetener {
    pub fn new(rate: u32, v: &[i32]) -> Sweetener {
        Sweetener { v: std::array::from_fn(|k| v[k]), rate, max: Maximus::with_state(state(v), rate) }
    }
}

impl Planar for Sweetener {
    fn set(&mut self, v: &[i32]) {
        if v[MODE] != self.v[MODE] {
            self.max.edit(state(v));
        } else if v[AMOUNT] != self.v[AMOUNT] {
            self.max.set_param(st::P_LMH_MIX, at(v, AMOUNT, RANGES[AMOUNT]));
        }
        self.v.copy_from_slice(&v[..PARAMS]);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        if rate != self.rate {
            *self = Sweetener::new(rate, &self.v);
        }
        self.max.reset();
    }
    fn reset(&mut self) {
        self.max.reset();
    }
    fn latency(&self) -> usize {
        self.max.delay()
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.max.process_planar(left, right);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn the_knob_goes_from_untouched_to_louder_and_nothing_clips() {
        for mode in 0..4 {
            let at = |amount, amp| db(steady(&mut Sweetener::new(RATE, &[mode, amount]), 1000.0, amp));
            assert!((at(0, 0.05) + 26.02).abs() < 0.2, "{mode}: {}", at(0, 0.05));
            assert!(at(1000, 0.05) > at(500, 0.05) && at(500, 0.05) > at(0, 0.05) + 0.5, "{mode}");
            let x = sine(100.0, 1.0, 24000);
            let (l, _) = run(&mut Sweetener::new(RATE, &[mode, 1000]), &x, &x);
            assert!(l.iter().all(|v| v.abs() < 1.05), "{mode}");
        }
    }

    #[test]
    fn a_turned_knob_reaches_the_maximizer() {
        let mut s = Sweetener::new(RATE, &[0, 0]);
        let dry = steady(&mut s, 1000.0, 0.05);
        s.set(&[0, 1000]);
        let wet = steady(&mut s, 1000.0, 0.05);
        s.set(&[2, 1000]);
        assert!(wet > 1.2 * dry && steady(&mut s, 1000.0, 0.05) > wet);
    }
}
