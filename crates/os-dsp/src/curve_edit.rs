// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What a curve view does to a curve: points moved, added and deleted, their modes, tensions and markers, and the
//! curve tools. Every edit prepares the curve again.
//!
// spec: plugins/lemon-pulp-filter.md §4, plugins/image-line-curves.md

use crate::curve::{Curve, Point, MAP};

/// The points' times: the summed distances up to each point.
pub fn times(c: &Curve) -> Vec<f64> {
    let mut t = 0.0;
    c.points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if i > 0 {
                t += f64::from(p.dist.max(0.0));
            }
            t
        })
        .collect()
}

/// The level on the curve at `x` (0..1) of the segment that ends on point `i`.
pub fn segment_level(c: &Curve, i: usize, x: f64) -> f32 {
    let (y0, y1) = (c.points[i - 1].level, c.points[i].level);
    y0 + c.progress(i, x) * (y1 - y0)
}

fn done(c: &mut Curve) {
    c.prepare();
}

/// Moves point `i` to time `t` and `level`, between its neighbours; the first point stays at time 0 and a map's last
/// point at 1. With `slide`, the points after it move along.
pub fn move_point(c: &mut Curve, i: usize, t: f64, level: f32, slide: bool) {
    let ts = times(c);
    let n = ts.len();
    let last_fixed = c.kind == MAP && i + 1 == n;
    let t = if i == 0 || last_fixed {
        ts[i]
    } else {
        let hi = if slide || i + 1 == n { f64::INFINITY } else { ts[i + 1] };
        t.clamp(ts[i - 1], hi)
    };
    let t = if c.kind == MAP { t.min(1.0) } else { t };
    if i > 0 {
        if !slide && i + 1 < n {
            c.points[i + 1].dist = (ts[i + 1] - t).max(0.0) as f32;
        }
        c.points[i].dist = ((t - ts[i - 1]) as f32).max(0.0);
    }
    c.points[i].level = level.clamp(0.0, 1.0);
    done(c);
}

/// Adds a point at time `t` and `level` (after the last point before `t`); returns its index.
pub fn insert_point(c: &mut Curve, t: f64, level: f32) -> usize {
    let ts = times(c);
    let t = if c.kind == MAP { t.min(1.0) } else { t };
    let i = ts.iter().rposition(|&x| x <= t).map_or(1, |k| k + 1).max(1);
    let prev = ts[i - 1];
    let p = Point { dist: (t - prev).max(0.0) as f32, level: level.clamp(0.0, 1.0), ..Point::default() };
    if i < ts.len() {
        c.points[i].dist = (ts[i] - t).max(0.0) as f32;
    }
    c.points.insert(i, p);
    for m in [&mut c.decay, &mut c.loop_start, &mut c.sustain] {
        if *m >= i as i32 {
            *m += 1;
        }
    }
    done(c);
    i
}

/// Deletes point `i` (not the first, nor a map's last); the next point keeps its time.
pub fn delete_point(c: &mut Curve, i: usize) -> bool {
    let n = c.points.len();
    if i == 0 || i >= n || (c.kind == MAP && i + 1 == n) {
        return false;
    }
    if i + 1 < n {
        let d = c.points[i].dist + c.points[i + 1].dist;
        c.points[i + 1].dist = d;
    }
    c.points.remove(i);
    for m in [&mut c.decay, &mut c.loop_start, &mut c.sustain] {
        if *m == i as i32 {
            *m = -1;
        } else if *m > i as i32 {
            *m -= 1;
        }
    }
    done(c);
    true
}

pub fn set_tension(c: &mut Curve, i: usize, t: f32) {
    c.points[i].tension = t.clamp(-1.0, 1.0);
    done(c);
}

pub fn set_mode(c: &mut Curve, i: usize, mode: u8) {
    c.points[i].mode = mode;
    done(c);
}

/// Turns the loop start (`sustain` false) or the sustain point on at point `i`, or off when it is there.
pub fn toggle_marker(c: &mut Curve, i: usize, sustain: bool) {
    let m = if sustain { &mut c.sustain } else { &mut c.loop_start };
    *m = if *m == i as i32 { -1 } else { i as i32 };
    done(c);
}

/// The loop from the first point to the last (FL's patterns loop so).
pub fn make_all_loop(c: &mut Curve) {
    c.loop_start = 0;
    c.sustain = c.points.len() as i32 - 1;
    done(c);
}

pub fn flip(c: &mut Curve) {
    for p in c.points.iter_mut() {
        p.level = 1.0 - p.level;
    }
    done(c);
}

/// A flat curve at `level` over one unit (a map: from 0 to 1).
pub fn reset(c: &mut Curve, level: f32) {
    c.points = vec![Point { level, ..Point::default() }, Point { dist: 1.0, level, ..Point::default() }];
    (c.decay, c.loop_start, c.sustain) = (-1, -1, -1);
    done(c);
}

