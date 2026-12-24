// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Note Envelope: moves what notes carry (velocity, pitch, pan, mod X and mod Y) while they sound, by 16
//! articulators that each follow a note colour and a range of keys, in the manner of VFX Envelope.

use os_engine::effects::knob::{choice, knob, percent, Knob, Unit, PERCENT};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Rect};

use super::color_mapper::NUMBERS;
use super::{changed, draw_bytes, inside, kept, Block, Event, Events, Held, Note, Shape, Tool, KEYS, SHAPES};
use crate::page::Part;
use crate::{view, Control, Stroke};

const ARTICULATORS: usize = 16;
const TARGETS: usize = 5;
/// Settings of a target, and of an articulator: its colour, keys and targets.
const EACH: usize = 5;
const OF_ONE: usize = 3 + TARGETS * EACH;
/// The settings before the articulators': the articulator, the target and the curve shown.
const VIEW: usize = 3;
const COUNT: usize = VIEW + ARTICULATORS * OF_ONE;
/// Points of a drawn curve. A target has two: the envelope and the LFO's cycle.
const LONG: usize = 64;
const SIZE_OF_CURVES: usize = ARTICULATORS * TARGETS * 2 * LONG;
/// Frames between two changes sent for a note.
const EVERY: usize = 128;
/// Semitones of a whole pitch target.
const PITCH: f32 = 48.0;

const COLORS: [&str; 17] = ["Any", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];
const TARGET_NAMES: &[&str] = &["Velocity", "Pitch", "Pan", "Mod X", "Mod Y"];

const fn amount(id: &'static str, name: &'static str, cap: &'static str) -> Knob {
    knob(id, name, cap, (-1000, 1000), 0, PERCENT)
}

