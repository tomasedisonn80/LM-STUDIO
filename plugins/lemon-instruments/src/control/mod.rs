// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Instruments without a sound: their notes move other controls, through the project's controller links. They stand in
//! for FL Studio's Fruity Envelope Controller and Fruity Keyboard Controller, after the public manual pages. How those
//! save their settings isn't public, so a project's own settings stay in its file and are not read.
//!
//! The values leave the plugin as Lemon Peak Controller's do (`lemon_small_fx::ticks`): output k on MIDI channel k.

pub mod envelopes;
pub mod keyboard;
