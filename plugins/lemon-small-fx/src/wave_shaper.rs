// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Wave Shaper: a distortion whose curve is drawn. The sound is `os_engine::effects::wave_shaper`.

use nih_plug::prelude::*;
use os_dsp::curve::Point;
use os_dsp::level::curve as level_curve;
use os_engine::effects::wave_shaper::{self as dsp, WaveShaper};
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::params::{byte, db_text, leading_number, parse_db, HOST_ONLY};
use crate::planar::{drawn_to, kind, knob, name_of, named, own, parse_percent, percent, setting};
use crate::{view, Card, Control, Mark, Setting, Sound, Spec, Stroke};

pub const NAME: &str = "Lemon Wave Shaper";
const POLES: [&str; 2] = ["Unipolar", "Bipolar"];
const CENTRE: [&str; 2] = ["As it is", "Centred"];
const OVER: [&str; 4] = ["Off", "2 times", "4 times", "8 times"];

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        drawn_to("pre", "Pre", R[0], D[0], 128),
        setting("mix", "Mix", R[1], D[1]),
        setting("post", "Post", R[2], D[2]),
        setting("bipolar", "Graph", R[3], D[3]),
        setting("centre", "Output", R[4], D[4]),
        setting("oversample", "Oversampling", R[5], D[5]),
    ]
};

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "WAVE SHAPER",
    about: "Lemon Studio's drawn-curve distortion",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    // Int 0 is not known and stays as stored.
    fields: &[1, 2, 3, byte(0), byte(1), HOST_ONLY],
    tail: &[],
    blank: Some(dsp::default_state),
    older: None,
    locate: None,
    size: (516, 362),
    cards: &[
        Card { x0: 8.0, x1: 300.0, y0: 28.0, y1: 320.0, heading: "CURVE" },
        Card { x0: 308.0, x1: 508.0, y0: 28.0, y1: 106.0, heading: "LEVELS" },
        Card { x0: 308.0, x1: 404.0, y0: 130.0, y1: 208.0, heading: "GRAPH" },
        Card { x0: 412.0, x1: 508.0, y0: 130.0, y1: 208.0, heading: "OUTPUT" },
        Card { x0: 308.0, x1: 508.0, y0: 232.0, y1: 320.0, heading: "OVERSAMPLING" },
    ],
    controls: &[
        Control::Graph {
            id: "curve",
            rect: Rect::new(16.0, 36.0, 276.0, 276.0),
            help: "Drag a point or bend a line; right-click adds or deletes a point",
            draw,
            edit,
        },
        knob("pre", 344.0, 58.0, "PRE"),
        knob("mix", 408.0, 58.0, "MIX"),
        knob("post", 472.0, 58.0, "POST"),
        Control::Choice { id: "bipolar", x: 320.0, top: 152.0, names: &POLES },
        Control::Choice { id: "centre", x: 424.0, top: 152.0, names: &CENTRE },
        Control::Choice { id: "oversample", x: 366.0, top: 244.0, names: &OVER },
    ],
    display: None,
    mark: Mark { x: 508.0, y: 341.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 330.0, 500.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: false,
};

fn volume(v: i32) -> f32 {
    level_curve(v as f32 / 128.0)
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::PRE | dsp::POST => db_text(volume(v)),
        dsp::MIX => percent(v, 128),
        dsp::BIPOLAR => name_of(&POLES, v),
        dsp::CENTRE => name_of(&CENTRE, v),
        _ => name_of(&OVER, v),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::PRE | dsp::POST => parse_db(range, s, volume),
        dsp::MIX => parse_percent(range, 128, s),
        dsp::BIPOLAR => named(&POLES, s),
        dsp::CENTRE => named(&CENTRE, s),
        _ => named(&OVER, s).or_else(|| match leading_number(s)? as i32 {
            0 | 1 => Some(0),
            n => Some((n.max(1).ilog2() as i32).min(range.1)),
        }),
    }
}

/// How near the pointer has to be to a point, in shares of the graph.
const NEAR: f32 = 0.035;
/// Marks a stroke that bends the segment ending on the point of the rest of the number.
const BEND: usize = 1 << 24;

/// The points' places from the left.
fn places(points: &[Point]) -> Vec<f32> {
    points.iter().scan(0.0, |x, p| {
        *x += p.dist;
        Some(*x)
    }).collect()
}

