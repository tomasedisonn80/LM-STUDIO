// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon XY Controller: two controls moved at once with the mouse, for links to other settings, in the manner of Fruity X-Y Controller.
//! The movement is `os_engine::effects::xy_controller`.

use nih_plug::prelude::*;
use os_engine::effects::xy_controller::{KNOBS_2 as KNOBS, Xy};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::{view, Control};

effect!(LemonXyController, XyControllerKind, "lemon-xy-controller", b"LemonStudioXyCtl", [Utility], Tools,
    "Lemon XY Controller", "XY CONTROLLER", "Lemon Studio's controller with two axes", KNOBS,
    page 552.0 [
        Part::Own("POSITION", 276.0, 276.0, &[Control::Pad { id: "pad", x: "x", y: "y", rect: Rect::new(8.0, 8.0, 260.0, 260.0), off: None }]),
        Part::Picture("TARGET", "target", 256.0, 260.0, target), Part::Row,
        Part::Knobs("X", 4), Part::Knobs("Y", 4), Part::Row, Part::Knobs("TARGET", 2)
    ],
    sound |rate, v| Xy::new(rate, &KNOBS, v),
    with { rings: true },
    ports { const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs; }
);

/// Where the target is, and the two values that go out.
fn target(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    picture(c, r, &live.values[..4]);
}

/// The target in its field with each axis's value; a third axis is the circle's size.
pub(crate) fn picture(c: &mut Canvas, r: Rect, values: &[f32]) {
    let axes = values.len() / 2;
    view::graph_grid(c, r, &[0.5], &[0.5]);
    let (x, y) = view::graph_xy(r, (values[0], values[1]));
    let size = if axes > 2 { 4.0 + 20.0 * values[2] } else { 7.0 };
    c.fill_circle(x, y, size, brand::MAIN.with_alpha(if axes > 2 { 150 } else { 255 }));
    for (k, name) in ["X", "Y", "Z"].into_iter().enumerate().take(axes) {
        c.text(Font::new(11), r.x + 8.0 + 58.0 * k as f32, r.y + 5.0, brand::TEXT, &format!("{name} {:.1}%", 100.0 * values[axes + k]));
    }
}