const fn time(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Knob {
    knob(id, name, cap, (0, 1000), start, Unit::Log(10.0, 20000.0, "ms"))
}

#[rustfmt::skip]
const KNOB_TABLE: [Knob; COUNT] = [
    choice("articulator", "Articulator shown", "ARTICULATOR", &NUMBERS, 0),
    choice("target", "Target shown", "TARGET", TARGET_NAMES, 0),
    choice("curve", "Curve shown", "CURVE", &["Envelope", "LFO"], 0),
    choice("color1", "Articulator 1 color", "COLOR", &COLORS, 1), choice("low1", "Articulator 1 lowest key", "LOWEST", &KEYS, 0), choice("high1", "Articulator 1 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base1", "Articulator 1 velocity base", "BASE", 1000), amount("velocity_env1", "Articulator 1 velocity envelope", "ENVELOPE"), amount("velocity_lfo1", "Articulator 1 velocity LFO", "LFO"), time("velocity_length1", "Articulator 1 velocity envelope length", "LENGTH", 500), time("velocity_cycle1", "Articulator 1 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base1", "Articulator 1 pitch base", "BASE", 0), amount("pitch_env1", "Articulator 1 pitch envelope", "ENVELOPE"), amount("pitch_lfo1", "Articulator 1 pitch LFO", "LFO"), time("pitch_length1", "Articulator 1 pitch envelope length", "LENGTH", 500), time("pitch_cycle1", "Articulator 1 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base1", "Articulator 1 pan base", "BASE", 0), amount("pan_env1", "Articulator 1 pan envelope", "ENVELOPE"), amount("pan_lfo1", "Articulator 1 pan LFO", "LFO"), time("pan_length1", "Articulator 1 pan envelope length", "LENGTH", 500), time("pan_cycle1", "Articulator 1 pan LFO cycle", "CYCLE", 350),
    percent("modx_base1", "Articulator 1 mod X base", "BASE", 0), amount("modx_env1", "Articulator 1 mod X envelope", "ENVELOPE"), amount("modx_lfo1", "Articulator 1 mod X LFO", "LFO"), time("modx_length1", "Articulator 1 mod X envelope length", "LENGTH", 500), time("modx_cycle1", "Articulator 1 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base1", "Articulator 1 mod Y base", "BASE", 0), amount("mody_env1", "Articulator 1 mod Y envelope", "ENVELOPE"), amount("mody_lfo1", "Articulator 1 mod Y LFO", "LFO"), time("mody_length1", "Articulator 1 mod Y envelope length", "LENGTH", 500), time("mody_cycle1", "Articulator 1 mod Y LFO cycle", "CYCLE", 350),
    choice("color2", "Articulator 2 color", "COLOR", &COLORS, 2), choice("low2", "Articulator 2 lowest key", "LOWEST", &KEYS, 0), choice("high2", "Articulator 2 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base2", "Articulator 2 velocity base", "BASE", 1000), amount("velocity_env2", "Articulator 2 velocity envelope", "ENVELOPE"), amount("velocity_lfo2", "Articulator 2 velocity LFO", "LFO"), time("velocity_length2", "Articulator 2 velocity envelope length", "LENGTH", 500), time("velocity_cycle2", "Articulator 2 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base2", "Articulator 2 pitch base", "BASE", 0), amount("pitch_env2", "Articulator 2 pitch envelope", "ENVELOPE"), amount("pitch_lfo2", "Articulator 2 pitch LFO", "LFO"), time("pitch_length2", "Articulator 2 pitch envelope length", "LENGTH", 500), time("pitch_cycle2", "Articulator 2 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base2", "Articulator 2 pan base", "BASE", 0), amount("pan_env2", "Articulator 2 pan envelope", "ENVELOPE"), amount("pan_lfo2", "Articulator 2 pan LFO", "LFO"), time("pan_length2", "Articulator 2 pan envelope length", "LENGTH", 500), time("pan_cycle2", "Articulator 2 pan LFO cycle", "CYCLE", 350),
    percent("modx_base2", "Articulator 2 mod X base", "BASE", 0), amount("modx_env2", "Articulator 2 mod X envelope", "ENVELOPE"), amount("modx_lfo2", "Articulator 2 mod X LFO", "LFO"), time("modx_length2", "Articulator 2 mod X envelope length", "LENGTH", 500), time("modx_cycle2", "Articulator 2 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base2", "Articulator 2 mod Y base", "BASE", 0), amount("mody_env2", "Articulator 2 mod Y envelope", "ENVELOPE"), amount("mody_lfo2", "Articulator 2 mod Y LFO", "LFO"), time("mody_length2", "Articulator 2 mod Y envelope length", "LENGTH", 500), time("mody_cycle2", "Articulator 2 mod Y LFO cycle", "CYCLE", 350),
    choice("color3", "Articulator 3 color", "COLOR", &COLORS, 3), choice("low3", "Articulator 3 lowest key", "LOWEST", &KEYS, 0), choice("high3", "Articulator 3 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base3", "Articulator 3 velocity base", "BASE", 1000), amount("velocity_env3", "Articulator 3 velocity envelope", "ENVELOPE"), amount("velocity_lfo3", "Articulator 3 velocity LFO", "LFO"), time("velocity_length3", "Articulator 3 velocity envelope length", "LENGTH", 500), time("velocity_cycle3", "Articulator 3 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base3", "Articulator 3 pitch base", "BASE", 0), amount("pitch_env3", "Articulator 3 pitch envelope", "ENVELOPE"), amount("pitch_lfo3", "Articulator 3 pitch LFO", "LFO"), time("pitch_length3", "Articulator 3 pitch envelope length", "LENGTH", 500), time("pitch_cycle3", "Articulator 3 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base3", "Articulator 3 pan base", "BASE", 0), amount("pan_env3", "Articulator 3 pan envelope", "ENVELOPE"), amount("pan_lfo3", "Articulator 3 pan LFO", "LFO"), time("pan_length3", "Articulator 3 pan envelope length", "LENGTH", 500), time("pan_cycle3", "Articulator 3 pan LFO cycle", "CYCLE", 350),
    percent("modx_base3", "Articulator 3 mod X base", "BASE", 0), amount("modx_env3", "Articulator 3 mod X envelope", "ENVELOPE"), amount("modx_lfo3", "Articulator 3 mod X LFO", "LFO"), time("modx_length3", "Articulator 3 mod X envelope length", "LENGTH", 500), time("modx_cycle3", "Articulator 3 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base3", "Articulator 3 mod Y base", "BASE", 0), amount("mody_env3", "Articulator 3 mod Y envelope", "ENVELOPE"), amount("mody_lfo3", "Articulator 3 mod Y LFO", "LFO"), time("mody_length3", "Articulator 3 mod Y envelope length", "LENGTH", 500), time("mody_cycle3", "Articulator 3 mod Y LFO cycle", "CYCLE", 350),
    choice("color4", "Articulator 4 color", "COLOR", &COLORS, 4), choice("low4", "Articulator 4 lowest key", "LOWEST", &KEYS, 0), choice("high4", "Articulator 4 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base4", "Articulator 4 velocity base", "BASE", 1000), amount("velocity_env4", "Articulator 4 velocity envelope", "ENVELOPE"), amount("velocity_lfo4", "Articulator 4 velocity LFO", "LFO"), time("velocity_length4", "Articulator 4 velocity envelope length", "LENGTH", 500), time("velocity_cycle4", "Articulator 4 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base4", "Articulator 4 pitch base", "BASE", 0), amount("pitch_env4", "Articulator 4 pitch envelope", "ENVELOPE"), amount("pitch_lfo4", "Articulator 4 pitch LFO", "LFO"), time("pitch_length4", "Articulator 4 pitch envelope length", "LENGTH", 500), time("pitch_cycle4", "Articulator 4 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base4", "Articulator 4 pan base", "BASE", 0), amount("pan_env4", "Articulator 4 pan envelope", "ENVELOPE"), amount("pan_lfo4", "Articulator 4 pan LFO", "LFO"), time("pan_length4", "Articulator 4 pan envelope length", "LENGTH", 500), time("pan_cycle4", "Articulator 4 pan LFO cycle", "CYCLE", 350),
    percent("modx_base4", "Articulator 4 mod X base", "BASE", 0), amount("modx_env4", "Articulator 4 mod X envelope", "ENVELOPE"), amount("modx_lfo4", "Articulator 4 mod X LFO", "LFO"), time("modx_length4", "Articulator 4 mod X envelope length", "LENGTH", 500), time("modx_cycle4", "Articulator 4 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base4", "Articulator 4 mod Y base", "BASE", 0), amount("mody_env4", "Articulator 4 mod Y envelope", "ENVELOPE"), amount("mody_lfo4", "Articulator 4 mod Y LFO", "LFO"), time("mody_length4", "Articulator 4 mod Y envelope length", "LENGTH", 500), time("mody_cycle4", "Articulator 4 mod Y LFO cycle", "CYCLE", 350),
    choice("color5", "Articulator 5 color", "COLOR", &COLORS, 5), choice("low5", "Articulator 5 lowest key", "LOWEST", &KEYS, 0), choice("high5", "Articulator 5 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base5", "Articulator 5 velocity base", "BASE", 1000), amount("velocity_env5", "Articulator 5 velocity envelope", "ENVELOPE"), amount("velocity_lfo5", "Articulator 5 velocity LFO", "LFO"), time("velocity_length5", "Articulator 5 velocity envelope length", "LENGTH", 500), time("velocity_cycle5", "Articulator 5 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base5", "Articulator 5 pitch base", "BASE", 0), amount("pitch_env5", "Articulator 5 pitch envelope", "ENVELOPE"), amount("pitch_lfo5", "Articulator 5 pitch LFO", "LFO"), time("pitch_length5", "Articulator 5 pitch envelope length", "LENGTH", 500), time("pitch_cycle5", "Articulator 5 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base5", "Articulator 5 pan base", "BASE", 0), amount("pan_env5", "Articulator 5 pan envelope", "ENVELOPE"), amount("pan_lfo5", "Articulator 5 pan LFO", "LFO"), time("pan_length5", "Articulator 5 pan envelope length", "LENGTH", 500), time("pan_cycle5", "Articulator 5 pan LFO cycle", "CYCLE", 350),
    percent("modx_base5", "Articulator 5 mod X base", "BASE", 0), amount("modx_env5", "Articulator 5 mod X envelope", "ENVELOPE"), amount("modx_lfo5", "Articulator 5 mod X LFO", "LFO"), time("modx_length5", "Articulator 5 mod X envelope length", "LENGTH", 500), time("modx_cycle5", "Articulator 5 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base5", "Articulator 5 mod Y base", "BASE", 0), amount("mody_env5", "Articulator 5 mod Y envelope", "ENVELOPE"), amount("mody_lfo5", "Articulator 5 mod Y LFO", "LFO"), time("mody_length5", "Articulator 5 mod Y envelope length", "LENGTH", 500), time("mody_cycle5", "Articulator 5 mod Y LFO cycle", "CYCLE", 350),
    choice("color6", "Articulator 6 color", "COLOR", &COLORS, 6), choice("low6", "Articulator 6 lowest key", "LOWEST", &KEYS, 0), choice("high6", "Articulator 6 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base6", "Articulator 6 velocity base", "BASE", 1000), amount("velocity_env6", "Articulator 6 velocity envelope", "ENVELOPE"), amount("velocity_lfo6", "Articulator 6 velocity LFO", "LFO"), time("velocity_length6", "Articulator 6 velocity envelope length", "LENGTH", 500), time("velocity_cycle6", "Articulator 6 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base6", "Articulator 6 pitch base", "BASE", 0), amount("pitch_env6", "Articulator 6 pitch envelope", "ENVELOPE"), amount("pitch_lfo6", "Articulator 6 pitch LFO", "LFO"), time("pitch_length6", "Articulator 6 pitch envelope length", "LENGTH", 500), time("pitch_cycle6", "Articulator 6 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base6", "Articulator 6 pan base", "BASE", 0), amount("pan_env6", "Articulator 6 pan envelope", "ENVELOPE"), amount("pan_lfo6", "Articulator 6 pan LFO", "LFO"), time("pan_length6", "Articulator 6 pan envelope length", "LENGTH", 500), time("pan_cycle6", "Articulator 6 pan LFO cycle", "CYCLE", 350),
    percent("modx_base6", "Articulator 6 mod X base", "BASE", 0), amount("modx_env6", "Articulator 6 mod X envelope", "ENVELOPE"), amount("modx_lfo6", "Articulator 6 mod X LFO", "LFO"), time("modx_length6", "Articulator 6 mod X envelope length", "LENGTH", 500), time("modx_cycle6", "Articulator 6 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base6", "Articulator 6 mod Y base", "BASE", 0), amount("mody_env6", "Articulator 6 mod Y envelope", "ENVELOPE"), amount("mody_lfo6", "Articulator 6 mod Y LFO", "LFO"), time("mody_length6", "Articulator 6 mod Y envelope length", "LENGTH", 500), time("mody_cycle6", "Articulator 6 mod Y LFO cycle", "CYCLE", 350),
    choice("color7", "Articulator 7 color", "COLOR", &COLORS, 7), choice("low7", "Articulator 7 lowest key", "LOWEST", &KEYS, 0), choice("high7", "Articulator 7 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base7", "Articulator 7 velocity base", "BASE", 1000), amount("velocity_env7", "Articulator 7 velocity envelope", "ENVELOPE"), amount("velocity_lfo7", "Articulator 7 velocity LFO", "LFO"), time("velocity_length7", "Articulator 7 velocity envelope length", "LENGTH", 500), time("velocity_cycle7", "Articulator 7 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base7", "Articulator 7 pitch base", "BASE", 0), amount("pitch_env7", "Articulator 7 pitch envelope", "ENVELOPE"), amount("pitch_lfo7", "Articulator 7 pitch LFO", "LFO"), time("pitch_length7", "Articulator 7 pitch envelope length", "LENGTH", 500), time("pitch_cycle7", "Articulator 7 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base7", "Articulator 7 pan base", "BASE", 0), amount("pan_env7", "Articulator 7 pan envelope", "ENVELOPE"), amount("pan_lfo7", "Articulator 7 pan LFO", "LFO"), time("pan_length7", "Articulator 7 pan envelope length", "LENGTH", 500), time("pan_cycle7", "Articulator 7 pan LFO cycle", "CYCLE", 350),
    percent("modx_base7", "Articulator 7 mod X base", "BASE", 0), amount("modx_env7", "Articulator 7 mod X envelope", "ENVELOPE"), amount("modx_lfo7", "Articulator 7 mod X LFO", "LFO"), time("modx_length7", "Articulator 7 mod X envelope length", "LENGTH", 500), time("modx_cycle7", "Articulator 7 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base7", "Articulator 7 mod Y base", "BASE", 0), amount("mody_env7", "Articulator 7 mod Y envelope", "ENVELOPE"), amount("mody_lfo7", "Articulator 7 mod Y LFO", "LFO"), time("mody_length7", "Articulator 7 mod Y envelope length", "LENGTH", 500), time("mody_cycle7", "Articulator 7 mod Y LFO cycle", "CYCLE", 350),
    choice("color8", "Articulator 8 color", "COLOR", &COLORS, 8), choice("low8", "Articulator 8 lowest key", "LOWEST", &KEYS, 0), choice("high8", "Articulator 8 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base8", "Articulator 8 velocity base", "BASE", 1000), amount("velocity_env8", "Articulator 8 velocity envelope", "ENVELOPE"), amount("velocity_lfo8", "Articulator 8 velocity LFO", "LFO"), time("velocity_length8", "Articulator 8 velocity envelope length", "LENGTH", 500), time("velocity_cycle8", "Articulator 8 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base8", "Articulator 8 pitch base", "BASE", 0), amount("pitch_env8", "Articulator 8 pitch envelope", "ENVELOPE"), amount("pitch_lfo8", "Articulator 8 pitch LFO", "LFO"), time("pitch_length8", "Articulator 8 pitch envelope length", "LENGTH", 500), time("pitch_cycle8", "Articulator 8 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base8", "Articulator 8 pan base", "BASE", 0), amount("pan_env8", "Articulator 8 pan envelope", "ENVELOPE"), amount("pan_lfo8", "Articulator 8 pan LFO", "LFO"), time("pan_length8", "Articulator 8 pan envelope length", "LENGTH", 500), time("pan_cycle8", "Articulator 8 pan LFO cycle", "CYCLE", 350),
    percent("modx_base8", "Articulator 8 mod X base", "BASE", 0), amount("modx_env8", "Articulator 8 mod X envelope", "ENVELOPE"), amount("modx_lfo8", "Articulator 8 mod X LFO", "LFO"), time("modx_length8", "Articulator 8 mod X envelope length", "LENGTH", 500), time("modx_cycle8", "Articulator 8 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base8", "Articulator 8 mod Y base", "BASE", 0), amount("mody_env8", "Articulator 8 mod Y envelope", "ENVELOPE"), amount("mody_lfo8", "Articulator 8 mod Y LFO", "LFO"), time("mody_length8", "Articulator 8 mod Y envelope length", "LENGTH", 500), time("mody_cycle8", "Articulator 8 mod Y LFO cycle", "CYCLE", 350),
    choice("color9", "Articulator 9 color", "COLOR", &COLORS, 9), choice("low9", "Articulator 9 lowest key", "LOWEST", &KEYS, 0), choice("high9", "Articulator 9 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base9", "Articulator 9 velocity base", "BASE", 1000), amount("velocity_env9", "Articulator 9 velocity envelope", "ENVELOPE"), amount("velocity_lfo9", "Articulator 9 velocity LFO", "LFO"), time("velocity_length9", "Articulator 9 velocity envelope length", "LENGTH", 500), time("velocity_cycle9", "Articulator 9 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base9", "Articulator 9 pitch base", "BASE", 0), amount("pitch_env9", "Articulator 9 pitch envelope", "ENVELOPE"), amount("pitch_lfo9", "Articulator 9 pitch LFO", "LFO"), time("pitch_length9", "Articulator 9 pitch envelope length", "LENGTH", 500), time("pitch_cycle9", "Articulator 9 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base9", "Articulator 9 pan base", "BASE", 0), amount("pan_env9", "Articulator 9 pan envelope", "ENVELOPE"), amount("pan_lfo9", "Articulator 9 pan LFO", "LFO"), time("pan_length9", "Articulator 9 pan envelope length", "LENGTH", 500), time("pan_cycle9", "Articulator 9 pan LFO cycle", "CYCLE", 350),
    percent("modx_base9", "Articulator 9 mod X base", "BASE", 0), amount("modx_env9", "Articulator 9 mod X envelope", "ENVELOPE"), amount("modx_lfo9", "Articulator 9 mod X LFO", "LFO"), time("modx_length9", "Articulator 9 mod X envelope length", "LENGTH", 500), time("modx_cycle9", "Articulator 9 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base9", "Articulator 9 mod Y base", "BASE", 0), amount("mody_env9", "Articulator 9 mod Y envelope", "ENVELOPE"), amount("mody_lfo9", "Articulator 9 mod Y LFO", "LFO"), time("mody_length9", "Articulator 9 mod Y envelope length", "LENGTH", 500), time("mody_cycle9", "Articulator 9 mod Y LFO cycle", "CYCLE", 350),
    choice("color10", "Articulator 10 color", "COLOR", &COLORS, 10), choice("low10", "Articulator 10 lowest key", "LOWEST", &KEYS, 0), choice("high10", "Articulator 10 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base10", "Articulator 10 velocity base", "BASE", 1000), amount("velocity_env10", "Articulator 10 velocity envelope", "ENVELOPE"), amount("velocity_lfo10", "Articulator 10 velocity LFO", "LFO"), time("velocity_length10", "Articulator 10 velocity envelope length", "LENGTH", 500), time("velocity_cycle10", "Articulator 10 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base10", "Articulator 10 pitch base", "BASE", 0), amount("pitch_env10", "Articulator 10 pitch envelope", "ENVELOPE"), amount("pitch_lfo10", "Articulator 10 pitch LFO", "LFO"), time("pitch_length10", "Articulator 10 pitch envelope length", "LENGTH", 500), time("pitch_cycle10", "Articulator 10 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base10", "Articulator 10 pan base", "BASE", 0), amount("pan_env10", "Articulator 10 pan envelope", "ENVELOPE"), amount("pan_lfo10", "Articulator 10 pan LFO", "LFO"), time("pan_length10", "Articulator 10 pan envelope length", "LENGTH", 500), time("pan_cycle10", "Articulator 10 pan LFO cycle", "CYCLE", 350),
    percent("modx_base10", "Articulator 10 mod X base", "BASE", 0), amount("modx_env10", "Articulator 10 mod X envelope", "ENVELOPE"), amount("modx_lfo10", "Articulator 10 mod X LFO", "LFO"), time("modx_length10", "Articulator 10 mod X envelope length", "LENGTH", 500), time("modx_cycle10", "Articulator 10 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base10", "Articulator 10 mod Y base", "BASE", 0), amount("mody_env10", "Articulator 10 mod Y envelope", "ENVELOPE"), amount("mody_lfo10", "Articulator 10 mod Y LFO", "LFO"), time("mody_length10", "Articulator 10 mod Y envelope length", "LENGTH", 500), time("mody_cycle10", "Articulator 10 mod Y LFO cycle", "CYCLE", 350),
    choice("color11", "Articulator 11 color", "COLOR", &COLORS, 11), choice("low11", "Articulator 11 lowest key", "LOWEST", &KEYS, 0), choice("high11", "Articulator 11 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base11", "Articulator 11 velocity base", "BASE", 1000), amount("velocity_env11", "Articulator 11 velocity envelope", "ENVELOPE"), amount("velocity_lfo11", "Articulator 11 velocity LFO", "LFO"), time("velocity_length11", "Articulator 11 velocity envelope length", "LENGTH", 500), time("velocity_cycle11", "Articulator 11 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base11", "Articulator 11 pitch base", "BASE", 0), amount("pitch_env11", "Articulator 11 pitch envelope", "ENVELOPE"), amount("pitch_lfo11", "Articulator 11 pitch LFO", "LFO"), time("pitch_length11", "Articulator 11 pitch envelope length", "LENGTH", 500), time("pitch_cycle11", "Articulator 11 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base11", "Articulator 11 pan base", "BASE", 0), amount("pan_env11", "Articulator 11 pan envelope", "ENVELOPE"), amount("pan_lfo11", "Articulator 11 pan LFO", "LFO"), time("pan_length11", "Articulator 11 pan envelope length", "LENGTH", 500), time("pan_cycle11", "Articulator 11 pan LFO cycle", "CYCLE", 350),
    percent("modx_base11", "Articulator 11 mod X base", "BASE", 0), amount("modx_env11", "Articulator 11 mod X envelope", "ENVELOPE"), amount("modx_lfo11", "Articulator 11 mod X LFO", "LFO"), time("modx_length11", "Articulator 11 mod X envelope length", "LENGTH", 500), time("modx_cycle11", "Articulator 11 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base11", "Articulator 11 mod Y base", "BASE", 0), amount("mody_env11", "Articulator 11 mod Y envelope", "ENVELOPE"), amount("mody_lfo11", "Articulator 11 mod Y LFO", "LFO"), time("mody_length11", "Articulator 11 mod Y envelope length", "LENGTH", 500), time("mody_cycle11", "Articulator 11 mod Y LFO cycle", "CYCLE", 350),
    choice("color12", "Articulator 12 color", "COLOR", &COLORS, 12), choice("low12", "Articulator 12 lowest key", "LOWEST", &KEYS, 0), choice("high12", "Articulator 12 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base12", "Articulator 12 velocity base", "BASE", 1000), amount("velocity_env12", "Articulator 12 velocity envelope", "ENVELOPE"), amount("velocity_lfo12", "Articulator 12 velocity LFO", "LFO"), time("velocity_length12", "Articulator 12 velocity envelope length", "LENGTH", 500), time("velocity_cycle12", "Articulator 12 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base12", "Articulator 12 pitch base", "BASE", 0), amount("pitch_env12", "Articulator 12 pitch envelope", "ENVELOPE"), amount("pitch_lfo12", "Articulator 12 pitch LFO", "LFO"), time("pitch_length12", "Articulator 12 pitch envelope length", "LENGTH", 500), time("pitch_cycle12", "Articulator 12 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base12", "Articulator 12 pan base", "BASE", 0), amount("pan_env12", "Articulator 12 pan envelope", "ENVELOPE"), amount("pan_lfo12", "Articulator 12 pan LFO", "LFO"), time("pan_length12", "Articulator 12 pan envelope length", "LENGTH", 500), time("pan_cycle12", "Articulator 12 pan LFO cycle", "CYCLE", 350),
    percent("modx_base12", "Articulator 12 mod X base", "BASE", 0), amount("modx_env12", "Articulator 12 mod X envelope", "ENVELOPE"), amount("modx_lfo12", "Articulator 12 mod X LFO", "LFO"), time("modx_length12", "Articulator 12 mod X envelope length", "LENGTH", 500), time("modx_cycle12", "Articulator 12 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base12", "Articulator 12 mod Y base", "BASE", 0), amount("mody_env12", "Articulator 12 mod Y envelope", "ENVELOPE"), amount("mody_lfo12", "Articulator 12 mod Y LFO", "LFO"), time("mody_length12", "Articulator 12 mod Y envelope length", "LENGTH", 500), time("mody_cycle12", "Articulator 12 mod Y LFO cycle", "CYCLE", 350),
    choice("color13", "Articulator 13 color", "COLOR", &COLORS, 13), choice("low13", "Articulator 13 lowest key", "LOWEST", &KEYS, 0), choice("high13", "Articulator 13 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base13", "Articulator 13 velocity base", "BASE", 1000), amount("velocity_env13", "Articulator 13 velocity envelope", "ENVELOPE"), amount("velocity_lfo13", "Articulator 13 velocity LFO", "LFO"), time("velocity_length13", "Articulator 13 velocity envelope length", "LENGTH", 500), time("velocity_cycle13", "Articulator 13 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base13", "Articulator 13 pitch base", "BASE", 0), amount("pitch_env13", "Articulator 13 pitch envelope", "ENVELOPE"), amount("pitch_lfo13", "Articulator 13 pitch LFO", "LFO"), time("pitch_length13", "Articulator 13 pitch envelope length", "LENGTH", 500), time("pitch_cycle13", "Articulator 13 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base13", "Articulator 13 pan base", "BASE", 0), amount("pan_env13", "Articulator 13 pan envelope", "ENVELOPE"), amount("pan_lfo13", "Articulator 13 pan LFO", "LFO"), time("pan_length13", "Articulator 13 pan envelope length", "LENGTH", 500), time("pan_cycle13", "Articulator 13 pan LFO cycle", "CYCLE", 350),
    percent("modx_base13", "Articulator 13 mod X base", "BASE", 0), amount("modx_env13", "Articulator 13 mod X envelope", "ENVELOPE"), amount("modx_lfo13", "Articulator 13 mod X LFO", "LFO"), time("modx_length13", "Articulator 13 mod X envelope length", "LENGTH", 500), time("modx_cycle13", "Articulator 13 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base13", "Articulator 13 mod Y base", "BASE", 0), amount("mody_env13", "Articulator 13 mod Y envelope", "ENVELOPE"), amount("mody_lfo13", "Articulator 13 mod Y LFO", "LFO"), time("mody_length13", "Articulator 13 mod Y envelope length", "LENGTH", 500), time("mody_cycle13", "Articulator 13 mod Y LFO cycle", "CYCLE", 350),
    choice("color14", "Articulator 14 color", "COLOR", &COLORS, 14), choice("low14", "Articulator 14 lowest key", "LOWEST", &KEYS, 0), choice("high14", "Articulator 14 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base14", "Articulator 14 velocity base", "BASE", 1000), amount("velocity_env14", "Articulator 14 velocity envelope", "ENVELOPE"), amount("velocity_lfo14", "Articulator 14 velocity LFO", "LFO"), time("velocity_length14", "Articulator 14 velocity envelope length", "LENGTH", 500), time("velocity_cycle14", "Articulator 14 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base14", "Articulator 14 pitch base", "BASE", 0), amount("pitch_env14", "Articulator 14 pitch envelope", "ENVELOPE"), amount("pitch_lfo14", "Articulator 14 pitch LFO", "LFO"), time("pitch_length14", "Articulator 14 pitch envelope length", "LENGTH", 500), time("pitch_cycle14", "Articulator 14 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base14", "Articulator 14 pan base", "BASE", 0), amount("pan_env14", "Articulator 14 pan envelope", "ENVELOPE"), amount("pan_lfo14", "Articulator 14 pan LFO", "LFO"), time("pan_length14", "Articulator 14 pan envelope length", "LENGTH", 500), time("pan_cycle14", "Articulator 14 pan LFO cycle", "CYCLE", 350),
    percent("modx_base14", "Articulator 14 mod X base", "BASE", 0), amount("modx_env14", "Articulator 14 mod X envelope", "ENVELOPE"), amount("modx_lfo14", "Articulator 14 mod X LFO", "LFO"), time("modx_length14", "Articulator 14 mod X envelope length", "LENGTH", 500), time("modx_cycle14", "Articulator 14 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base14", "Articulator 14 mod Y base", "BASE", 0), amount("mody_env14", "Articulator 14 mod Y envelope", "ENVELOPE"), amount("mody_lfo14", "Articulator 14 mod Y LFO", "LFO"), time("mody_length14", "Articulator 14 mod Y envelope length", "LENGTH", 500), time("mody_cycle14", "Articulator 14 mod Y LFO cycle", "CYCLE", 350),
    choice("color15", "Articulator 15 color", "COLOR", &COLORS, 15), choice("low15", "Articulator 15 lowest key", "LOWEST", &KEYS, 0), choice("high15", "Articulator 15 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base15", "Articulator 15 velocity base", "BASE", 1000), amount("velocity_env15", "Articulator 15 velocity envelope", "ENVELOPE"), amount("velocity_lfo15", "Articulator 15 velocity LFO", "LFO"), time("velocity_length15", "Articulator 15 velocity envelope length", "LENGTH", 500), time("velocity_cycle15", "Articulator 15 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base15", "Articulator 15 pitch base", "BASE", 0), amount("pitch_env15", "Articulator 15 pitch envelope", "ENVELOPE"), amount("pitch_lfo15", "Articulator 15 pitch LFO", "LFO"), time("pitch_length15", "Articulator 15 pitch envelope length", "LENGTH", 500), time("pitch_cycle15", "Articulator 15 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base15", "Articulator 15 pan base", "BASE", 0), amount("pan_env15", "Articulator 15 pan envelope", "ENVELOPE"), amount("pan_lfo15", "Articulator 15 pan LFO", "LFO"), time("pan_length15", "Articulator 15 pan envelope length", "LENGTH", 500), time("pan_cycle15", "Articulator 15 pan LFO cycle", "CYCLE", 350),
    percent("modx_base15", "Articulator 15 mod X base", "BASE", 0), amount("modx_env15", "Articulator 15 mod X envelope", "ENVELOPE"), amount("modx_lfo15", "Articulator 15 mod X LFO", "LFO"), time("modx_length15", "Articulator 15 mod X envelope length", "LENGTH", 500), time("modx_cycle15", "Articulator 15 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base15", "Articulator 15 mod Y base", "BASE", 0), amount("mody_env15", "Articulator 15 mod Y envelope", "ENVELOPE"), amount("mody_lfo15", "Articulator 15 mod Y LFO", "LFO"), time("mody_length15", "Articulator 15 mod Y envelope length", "LENGTH", 500), time("mody_cycle15", "Articulator 15 mod Y LFO cycle", "CYCLE", 350),
    choice("color16", "Articulator 16 color", "COLOR", &COLORS, 16), choice("low16", "Articulator 16 lowest key", "LOWEST", &KEYS, 0), choice("high16", "Articulator 16 highest key", "HIGHEST", &KEYS, 127),
    percent("velocity_base16", "Articulator 16 velocity base", "BASE", 1000), amount("velocity_env16", "Articulator 16 velocity envelope", "ENVELOPE"), amount("velocity_lfo16", "Articulator 16 velocity LFO", "LFO"), time("velocity_length16", "Articulator 16 velocity envelope length", "LENGTH", 500), time("velocity_cycle16", "Articulator 16 velocity LFO cycle", "CYCLE", 350),
    percent("pitch_base16", "Articulator 16 pitch base", "BASE", 0), amount("pitch_env16", "Articulator 16 pitch envelope", "ENVELOPE"), amount("pitch_lfo16", "Articulator 16 pitch LFO", "LFO"), time("pitch_length16", "Articulator 16 pitch envelope length", "LENGTH", 500), time("pitch_cycle16", "Articulator 16 pitch LFO cycle", "CYCLE", 350),
    percent("pan_base16", "Articulator 16 pan base", "BASE", 0), amount("pan_env16", "Articulator 16 pan envelope", "ENVELOPE"), amount("pan_lfo16", "Articulator 16 pan LFO", "LFO"), time("pan_length16", "Articulator 16 pan envelope length", "LENGTH", 500), time("pan_cycle16", "Articulator 16 pan LFO cycle", "CYCLE", 350),
    percent("modx_base16", "Articulator 16 mod X base", "BASE", 0), amount("modx_env16", "Articulator 16 mod X envelope", "ENVELOPE"), amount("modx_lfo16", "Articulator 16 mod X LFO", "LFO"), time("modx_length16", "Articulator 16 mod X envelope length", "LENGTH", 500), time("modx_cycle16", "Articulator 16 mod X LFO cycle", "CYCLE", 350),
    percent("mody_base16", "Articulator 16 mod Y base", "BASE", 0), amount("mody_env16", "Articulator 16 mod Y envelope", "ENVELOPE"), amount("mody_lfo16", "Articulator 16 mod Y LFO", "LFO"), time("mody_length16", "Articulator 16 mod Y envelope length", "LENGTH", 500), time("mody_cycle16", "Articulator 16 mod Y LFO cycle", "CYCLE", 350),
];

/// The knobs of every articulator and target, where the ones shown go on the page.
const OWN: [Control; COUNT - VIEW] = {
    let mut all = [const { Control::Tab(0) }; COUNT - VIEW];
    let mut i = 0;
    while i < COUNT - VIEW {
        let (at, k) = (i % OF_ONE, &KNOB_LIST[VIEW + i]);
        let (cx, cy) = if at < 3 { (52.0 + 66.0 * at as f32, 326.0) } else { (280.0 + 66.0 * ((at - 3) % EACH) as f32, 326.0) };
        all[i] = Control::Knob { id: k.id, cx, cy, r: 18.0, caption: k.cap, bipolar: k.range.0 < 0 };
        i += 1;
    }
    all
};
static KNOBS: [Knob; COUNT] = KNOB_TABLE;
const KNOB_LIST: &[Knob] = &KNOB_TABLE;
/// The same, there only while their target shows.
const OF_TARGET: [Control; COUNT - VIEW] = {
    let mut all = OWN;
    let mut i = 0;
    while i < COUNT - VIEW {
        if i % OF_ONE >= 3 {
            all[i] = Control::When { setting: 1, values: 1 << ((i % OF_ONE - 3) / EACH), control: &OWN_REF[i] };
        }
        i += 1;
    }
    all
};
const OWN_REF: &[Control] = &OWN;
const TARGET_REF: &[Control] = &OF_TARGET;
const PAGE_CONTROLS: &[Control] = &{
    let mut all = [const { Control::Tab(0) }; COUNT - VIEW + 5];
    let mut i = 0;
    while i < COUNT - VIEW {
        all[i] = Control::When { setting: 0, values: 1 << (i / OF_ONE), control: &TARGET_REF[i] };
        i += 1;
    }
    all[i] = Control::Names { id: "articulator", rect: Rect::new(8.0, 8.0, 608.0, 20.0), cols: 16, names: &NUMBERS };
    all[i + 1] = Control::Names { id: "target", rect: Rect::new(8.0, 34.0, 400.0, 20.0), cols: 5, names: TARGET_NAMES };
    all[i + 2] = Control::Names { id: "curve", rect: Rect::new(416.0, 34.0, 200.0, 20.0), cols: 2, names: &["Envelope", "LFO"] };
    all[i + 3] = Control::Graph {
        id: "drawn",
        rect: Rect::new(8.0, 60.0, 608.0, 200.0),
        help: "Draw the curve; right-click brings it back to its start",
        draw,
        edit,
    };
    all[i + 4] = Control::Label { x: 46.0, y: 270.0, text: "NOTES IT TAKES" };
    all
};

super::tool!(LemonNoteEnvelope, NoteEnvelopeKind, "lemon-note-envelope", b"LemonStudioNtEnv", 1,
    "Lemon Note Envelope", "NOTE ENVELOPE", "Lemon Studio's envelopes for what notes carry", KNOBS,
    page 640.0 [Part::Own("ARTICULATORS", 624.0, 346.0, PAGE_CONTROLS)],
    tool Envelopes::default(),
    with { blank: Some(blank) }
);

/// A curve before it is drawn on: a falling envelope, a sine (128 is its middle).
fn start(which: usize, k: usize) -> u8 {
    let x = k as f32 / (LONG - 1) as f32;
    if which == 0 { (255.0 * (1.0 - x) * (1.0 - x)).round() as u8 } else { (127.5 + 127.5 * (std::f32::consts::TAU * x).sin()).round() as u8 }
}

fn blank() -> Vec<u8> {
    let settings = std::iter::once(1).chain(KNOBS.iter().map(|k| k.start)).flat_map(i32::to_le_bytes);
    let curves = (0..ARTICULATORS * TARGETS * 2).flat_map(|c| (0..LONG).map(move |k| start(c % 2, k)));
    settings.chain(curves).collect()
}

fn shown(v: &[i32]) -> usize {
    ((v[0].clamp(0, 15) as usize * TARGETS + v[1].clamp(0, 4) as usize) * 2 + v[2].clamp(0, 1) as usize) * LONG
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], _: Option<(f32, f32)>) {
    view::graph_grid(c, r, &[0.25, 0.5, 0.75], &[0.25, 0.5, 0.75]);
    let Some(values) = kept(raw, COUNT).get(shown(v)..shown(v) + LONG) else { return };
    let of = |x: f32| between(values, x) / 255.0;
    let area = inside(r);
    let zero = if v[2] == 0 { 0.0 } else { 0.5 };
    for i in 0..area.w as usize {
        let y = of(i as f32 / area.w);
        let (top, foot) = (y.max(zero), y.min(zero));
        c.fill_rect(Rect::new(area.x + i as f32, area.bottom() - area.h * top, 1.0, area.h * (top - foot)), brand::MAIN.with_alpha(45));
    }
    view::graph_line(c, r, brand::MAIN, of);
}

