// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon XYZ Controller: three controls moved at once with the mouse, for links to other settings, in the manner of Fruity X-Y-Z Controller.
//! The movement is `os_engine::effects::xy_controller`.

use nih_plug::prelude::*;
use os_engine::effects::xy_controller::{KNOBS_3 as KNOBS, Xyz};
use os_ui::{Canvas, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::Control;

effect!(LemonXyzController, XyzControllerKind, "lemon-xyz-controller", b"LemonStudioXyzCt", [Utility], Tools,
    "Lemon XYZ Controller", "XYZ CONTROLLER", "Lemon Studio's controller with three axes", KNOBS,
    page 552.0 [
        Part::Own("POSITION", 276.0, 276.0, &[Control::Pad { id: "pad", x: "x", y: "y", rect: Rect::new(8.0, 8.0, 260.0, 260.0), off: None }]),
        Part::Picture("TARGET", "target", 256.0, 260.0, target), Part::Row,
        Part::Knobs("X", 4), Part::Knobs("Y", 4), Part::Row, Part::Knobs("Z", 4), Part::Knobs("TARGET", 2)
    ],
    sound |rate, v| Xyz::new(rate, &KNOBS, v),
    with { rings: true },
    ports { const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs; }
);

fn target(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    crate::xy_controller::picture(c, r, &live.values[..6]);
}
