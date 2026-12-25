// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Tone Filter: a filter of seven types, in the manner of Fruity Free Filter. The sound is
//! `os_engine::effects::tone_filter`.

use nih_plug::prelude::*;
use os_engine::effects::tone_filter::{response, ToneFilter, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Rect};

use crate::live::{Live, AFTER};
use crate::page::{effect, Part};
use crate::view;

effect!(LemonToneFilter, ToneFilterKind, "lemon-tone-filter", b"LemonStudioToneF", [Filter], Filter,
    "Lemon Tone Filter", "TONE FILTER", "Lemon Studio's filter with seven types", KNOBS,
    page 440.0 [
        Part::Picture("CURVE", "curve", 408.0, 150.0, curve), Part::Row,
        Part::Knobs("FILTER", 4),
    ],
    sound ToneFilter::new,
    with {}
);

/// Decibels above and below the middle of the picture.
const SPAN: f64 = 24.0;

fn curve(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    view::spectrum(c, r, live, AFTER, -90.0, brand::TEXT.with_alpha(50));
    view::graph_grid(c, r, &[0.25, 0.5, 0.75], &[0.25, 0.5, 0.75]);
    view::graph_line(c, r, brand::MAIN, |x| {
        let db = response(v, 20.0 * 1000f64.powf(f64::from(x)), 48000.0);
        (0.5 + db / (2.0 * SPAN)).clamp(0.0, 1.0) as f32
    });
}
