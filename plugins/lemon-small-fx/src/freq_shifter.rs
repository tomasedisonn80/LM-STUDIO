// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Frequency Shifter: every frequency moved by as many Hz, or ring modulation. The sound is
//! `os_engine::effects::freq_shifter`.

use nih_plug::prelude::*;
use os_engine::effects::freq_shifter::{hertz, FreqShifter, KNOBS};
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, AFTER, BEFORE};
use crate::page::{effect, Part};
use crate::view;

effect!(LemonFrequencyShifter, FrequencyShifterKind, "lemon-frequency-shifter", b"LemonStudioFrqSh", [PitchShifter], Modulation,
    "Lemon Frequency Shifter", "FREQUENCY SHIFTER", "Lemon Studio's frequency shifter and ring modulator", KNOBS,
    page 620.0 [
        Part::Picture("INPUT", "in", 280.0, 70.0, before), Part::Picture("OUTPUT", "out", 280.0, 70.0, after), Part::Row,
        Part::Knobs("SHIFT", 4), Part::Knobs("SIDEBANDS", 2), Part::Row,
        Part::Knobs("LOOP", 2), Part::Knobs("RANGE", 2),
    ],
    sound FreqShifter::new,
    with { rings: true, tail: &[0; 4] },
    ports {
        const USES_TRANSPORT: bool = true;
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

fn before(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    view::scope(c, r, live, BEFORE);
}

/// The output, and the shift in Hz.
fn after(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    view::scope(c, r, live, AFTER);
    let hz = hertz(v, if live.tempo > 0.0 { live.tempo } else { 120.0 });
    c.text(Font::new(11), r.x + 8.0, r.y + 5.0, os_theme::design::lemon::TEXT, &format!("{hz:.2} Hz"));
}
