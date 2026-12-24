// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Analog Phaser: a four-stage phaser with a delay, in the manner of Vintage Phaser. The sound is
//! `os_engine::effects::analog_phaser`.

use nih_plug::prelude::*;
use os_engine::effects::analog_phaser::{AnalogPhaser, KNOBS, MAX, MIN};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::params::HOST_ONLY;

effect!(LemonAnalogPhaser, AnalogPhaserKind, "lemon-analog-phaser", b"LemonStudioAnPhs", [Phaser, Delay], Modulation,
    "Lemon Analog Phaser", "ANALOG PHASER", "Lemon Studio's vintage phaser with a delay", KNOBS,
    page 640.0 [
        Part::Picture("SWEEP", "sweep", 610.0, 48.0, sweep), Part::Row,
        Part::Knobs("PHASING", 6), Part::Row,
        Part::Knobs("MODULATION", 6), Part::Row,
        Part::Knobs("DELAY", 9), Part::Row,
        Part::Knobs("LEVELS", 4), Part::Knobs("COLOR", 2), Part::Row,
        Part::Knobs("FILTERS", 2), Part::Knobs("LFO", 4), Part::Row, Part::Knobs("ENGINE", 3),
    ],
    sound AnalogPhaser::new,
    with {
        rings: true,
        version: Some(0),
        fields: &[
            0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
            HOST_ONLY, HOST_ONLY, HOST_ONLY,
        ],
    },
    ports { const USES_TRANSPORT: bool = true; }
);

/// The two sides' frequencies between 20 Hz and 20 kHz, over the range they sweep.
fn sweep(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let x = |hz: f32| r.x + 10.0 + (hz.clamp(20.0, 20000.0) / 20.0).log10() / 3.0 * (r.w - 20.0);
    let (a, b) = (x(v[MIN] as f32 / 100.0), x(v[MAX] as f32 / 100.0));
    c.fill_rect(Rect::span(a.min(b), a.max(b), r.cy() - 1.0, r.cy() + 1.0), plug::DIM);
    for (k, name) in ["L", "R"].into_iter().enumerate() {
        let at = x(live.values[k]);
        c.fill_rrect(Rect::new(at - 4.0, r.cy() - 4.0, 8.0, 8.0), 4.0, brand::MAIN);
        c.text(Font::new(10), at - 3.0, if k == 0 { r.y + 4.0 } else { r.bottom() - 16.0 }, brand::TEXT, name);
    }
}
