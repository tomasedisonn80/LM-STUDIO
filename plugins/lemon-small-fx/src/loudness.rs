// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Loudness: a mastering limiter with an emphasis stage. The sound is `os_engine::effects::loudness`.

use nih_plug::prelude::*;
use os_engine::effects::loudness::{Loudness, KNOBS};
use os_ui::{Canvas, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::view;

effect!(LemonLoudness, LoudnessKind, "lemon-loudness", b"LemonStudioLoudn", [Limiter, Mastering], Dynamics,
    "Lemon Loudness", "LOUDNESS", "Lemon Studio's mastering limiter", KNOBS,
    page 600.0 [
        Part::Picture("LEVELS", "levels", 560.0, 112.0, levels), Part::Row,
        Part::Knobs("EMPHASIS", 5), Part::Knobs("ROUTING", 2), Part::Row,
        Part::Knobs("OUTPUT", 1), Part::Knobs("LIMITER", 4), Part::Knobs("LISTEN", 3),
    ],
    sound Loudness::new
);

/// The two reductions, the peaks and the three loudness values.
pub(crate) fn levels(c: &mut Canvas, r: Rect, _: &[i32], live: &Live) {
    let [clean, last, left, right, momentary, short, integrated, ..] = live.values;
    let db = |x: f32| (20.0 * x.max(1e-6).log10()).max(-99.0);
    let units = |x: f32| (x.max(-48.0) + 48.0) / 48.0;
    let number = |x: f32| if x < -90.0 { "-".into() } else { format!("{x:.1}") };
    view::meters(c, r, &[
        ("GR", clean / 24.0, format!("{:.1}", clean + 0.0)),
        ("GR 2", last / 24.0, format!("{:.1}", last + 0.0)),
        ("L", (db(left) + 60.0) / 60.0, format!("{:.1}", db(left))),
        ("R", (db(right) + 60.0) / 60.0, format!("{:.1}", db(right))),
        ("LUFS M", units(momentary), number(momentary)),
        ("LUFS S", units(short), number(short)),
        ("LUFS I", units(integrated), number(integrated)),
    ]);
}
