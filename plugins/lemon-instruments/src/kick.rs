// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Kick: a kick drum from one sine that falls in pitch.
//!
//! It plays the channels of FL's Fruit Kick. The six settings, their ranges and their order in the saved state are
//! public (PyFLP, DawVert); the pitch scale is DawVert's. The lengths of the falls and the drive's strength are
//! Lemon Studio's choice.

use os_ui::{Canvas, Rect};

use crate::def::{def, line, Def, Page, Unit};
use crate::instrument;
use crate::parts::sine;
use crate::state::{int, put_int};
use crate::voices::{Ctx, Note, Sound};

const MAX: usize = 0;
const MIN: usize = 1;
const SWEEP: usize = 2;
const DECAY: usize = 3;
const CLICK: usize = 4;
const DIST: usize = 5;

fn sweep_seconds(v: i32) -> f64 {
    0.01 + 0.8 * (f64::from(v) / 256.0).powi(2)
}

fn decay_seconds(v: i32) -> f64 {
    0.02 + 1.5 * (f64::from(v) / 256.0).powf(1.5)
}

const DEFS: [Def; 6] = [
    def("start", "Start frequency", "START", Unit::Cents(1), (-2400, 3600), 0),
    def("end", "End frequency", "END", Unit::Cents(1), (-1200, 1200), -600),
    def("sweep", "Sweep time", "SWEEP", Unit::Time(sweep_seconds), (0, 256), 64),
    def("decay", "Volume decay", "DECAY", Unit::Time(decay_seconds), (0, 256), 128),
    def("click", "Click", "CLICK", Unit::Percent(64), (0, 64), 32),
    def("drive", "Distortion", "DIST", Unit::Percent(128), (0, 128), 0),
];

const PAGE: Page = Page {
    name: "Lemon Kick",
    word: "KICK",
    about: "Lemon Studio's kick drum synthesizer",
    secs: &[line("PITCH", 1, 3), crate::def::sec("LEVEL", 1, 3)],
    picture: Some(picture),
    text: None,
};

fn picture(c: &mut Canvas, r: Rect, v: &[i32]) {
    let (sweep, decay) = (sweep_seconds(v[SWEEP]) as f32, decay_seconds(v[DECAY]) as f32);
    let gain = gain(v);
    // The first half second, the pitch lowered so its cycles can be seen.
    let mut phase = 0.25 * v[CLICK] as f32 / 64.0;
    let n = 400;
    let pts: Vec<f32> = (0..=n)
        .map(|i| {
            let t = i as f32 / n as f32 * 0.5;
            phase += pitch_hz(v, 60.0, t, sweep) * 0.5 / n as f32 * 0.6;
            (sine(phase) * gain).clamp(-1.0, 1.0) * (-4.0 * t / decay).exp()
        })
        .collect();
    lemon_small_fx::view::graph_line(c, r, crate::def::MAIN, |x| 0.5 + 0.48 * pts[(x * n as f32) as usize]);
}

fn gain(v: &[i32]) -> f32 {
    1.0 + v[DIST] as f32 / 128.0 * 9.0
}

/// The pitch `t` seconds in, for a note at `key`: from an octave and the start setting above it to three octaves
/// below and the end setting.
fn pitch_hz(v: &[i32], key: f32, t: f32, sweep: f32) -> f32 {
    let (from, to) = (v[MAX] as f32 / 100.0 + 12.0, v[MIN] as f32 / 100.0 - 36.0);
    crate::parts::key_hz(key + to + (from - to) * (-5.0 * t / sweep).exp())
}

pub struct Drum;

pub struct Hit {
    phase: f32,
    t: f32,
    gain: f32,
}

impl Sound for Drum {
    type Voice = Hit;
    type Bank = ();

    fn new(_rate: f32) -> Drum {
        Drum
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Hit {
        Hit { phase: 0.25 * c.v[CLICK] as f32 / 64.0, t: 0.0, gain: n.velocity }
    }

    /// The whole drum plays, however short the note.
    fn render(&mut self, h: &mut Hit, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let (sweep, decay, gain) = (sweep_seconds(c.v[SWEEP]) as f32, decay_seconds(c.v[DECAY]) as f32, gain(c.v));
        let hz = pitch_hz(c.v, n.pitch, h.t, sweep);
        for (a, b) in l.iter_mut().zip(r) {
            let x = (sine(h.phase) * gain).clamp(-1.0, 1.0) * (-4.0 * h.t / decay).exp() * h.gain * 0.8;
            h.phase = (h.phase + hz / c.rate).fract();
            h.t += 1.0 / c.rate;
            *a += x;
            *b += x;
        }
        h.t < decay * 2.3
    }
}

instrument!(Kick, Drum, PAGE, DEFS, "lemon-kick", b"LemonStudioKickD", [Synthesizer, Drum], &["Fruit Kick", "Fruity Kick"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        for (k, v) in v.iter_mut().enumerate() {
            *v = int(own, 4 + 4 * k).unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        vec![0; 32]
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        put_int(own, 4 + 4 * k, v);
    }
);
