// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Quick Loudness: Lemon Loudness's limiter behind three knobs. The sound is `os_engine::effects::loudness`.

use nih_plug::prelude::*;
use os_engine::effects::loudness::{Loudness, QUICK_KNOBS};

use crate::page::{effect, Part};

effect!(LemonQuickLoudness, QuickLoudnessKind, "lemon-quick-loudness", b"LemonStudioQLoud", [Limiter, Mastering], Dynamics,
    "Lemon Quick Loudness", "QUICK LOUDNESS", "Lemon Studio's one-page mastering limiter", QUICK_KNOBS,
    page 440.0 [
        Part::Picture("LEVELS", "levels", 408.0, 112.0, crate::loudness::levels), Part::Row,
        Part::Knobs("LOUDNESS", 6),
    ],
    sound Loudness::quick
);
