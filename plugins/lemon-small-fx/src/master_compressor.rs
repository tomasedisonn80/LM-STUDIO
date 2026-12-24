// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Master Compressor: a mastering compressor with eleven kinds of compression. The sound is
//! `os_engine::effects::master_compressor`.

use nih_plug::prelude::*;
use os_engine::effects::master_compressor::{self as dsp, MasterCompressor, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::view;

effect!(LemonMasterCompressor, MasterCompressorKind, "lemon-master-compressor", b"LemonStudioPress", [Compressor, Mastering], Dynamics,
    "Lemon Master Compressor", "MASTER COMPRESSOR", "Lemon Studio's mastering compressor", KNOBS,
    page 560.0 [
        Part::Picture("CURVE", "curve", 130.0, 82.0, curve), Part::Picture("RESPONSE", "response", 390.0, 82.0, response), Part::Row,
        Part::Knobs("DETECTION", 2), Part::Knobs("SIDECHAIN", 2), Part::Knobs("TIMES", 3), Part::Row,
        Part::Knobs("THRESHOLD", 4), Part::Knobs("CHANNELS", 3), Part::Row,
        Part::Knobs("OUTPUT", 4), Part::Knobs("PROCESSING", 4),
    ],
    sound MasterCompressor::new,
    ports {
        const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
            AudioIOLayout {
                aux_input_ports: &[new_nonzero_u32(2)],
                names: PortNames { aux_inputs: &["Sidechain"], ..PortNames::const_default() },
                ..crate::STEREO_LAYOUT
            },
            crate::STEREO_LAYOUT,
        ];
    }
);

/// The settled output for an input, both from -60 to 0 dB.
fn curve(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let marks = [0.0, 0.25, 0.5, 0.75, 1.0];
    view::graph_grid(c, r, &marks, &marks);
    view::graph_line(c, r, plug::FAINT, |x| x);
    let k = dsp::values(v);
    let threshold = if v[dsp::AUTO_THRESHOLD] == 1 && live.rate > 0.0 { live.values[4] } else { k[dsp::THRESHOLD] };
    view::graph_line(c, r, brand::MAIN, |x| {
        let input = 60.0 * x - 60.0;
        x - dsp::reduction(v[dsp::ALGORITHM] as usize, input - threshold, k[dsp::RATIO]) / 60.0
    });
}

/// Input, output and reduction as bars from -60 to 0 dB, and the numbers.
fn response(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    let [gr, input, left, right, threshold, gain, crest, ..] = live.values;
    let db = |x: f32| 20.0 * x.max(1e-6).log10();
    let rows = [("IN", (db(input) + 60.0) / 60.0, format!("{:.1}", db(input).max(-99.0))),
        ("OUT L", (db(left) + 60.0) / 60.0, format!("{:.1}", db(left).max(-99.0))),
        ("OUT R", (db(right) + 60.0) / 60.0, format!("{:.1}", db(right).max(-99.0))),
        ("GR", gr / 30.0, format!("{gr:.1}"))];
    view::meters(c, r, &rows);
    let f = Font::new(11);
    c.text(f, r.x + 8.0, r.bottom() - 15.0, plug::DIM, &os_ui::lang::tr!(
        "Threshold {} dB    Gain {} dB    Crest factor change {} dB",
        format!("{threshold:.1}"),
        format!("{gain:.1}"),
        format!("{crest:.1}")
    ));
}
