// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's plain vocoder (Lemon Classic Vocoder): the left side's bands open the right side's.
//!
//! The controls and what they do follow Image-Line's public manual page of Fruity Vocoder, and the order of the
//! settings the open-source converter DawVert. The units of the stored numbers (Hz for the frequency range,
//! milliseconds for the envelope, 128 for a full level) are inferred.

use super::blood_overdrive::{Svf, SvfAt};
use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const MIN: usize = 0;
pub const MAX: usize = 1;
pub const SCALE: usize = 2;
pub const INVERT: usize = 3;
pub const FORMANT: usize = 4;
pub const BANDWIDTH: usize = 5;
pub const ATTACK: usize = 6;
pub const RELEASE: usize = 7;
pub const HOLD: usize = 8;
pub const MODULATOR: usize = 9;
pub const CARRIER: usize = 10;
pub const WET: usize = 11;
pub const PARAMS: usize = 12;

const LEVEL: Unit = Unit::Linear(100.0 / 128.0, 1, "%");

pub const KNOBS: [Knob; PARAMS] = [
    knob("min", "Lowest frequency", "MIN", (0, 22050), 80, Unit::Linear(1.0, 0, " Hz")),
    knob("max", "Highest frequency", "MAX", (0, 22050), 10000, Unit::Linear(1.0, 0, " Hz")),
    knob("scale", "Frequency scale", "SCALE", (0, 100), 100, Unit::Linear(1.0, 0, "% log")),
    switch("invert", "Invert frequencies", "INVERT", 0),
    knob("formant", "Formant", "FORM", (-100, 100), 0, Unit::Linear(0.24, 2, " semitones")),
    knob("bandwidth", "Bandwidth", "BW", (0, 200), 100, Unit::Linear(1.0, 0, "%")),
    knob("attack", "Attack", "ATT", (0, 1000), 5, Unit::Linear(1.0, 0, " ms")),
    knob("release", "Decay", "DEC", (0, 1000), 30, Unit::Linear(1.0, 0, " ms")),
    switch("hold", "Hold", "HOLD", 0),
    knob("modulator", "Modulator mix", "LEFT", (0, 128), 0, LEVEL),
    knob("carrier", "Carrier mix", "RIGHT", (0, 128), 0, LEVEL),
    knob("wet", "Vocoder mix", "WET", (0, 128), 128, LEVEL),
];

/// The numbers of bands offered, and the most a saved state may ask for.
pub const COUNTS: [usize; 6] = [4, 8, 16, 32, 64, 128];
pub const MOST: usize = 128;
/// The most stages of a band's filter.
pub const STAGES: usize = 4;

/// What the state holds before the settings: the version, the number of bands, the filter's order, four bytes, which
/// side is the modulator (a byte), and each band's level.
#[derive(Clone, Debug, PartialEq)]
pub struct Bands {
    pub order: usize,
    pub swapped: bool,
    pub levels: Vec<f32>,
}

const HEAD: usize = 17;

/// Where the settings start in a state.
pub fn settings_at(raw: &[u8]) -> Option<usize> {
    let n = u32::from_le_bytes(raw.get(4..8)?.try_into().ok()?) as usize;
    (1..=1024).contains(&n).then_some(HEAD + 4 * n)
}

impl Bands {
    pub fn of(raw: &[u8]) -> Option<Bands> {
        let at = settings_at(raw)?;
        let levels = raw.get(HEAD..at)?.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        Some(Bands {
            order: (u32::from_le_bytes(raw[8..12].try_into().ok()?) as usize).min(STAGES - 1),
            swapped: raw[16] != 0,
            levels: levels.map(|x| if x.is_finite() { x.clamp(0.0, 4.0) } else { 1.0 }).collect(),
        })
    }

    /// The state with these bands in place of its own.
    pub fn written(&self, raw: &[u8]) -> Vec<u8> {
        let (head, rest) = match settings_at(raw).filter(|&at| at <= raw.len()) {
            Some(at) => (&raw[..HEAD], &raw[at..]),
            None => (&[0u8; HEAD][..], &[][..]),
        };
        let mut b = head.to_vec();
        b[4..8].copy_from_slice(&(self.levels.len() as u32).to_le_bytes());
        b[8..12].copy_from_slice(&(self.order as u32).to_le_bytes());
        b[16] = self.swapped.into();
        b.extend(self.levels.iter().flat_map(|x| x.to_le_bytes()));
        b.extend(rest);
        b
    }

