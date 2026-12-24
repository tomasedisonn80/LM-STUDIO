// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Classic Vocoder: the left side of the sound shapes the right one, in the manner of Fruity Vocoder. The sound
//! is `os_engine::effects::classic_vocoder`.

use nih_plug::prelude::*;
use os_engine::effects::classic_vocoder::{self as dsp, Bands, ClassicVocoder, COUNTS, KNOBS, STAGES};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::{Control, Stroke};

effect!(LemonClassicVocoder, ClassicVocoderKind, "lemon-classic-vocoder", b"LemonStudioClVoc", [Filter], Modulation,
    "Lemon Classic Vocoder", "CLASSIC VOCODER", "Lemon Studio's vocoder of the left side over the right", KNOBS,
    page 600.0 [
        Part::Own("BANDS", 584.0, 190.0, &[
            Control::Graph { id: "levels", rect: Rect::new(8.0, 8.0, 568.0, 142.0), help: "Draw the bands' levels; right-click resets a band", draw, edit },
            Control::Button { id: "fewer", rect: Rect::new(8.0, 158.0, 84.0, 22.0), caption: "FEWER BANDS", help: "Half as many bands", on: |_| false, act: |raw, _| count(raw, -1) },
            Control::Button { id: "more", rect: Rect::new(98.0, 158.0, 84.0, 22.0), caption: "MORE BANDS", help: "Twice as many bands", on: |_| false, act: |raw, _| count(raw, 1) },
            Control::Button { id: "order", rect: Rect::new(188.0, 158.0, 84.0, 22.0), caption: "FILTER ORDER", help: "Steeper edges of the bands, back to the softest after the steepest", on: |_| false, act: order },
            Control::Button {
                id: "swap",
                rect: Rect::new(278.0, 158.0, 84.0, 22.0),
                caption: "SWAP L AND R",
                help: "Lit: the right side is the modulator and the left the carrier",
                on: |raw| Bands::of(raw).is_some_and(|b| b.swapped),
                act: |raw, _| changed(raw, |b| b.swapped = !b.swapped),
            },
        ]), Part::Row,
        Part::Picture("MODULATOR", "envelopes", 568.0, 46.0, envelopes), Part::Row,
        Part::Knobs("FREQ", 6), Part::Row,
        Part::Knobs("ENV", 3), Part::Knobs("MIX", 3),
    ],
    sound |rate, v| ClassicVocoder::new(rate, v, &[]),
    with { version: None, locate: Some(dsp::settings_at), blank: Some(dsp::default_state) }
);

fn changed(raw: &[u8], f: impl FnOnce(&mut Bands)) -> Option<Vec<u8>> {
    let mut b = Bands::of(raw)?;
    f(&mut b);
    Some(b.written(raw))
}

fn count(raw: &[u8], step: i32) -> Option<Vec<u8>> {
    let n = Bands::of(raw)?.levels.len();
    let to = if step > 0 { COUNTS.into_iter().find(|c| *c > n) } else { COUNTS.into_iter().rev().find(|c| *c < n) };
    to.and_then(|to| changed(raw, |b| *b = b.resized(to)))
}

fn order(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    changed(raw, |b| b.order = (b.order + 1) % STAGES)
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], _: &[i32], mouse: Option<(f32, f32)>) {
    let Some(b) = Bands::of(raw) else { return };
    let n = b.levels.len();
    let w = (r.w - 12.0) / n as f32;
    let over = mouse.map(|(x, _)| band(x, n));
    for (k, level) in b.levels.iter().enumerate() {
        let h = (r.h - 24.0) * level.clamp(0.0, 1.0);
        let ink = if over == Some(k) { brand::MAIN } else { brand::MAIN.with_alpha(180) };
        c.fill_rect(Rect::new(r.x + 6.0 + k as f32 * w, r.bottom() - 6.0 - h, (w - 1.0).max(1.0), h.max(1.0)), ink);
    }
    let text = format!("{n} bands, filter order {}", 2 * (b.order + 1));
    c.text(os_ui::Font::new(11), r.x + 8.0, r.y + 3.0, brand::TEXT, &text);
}

fn band(x: f32, n: usize) -> usize {
    ((x * n as f32) as usize).min(n - 1)
}

fn edit(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    changed(raw, |b| {
        let n = b.levels.len();
        let (from, to) = (band(s.from.0, n), band(s.to.0, n));
        for k in from.min(to)..=from.max(to) {
            let t = if from == to { 1.0 } else { (k as f32 - from as f32) / (to as f32 - from as f32) };
            b.levels[k] = if s.right { 1.0 } else { (s.from.1 + (s.to.1 - s.from.1) * t).clamp(0.0, 1.0) };
        }
    })
}

/// The levels heard in the modulator, from its lowest band to its highest.
fn envelopes(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    let w = (r.w - 12.0) / live.values.len() as f32;
    for (k, x) in live.values.iter().enumerate() {
        let h = ((20.0 * x.max(1e-5).log10() + 60.0) / 60.0).clamp(0.0, 1.0) * (r.h - 10.0);
        c.fill_rect(Rect::new(r.x + 6.0 + k as f32 * w, r.bottom() - 5.0 - h, w - 2.0, h.max(1.0)), plug::DIM);
    }
}
