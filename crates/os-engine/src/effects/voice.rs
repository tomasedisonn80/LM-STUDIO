// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A singing voice taken apart into its pitch periods and put together again at other pitches: a pitch detector and a
//! pitch-synchronous overlap-add of any number of voices, each with its own pitch and formants.
//!
//! The method is the textbook one (McLeod's normalised square difference for the pitch, TD-PSOLA for the voices).

use std::cmp::Ordering;

use super::parts::{settle, Line, Pole};

/// A voice to sing.
#[derive(Clone, Copy, Debug)]
pub struct Sing {
    /// How many times the sung frequency.
    pub ratio: f32,
    /// How far the formants move up.
    pub formant: f32,
    pub gain: f32,
    /// -1 (left) to 1.
    pub pan: f32,
    /// The share of the source's own stereo image kept.
    pub width: f32,
}

#[derive(Clone, Copy, Default)]
struct Mark {
    at: f64,
    period: f32,
    voiced: bool,
}

#[derive(Clone, Copy, Default)]
struct Grain {
    centre: f64,
    mark: f64,
    /// Half its length in the output.
    half: f32,
    speed: f32,
    left: f32,
    right: f32,
    side: f32,
    on: bool,
}

const GRAINS: usize = 24;
const MARKS: usize = 256;

#[derive(Clone)]
struct Voice {
    pulse: f64,
    grains: [Grain; GRAINS],
}

pub struct Shifter {
    rate: f32,
    /// The detector's window, also the delay.
    window: usize,
    lines: [Line; 2],
    /// The signal the pitch is read from, made coarser.
    coarse: Vec<f32>,
    coarse_at: usize,
    step: usize,
    /// How much of each channel the pitch is read from.
    ears: [f32; 2],
    sum: f32,
    now: i64,
    detected: Mark,
    marks: [Mark; MARKS],
    marked: usize,
    voices: Vec<Voice>,
    air: Pole,
    scratch: Vec<f32>,
}

/// The highest pitch it reads.
const HIGHEST: f32 = 1500.0;
/// The coarse window's length.
const COARSE: usize = 512;

impl Shifter {
    /// `window` frames, a multiple of 512: it reaches down to about 2.09 periods in the window.
    pub fn new(rate: u32, window: usize, voices: usize) -> Shifter {
        let period = window as f32 / 8.0;
        Shifter {
            rate: rate as f32,
            window,
            lines: std::array::from_fn(|_| Line::new(window * 4)),
            coarse: vec![0.0; COARSE],
            coarse_at: 0,
            step: window / COARSE,
            ears: [1.0; 2],
            sum: 0.0,
            now: 0,
            detected: Mark { at: 0.0, period, voiced: false },
            marks: [Mark { at: 0.0, period, voiced: false }; MARKS],
            marked: 0,
            voices: vec![Voice { pulse: 0.0, grains: Default::default() }; voices],
            air: Pole(1.0),
            scratch: Vec::with_capacity(COARSE * 2),
        }
    }

    pub fn latency(&self) -> usize {
        self.window
    }

    /// Reads the pitch from the channels in these shares.
    pub fn listen(&mut self, ears: [f32; 2]) {
        self.ears = ears;
    }

    /// The pitch of the sound that comes out now, in Hz.
    pub fn pitch(&self) -> Option<f32> {
        let m = self.nearest((self.now - self.window as i64) as f64);
        m.voiced.then(|| self.rate / m.period)
    }

    /// The mark nearest a place in time.
    fn nearest(&self, at: f64) -> Mark {
        let mut best = self.marks[self.marked % MARKS];
        for k in 1..MARKS {
            let m = self.marks[(self.marked + MARKS - k) % MARKS];
            if (m.at - at).abs() > (best.at - at).abs() {
                break;
            }
            best = m;
        }
        best
    }