    /// As many bands as `n`, each with the level its place had.
    pub fn resized(&self, n: usize) -> Bands {
        let m = self.levels.len();
        Bands { levels: (0..n).map(|k| self.levels[k * m / n]).collect(), ..self.clone() }
    }
}

pub fn default_state() -> Vec<u8> {
    let mut b = Bands { order: 1, swapped: false, levels: vec![1.0; 32] }.written(&[]);
    b.extend(KNOBS.iter().flat_map(|k| k.start.to_le_bytes()));
    b
}

/// The middle of band `k` of `n` in Hz.
pub fn middle(v: &[f32; PARAMS], k: usize, n: usize) -> f32 {
    let (lo, hi) = (v[MIN].min(v[MAX]).max(20.0), v[MIN].max(v[MAX]).max(40.0));
    let x = (k as f32 + 0.5) / n as f32;
    let (line, log) = (lo + (hi - lo) * x, lo * (hi / lo).powf(x));
    line + (log - line) * v[SCALE] / 100.0
}

#[derive(Clone, Copy, Default)]
struct Band {
    hear: [Svf; STAGES],
    play: [Svf; STAGES],
    hear_at: SvfAt,
    play_at: SvfAt,
    envelope: Pole,
}

pub struct ClassicVocoder {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    bands: Bands,
    filters: Vec<Band>,
    makeup: f32,
    modulator: Glide,
    carrier: Glide,
    wet: Glide,
}

impl ClassicVocoder {
    pub fn new(rate: u32, v: &[i32], raw: &[u8]) -> ClassicVocoder {
        let g = Glide::new(rate, 0.0);
        let mut c = ClassicVocoder {
            rate: rate as f32,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            bands: Bands::of(raw).or_else(|| Bands::of(&default_state())).unwrap(),
            filters: Vec::with_capacity(MOST),
            makeup: 1.0,
            modulator: g,
            carrier: g,
            wet: g,
        };
        c.derive();
        [&mut c.modulator, &mut c.carrier, &mut c.wet].into_iter().for_each(Glide::end);
        c
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = self.v;
        if self.bands.levels.len() > MOST {
            self.bands = self.bands.resized(MOST);
        }
        let n = self.bands.levels.len();
        self.filters.resize(n, Band::default());
        let shift = 2f32.powf(v[FORMANT] / 12.0);
        let width = 2f32.powf((v[BANDWIDTH] - 100.0) / 50.0);
        for k in 0..n {
            let (below, above) = (middle(&v, k.saturating_sub(1), n), middle(&v, (k + 1).min(n - 1), n));
            let hz = middle(&v, k, n);
            // A band as wide as the step to the next one; stages in a row narrow it.
            let step = ((above - below) / if k == 0 || k + 1 == n { 1.0 } else { 2.0 } / hz).max(0.01);
            let damping = step * (1.0 + 0.4 * self.bands.order as f32);
            let f = &mut self.filters[k];
            f.play_at = SvfAt::new((hz * shift).min(0.45 * self.rate), damping * width, self.rate);
            let heard = if v[INVERT] > 0.5 { n - 1 - k } else { k };
            f.hear_at = SvfAt::new(middle(&v, heard, n), damping, self.rate);
        }
        // The more bands, the less of the carrier is in each.
        self.makeup = 4.0 * (n as f32 / 16.0).sqrt().max(1.0);
        self.modulator.set(v[MODULATOR] / 100.0);
        self.carrier.set(v[CARRIER] / 100.0);
        self.wet.set(v[WET] / 100.0);
    }
}

