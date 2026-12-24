// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Band Splitter: a crossover of two or three bands with an output for each, in the manner of Frequency
//! Splitter. The sound is `os_engine::effects::band_splitter`.

use nih_plug::prelude::*;
use os_engine::effects::band_splitter::{levels, shares, BandSplitter, KNOBS, MAIN, SENDS};
use os_engine::effects::knob::values;
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::live::{Live, BEFORE};
use crate::page::{effect, Part};
use crate::view;

effect!(LemonBandSplitter, BandSplitterKind, "lemon-band-splitter", b"LemonStudioBdSpl", [Filter, Mixing], Filter,
    "Lemon Band Splitter", "BAND SPLITTER", "Lemon Studio's crossover with an output for each band", KNOBS,
    page 640.0 [
        Part::Picture("BANDS", "picture", 624.0, 130.0, bands), Part::Row,
        Part::Knobs("CROSSOVER", 5), Part::Knobs("FILTER", 2), Part::Row,
        Part::Knobs("MAIN OUTPUT", 9), Part::Row, Part::Knobs("SENDS", 9),
    ],
    sound BandSplitter::new,
    ports {
        const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
            AudioIOLayout {
                aux_output_ports: &[new_nonzero_u32(2), new_nonzero_u32(2), new_nonzero_u32(2)],
                names: PortNames { aux_outputs: &["Low", "Mid", "High"], ..PortNames::const_default() },
                ..crate::STEREO_LAYOUT
            },
            crate::STEREO_LAYOUT,
        ];
    }
);

/// The input's spectrum, each band as it leaves the sends, and the main output's curve; 18 dB at the top.
fn bands(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    view::spectrum(c, r, live, BEFORE, -72.0, plug::TRACK);
    let v = values(&KNOBS, v);
    let hz = |x: f32| 20.0 * 1000f32.powf(x);
    let height = |g: f32| ((20.0 * g.max(1e-6).log10() + 42.0) / 60.0).clamp(0.0, 1.0);
    let sent = levels(&v, SENDS);
    for (k, level) in sent.into_iter().enumerate() {
        view::graph_line(c, r, plug::DIM, |x| height(shares(&v, hz(x))[k] * level));
    }
    let main = levels(&v, MAIN);
    view::graph_line(c, r, brand::MAIN, |x| height(shares(&v, hz(x)).iter().zip(main).map(|(s, l)| s * l).sum()));
}
