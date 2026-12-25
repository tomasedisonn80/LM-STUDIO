// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Overdrive: a soft overdrive between a band-pass and a low-pass filter. The sound is
//! `os_engine::effects::blood_overdrive`.

use nih_plug::prelude::*;
use os_engine::effects::blood_overdrive::{self as dsp, Overdrive, FULL};
use os_ui::{Canvas, Rect};

use crate::params::{db_text_fine, leading_number, nearest_rising, parse_db_rising};
use crate::planar::{fit, hz_text, kind, knob, name_of, named, own, parse_hz, parse_percent, percent, setting};
use crate::{view, Card, Control, Display, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Overdrive";
const POWER: [&str; 2] = ["x1", "x100"];

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        setting("pre_band", "Pre band", R[0], D[0]),
        setting("color", "Color", R[1], D[1]),
        setting("pre_amp", "Pre amp", R[2], D[2]),
        setting("x100", "Pre amp power", R[3], D[3]),
        setting("post_filter", "Post filter", R[4], D[4]),
        setting("post_gain", "Post gain", R[5], D[5]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "OVERDRIVE",
    about: "Lemon Studio's soft overdrive",
    settings: &SETTINGS,
    version: Some(3),
    any_version: true,
    fields: &[],
    // Two ints FL's state ends with, 0 in every preset seen.
    tail: &[0; 8],
    blank: None,
    older: None,
    locate: None,
    size: (530, 148),
    cards: &[
        Card { x0: 8.0, x1: 114.0, y0: 28.0, y1: 106.0, heading: "SHAPE" },
        Card { x0: 122.0, x1: 250.0, y0: 28.0, y1: 106.0, heading: "BAND-PASS" },
        Card { x0: 258.0, x1: 386.0, y0: 28.0, y1: 106.0, heading: "DRIVE" },
        Card { x0: 394.0, x1: 522.0, y0: 28.0, y1: 106.0, heading: "POST" },
    ],
    controls: &[
        knob("pre_band", 154.0, 58.0, "PRE BAND"),
        knob("color", 218.0, 58.0, "COLOR"),
        knob("pre_amp", 294.0, 58.0, "PRE AMP"),
        Control::Choice { id: "x100", x: 332.0, top: 50.0, names: &POWER },
        knob("post_filter", 426.0, 58.0, "FILTER"),
        knob("post_gain", 490.0, 58.0, "GAIN"),
    ],
    display: Some(Display { r: Rect::new(14.0, 34.0, 94.0, 66.0), draw: picture }),
    mark: Mark { x: 522.0, y: 127.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 116.0, 514.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn post(v: i32) -> f32 {
    v as f32 / FULL as f32
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::COLOR => hz_text(f64::from(dsp::color_hz(v))),
        dsp::X100 => name_of(&POWER, v),
        dsp::POST_FILTER => dsp::post_filter_hz(v).map_or("Off".into(), |hz| hz_text(f64::from(hz))),
        dsp::POST_GAIN => db_text_fine(post(v)),
        _ => percent(v, FULL),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::COLOR => Some(nearest_rising(range, parse_hz(s)?, |v| f64::from(dsp::color_hz(v)))),
        dsp::X100 => named(&POWER, s).or_else(|| Some(fit(range, leading_number(s)?))),
        dsp::POST_FILTER if s.trim().eq_ignore_ascii_case("off") => Some(0),
        // Falls as the value rises.
        dsp::POST_FILTER => {
            let hz = parse_hz(s)?;
            Some(-nearest_rising((-range.1, -1), hz, |v| dsp::post_filter_hz(-v).map_or(0.0, f64::from)))
        }
        dsp::POST_GAIN => parse_db_rising(range, s, post),
        _ => parse_percent(range, FULL, s),
    }
}

fn picture(c: &mut Canvas, r: Rect, v: &[i32]) {
    let (drive, gain) = (dsp::drive(v[dsp::PRE_AMP], v[dsp::X100]), post(v[dsp::POST_GAIN]));
    view::transfer(c, r, 1.0, 1.1, |x| dsp::shape(x * drive) * gain);
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Overdrive::new(rate, v))
}

kind!(LemonOverdrive, OverdriveKind, "lemon-overdrive", b"LemonStudioOvrdr", [Distortion], Distortion);
