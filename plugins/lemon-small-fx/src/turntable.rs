// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Turntable: a sample on a platter to scratch. The sound is `os_engine::effects::turntable`.

use std::path::Path;

use nih_plug::prelude::*;
use os_engine::effects::turntable::{self as dsp, Turntable, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::Control;

effect!(LemonTurntable, TurntableKind, "lemon-turntable", b"LemonStudioTurnT", [Utility], Tools,
    "Lemon Turntable", "TURNTABLE", "Lemon Studio's sample scratcher", KNOBS,
    page 500.0 [
        Part::Own("RECORD", 484.0, 142.0, &[
            Control::Live { id: "record", rect: Rect::new(8.0, 8.0, 468.0, 82.0), draw: record },
            Control::File { id: "sample", x0: 8.0, y0: 98.0, x1: 476.0, y1: 118.0, show, edit: typed },
        ]),
        Part::Row,
        Part::Knobs("PLATTER", 6), Part::Row,
        Part::Knobs("SMOOTHING", 4), Part::Knobs("OUTPUT", 3),
    ],
    sound Turntable::new,
    with { rings: true, blank: Some(dsp::default_state) }
);

fn show(raw: &[u8]) -> (String, String) {
    let path = dsp::path_of(raw);
    if path.is_empty() {
        return ("No sample".into(), "Click to open an audio file, or drop one here".into());
    }
    let name = Path::new(&path).file_name().map_or(path.clone(), |n| n.to_string_lossy().into_owned());
    let status = if Path::new(&path).is_file() { path } else { format!("Not found: {path}") };
    (name, status)
}

pub(crate) fn typed(raw: &[u8], path: &str) -> Vec<u8> {
    dsp::with_path(raw, path.trim())
}

/// The sample with the needle on it, and the platter as it turns.
fn record(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    let [place, speed, seconds, _, peaks @ ..] = live.values;
    let wave = Rect::new(r.x + 90.0, r.y + 8.0, r.w - 100.0, r.h - 28.0);
    let w = wave.w / peaks.len() as f32;
    for (k, p) in peaks.iter().enumerate() {
        let h = (p.min(1.0) * wave.h / 2.0).max(0.5);
        c.fill_rect(Rect::new(wave.x + k as f32 * w, wave.cy() - h, w - 2.0, 2.0 * h), plug::DIM);
    }
    c.fill_rect(Rect::new((wave.x + place * wave.w).round(), wave.y, 1.0, wave.h), brand::MAIN);
    let (cx, cy, rad) = (r.x + 44.0, r.cy(), 32.0);
    c.fill_rrect(Rect::new(cx - rad, cy - rad, 2.0 * rad, 2.0 * rad), rad, plug::TRACK);
    c.fill_rrect(Rect::new(cx - 9.0, cy - 9.0, 18.0, 18.0), 9.0, brand::MAIN);
    let (s, k) = (seconds / 1.8 * std::f32::consts::TAU).sin_cos();
    c.polyline(&[(cx + 11.0 * s, cy - 11.0 * k), (cx + rad * s, cy - rad * k)], 2.0, brand::TEXT);
    c.text(Font::new(11), wave.x, r.bottom() - 17.0, plug::DIM, &format!("{seconds:.2} s   {speed:.2}x"));
}
