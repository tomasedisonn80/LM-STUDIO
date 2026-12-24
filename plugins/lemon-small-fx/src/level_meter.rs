// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Level Meter: a large peak meter in decibels, in the manner of Fruity dB Meter.

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_theme::design::lemon as brand;
use os_theme::Color;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, AFTER, FRAMES};
use crate::page::{effect, Part};
use crate::planar::Through;
use crate::Control;

const RANGES: [f32; 3] = [24.0, 48.0, 72.0];
/// The byte after the settings, which the button turns over and the picture watches.
const RESET: usize = 4 * (1 + KNOBS.len());
/// Above this many dB the meter turns orange.
const HOT: f32 = -6.0;
const TOP: f32 = 6.0;
const ORANGE: Color = Color::rgb(0xff8c32);

const KNOBS: [Knob; 3] = [
    choice("range", "Range", "RANGE", &["24 dB", "48 dB", "72 dB"], 1),
    choice("hold", "Peak hold", "HOLD", &["Off", "2 s", "Forever"], 2),
    knob("fall", "Fall", "FALL", (6, 120), 24, Unit::Linear(1.0, 0, " dB/s")),
];

effect!(LemonLevelMeter, LevelMeterKind, "lemon-level-meter", b"LemonStudioLvlMt", [Utility], Analyzer,
    "Lemon Level Meter", "LEVEL METER", "Lemon Studio's large peak meter", KNOBS,
    page 560.0 [
        Part::Picture("PEAK LEVEL", "level", 528.0, 150.0, level), Part::Row, Part::Knobs("DISPLAY", 3),
        Part::Own("PEAKS", 130.0, 78.0, &[Control::Button { id: "reset", rect: Rect::new(15.0, 26.0, 100.0, 26.0), caption: "RESET", help: "Forget the held peaks", on: |_| false, act: reset }]),
    ],
    sound |_, _| Through,
    with { rings: true }
);

fn reset(raw: &[u8], _: &[i32]) -> Option<Vec<u8>> {
    let mut b = raw.to_vec();
    b.resize(RESET + 1, 0);
    b[RESET] ^= 1;
    Some(b)
}

/// What the meter remembers: frames heard, the reset it saw, then level, held peak and the peak's age for each side.
type Kept = [f32; 8];

/// Moves the meter on by `dt` seconds with new peaks, in dB.
fn go(k: &mut Kept, peaks: [f32; 2], dt: f32, v: &[i32], reset: u8) {
    let anew = k[1] != f32::from(reset);
    k[1] = f32::from(reset);
    for (side, peak) in peaks.into_iter().enumerate() {
        let s = &mut k[2 + 3 * side..][..3];
        s[0] = peak.max(s[0] - v[2] as f32 * dt).max(-120.0);
        s[2] += dt;
        if anew || peak >= s[1] || v[1] == 0 || (v[1] == 1 && s[2] > 2.0) {
            (s[1], s[2]) = (s[0], 0.0);
        }
    }
}

fn level(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let reset = live.raw.get(RESET).copied().unwrap_or(0);
    let kept = live.remember(|m| {
        if m.len() != 8 {
            *m = vec![(live.heard[AFTER] % (1 << 22)) as f32, f32::from(reset), -120.0, -120.0, 0.0, -120.0, -120.0, 0.0];
        }
        // The low bits of the count are enough for the way since the last painting.
        let now = (live.heard[AFTER] % (1 << 22)) as f32;
        let mut new = (now - m[0]).rem_euclid((1 << 22) as f32) as usize;
        if new > FRAMES {
            new = FRAMES;
        }
        m[0] = now;
        let db = |x: f32| 20.0 * x.max(1e-6).log10();
        let mut k: Kept = [0.0; 8];
        k.copy_from_slice(m);
        go(&mut k, live.peaks(AFTER, new).map(db), new as f32 / live.rate.max(1.0), v, reset);
        m.copy_from_slice(&k);
        k
    });
    let floor = -RANGES[v[0].clamp(0, 2) as usize];
    let (x0, x1) = (r.x + 26.0, r.right() - 74.0);
    let at = |db: f32| x0 + (x1 - x0) * ((db - floor) / (TOP - floor)).clamp(0.0, 1.0);
    for side in 0..2 {
        let [now, held, _] = kept[2 + 3 * side..][..3] else { return };
        let bar = Rect::span(x0, x1, r.y + 12.0 + 58.0 * side as f32, r.y + 58.0 + 58.0 * side as f32);
        c.text(Font::new(13), r.x + 9.0, bar.cy() - 9.0, plug::DIM, ["L", "R"][side]);
        c.fill_rrect(bar, 3.0, plug::TRACK);
        let hot = at(HOT);
        let end = at(now);
        if now > floor {
            c.fill_rect(Rect::span(bar.x, end.min(hot), bar.y, bar.bottom()), brand::MAIN);
            if end > hot {
                c.fill_rect(Rect::span(hot, end, bar.y, bar.bottom()), ORANGE);
            }
        }
        let ink = if held > HOT { ORANGE } else { brand::TEXT };
        if held > floor {
            c.fill_rect(Rect::new(at(held).round() - 1.0, bar.y, 2.0, bar.h), ink);
        }
        let text = if held <= -119.0 { "-inf".into() } else { format!("{held:.1}") };
        c.text(Font::new(18), x1 + 10.0, bar.cy() - 12.0, ink, &text);
    }
    let step = (-floor / 8.0) as i32;
    for db in (floor as i32..=TOP as i32).step_by(step as usize) {
        let x = at(db as f32).round();
        c.fill_rect(Rect::new(x, r.bottom() - 22.0, 1.0, 5.0), plug::TICK);
        c.text_center(Font::new(9), Rect::new(x - 16.0, r.bottom() - 16.0, 32.0, 12.0), plug::DIM, &db.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_is_held_until_it_is_reset() {
        let mut v = [1, 2, 24];
        let mut k: Kept = [0.0, 0.0, -120.0, -120.0, 0.0, -120.0, -120.0, 0.0];
        go(&mut k, [-3.0, -9.0], 0.1, &v, 0);
        for _ in 0..10 {
            go(&mut k, [-90.0; 2], 0.1, &v, 0);
        }
        assert!((k[2] + 27.0).abs() < 0.01 && k[3] == -3.0 && k[6] == -9.0);
        go(&mut k, [-90.0; 2], 0.0, &v, 1);
        assert!((k[3] + 27.0).abs() < 0.01);
        // After two seconds, when it is not to be held for good.
        v[1] = 1;
        go(&mut k, [0.0; 2], 0.0, &v, 1);
        (0..19).for_each(|_| go(&mut k, [-90.0; 2], 0.1, &v, 1));
        assert_eq!(k[3], 0.0);
        (0..3).for_each(|_| go(&mut k, [-90.0; 2], 0.1, &v, 1));
        assert!(k[3] < -40.0);
    }
}
