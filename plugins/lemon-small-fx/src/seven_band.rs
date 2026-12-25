// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Seven-Band EQ: seven filters of eight kinds, one section each. The sound is
//! `os_engine::effects::parametric_eq1`.

use nih_plug::prelude::*;
use os_engine::effects::eq::{self, design};
use os_engine::effects::parametric_eq1::{self as dsp, SevenBand};
use os_ui::{Canvas, Rect};

use crate::params::{leading_number, nearest_rising};
use crate::planar::{drawn_to, fit, hz_text, kind, knob, middle, name_of, named, own, parse_hz, parse_percent, percent, setting};
use crate::{view, Card, Control, Display, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Seven-Band EQ";

const SETTINGS: [Setting; dsp::PARAMS] = [
    drawn_to("level1", "Band 1 level", dsp::range(0), dsp::DEFAULTS[0], 0),
    drawn_to("level2", "Band 2 level", dsp::range(1), dsp::DEFAULTS[1], 0),
    drawn_to("level3", "Band 3 level", dsp::range(2), dsp::DEFAULTS[2], 0),
    drawn_to("level4", "Band 4 level", dsp::range(3), dsp::DEFAULTS[3], 0),
    drawn_to("level5", "Band 5 level", dsp::range(4), dsp::DEFAULTS[4], 0),
    drawn_to("level6", "Band 6 level", dsp::range(5), dsp::DEFAULTS[5], 0),
    drawn_to("level7", "Band 7 level", dsp::range(6), dsp::DEFAULTS[6], 0),
    setting("freq1", "Band 1 frequency", dsp::range(7), dsp::DEFAULTS[7]),
    setting("freq2", "Band 2 frequency", dsp::range(8), dsp::DEFAULTS[8]),
    setting("freq3", "Band 3 frequency", dsp::range(9), dsp::DEFAULTS[9]),
    setting("freq4", "Band 4 frequency", dsp::range(10), dsp::DEFAULTS[10]),
    setting("freq5", "Band 5 frequency", dsp::range(11), dsp::DEFAULTS[11]),
    setting("freq6", "Band 6 frequency", dsp::range(12), dsp::DEFAULTS[12]),
    setting("freq7", "Band 7 frequency", dsp::range(13), dsp::DEFAULTS[13]),
    setting("width1", "Band 1 width", dsp::range(14), dsp::DEFAULTS[14]),
    setting("width2", "Band 2 width", dsp::range(15), dsp::DEFAULTS[15]),
    setting("width3", "Band 3 width", dsp::range(16), dsp::DEFAULTS[16]),
    setting("width4", "Band 4 width", dsp::range(17), dsp::DEFAULTS[17]),
    setting("width5", "Band 5 width", dsp::range(18), dsp::DEFAULTS[18]),
    setting("width6", "Band 6 width", dsp::range(19), dsp::DEFAULTS[19]),
    setting("width7", "Band 7 width", dsp::range(20), dsp::DEFAULTS[20]),
    setting("type1", "Band 1 type", dsp::range(21), dsp::DEFAULTS[21]),
    setting("type2", "Band 2 type", dsp::range(22), dsp::DEFAULTS[22]),
    setting("type3", "Band 3 type", dsp::range(23), dsp::DEFAULTS[23]),
    setting("type4", "Band 4 type", dsp::range(24), dsp::DEFAULTS[24]),
    setting("type5", "Band 5 type", dsp::range(25), dsp::DEFAULTS[25]),
    setting("type6", "Band 6 type", dsp::range(26), dsp::DEFAULTS[26]),
    setting("type7", "Band 7 type", dsp::range(27), dsp::DEFAULTS[27]),
    drawn_to("main", "Main level", dsp::range(dsp::MAIN), 0, 0),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "SEVEN-BAND EQ",
    about: "Lemon Studio's light seven-band equalizer",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (684, 554),
    cards: &[
        Card { x0: 8.0, x1: 596.0, y0: 28.0, y1: 148.0, heading: "RESPONSE" },
        Card { x0: 604.0, x1: 676.0, y0: 28.0, y1: 148.0, heading: "MAIN" },
        Card { x0: 8.0, x1: 596.0, y0: 172.0, y1: 512.0, heading: "BANDS" },
    ],
    controls: &[
        middle("level1", 50.0, 202.0, "LEVEL"),
        knob("freq1", 50.0, 262.0, "FREQ"),
        knob("width1", 50.0, 322.0, "WIDTH"),
        Control::Choice { id: "type1", x: 18.0, top: 372.0, names: &dsp::KINDS },
        middle("level2", 134.0, 202.0, "LEVEL"),
        knob("freq2", 134.0, 262.0, "FREQ"),
        knob("width2", 134.0, 322.0, "WIDTH"),
        Control::Choice { id: "type2", x: 102.0, top: 372.0, names: &dsp::KINDS },
        middle("level3", 218.0, 202.0, "LEVEL"),
        knob("freq3", 218.0, 262.0, "FREQ"),
        knob("width3", 218.0, 322.0, "WIDTH"),
        Control::Choice { id: "type3", x: 186.0, top: 372.0, names: &dsp::KINDS },
        middle("level4", 302.0, 202.0, "LEVEL"),
        knob("freq4", 302.0, 262.0, "FREQ"),
        knob("width4", 302.0, 322.0, "WIDTH"),
        Control::Choice { id: "type4", x: 270.0, top: 372.0, names: &dsp::KINDS },
        middle("level5", 386.0, 202.0, "LEVEL"),
        knob("freq5", 386.0, 262.0, "FREQ"),
        knob("width5", 386.0, 322.0, "WIDTH"),
        Control::Choice { id: "type5", x: 354.0, top: 372.0, names: &dsp::KINDS },
        middle("level6", 470.0, 202.0, "LEVEL"),
        knob("freq6", 470.0, 262.0, "FREQ"),
        knob("width6", 470.0, 322.0, "WIDTH"),
        Control::Choice { id: "type6", x: 438.0, top: 372.0, names: &dsp::KINDS },
        middle("level7", 554.0, 202.0, "LEVEL"),
        knob("freq7", 554.0, 262.0, "FREQ"),
        knob("width7", 554.0, 322.0, "WIDTH"),
        Control::Choice { id: "type7", x: 522.0, top: 372.0, names: &dsp::KINDS },
        middle("main", 640.0, 78.0, ""),
    ],
    display: Some(Display { r: Rect::new(16.0, 36.0, 572.0, 104.0), draw: response }),
    mark: Mark { x: 676.0, y: 533.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 522.0, 668.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::MAIN | 0..dsp::FREQ => format!("{:.2} dB", f64::from(v) / 100.0),
        dsp::FREQ..dsp::WIDTH => hz_text(f64::from(design::freq_hz(v))),
        dsp::WIDTH..dsp::KIND => percent(v, 65536),
        _ => name_of(&dsp::KINDS, v),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::MAIN | 0..dsp::FREQ => Some(fit(range, leading_number(s)? * 100.0)),
        dsp::FREQ..dsp::WIDTH => Some(nearest_rising(range, parse_hz(s)?, |v| f64::from(design::freq_hz(v)))),
        dsp::WIDTH..dsp::KIND => parse_percent(range, 65536, s),
        _ => named(&dsp::KINDS, s),
    }
}

/// The bands' response from 20 Hz to 20 kHz, 18 dB either way.
fn response(c: &mut Canvas, r: Rect, v: &[i32]) {
    let rate = 48000.0;
    let bands: Vec<_> = (0..eq::BANDS).map(|b| {
        design::band(&eq::Stored { level: v[b], freq: v[dsp::FREQ + b], width: v[dsp::WIDTH + b], kind: v[dsp::KIND + b], order: 0 }, eq::Design::Ordinary(rate))
    }).collect();
    let x = |hz| eq::freq_pos(hz) as f32;
    view::graph_grid(c, r, &[x(100.0), x(1000.0), x(10000.0)], &[0.5 - 1.0 / 3.0, 0.5, 0.5 + 1.0 / 3.0]);
    view::graph_line(c, r, os_theme::design::lemon::MAIN, |x| {
        let hz = eq::freq_hz(f64::from(x));
        let db: f64 = f64::from(v[dsp::MAIN]) / 100.0 + bands.iter().map(|b| eq::sections_db(b, hz, rate)).sum::<f64>();
        (0.5 + db / 36.0) as f32
    });
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, SevenBand::new(rate, v))
}

kind!(LemonSevenBandEq, SevenBandKind, "lemon-seven-band-eq", b"LemonStudioSvnEq", [Equalizer, Mixing], Eq);