fn near(points: &[Point], (x, y): (f32, f32)) -> Option<usize> {
    let d = |i: usize, px: f32| (px - x).hypot(points[i].level - y);
    places(points).into_iter().enumerate().map(|(i, px)| (i, d(i, px))).filter(|p| p.1 < NEAR).min_by(|a, b| a.1.total_cmp(&b.1)).map(|p| p.0)
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let curve = dsp::curve_of(raw).unwrap_or_else(dsp::straight);
    let marks = [0.0, 0.25, 0.5, 0.75, 1.0];
    view::graph_grid(c, r, &marks, &marks);
    if v[dsp::BIPOLAR] != 0 {
        // The middle of the graph is silence.
        view::graph_line(c, r, plug::FAINT, |_| 0.5);
    }
    let table = dsp::table(&curve, 512);
    view::graph_line(c, r, os_theme::design::lemon::MAIN, |x| table[(x * 512.0).round() as usize]);
    let over = mouse.and_then(|m| near(&curve.points, m));
    for (i, (x, p)) in places(&curve.points).into_iter().zip(&curve.points).enumerate() {
        let (px, py) = view::graph_xy(r, (x, p.level.clamp(0.0, 1.0)));
        let s = if over == Some(i) { 5.0 } else { 3.5 };
        c.fill_rrect(Rect::new(px - s, py - s, 2.0 * s, 2.0 * s), s, os_theme::design::lemon::MAIN);
    }
}

fn edit(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let mut points = dsp::curve_of(raw).unwrap_or_else(dsp::straight).points;
    let (x, y) = s.to;
    let at = places(&points);
    if s.first {
        let hit = near(&points, s.to);
        // The segment under the pointer ends on the first point to its right.
        let next = at.iter().position(|&p| p >= x).unwrap_or(points.len() - 1).max(1);
        match (hit, s.right) {
            (Some(i), true) => {
                if i == 0 || i == points.len() - 1 {
                    return None;
                }
                points[i + 1].dist += points[i].dist;
                points.remove(i);
                return Some(dsp::with_curve(raw, &points));
            }
            (Some(i), false) => {
                s.held = i;
                return None;
            }
            (None, true) => {
                let dist = x - at[next - 1];
                points[next].dist = (points[next].dist - dist).max(0.0);
                points.insert(next, Point { dist, level: y, ..Point::default() });
                s.held = next;
            }
            (None, false) => {
                s.held = BEND | next;
                return None;
            }
        }
        return Some(dsp::with_curve(raw, &points));
    }
    if s.held != usize::MAX && s.held & BEND != 0 {
        let i = s.held & (BEND - 1);
        let rises = points.get(i)?.level >= points[i - 1].level;
        let by = (y - s.from.1) * 2.0;
        points[i].tension = (points[i].tension + if rises { by } else { -by }).clamp(-1.0, 1.0);
        return Some(dsp::with_curve(raw, &points));
    }
    let i = s.held;
    points.get_mut(i)?.level = y;
    if i > 0 && i < points.len() - 1 {
        // Between its neighbours; the rest of the graph stays where it is.
        let (from, to) = (at[i - 1], at[i + 1]);
        let x = x.clamp(from, to);
        (points[i].dist, points[i + 1].dist) = (x - from, to - x);
    }
    Some(dsp::with_curve(raw, &points))
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, WaveShaper::new(rate, v, &dsp::default_state()))
}

kind!(LemonWaveShaper, WaveShaperKind, "lemon-wave-shaper", b"LemonStudioWvShp", [Distortion], Distortion);

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(raw: &[u8], right: bool, path: &[(f32, f32)]) -> Vec<u8> {
        let mut s = Stroke { from: path[0], to: path[0], first: true, right, held: usize::MAX, ..Default::default() };
        let mut raw = raw.to_vec();
        for &p in path {
            s.to = p;
            raw = edit(&raw, &[], &mut s).unwrap_or(raw);
            (s.first, s.from) = (false, p);
        }
        raw
    }

    fn at(raw: &[u8], x: f32) -> f32 {
        dsp::table(&dsp::curve_of(raw).unwrap(), 100)[(x * 100.0) as usize]
    }

    #[test]
    fn points_are_added_moved_bent_and_deleted() {
        let start = dsp::default_state();
        let added = stroke(&start, true, &[(0.5, 0.8)]);
        assert!((at(&added, 0.5) - 0.8).abs() < 1e-3 && (at(&added, 0.25) - 0.4).abs() < 1e-3);
        let moved = stroke(&added, false, &[(0.5, 0.8), (0.3, 0.1)]);
        assert!((at(&moved, 0.3) - 0.1).abs() < 1e-3);
        assert!((places(&dsp::curve_of(&moved).unwrap().points)[2] - 1.0).abs() < 1e-6);
        let gone = stroke(&moved, true, &[(0.3, 0.1)]);
        assert!((at(&gone, 0.5) - 0.5).abs() < 1e-3);
        // A line pulled up bulges up.
        let bent = stroke(&start, false, &[(0.5, 0.2), (0.5, 0.4)]);
        assert!(at(&bent, 0.5) > 0.55, "{}", at(&bent, 0.5));
        // The ends stay at the sides.
        let end = stroke(&start, false, &[(1.0, 1.0), (0.6, 0.5)]);
        assert!((at(&end, 1.0) - 0.5).abs() < 1e-3);
        assert_eq!(stroke(&start, true, &[(0.0, 0.0)]), start);
    }
}