/// The curve tools that need no settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// Upside down.
    Flip,
    /// The lowest level to 0 and the highest to 1.
    Normalize,
    /// The points the curve does best without go.
    Decimate,
    /// Jumps get a short slope.
    Abrupt,
    /// Every segment in the Smooth mode.
    AllSmooth,
}

pub const TOOLS: [(&str, Tool); 5] = [
    ("Flip vertically", Tool::Flip),
    ("Normalize levels", Tool::Normalize),
    ("Decimate points", Tool::Decimate),
    ("Smooth up abrupt changes", Tool::Abrupt),
    ("Turn all points smooth", Tool::AllSmooth),
];

/// How far Decimate points may move the curve.
const TOLERANCE: f32 = 0.02;
/// The length Smooth up abrupt changes gives a jump.
const SLOPE: f32 = 0.04;

pub fn apply(c: &mut Curve, tool: Tool) {
    match tool {
        Tool::Flip => flip(c),
        Tool::Normalize => {
            let (lo, hi) = c.points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| (lo.min(p.level), hi.max(p.level)));
            if hi - lo > 1e-4 {
                for p in &mut c.points {
                    p.level = (p.level - lo) / (hi - lo);
                }
                done(c);
            }
        }
        Tool::Decimate => decimate(c, TOLERANCE),
        Tool::Abrupt => {
            for i in 1..c.points.len() {
                let p = c.points[i];
                if p.dist >= SLOPE || (p.level - c.points[i - 1].level).abs() < 1e-4 {
                    continue;
                }
                let more = SLOPE - p.dist;
                // The time comes from a neighbour, so the rest of the curve stays where it is.
                if i > 1 && c.points[i - 1].dist > more {
                    c.points[i - 1].dist -= more;
                } else if i + 1 < c.points.len() && c.points[i + 1].dist > more {
                    c.points[i + 1].dist -= more;
                } else if c.kind == MAP {
                    continue;
                }
                c.points[i].dist += more;
            }
            done(c);
        }
        Tool::AllSmooth => {
            for p in c.points.iter_mut().skip(1) {
                (p.mode, p.tension) = (10, 0.0);
            }
            done(c);
        }
    }
}

/// Scale levels: away from the middle (`by` over 1) or toward it.
pub fn scale(c: &mut Curve, by: f32) {
    for p in &mut c.points {
        p.level = (0.5 + (p.level - 0.5) * by).clamp(0.0, 1.0);
    }
    done(c);
}

/// A typed scale: "50%" is half.
pub fn parse_scale(text: &str) -> Option<f32> {
    text.trim().trim_end_matches('%').trim().parse::<f32>().ok().filter(|v| v.is_finite()).map(|v| (v / 100.0).clamp(-10.0, 10.0))
}

/// Takes out points, the least needed first, while a straight line between its neighbours passes within `tolerance`
/// of the one taken out. Points with a marker and bent segments stay.
pub fn decimate(c: &mut Curve, tolerance: f32) {
    // How far the line has moved from points already taken out counts too.
    let mut slack = vec![0.0f32; c.points.len()];
    loop {
        let n = c.points.len();
        let straight = |i: usize| c.points[i].tension == 0.0 && matches!(c.points[i].mode, 0 | 1);
        let least = (1..n.saturating_sub(1))
            .filter(|&i| ![c.decay, c.loop_start, c.sustain].contains(&(i as i32)) && straight(i) && straight(i + 1))
            .map(|i| {
                let (a, p, b) = (c.points[i - 1], c.points[i], c.points[i + 1]);
                let long = p.dist + b.dist;
                let line = if long > 0.0 { a.level + (b.level - a.level) * p.dist / long } else { b.level };
                let jump = if long > 0.0 && p.dist.min(b.dist) <= 0.0 { f32::INFINITY } else { 0.0 };
                (i, (line - p.level).abs() + slack[i].max(slack[i + 1]) + jump)
            })
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, off)) = least.filter(|l| l.1 <= tolerance) else { return done(c) };
        c.points[i + 1].dist += c.points[i].dist;
        c.points.remove(i);
        slack.remove(i);
        slack[i] = off;
        for m in [&mut c.decay, &mut c.loop_start, &mut c.sustain] {
            if *m > i as i32 {
                *m -= 1;
            }
        }
    }
}

