// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the tests of every deep synthesizer ask.

use std::sync::Arc;

use crate::voices::{Sound, Voices};
use crate::Instrument;

/// A note's key, velocity, start and end (seconds).
pub(crate) type Played = (u8, f32, f32, f32);

const RATE: f32 = 44100.0;

pub(crate) fn place<I: Instrument>(id: &str) -> usize {
    I::defs().iter().position(|d| d.id == id).unwrap_or_else(|| panic!("{} has no {id}", I::NAME))
}

pub(crate) struct Heard {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Voices that still sounded at the end.
    pub rings: bool,
}

impl Heard {
    pub fn peak(&self) -> f32 {
        self.l.iter().chain(&self.r).fold(0.0, |a, b| a.max(b.abs()))
    }
    /// The level between two moments, seconds.
    pub fn rms(&self, from: f32, to: f32) -> f32 {
        let x = &self.l[(from * RATE) as usize..((to * RATE) as usize).min(self.l.len())];
        (x.iter().map(|s| s * s).sum::<f32>() / x.len() as f32).sqrt()
    }
    /// How much of `hz` the left side holds between two moments.
    pub fn tone(&self, hz: f32, from: f32, to: f32) -> f32 {
        let x = &self.l[(from * RATE) as usize..((to * RATE) as usize).min(self.l.len())];
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for (i, s) in x.iter().enumerate() {
            let p = std::f64::consts::TAU * f64::from(hz) * i as f64 / f64::from(RATE);
            let window = 1.0 - (std::f64::consts::TAU * i as f64 / x.len() as f64).cos();
            a += f64::from(*s) * p.cos() * window;
            b += f64::from(*s) * p.sin() * window;
        }
        (2.0 * a.hypot(b) / x.len() as f64) as f32
    }
}

/// A mono audio file of 44.1 kHz with these samples, there as long as it is kept.
pub(crate) fn wav(x: &[f32]) -> tempfile::NamedTempFile {
    let mut b = b"RIFF".to_vec();
    b.extend((36 + 2 * x.len() as u32).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u16, 1].into_iter().flat_map(u16::to_le_bytes));
    b.extend([44100u32, 88200].into_iter().flat_map(u32::to_le_bytes));
    b.extend([2u16, 16].into_iter().flat_map(u16::to_le_bytes));
    b.extend(b"data");
    b.extend((2 * x.len() as u32).to_le_bytes());
    b.extend(x.iter().flat_map(|x| ((x * 32767.0) as i16).to_le_bytes()));
    let file = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
    std::fs::write(file.path(), b).unwrap();
    file
}

pub(crate) fn play<I: Instrument>(
    set: &[(&str, i32)],
    text: &str,
    notes: &[Played],
    seconds: f32,
    wheel: f32,
) -> Heard {
    let mut v: Vec<i32> = I::defs().iter().map(|d| d.start).collect();
    for (id, x) in set {
        v[place::<I>(id)] = *x;
    }
    let mut voices = Voices::<I>::new(RATE);
    voices.wheel = wheel;
    voices.sound.take(I::Sound::load(text).map(Arc::new));
    let n = (seconds * RATE) as usize;
    let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
    let mut events: Vec<(usize, u8, Option<f32>)> = notes
        .iter()
        .flat_map(|&(key, velocity, from, to)| {
            [((from * RATE) as usize, key, Some(velocity)), ((to * RATE) as usize, key, None)]
        })
        .filter(|e| e.0 < n)
        .collect();
    events.sort_by_key(|e| (e.0, e.2.is_some()));
    let mut at = 0;
    for (t, key, velocity) in events {
        voices.render(&mut l[at..t], &mut r[at..t], &v);
        at = t;
        match velocity {
            Some(velocity) => voices.note_on(key, velocity, None, &v),
            None => voices.note_off(key, None, &v),
        }
    }
    voices.render(&mut l[at..], &mut r[at..], &v);
    Heard { l, r, rings: voices.has_voices() }
}

/// Every setting at both ends leaves a finite sound of a sane level, and every one changes it but those in `silent`
/// (settings that only a certain way of playing shows). `base` switches on what the settings belong to, `seconds` is
/// how long they get to show.
pub(crate) fn every_setting_counts<I: Instrument>(base: &[(&str, i32)], silent: &[&str], seconds: f32) {
    let notes = [(45, 0.6, 0.0, 0.5), (57, 1.0, 0.25, 0.7), (64, 0.7, 0.72, 0.8)]
        .map(|(k, v, a, b)| (k, v, a * seconds, b * seconds));
    let play = |set: &[(&str, i32)]| play::<I>(set, "", &notes, seconds, 0.7);
    let plain = play(base);
    assert!(plain.peak() > 0.02, "{} is silent", I::NAME);
    let mut dead = Vec::new();
    for d in I::defs() {
        let mut most = 0.0f32;
        for x in [d.range.0, d.range.1, (d.range.0 + d.range.1) / 2] {
            let mut set = base.to_vec();
            set.push((d.id, x));
            let h = play(&set);
            let peak = h.peak();
            assert!(
                h.l.iter().chain(&h.r).all(|s| s.is_finite()) && peak < 10.0,
                "{} {} at {x}: {peak}",
                I::NAME,
                d.id
            );
            most =
                h.l.iter().zip(&plain.l).chain(h.r.iter().zip(&plain.r)).fold(most, |m, (a, b)| m.max((a - b).abs()));
        }
        if most < 1e-5 && !silent.contains(&d.id) {
            dead.push(d.id);
        }
    }
    assert!(dead.is_empty(), "{}: these change nothing: {dead:?}", I::NAME);
}

/// A new instance plays in tune at a middling level and falls silent after its note.
pub(crate) fn starts_well<I: Instrument>() {
    let h = play::<I>(&[], "", &[(57, 0.8, 0.0, 0.8)], 6.0, 0.0);
    let peak = h.peak();
    assert!((0.08..1.0).contains(&peak), "{} peaks at {peak}", I::NAME);
    assert!(!h.rings, "{} still rings", I::NAME);
    // The note's own partials outweigh ones a quarter tone beside them.
    let sum = |by: f32| (1..5).map(|k| h.tone(220.0 * by * k as f32, 0.1, 0.8)).sum::<f32>();
    let (on, off) = (sum(1.0), sum(1.03));
    assert!(on > 4.0 * off, "{} out of tune: {on} {off}", I::NAME);
}
