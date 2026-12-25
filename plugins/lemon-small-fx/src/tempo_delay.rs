// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Tempo Delay: a delay timed in steps of the song, with a stereo offset and three ways to echo. The sound is
//! `os_engine::effects::delay2`.

use nih_plug::prelude::*;
use os_dsp::level::curve;
use os_engine::effects::delay2::{self as dsp, Delay2};
use os_ui::Rect;

use crate::balance::{parse_side, side_text};
use crate::params::{db_text, leading_number, nearest, nearest_rising, parse_db};
use crate::planar::{drawn_to, fit, hz_text, kind, knob, middle, name_of, named, own, parse_hz, parse_percent, percent, setting};
use crate::{Card, Control, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Tempo Delay";

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        drawn_to("pan", "Input pan", R[0], D[0], 0),
        drawn_to("volume", "Input volume", R[1], D[1], 128),
        drawn_to("dry", "Dry volume", R[2], D[2], 128),
        setting("feedback", "Feedback volume", R[3], D[3]),
        setting("time", "Time", R[4], D[4]),
        drawn_to("offset", "Stereo offset", R[5], D[5], 0),
        setting("mode", "Feedback mode", R[6], D[6]),
        setting("cutoff", "Feedback cutoff", R[7], D[7]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "TEMPO DELAY",
    about: "Lemon Studio's delay in steps",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (580, 148),
    cards: &[
        Card { x0: 8.0, x1: 136.0, y0: 28.0, y1: 106.0, heading: "INPUT" },
        Card { x0: 144.0, x1: 364.0, y0: 28.0, y1: 106.0, heading: "FEEDBACK" },
        Card { x0: 372.0, x1: 500.0, y0: 28.0, y1: 106.0, heading: "TIME" },
        Card { x0: 508.0, x1: 572.0, y0: 28.0, y1: 106.0, heading: "DRY" },
    ],
    controls: &[
        middle("pan", 40.0, 58.0, "PAN"),
        knob("volume", 104.0, 58.0, "VOL"),
        Control::Choice { id: "mode", x: 156.0, top: 43.0, names: &dsp::MODES },
        knob("feedback", 268.0, 58.0, "VOL"),
        knob("cutoff", 332.0, 58.0, "CUT"),
        knob("time", 404.0, 58.0, "TIME"),
        middle("offset", 468.0, 58.0, "OFS"),
        knob("dry", 540.0, 58.0, "VOL"),
    ],
    display: None,
    mark: Mark { x: 572.0, y: 127.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 116.0, 564.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: true,
};

fn volume(v: i32) -> f32 {
    curve(v as f32 / 128.0)
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::PAN => side_text(v),
        dsp::VOLUME | dsp::DRY => db_text(volume(v)),
        dsp::FEEDBACK => percent(v, 127),
        // Steps and their 48ths, as the manual counts them.
        dsp::TIME => format!("{}:{:02} steps", v / 48, v % 48),
        dsp::OFFSET if v == 0 => "None".into(),
        dsp::OFFSET => format!("{:.2} ms {}", dsp::offset_seconds(v) * 1000.0, if v < 0 { "left" } else { "right" }),
        dsp::MODE => name_of(&dsp::MODES, v),
        _ => dsp::cutoff_hz(v).map_or("Off".into(), |hz| hz_text(f64::from(hz))),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::PAN => parse_side(range, s),
        dsp::VOLUME | dsp::DRY => parse_db(range, s, volume),
        dsp::FEEDBACK => parse_percent(range, 127, s),
        dsp::TIME => {
            let (steps, rest) = s.split_once(':').unwrap_or((s, "0"));
            Some(fit(range, 48.0 * leading_number(steps)? + leading_number(rest)?))
        }
        dsp::OFFSET if s.trim().eq_ignore_ascii_case("none") => Some(0),
        dsp::OFFSET => {
            let x = leading_number(s)?;
            let left = x < 0.0 || s.contains('l');
            let v = nearest_rising((0, 512), x.abs(), |v| dsp::offset_seconds(v) * 1000.0);
            Some(if left { -v } else { v })
        }
        dsp::MODE => named(&dsp::MODES, s),
        _ if s.trim().eq_ignore_ascii_case("off") => Some(128),
        _ => nearest(range, parse_hz(s)?.ln(), |v| dsp::cutoff_hz(v).map(|hz| f64::from(hz).ln())),
    }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Delay2::new(rate, v))
}

kind!(LemonTempoDelay, TempoDelayKind, "lemon-tempo-delay", b"LemonStudioTmpDl", [Delay], Delay,
    const USES_TRANSPORT: bool = true;
);
