// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Compressor: a one-band compressor with four knees, two ways to let go and a sidechain. The sound is
//! `os_engine::effects::compressor`.

use nih_plug::prelude::*;
use os_engine::effects::compressor::{self as dsp, Compressor, KNEES};
use os_engine::effects::planar::Planar;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::params::{leading_number, HOST_ONLY};
use crate::planar::{drawn_to, fit, kind, knob, middle, name_of, named, own, setting};
use crate::{view, Card, Control, Display, Mark, Setting, Sound, Spec};

pub const NAME: &str = "Lemon Compressor";

/// The key: the signal itself, or the sidechain input. The original's place for it is not known, so it is not in the
/// state.
const SIDECHAIN: usize = dsp::PARAMS;
const COUNT: usize = dsp::PARAMS + 1;
const KEYS: [&str; 2] = ["Own signal", "Sidechain"];

const fn plain(k: usize, id: &'static str, name: &'static str) -> Setting {
    setting(id, name, dsp::RANGES[k], dsp::DEFAULTS[k])
}

const SETTINGS: [Setting; COUNT] = [
    plain(dsp::THRESHOLD, "threshold", "Threshold"),
    drawn_to("ratio", "Ratio", dsp::RANGES[dsp::RATIO], dsp::DEFAULTS[dsp::RATIO], 10),
    drawn_to("gain", "Gain", dsp::RANGES[dsp::GAIN], 0, 0),
    plain(dsp::ATTACK, "attack", "Attack"),
    plain(dsp::RELEASE, "release", "Release"),
    plain(dsp::TYPE, "type", "Type"),
    setting("sidechain", "Compress by", (0, 1), 0),
];

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "COMPRESSOR",
    about: "Lemon Studio's one-band compressor",
    settings: &SETTINGS,
    version: Some(2),
    any_version: true,
    fields: &[0, 1, 2, 3, 4, 5, HOST_ONLY],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (478, 250),
    cards: &[
        Card { x0: 8.0, x1: 204.0, y0: 28.0, y1: 106.0, heading: "LEVELS" },
        Card { x0: 8.0, x1: 204.0, y0: 130.0, y1: 208.0, heading: "TIMES" },
        Card { x0: 212.0, x1: 300.0, y0: 28.0, y1: 208.0, heading: "TYPE" },
        Card { x0: 308.0, x1: 470.0, y0: 28.0, y1: 208.0, heading: "CURVE" },
    ],
    controls: &[
        knob("threshold", 40.0, 58.0, "THRES"),
        knob("ratio", 106.0, 58.0, "RATIO"),
        middle("gain", 172.0, 58.0, "GAIN"),
        knob("attack", 62.0, 160.0, "ATTACK"),
        knob("release", 150.0, 160.0, "RELEASE"),
        Control::Choice { id: "type", x: 222.0, top: 44.0, names: &dsp::TYPES },
        Control::Choice { id: "sidechain", x: 320.0, top: 170.0, names: &KEYS },
    ],
    display: Some(Display { r: Rect::new(316.0, 36.0, 146.0, 126.0), draw: picture }),
    mark: Mark { x: 470.0, y: 229.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 218.0, 462.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn text(k: usize, v: i32) -> String {
    let tenths = f64::from(v) / 10.0;
    match k {
        dsp::THRESHOLD | dsp::GAIN => format!("{tenths:.1} dB"),
        dsp::RATIO => format!("{tenths:.1}:1"),
        dsp::ATTACK => format!("{tenths:.1} ms"),
        dsp::RELEASE => format!("{v} ms"),
        dsp::TYPE => format!("{}, {} dB knee", dsp::TYPES[v.clamp(0, 7) as usize], KNEES[(v & 3) as usize]),
        _ => name_of(&KEYS, v),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    match k {
        dsp::TYPE => named(&dsp::TYPES, s.split(',').next()?),
        SIDECHAIN => named(&KEYS, s),
        dsp::RELEASE => Some(fit(SETTINGS[k].range, leading_number(s)?)),
        _ => Some(fit(SETTINGS[k].range, leading_number(s)? * 10.0)),
    }
}

/// The output's level for the input's, both from -60 to 0 dB.
fn picture(c: &mut Canvas, r: Rect, v: &[i32]) {
    let marks = [0.0, 0.25, 0.5, 0.75, 1.0];
    view::graph_grid(c, r, &marks, &marks);
    view::graph_line(c, r, plug::FAINT, |x| x);
    let gain = v[dsp::GAIN] as f32 / 10.0;
    view::graph_line(c, r, os_theme::design::lemon::MAIN, |x| 1.0 + (dsp::curve(v, 60.0 * x - 60.0) + gain) / 60.0);
}

/// The compressor and which signal it listens to.
struct Keyed {
    comp: Compressor,
    sidechain: bool,
}

impl Planar for Keyed {
    fn set(&mut self, v: &[i32]) {
        self.comp.set(v);
        self.sidechain = v[SIDECHAIN] != 0;
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.comp.set_sample_rate(rate);
    }
    fn reset(&mut self) {
        self.comp.reset();
    }
    fn hold(&self) -> f32 {
        self.comp.hold()
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.comp.process(left, right);
    }
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        if self.sidechain { self.comp.process_key(left, right, key_l, key_r) } else { self.comp.process(left, right) }
    }
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Keyed { comp: Compressor::new(rate, v), sidechain: v[SIDECHAIN] != 0 })
}

kind!(LemonCompressor, CompressorKind, "lemon-compressor", b"LemonStudioCompr", [Compressor, Mixing], Dynamics,
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            aux_input_ports: &[new_nonzero_u32(2)],
            names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
            ..crate::STEREO_LAYOUT
        },
        crate::STEREO_LAYOUT,
    ];
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_listens_to_the_sidechain_only_when_told_to() {
        let mut v = SPEC.start();
        (v[dsp::THRESHOLD], v[dsp::RATIO], v[dsp::ATTACK]) = (-400, 300, 0);
        let last = |v: &[i32]| {
            let mut s = sound(48000, v);
            let (mut l, mut r, key) = (vec![0.005; 4800], vec![0.005; 4800], vec![0.9; 4800]);
            s.process_key(&mut l, &mut r, &key, &key);
            l[4799]
        };
        assert_eq!(last(&v), 0.005);
        v[SIDECHAIN] = 1;
        assert!(last(&v) < 0.0002);
    }
}
