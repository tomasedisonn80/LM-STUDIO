// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Multiband Delay: sixteen bands with their own delay, level and place, in the manner of Multiband Delay. The
//! sound is `os_engine::effects::multiband_delay`.

use std::time::{SystemTime, UNIX_EPOCH};

use nih_plug::prelude::*;
use os_engine::effects::multiband_delay::{self as dsp, rest, Curves, MultibandDelay, BANDS, BANKS, FULL, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::page::{effect, Part};
use crate::planar::draw_line;
use crate::{view, Control, Stroke};

effect!(LemonMultibandDelay, MultibandDelayKind, "lemon-multiband-delay", b"LemonStudioMbDly", [Delay], Delay,
    "Lemon Multiband Delay", "MULTIBAND DELAY", "Lemon Studio's delay of sixteen bands", KNOBS,
    page 640.0 [
        Part::Own("BANDS", 624.0, 244.0, &[
            Control::Graph { id: "switches", rect: Rect::new(8.0, 8.0, 608.0, 14.0), help: "Click a band to turn it off, to lock it, and back on", draw: switches, edit: switched },
            Control::Graph { id: "bands", rect: Rect::new(8.0, 28.0, 608.0, 180.0), help: "Draw the bands' delays, levels or places; right-click resets a band", draw, edit },
            Control::Button { id: "random", rect: Rect::new(8.0, 214.0, 72.0, 22.0), caption: "RANDOM", help: "A random curve", on: |_| false, act: random },
            Control::Button { id: "reset", rect: Rect::new(86.0, 214.0, 72.0, 22.0), caption: "RESET", help: "Reset the curve shown", on: |_| false, act: reset },
            Control::Button {
                id: "between",
                rect: Rect::new(164.0, 214.0, 132.0, 22.0),
                caption: "INTERPOLATE 1 TO 8",
                help: "Make banks 2 to 7 the steps from bank 1 to bank 8",
                on: |_| false,
                act: between,
            },
        ]), Part::Row,
        Part::Knobs("TIME", 5), Part::Row,
        Part::Knobs("ECHOES", 4), Part::Row,
        Part::Knobs("OUTPUT", 4), Part::Row, Part::Knobs("EDIT", 3),
    ],
    sound |rate, v| MultibandDelay::new(rate, v, &[]),
    with { rings: true, version: Some(dsp::VERSION), blank: Some(dsp::default_state) }
);

fn changed(raw: &[u8], v: &[i32], f: impl FnOnce(usize, &mut [i16; BANDS])) -> Option<Vec<u8>> {
    let mut c = Curves::of(raw);
    let kind = v[dsp::SHOW] as usize;
    let mut curve = *c.banks.get(v[dsp::BANK] as usize)?.get(kind)?;
    f(kind, &mut curve);
    for (b, new) in curve.into_iter().enumerate() {
        // A locked band keeps its value.
        if c.on[b] != 2 {
            c.banks[v[dsp::BANK] as usize][kind][b] = new.clamp(0, FULL);
        }
    }
    Some(c.written(raw))
}

fn random(raw: &[u8], v: &[i32]) -> Option<Vec<u8>> {
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |t| t.subsec_nanos());
    changed(raw, v, |_, c| {
        for v in c {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *v = ((seed >> 16) % 1001) as i16;
        }
    })
}

fn reset(raw: &[u8], v: &[i32]) -> Option<Vec<u8>> {
    changed(raw, v, |kind, c| *c = [rest(kind); BANDS])
}

fn between(raw: &[u8], v: &[i32]) -> Option<Vec<u8>> {
    let mut c = Curves::of(raw);
    let kind = v[dsp::SHOW] as usize;
    let (a, b) = (c.banks[0][kind], c.banks[BANKS - 1][kind]);
    for bank in 1..BANKS - 1 {
        let t = bank as f32 / (BANKS - 1) as f32;
        c.banks[bank][kind] = std::array::from_fn(|k| (f32::from(a[k]) + f32::from(b[k] - a[k]) * t).round() as i16);
    }
    Some(c.written(raw))
}

fn band(x: f32) -> usize {
    ((x * BANDS as f32) as usize).min(BANDS - 1)
}