fn edit(raw: &[u8], v: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    Some(changed(raw, COUNT, SIZE_OF_CURVES, |b| {
        let values = &mut b[shown(v)..shown(v) + LONG];
        if s.right {
            (0..LONG).for_each(|k| values[k] = start(v[2] as usize, k));
        } else {
            draw_bytes(values, s, 0);
        }
    }))
}

/// The curve at `x`, 0 to 1.
fn between(values: &[u8], x: f32) -> f32 {
    let at = x.clamp(0.0, 1.0) * (LONG - 1) as f32;
    let k = (at as usize).min(LONG - 2);
    let (a, b) = (f32::from(values[k]), f32::from(values[k + 1]));
    a + (b - a) * (at - k as f32)
}

/// A sounding note, what it was given from outside, and what it was sent last.
#[derive(Clone, Copy)]
struct Voice {
    own: Note,
    note: Note,
    seconds: f32,
    /// The articulators that take it, a bit each.
    by: u16,
}

pub struct Envelopes {
    v: [i32; COUNT],
    curves: Vec<u8>,
    held: Held,
    voices: Vec<Voice>,
    /// The targets each articulator moves at all, a bit each.
    moves: [u8; ARTICULATORS],
}

impl Default for Envelopes {
    fn default() -> Self {
        let curves = (0..SIZE_OF_CURVES).map(|i| start(i / LONG % 2, i % LONG)).collect();
        Envelopes { v: std::array::from_fn(|k| KNOBS[k].start), curves, held: Held::default(), voices: Vec::with_capacity(512), moves: [0; ARTICULATORS] }
    }
}

