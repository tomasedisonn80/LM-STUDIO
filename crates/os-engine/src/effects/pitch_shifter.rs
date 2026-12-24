// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's pitch shifter (Lemon Pitch Shifter): a voice engine that follows the pitch and moves the formants
//! apart from it, a music engine made of grains, and a delay that can be fed from either side of them.
//!
//! The controls and the three delay modes follow Image-Line's public manual page of Pitch Shifter; the engines are
//! Lemon Studio's own ([`super::voice`], [`super::grains`]).

use super::grains::{Grains, Shape};
use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};
use super::voice::{note_of, ratio, Shifter, Sing};

pub const ENGINE: usize = 0;
pub const PITCH: usize = 1;
pub const FORMANT: usize = 2;
pub const CORRECTION: usize = 3;
pub const PITCH_MODE: usize = 4;
pub const DETECTOR: usize = 5;
pub const CHANNEL: usize = 6;
pub const DURATION: usize = 7;
pub const DENSITY: usize = 8;
pub const JITTER: usize = 9;
pub const RANDOM: usize = 10;
pub const DELAY: usize = 11;
pub const SYNC: usize = 12;
pub const DELAY_MODE: usize = 13;
pub const FEEDBACK: usize = 14;
pub const MIX: usize = 15;
pub const PARAMS: usize = 16;

const SEMITONES: Unit = Unit::Linear(0.01, 2, " st");

pub const KNOBS: [Knob; PARAMS] = [
    choice("engine", "Engine", "ENGINE", &["Voice", "Music"], 0),
    knob("pitch", "Pitch", "PITCH", (-1200, 1200), 0, SEMITONES),
    knob("formant", "Formant", "FORMANT", (-1200, 1200), 0, SEMITONES),
    percent("correction", "Formant correction", "CORRECT", 0),
    choice("pitch-mode", "Pitch mode", "PITCH MODE", &["Relative", "C4", "C5", "C6"], 0),
    choice("detector", "Pitch detector", "DETECTOR", &["Fast", "Accurate"], 0),
    choice("channel", "Analysis channel", "ANALYSE", &["Left", "Right", "Left+Right"], 2),
    knob("duration", "Grain duration", "DURATION", (0, 1000), 600, Unit::Log(5.0, 500.0, "ms")),
    knob("density", "Grain density", "DENSITY", (10, 80), 40, Unit::Linear(0.1, 1, "")),
    percent("jitter", "Grain jitter", "JITTER", 0),
    percent("random", "Grain random", "RAND", 0),
    knob("delay", "Delay", "DELAY", (0, 1000), 0, Unit::Curve(delay_ms, "ms")),
    switch("sync", "Delay tempo sync", "SYNC", 0),
    choice("delay-mode", "Delay mode", "DELAY MODE", &["Post", "Pre", "No shift"], 1),
    percent("feedback", "Feedback", "FEEDBACK", 0),
    percent("mix", "Mix", "MIX", 1000),
];

fn delay_ms(x: f64) -> f64 {
    2000.0 * x * x
}

/// The delay in beats when it follows the tempo: sixteenths up to four beats.
pub fn beats(v: i32) -> f32 {
    (v.clamp(0, 1000) as f32 * 16.0 / 1000.0).round() / 4.0
}

pub struct PitchShifter {
    rate: u32,
    bpm: f64,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    shifter: Shifter,
    grains: Grains,
    echo: [Line; 2],
    dry: [Line; 2],
    back: [f32; 2],
    delay: Glide,
    pitch: Glide,
    formant: Glide,
    mix: Glide,
}

fn window(rate: u32, accurate: i32) -> usize {
    (if accurate != 0 { 2048 } else { 1024 }) * ((rate as usize + 24000) / 48000).clamp(1, 4)
}

