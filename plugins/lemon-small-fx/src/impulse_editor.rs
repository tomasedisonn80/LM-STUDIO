// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Convolver's impulse editor: the impulse's waveform, the part of it that is played, and its three envelopes,
//! after the public manual of Fruity Convolver. What the edits do is `os_engine::effects::impulse_edit`.

use os_engine::effects::convolver as dsp;
use os_engine::effects::impulse_edit::{self as edits, Edits, Point};
use os_theme::design::lemon::MAIN;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::waves::{Got, Peaks, Store};
use crate::{view, Stroke};

static PICTURES: Store<Peaks> = Store::new(|name| {
    let ([l, r], _) = dsp::picture(name)?;
    Some(Peaks::new(&l, &r))
});

const FONT: Font = Font::new(11);

// What a stroke holds.
const FROM: usize = 0;
const TO: usize = 1;
const POINT: usize = 1000;
const BEND: usize = 2000;
const NOTHING: usize = usize::MAX;

/// The place and height of the handle that bends the line after a point.
fn handle(points: &[Point], k: usize) -> Option<(f32, f32)> {
    let x = 0.5 * (points[k].x + points.get(k + 1)?.x);
    Some((x, edits::value(points, x)))
}

pub fn draw(c: &mut Canvas, r: Rect, raw: &[u8], _: &[i32], window: (f32, f32), mouse: Option<(f32, f32)>) {
    let impulse = dsp::impulse_of(raw);
    let say = |c: &mut Canvas, s: &str| {
        let lh = c.line_height(FONT);
        c.text_center(FONT, Rect::new(r.x, (r.cy() - lh / 2.0).round(), r.w, lh), plug::DIM, os_ui::lang::t(s));
    };
    if [dsp::EQUALIZER, ""].contains(&impulse.as_str()) {
        return say(c, "Choose an impulse to edit it here");
    }
    let peaks = match PICTURES.get(&impulse) {
        Got::Here(p) => p,
        Got::Loading => return say(c, "Loading..."),
        Got::Missing => return say(c, "This file cannot be read"),
    };
    let e = dsp::edits_of(raw);
    let points = &e.envelopes[e.shown];
    view::graph_grid(c, r, &[], &[0.0, 0.5, 1.0]);
    let volume = &e.envelopes[edits::VOLUME];
    let col = |x: f32| if x >= e.from && x <= e.to { plug::DIM } else { plug::TRACK };
    view::waveform(c, r, window, col, |a, b| {
        let (low, high) = peaks.between(a, b);
        let g = 2.0 * edits::value(volume, a);
        (low * g, high * g)
    });
    // The part played, with a flag at either end.
    for (x, side) in [(e.from, 1.0), (e.to, -1.0)] {
        if let Some(x) = view::wave_x(r, window, x) {
            c.fill_rect(Rect::new(x.round() - 0.5, r.y + 4.0, 1.0, r.h - 8.0), os_theme::design::lemon::TEXT);
            c.fill_rect(Rect::span(x.min(x + 8.0 * side), x.max(x + 8.0 * side), r.y + 4.0, r.y + 11.0), os_theme::design::lemon::TEXT);
        }
    }
    view::graph_line(c, r, MAIN, |x| edits::value(points, window.0 + x * (window.1 - window.0)));
    let near = |x: f32, y: f32| {
        mouse.is_some_and(|m| (m.0 - x).abs() < 6.0 / r.w * (window.1 - window.0) && (m.1 - y).abs() < 6.0 / r.h)
    };
    for (k, p) in points.iter().enumerate() {
        if let Some(x) = view::wave_x(r, window, p.x) {
            let y = view::graph_xy(r, (0.0, p.y)).1;
            let size = if near(p.x, p.y) { 5.0 } else { 3.5 };
            c.fill_rrect(Rect::new(x - size, y - size, 2.0 * size, 2.0 * size), size, MAIN);
        }
        if let Some((hx, hy)) = handle(points, k)
            && let Some(x) = view::wave_x(r, window, hx)
        {
            let y = view::graph_xy(r, (0.0, hy)).1;
            c.fill_rrect(Rect::new(x - 3.0, y - 3.0, 6.0, 6.0), 3.0, MAIN);
            c.fill_rrect(Rect::new(x - 2.0, y - 2.0, 4.0, 4.0), 2.0, plug::WELL);
        }
    }
}