impl Envelopes {
    fn setting(&self, a: usize, target: usize, k: usize) -> i32 {
        self.v[VIEW + a * OF_ONE + 3 + target * EACH + k]
    }

    /// What the articulators make of `own` after `seconds`.
    fn at(&self, own: &Note, by: u16, seconds: f32) -> Note {
        let mut note = *own;
        for a in (0..ARTICULATORS).filter(|a| by >> a & 1 == 1) {
            for (t, shape) in SHAPES.into_iter().enumerate().filter(|(t, _)| self.moves[a] >> t & 1 == 1) {
                let [base, env, lfo] = [0, 1, 2].map(|k| self.setting(a, t, k) as f32 / 1000.0);
                let [length, cycle] = [3, 4].map(|k| KNOBS[VIEW + 3 + k].value(self.setting(a, t, k)) as f32 / 1000.0);
                let curves = &self.curves[(a * TARGETS + t) * 2 * LONG..][..2 * LONG];
                let e = between(&curves[..LONG], seconds / length) / 255.0;
                let l = between(&curves[LONG..], (seconds / cycle).fract()) / 127.5 - 1.0;
                let x = base + env * e + lfo * l;
                let was = own.shape(shape);
                let new = match shape {
                    Shape::Gain => note.gain * x.clamp(0.0, 1.0),
                    Shape::Pitch => note.pitch + PITCH * x.clamp(-1.0, 1.0),
                    _ => (note.shape(shape) + x).clamp(-1.0, 1.0),
                };
                if new.is_finite() && was.is_finite() {
                    note.set_shape(shape, new);
                }
            }
        }
        note
    }
}

