// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's pre-fader send (Lemon Send), configured from a Fruity Send saved state: the sound at its place in
//! the effects goes to another mixer track, with its own pan and volume, and passes on by the Dry knob.
//!
//! As the public manual has it, the target must be a track that the send's own track is linked to.

use super::panomatic::sides;
use super::planar::{at, Glide, Planar};
use super::Effect;
use os_dsp::level::curve;

pub const PARAMS: usize = 4;
pub const PAN: usize = 0;
pub const DRY: usize = 1;
pub const VOLUME: usize = 2;
/// The target's mixer track, -1 for the master.
pub const TARGET: usize = 3;
pub const LAST_TRACK: i32 = 999;
pub const RANGES: [(i32, i32); PARAMS] = [(-128, 127), (0, 256), (0, 320), (-1, LAST_TRACK)];
/// "By default Dry is at 0%" (manual).
pub const DEFAULTS: [i32; PARAMS] = [0, 0, 256, -1];

/// The mixer track a saved state sends to.
pub fn target(state: &[u8]) -> Option<usize> {
    super::field(state, TARGET).map(|t| t.max(0) as usize)
}

pub struct Send {
    v: [i32; PARAMS],
    dry: Glide,
    sent: [Glide; 2],
}

impl Send {
    pub fn new(rate: u32, v: &[i32]) -> Send {
        let g = Glide::new(rate, 0.0);
        let mut s = Send { v: std::array::from_fn(|k| v[k]), dry: g, sent: [g; 2] };
        s.derive();
        s.reset();
        s
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        self.dry.set(v[DRY] as f32 / 256.0);
        let volume = curve(v[VOLUME] as f32 / 256.0);
        // 127 is all the way right.
        let (l, r) = sides(v[PAN] as f32 / if v[PAN] > 0 { 127.0 } else { 128.0 });
        self.sent[0].set(l * volume);
        self.sent[1].set(r * volume);
    }
}

impl Planar for Send {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.dry.set_rate(rate);
        self.sent.iter_mut().for_each(|g| g.set_rate(rate));
    }
    fn reset(&mut self) {
        self.dry.end();
        self.sent.iter_mut().for_each(Glide::end);
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            let dry = self.dry.next();
            (*l, *r) = (*l * dry, *r * dry);
        }
    }
    fn process_send(&mut self, left: &mut [f32], right: &mut [f32], send_l: &mut [f32], send_r: &mut [f32]) {
        for ((x, y), g) in [(&*left, send_l), (&*right, send_r)].into_iter().zip(&mut self.sent) {
            for (x, y) in x.iter().zip(y) {
                *y = x * g.next();
            }
        }
        self.process(left, right);
    }
}

/// The send as a mixer slot's own effect.
pub struct SendSlot {
    send: Send,
    out: Vec<f32>,
}

impl SendSlot {
    pub fn from_state(state: &[u8], rate: u32) -> Option<SendSlot> {
        let v: [i32; PARAMS] = super::ints(state, 0)?;
        Some(SendSlot { send: Send::new(rate, &v), out: Vec::new() })
    }
}

impl Effect for SendSlot {
    fn process(&mut self, buf: &mut [f32]) {
        self.out.clear();
        for f in buf.chunks_exact_mut(2) {
            self.out.extend([f[0] * self.send.sent[0].next(), f[1] * self.send.sent[1].next()]);
            let dry = self.send.dry.next();
            (f[0], f[1]) = (f[0] * dry, f[1] * dry);
        }
    }
    fn reset(&mut self) {
        self.send.reset();
    }
    fn extra_track(&self) -> Option<(usize, &[f32])> {
        Some((self.send.v[TARGET].max(0) as usize, &self.out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_one_sends_everything_and_passes_nothing() {
        let mut s = Send::new(48000, &DEFAULTS);
        let (mut l, mut r) = (vec![0.5; 8], vec![-0.25; 8]);
        let (mut a, mut b) = (vec![0.0; 8], vec![0.0; 8]);
        s.process_send(&mut l, &mut r, &mut a, &mut b);
        assert_eq!((l, r, a, b), (vec![0.0; 8], vec![0.0; 8], vec![0.5; 8], vec![-0.25; 8]));
    }

    #[test]
    fn a_slot_names_its_target_and_pans_only_what_it_sends() {
        let state = super::super::state_of(&[127, 256, 256, 7]);
        assert_eq!(target(&state), Some(7));
        assert_eq!(target(&super::super::state_of(&DEFAULTS)), Some(0));
        let mut s = SendSlot::from_state(&state, 48000).unwrap();
        let mut buf = [0.5, 0.5];
        s.process(&mut buf);
        assert_eq!(buf, [0.5, 0.5]);
        assert_eq!(s.extra_track(), Some((7, &[0.0, 0.5][..])));
    }
}
