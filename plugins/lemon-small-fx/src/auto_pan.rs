// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Auto Pan: pan and volume with an LFO on either. The sound is `os_engine::effects::panomatic`.

use nih_plug::prelude::*;
use os_dsp::level::curve;
use os_engine::effects::panomatic::{self as dsp, AutoPan, CENTRE};
use os_ui::Rect;

use crate::balance::{parse_side, side_text};
use crate::params::{db_text, leading_number, nearest_rising, parse_db};
use crate::planar::{drawn_to, kind, knob, middle, name_of, named, own, parse_percent, percent, setting};
use crate::{Card, Control, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Auto Pan";

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        drawn_to("pan", "Pan", R[0], D[0], CENTRE),
        drawn_to("volume", "Volume", R[1], D[1], 256),
        setting("shape", "LFO shape", R[2], D[2]),
        setting("target", "LFO target", R[3], D[3]),
        setting("amount", "LFO amount", R[4], D[4]),
        setting("speed", "LFO speed", R[5], D[5]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "AUTO PAN",
    about: "Lemon Studio's panner and tremolo",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (456, 148),
    cards: &[
        Card { x0: 8.0, x1: 136.0, y0: 28.0, y1: 106.0, heading: "LEVEL" },
        Card { x0: 144.0, x1: 448.0, y0: 28.0, y1: 106.0, heading: "LFO" },
    ],
    controls: &[
        middle("pan", 40.0, 58.0, "PAN"),
        knob("volume", 104.0, 58.0, "VOL"),
        Control::Choice { id: "shape", x: 156.0, top: 43.0, names: &dsp::SHAPES },
        Control::Choice { id: "target", x: 240.0, top: 43.0, names: &dsp::TARGETS },
        knob("amount", 348.0, 58.0, "AMOUNT"),
        knob("speed", 414.0, 58.0, "SPEED"),
    ],
    display: None,
    mark: Mark { x: 448.0, y: 127.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 116.0, 440.0, 22.0)),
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
        dsp::PAN => side_text(v - CENTRE),
        dsp::VOLUME => db_text(volume(v)),
        dsp::SHAPE => name_of(&dsp::SHAPES, v),
        dsp::TARGET => name_of(&dsp::TARGETS, v),
        dsp::AMOUNT => percent(v, 128),
        _ => format!("{:.2} s", dsp::period(v)),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::PAN => Some(parse_side((-CENTRE, CENTRE), s)? + CENTRE),
        dsp::VOLUME => parse_db(range, s, volume),
        dsp::SHAPE => named(&dsp::SHAPES, s),
        dsp::TARGET => named(&dsp::TARGETS, s),
        dsp::AMOUNT => parse_percent(range, 128, s),
        _ => Some(nearest_rising(range, leading_number(s)?, dsp::period)),
    }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, AutoPan::new(rate, v))
}

kind!(LemonAutoPan, AutoPanKind, "lemon-auto-pan", b"LemonStudioAtPan", [Tremolo, Utility], Spatial);
