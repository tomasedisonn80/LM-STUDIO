// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the smaller effects share: a sound over two channel buffers, set from the ints of its saved state, and the
//! mixer slot that plays one ([`Slot`]).

use super::Effect;

/// A stereo sound set from its stored settings, in the saved state's order.
pub trait Planar: Send {
    /// New settings, applied from the next block on. The slice holds at least the effect's settings.
    fn set(&mut self, v: &[i32]);
    /// The whole saved state, for what the settings do not cover (a curve).
    fn set_state(&mut self, _raw: &[u8]) {}
    fn set_sample_rate(&mut self, rate: u32);
    /// Forgets what the sound holds, and ends every glide.
    fn reset(&mut self);
    fn set_tempo(&mut self, _bpm: f64) {}
    /// Frames the output is late by.
    fn latency(&self) -> usize {
        0
    }
    /// Seconds the output may still sound after the input stopped.
    fn hold(&self) -> f32 {
        1.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    /// Processes with another signal steering the effect (a sidechain).
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], _key_l: &[f32], _key_r: &[f32]) {
        self.process(left, right);
    }
    /// Processes with a sidechain (empty without one) and several outputs beside the main one.
    fn process_ports(&mut self, left: &mut [f32], right: &mut [f32], _key: (&[f32], &[f32]), sends: &mut [(&mut [f32], &mut [f32])]) {
        self.process(left, right);
        for (l, r) in sends {
            l.fill(0.0);
            r.fill(0.0);
        }
    }
    /// The song's position in beats, while it plays.
    fn set_beats(&mut self, _beats: Option<f64>) {}
    /// A key pressed (its velocity, 0 to 1) or let go.
    fn note(&mut self, _key: u8, _velocity: Option<f32>) {}
    /// Fills in the values a controller puts out, 0 to 1, and returns how many there are.
    fn outputs(&self, _out: &mut [f64]) -> usize {
        0
    }
    /// Numbers for the editor's pictures.
    fn show(&self, _values: &mut [f32]) {}
    /// Processes and fills a second output.
    fn process_send(&mut self, left: &mut [f32], right: &mut [f32], send_l: &mut [f32], send_r: &mut [f32]) {
        self.process(left, right);
        send_l.fill(0.0);
        send_r.fill(0.0);
    }
}

/// A [`Planar`] sound as a mixer slot's effect.
pub struct Slot<P> {
    sound: P,
    left: Vec<f32>,
    right: Vec<f32>,
}

impl<P: Planar> Slot<P> {
    pub fn new(sound: P) -> Slot<P> {
        Slot { sound, left: Vec::new(), right: Vec::new() }
    }
}

impl<P: Planar> Effect for Slot<P> {
    fn process(&mut self, buf: &mut [f32]) {
        self.left.clear();
        self.right.clear();
        for f in buf.chunks_exact(2) {
            self.left.push(f[0]);
            self.right.push(f[1]);
        }
        self.sound.process(&mut self.left, &mut self.right);
        for (f, (l, r)) in buf.chunks_exact_mut(2).zip(self.left.iter().zip(&self.right)) {
            (f[0], f[1]) = (*l, *r);
        }
    }
    fn reset(&mut self) {
        self.sound.reset();
    }
    fn set_tempo(&mut self, bpm: f64) {
        self.sound.set_tempo(bpm);
    }
    fn latency(&self) -> usize {
        self.sound.latency()
    }
    fn quiet_hold(&self) -> Option<f32> {
        Some(self.sound.hold())
    }
}

/// A value that glides to its target, so that a turned knob does not click. It starts on its first target.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    now: f32,
    to: f32,
    k: f32,
}

impl Glide {
    /// Five milliseconds to come within a third of the target.
    pub fn new(rate: u32, to: f32) -> Glide {
        Glide { now: to, to, k: 1.0 - (-1.0 / (0.005 * rate.max(1) as f32)).exp() }
    }
    pub fn set(&mut self, to: f32) {
        self.to = to;
    }
    pub fn set_rate(&mut self, rate: u32) {
        *self = Glide::new(rate, self.to);
    }
    pub fn end(&mut self) {
        self.now = self.to;
    }
    #[inline]
    pub fn next(&mut self) -> f32 {
        let d = self.to - self.now;
        // Close enough: land, so that a settled effect is exact.
        self.now = if d.abs() < 1e-5 { self.to } else { self.now + d * self.k };
        self.now
    }
}

/// Setting `k` of `v`, kept in `range`.
pub(crate) fn at(v: &[i32], k: usize, range: (i32, i32)) -> i32 {
    v[k].clamp(range.0, range.1)
}

/// One of the effects with a plain saved state: `None` when the state is too short.
pub(crate) fn from_ints<const N: usize, P: Planar + 'static>(state: &[u8], first: usize, make: impl Fn(&[i32]) -> P) -> Option<Box<dyn Effect>> {
    let v: [i32; N] = super::ints(state, first)?;
    Some(Box::new(Slot::new(make(&v))))
}

#[cfg(test)]
pub(crate) mod testing {
    use super::Planar;

    pub const RATE: u32 = 48000;

    pub fn sine(hz: f64, amp: f32, n: usize) -> Vec<f32> {
        (0..n).map(|i| amp * (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin() as f32).collect()
    }

    /// The level of `hz` in `x`, 1 for a full-scale sine.
    pub fn level(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &v) in x.iter().enumerate() {
            let (s, c) = (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin_cos();
            re += f64::from(v) * c;
            im += f64::from(v) * s;
        }
        2.0 * re.hypot(im) / x.len() as f64
    }

    pub fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    /// `l` and `r` through `p`, in blocks of uneven lengths.
    pub fn run(p: &mut impl Planar, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        let (mut a, mut k) = (0, 0);
        while a < l.len() {
            let n = [64, 1, 333, 512, 77][k % 5].min(l.len() - a);
            p.process(&mut l[a..a + n], &mut r[a..a + n]);
            (a, k) = (a + n, k + 1);
        }
        (l, r)
    }

    /// The steady level a sine of `amp` at `hz` leaves `p` with, on the left.
    pub fn steady(p: &mut impl Planar, hz: f64, amp: f32) -> f64 {
        let x = sine(hz, amp, 48000);
        let (l, _) = run(p, &x, &x);
        level(&l[24000..], hz)
    }
}
