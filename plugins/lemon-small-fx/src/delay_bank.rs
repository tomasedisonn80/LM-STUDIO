// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Delay Bank: eight delays with filters and grains that feed one another, in the manner of Fruity Delay Bank.
//! The sound is `os_engine::effects::delay_bank`.

use nih_plug::prelude::*;
use os_engine::effects::delay_bank::{self as dsp, DelayBank, BANKS, GLOBAL, KNOBS, PARAMS};

use crate::page::{effect, Part};
use crate::params::{loose_int, set_field, set_setting, whole_byte};

/// Where the settings are after the version: four ints, sixteen for each bank, the oversampling, then 32 bytes for
/// each bank, some of them ints.
const FIELDS: [usize; PARAMS] = {
    let mut at = [0; PARAMS];
    at[dsp::WET] = 1;
    at[dsp::IN] = 2;
    at[dsp::FEEDBACK] = 3;
    at[dsp::OVERSAMPLE] = 4 + 16 * BANKS;
    let ints = [
        dsp::PAN, dsp::VOLUME, dsp::CUTOFF, dsp::RESONANCE, dsp::GAIN, dsp::FB_PAN, dsp::FB_VOLUME, dsp::SEPARATION, dsp::TIME, dsp::OFFSET,
        dsp::FB_CUTOFF, dsp::FB_RESONANCE, dsp::FB_GAIN, dsp::OUT_PAN, dsp::OUT_VOLUME, dsp::NEXT,
    ];
    let mut b = 0;
    while b < BANKS {
        let mut k = 0;
        while k < ints.len() {
            at[dsp::of(b, ints[k])] = 4 + 16 * b + k;
            k += 1;
        }
        let o = 4 * (5 + 16 * BANKS) + 32 * b;
        at[dsp::of(b, dsp::TYPE)] = loose_int(o);
        at[dsp::of(b, dsp::SLOPE)] = loose_int(o + 4);
        at[dsp::of(b, dsp::FB_TYPE)] = loose_int(o + 8);
        at[dsp::of(b, dsp::FB_SLOPE)] = loose_int(o + 12);
        at[dsp::of(b, dsp::POST)] = whole_byte(o + 16);
        at[dsp::of(b, dsp::MODE)] = whole_byte(o + 17);
        at[dsp::of(b, dsp::DIVISION)] = loose_int(o + 20);
        at[dsp::of(b, dsp::SHAPE)] = loose_int(o + 25);
        at[dsp::of(b, dsp::ON)] = whole_byte(o + 29);
        at[dsp::of(b, dsp::LEAVE)] = whole_byte(o + 30);
        at[dsp::of(b, dsp::TEMPO)] = whole_byte(o + 31);
        b += 1;
    }
    at
};

const VERSION: i32 = 16;

fn blank() -> Vec<u8> {
    let mut b = vec![0; 4 + 4 * (5 + 16 * BANKS) + 32 * BANKS];
    set_field(&mut b, 0, VERSION);
    for (k, s) in KNOBS.iter().enumerate() {
        set_setting(SPEC, &mut b, k, s.start);
    }
    b
}

effect!(LemonDelayBank, DelayBankKind, "lemon-delay-bank", b"LemonStudioDlyBk", [Delay, Filter], Delay,
    "Lemon Delay Bank", "DELAY BANK", "Lemon Studio's bank of eight filter delays", KNOBS,
    page 640.0 [
        Part::Knobs("LEVELS", GLOBAL), Part::Row,
        Part::Tabs(&["Bank 1", "Bank 2", "Bank 3", "Bank 4", "Bank 5", "Bank 6", "Bank 7", "Bank 8"]),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
        Part::Tab, Part::Knobs("IN", 3), Part::Knobs("FILTER", 6), Part::Row, Part::Knobs("FEEDBACK", 8), Part::Row,
        Part::Knobs("FEEDBACK FILTER", 5), Part::Knobs("GRAIN", 2), Part::Knobs("OUT", 3),
    ],
    sound DelayBank::new,
    with { rings: true, version: Some(VERSION), fields: &FIELDS, blank: Some(blank) },
    ports { const USES_TRANSPORT: bool = true; }
);
