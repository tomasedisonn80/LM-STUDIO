// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's turntable (Lemon Turntable): a sample on a platter that a knob turns, plays and stops with weight.
//!
//! The controls follow Image-Line's public manual page of Fruity Scratcher. Control by a timecode record is not here.

use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};
use crate::sample::Sample;

pub const PLATTER: usize = 0;
pub const DIRECTION: usize = 1;
pub const HOLD: usize = 2;
pub const SPEED: usize = 3;
pub const ACCELERATION: usize = 4;
pub const SENSITIVITY: usize = 5;
pub const SMOOTH: usize = 6;
pub const PAN: usize = 10;
pub const VOLUME: usize = 11;
pub const MUTE: usize = 12;
pub const PARAMS: usize = 13;
/// The version, the settings, then the file's path.
const HEAD: usize = 4 + 4 * PARAMS;

const SMOOTHING: Unit = Unit::Linear(0.1, 1, " ms");
pub const KNOBS: [Knob; PARAMS] = [
    knob("platter", "Platter", "PLATTER", (0, 10000), 5000, Unit::Linear(0.036, 2, " degrees")),
    choice("direction", "Direction", "PLAY", &["Backwards", "Pause", "Forward"], 1),
    switch("hold", "Hold", "HOLD", 0),
    knob("speed", "Speed", "SPD", (0, 1000), 500, Unit::Log(0.25, 4.0, "x")),
    percent("acceleration", "Acceleration", "ACC", 700),
    percent("sensitivity", "Sensitivity", "SEN", 500),
    knob("smooth-1", "Smooth 1", "SMOOTH 1", (0, 500), 40, SMOOTHING),
    knob("smooth-2", "Smooth 2", "SMOOTH 2", (0, 500), 20, SMOOTHING),
    knob("smooth-3", "Smooth 3", "SMOOTH 3", (0, 500), 10, SMOOTHING),
    knob("smooth-4", "Smooth 4", "SMOOTH 4", (0, 500), 0, SMOOTHING),
    knob("pan", "Pan", "PAN", (-1000, 1000), 0, PERCENT),
    percent("volume", "Volume", "VOL", 800),
    switch("mute", "Mute", "MUTE", 0),
];

pub fn default_state() -> Vec<u8> {
    std::iter::once(1).chain(starts(&KNOBS)).flat_map(i32::to_le_bytes).collect()
}

/// The sample's path in a saved state.
pub fn path_of(raw: &[u8]) -> String {
    raw.get(HEAD..).map_or(String::new(), |b| String::from_utf8_lossy(b).into_owned())
}

pub fn with_path(raw: &[u8], path: &str) -> Vec<u8> {
    let mut out = if raw.len() < HEAD { default_state() } else { raw.to_vec() };
    out.truncate(HEAD);
    out.extend(path.as_bytes());
    out
}

/// A record turns 33 1/3 times a minute.
const TURN: f64 = 1.8;
/// The longest sample, in frames.
const LONGEST: usize = 30 * 60 * 48_000;

pub struct Turntable {
    rate: f64,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    path: String,
    sample: Option<Arc<Sample>>,
    coming: Option<Receiver<Option<Sample>>>,
    /// Where the needle is, in the sample's seconds, and how fast it goes.
    place: f64,
    speed: f64,
    /// Seconds of the sample the hand has still to pull past the needle, and how long it has been still.
    pull: f64,
    still: f64,
    smooth: [Pole; 4],
    volume: Glide,
    pan: Glide,
}

impl Turntable {
    pub fn new(rate: u32, v: &[i32]) -> Turntable {
        let mut t = Turntable {
            rate: f64::from(rate),
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            path: String::new(),
            sample: None,
            coming: None,
            place: 0.0,
            speed: 0.0,
            pull: 0.0,
            still: 1.0,
            smooth: Default::default(),
            volume: Glide::new(rate, 0.0),
            pan: Glide::new(rate, 0.0),
        };
        t.derive();
        t.volume.end();
        t.pan.end();
        t
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        self.volume.set(if self.v[MUTE] > 0.5 { 0.0 } else { (self.v[VOLUME] / 80.0).powi(2) });
        self.pan.set(self.v[PAN] / 100.0);
    }

    fn arrived(&mut self) {
        if let Some(Ok(sample)) = self.coming.as_ref().map(Receiver::try_recv) {
            self.coming = None;
            let old = std::mem::replace(&mut self.sample, sample.map(Arc::new));
            // Freeing a long sample takes time the audio thread does not have.
            if let Some(old) = old {
                std::thread::spawn(move || drop(old));
            }
            (self.place, self.speed) = (0.0, 0.0);
        }
    }
}

