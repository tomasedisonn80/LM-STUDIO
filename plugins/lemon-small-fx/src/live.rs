// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What an open editor pictures of the sound: the last stretch of it before and after the effect, the song's position
//! and numbers of the effect's own. The audio thread fills it in while an editor is open.

use std::sync::{Arc, Mutex};

use nih_plug::prelude::Transport;

/// How many numbers an effect can show.
pub const VALUES: usize = 32;
/// Frames kept of each signal, about a third of a second.
pub const FRAMES: usize = 16384;
/// The signal before the effect, and after it.
pub const BEFORE: usize = 0;
pub const AFTER: usize = 1;

#[derive(Clone, Default)]
pub struct Live {
    /// Two rings of stereo frames; empty until an editor opens.
    rings: [Vec<[f32; 2]>; 2],
    at: [usize; 2],
    pub values: [f32; VALUES],
    pub rate: f32,
    pub playing: bool,
    pub tempo: f64,
    pub beats: f64,
    pub seconds: f64,
    /// Beats in a bar.
    pub bar: f64,
    /// Frames heard of each signal since the editor opened.
    pub heard: [u64; 2],
    /// The saved state, for a picture that shows more of it than the settings. The editor fills it in.
    pub raw: Vec<u8>,
    /// What a picture remembers from one painting to the next (a peak held, a rolling display). The audio thread
    /// leaves it alone.
    pub memory: Arc<Mutex<Vec<f32>>>,
}

impl Live {
    /// Makes room for the sound: called by the editor, so the audio thread never allocates.
    pub fn open(&mut self, rate: u32) {
        self.rate = rate as f32;
        self.rings.iter_mut().for_each(|r| r.resize(FRAMES, [0.0; 2]));
    }

    pub fn hear(&mut self, which: usize, left: &[f32], right: &[f32]) {
        let ring = &mut self.rings[which];
        if ring.is_empty() {
            return;
        }
        self.heard[which] += left.len() as u64;
        for (l, r) in left.iter().zip(right) {
            ring[self.at[which]] = [*l, *r];
            self.at[which] = (self.at[which] + 1) % ring.len();
        }
    }

    pub fn follow(&mut self, t: &Transport) {
        self.rate = t.sample_rate;
        self.playing = t.playing;
        self.tempo = t.tempo.unwrap_or(self.tempo);
        self.beats = t.pos_beats().unwrap_or(self.beats);
        self.seconds = t.pos_seconds().unwrap_or(self.seconds);
        self.bar = match (t.time_sig_numerator, t.time_sig_denominator) {
            (Some(n), Some(d)) if n > 0 && d > 0 => f64::from(n) * 4.0 / f64::from(d),
            _ => 4.0,
        };
    }

    /// The last `n` frames of a signal, oldest first (fewer before an editor made room).
    pub fn last(&self, which: usize, n: usize) -> impl Iterator<Item = [f32; 2]> + '_ {
        let ring = &self.rings[which];
        let n = n.min(ring.len());
        (0..n).map(move |i| ring[(self.at[which] + ring.len() - n + i) % ring.len()])
    }

    /// Runs `f` on what the picture remembers.
    pub fn remember<T>(&self, f: impl FnOnce(&mut Vec<f32>) -> T) -> T {
        f(&mut self.memory.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// The peaks of the last `n` frames, left and right.
    pub fn peaks(&self, which: usize, n: usize) -> [f32; 2] {
        self.last(which, n).fold([0.0; 2], |p, f| [p[0].max(f[0].abs()), p[1].max(f[1].abs())])
    }
}

/// The average spectrum of a stretch of sound: the power at each of its evenly spaced frequencies.
#[derive(Clone, Debug, Default)]
pub struct Heard {
    pub power: Vec<f64>,
    /// How many looks the average is of.
    pub looks: u32,
    pub rate: f32,
    /// The frames that had gone by at the last look.
    pub(crate) seen: u64,
}

impl Heard {
    /// Frames in a look.
    const LOOK: usize = 8192;

    /// Starts now: what was heard before does not count.
    pub fn from(live: &Live) -> Heard {
        Heard { power: vec![0.0; Self::LOOK / 2], looks: 0, rate: live.rate, seen: live.heard[BEFORE] }
    }

    /// Takes in what came since the last look, once there is half a look of it.
    pub fn listen(&mut self, live: &Live) {
        let new = live.heard[BEFORE].saturating_sub(self.seen);
        if new < if self.looks == 0 { Self::LOOK } else { Self::LOOK / 2 } as u64 || live.rate <= 0.0 {
            return;
        }
        (self.seen, self.rate) = (live.heard[BEFORE], live.rate);
        let of = |side: usize| os_engine::effects::spectrum::levels(&live.last(BEFORE, Self::LOOK).map(|f| f[side]).collect::<Vec<_>>());
        for (p, (l, r)) in self.power.iter_mut().zip(of(0).into_iter().zip(of(1))) {
            *p += f64::from(l).powi(2) + f64::from(r).powi(2);
        }
        self.looks += 1;
    }

    /// The power between two frequencies: the bins' in it, those at its ends by their share.
    pub fn between(&self, from: f32, to: f32) -> f64 {
        let bin = f64::from(self.rate) / (2 * self.power.len()) as f64;
        let (a, b) = (f64::from(from) / bin + 0.5, f64::from(to) / bin + 0.5);
        let sum: f64 = (a as usize..=b as usize)
            .filter_map(|k| Some(self.power.get(k)? * (b.min(k as f64 + 1.0) - a.max(k as f64)).max(0.0)))
            .sum();
        sum / f64::from(self.looks.max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_keeps_the_last_frames_in_order() {
        let mut live = Live::default();
        live.hear(AFTER, &[1.0], &[1.0]);
        assert_eq!(live.last(AFTER, 4).count(), 0);
        live.open(48000);
        let x: Vec<f32> = (0..FRAMES + 10).map(|i| i as f32).collect();
        x.chunks(700).for_each(|c| live.hear(AFTER, c, c));
        let end: Vec<f32> = live.last(AFTER, 3).map(|f| f[0]).collect();
        assert_eq!(end, x[x.len() - 3..]);
        assert_eq!(live.peaks(AFTER, 5), [(FRAMES + 9) as f32; 2]);
        assert_eq!(live.peaks(BEFORE, 5), [0.0; 2]);
    }
    #[test]
    fn it_averages_what_comes_after_the_start() {
        let mut live = Live::default();
        live.open(48000);
        let sine = |hz: f64, n: usize| -> Vec<f32> { (0..n).map(|i| (std::f64::consts::TAU * hz * i as f64 / 48000.0).sin() as f32).collect() };
        let old = sine(5000.0, 9000);
        live.hear(BEFORE, &old, &old);
        let mut h = Heard::from(&live);
        h.listen(&live);
        assert_eq!(h.looks, 0);
        for part in sine(1000.0, 48000).chunks(512) {
            live.hear(BEFORE, part, part);
            h.listen(&live);
        }
        assert!(h.looks >= 9, "{}", h.looks);
        assert!(h.between(900.0, 1100.0) > 1.0 && h.between(4000.0, 6000.0) < 1e-6);
        // Parts add up to the whole.
        let parts = h.between(900.0, 1001.0) + h.between(1001.0, 1100.0);
        assert!((parts / h.between(900.0, 1100.0) - 1.0).abs() < 1e-9);
    }
}