    /// Reads the pitch of the window.
    fn detect(&mut self) {
        let x = &mut self.scratch;
        x.clear();
        x.extend_from_slice(&self.coarse[self.coarse_at..]);
        x.extend_from_slice(&self.coarse[..self.coarse_at]);
        let half = COARSE / 2;
        let power: f32 = x.iter().map(|v| v * v).sum::<f32>() / COARSE as f32;
        self.detected.voiced = false;
        if power < 1e-7 {
            return;
        }
        let rate = self.rate / self.step as f32;
        let least = ((rate / HIGHEST) as usize).max(2);
        // The match at a lag, 1 for a perfect repetition.
        let like = |lag: usize| {
            let (mut a, mut e) = (0.0f32, 1e-12f32);
            for (p, q) in x[..half].iter().zip(&x[lag..lag + half]) {
                a += p * q;
                e += p * p + q * q;
            }
            2.0 * a / e
        };
        let mut n = [0.0f32; COARSE / 2 + 1];
        for (lag, n) in n.iter_mut().enumerate().skip(1) {
            *n = like(lag);
        }
        // The first peak nearly as good as the best is the period, not a multiple of it.
        let peak = |l: usize| n[l] > n[l - 1] && n[l] >= n[l + 1];
        // A lag inside the main lobe is no repetition: start after the first fall below nothing.
        let from = (2..half).find(|&l| n[l] < 0.0).unwrap_or(least);
        let best = (from.max(least)..half).filter(|&l| peak(l)).map(|l| n[l]).fold(0.0, f32::max);
        if best < 0.6 {
            return;
        }
        let Some(l) = (from.max(least)..half).find(|&l| peak(l) && n[l] >= 0.92 * best) else { return };
        let (a, b, c) = (n[l - 1], n[l], n[l + 1]);
        let bend = a - 2.0 * b + c;
        let mut lag = (l as f32 + if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 }) * self.step as f32;
        if self.step > 1 {
            // Once more around it at the full rate, over two periods.
            let len = (2.0 * lag) as usize;
            let mono = |i: usize| self.lines[0].back(i) * self.ears[0] + self.lines[1].back(i) * self.ears[1];
            let at = |lag: usize| {
                let (mut p, mut e) = (0.0f32, 1e-12f32);
                for i in 0..len.min(self.window) {
                    let (u, v) = (mono(i), mono(i + lag));
                    p += u * v;
                    e += u * u + v * v;
                }
                2.0 * p / e
            };
            let mid = lag.round() as usize;
            let span = self.step;
            let values: Vec<f32> = (mid - span - 1..=mid + span + 1).map(at).collect();
            if let Some(k) = (1..values.len() - 1).max_by(|a, b| values[*a].total_cmp(&values[*b])) {
                let (a, b, c) = (values[k - 1], values[k], values[k + 1]);
                let bend = a - 2.0 * b + c;
                let off = if bend < 0.0 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
                lag = (mid - span - 1 + k) as f32 + off;
            }
        }
        self.detected.period = lag;
        self.detected.voiced = true;
    }

    /// Takes a frame in and gives what the voices sing, the sound itself as late as they are, and how much of it is
    /// breath and consonants (0 to 1).
    pub fn next(&mut self, x: [f32; 2], sing: &[Sing]) -> ([f32; 2], [f32; 2], f32) {
        self.now += 1;
        self.lines[0].write(x[0]);
        self.lines[1].write(x[1]);
        self.sum += x[0] * self.ears[0] + x[1] * self.ears[1];
        if self.now % self.step as i64 == 0 {
            self.coarse[self.coarse_at] = self.sum;
            self.coarse_at = (self.coarse_at + 1) % COARSE;
            self.sum = 0.0;
        }
        if self.now % (self.window as i64 / 8) == 0 {
            self.detect();
        }
        // A mark stands where the detector's window is centred by the time it is read.
        let last = self.marks[self.marked % MARKS];
        let due = last.at + f64::from(last.period.max(1.0));
        if (self.now - self.window as i64 / 2) as f64 >= due {
            self.marked = (self.marked + 1) % MARKS;
            self.marks[self.marked] = Mark { at: due, ..self.detected };
        }
        let out = (self.now - self.window as i64) as f64;
        let here = self.nearest(out);
        let air = self.air.low(if here.voiced { 0.0 } else { 1.0 }, settle(0.004, self.rate));
        let mut wet = [0.0; 2];
        for (v, s) in (0..self.voices.len()).zip(sing) {
            let spacing = f64::from(here.period / s.ratio.clamp(0.1, 8.0));
            // The next pulse is set up as soon as its grain reaches the output.
            loop {
                let voice = &mut self.voices[v];
                if voice.pulse < out - 4.0 * spacing {
                    // In step with the mark, but no further back than a pulse: the mark itself can be too old still.
                    voice.pulse = here.at + ((out - here.at) / spacing).floor().max(0.0) * spacing;
                }
                let voice = &self.voices[v];
                let mark = self.nearest(voice.pulse);
                // Lower formants need longer grains, as long as the sound to come is already here.
                let half = (mark.period / s.formant).min(0.4 * self.window as f32).max(mark.period / s.formant.max(1.0));
                // Also when one of them is not a number.
                if !matches!((voice.pulse - f64::from(half)).partial_cmp(&out), Some(Ordering::Less | Ordering::Equal)) {
                    break;
                }
                let gain = s.gain * (spacing as f32 / half).sqrt().clamp(0.35, 1.3);
                let grain = Grain {
                    centre: voice.pulse,
                    mark: mark.at,
                    half,
                    speed: s.formant,
                    left: gain * (1.0 - s.pan.max(0.0)),
                    right: gain * (1.0 + s.pan.min(0.0)),
                    side: s.width,
                    on: true,
                };
                let voice = &mut self.voices[v];
                if let Some(g) = voice.grains.iter_mut().find(|g| !g.on) {
                    *g = grain;
                }
                voice.pulse += spacing;
                // Untouched, a voice falls in step with the sound itself. Never by a whole step back: the last mark can be
                // far behind when a low note follows a high one, and the voice would stand still for ever.
                if (s.ratio - 1.0).abs() < 5e-4 {
                    voice.pulse += (0.2 * (mark.at - grain.centre)).max(-0.5 * spacing).min(0.5 * spacing);
                }
            }
        }
        for v in &mut self.voices {
            for g in v.grains.iter_mut().filter(|g| g.on) {
                let u = (out - g.centre) as f32;
                if u >= g.half {
                    g.on = false;
                    continue;
                }
                let w = 0.5 + 0.5 * (std::f32::consts::PI * u / g.half).cos();
                let back = (self.now as f64 - g.mark) as f32 - u * g.speed;
                let (l, r) = (self.lines[0].read(back), self.lines[1].read(back));
                let (mid, side) = (0.5 * (l + r), 0.5 * (l - r) * g.side);
                wet[0] += (mid + side) * w * g.left;
                wet[1] += (mid - side) * w * g.right;
            }
        }
        (wet, [self.lines[0].back(self.window), self.lines[1].back(self.window)], air.clamp(0.0, 1.0))
    }
}