impl Planar for Turntable {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            let turned = f64::from(v[PLATTER] - self.ints[PLATTER]);
            if turned != 0.0 {
                // The knob's whole range is a turn at half sensitivity.
                self.pull += turned / 10000.0 * TURN * 2.0 * f64::from(self.v[SENSITIVITY]) / 100.0;
                self.still = 0.0;
            }
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        let path = path_of(raw);
        if path == self.path {
            return;
        }
        self.path.clone_from(&path);
        let (done, coming) = channel();
        self.coming = Some(coming);
        std::thread::spawn(move || {
            let sample = if path.is_empty() { None } else { crate::sample::load_bounded(Path::new(&path), LONGEST).ok() };
            let _ = done.send(sample);
        });
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = f64::from(rate);
        self.volume.set_rate(rate);
        self.pan.set_rate(rate);
    }
    fn reset(&mut self) {
        (self.place, self.speed, self.pull, self.still, self.smooth) = (0.0, 0.0, 0.0, 1.0, Default::default());
        self.volume.end();
        self.pan.end();
    }
    fn hold(&self) -> f32 {
        f32::MAX
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.arrived();
        let Some(sample) = self.sample.clone() else { return };
        let v = &self.v;
        let rate = self.rate;
        let length = sample.frames() as f64 / f64::from(sample.rate.max(1));
        let motor = if v[HOLD] > 0.5 { 0.0 } else { f64::from(v[DIRECTION] - 1.0) * f64::from(v[SPEED]) };
        // A heavy platter takes a second to follow its motor.
        let weight = f64::from(settle(0.001 + 0.35 * (1.0 - v[ACCELERATION] / 100.0).powi(2), rate as f32));
        let smooth: [f32; 4] = std::array::from_fn(|k| settle(v[SMOOTH + k] / 1000.0, rate as f32));
        let grip = f64::from(settle(0.012, rate as f32));
        for (l, r) in left.iter_mut().zip(right) {
            self.still += 1.0 / rate;
            // The hand is on it for a moment after it last moved.
            if self.still < 0.08 {
                let step = self.pull * grip;
                self.pull -= step;
                self.speed = step * rate;
            } else {
                self.pull = 0.0;
                self.speed += (motor - self.speed) * weight;
            }
            let mut speed = self.speed as f32;
            for (p, k) in self.smooth.iter_mut().zip(smooth) {
                speed = p.low(speed, k);
            }
            self.place += f64::from(speed) / rate;
            if length > 0.0 {
                self.place = self.place.rem_euclid(length);
            }
            let at = self.place * f64::from(sample.rate);
            let (i, t) = (at as usize, at.fract() as f32);
            let n = sample.frames();
            let read = |i: usize| if n == 0 { (0.0, 0.0) } else { sample.frame(i % n) };
            let (a, b) = (read(i), read(i + 1));
            // A stopped record makes no sound.
            let g = self.volume.next() * ((speed.abs() - 1e-3) * 20.0).clamp(0.0, 1.0);
            let pan = self.pan.next();
            *l += (a.0 + (b.0 - a.0) * t) * g * (1.0 - pan.max(0.0));
            *r += (a.1 + (b.1 - a.1) * t) * g * (1.0 + pan.min(0.0));
        }
    }
    /// The place in the sample (0 to 1), the speed and the seconds.
    fn show(&self, values: &mut [f32]) {
        let length = self.sample.as_ref().map_or(0.0, |s| s.frames() as f64 / f64::from(s.rate.max(1)));
        values[..3].copy_from_slice(&[if length > 0.0 { (self.place / length) as f32 } else { 0.0 }, self.speed as f32, self.place as f32]);
        // The sample as 28 peaks.
        if let Some(s) = &self.sample {
            let n = s.frames();
            for (k, v) in values[4..32].iter_mut().enumerate() {
                let from = n * k / 28;
                *v = (from..n * (k + 1) / 28).step_by((n / 28 / 64).max(1)).map(|i| s.frame(i).0.abs()).fold(0.0, f32::max);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn loaded(set: &[(usize, i32)]) -> Turntable {
        let dir = std::env::temp_dir().join("lemon-turntable-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("tone-{:?}.wav", std::thread::current().id()));
        let x = sine(480.0, 0.5, 48000);
        let mut b = Vec::new();
        b.extend(b"RIFF");
        b.extend((36 + 2 * x.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend([1u8, 0, 1, 0]);
        b.extend(RATE.to_le_bytes());
        b.extend((2 * RATE).to_le_bytes());
        b.extend([2u8, 0, 16, 0]);
        b.extend(b"data");
        b.extend((2 * x.len() as u32).to_le_bytes());
        x.iter().for_each(|v| b.extend(((v * 32767.0) as i16).to_le_bytes()));
        std::fs::write(&path, b).unwrap();
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        let mut t = Turntable::new(RATE, &v);
        t.set_state(&with_path(&default_state(), path.to_str().unwrap()));
        for _ in 0..2000 {
            t.arrived();
            if t.sample.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(t.sample.is_some());
        t
    }

    fn heard(t: &mut Turntable, n: usize) -> Vec<f32> {
        run(t, &vec![0.0; n], &vec![0.0; n]).0
    }

    #[test]
    fn it_plays_at_its_speed_and_stops() {
        let mut t = loaded(&[(DIRECTION, 2)]);
        let y = heard(&mut t, 48000);
        assert!((level(&y[24000..], 480.0) - 0.5).abs() < 0.02);
        let twice = KNOBS[SPEED].parse("2").unwrap();
        let y = heard(&mut loaded(&[(DIRECTION, 0), (SPEED, twice)]), 48000);
        assert!(level(&y[24000..], 960.0) > 0.4);
        let mut v = t.ints;
        v[HOLD] = 1;
        t.set(&v);
        let y = heard(&mut t, 96000);
        assert!(y[90000..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn the_hand_moves_it_and_it_stays_where_it_was_left() {
        let mut t = loaded(&[]);
        heard(&mut t, 4800);
        let mut v = t.ints;
        v[PLATTER] += 1000;
        t.set(&v);
        let y = heard(&mut t, 24000);
        assert!(y.iter().any(|v| v.abs() > 0.1));
        assert!((t.place - 0.18).abs() < 0.03, "{}", t.place);
        // The other sound goes through.
        let x = sine(100.0, 0.1, 480);
        assert_eq!(run(&mut t, &x, &x).0, x);
        assert_eq!(path_of(&with_path(&with_path(&default_state(), "a"), "b.wav")), "b.wav");
    }
}
