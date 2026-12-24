// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Unison Flanger: up to nine stacked flangers, in the manner of Fruity Flangus. The sound is
//! `os_engine::effects::unison_flanger`.

use nih_plug::prelude::*;
use os_engine::effects::unison_flanger::{UnisonFlanger, KNOBS};

use crate::page::{effect, Part};

effect!(LemonUnisonFlanger, UnisonFlangerKind, "lemon-unison-flanger", b"LemonStudioUnFla", [Flanger, Chorus], Modulation,
    "Lemon Unison Flanger", "UNISON FLANGER", "Lemon Studio's stack of flangers", KNOBS,
    page 480.0 [Part::Knobs("FLANGERS", 5), Part::Row, Part::Knobs("OUTPUT", 3)],
    sound UnisonFlanger::new,
    with { version: None }
);