/// What the pointer is on: a point, the bend after one, an end of the part played.
fn under(e: &Edits, s: &Stroke) -> usize {
    let points = &e.envelopes[e.shown];
    let on = |x: f32, y: f32| (x - s.to.0).abs() <= s.near.0 && (y - s.to.1).abs() <= 1.4 * s.near.1;
    let nearest = |a: f32, b: f32| (a - s.to.0).abs() < (b - s.to.0).abs();
    if let Some(k) = points.iter().position(|p| on(p.x, p.y)) {
        POINT + k
    } else if let Some(k) = (0..points.len()).find(|&k| handle(points, k).is_some_and(|(x, y)| on(x, y))) {
        BEND + k
    } else if (e.from - s.to.0).abs().min((e.to - s.to.0).abs()) > s.near.0 {
        NOTHING
    } else if nearest(e.from, e.to) {
        FROM
    } else {
        TO
    }
}

/// Left moves what is under the pointer; right (or Ctrl or a double click) puts a point there, or takes one away.
pub fn edit(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    if [dsp::EQUALIZER, ""].contains(&dsp::impulse_of(raw).as_str()) {
        return None;
    }
    let mut e = dsp::edits_of(raw);
    let shown = e.shown;
    if s.first {
        s.held = under(&e, s);
        let points = &mut e.envelopes[shown];
        if s.right || s.add {
            if (POINT..BEND).contains(&s.held) {
                if s.right {
                    points.remove(s.held - POINT);
                    s.held = NOTHING;
                    return Some(dsp::with_edits(raw, &e));
                }
            } else if points.len() < edits::MOST {
                let k = points.partition_point(|p| p.x <= s.to.0);
                points.insert(k, Point { x: s.to.0, y: s.to.1, bend: 0.0 });
                s.held = POINT + k;
            }
        }
    }
    let (x, y) = s.to;
    match s.held {
        FROM => e.from = x.min(e.to - edits::SHORTEST).max(0.0),
        TO => e.to = x.max(e.from + edits::SHORTEST).min(1.0),
        NOTHING => return None,
        k if k >= BEND => {
            let points = &mut e.envelopes[shown];
            let k = k - BEND;
            points[k].bend = edits::bend_through(points.get(k)?.y, points.get(k + 1)?.y, y);
        }
        k => {
            let points = &mut e.envelopes[shown];
            let k = k - POINT;
            let low = if k > 0 { points[k - 1].x } else { 0.0 };
            let high = points.get(k + 1).map_or(1.0, |p| p.x);
            let p = points.get_mut(k)?;
            // The middle, which changes nothing, holds on to it.
            (p.x, p.y) = (x.clamp(low, high), if (y - 0.5).abs() < 0.5 * s.near.1 { 0.5 } else { y });
        }
    }
    Some(dsp::with_edits(raw, &e))
}

pub fn shows(raw: &[u8], envelope: usize) -> bool {
    dsp::edits_of(raw).shown == envelope
}

fn changed(raw: &[u8], f: impl FnOnce(&mut Edits)) -> Option<Vec<u8>> {
    let mut e = dsp::edits_of(raw);
    f(&mut e);
    Some(dsp::with_edits(raw, &e))
}

pub fn show(raw: &[u8], envelope: usize) -> Option<Vec<u8>> {
    changed(raw, |e| e.shown = envelope)
}

/// Keeps what is louder than -60 dB of the loudest.
pub fn trim(raw: &[u8]) -> Option<Vec<u8>> {
    let (from, to) = PICTURES.wait(&dsp::impulse_of(raw))?.heard(1e-3)?;
    (to - from >= edits::SHORTEST).then(|| changed(raw, |e| (e.from, e.to) = (from, to)))?
}

