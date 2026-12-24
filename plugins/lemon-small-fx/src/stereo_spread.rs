// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Stereo Spread: a mono-compatible stereo widener, in the manner of Spreader. The sound is
//! `os_engine::effects::stereo_spread`.

use nih_plug::prelude::*;
use os_engine::effects::stereo_spread::{StereoSpread, KNOBS, POST, PRE};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Color, Font, Rect};

use crate::live::{Live, AFTER, BEFORE};
use crate::page::{effect, Part};
use crate::params::whole_byte;

effect!(LemonStereoSpread, StereoSpreadKind, "lemon-stereo-spread", b"LemonStudioSprea", [Utility], Spatial,
    "Lemon Stereo Spread", "STEREO SPREAD", "Lemon Studio's mono-compatible stereo widener", KNOBS,
    page 440.0 [
        Part::Picture("SCOPE", "scope", 408.0, 180.0, scope), Part::Row,
        Part::Knobs("STEREO", 5), Part::Row, Part::Knobs("DISPLAY", 2),
    ],
    sound StereoSpread::new,
    // After the switch come the theme's number and the two switches of the display, a byte each.
    with { version: Some(65539), fields: &[0, 1, 2, 3, 4, whole_byte(24), whole_byte(25)], tail: &[0, 0, 0, 0, 1, 1] }
);

/// How alike the two sides are (-1 to 1), and where their power lies (0 left, 1 right).
fn phase_and_balance(live: &Live, which: usize) -> (f32, f32) {
    let (mut lr, mut ll, mut rr) = (0.0, 1e-12, 1e-12);
    for [l, r] in live.last(which, 4096) {
        (lr, ll, rr) = (lr + l * r, ll + l * l, rr + r * r);
    }
    (lr / (ll * rr).sqrt(), rr / (ll + rr))
}

/// The sound turned by 45 degrees (mono is upright), with the phase meters and the balance's dot.
fn scope(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let (cx, foot, size) = (r.x + 120.0, r.bottom() - 16.0, r.h - 34.0);
    let input = Color { a: 90, ..brand::TEXT };
    for side in [-1.0, 1.0] {
        c.polyline(&[(cx, foot), (cx + side * size * 0.7, foot - size * 0.7)], 1.0, plug::TRACK);
    }
    for (which, on, ink) in [(BEFORE, v[PRE], input), (AFTER, v[POST], brand::MAIN)] {
        if on == 0 {
            continue;
        }
        for [l, r] in live.last(which, 6000).step_by(4) {
            let (x, y) = ((r - l) * 0.707, (l + r).abs() * 0.707);
            let (x, y) = (if l + r < 0.0 { -x } else { x }, y);
            let k = size / (x.hypot(y)).max(1.0);
            c.fill_rect(Rect::new(cx + x * k - 0.5, foot - y * k - 0.5, 1.5, 1.5), ink);
        }
    }
    let (_, balance) = phase_and_balance(live, AFTER);
    let (s, k) = ((balance - 0.5) * std::f32::consts::FRAC_PI_2).sin_cos();
    c.fill_rrect(Rect::new(cx + s * (size + 6.0) - 3.0, foot - k * (size + 6.0) - 3.0, 6.0, 6.0), 3.0, brand::MAIN);
    let lane = Rect::new(r.x + 270.0, r.y, 120.0, 6.0);
    for (which, y, name) in [(BEFORE, 60.0, "Input phase"), (AFTER, 110.0, "Output phase")] {
        let (phase, _) = phase_and_balance(live, which);
        c.text(Font::new(11), lane.x, r.y + y - 18.0, brand::TEXT, &format!("{name} {:+.2}", phase + 0.0));
        c.fill_rrect(Rect::new(lane.x, r.y + y, lane.w, lane.h), 3.0, plug::TRACK);
        let at = lane.x + (phase + 1.0) / 2.0 * lane.w;
        let mid = lane.x + lane.w / 2.0;
        c.fill_rect(Rect::span(at.min(mid), at.max(mid) + 1.0, r.y + y, r.y + y + lane.h), brand::MAIN);
    }
}
