// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's mute for a place in the effect chain (Lemon Mute): both sides or one of them fall silent.
//!
//! The two controls are those on Image-Line's public manual page of Fruity Mute 2. The short fade that keeps a mute
//! from clicking is Lemon Studio's own.

use super::knob::*;
use super::planar::{Glide, Planar};

pub const MUTE: usize = 0;
pub const CHANNEL: usize = 1;
pub const PARAMS: usize = 2;

pub const KNOBS: [Knob; PARAMS] = [
    switch("mute", "Mute", "MUTE", 0),
    choice("channel", "Sides to mute", "CHANNEL", &["Left", "Right", "Both"], 2),
];

pub struct Mute {
    rate: u32,
    ints: [i32; PARAMS],
    sides: [Glide; 2],
}

impl Mute {
    pub fn new(rate: u32, v: &[i32]) -> Mute {
        let mut m = Mute { rate, ints: [v[MUTE], v[CHANNEL]], sides: [Glide::new(rate, 1.0); 2] };
        m.derive();
        m.sides.iter_mut().for_each(Glide::end);
        m
    }

    fn derive(&mut self) {
        let [mute, channel] = self.ints;
        for (side, glide) in self.sides.iter_mut().enumerate() {
            let silent = mute != 0 && (channel == 2 || channel == side as i32);
            glide.set(if silent { 0.0 } else { 1.0 });
        }
    }
}

impl Planar for Mute {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = Mute::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = Mute::new(self.rate, &self.ints);
    }
    fn hold(&self) -> f32 {
        0.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (side, glide) in [left, right].into_iter().zip(&mut self.sides) {
            side.iter_mut().for_each(|x| *x *= glide.next());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutes_the_chosen_sides() {
        for (v, want) in [([0, 2], [1.0, 1.0]), ([1, 0], [0.0, 1.0]), ([1, 1], [1.0, 0.0]), ([1, 2], [0.0, 0.0])] {
            let mut m = Mute::new(48000, &[0, 0]);
            m.set(&v);
            let (mut l, mut r) = (vec![1.0; 24000], vec![1.0; 24000]);
            m.process(&mut l, &mut r);
            assert!((l[23999] - want[0]).abs() < 1e-4 && (r[23999] - want[1]).abs() < 1e-4, "{v:?}");
            assert!(l.windows(2).chain(r.windows(2)).all(|w| (w[0] - w[1]).abs() < 0.05), "no click");
        }
    }
}
