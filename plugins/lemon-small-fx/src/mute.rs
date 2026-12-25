// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Mute: silence for one side or both at its place in the chain, in the manner of Fruity Mute 2. The sound is
//! `os_engine::effects::mute`.

use nih_plug::prelude::*;
use os_engine::effects::mute::{Mute, KNOBS};
use os_ui::{Canvas, Rect};

use crate::live::{Live, AFTER, BEFORE};
use crate::page::{effect, Part};
use crate::view;

effect!(LemonMute, MuteKind, "lemon-mute", b"LemonStudioMuteS", [Utility], Tools,
    "Lemon Mute", "MUTE", "Lemon Studio's mute for a place in the effect chain", KNOBS,
    page 440.0 [
        Part::Knobs("MUTE", 2), Part::Picture("INPUT", "in", 120.0, 46.0, before), Part::Picture("OUTPUT", "out", 120.0, 46.0, after),
    ],
    sound Mute::new,
    with {}
);

fn before(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    view::scope(c, r, live, BEFORE);
}

fn after(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    view::scope(c, r, live, AFTER);
}
