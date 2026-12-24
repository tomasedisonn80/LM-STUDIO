// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Fitting an audio clip's sample to the song's tempo.

#![allow(deprecated)] // model changes are the app's single project history edit

use os_model::{ClipSource, stretch_mode};

use crate::edit::playlist as pl;
use crate::session::Session;

/// Stretches channel `ch`, whose sample lasts `secs` at `bpm`, so that its beats are the song's (now at `song_bpm`),
/// from now on at any tempo. Its clips keep showing the same part of the sample. A channel that resamples is switched
/// to Auto, which keeps the pitch.
pub fn fit_to_tempo(s: &mut Session, ch: u16, secs: f64, bpm: f64, song_bpm: f64) {
    let tick_bpm = s.project.tick_tempo(song_bpm.max(1.0));
    let p = s.project.get_mut();
    let Some(row) = p.channels.iter().position(|c| c.index == ch) else { return };
    let sound = &mut p.channels[row].sound;
    let before = sound.stretch_factor(secs, tick_bpm);
    sound.set_stretch_time(secs * bpm / 60.0);
    if sound.stretch_mode() == stretch_mode::RESAMPLE {
        sound.stretch[3] = stretch_mode::AUTO as u32;
    }
    let ratio = sound.stretch_factor(secs, tick_bpm) / before.max(1e-9);
    let sound = sound.clone();
    for clip in &mut pl::arr_mut(s).clips {
        if clip.source == ClipSource::Channel(ch) {
            clip.length = ((f64::from(clip.length) * ratio).round() as u32).max(1);
            clip.timeline_length = None;
        }
    }
    s.plugins.set_sampler_stretch(row, &sound);
    s.touched.clips = true;
    s.dirty = true;
}