impl PitchShifter {
    pub fn new(rate: u32, v: &[i32]) -> PitchShifter {
        let ints: [i32; PARAMS] = std::array::from_fn(|k| v[k]);
        let mut p = PitchShifter {
            rate,
            bpm: 120.0,
            v: [0.0; PARAMS],
            shifter: Shifter::new(rate, window(rate, ints[DETECTOR]), 1),
            grains: Grains::new(rate as usize / 2),
            echo: std::array::from_fn(|_| Line::new(4 * rate as usize)),
            dry: std::array::from_fn(|_| Line::new(window(rate, 1))),
            back: [0.0; 2],
            delay: Glide::new(rate, 0.0),
            pitch: Glide::new(rate, 0.0),
            formant: Glide::new(rate, 0.0),
            mix: Glide::new(rate, 1.0),
            ints,
        };
        p.derive();
        [&mut p.delay, &mut p.pitch, &mut p.formant, &mut p.mix].into_iter().for_each(Glide::end);
        p
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = &self.v;
        let seconds = if v[SYNC] > 0.5 { beats(self.ints[DELAY]) * 60.0 / self.bpm as f32 } else { v[DELAY] / 1000.0 };
        self.delay.set((seconds * self.rate as f32).min(self.echo[0].most()));
        self.pitch.set(v[PITCH]);
        self.formant.set(v[FORMANT]);
        self.mix.set(v[MIX] / 100.0);
    }

    #[inline]
    fn shift(&mut self, x: [f32; 2]) -> [f32; 2] {
        let v = &self.v;
        let (pitch, formant) = (self.pitch.next(), self.formant.next());
        if v[ENGINE] > 0.5 {
            let s = Shape {
                ratio: ratio(pitch),
                length: v[DURATION] / 1000.0 * self.rate as f32,
                density: v[DENSITY],
                jitter: v[JITTER] / 100.0,
                random: v[RANDOM] / 100.0,
            };
            return self.grains.next(x, &s);
        }
        let shift = match v[PITCH_MODE] as i32 {
            0 => pitch,
            // Flattened to a C (C5 is the middle one, note 60) and moved from there.
            m => self.shifter.pitch().map_or(0.0, |hz| 36.0 + 12.0 * m as f32 + pitch - note_of(hz)),
        };
        let sing = Sing {
            ratio: ratio(shift),
            formant: ratio(formant + shift * v[CORRECTION] / 100.0).clamp(0.25, 4.0),
            gain: 1.0,
            pan: 0.0,
            width: 1.0,
        };
        let (wet, dry, air) = self.shifter.next(x, &[sing]);
        std::array::from_fn(|c| wet[c] + (dry[c] - wet[c]) * air)
    }
}

