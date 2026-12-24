// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Bass: a plucked electric bass, one note at a time, with a three-band tone control.
//!
//! It plays the channels of FL's BooBass. Its three settings and their place in the saved state are public (PyFLP);
//! the manual says it is monophonic. The string is Lemon Studio's own: partials of a string plucked and picked up near
//! the bridge, the high ones dying first.

use crate::def::{def, line, Def, Page, Unit};
use crate::instrument;
use crate::parts::{smooth, Noise, Pole};
use crate::state::{int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound};

const DEFS: [Def; 3] = [
    def("bass", "Bass", "BASS", Unit::Percent(65535), (0, 65535), 32767),
    def("mid", "Mid", "MID", Unit::Percent(65535), (0, 65535), 32767),
    def("treble", "Treble", "TREBLE", Unit::Percent(65535), (0, 65535), 32767),
];

const PAGE: Page = Page {
    name: "Lemon Bass",
    word: "BASS",
    about: "Lemon Studio's plucked electric bass",
    secs: &[line("TONE", 1, 3)],
    picture: Some(|c, r, v| {
        let g: [f32; 3] = std::array::from_fn(|k| v[k] as f32 / 65535.0);
        lemon_small_fx::view::graph_grid(c, r, &[], &[0.5]);
        lemon_small_fx::view::graph_line(c, r, crate::def::MAIN, |x| {
            // The bands cross at a third and two thirds of the way.
            let low = 1.0 / (1.0 + (x / 0.33).powi(8));
            let high = 1.0 / (1.0 + (0.66 / x.max(1e-3)).powi(8));
            g[0] * low + g[2] * high + g[1] * (1.0 - low - high).max(0.0)
        });
    }),
    text: None,
};

const PARTIALS: usize = 28;

pub struct Pluck {
    noise: Noise,
}

pub struct String {
    phase: [f32; PARTIALS],
    level: [f32; PARTIALS],
    velocity: f32,
    t: f32,
    gate: f32,
    low: Pole,
    high: Pole,
    thump: Pole,
}

impl String {
    fn strike(&mut self, velocity: f32) {
        self.velocity = velocity;
        self.t = 0.0;
        self.gate = 1.0;
        for (k, level) in self.level.iter_mut().enumerate() {
            let n = (k + 1) as f32;
            // Plucked at a fifth of the string, picked up at an eighth, softer notes duller.
            let pluck = (std::f32::consts::PI * n * 0.21).sin().abs() * (std::f32::consts::PI * n * 0.13).sin().abs();
            *level = pluck / n.powf(1.0 + 0.6 * (1.0 - velocity)) * 2.6;
        }
    }
}

impl Sound for Pluck {
    type Voice = String;
    type Bank = ();

    fn new(_rate: f32) -> Pluck {
        Pluck { noise: Noise::new(7) }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Mono
    }

    fn start(&mut self, n: &Note, _c: &Ctx) -> String {
        let mut s = String {
            phase: [0.0; PARTIALS],
            level: [0.0; PARTIALS],
            velocity: 0.0,
            t: 0.0,
            gate: 1.0,
            low: Pole::default(),
            high: Pole::default(),
            thump: Pole::default(),
        };
        s.strike(n.velocity);
        s
    }

    fn follow(&mut self, s: &mut String, n: &Note, _c: &Ctx, legato: bool) {
        if !legato {
            s.strike(n.velocity);
        }
    }

    fn render(&mut self, s: &mut String, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let hz = n.hz();
        let dt = l.len() as f32 / c.rate;
        let g: [f32; 3] = std::array::from_fn(|k| c.v[k] as f32 / 32767.5);
        let (cl, ch) = (smooth(180.0, c.rate), smooth(1400.0, c.rate));
        let thump = smooth(900.0, c.rate);
        let mut out = [0.0f32; crate::voices::STEP];
        for k in 0..PARTIALS {
            let m = (k + 1) as f32;
            // A stiff string's partials run a little sharp.
            let f = hz * m * (1.0 + 0.00012 * m * m).sqrt();
            let step = f / c.rate;
            if step < 0.45 {
                let a = s.level[k];
                for (i, o) in out[..l.len()].iter_mut().enumerate() {
                    *o += a * crate::parts::sine(s.phase[k] + step * i as f32);
                }
            }
            s.phase[k] = (s.phase[k] + step * l.len() as f32).fract();
            // The fundamental rings for seconds, the top for a moment.
            s.level[k] *= (-dt * (0.45 + 0.16 * m + 0.0022 * f)).exp();
        }
        for (i, (a, b)) in l.iter_mut().zip(r).enumerate() {
            // The finger on the string.
            let touch = self.noise.next() * (-s.t * 140.0).exp() * 0.25;
            let x = (out[i] + s.thump.step(touch, thump)) * (0.35 + 0.65 * s.velocity);
            let attack = (s.t * 700.0).min(1.0);
            let low = s.low.step(x, cl);
            let mid = s.high.step(x, ch);
            let y = (low * g[0] + (mid - low) * g[1] + (x - mid) * g[2]) * attack * s.gate * 0.34;
            if !n.on {
                s.gate *= 1.0 - 1.0 / (0.03 * c.rate);
            }
            s.t += 1.0 / c.rate;
            *a += y;
            *b += y;
        }
        s.gate > 1e-3 && s.level[0] > 1e-4
    }
}

instrument!(Bass, Pluck, PAGE, DEFS, "lemon-bass", b"LemonStudioBassI", [Synthesizer], &["BooBass"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        let at = first(own);
        for (k, v) in v.iter_mut().enumerate() {
            *v = int(own, at + 4 * k).unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; 16]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        let at = first(own);
        put_int(own, at + 4 * k, v);
    }
);

/// The version comes first, but not in the shorter states of earlier ones.
fn first(own: &[u8]) -> usize {
    if own.len() == 12 { 0 } else { 4 }
}
