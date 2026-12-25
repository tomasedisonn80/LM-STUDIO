// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Multiband Compressor: three bands, each with its own compressor, and a limiter. The sound is
//! `os_engine::effects::multiband`.

use nih_plug::prelude::*;
use os_engine::effects::multiband::{self as dsp, Multiband, FULL, UNITY};
use os_ui::{Canvas, Rect};

use crate::params::{db_text_fine, leading_number, nearest_rising, parse_db_rising};
use crate::planar::{drawn_to, fit, hz_text, kind, knob, name_of, named, own, parse_hz, parse_percent, percent, setting};
use crate::{view, Card, Control, Display, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Multiband Compressor";
const LIMITER: [&str; 2] = ["No limiter", "Limiter"];
const FILTERS: [&str; 2] = ["Butterworth", "Linear phase"];

const SETTINGS: [Setting; dsp::PARAMS] = [
    drawn_to("gain", "Main gain", dsp::range(0), dsp::DEFAULTS[0], UNITY),
    setting("limiter", "Limiter", dsp::range(1), dsp::DEFAULTS[1]),
    setting("filter", "Filters", dsp::range(2), dsp::DEFAULTS[2]),
    setting("high_state", "High band", dsp::range(3), dsp::DEFAULTS[3]),
    setting("high_cutoff", "High cutoff", dsp::range(4), dsp::DEFAULTS[4]),
    drawn_to("high_gain", "High gain", dsp::range(5), dsp::DEFAULTS[5], UNITY),
    setting("high_threshold", "High threshold", dsp::range(6), dsp::DEFAULTS[6]),
    setting("high_ratio", "High ratio", dsp::range(7), dsp::DEFAULTS[7]),
    setting("high_attack", "High attack", dsp::range(8), dsp::DEFAULTS[8]),
    setting("high_release", "High release", dsp::range(9), dsp::DEFAULTS[9]),
    setting("high_knee", "High knee", dsp::range(10), dsp::DEFAULTS[10]),
    setting("mid_state", "Mid band", dsp::range(11), dsp::DEFAULTS[11]),
    setting("mid_lower", "Mid lower cutoff", dsp::range(12), dsp::DEFAULTS[12]),
    setting("mid_upper", "Mid upper cutoff", dsp::range(13), dsp::DEFAULTS[13]),
    drawn_to("mid_gain", "Mid gain", dsp::range(14), dsp::DEFAULTS[14], UNITY),
    setting("mid_threshold", "Mid threshold", dsp::range(15), dsp::DEFAULTS[15]),
    setting("mid_ratio", "Mid ratio", dsp::range(16), dsp::DEFAULTS[16]),
    setting("mid_attack", "Mid attack", dsp::range(17), dsp::DEFAULTS[17]),
    setting("mid_release", "Mid release", dsp::range(18), dsp::DEFAULTS[18]),
    setting("mid_knee", "Mid knee", dsp::range(19), dsp::DEFAULTS[19]),
    setting("low_state", "Low band", dsp::range(20), dsp::DEFAULTS[20]),
    setting("low_cutoff", "Low cutoff", dsp::range(21), dsp::DEFAULTS[21]),
    drawn_to("low_gain", "Low gain", dsp::range(22), dsp::DEFAULTS[22], UNITY),
    setting("low_threshold", "Low threshold", dsp::range(23), dsp::DEFAULTS[23]),
    setting("low_ratio", "Low ratio", dsp::range(24), dsp::DEFAULTS[24]),
    setting("low_attack", "Low attack", dsp::range(25), dsp::DEFAULTS[25]),
    setting("low_release", "Low release", dsp::range(26), dsp::DEFAULTS[26]),
    setting("low_knee", "Low knee", dsp::range(27), dsp::DEFAULTS[27]),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "MULTIBAND COMPRESSOR",
    about: "Lemon Studio's three-band compressor",
    settings: &SETTINGS,
    version: Some(dsp::VERSION),
    any_version: true,
    fields: &[],
    // An int of unknown use and the speed of the original's display.
    tail: &[0; 8],
    blank: None,
    older: None,
    locate: None,
    size: (624, 454),
    cards: &[
        Card { x0: 8.0, x1: 616.0, y0: 28.0, y1: 106.0, heading: "LOW BAND" },
        Card { x0: 8.0, x1: 616.0, y0: 130.0, y1: 208.0, heading: "MID BAND" },
        Card { x0: 8.0, x1: 616.0, y0: 232.0, y1: 310.0, heading: "HIGH BAND" },
        Card { x0: 8.0, x1: 276.0, y0: 334.0, y1: 412.0, heading: "OUTPUT" },
        Card { x0: 284.0, x1: 616.0, y0: 334.0, y1: 412.0, heading: "BANDS" },
    ],
    controls: &[
        Control::Choice { id: "low_state", x: 20.0, top: 43.0, names: &dsp::STATES },
        knob("low_cutoff", 166.0, 58.0, "CUTOFF"),
        knob("low_gain", 262.0, 58.0, "GAIN"),
        knob("low_threshold", 326.0, 58.0, "THRES"),
        knob("low_ratio", 390.0, 58.0, "RATIO"),
        knob("low_attack", 454.0, 58.0, "ATTACK"),
        knob("low_release", 518.0, 58.0, "RELEASE"),
        knob("low_knee", 582.0, 58.0, "KNEE"),
        Control::Choice { id: "mid_state", x: 20.0, top: 145.0, names: &dsp::STATES },
        knob("mid_lower", 134.0, 160.0, "FROM"),
        knob("mid_upper", 198.0, 160.0, "TO"),
        knob("mid_gain", 262.0, 160.0, "GAIN"),
        knob("mid_threshold", 326.0, 160.0, "THRES"),
        knob("mid_ratio", 390.0, 160.0, "RATIO"),
        knob("mid_attack", 454.0, 160.0, "ATTACK"),
        knob("mid_release", 518.0, 160.0, "RELEASE"),
        knob("mid_knee", 582.0, 160.0, "KNEE"),
        Control::Choice { id: "high_state", x: 20.0, top: 247.0, names: &dsp::STATES },
        knob("high_cutoff", 166.0, 262.0, "CUTOFF"),
        knob("high_gain", 262.0, 262.0, "GAIN"),
        knob("high_threshold", 326.0, 262.0, "THRES"),
        knob("high_ratio", 390.0, 262.0, "RATIO"),
        knob("high_attack", 454.0, 262.0, "ATTACK"),
        knob("high_release", 518.0, 262.0, "RELEASE"),
        knob("high_knee", 582.0, 262.0, "KNEE"),
        knob("gain", 44.0, 364.0, "GAIN"),
        Control::Choice { id: "limiter", x: 84.0, top: 354.0, names: &LIMITER },
        Control::Choice { id: "filter", x: 176.0, top: 354.0, names: &FILTERS },
    ],
    display: Some(Display { r: Rect::new(292.0, 340.0, 316.0, 66.0), draw: picture }),
    mark: Mark { x: 616.0, y: 433.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 422.0, 608.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

/// What a setting is: its place among a band's compressor settings, a cutoff, a state, or one of the three before.
#[derive(Clone, Copy, PartialEq)]
enum What {
    Limiter,
    Filter,
    State,
    Cutoff,
    Comp(usize),
}

fn what(k: usize) -> What {
    match k {
        dsp::GAIN => What::Comp(dsp::B_GAIN),
        dsp::LIMITER => What::Limiter,
        dsp::FILTER => What::Filter,
        _ => {
            let (first, comp) = dsp::BANDS.into_iter().filter(|b| b.0 <= k).max().unwrap_or(dsp::BANDS[2]);
            if k == first { What::State } else if k < comp { What::Cutoff } else { What::Comp(k - comp) }
        }
    }
}

/// The ratio as the share of the level over the threshold it takes away: none at 1:1, all at infinity.
fn ratio_text(v: i32) -> String {
    let left = 1.0 - f64::from(v) / f64::from(FULL);
    if left < 0.001 { "Infinite:1".into() } else { format!("{:.2}:1", 1.0 / left) }
}

fn text(k: usize, v: i32) -> String {
    match what(k) {
        What::Limiter => name_of(&LIMITER, v),
        What::Filter => name_of(&FILTERS, v),
        What::State => name_of(&dsp::STATES, v),
        What::Cutoff => hz_text(f64::from(v)),
        What::Comp(dsp::B_GAIN) => db_text_fine(dsp::gain(v)),
        What::Comp(dsp::B_THRESHOLD) => format!("{:.2} dB", dsp::threshold_db(v)).replace("-0.00", "0.00"),
        What::Comp(dsp::B_RATIO) => ratio_text(v),
        What::Comp(dsp::B_KNEE) => percent(v, FULL),
        What::Comp(_) => format!("{:.1} ms", f64::from(v) / 10.0),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match what(k) {
        What::Limiter => named(&LIMITER, s),
        What::Filter => named(&FILTERS, s),
        What::State => named(&dsp::STATES, s),
        What::Cutoff => Some(fit(range, parse_hz(s)?)),
        What::Comp(dsp::B_GAIN) => parse_db_rising(range, s, dsp::gain),
        What::Comp(dsp::B_THRESHOLD) => Some(fit(range, (leading_number(s)? + 60.0) / 60.0 * f64::from(FULL))),
        What::Comp(dsp::B_RATIO) if s.trim().to_ascii_lowercase().starts_with("inf") => Some(FULL),
        What::Comp(dsp::B_RATIO) => {
            let x = leading_number(s)?;
            Some(nearest_rising(range, x, |v| 1.0 / (1.0 - f64::from(v) / f64::from(FULL)).max(1e-9)))
        }
        What::Comp(dsp::B_KNEE) => parse_percent(range, FULL, s),
        What::Comp(_) => Some(fit(range, leading_number(s)? * 10.0)),
    }
}

/// The three bands' filters from 20 Hz to 20 kHz, each as high as its gain.
fn picture(c: &mut Canvas, r: Rect, v: &[i32]) {
    let steep = |hz: f32, cut: i32| 1.0 / (1.0 + (hz / cut.max(1) as f32).powi(4));
    let x = |hz: f32| (hz / 20.0).log10() / 3.0;
    view::graph_grid(c, r, &[x(100.0), x(1000.0), x(10000.0)], &[0.75]);
    for (b, &(first, comp)) in dsp::BANDS.iter().enumerate() {
        if v[first + dsp::STATE] == 1 {
            continue;
        }
        let level = 20.0 * dsp::gain(v[comp + dsp::B_GAIN]).max(1e-6).log10();
        view::graph_line(c, r, os_theme::design::lemon::MAIN, |x| {
            let hz = 20.0 * 1000f32.powf(x);
            let g = match b {
                0 => steep(hz, v[dsp::LOW + dsp::CUTOFF]),
                1 => (1.0 - steep(hz, v[dsp::MID + dsp::CUTOFF])) * steep(hz, v[dsp::MID_UPPER]),
                _ => 1.0 - steep(hz, v[dsp::HIGH + dsp::CUTOFF]),
            };
            0.75 + (20.0 * g.max(1e-6).log10() + level) / 68.0
        });
    }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Multiband::new(rate, v))
}

kind!(LemonMultibandCompressor, MultibandKind, "lemon-multiband-compressor", b"LemonStudioMltCm", [Compressor, Mastering], Dynamics);
