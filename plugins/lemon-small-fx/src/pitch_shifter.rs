// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Pitch Shifter: a voice and a music engine with formants, grains and a delay. The sound is
//! `os_engine::effects::pitch_shifter`.

use nih_plug::prelude::*;
use os_engine::effects::pitch_shifter::{PitchShifter, KNOBS};

use crate::page::{effect, Part};

effect!(LemonPitchShifter, PitchShifterKind, "lemon-pitch-shifter", b"LemonStudioPitSh", [PitchShifter], PitchShift,
    "Lemon Pitch Shifter", "PITCH SHIFTER", "Lemon Studio's real-time pitch shifter", KNOBS,
    page 560.0 [
        Part::Knobs("PITCH", 2), Part::Knobs("VOICE", 5), Part::Row,
        Part::Knobs("MUSIC", 4), Part::Row,
        Part::Knobs("DELAY", 4), Part::Knobs("MIX", 1),
    ],
    sound PitchShifter::new,
    with { rings: true },
    ports { const USES_TRANSPORT: bool = true; }
);
