// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Morph EQ: a 31-band graphic equalizer that morphs between banks. The sound is `os_engine::effects::equo`.

use std::time::{SystemTime, UNIX_EPOCH};

use nih_plug::prelude::*;
use os_dsp::level::curve;
use os_engine::effects::equo::{self as dsp, Curves, Equo, BANDS, FULL};
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::params::{db_text, leading_number, parse_db};
use crate::planar::{drawn_to, fit, kind, knob, middle, name_of, named, own, parse_percent, percent, setting};
use crate::{view, Card, Control, Mark, Setting, Sound, Spec, Stroke};

pub const NAME: &str = "Lemon Morph EQ";
const SWITCH: [&str; 2] = ["Off", "On"];
const OUTPUT: [&str; 2] = ["Main", "Send only"];
const ADDED: [&str; 2] = ["Replace", "Add"];
const OVER: [&str; 2] = ["1 time", "2 times"];
const BANKS: [&str; dsp::BANKS] = ["Master", "1", "2", "3", "4", "5", "6", "7", "8"];
const SHOWN: [&str; 3] = ["Volume", "Pan", "Send"];
const TOOLS: [&str; 3] = ["Pencil", "Line", "Curve"];

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        drawn_to("shift", "Band shift", R[0], D[0], 0),
        drawn_to("mix", "Band mix", R[1], D[1], 0),
        setting("morph", "Morph", R[2], D[2]),
        setting("smooth", "Smoothness", R[3], D[3]),
        drawn_to("volume", "Volume", R[4], D[4], 256),
        setting("send_only", "Output", R[5], D[5]),
        setting("add", "Mode", R[6], D[6]),
        setting("oversample", "Oversampling", R[7], D[7]),
        setting("width", "Band width", R[8], D[8]),
        setting("bank", "Bank shown", R[9], D[9]),
        setting("show", "Curve shown", R[10], D[10]),
        setting("tool", "Drawing tool", R[11], D[11]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "MORPH EQ",
    about: "Lemon Studio's morphing graphic equalizer",
    settings: &SETTINGS,
    version: Some(dsp::VERSION),
    any_version: false,
    fields: &[],
    tail: &[],
    blank: Some(dsp::default_state),
    locate: None,
    size: (692, 416),
    cards: &[
        Card { x0: 8.0, x1: 576.0, y0: 28.0, y1: 264.0, heading: "BANDS" },
        Card { x0: 584.0, x1: 684.0, y0: 28.0, y1: 190.0, heading: "BANK" },
        Card { x0: 584.0, x1: 684.0, y0: 214.0, y1: 370.0, heading: "CURVE" },
        Card { x0: 8.0, x1: 280.0, y0: 292.0, y1: 370.0, heading: "MORPH" },
        Card { x0: 288.0, x1: 576.0, y0: 292.0, y1: 370.0, heading: "OUTPUT" },
    ],
    controls: &[
        Control::Graph {
            id: "bands",
            rect: Rect::new(16.0, 36.0, 552.0, 192.0),
            help: "Draw the bands' levels, sides or sends; right-click resets a band",
            draw,
            edit,
        },
        Control::Button {
            id: "flat",
            rect: Rect::new(16.0, 234.0, 72.0, 22.0),
            caption: "FLAT",
            help: "Reset the curve shown",
            on: |_| false,
            act: |raw, v| changed(raw, v, |k, c| *c = [start(k); BANDS]),
        },
        Control::Button {
            id: "random",
            rect: Rect::new(94.0, 234.0, 72.0, 22.0),
            caption: "RANDOM",
            help: "A random curve",
            on: |_| false,
            act: |raw, v| {
                let seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.subsec_nanos());
                changed(raw, v, |_, c| *c = random(seed))
            },
        },
        Control::Button {
            id: "between",
            rect: Rect::new(172.0, 234.0, 132.0, 22.0),
            caption: "INTERPOLATE 1 TO 8",
            help: "Make banks 2 to 7 the steps from bank 1 to bank 8",
            on: |_| false,
            act: |raw, v| Some(between(raw, v[dsp::SHOW] as usize)),
        },
        Control::Choice { id: "bank", x: 602.0, top: 38.0, names: &BANKS },
        Control::Choice { id: "show", x: 602.0, top: 226.0, names: &SHOWN },
        Control::Choice { id: "tool", x: 602.0, top: 300.0, names: &TOOLS },
        middle("shift", 44.0, 322.0, "SHIFT"),
        middle("mix", 110.0, 322.0, "MIX"),
        knob("morph", 176.0, 322.0, "MORPH"),
        knob("smooth", 242.0, 322.0, "SMOOTH"),
        knob("width", 322.0, 322.0, "WIDTH"),
        knob("volume", 382.0, 322.0, "VOL"),
        Control::Choice { id: "send_only", x: 420.0, top: 298.0, names: &OUTPUT },
        Control::Choice { id: "add", x: 502.0, top: 298.0, names: &ADDED },
        Control::Choice { id: "oversample", x: 420.0, top: 334.0, names: &OVER },
    ],
    display: None,
    mark: Mark { x: 684.0, y: 395.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 384.0, 676.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn volume(v: i32) -> f32 {
    curve(v as f32 / 256.0)
}

/// A bank position from 1 to 8.
fn place(v: i32) -> f64 {
    1.0 + f64::from(v) / 100.0
}

fn names(k: usize) -> Option<&'static [&'static str]> {
    Some(match k {
        dsp::SEND_ONLY => &OUTPUT,
        dsp::ADD => &ADDED,
        dsp::OVERSAMPLE => &OVER,
        dsp::BANK => &BANKS,
        dsp::SHOW => &SHOWN,
        dsp::TOOL => &TOOLS,
        _ => return None,
    })
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::SHIFT => format!("{:.2} bands", f64::from(v) * 0.03),
        dsp::MORPH => format!("Bank {:.2}", place(v)),
        dsp::VOLUME => db_text(volume(v)),
        dsp::MIX => percent(v, FULL),
        _ => names(k).map_or_else(|| percent(v, 100), |n| name_of(n, v)),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::SHIFT => Some(fit(range, leading_number(s)? / 0.03)),
        dsp::MORPH => Some(fit(range, (leading_number(s.trim().trim_start_matches(|c: char| !c.is_ascii_digit()))? - 1.0) * 100.0)),
        dsp::VOLUME => parse_db(range, s, volume),
        dsp::MIX => parse_percent(range, FULL, s),
        _ => match names(k) {
            Some(n) => named(n, s).or_else(|| named(&SWITCH, s).filter(|_| n.len() == 2)),
            None => parse_percent(range, 100, s),
        },
    }
}