impl Planar for PitchShifter {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            let was = [self.ints[DETECTOR], self.ints[CHANNEL]];
            self.ints.copy_from_slice(&v[..PARAMS]);
            if was != [self.ints[DETECTOR], self.ints[CHANNEL]] {
                self.shifter = Shifter::new(self.rate, window(self.rate, self.ints[DETECTOR]), 1);
                self.shifter.listen([[2.0, 0.0], [0.0, 2.0], [1.0, 1.0]][self.ints[CHANNEL].clamp(0, 2) as usize]);
            }
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = PitchShifter { bpm: self.bpm, ..PitchShifter::new(rate, &self.ints) };
        self.derive();
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate);
    }
    fn set_tempo(&mut self, bpm: f64) {
        if bpm != self.bpm && bpm > 0.0 {
            self.bpm = bpm;
            self.derive();
        }
    }
    fn latency(&self) -> usize {
        if self.v[ENGINE] > 0.5 { 0 } else { self.shifter.latency() }
    }
    fn hold(&self) -> f32 {
        12.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let feedback = 0.98 * self.v[FEEDBACK] / 100.0;
        let mode = self.v[DELAY_MODE] as i32;
        let late = self.latency();
        for (l, r) in left.iter_mut().zip(right) {
            let x = [*l, *r];
            let delay = self.delay.next();
            for c in 0..2 {
                self.dry[c].write(x[c]);
            }
            let echo: [f32; 2] = if delay < 1.0 { [0.0; 2] } else { std::array::from_fn(|c| self.echo[c].read(delay - 1.0)) };
            let wet = match mode {
                // Delayed, then shifted, and round again.
                0 => {
                    let into: [f32; 2] = std::array::from_fn(|c| x[c] + self.back[c] * feedback);
                    for c in 0..2 {
                        self.echo[c].write(into[c]);
                    }
                    let wet = self.shift(if delay < 1.0 { into } else { echo });
                    self.back = if delay < 1.0 { [0.0; 2] } else { wet };
                    wet
                }
                // Shifted at once; every echo is shifted again.
                1 => {
                    let wet = self.shift(std::array::from_fn(|c| x[c] + echo[c] * feedback));
                    for c in 0..2 {
                        self.echo[c].write(wet[c]);
                    }
                    wet
                }
                _ => {
                    let wet = self.shift(x);
                    std::array::from_fn(|c| {
                        let y = wet[c] + echo[c] * feedback;
                        self.echo[c].write(y);
                        y
                    })
                }
            };
            let mix = self.mix.next();
            let dry: [f32; 2] = std::array::from_fn(|c| self.dry[c].back(late));
            // A loop that grows is held, not cut off.
            let wet = wet.map(|x| if x.abs() > 1.5 { (1.5 + (x.abs() - 1.5).tanh()).copysign(x) } else { x });
            (*l, *r) = (dry[0] + (wet[0] - dry[0]) * mix, dry[1] + (wet[1] - dry[1]) * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> PitchShifter {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        PitchShifter::new(RATE, &v)
    }

    #[test]
    fn both_engines_move_a_tone_to_its_place() {
        let x = sine(400.0, 0.5, 72000);
        for engine in 0..2 {
            for st in [-12, 7, 12] {
                let (y, _) = run(&mut with(&[(ENGINE, engine), (PITCH, st * 100), (CORRECTION, 1000)]), &x, &x);
                let hz = 400.0 * f64::from(ratio(st as f32));
                let there = level(&y[24000..], hz);
                assert!(there > 0.15 && level(&y[24000..], 400.0) < 0.3 * there, "{engine} {st} {there}");
            }
        }
    }

    #[test]
    fn untouched_music_is_the_sound_itself() {
        let x = sine(400.0, 0.5, 48000);
        let (y, _) = run(&mut with(&[(ENGINE, 1)]), &x, &x);
        assert!((level(&y[24000..], 400.0) - 0.5).abs() < 0.01);
    }

    #[test]
    fn absolute_mode_sings_a_c() {
        let x: Vec<f32> = sine(233.0, 0.4, 72000).iter().zip(sine(466.0, 0.2, 72000)).map(|(a, b)| a + b).collect();
        let (y, _) = run(&mut with(&[(PITCH_MODE, 2)]), &x, &x);
        assert!(level(&y[24000..], 261.63) > 0.2);
    }

    #[test]
    fn echoes_come_where_each_mode_puts_them() {
        let mut x = vec![0.0; 48000];
        sine(400.0, 0.8, 4000).iter().enumerate().for_each(|(i, v)| x[i] = *v);
        let set = |mode| [(ENGINE, 1), (DURATION, 300), (PITCH, 1200), (DELAY, 500), (DELAY_MODE, mode), (FEEDBACK, 700)];
        // 500 ms: the first echo from frame 24000.
        let heard = |mode: i32, hz: f64, at: usize| {
            let (y, _) = run(&mut with(&set(mode)), &x, &x);
            level(&y[at + 1000..at + 3500], hz)
        };
        assert!(heard(0, 800.0, 0) < 0.02 && heard(0, 800.0, 24000) > 0.15);
        assert!(heard(1, 800.0, 0) > 0.15 && heard(1, 1600.0, 24000) > 0.1);
        assert!(heard(2, 800.0, 0) > 0.15 && heard(2, 800.0, 24000) > 0.1);
    }
}
