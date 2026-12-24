// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Pluck: a plucked string and nothing else.
//!
//! It plays the channels of FL's Plucked!, a string of the Karplus-Strong kind with a decay, a color and three switches.
//! Their ranges and order in the saved state are public (PyFLP, DawVert). As the manual says, the color counts when the
//! note starts and the pitch does not bend. The decay's length in seconds is Lemon Studio's choice.

use crate::deep::strings::{tight, Wire};
use crate::def::{def, line, sec, switch, Def, Page, Unit};
use crate::instrument;
use crate::parts::{key_hz, smooth, Noise, Pole};
use crate::state::{int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound};

const DECAY: usize = 0;
const COLOR: usize = 1;
const NORMAL: usize = 2;
const GATE: usize = 3;
const WIDEN: usize = 4;

const DEFS: [Def; 5] = [
    def("decay", "Decay", "DECAY", Unit::Percent(256), (0, 256), 128),
    def("color", "Color", "COLOR", Unit::Percent(128), (0, 128), 64),
    switch("normalize", "Normalize decay", "NORMALIZE", false),
    switch("gate", "Gate", "GATE", false),
    switch("widen", "Widen", "WIDEN", false),
];

const PAGE: Page = Page {
    name: "Lemon Pluck",
    word: "PLUCK",
    about: "Lemon Studio's plucked string",
    secs: &[line("STRING", 1, 2), sec("OPTIONS", 1, 3)],
    picture: None,
    text: None,
};

/// One more than play, so a stolen string can be cleared before it is taken.
const PAIRS: usize = 25;

pub struct Strings {
    pairs: Vec<([Wire; 2], u64)>,
    noise: Noise,
}

pub struct Voice {
    pair: usize,
    pitch: f32,
    color: f32,
    /// Samples of the pluck left.
    pluck: u32,
    hands: [Pole; 2],
    gate: f32,
    quiet: u32,
}

/// 0.12 to 40 s.
fn seconds(v: i32) -> f32 {
    0.12 * 333f32.powf(v as f32 / 256.0)
}

impl Sound for Strings {
    type Voice = Voice;
    type Bank = ();

    fn new(_rate: f32) -> Strings {
        Strings { pairs: (0..PAIRS).map(|_| ([Wire::new(), Wire::new()], 0)).collect(), noise: Noise::new(23) }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(PAIRS - 1)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let pair = (0..PAIRS).min_by_key(|&k| self.pairs[k].1).unwrap_or(0);
        self.pairs[pair].0.iter_mut().for_each(Wire::still);
        self.pairs[pair].1 = c.time + 1;
        Voice {
            pair,
            pitch: n.pitch,
            color: c.v[COLOR] as f32 / 128.0,
            pluck: (c.rate / key_hz(n.pitch).max(16.0)) as u32,
            hands: Default::default(),
            gate: 1.0,
            quiet: 0,
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let hz = key_hz(v.pitch);
        let mut time = seconds(c.v[DECAY]);
        if !c.on(NORMAL) {
            // An octave up rings about two thirds as long.
            time *= 2f32.powf(-0.6 * (v.pitch - 60.0) / 12.0);
        }
        let wide = c.on(WIDEN);
        // Short strings lose less to their ends, or high notes would hardly ring.
        let damp = (0.62 - 0.35 * v.color) * 2f32.powf((48.0 - v.pitch) / 18.0).min(1.0);
        let set = |cents: f32| tight(hz * 2f32.powf(cents / 1200.0), time, false, damp, 0.0, 0.0, 0.0, 0.0, c.rate);
        let sets = if wide { [set(-2.5), set(2.5)] } else { [set(0.0); 2] };
        let hand = smooth((hz * 1.5 + 14000.0 * v.color * v.color).min(c.rate * 0.45), c.rate);
        // As loud whatever the color takes away.
        let push = n.velocity * 0.55 / hand.sqrt();
        let (wires, seen) = &mut self.pairs[v.pair];
        *seen = c.time + 1;
        let shut = if c.on(GATE) && !n.on { smooth(150.0, c.rate) } else { 0.0 };
        let mut loud = 0.0f32;
        for (a, b) in l.iter_mut().zip(r) {
            let mut x = [0.0; 2];
            if v.pluck > 0 {
                v.pluck -= 1;
                x = [self.noise.next() * push, self.noise.next() * push];
            }
            let y = wires[0].step(v.hands[0].step(x[0], hand), &sets[0]);
            let z = if wide { wires[1].step(v.hands[1].step(x[1], hand), &sets[1]) } else { y };
            v.gate -= v.gate * shut;
            let (y, z) = (y * v.gate, z * v.gate);
            loud = loud.max(y.abs()).max(z.abs());
            *a += y;
            *b += z;
        }
        v.quiet = if loud < 3e-5 { v.quiet + l.len() as u32 } else { 0 };
        (v.quiet as f32) < 0.05 * c.rate
    }

    fn reset(&mut self) {
        self.pairs.iter_mut().for_each(|p| p.1 = 0);
    }
}

instrument!(Pluck, Strings, PAGE, self::DEFS, "lemon-pluck", b"LemonStudioPluck", [Synthesizer], &["Plucked!"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        for (k, v) in v.iter_mut().enumerate() {
            *v = int(own, 4 * k).map_or(*v, |x| if k >= NORMAL { i32::from(x != 0) } else { x });
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; 20]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        put_int(own, 4 * k, v);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        check::every_setting_counts::<Pluck>(&[], &[], 0.5);
    }

    #[test]
    fn a_gate_stops_the_string_and_normalize_evens_the_decay() {
        let left = |set: &[(&str, i32)], key: u8, end: f32| {
            let h = check::play::<Pluck>(set, "", &[(key, 0.8, 0.0, end)], 1.5, 0.0);
            h.rms(1.0, 1.5) / h.rms(0.0, 0.2)
        };
        assert!(left(&[], 48, 0.3) > 0.01 && left(&[("gate", 1)], 48, 0.3) < 1e-3);
        assert!(left(&[("normalize", 1)], 84, 1.5) > 1.5 * left(&[], 84, 1.5));
    }
}
