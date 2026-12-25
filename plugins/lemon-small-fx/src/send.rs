// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Send: takes the sound at its place in a track's effects to another mixer track. The sound is
//! `os_engine::effects::send`; the second output is what is sent.

use nih_plug::prelude::*;
use os_dsp::level::curve;
use os_engine::effects::send::{self as dsp, Send};
use os_ui::Rect;

use crate::balance::{parse_side, side_text};
use crate::params::{db_text, leading_number, parse_db};
use crate::planar::{drawn_to, fit, kind, knob, middle, own, parse_percent, percent, setting};
use crate::{Card, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Send";

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        drawn_to("pan", "Pan", R[0], D[0], 0),
        setting("dry", "Dry", R[1], D[1]),
        drawn_to("volume", "Volume", R[2], D[2], 256),
        setting("target", "Send to", R[3], D[3]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "SEND",
    about: "Sends a track's sound from between its effects",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (336, 148),
    cards: &[
        Card { x0: 8.0, x1: 256.0, y0: 28.0, y1: 106.0, heading: "SEND" },
        Card { x0: 264.0, x1: 328.0, y0: 28.0, y1: 106.0, heading: "DRY" },
    ],
    controls: &[
        knob("target", 60.0, 58.0, ""),
        middle("pan", 140.0, 58.0, "PAN"),
        knob("volume", 210.0, 58.0, "VOL"),
        knob("dry", 296.0, 58.0, "DRY"),
    ],
    display: None,
    mark: Mark { x: 328.0, y: 127.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 116.0, 320.0, 22.0)),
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
        dsp::PAN => side_text(v),
        dsp::DRY => percent(v, 256),
        dsp::VOLUME => db_text(volume(v)),
        _ if v <= 0 => "Master".into(),
        _ => format!("Track {v}"),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::PAN => parse_side(range, s),
        dsp::DRY => parse_percent(range, 256, s),
        dsp::VOLUME => parse_db(range, s, volume),
        _ if s.trim().to_ascii_lowercase().starts_with('m') => Some(-1),
        _ => Some(fit(range, leading_number(s.trim().trim_start_matches(|c: char| !c.is_ascii_digit()))?)),
    }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Send::new(rate, v))
}

kind!(LemonSend, SendKind, "lemon-send", b"LemonStudioSendd", [Utility, Mixing], Tools,
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            aux_output_ports: &[new_nonzero_u32(2)],
            names: PortNames { aux_outputs: &["Send"], ..PortNames::const_default() },
            ..crate::STEREO_LAYOUT
        },
        crate::STEREO_LAYOUT,
    ];
);