/// A fade over the first (`into`) or the last quarter of the part played. The rest of the volume's points stay.
pub fn fade(raw: &[u8], into: bool) -> Option<Vec<u8>> {
    changed(raw, |e| {
        e.shown = edits::VOLUME;
        let quarter = 0.25 * (e.to - e.from);
        let (a, b) = if into { (e.from, e.from + quarter) } else { (e.to - quarter, e.to) };
        let points = &mut e.envelopes[edits::VOLUME];
        let whole = edits::value(points, if into { b } else { a });
        points.retain(|p| p.x < a || p.x > b);
        points.truncate(edits::MOST - 2);
        points.push(Point { x: a, y: if into { 0.0 } else { whole }, bend: 0.0 });
        points.push(Point { x: b, y: if into { whole } else { 0.0 }, bend: 0.0 });
        points.sort_by(|p, q| p.x.total_cmp(&q.x));
    })
}

/// The envelope shown goes back to nothing; when it has no points, so does the rest.
pub fn reset(raw: &[u8]) -> Option<Vec<u8>> {
    changed(raw, |e| {
        let shown = e.shown;
        if e.envelopes[shown].is_empty() {
            *e = Edits { shown, ..Default::default() };
        } else {
            e.envelopes[shown].clear();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(raw: &[u8], right: bool, path: &[(f32, f32)]) -> Vec<u8> {
        let mut s = Stroke { from: path[0], first: true, right, near: (0.01, 0.03), held: NOTHING, ..Default::default() };
        let mut raw = raw.to_vec();
        for &p in path {
            s.to = p;
            raw = edit(&raw, &[], &mut s).unwrap_or(raw);
            (s.first, s.from) = (false, p);
        }
        raw
    }

    #[test]
    fn points_and_ends_are_moved_with_the_mouse() {
        let raw = dsp::default_state();
        // Nothing is under the pointer.
        assert_eq!(stroke(&raw, false, &[(0.4, 0.5), (0.6, 0.9)]), raw);
        let raw = stroke(&raw, true, &[(0.2, 0.8), (0.25, 0.9)]);
        let raw = stroke(&raw, true, &[(0.75, 0.1)]);
        let e = dsp::edits_of(&raw);
        assert_eq!(e.envelopes[edits::VOLUME].iter().map(|p| (p.x, p.y)).collect::<Vec<_>>(), [(0.25, 0.9), (0.75, 0.1)]);
        // Its line is bent at the middle, where it is half as high.
        let bent = dsp::edits_of(&stroke(&raw, false, &[(0.5, 0.5), (0.5, 0.7)]));
        assert!((edits::value(&bent.envelopes[0], 0.5) - 0.7).abs() < 0.01);
        // A point stops at its neighbour, and a right click takes it away.
        let past = dsp::edits_of(&stroke(&raw, false, &[(0.25, 0.9), (0.9, 0.9)]));
        assert_eq!(past.envelopes[0][0].x, 0.75);
        assert_eq!(dsp::edits_of(&stroke(&raw, true, &[(0.25, 0.9)])).envelopes[0].len(), 1);
        // The ends of the part played do not cross.
        let raw = stroke(&raw, false, &[(0.0, 0.2), (0.3, 0.2)]);
        let raw = stroke(&raw, false, &[(1.0, 0.2), (0.1, 0.2)]);
        let e = dsp::edits_of(&raw);
        assert!(e.from == 0.3 && (e.to - 0.301).abs() < 1e-5, "{e:?}");
        assert_eq!(dsp::impulse_of(&raw), dsp::HALL);
    }

    #[test]
    fn the_buttons_fade_trim_and_reset() {
        let raw = fade(&fade(&dsp::default_state(), true).unwrap(), false).unwrap();
        let of = |raw: &[u8], x| edits::value(&dsp::edits_of(raw).envelopes[0], x);
        assert!(of(&raw, 0.0) == 0.0 && of(&raw, 0.5) == 0.5 && of(&raw, 1.0) == 0.0);
        let raw = trim(&show(&raw, edits::PAN).unwrap()).unwrap();
        let e = dsp::edits_of(&raw);
        // The hall starts after 22 ms and ends at 1.2 times its 60 dB time.
        assert!(e.from > 0.005 && e.from < 0.02 && e.to < 0.95 && shows(&raw, edits::PAN), "{e:?}");
        assert_eq!(dsp::edits_of(&reset(&raw).unwrap()), Edits { shown: edits::PAN, ..Default::default() });
    }
}