/// Where a curve of this kind starts.
fn start(kind: usize) -> i16 {
    if kind == dsp::SEND { FULL as i16 } else { 0 }
}

/// The state with the curve shown changed.
fn changed(raw: &[u8], v: &[i32], f: impl FnOnce(usize, &mut [i16; BANDS])) -> Option<Vec<u8>> {
    let mut c = Curves::of(raw);
    let kind = v[dsp::SHOW] as usize;
    f(kind, c.0.get_mut(v[dsp::BANK] as usize)?.get_mut(kind)?);
    Some(c.written(raw))
}

fn random(mut seed: u32) -> [i16; BANDS] {
    let mut next = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) as f32 / 65535.0
    };
    // A point every five bands, and a smooth line through them.
    let points: [f32; 8] = std::array::from_fn(|_| next() * 1600.0 - 800.0);
    std::array::from_fn(|k| {
        let (i, t) = (k / 5, (k % 5) as f32 / 5.0);
        let t = t * t * (3.0 - 2.0 * t);
        (points[i] + (points[i + 1] - points[i]) * t).round() as i16
    })
}

/// Banks 2 to 7 between the first and the last.
fn between(raw: &[u8], kind: usize) -> Vec<u8> {
    let mut c = Curves::of(raw);
    let (a, b) = (c.0[1][kind], c.0[8][kind]);
    for bank in 2..8 {
        let t = (bank - 1) as f32 / 7.0;
        c.0[bank][kind] = std::array::from_fn(|k| (f32::from(a[k]) + f32::from(b[k] - a[k]) * t).round() as i16);
    }
    c.written(raw)
}

/// The height of a band's value in the graph, and back.
fn height(v: i16) -> f32 {
    0.5 + f32::from(v) / (2 * FULL) as f32
}