impl Tool for Envelopes {
    fn set(&mut self, v: &[i32]) {
        if self.v == *v {
            return;
        }
        self.v.copy_from_slice(v);
        for a in 0..ARTICULATORS {
            self.moves[a] = (0..TARGETS).filter(|&t| [0, 1, 2].map(|k| self.setting(a, t, k)) != [if t == 0 { 1000 } else { 0 }, 0, 0]).map(|t| 1 << t).sum();
        }
    }

    fn set_state(&mut self, raw: &[u8]) {
        if let Some(b) = kept(raw, COUNT).get(..SIZE_OF_CURVES) {
            self.curves.copy_from_slice(b);
        }
    }

    fn reset(&mut self) {
        self.held.clear();
        self.voices.clear();
    }

    fn process(&mut self, block: &Block, events: &[(u32, Event)], out: &mut Events) {
        let mut next = 0;
        let mut at = 0;
        while at < block.frames {
            let to = (at + EVERY).min(block.frames);
            // The voices move at the start of each stretch, then the notes in it start and end.
            for i in 0..self.voices.len() {
                let v = self.voices[i];
                let new = self.at(&v.own, v.by, v.seconds);
                for shape in SHAPES {
                    if (new.shape(shape) - v.note.shape(shape)).abs() > 1e-4 {
                        out.push((at as u32, Event::Shape(v.note, shape, new.shape(shape))));
                    }
                }
                self.voices[i].note = Note { ..new };
                self.voices[i].seconds += (to - at) as f32 / block.rate;
            }
            while let Some(&(frame, event)) = events.get(next).filter(|e| (e.0 as usize) < to || to == block.frames) {
                next += 1;
                match event {
                    Event::On(n) => {
                        let takes = |a: &usize| {
                            let v = &self.v[VIEW + a * OF_ONE..];
                            self.moves[*a] != 0 && (v[0] == 0 || v[0] == i32::from(n.color) + 1) && (v[1]..=v[2]).contains(&i32::from(n.key))
                        };
                        let by: u16 = (0..ARTICULATORS).filter(takes).map(|a| 1 << a).sum();
                        let Some(new) = self.held.start(&n, self.at(&n, by, 0.0)) else { continue };
                        out.push((frame, Event::On(new)));
                        if by != 0 && self.voices.len() < self.voices.capacity() {
                            self.voices.push(Voice { own: Note { id: new.id, ..n }, note: new, seconds: (to as f32 - frame as f32) / block.rate, by });
                        }
                    }
                    Event::Off(n, velocity) => {
                        for new in self.held.of(&n) {
                            self.voices.retain(|v| v.note.id != new.id);
                        }
                        self.held.end(frame, &n, velocity, out);
                    }
                    Event::Shape(n, shape, x) => {
                        for new in self.held.of(&n) {
                            match self.voices.iter_mut().find(|v| v.note.id == new.id) {
                                Some(v) => v.own.set_shape(shape, x),
                                None => out.push((frame, Event::Shape(*new, shape, x))),
                            }
                        }
                    }
                }
            }
            at = to;
        }
    }