impl Planar for ClassicVocoder {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        if let Some(b) = Bands::of(raw).filter(|b| *b != self.bands) {
            self.bands = b;
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        let raw = self.bands.written(&[]);
        *self = ClassicVocoder::new(rate, &self.ints, &raw);
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate as u32);
    }
    /// The bands' envelopes, at most as many as fit.
    fn show(&self, values: &mut [f32]) {
        let n = self.filters.len();
        let m = values.len();
        for (i, v) in values.iter_mut().enumerate() {
            let (a, b) = (i * n / m, ((i + 1) * n / m).max(i * n / m + 1));
            *v = self.filters[a..b.min(n)].iter().map(|f| f.envelope.0).fold(0.0, f32::max);
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let v = self.v;
        let (up, down) = (settle(v[ATTACK] / 1000.0, self.rate), settle(v[RELEASE] / 1000.0, self.rate));
        let hold = v[HOLD] > 0.5;
        let stages = self.bands.order + 1;
        for (l, r) in left.iter_mut().zip(right) {
            let (m, c) = if self.bands.swapped { (*r, *l) } else { (*l, *r) };
            let mut y = 0.0;
            for (f, level) in self.filters.iter_mut().zip(&self.bands.levels) {
                if !hold {
                    let mut a = m;
                    for s in &mut f.hear[..stages] {
                        a = s.next(a, &f.hear_at).1;
                    }
                    f.envelope.follow(a.abs() + 1e-20, up, down);
                }
                let mut b = c;
                for s in &mut f.play[..stages] {
                    b = s.next(b, &f.play_at).1;
                }
                y += b * f.envelope.0 * level;
            }
            let out = m * self.modulator.next() + c * self.carrier.next() + y * self.makeup * self.wet.next();
            (*l, *r) = (out, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)], swapped: bool) -> ClassicVocoder {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        let mut b = Bands::of(&default_state()).unwrap();
        b.swapped = swapped;
        ClassicVocoder::new(RATE, &v, &b.written(&default_state()))
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut g = Noise::default();
        (0..n).map(|_| 0.3 * g.next()).collect()
    }

    fn part(x: &[f32], lo: f32, hi: f32) -> f32 {
        let l = super::super::spectrum::levels(&x[16384..32768]);
        let bin = RATE as f32 / 16384.0;
        l[(lo / bin) as usize..(hi / bin) as usize].iter().map(|x| x * x).sum::<f32>().sqrt()
    }

    #[test]
    fn the_left_sides_tone_opens_the_right_sides_noise_there() {
        let (tone, noise) = (sine(1000.0, 0.5, 40000), noise(40000));
        let (l, _) = run(&mut with(&[], false), &tone, &noise);
        assert!(part(&l, 800.0, 1250.0) > 10.0 * part(&l, 3000.0, 5000.0));
        let (s, _) = run(&mut with(&[], true), &noise, &tone);
        assert!(l.iter().zip(&s).all(|(a, b)| a == b));
        // An octave up by the formant, and turned over.
        let (up, _) = run(&mut with(&[(FORMANT, 50)], false), &tone, &noise);
        assert!(part(&up, 1700.0, 2400.0) > 3.0 * part(&up, 800.0, 1200.0));
        let (over, _) = run(&mut with(&[(INVERT, 1), (MIN, 100), (MAX, 1600)], false), &tone, &noise);
        assert!(part(&over, 120.0, 200.0) > 3.0 * part(&over, 800.0, 1200.0));
    }

    #[test]
    fn hold_keeps_the_bands_and_the_mix_passes_the_sides() {
        let (tone, noise, quiet) = (sine(1000.0, 0.5, 40000), noise(40000), vec![0.0; 40000]);
        let mut p = with(&[], false);
        run(&mut p, &tone, &noise);
        let mut v = starts(&KNOBS);
        v[HOLD] = 1;
        p.set(&v);
        assert!(part(&run(&mut p, &quiet, &noise).0, 800.0, 1250.0) > 0.001);
        let (l, _) = run(&mut with(&[(WET, 0), (MODULATOR, 128)], false), &tone, &noise);
        assert_eq!(l, tone);
    }

    #[test]
    fn a_state_keeps_its_bands() {
        let mut b = Bands { order: 2, swapped: true, levels: (0..8).map(|k| k as f32 / 8.0).collect() };
        let raw = b.written(&default_state());
        assert_eq!((Bands::of(&raw).unwrap(), raw.len()), (b.clone(), 17 + 8 * 4 + 4 * PARAMS));
        b = b.resized(16);
        assert!(b.levels[15] == 7.0 / 8.0 && b.levels.len() == 16);
        assert_eq!(settings_at(&[0; 8]), None);
    }
}
