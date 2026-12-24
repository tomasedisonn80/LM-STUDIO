// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Small building blocks of the effects: a delay line, one-pole filters, a level follower and noise.

use std::f32::consts::TAU;

/// A delay line for one channel.
#[derive(Clone, Default)]
pub(crate) struct Line {
    buf: Vec<f32>,
    at: usize,
}

impl Line {
    /// Room for `frames` of delay.
    pub fn new(frames: usize) -> Line {
        Line { buf: vec![0.0; (frames + 4).next_power_of_two()], at: 0 }
    }
    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }
    /// The longest delay it reads.
    pub fn most(&self) -> f32 {
        self.buf.len() as f32 - 4.0
    }
    #[inline]
    pub fn write(&mut self, x: f32) {
        self.at = (self.at + 1) & (self.buf.len() - 1);
        self.buf[self.at] = x;
    }
    /// What was written `frames` ago, 0 being the last.
    #[inline]
    pub fn back(&self, frames: usize) -> f32 {
        self.buf[self.at.wrapping_sub(frames) & (self.buf.len() - 1)]
    }
    /// The same between frames, by a cubic through the four around it.
    #[inline]
    pub fn read(&self, frames: f32) -> f32 {
        let d = frames.clamp(0.0, self.most());
        let i = d as usize;
        let t = d - i as f32;
        let (a, b, c, d) = (self.back(i.saturating_sub(1)), self.back(i), self.back(i + 1), self.back(i + 2));
        let (u, v) = (0.5 * (c - a), 0.5 * (d - b));
        b + t * (u + t * (3.0 * (c - b) - 2.0 * u - v + t * (2.0 * (b - c) + u + v)))
    }
    /// A first-order echo network that passes every frequency alike.
    #[inline]
    pub fn all_pass(&mut self, x: f32, frames: f32, g: f32) -> f32 {
        let z = self.read((frames - 1.0).max(0.0));
        let y = z - g * x;
        self.write(x + g * y);
        y
    }
}

/// The share of the way a one-pole filter at `hz` goes each frame.
pub(crate) fn pole(hz: f32, rate: f32) -> f32 {
    1.0 - (-TAU * (hz / rate).min(0.49)).exp()
}

/// The same for a time constant in seconds.
pub(crate) fn settle(seconds: f32, rate: f32) -> f32 {
    if seconds * rate < 0.1 { 1.0 } else { 1.0 - (-1.0 / (seconds * rate)).exp() }
}

/// A one-pole low-pass; what it leaves is the high-pass.
#[derive(Clone, Copy, Default)]
pub(crate) struct Pole(pub f32);

impl Pole {
    #[inline]
    pub fn low(&mut self, x: f32, k: f32) -> f32 {
        self.0 += (x - self.0) * k + 1e-20;
        self.0
    }
    #[inline]
    pub fn high(&mut self, x: f32, k: f32) -> f32 {
        x - self.low(x, k)
    }
    /// A follower with its own ways up and down.
    #[inline]
    pub fn follow(&mut self, x: f32, up: f32, down: f32) -> f32 {
        self.0 += (x - self.0) * if x > self.0 { up } else { down };
        self.0
    }
}

pub(crate) fn decibels(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// Repeatable noise: a small multiplicative generator.
#[derive(Clone, Copy)]
pub(crate) struct Noise(pub u32);

impl Default for Noise {
    fn default() -> Noise {
        Noise(0x9E37_79B9)
    }
}

impl Noise {
    /// Evenly over -1 to 1.
    #[inline]
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / 2_147_483_648.0 - 1.0
    }
}

/// A tone control: more of the lows one way, more of the highs the other, up to `db` each.
#[derive(Clone, Copy, Default)]
pub(crate) struct Tilt(Pole);

impl Tilt {
    #[inline]
    pub fn next(&mut self, x: f32, k: f32, low: f32, high: f32) -> f32 {
        let l = self.0.low(x, k);
        l * low + (x - l) * high
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    #[test]
    fn a_line_reads_between_its_frames() {
        let x = sine(1000.0, 1.0, 2000);
        let mut l = Line::new(100);
        for (i, v) in x.iter().enumerate() {
            l.write(*v);
            if i > 200 {
                assert_eq!(l.back(7), x[i - 7]);
                let mid = (std::f64::consts::TAU * 1000.0 * (i as f64 - 7.5) / f64::from(RATE)).sin() as f32;
                assert!((l.read(7.5) - mid).abs() < 1e-3);
            }
        }
    }
}
