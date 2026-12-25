// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Sweetener: four settings of the maximizer and one knob. The sound is `os_engine::effects::soundgoodizer`.

use nih_plug::prelude::*;
use os_engine::effects::soundgoodizer::{self as dsp, Sweetener};
use os_ui::Rect;

use crate::planar::{kind, name_of, named, own, parse_percent, percent, setting};
use crate::{Card, Control, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Sweetener";

const SETTINGS: [Setting; dsp::PARAMS] = [
    setting("mode", "Setting", dsp::RANGES[0], dsp::DEFAULTS[0]),
    setting("amount", "Amount", dsp::RANGES[1], dsp::DEFAULTS[1]),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "SWEETENER",
    about: "Lemon Studio's one-knob enhancer",
    settings: &SETTINGS,
    version: Some(dsp::VERSION),
    any_version: true,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (340, 168),
    cards: &[
        Card { x0: 8.0, x1: 92.0, y0: 28.0, y1: 126.0, heading: "SETTING" },
        Card { x0: 100.0, x1: 332.0, y0: 28.0, y1: 126.0, heading: "AMOUNT" },
    ],
    controls: &[
        Control::Choice { id: "mode", x: 32.0, top: 45.0, names: &dsp::MODES },
        Control::Knob { id: "amount", cx: 216.0, cy: 68.0, r: 30.0, caption: "", bipolar: false },
    ],
    display: None,
    mark: Mark { x: 332.0, y: 147.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 136.0, 324.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

/// A state of the version before its version field: the same without it.
pub fn whole(fl: &[u8]) -> Vec<u8> {
    if fl.len() == 4 * dsp::PARAMS { [&dsp::VERSION.to_le_bytes(), fl].concat() } else { fl.to_vec() }
}

fn text(k: usize, v: i32) -> String {
    if k == dsp::MODE { name_of(&dsp::MODES, v) } else { percent(v, 1000) }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    if k == dsp::MODE { named(&dsp::MODES, s) } else { parse_percent(SETTINGS[k].range, 1000, s) }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Sweetener::new(rate, v))
}

kind!(LemonSweetener, SweetenerKind, "lemon-sweetener", b"LemonStudioSweet", [Mastering], Dynamics);