/// A frequency as a note number with its fraction, and back.
pub fn note_of(hz: f32) -> f32 {
    69.0 + 12.0 * (hz / 440.0).log2()
}

pub fn ratio(semitones: f32) -> f32 {
    2f32.powf(semitones / 12.0)
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    /// A tone with overtones, as a voice has.
    pub fn sung(hz: f64, n: usize) -> Vec<f32> {
        let parts: Vec<Vec<f32>> = (1..=8).map(|k| sine(hz * f64::from(k), 0.3 / k as f32, n)).collect();
        (0..n).map(|i| parts.iter().map(|p| p[i]).sum()).collect()
    }

    const PLAIN: Sing = Sing { ratio: 1.0, formant: 1.0, gain: 1.0, pan: 0.0, width: 1.0 };

    #[test]
    fn it_reads_the_pitch_over_the_whole_range() {
        for (window, low) in [(2048, 50.0), (1024, 100.0), (512, 200.0)] {
            for hz in [low, 1.37 * low, 3.1 * low, 6.0 * low] {
                let mut s = Shifter::new(RATE, window, 0);
                for x in sung(hz, 9600) {
                    s.next([x, x], &[]);
                }
                let read = f64::from(s.pitch().expect("a pitch"));
                assert!((1200.0 * (read / hz).log2()).abs() < 4.0, "{window} {hz} {read}");
            }
        }
    }

    #[test]
    fn a_voice_at_its_own_pitch_is_the_sound_again() {
        let x = sung(220.0, 48000);
        let mut s = Shifter::new(RATE, 1024, 1);
        let y: Vec<f32> = x.iter().map(|&v| s.next([v, v], &[PLAIN]).0[0]).collect();
        let off: f32 = (24000..48000).map(|i| (y[i] - x[i - 1024]).abs()).fold(0.0, f32::max);
        assert!(off < 0.1, "{off}");
    }

    #[test]
    fn a_fifth_up_and_an_octave_down_sound_there() {
        let x = sung(220.0, 48000);
        for st in [7.0f32, -12.0, 3.0] {
            let mut s = Shifter::new(RATE, 1024, 1);
            let y: Vec<f32> = x.iter().map(|&v| s.next([v, v], &[Sing { ratio: ratio(st), ..PLAIN }]).0[0]).collect();
            let hz = 220.0 * f64::from(ratio(st));
            let there = level(&y[24000..], hz) + level(&y[24000..], 2.0 * hz);
            assert!(there > 0.15 && level(&y[24000..], 330.0 * 1.06) < 0.02, "{st} {there}");
        }
    }

    #[test]
    fn the_highest_shifts_come_to_an_end() {
        // A glide, with silence in it, sung as high as it goes: marks are far apart then, pulses close together.
        let glide = [70.0, 95.0, 400.0, 61.0].into_iter().flat_map(|hz| sung(hz, 9600).into_iter().chain([0.0; 3000]));
        for window in [1024, 2048] {
            let mut s = Shifter::new(RATE, window, 1);
            for (i, v) in glide.clone().enumerate() {
                let r = if i % 5000 < 2500 { 9.0 } else { 7.9 };
                let y = s.next([v, v], &[Sing { ratio: r, ..PLAIN }]).0;
                assert!(y[0].is_finite());
            }
        }
    }

    #[test]
    fn a_low_note_after_a_high_one_goes_on() {
        // At its own pitch, with long grains, from every step to every other.
        let notes = [1200.0, 47.0, 316.0, 48.0, 900.0, 60.0, 200.0, 47.5];
        for window in [1024, 2048, 4096] {
            let mut s = Shifter::new(RATE, window, 1);
            for (k, v) in notes.into_iter().flat_map(|hz| sung(hz, 4000)).enumerate() {
                let formant = if k % 9000 < 4500 { 0.65 } else { 0.25 };
                let y = s.next([v, v], &[Sing { formant, ..PLAIN }]).0;
                assert!(y[0].is_finite());
            }
        }
    }

    #[test]
    fn noise_is_breath() {
        let mut n = super::super::parts::Noise::default();
        let mut s = Shifter::new(RATE, 1024, 1);
        let air = (0..24000).map(|_| s.next([n.next() * 0.2; 2], &[PLAIN]).2).last().unwrap();
        assert!(air > 0.9, "{air}");
    }
}