/// Analyze audio file: the loudness of a sound over time (its loudest moment at 1) as the curve, one unit of time a
/// second; a curve without markers.
pub fn analyze(c: &mut Curve, l: &[f32], r: &[f32], rate: f32) -> bool {
    let n = l.len().min(r.len());
    let win = ((rate * 0.01) as usize).max(n / 1500).max(1);
    let keep = (-(win as f32 / rate) / 0.05).exp();
    let mut fall = 0.0f32;
    let v: Vec<f32> = l[..n]
        .chunks(win)
        .zip(r[..n].chunks(win))
        .map(|(l, r)| {
            fall = l.iter().chain(r).fold(0.0f32, |m, s| m.max(s.abs())).max(fall * keep);
            fall
        })
        .collect();
    let top = v.iter().copied().fold(0.0, f32::max);
    if top <= 0.0 || !top.is_finite() {
        return false;
    }
    let step = win as f32 / rate;
    c.points = v.iter().enumerate().map(|(i, x)| Point { dist: if i == 0 { 0.0 } else { step }, level: x / top, ..Point::default() }).collect();
    c.points.push(Point { dist: step, level: 0.0, ..Point::default() });
    (c.decay, c.loop_start, c.sustain) = (-1, -1, -1);
    decimate(c, 0.03);
    true
}

/// The modes a point's menu offers (the segment that ends on the point).
pub const POINT_MODES: [(&str, u8); 13] = [
    ("Hold", 2),
    ("Smooth", 10),
    ("Single curve", 0),
    ("Single curve 2", 7),
    ("Single curve 3", 11),
    ("Double curve", 1),
    ("Double curve 2", 8),
    ("Double curve 3", 12),
    ("Half sine", 9),
    ("Stairs", 3),
    ("Smooth stairs", 4),
    ("Pulse", 5),
    ("Wave", 6),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn map() -> Curve {
        let mut c = Curve::default_of(MAP);
        reset(&mut c, 0.5);
        c
    }

    #[test]
    fn points_move_add_and_go() {
        let mut c = map();
        let i = insert_point(&mut c, 0.25, 1.0);
        assert_eq!(i, 1);
        assert_eq!(times(&c), [0.0, 0.25, 1.0]);
        move_point(&mut c, 1, 0.75, 0.0, false);
        assert_eq!(times(&c), [0.0, 0.75, 1.0]);
        move_point(&mut c, 2, 0.5, 0.2, false);
        assert_eq!(times(&c)[2], 1.0, "a map's last point stays at 1");
        assert!(!delete_point(&mut c, 2));
        assert!(delete_point(&mut c, 1));
        assert_eq!(times(&c), [0.0, 1.0]);
        let mut e = Curve::default_of(crate::curve::ENVELOPE);
        reset(&mut e, 1.0);
        make_all_loop(&mut e);
        assert_eq!((e.loop_start, e.sustain), (0, 1));
        insert_point(&mut e, 0.5, 0.0);
        assert_eq!(e.sustain, 2);
    }

    #[test]
    fn the_tools() {
        let levels = |c: &Curve| c.points.iter().map(|p| p.level).collect::<Vec<_>>();
        let make = |v: &[(f32, f32)]| {
            let mut c = Curve::default_of(crate::curve::ENVELOPE);
            c.points = v.iter().map(|&(dist, level)| Point { dist, level, ..Point::default() }).collect();
            c.prepare();
            c
        };
        let mut c = make(&[(0.0, 0.25), (1.0, 0.75), (1.0, 0.5)]);
        apply(&mut c, Tool::Normalize);
        assert_eq!(levels(&c), [0.0, 1.0, 0.5]);
        scale(&mut c, 0.5);
        assert_eq!(levels(&c), [0.25, 0.75, 0.5]);
        // Points on a line go, the corner and the marked point stay.
        let mut c = make(&[(0.0, 0.0), (1.0, 0.5), (1.0, 1.0), (1.0, 0.5), (1.0, 0.0)]);
        c.sustain = 3;
        apply(&mut c, Tool::Decimate);
        assert_eq!((times(&c), levels(&c), c.sustain), (vec![0.0, 2.0, 3.0, 4.0], vec![0.0, 1.0, 0.5, 0.0], 2));
        // A jump becomes a slope and the curve keeps its length.
        let mut c = make(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)]);
        apply(&mut c, Tool::Decimate);
        assert_eq!(c.points.len(), 4, "a jump stays");
        apply(&mut c, Tool::Abrupt);
        assert!((c.points[2].dist - SLOPE).abs() < 1e-6 && (times(&c)[3] - 2.0).abs() < 1e-6);
        // Half a second at full level, then half a second at half level.
        let x: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.3).sin() * if i < 24_000 { 0.8 } else { 0.4 }).collect();
        assert!(analyze(&mut c, &x, &x, 48_000.0));
        let at = |t: f64| {
            let ts = times(&c);
            let i = ts.iter().position(|&x| x >= t).unwrap().max(1);
            segment_level(&c, i, (t - ts[i - 1]) / (ts[i] - ts[i - 1]))
        };
        assert!((at(0.3) - 1.0).abs() < 0.06 && (at(0.8) - 0.5).abs() < 0.06 && c.points.len() < 20, "{:?}", c.points);
        assert!(!analyze(&mut c, &[0.0; 100], &[0.0; 100], 48_000.0));
    }
}
