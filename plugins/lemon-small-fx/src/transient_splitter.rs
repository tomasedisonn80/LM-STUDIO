// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Transient Splitter: the attacks and the sustain of a sound taken apart, each with its own level, effect and output.
//! The sound is `os_engine::effects::transient_splitter`.

use nih_plug::prelude::*;
use os_engine::effects::transient_splitter::{TransientSplitter, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::live::{Live, BEFORE, FRAMES};
use crate::page::{effect, Part};
use crate::view;

effect!(LemonTransientSplitter, TransientSplitterKind, "lemon-transient-splitter", b"LemonStudioTrMit", [Mixing], Dynamics,
    "Lemon Transient Splitter", "TRANSIENT SPLITTER", "Lemon Studio's transient and sustain splitter", KNOBS,
    page 620.0 [
        Part::Picture("INPUT", "wave", 588.0, 74.0, wave), Part::Row,
        Part::Knobs("DETECTION", 6), Part::Knobs("ENVELOPE OUT", 2), Part::Row,
        Part::Knobs("TRANSIENT", 5), Part::Knobs("SATURATION", 2), Part::Row,
        Part::Knobs("BOUNCE", 2), Part::Knobs("DIFFUSION", 2), Part::Knobs("DELAY", 3), Part::Row,
        Part::Knobs("SUSTAIN", 5), Part::Knobs("SATURATION", 2), Part::Row,
        Part::Knobs("BOUNCE", 2), Part::Knobs("DIFFUSION", 2), Part::Knobs("DELAY", 3),
    ],
    sound TransientSplitter::new,
    with { rings: true },
    ports {
        const USES_TRANSPORT: bool = true;
        const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;
        const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[
            AudioIOLayout {
                aux_input_ports: &[new_nonzero_u32(2)],
                aux_output_ports: &[new_nonzero_u32(2), new_nonzero_u32(2)],
                names: PortNames { aux_inputs: &["Sidechain"], aux_outputs: &["Transient", "Sustain"], ..PortNames::const_default() },
                ..crate::STEREO_LAYOUT
            },
            crate::STEREO_LAYOUT,
        ];
    }
);

/// The input over the last third of a second, and how much of it is attack now.
fn wave(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    view::wave(c, r, live, BEFORE, FRAMES);
    let h = (r.h - 8.0) * live.values[0].clamp(0.0, 1.0);
    c.fill_rrect(Rect::span(r.right() - 10.0, r.right() - 4.0, r.y + 4.0, r.bottom() - 4.0), 2.0, plug::TRACK);
    c.fill_rrect(Rect::span(r.right() - 10.0, r.right() - 4.0, r.bottom() - 4.0 - h, r.bottom() - 4.0), 2.0, brand::MAIN);
}