fn cell(r: Rect, k: usize) -> Rect {
    let w = r.w / BANDS as f32;
    Rect::new(r.x + k as f32 * w + 2.0, r.y + 2.0, w - 4.0, r.h - 4.0)
}

fn switches(c: &mut Canvas, r: Rect, raw: &[u8], _: &[i32], _: Option<(f32, f32)>) {
    for (k, on) in Curves::of(raw).on.into_iter().enumerate() {
        let ink = [plug::TRACK, brand::MAIN, plug::DIM][usize::from(on.min(2))];
        c.fill_rrect(cell(r, k), 3.0, ink);
    }
}

fn switched(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    if !s.first {
        return None;
    }
    let mut c = Curves::of(raw);
    let on = &mut c.on[band(s.to.0)];
    // On, off, locked, on.
    *on = [2, 0, 1][usize::from((*on).min(2))];
    Some(c.written(raw))
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    let curves = Curves::of(raw);
    let (bank, kind) = (v[dsp::BANK] as usize, v[dsp::SHOW] as usize);
    view::graph_grid(c, r, &[], &[0.0, 0.25, 0.5, 0.75, 1.0]);
    let over = mouse.map(|(x, _)| band(x));
    let from = if kind == dsp::PAN { 0.5 } else { 0.0 };
    for (k, &value) in curves.banks[bank][kind].iter().enumerate() {
        let bar = cell(r, k);
        let (a, b) = (view::graph_xy(r, (0.0, from)).1, view::graph_xy(r, (0.0, f32::from(value) / f32::from(FULL))).1);
        let ink = if curves.on[k] == 0 { plug::TRACK } else if over == Some(k) { brand::MAIN } else { brand::MAIN.with_alpha(180) };
        c.fill_rect(Rect::span(bar.x, bar.right(), a.min(b) - 1.0, a.max(b) + 1.0), ink);
    }
    // What plays between the banks.
    let plays = curves.shape(kind, KNOBS[dsp::MORPH].value(v[dsp::MORPH]) as f32);
    view::graph_line(c, r, brand::TEXT.with_alpha(120), |x| plays[band(x)]);
}

/// The pencil holds the band it was put on, the line runs from where it started, the curve follows the pointer.
fn edit(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    if s.first {
        s.held = band(s.from.0) * 10000 + (s.from.1 * 1000.0).round() as usize;
    }
    let (k, y) = (s.held / 10000, (s.held % 10000) as f32 / 1000.0);
    let middle = |k: usize| k as f32 / (BANDS - 1) as f32;
    changed(raw, v, |kind, c| {
        let of = |y: f32| if s.right { rest(kind) } else { (y * f32::from(FULL)).round() as i16 };
        match v[dsp::TOOL] {
            0 => c[k] = of(s.to.1),
            1 => draw_line(c, (middle(k), y), (middle(band(s.to.0)), s.to.1), of),
            _ => draw_line(c, (middle(band(s.from.0)), s.from.1), (middle(band(s.to.0)), s.to.1), of),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bands_are_drawn_locked_and_filled_in_between_banks() {
        let mut v = os_engine::effects::knob::starts(&KNOBS);
        let mut s = Stroke { from: (0.01, 1.0), to: (0.99, 1.0), first: true, right: false, held: 0, ..Default::default() };
        // On to off to locked, then drawn over.
        let click = |raw: &[u8]| switched(raw, &v, &mut Stroke { to: (0.01, 0.5), ..s }).unwrap();
        let mut raw = click(&click(&dsp::default_state()));
        assert_eq!(Curves::of(&raw).on[0], 2);
        v[dsp::BANK] = 7;
        raw = edit(&raw, &v, &mut s).unwrap();
        let c = Curves::of(&between(&raw, &v).unwrap());
        assert_eq!(c.banks[7][dsp::DELAY][0], 0);
        assert_eq!([c.banks[7][dsp::DELAY][5], c.banks[3][dsp::DELAY][5]], [1000, 429]);
        assert_eq!(Curves::of(&reset(&raw, &v).unwrap()).banks[7][dsp::DELAY], [0; BANDS]);
    }
}
