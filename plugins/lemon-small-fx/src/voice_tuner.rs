// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Voice Tuner: pitch correction, harmonies and an arpeggiator for one voice. The sound is
//! `os_engine::effects::voice_tuner`.

use nih_plug::prelude::*;
use os_engine::effects::voice_tuner::{self as dsp, VoiceTuner, KNOBS};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};

effect!(LemonVoiceTuner, VoiceTunerKind, "lemon-voice-tuner", b"LemonStudioVTune", [PitchShifter, PitchCorrection], PitchShift,
    "Lemon Voice Tuner", "VOICE TUNER", "Lemon Studio's pitch correction and voice harmonies", KNOBS,
    page 760.0 [
        Part::Picture("PITCH", "keys", 250.0, 62.0, keys), Part::Knobs("VOICES", 6), Part::Row,
        Part::Knobs("CUSTOM SCALE", 12), Part::Row,
        Part::Knobs("PITCH CORRECTION", 6), Part::Knobs("MIDI", 3), Part::Row,
        Part::Knobs("VOICE VARIATION", 7), Part::Knobs("VIBRATO", 2), Part::Row,
        Part::Knobs("PARALLEL VOICES", 9), Part::Row,
        Part::Knobs("ARPEGGIATOR", 7),
    ],
    sound VoiceTuner::new,
    ports {
        const USES_TRANSPORT: bool = true;
        const MIDI_INPUT: MidiConfig = MidiConfig::Basic;
    }
);

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// An octave of keys with the active ones lit, the note sung and the one it is drawn to, and by how much.
fn keys(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let active = dsp::active(v);
    let w = (r.w - 16.0) / 12.0;
    let at = |note: f32| r.x + 8.0 + (note.rem_euclid(12.0) + 0.5) * w;
    for k in 0..12usize {
        let black = matches!(k, 1 | 3 | 6 | 8 | 10);
        let key = Rect::new(r.x + 9.0 + k as f32 * w, r.y + 8.0, w - 2.0, if black { 20.0 } else { 28.0 });
        c.fill_rrect(key, 2.0, if active >> k & 1 == 1 { brand::MAIN } else { plug::TRACK });
    }
    let [sung, note, out, voices, ..] = live.values;
    let f = Font::new(11);
    if sung > 0.0 {
        c.fill_rect(Rect::new(at(sung).round(), r.y + 6.0, 1.0, 34.0), brand::TEXT);
        let cents = 100.0 * (out - sung);
        let k = (note.round() as i32).rem_euclid(12) as usize;
        let text = format!("{}{}   {cents:+.0} cents   {voices:.0} voice{}", NOTES[k], (note.round() as i32).div_euclid(12), if voices == 1.0 { "" } else { "s" });
        c.text(f, r.x + 9.0, r.bottom() - 18.0, brand::TEXT, &text);
    } else {
        c.text(f, r.x + 9.0, r.bottom() - 18.0, plug::DIM, os_ui::lang::t("No pitch"));
    }
}