fn value(y: f32) -> i16 {
    ((y - 0.5) * (2 * FULL) as f32).round() as i16
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let lemon = os_theme::design::lemon::MAIN;
    let curves = Curves::of(raw);
    let (bank, kind) = (v[dsp::BANK] as usize, v[dsp::SHOW] as usize);
    view::graph_grid(c, r, &[], &[0.0, 0.25, 0.5, 0.75, 1.0]);
    let over = mouse.map(|(x, _)| band(x));
    // Bars from the middle; a send's from the bottom.
    let from = if kind == dsp::SEND { 0.0 } else { 0.5 };
    let half = view::graph_xy(r, (0.38 / BANDS as f32, 0.0)).0 - view::graph_xy(r, (0.0, 0.0)).0;
    for (k, &value) in curves.0[bank][kind].iter().enumerate() {
        let x = (k as f32 + 0.5) / BANDS as f32;
        let (px, a) = view::graph_xy(r, (x, from));
        let b = view::graph_xy(r, (x, height(value))).1;
        let col = if over == Some(k) { lemon } else { lemon.with_alpha(190) };
        c.fill_rect(Rect::span(px - half, px + half, a.min(b) - 1.0, a.max(b) + 1.0), col);
    }
    if bank > 0 {
        // What plays: the banks as morphed and shifted.
        let plays = curves.shape(kind, v[dsp::MORPH], v[dsp::SHIFT]);
        view::graph_line(c, r, plug::DIM, |x| 0.5 + 0.5 * plays[band(x)]);
    }
}

fn band(x: f32) -> usize {
    ((x * BANDS as f32) as usize).min(BANDS - 1)
}

/// The pencil holds the band it was put on, the line runs from where it started, the curve follows the pointer.
fn edit(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    if s.first {
        // The start: its band, and its height in thousandths.
        s.held = band(s.from.0) * 10000 + (s.from.1 * 1000.0).round() as usize;
    }
    let (k, y) = (s.held / 10000, (s.held % 10000) as f32 / 1000.0);
    // The middle of a band, for a line over the bands' values.
    let middle = |k: usize| k as f32 / (BANDS - 1) as f32;
    changed(raw, v, |kind, c| {
        let of = |y| if s.right { start(kind) } else { value(y) };
        match v[dsp::TOOL] {
            0 => c[k] = of(s.to.1),
            1 => crate::planar::draw_line(c, (middle(k), y), (middle(band(s.to.0)), s.to.1), of),
            _ => crate::planar::draw_line(c, (middle(band(s.from.0)), s.from.1), (middle(band(s.to.0)), s.to.1), of),
        }
    })
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Equo::new(rate, v, &[]))
}

kind!(LemonMorphEq, MorphEqKind, "lemon-morph-eq", b"LemonStudioMrfEq", [Equalizer], Eq,
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
        AudioIOLayout {
            aux_output_ports: &[new_nonzero_u32(2)],
            names: PortNames { aux_outputs: &["Send"], ..PortNames::const_default() },
            ..crate::STEREO_LAYOUT
        },
        crate::STEREO_LAYOUT,
    ];
);

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(tool: i32, right: bool, path: &[(f32, f32)]) -> [i16; BANDS] {
        let mut v = dsp::DEFAULTS;
        v[dsp::TOOL] = tool;
        let mut s = Stroke { from: path[0], to: path[0], first: true, right, held: usize::MAX };
        let mut raw = dsp::default_state();
        for &p in path {
            s.to = p;
            raw = edit(&raw, &v, &mut s).unwrap();
            (s.first, s.from) = (false, p);
        }
        Curves::of(&raw).0[1][dsp::LEVEL]
    }

    #[test]
    fn the_tools_draw() {
        let path = [(0.01, 0.5), (0.5, 1.0), (0.99, 0.5)];
        let pencil = stroke(0, false, &[(0.01, 0.5), (0.5, 1.0)]);
        assert!(pencil[0] == 1000 && pencil[1..].iter().all(|&v| v == 0));
        let line = stroke(1, false, &[(0.01, 0.5), (0.99, 1.0)]);
        assert!(line[0] == 0 && line[15] == 500 && line[30] == 1000);
        let curve = stroke(2, false, &path);
        assert!(curve[0] == 0 && curve[15] == 1000 && curve[30] == 0);
        assert_eq!(stroke(2, true, &path), [0; BANDS]);
    }

    #[test]
    fn banks_between_the_first_and_the_last() {
        let mut c = Curves::default();
        c.0[8][dsp::LEVEL] = [700; BANDS];
        let c = Curves::of(&between(&c.written(&dsp::default_state()), dsp::LEVEL));
        assert!(c.0[2][dsp::LEVEL] == [100; BANDS] && c.0[7][dsp::LEVEL] == [600; BANDS] && c.0[0][dsp::LEVEL] == [0; BANDS]);
        assert!(random(1) != random(2) && random(1).iter().all(|v| v.abs() <= 800));
    }
}
