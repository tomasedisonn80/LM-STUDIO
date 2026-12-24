// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Bass Harmonics: overtones that make small speakers seem to play the lows. The sound is
//! `os_engine::effects::bass_harmonics`.

use nih_plug::prelude::*;
use os_engine::effects::bass_harmonics::{BassHarmonics, KNOBS};

use crate::page::{effect, Part};

effect!(LemonBassHarmonics, BassHarmonicsKind, "lemon-bass-harmonics", b"LemonStudioBassH", [Distortion, Filter], Distortion,
    "Lemon Bass Harmonics", "BASS HARMONICS", "Lemon Studio's psychoacoustic bass enhancer", KNOBS,
    page 560.0 [
        Part::Knobs("HARMONICS", 6), Part::Knobs("DIFFUSION", 2), Part::Row,
        Part::Knobs("CROSSOVER", 5), Part::Knobs("MIX", 2),
    ],
    sound BassHarmonics::new
);
