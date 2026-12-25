// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Squeeze: a bit reducer, a puncher and a low-pass filter. The sound is `os_engine::effects::squeeze`.

use nih_plug::prelude::*;
use os_dsp::level::curve;
use os_engine::effects::squeeze::{self as dsp, Squeeze, FULL};
use os_ui::{Canvas, Rect};

use crate::params::{db_text, leading_number, nearest_rising, parse_db};
use crate::planar::{drawn_to, kind, knob, name_of, named, own, parse_hz, parse_percent, percent, setting};
use crate::{view, Card, Control, Display, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Squeeze";
const RELATION: [&str; 4] = ["Free", "Equal", "Double", "Half"];
const ORDER: [&str; 2] = ["Before", "After"];

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        setting("squarize", "Squarize", R[0], D[0]),
        setting("preserve", "Puncher preserve", R[1], D[1]),
        setting("impact", "Puncher impact", R[2], D[2]),
        setting("relation", "Impact relation", R[3], D[3]),
        setting("amount", "Puncher amount", R[4], D[4]),
        setting("freq", "Filter frequency", R[5], D[5]),
        setting("resonance", "Filter resonance", R[6], D[6]),
        setting("order", "Filter place", R[7], D[7]),
        setting("mix", "Mix", R[8], D[8]),
        drawn_to("gain", "Gain", R[9], D[9], 256),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "SQUEEZE",
    about: "Lemon Studio's bit reducer and puncher",
    settings: &SETTINGS,
    version: Some(1),
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (506, 256),
    cards: &[
        Card { x0: 8.0, x1: 170.0, y0: 28.0, y1: 106.0, heading: "SQUARIZE" },
        Card { x0: 178.0, x1: 498.0, y0: 28.0, y1: 106.0, heading: "PUNCHER" },
        Card { x0: 8.0, x1: 330.0, y0: 130.0, y1: 208.0, heading: "LOW-PASS" },
        Card { x0: 338.0, x1: 498.0, y0: 130.0, y1: 208.0, heading: "OUTPUT" },
    ],
    controls: &[
        knob("squarize", 136.0, 58.0, "AMOUNT"),
        knob("preserve", 212.0, 58.0, "PRESERVE"),
        knob("impact", 280.0, 58.0, "IMPACT"),
        Control::Choice { id: "relation", x: 330.0, top: 36.0, names: &RELATION },
        knob("amount", 456.0, 58.0, "AMOUNT"),
        knob("freq", 48.0, 160.0, "FREQ"),
        knob("resonance", 118.0, 160.0, "RES"),
        Control::Choice { id: "order", x: 180.0, top: 152.0, names: &ORDER },
        knob("mix", 382.0, 160.0, "MIX"),
        knob("gain", 454.0, 160.0, "GAIN"),
    ],
    display: Some(Display { r: Rect::new(14.0, 34.0, 94.0, 66.0), draw: picture }),
    mark: Mark { x: 498.0, y: 229.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 218.0, 490.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn volume(v: i32) -> f32 {
    curve(v as f32 / 256.0)
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::SQUARIZE => dsp::bits(v).map_or("Off".into(), |b| format!("{b:.2} bits")),
        dsp::PRESERVE | dsp::IMPACT => format!("{:.3} ms", dsp::seconds(v) * 1000.0),
        dsp::RELATION => name_of(&RELATION, v),
        // Finer than the usual texts, so that each of the fine steps has its own.
        dsp::FREQ => dsp::cutoff_hz(v).map_or("Off".into(), |hz| if hz < 1000.0 { format!("{hz:.1} Hz") } else { format!("{:.3} kHz", hz / 1000.0) }),
        dsp::POST => name_of(&ORDER, v),
        dsp::GAIN => db_text(volume(v)),
        _ => percent(v, FULL),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    let off = s.trim().eq_ignore_ascii_case("off");
    match k {
        dsp::SQUARIZE if off => Some(0),
        // Falls as the value rises.
        dsp::SQUARIZE => Some(-nearest_rising((-range.1, 0), leading_number(s)?, |v| dsp::bits(-v).map_or(16.0, f64::from))),
        dsp::PRESERVE | dsp::IMPACT => Some(nearest_rising(range, leading_number(s)? / 1000.0, dsp::seconds)),
        dsp::RELATION => named(&RELATION, s),
        dsp::FREQ if off => Some(range.1),
        dsp::FREQ => Some(nearest_rising(range, parse_hz(s)?, |v| dsp::cutoff_hz(v).map_or(20000.0, f64::from))),
        dsp::POST => named(&ORDER, s),
        dsp::GAIN => parse_db(range, s, volume),
        _ => parse_percent(range, FULL, s),
    }
}

fn picture(c: &mut Canvas, r: Rect, v: &[i32]) {
    let steps = dsp::steps(v[dsp::SQUARIZE]);
    view::transfer(c, r, 1.0, 1.1, |x| dsp::square(x, steps));
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Squeeze::new(rate, v))
}

kind!(LemonSqueeze, SqueezeKind, "lemon-squeeze", b"LemonStudioSquez", [Distortion], Distortion);