    fn busy(&self) -> bool {
        !self.voices.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    fn with(settings: &[(&str, i32)]) -> Envelopes {
        let mut v = SPEC.start();
        for (id, x) in settings {
            v[SPEC.index(id).unwrap()] = *x;
        }
        let mut t = Envelopes::default();
        t.set(&v);
        t
    }

    fn moves(events: &Events, of: Shape) -> Vec<f32> {
        events.iter().filter_map(|e| match e.1 {
            Event::Shape(_, s, x) if s == of => Some(x),
            _ => None,
        }).collect()
    }

    #[test]
    fn a_color_gets_its_articulators_envelope_and_the_others_nothing() {
        let mut t = with(&[("pitch_env2", 250), ("pitch_length2", 300)]);
        let mut out = play(&mut t, &[(0, Event::On(note(60, 0))), (0, Event::On(note(64, 1)))]);
        assert_eq!(starts(&out).iter().map(|n| n.pitch).collect::<Vec<_>>(), [0.0, 12.0]);
        assert!(t.busy());
        for _ in 0..20 {
            out.extend(play(&mut t, &[]));
        }
        let bends = moves(&out, Shape::Pitch);
        assert!(bends.windows(2).all(|w| w[1] < w[0]), "{bends:?}");
        assert_eq!(*bends.last().unwrap(), 0.0);
        play(&mut t, &[(0, Event::Off(note(64, 1), 0.0))]);
        assert!(!t.busy());
    }

    #[test]
    fn an_lfo_swings_the_pan_and_adds_to_the_notes_own() {
        let mut t = with(&[("color1", 0), ("low1", 60), ("pan_lfo1", 500), ("pan_cycle1", 300), ("velocity_base1", 500)]);
        let mut out = play(&mut t, &[(0, Event::On(Note { pan: 0.25, ..note(60, 7) })), (0, Event::On(note(59, 7)))]);
        assert_eq!(starts(&out).iter().map(|n| n.gain).collect::<Vec<_>>(), [0.5, 1.0]);
        for _ in 0..40 {
            out.extend(play(&mut t, &[]));
        }
        let pans = moves(&out, Shape::Pan);
        let (low, high) = pans.iter().fold((1.0f32, -1.0f32), |(a, b), x| (a.min(*x), b.max(*x)));
        assert!((low + 0.25).abs() < 0.02 && (high - 0.75).abs() < 0.02, "{low} {high}");
    }

    #[test]
    fn a_drawn_curve_is_kept() {
        let mut s = Stroke { from: (0.0, 1.0), to: (1.0, 1.0), first: true, right: false, held: 0, ..Default::default() };
        let mut v = SPEC.start();
        (v[0], v[1], v[2]) = (3, 2, 1);
        let raw = edit(&blank(), &v, &mut s).unwrap();
        let mut t = Envelopes::default();
        t.set_state(&raw);
        assert_eq!(t.curves[shown(&v)..][..LONG], [255; LONG]);
        assert_eq!(t.curves[shown(&v) - LONG..][..LONG], Envelopes::default().curves[..LONG]);
    }
}
