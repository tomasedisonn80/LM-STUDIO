// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's vocoder (Lemon Vocoder, a recreation of FL's Vocodex mixer effect).
//!
//! A band-split channel vocoder: the modulator (its left and right summed) and the carrier are split by the same bank
//! of band-pass filters; each modulator band is followed by an envelope (peak with hold, or RMS over the hold time,
//! then attack and release), and the carrier's band of the same frequency is played at that envelope. The bands' sum
//! is the wet signal; the modulator and the carrier can also pass through (the modulator high-passed, the carrier
//! low-passed), and noise can be added to the carrier before the split. The carrier keeps its stereo; the modulator's
//! pass-through too.
//!
//! The band spacing, the filter shapes, the envelope laws and the level of the wet signal are Lemon Studio's own design
//! (spec plugins/lemon-vocoder.md §4); what the saved state's ints mean is measured (plugins/vocodex.md).
//!
// spec: plugins/vocodex.md, plugins/lemon-vocoder.md

use std::f64::consts::{LN_2, TAU};

use super::Effect;

/// The most bands (the original's range is 5..100).
pub const MAX_BANDS: usize = 100;
/// The fewest bands.
pub const MIN_BANDS: usize = 5;
/// The steepest band filters: sections in a row.
pub const MAX_ORDER: usize = 4;
/// Maximum stereo modulation-unison voices.
pub const MAX_UNISON: usize = 5;

/// The level the bands' sum is played at (Lemon Studio choice: a modulator around -12 dBFS gives about the carrier's
/// level).
pub const MAKEUP: f64 = 4.0;

/// A harmonic waveform for the internal carrier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CarrierWave {
    #[default]
    Saw,
    Square,
    Triangle,
}

/// The internal carrier's sound and saved chord. Each bit represents one MIDI key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CarrierSettings {
    wave: CarrierWave,
    keys: u128,
}

impl Default for CarrierSettings {
    fn default() -> Self {
        Self { wave: CarrierWave::Saw, keys: 1 << 60 }
    }
}

impl CarrierSettings {
    fn from_state(tail: &[u8]) -> Option<Self> {
        let len = usize::from(*tail.first()?);
        let name = String::from_utf8_lossy(tail.get(1..1 + len)?).to_ascii_lowercase();
        let wave = if name.contains("square") || name.contains("pulse") {
            CarrierWave::Square
        } else if name.contains("triangle") {
            CarrierWave::Triangle
        } else {
            CarrierWave::Saw
        };
        let count_at = len + 1;
        let count = u32::from_le_bytes(tail.get(count_at..count_at + 4)?.try_into().ok()?) as usize;
        if count > 128 {
            return None;
        }
        let mut keys = 0u128;
        for v in tail.get(count_at + 4..count_at + 4 + count * 4)?.chunks_exact(4) {
            let note = u32::from_le_bytes(v.try_into().ok()?);
            if note < 128 {
                keys |= 1u128 << note;
            }
        }
        Some(Self { wave, keys })
    }
}

struct Carrier {
    settings: CarrierSettings,
    held: u128,
    keys: u128,
    phase: [f64; 128],
    step: [f64; 128],
}

impl Default for Carrier {
    fn default() -> Self {
        Self { settings: CarrierSettings::default(), held: 0, keys: 0, phase: [0.0; 128], step: [0.0; 128] }
    }
}

impl Carrier {
    fn set(&mut self, settings: CarrierSettings, rate: f64) {
        self.settings = settings;
        self.step = std::array::from_fn(|key| 523.251_130_601_197_2 * ((key as f64 - 60.0) / 12.0).exp2() / rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.phase.fill(0.0);
        self.keys = self.settings.keys;
        self.held = 0;
    }

    /// The first live key starts a new latch and other held keys add to the chord.
    fn key(&mut self, note: u8, on: bool) {
        if note >= 128 {
            return;
        }
        let key = 1u128 << note;
        if on {
            if self.held == 0 {
                self.keys = 0;
            }
            self.held |= key;
            self.keys |= key;
        } else {
            self.held &= !key;
        }
    }

    #[inline]
    fn next(&mut self) -> f64 {
        let mut keys = self.keys;
        let count = keys.count_ones().max(1);
        let mut sum = 0.0;
        while keys != 0 {
            let key = keys.trailing_zeros() as usize;
            keys &= keys - 1;
            let (phase, step) = (self.phase[key], self.step[key]);
            if step >= 0.45 {
                continue;
            }
            // Smooth discontinuities over one sample on either side of each edge.
            let edge = |t: f64| if t < step {
                let x = t / step;
                2.0 * x - x * x - 1.0
            } else if t > 1.0 - step {
                let x = (t - 1.0) / step;
                x * x + 2.0 * x + 1.0
            } else {
                0.0
            };
            let wave = match self.settings.wave {
                CarrierWave::Saw => 2.0 * phase - 1.0 - edge(phase),
                CarrierWave::Square => (if phase < 0.5 { 1.0 } else { -1.0 }) + edge(phase) - edge((phase + 0.5).fract()),
                CarrierWave::Triangle => 1.0 - 4.0 * (phase - 0.5).abs(),
            };
            sum += wave;
            self.phase[key] = (phase + step).fract();
        }
        0.35 * sum / f64::from(count).sqrt()
    }
}

const MAPPING_POINTS: usize = 65;

/// The saved mapping curves sampled on a common grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BandMappings([[f32; MAPPING_POINTS]; CURVES]);

impl Default for BandMappings {
    fn default() -> Self {
        Self(std::array::from_fn(|curve| {
            let (lo, hi) = default_levels()[curve];
            std::array::from_fn(|point| {
                let x = point as f64 / (MAPPING_POINTS - 1) as f64;
                (lo * (1.0 - x) + hi * x) as f32
            })
        }))
    }
}

impl BandMappings {
    fn of(state: &[u8], positions: &[(usize, usize); CURVES]) -> Self {
        use os_dsp::curve::{Curve, MAP, map_at};
        use os_dsp::num::Reader;

        let mut out = Self::default();
        for (k, &(first, points)) in positions.iter().enumerate() {
            if points > 4096 {
                continue;
            }
            let mut reader = Reader::new(&state[first - 12..]);
            if let Some(mut c) = Curve::read(&mut reader, MAP) {
                if c.points.iter().any(|p| !p.dist.is_finite() || !p.level.is_finite() || !p.tension.is_finite()) {
                    continue;
                }
                c.keep_sytrus();
                for (i, value) in out.0[k].iter_mut().enumerate() {
                    let x = i as f64 / (MAPPING_POINTS - 1) as f64;
                    let mapped = map_at(&c, x, 0.0);
                    if mapped.is_finite() {
                        *value = mapped.clamp(0.0, 1.0);
                    }
                }
            }
        }
        out
    }

    fn get(&self, curve: usize, position: f64) -> f64 {
        let points = &self.0[curve];
        let x = position.clamp(0.0, 1.0) * (MAPPING_POINTS - 1) as f64;
        let i = x as usize;
        let a = f64::from(points[i]);
        let b = f64::from(points[(i + 1).min(MAPPING_POINTS - 1)]);
        a + (b - a) * x.fract()
    }
}

/// Sources to follow (carrier volume, consonants) and paths to shape (dry modulator, carrier noise).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Contour {
    pub from: u8,
    pub to: u8,
}

impl Contour {
    pub fn from_packed(value: u8) -> Option<Self> {
        (value < 16).then_some(Self { from: value & 3, to: value >> 2 })
    }

    pub fn packed(self) -> u8 {
        self.from | self.to << 2
    }
}

/// The vocoder's settings in plain units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Bands, 5..100.
    pub bands: usize,
    /// Band-pass sections in a row per band, 1..4 (the original's ORDER).
    pub order: usize,
    /// The lowest and the highest band's centre, in Hz.
    pub low_hz: f64,
    pub high_hz: f64,
    /// A band's width as a share of the spacing between band centres (1: neighbours cross at their -3 dB points).
    pub width: f64,
    /// Relative width of the analysis bands.
    pub mod_width: f64,
    /// Shifts the modulator's spectral envelope by semitones.
    pub pitch: f64,
    /// Unison order from 1 to 5. Zero disables the extra processing.
    pub unison: usize,
    /// Additional voices' detune, in semitones, and stereo spread (−1..1).
    pub unison_shift: f64,
    pub unison_pan: f64,
    /// Shapes the attack and release envelopes (1 keeps the exponential response).
    pub attack_curve: f64,
    pub release_curve: f64,
    pub mapping: Option<BandMappings>,
    /// Envelope times in milliseconds.
    pub attack_ms: f64,
    pub release_ms: f64,
    pub hold_ms: f64,
    /// RMS detection (the hold time is the window) instead of peaks held for the hold time.
    pub rms: bool,
    /// Linear gains: the vocoded signal, the modulator's and the carrier's pass-through, the noise added to the carrier.
    pub wet: f64,
    pub mod_level: f64,
    pub car_level: f64,
    pub noise: f64,
    /// The modulator pass-through's high-pass, the carrier pass-through's low-pass and the added noise's high-pass
    /// cutoffs, in Hz (0: no filter).
    pub mod_hp_hz: f64,
    pub car_lp_hz: f64,
    pub noise_hp_hz: f64,
    pub contour: Contour,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            bands: 32,
            order: 2,
            low_hz: 80.0,
            high_hz: 12000.0,
            width: 1.0,
            mod_width: 1.0,
            pitch: 0.0,
            unison: 0,
            unison_shift: 0.0,
            unison_pan: 0.0,
            attack_curve: 1.0,
            release_curve: 1.0,
            mapping: None,
            attack_ms: 2.0,
            release_ms: 40.0,
            hold_ms: 5.0,
            rms: false,
            wet: 1.0,
            mod_level: 0.0,
            car_level: 0.0,
            noise: 0.0,
            mod_hp_hz: 5000.0,
            car_lp_hz: 500.0,
            noise_hp_hz: 0.0,
            contour: Contour::default(),
        }
    }
}

impl Params {
    /// The band centres: spaced evenly in octaves from `low_hz` to `high_hz`.
    pub fn centres(&self) -> Vec<f64> {
        let n = self.bands.clamp(MIN_BANDS, MAX_BANDS);
        let (lo, hi) = (self.low_hz.max(1.0), self.high_hz.max(self.low_hz.max(1.0) * 1.01));
        (0..n).map(|b| {
            let x = b as f64 / (n - 1) as f64;
            self.mapping.as_ref().map_or_else(|| lo * (hi / lo).powf(x), |m| distribution_hz(m.get(DISTRIBUTION, x)))
        }).collect()
    }

    /// A band's width in octaves.
    pub fn octaves(&self) -> f64 {
        let n = self.bands.clamp(MIN_BANDS, MAX_BANDS);
        let (lo, hi) = (self.low_hz.max(1.0), self.high_hz.max(self.low_hz.max(1.0) * 1.01));
        ((hi / lo).log2() / (n - 1) as f64 * self.width).clamp(0.01, 4.0)
    }
}

/// A biquad's coefficients, normalised (`a0 = 1`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Coefs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

impl Coefs {
    /// A band-pass with 0 dB at its centre `hz` and a width of `oct` octaves between its -3 dB points.
    fn band(hz: f64, oct: f64, rate: f64) -> Coefs {
        let w = TAU * hz / rate;
        let (s, c) = w.sin_cos();
        let alpha = s * (LN_2 / 2.0 * oct * w / s).sinh();
        let n = 1.0 / (1.0 + alpha);
        Coefs { b0: alpha * n, b1: 0.0, b2: -alpha * n, a1: -2.0 * c * n, a2: (1.0 - alpha) * n }
    }

    /// A two-pole low-pass (`high`: high-pass) at `hz`, Q 0.707; a frequency of 0 passes everything.
    fn pass(hz: f64, rate: f64, high: bool) -> Coefs {
        if hz <= 0.0 {
            return Coefs { b0: 1.0, ..Coefs::default() };
        }
        let w = TAU * hz.clamp(10.0, rate * 0.45) / rate;
        let (s, c) = w.sin_cos();
        let alpha = s / std::f64::consts::SQRT_2;
        let n = 1.0 / (1.0 + alpha);
        let (b0, b1) = if high { ((1.0 + c) / 2.0, -(1.0 + c)) } else { ((1.0 - c) / 2.0, 1.0 - c) };
        Coefs { b0: b0 * n, b1: b1 * n, b2: b0 * n, a1: -2.0 * c * n, a2: (1.0 - alpha) * n }
    }
}

/// A biquad's state (transposed direct form II).
#[derive(Clone, Copy, Debug, Default)]
struct State {
    s1: f64,
    s2: f64,
}

impl State {
    #[inline]
    fn run(&mut self, c: &Coefs, x: f64) -> f64 {
        let y = c.b0 * x + self.s1;
        self.s1 = c.b1 * x - c.a1 * y + self.s2;
        self.s2 = c.b2 * x - c.a2 * y;
        y
    }

    /// Flushes values too small to matter (no denormals in long silences).
    fn flush(&mut self) {
        if self.s1.abs() < 1e-30 {
            self.s1 = 0.0;
        }
        if self.s2.abs() < 1e-30 {
            self.s2 = 0.0;
        }
    }
}

/// 4-band SoA analysis follower for one unison voice.
#[derive(Clone, Copy, Debug, Default)]
struct FollowerGroup {
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    s1: [[f64; 4]; MAX_ORDER],
    s2: [[f64; 4]; MAX_ORDER],
    det: [f64; 4],
    held: [f64; 4],
    env: [f64; 4],
}

impl FollowerGroup {
    fn reset_state(&mut self) {
        self.s1 = [[0.0; 4]; MAX_ORDER];
        self.s2 = [[0.0; 4]; MAX_ORDER];
        self.det = [0.0; 4];
        self.held = [0.0; 4];
        self.env = [0.0; 4];
    }

    fn flush(&mut self, order: usize) -> bool {
        let mut quiet = true;
        for st in 0..order {
            for l in 0..4 {
                if self.s1[st][l].abs() < 1e-30 {
                    self.s1[st][l] = 0.0;
                } else if self.s1[st][l].abs() >= 1e-9 {
                    quiet = false;
                }
                if self.s2[st][l].abs() < 1e-30 {
                    self.s2[st][l] = 0.0;
                } else if self.s2[st][l].abs() >= 1e-9 {
                    quiet = false;
                }
            }
        }
        for l in 0..4 {
            if self.env[l] < 1e-30 {
                self.env[l] = 0.0;
            } else if self.env[l] >= 1e-9 {
                quiet = false;
            }
            if self.det[l] < 1e-30 {
                self.det[l] = 0.0;
            } else if self.det[l] >= 1e-9 {
                quiet = false;
            }
        }
        quiet
    }
}

/// Four synthesis/analysis bands packed in Structure-of-Arrays form for 4-wide `f64` AVX2+FMA / 2-wide NEON execution.
#[derive(Clone, Debug, Default)]
struct BandGroup {
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    car_s1: [[[f64; 4]; MAX_ORDER]; 2],
    car_s2: [[[f64; 4]; MAX_ORDER]; 2],
    dry_s1: [[f64; 4]; 2],
    dry_s2: [[f64; 4]; 2],
    modulator: Vec<FollowerGroup>,
    attack: [f64; 4],
    release: [f64; 4],
    window: [f64; 4],
    hold: [f64; 4],
    gain_l: [f64; 4],
    gain_r: [f64; 4],
    offset: [f64; 4],
    gate: [f64; 4],
    pass: [f64; 4],
    saturation: [f64; 4],
    has_pass: bool,
    has_sat: bool,
}

impl BandGroup {
    fn reset_state(&mut self) {
        self.car_s1 = [[[0.0; 4]; MAX_ORDER]; 2];
        self.car_s2 = [[[0.0; 4]; MAX_ORDER]; 2];
        self.dry_s1 = [[0.0; 4]; 2];
        self.dry_s2 = [[0.0; 4]; 2];
        for m in &mut self.modulator {
            m.reset_state();
        }
    }

    fn flush(&mut self, order: usize) -> bool {
        let mut quiet = true;
        for ch in 0..2 {
            for st in 0..order {
                for l in 0..4 {
                    if self.car_s1[ch][st][l].abs() < 1e-30 {
                        self.car_s1[ch][st][l] = 0.0;
                    } else if self.car_s1[ch][st][l].abs() >= 1e-9 {
                        quiet = false;
                    }
                    if self.car_s2[ch][st][l].abs() < 1e-30 {
                        self.car_s2[ch][st][l] = 0.0;
                    } else if self.car_s2[ch][st][l].abs() >= 1e-9 {
                        quiet = false;
                    }
                }
            }
            if self.has_pass {
                for l in 0..4 {
                    if self.dry_s1[ch][l].abs() < 1e-30 {
                        self.dry_s1[ch][l] = 0.0;
                    } else if self.dry_s1[ch][l].abs() >= 1e-9 {
                        quiet = false;
                    }
                    if self.dry_s2[ch][l].abs() < 1e-30 {
                        self.dry_s2[ch][l] = 0.0;
                    } else if self.dry_s2[ch][l].abs() >= 1e-9 {
                        quiet = false;
                    }
                }
            }
        }
        for m in &mut self.modulator {
            if !m.flush(order) {
                quiet = false;
            }
        }
        quiet
    }

    fn clear_lane(&mut self, lane: usize) {
        self.b0[lane] = 0.0;
        self.a1[lane] = 0.0;
        self.a2[lane] = 0.0;
        for ch in 0..2 {
            for st in 0..MAX_ORDER {
                self.car_s1[ch][st][lane] = 0.0;
                self.car_s2[ch][st][lane] = 0.0;
            }
            self.dry_s1[ch][lane] = 0.0;
            self.dry_s2[ch][lane] = 0.0;
        }
        for m in &mut self.modulator {
            m.b0[lane] = 0.0;
            m.a1[lane] = 0.0;
            m.a2[lane] = 0.0;
            for st in 0..MAX_ORDER {
                m.s1[st][lane] = 0.0;
                m.s2[st][lane] = 0.0;
            }
            m.det[lane] = 0.0;
            m.held[lane] = 0.0;
            m.env[lane] = 0.0;
        }
        self.attack[lane] = 0.0;
        self.release[lane] = 0.0;
        self.window[lane] = 0.0;
        self.hold[lane] = 0.0;
        self.gain_l[lane] = 0.0;
        self.gain_r[lane] = 0.0;
        self.offset[lane] = 0.0;
        self.gate[lane] = 0.0;
        self.pass[lane] = 0.0;
        self.saturation[lane] = 0.0;
    }
}

/// 64-frame tile size for register-resident SoA band processing.
const CHUNK: usize = 64;

/// Runs `ORDER` cascaded band-pass biquads (`b1 == 0, b2 == -b0`) for 4 bands across `k` frames (portable fallback).
#[inline(always)]
fn bp_block_scalar<const ORDER: usize>(
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    s1: &mut [[f64; 4]; MAX_ORDER],
    s2: &mut [[f64; 4]; MAX_ORDER],
    inp: &[f64],
    out: &mut [[f64; 4]],
) {
    let mut ls1 = [[0.0f64; 4]; ORDER];
    let mut ls2 = [[0.0f64; 4]; ORDER];
    for st in 0..ORDER {
        ls1[st] = s1[st];
        ls2[st] = s2[st];
    }
    for (i, &x0) in inp.iter().enumerate() {
        let mut x = [x0; 4];
        for st in 0..ORDER {
            for l in 0..4 {
                let bx = b0[l] * x[l];
                let y = bx + ls1[st][l];
                ls1[st][l] = ls2[st][l] - a1[l] * y;
                ls2[st][l] = -bx - a2[l] * y;
                x[l] = y;
            }
        }
        out[i] = x;
    }
    for st in 0..ORDER {
        s1[st] = ls1[st];
        s2[st] = ls2[st];
    }
}

/// Fast-path 4-band group processor for default peak+hold, unison=1, linear curves, no saturation (portable fallback).
fn process_group_fast_scalar<const ORDER: usize>(
    g: &mut BandGroup,
    k: usize,
    m_buf: &[f64],
    xl_buf: &[f64],
    xr_buf: &[f64],
    yl_acc: &mut [[f64; 4]],
    yr_acc: &mut [[f64; 4]],
) {
    let f = &mut g.modulator[0];
    let (mb0, ma1, ma2) = (f.b0, f.a1, f.a2);
    let mut ms1 = [[0.0f64; 4]; ORDER];
    let mut ms2 = [[0.0f64; 4]; ORDER];
    for st in 0..ORDER {
        ms1[st] = f.s1[st];
        ms2[st] = f.s2[st];
    }
    let mut det = f.det;
    let mut held = f.held;
    let mut env = f.env;
    let hold_v = g.hold;
    let atk = g.attack;
    let rel = g.release;
    let gate = g.gate;
    let gain_l = g.gain_l;
    let gain_r = g.gain_r;
    let offset = g.offset;

    let mut gl_buf = [[0.0f64; 4]; CHUNK];
    let mut gr_buf = [[0.0f64; 4]; CHUNK];

    for i in 0..k {
        let mut x = [m_buf[i]; 4];
        for st in 0..ORDER {
            for l in 0..4 {
                let bx = mb0[l] * x[l];
                let y = bx + ms1[st][l];
                ms1[st][l] = ms2[st][l] - ma1[l] * y;
                ms2[st][l] = -bx - ma2[l] * y;
                x[l] = y;
            }
        }
        for l in 0..4 {
            let peak = x[l].abs();
            if peak >= det[l] {
                det[l] = peak;
                held[l] = hold_v[l];
            } else if held[l] > 0.0 {
                held[l] -= 1.0;
            } else {
                det[l] = peak;
            }
            let level = det[l];
            let speed = if level > env[l] { atk[l] } else { rel[l] };
            env[l] += (level - env[l]) * speed;
            let amp = (env[l] - gate[l]).max(0.0);
            gl_buf[i][l] = (amp * gain_l[l] + offset[l]).max(0.0);
            gr_buf[i][l] = (amp * gain_r[l] + offset[l]).max(0.0);
        }
    }
    for st in 0..ORDER {
        f.s1[st] = ms1[st];
        f.s2[st] = ms2[st];
    }
    f.det = det;
    f.held = held;
    f.env = env;

    let (cb0, ca1, ca2) = (g.b0, g.a1, g.a2);
    for (ch, (src, gbuf, acc)) in [
        (0usize, (xl_buf, &gl_buf[..k], yl_acc)),
        (1usize, (xr_buf, &gr_buf[..k], yr_acc)),
    ] {
        let mut cs1 = [[0.0f64; 4]; ORDER];
        let mut cs2 = [[0.0f64; 4]; ORDER];
        for st in 0..ORDER {
            cs1[st] = g.car_s1[ch][st];
            cs2[st] = g.car_s2[ch][st];
        }
        for i in 0..k {
            let mut x = [src[i]; 4];
            for st in 0..ORDER {
                for l in 0..4 {
                    let bx = cb0[l] * x[l];
                    let y = bx + cs1[st][l];
                    cs1[st][l] = cs2[st][l] - ca1[l] * y;
                    cs2[st][l] = -bx - ca2[l] * y;
                    x[l] = y;
                }
            }
            for l in 0..4 {
                acc[i][l] += x[l] * gbuf[i][l];
            }
        }
        for st in 0..ORDER {
            g.car_s1[ch][st] = cs1[st];
            g.car_s2[ch][st] = cs2[st];
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn bp_block_avx2<const ORDER: usize>(
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    s1: &mut [[f64; 4]; MAX_ORDER],
    s2: &mut [[f64; 4]; MAX_ORDER],
    inp: &[f64],
    out: &mut [[f64; 4]],
) {
    use std::arch::x86_64::*;
    let vb0 = unsafe { _mm256_loadu_pd(b0.as_ptr()) };
    let va1 = unsafe { _mm256_loadu_pd(a1.as_ptr()) };
    let va2 = unsafe { _mm256_loadu_pd(a2.as_ptr()) };
    let sign = _mm256_set1_pd(-0.0);
    let mut ls1 = [_mm256_setzero_pd(); ORDER];
    let mut ls2 = [_mm256_setzero_pd(); ORDER];
    for st in 0..ORDER {
        ls1[st] = unsafe { _mm256_loadu_pd(s1[st].as_ptr()) };
        ls2[st] = unsafe { _mm256_loadu_pd(s2[st].as_ptr()) };
    }
    for (i, &x0) in inp.iter().enumerate() {
        let mut x = _mm256_set1_pd(x0);
        for st in 0..ORDER {
            let bx = _mm256_mul_pd(vb0, x);
            let y = _mm256_add_pd(bx, ls1[st]);
            ls1[st] = _mm256_fnmadd_pd(va1, y, ls2[st]);
            ls2[st] = _mm256_xor_pd(_mm256_fmadd_pd(va2, y, bx), sign);
            x = y;
        }
        unsafe { _mm256_storeu_pd(out[i].as_mut_ptr(), x) };
    }
    for st in 0..ORDER {
        unsafe {
            _mm256_storeu_pd(s1[st].as_mut_ptr(), ls1[st]);
            _mm256_storeu_pd(s2[st].as_mut_ptr(), ls2[st]);
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn process_group_fast_avx2<const ORDER: usize>(
    g: &mut BandGroup,
    k: usize,
    m_buf: &[f64],
    xl_buf: &[f64],
    xr_buf: &[f64],
    yl_acc: &mut [[f64; 4]],
    yr_acc: &mut [[f64; 4]],
) {
    use std::arch::x86_64::*;
    let zero = _mm256_setzero_pd();
    let one = _mm256_set1_pd(1.0);
    let sign = _mm256_set1_pd(-0.0);

    let mut gl_buf = [[0.0f64; 4]; CHUNK];
    let mut gr_buf = [[0.0f64; 4]; CHUNK];

    // Pass A: Modulator 4-band BP + peak/hold envelope + gain/offset in YMM registers.
    {
        let f = &mut g.modulator[0];
        let mb0 = unsafe { _mm256_loadu_pd(f.b0.as_ptr()) };
        let ma1 = unsafe { _mm256_loadu_pd(f.a1.as_ptr()) };
        let ma2 = unsafe { _mm256_loadu_pd(f.a2.as_ptr()) };
        let mut ms1 = [_mm256_setzero_pd(); ORDER];
        let mut ms2 = [_mm256_setzero_pd(); ORDER];
        for st in 0..ORDER {
            ms1[st] = unsafe { _mm256_loadu_pd(f.s1[st].as_ptr()) };
            ms2[st] = unsafe { _mm256_loadu_pd(f.s2[st].as_ptr()) };
        }
        let mut det = unsafe { _mm256_loadu_pd(f.det.as_ptr()) };
        let mut held = unsafe { _mm256_loadu_pd(f.held.as_ptr()) };
        let mut env = unsafe { _mm256_loadu_pd(f.env.as_ptr()) };
        let hold_v = unsafe { _mm256_loadu_pd(g.hold.as_ptr()) };
        let atk = unsafe { _mm256_loadu_pd(g.attack.as_ptr()) };
        let rel = unsafe { _mm256_loadu_pd(g.release.as_ptr()) };
        let gate = unsafe { _mm256_loadu_pd(g.gate.as_ptr()) };
        let gain_l = unsafe { _mm256_loadu_pd(g.gain_l.as_ptr()) };
        let gain_r = unsafe { _mm256_loadu_pd(g.gain_r.as_ptr()) };
        let offset = unsafe { _mm256_loadu_pd(g.offset.as_ptr()) };

        for i in 0..k {
            let mut x = _mm256_set1_pd(unsafe { *m_buf.get_unchecked(i) });
            for st in 0..ORDER {
                let bx = _mm256_mul_pd(mb0, x);
                let y = _mm256_add_pd(bx, ms1[st]);
                ms1[st] = _mm256_fnmadd_pd(ma1, y, ms2[st]);
                ms2[st] = _mm256_xor_pd(_mm256_fmadd_pd(ma2, y, bx), sign);
                x = y;
            }
            let peak = _mm256_andnot_pd(sign, x);
            let ge = _mm256_cmp_pd::<_CMP_GE_OQ>(peak, det);
            let gt_zero = _mm256_cmp_pd::<_CMP_GT_OQ>(held, zero);
            // If peak >= det: det = peak, held = hold_v
            // Else if held > 0: det = det, held = held - 1
            // Else: det = peak, held = 0
            let det_else = _mm256_blendv_pd(peak, det, gt_zero);
            det = _mm256_blendv_pd(det_else, peak, ge);
            let held_dec = _mm256_and_pd(gt_zero, _mm256_sub_pd(held, one));
            held = _mm256_blendv_pd(held_dec, hold_v, ge);

            let rising = _mm256_cmp_pd::<_CMP_GT_OQ>(det, env);
            let speed = _mm256_blendv_pd(rel, atk, rising);
            env = _mm256_fmadd_pd(_mm256_sub_pd(det, env), speed, env);

            let amp = _mm256_max_pd(_mm256_sub_pd(env, gate), zero);
            let gl = _mm256_max_pd(_mm256_fmadd_pd(amp, gain_l, offset), zero);
            let gr = _mm256_max_pd(_mm256_fmadd_pd(amp, gain_r, offset), zero);
            unsafe {
                _mm256_storeu_pd(gl_buf.get_unchecked_mut(i).as_mut_ptr(), gl);
                _mm256_storeu_pd(gr_buf.get_unchecked_mut(i).as_mut_ptr(), gr);
            }
        }

        unsafe {
            for st in 0..ORDER {
                _mm256_storeu_pd(f.s1[st].as_mut_ptr(), ms1[st]);
                _mm256_storeu_pd(f.s2[st].as_mut_ptr(), ms2[st]);
            }
            _mm256_storeu_pd(f.det.as_mut_ptr(), det);
            _mm256_storeu_pd(f.held.as_mut_ptr(), held);
            _mm256_storeu_pd(f.env.as_mut_ptr(), env);
        }
    }

    // Pass B: Carrier L and R 4-band BP + FMA accumulate into yl_acc / yr_acc.
    let cb0 = unsafe { _mm256_loadu_pd(g.b0.as_ptr()) };
    let ca1 = unsafe { _mm256_loadu_pd(g.a1.as_ptr()) };
    let ca2 = unsafe { _mm256_loadu_pd(g.a2.as_ptr()) };
    for (ch, (src, gbuf, acc)) in [
        (0usize, (xl_buf, &gl_buf[..k], yl_acc)),
        (1usize, (xr_buf, &gr_buf[..k], yr_acc)),
    ] {
        let mut cs1 = [_mm256_setzero_pd(); ORDER];
        let mut cs2 = [_mm256_setzero_pd(); ORDER];
        for st in 0..ORDER {
            cs1[st] = unsafe { _mm256_loadu_pd(g.car_s1[ch][st].as_ptr()) };
            cs2[st] = unsafe { _mm256_loadu_pd(g.car_s2[ch][st].as_ptr()) };
        }
        for i in 0..k {
            let mut x = _mm256_set1_pd(unsafe { *src.get_unchecked(i) });
            for st in 0..ORDER {
                let bx = _mm256_mul_pd(cb0, x);
                let y = _mm256_add_pd(bx, cs1[st]);
                cs1[st] = _mm256_fnmadd_pd(ca1, y, cs2[st]);
                cs2[st] = _mm256_xor_pd(_mm256_fmadd_pd(ca2, y, bx), sign);
                x = y;
            }
            unsafe {
                let gv = _mm256_loadu_pd(gbuf.get_unchecked(i).as_ptr());
                let prev = _mm256_loadu_pd(acc.get_unchecked(i).as_ptr());
                _mm256_storeu_pd(acc.get_unchecked_mut(i).as_mut_ptr(), _mm256_fmadd_pd(x, gv, prev));
            }
        }
        unsafe {
            for st in 0..ORDER {
                _mm256_storeu_pd(g.car_s1[ch][st].as_mut_ptr(), cs1[st]);
                _mm256_storeu_pd(g.car_s2[ch][st].as_mut_ptr(), cs2[st]);
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
unsafe fn bp_block_neon<const ORDER: usize>(
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    s1: &mut [[f64; 4]; MAX_ORDER],
    s2: &mut [[f64; 4]; MAX_ORDER],
    inp: &[f64],
    out: &mut [[f64; 4]],
) {
    use std::arch::aarch64::*;
    unsafe {
        for half in [0usize, 2usize] {
            let vb0 = vld1q_f64(b0.as_ptr().add(half));
            let va1 = vld1q_f64(a1.as_ptr().add(half));
            let va2 = vld1q_f64(a2.as_ptr().add(half));
            let mut ls1 = [vdupq_n_f64(0.0); ORDER];
            let mut ls2 = [vdupq_n_f64(0.0); ORDER];
            for st in 0..ORDER {
                ls1[st] = vld1q_f64(s1[st].as_ptr().add(half));
                ls2[st] = vld1q_f64(s2[st].as_ptr().add(half));
            }
            for (i, &x0) in inp.iter().enumerate() {
                let mut x = vdupq_n_f64(x0);
                for st in 0..ORDER {
                    let bx = vmulq_f64(vb0, x);
                    let y = vaddq_f64(bx, ls1[st]);
                    ls1[st] = vfmsq_f64(ls2[st], va1, y);
                    ls2[st] = vnegq_f64(vfmaq_f64(bx, va2, y));
                    x = y;
                }
                vst1q_f64(out[i].as_mut_ptr().add(half), x);
            }
            for st in 0..ORDER {
                vst1q_f64(s1[st].as_mut_ptr().add(half), ls1[st]);
                vst1q_f64(s2[st].as_mut_ptr().add(half), ls2[st]);
            }
        }
    }
}

#[cfg(target_arch = "aarch64")]
unsafe fn process_group_fast_neon<const ORDER: usize>(
    g: &mut BandGroup,
    k: usize,
    m_buf: &[f64],
    xl_buf: &[f64],
    xr_buf: &[f64],
    yl_acc: &mut [[f64; 4]],
    yr_acc: &mut [[f64; 4]],
) {
    use std::arch::aarch64::*;
    unsafe {
        let zero = vdupq_n_f64(0.0);
        let one = vdupq_n_f64(1.0);
        let mut gl_buf = [[0.0f64; 4]; CHUNK];
        let mut gr_buf = [[0.0f64; 4]; CHUNK];

        for half in [0usize, 2usize] {
            let f = &mut g.modulator[0];
            let mb0 = vld1q_f64(f.b0.as_ptr().add(half));
            let ma1 = vld1q_f64(f.a1.as_ptr().add(half));
            let ma2 = vld1q_f64(f.a2.as_ptr().add(half));
            let mut ms1 = [zero; ORDER];
            let mut ms2 = [zero; ORDER];
            for st in 0..ORDER {
                ms1[st] = vld1q_f64(f.s1[st].as_ptr().add(half));
                ms2[st] = vld1q_f64(f.s2[st].as_ptr().add(half));
            }
            let mut det = vld1q_f64(f.det.as_ptr().add(half));
            let mut held = vld1q_f64(f.held.as_ptr().add(half));
            let mut env = vld1q_f64(f.env.as_ptr().add(half));
            let hold_v = vld1q_f64(g.hold.as_ptr().add(half));
            let atk = vld1q_f64(g.attack.as_ptr().add(half));
            let rel = vld1q_f64(g.release.as_ptr().add(half));
            let gate = vld1q_f64(g.gate.as_ptr().add(half));
            let gain_l = vld1q_f64(g.gain_l.as_ptr().add(half));
            let gain_r = vld1q_f64(g.gain_r.as_ptr().add(half));
            let offset = vld1q_f64(g.offset.as_ptr().add(half));

            for i in 0..k {
                let mut x = vdupq_n_f64(*m_buf.get_unchecked(i));
                for st in 0..ORDER {
                    let bx = vmulq_f64(mb0, x);
                    let y = vaddq_f64(bx, ms1[st]);
                    ms1[st] = vfmsq_f64(ms2[st], ma1, y);
                    ms2[st] = vnegq_f64(vfmaq_f64(bx, ma2, y));
                    x = y;
                }
                let peak = vabsq_f64(x);
                let ge = vcgeq_f64(peak, det);
                let gt_zero = vcgtq_f64(held, zero);
                let det_else = vbslq_f64(gt_zero, det, peak);
                det = vbslq_f64(ge, peak, det_else);
                let held_dec = vbslq_f64(gt_zero, vsubq_f64(held, one), zero);
                held = vbslq_f64(ge, hold_v, held_dec);

                let rising = vcgtq_f64(det, env);
                let speed = vbslq_f64(rising, atk, rel);
                env = vfmaq_f64(env, vsubq_f64(det, env), speed);

                let amp = vmaxq_f64(vsubq_f64(env, gate), zero);
                let gl = vmaxq_f64(vfmaq_f64(offset, amp, gain_l), zero);
                let gr = vmaxq_f64(vfmaq_f64(offset, amp, gain_r), zero);
                vst1q_f64(gl_buf.get_unchecked_mut(i).as_mut_ptr().add(half), gl);
                vst1q_f64(gr_buf.get_unchecked_mut(i).as_mut_ptr().add(half), gr);
            }

            for st in 0..ORDER {
                vst1q_f64(f.s1[st].as_mut_ptr().add(half), ms1[st]);
                vst1q_f64(f.s2[st].as_mut_ptr().add(half), ms2[st]);
            }
            vst1q_f64(f.det.as_mut_ptr().add(half), det);
            vst1q_f64(f.held.as_mut_ptr().add(half), held);
            vst1q_f64(f.env.as_mut_ptr().add(half), env);

            let cb0 = vld1q_f64(g.b0.as_ptr().add(half));
            let ca1 = vld1q_f64(g.a1.as_ptr().add(half));
            let ca2 = vld1q_f64(g.a2.as_ptr().add(half));
            for (ch, (src, gbuf, acc)) in [
                (0usize, (xl_buf, &gl_buf[..k], &mut *yl_acc)),
                (1usize, (xr_buf, &gr_buf[..k], &mut *yr_acc)),
            ] {
                let mut cs1 = [zero; ORDER];
                let mut cs2 = [zero; ORDER];
                for st in 0..ORDER {
                    cs1[st] = vld1q_f64(g.car_s1[ch][st].as_ptr().add(half));
                    cs2[st] = vld1q_f64(g.car_s2[ch][st].as_ptr().add(half));
                }
                for i in 0..k {
                    let mut x = vdupq_n_f64(*src.get_unchecked(i));
                    for st in 0..ORDER {
                        let bx = vmulq_f64(cb0, x);
                        let y = vaddq_f64(bx, cs1[st]);
                        cs1[st] = vfmsq_f64(cs2[st], ca1, y);
                        cs2[st] = vnegq_f64(vfmaq_f64(bx, ca2, y));
                        x = y;
                    }
                    let gv = vld1q_f64(gbuf.get_unchecked(i).as_ptr().add(half));
                    let prev = vld1q_f64(acc.get_unchecked(i).as_ptr().add(half));
                    vst1q_f64(acc.get_unchecked_mut(i).as_mut_ptr().add(half), vfmaq_f64(prev, x, gv));
                }
                for st in 0..ORDER {
                    vst1q_f64(g.car_s1[ch][st].as_mut_ptr().add(half), cs1[st]);
                    vst1q_f64(g.car_s2[ch][st].as_mut_ptr().add(half), cs2[st]);
                }
            }
        }
    }
}

#[inline(always)]
fn run_bp_block(
    order: usize,
    b0: [f64; 4],
    a1: [f64; 4],
    a2: [f64; 4],
    s1: &mut [[f64; 4]; MAX_ORDER],
    s2: &mut [[f64; 4]; MAX_ORDER],
    inp: &[f64],
    out: &mut [[f64; 4]],
) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: AVX2 and FMA verified by runtime feature detection.
        unsafe {
            match order {
                1 => bp_block_avx2::<1>(b0, a1, a2, s1, s2, inp, out),
                2 => bp_block_avx2::<2>(b0, a1, a2, s1, s2, inp, out),
                3 => bp_block_avx2::<3>(b0, a1, a2, s1, s2, inp, out),
                _ => bp_block_avx2::<4>(b0, a1, a2, s1, s2, inp, out),
            }
        }
        return;
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is baseline on aarch64.
        unsafe {
            match order {
                1 => bp_block_neon::<1>(b0, a1, a2, s1, s2, inp, out),
                2 => bp_block_neon::<2>(b0, a1, a2, s1, s2, inp, out),
                3 => bp_block_neon::<3>(b0, a1, a2, s1, s2, inp, out),
                _ => bp_block_neon::<4>(b0, a1, a2, s1, s2, inp, out),
            }
        }
        return;
    }
    #[cfg(not(target_arch = "aarch64"))]
    match order {
        1 => bp_block_scalar::<1>(b0, a1, a2, s1, s2, inp, out),
        2 => bp_block_scalar::<2>(b0, a1, a2, s1, s2, inp, out),
        3 => bp_block_scalar::<3>(b0, a1, a2, s1, s2, inp, out),
        _ => bp_block_scalar::<4>(b0, a1, a2, s1, s2, inp, out),
    }
}

#[inline(always)]
fn run_group_fast(
    order: usize,
    g: &mut BandGroup,
    k: usize,
    m_buf: &[f64],
    xl_buf: &[f64],
    xr_buf: &[f64],
    yl_acc: &mut [[f64; 4]],
    yr_acc: &mut [[f64; 4]],
) {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: AVX2 and FMA verified by runtime feature detection; `k <= CHUNK`.
        unsafe {
            match order {
                1 => process_group_fast_avx2::<1>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                2 => process_group_fast_avx2::<2>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                3 => process_group_fast_avx2::<3>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                _ => process_group_fast_avx2::<4>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
            }
        }
        return;
    }
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: NEON is baseline on aarch64; `k <= CHUNK`.
        unsafe {
            match order {
                1 => process_group_fast_neon::<1>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                2 => process_group_fast_neon::<2>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                3 => process_group_fast_neon::<3>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
                _ => process_group_fast_neon::<4>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
            }
        }
        return;
    }
    #[cfg(not(target_arch = "aarch64"))]
    match order {
        1 => process_group_fast_scalar::<1>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
        2 => process_group_fast_scalar::<2>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
        3 => process_group_fast_scalar::<3>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
        _ => process_group_fast_scalar::<4>(g, k, m_buf, xl_buf, xr_buf, yl_acc, yr_acc),
    }
}

/// General 4-band group processor (supports unison > 1, RMS, non-linear curves, saturation).
#[allow(clippy::too_many_arguments)]
fn process_group_general(
    order: usize,
    unison: usize,
    unison_gains: &[[f64; 2]; MAX_UNISON],
    rms: bool,
    attack_curve: f64,
    release_curve: f64,
    mapping: Option<&BandMappings>,
    g: &mut BandGroup,
    k: usize,
    m_buf: &[f64],
    xl_buf: &[f64],
    xr_buf: &[f64],
    yl_acc: &mut [[f64; 4]],
    yr_acc: &mut [[f64; 4]],
) {
    let mut lv_l = [[0.0f64; 4]; CHUNK];
    let mut lv_r = [[0.0f64; 4]; CHUNK];
    let mut mod_y = [[0.0f64; 4]; CHUNK];

    for (v, f) in g.modulator[..unison].iter_mut().enumerate() {
        run_bp_block(order, f.b0, f.a1, f.a2, &mut f.s1, &mut f.s2, &m_buf[..k], &mut mod_y[..k]);
        let [ug_l, ug_r] = unison_gains[v];
        for i in 0..k {
            for l in 0..4 {
                let sample = mod_y[i][l];
                let level = if rms {
                    f.det[l] += (sample * sample - f.det[l]) * g.window[l];
                    f.det[l].max(0.0).sqrt()
                } else {
                    let peak = sample.abs();
                    if peak >= f.det[l] {
                        f.det[l] = peak;
                        f.held[l] = g.hold[l];
                    } else if f.held[l] > 0.0 {
                        f.held[l] -= 1.0;
                    } else {
                        f.det[l] = peak;
                    }
                    f.det[l]
                };
                let (speed, curve) = if level > f.env[l] {
                    (g.attack[l], attack_curve)
                } else {
                    (g.release[l], release_curve)
                };
                let shaped = if curve == 1.0 {
                    speed
                } else {
                    (speed * (0.125 + 0.875 * (level - f.env[l]).abs().min(1.0)).powf(curve - 1.0)).min(1.0)
                };
                f.env[l] += (level - f.env[l]) * shaped;
                let mut amp = (f.env[l] - g.gate[l]).max(0.0);
                if g.saturation[l] > 0.0
                    && let Some(map) = mapping
                {
                    let shaped_amp = map.get(MAP_SAT_SHAPE, amp);
                    amp += (shaped_amp - amp) * g.saturation[l];
                }
                lv_l[i][l] += amp * ug_l;
                lv_r[i][l] += amp * ug_r;
            }
        }
    }

    let mut car_y = [[0.0f64; 4]; CHUNK];
    run_bp_block(order, g.b0, g.a1, g.a2, &mut g.car_s1[0], &mut g.car_s2[0], &xl_buf[..k], &mut car_y[..k]);
    for i in 0..k {
        for l in 0..4 {
            yl_acc[i][l] += car_y[i][l] * (lv_l[i][l] * g.gain_l[l] + g.offset[l]).max(0.0);
        }
    }
    run_bp_block(order, g.b0, g.a1, g.a2, &mut g.car_s1[1], &mut g.car_s2[1], &xr_buf[..k], &mut car_y[..k]);
    for i in 0..k {
        for l in 0..4 {
            yr_acc[i][l] += car_y[i][l] * (lv_r[i][l] * g.gain_r[l] + g.offset[l]).max(0.0);
        }
    }
}

/// A gain that glides to its target over about 10 ms (no zipper noise on automation).
#[derive(Clone, Copy, Debug)]
struct Gain {
    v: f64,
    to: f64,
}

impl Gain {
    #[inline]
    fn next(&mut self, k: f64) -> f64 {
        self.v += (self.to - self.v) * k;
        self.v
    }
}

/// The vocoder.
pub struct Vocoder {
    rate: f64,
    p: Params,
    groups: Vec<BandGroup>,
    order: usize,
    hp: Coefs,
    lp: Coefs,
    nhp: Coefs,
    hp_s: [State; 2],
    lp_s: [State; 2],
    nhp_s: State,
    sibilant: Coefs,
    sibilant_s: State,
    contour: f64,
    contour_step: [f64; 2],
    kg: f64,
    unison: usize,
    unison_gains: [[f64; 2]; MAX_UNISON],
    gains: [Gain; 4],
    /// The noise generator (a 32-bit LCG).
    seed: u32,
    carrier: Option<Box<Carrier>>,
    has_positive_offset: bool,
    asleep: bool,
}

impl Vocoder {
    pub fn new(rate: u32, p: Params) -> Vocoder {
        let mut v = Vocoder {
            rate: f64::from(rate.max(1)),
            p,
            groups: Vec::new(),
            order: 1,
            hp: Coefs::default(),
            lp: Coefs::default(),
            nhp: Coefs::default(),
            hp_s: [State::default(); 2],
            lp_s: [State::default(); 2],
            nhp_s: State::default(),
            sibilant: Coefs::default(),
            sibilant_s: State::default(),
            contour: 0.0,
            contour_step: [1.0; 2],
            kg: 1.0,
            unison: 1,
            unison_gains: [[0.0; 2]; MAX_UNISON],
            gains: [Gain { v: 0.0, to: 0.0 }; 4],
            seed: 0x1234_5678,
            carrier: None,
            has_positive_offset: false,
            asleep: true,
        };
        v.configure();
        for g in &mut v.gains {
            g.v = g.to;
        }
        v
    }

    pub fn params(&self) -> &Params {
        &self.p
    }

    /// True when all filter/envelope states have drained to silence and no internal carrier, noise, or positive band offset is active.
    #[inline]
    pub fn is_quiet(&self) -> bool {
        self.asleep
            && self.carrier.is_none()
            && !self.has_positive_offset
            && self.gains[3].v == 0.0
            && self.gains[3].to == 0.0
            && self.gains.iter().all(|g| (g.v - g.to).abs() < 1e-12)
    }

    /// New settings: the filters change at once (their states are kept), the levels glide.
    pub fn set(&mut self, p: Params) {
        if p != self.p {
            self.p = p;
            self.configure();
            self.asleep = false;
        }
    }

    pub fn set_internal_carrier(&mut self, settings: Option<CarrierSettings>) {
        match settings {
            Some(settings) => {
                let c = self.carrier.get_or_insert_with(|| Box::new(Carrier::default()));
                if settings != c.settings || c.step[60] == 0.0 {
                    c.set(settings, self.rate);
                }
                self.asleep = false;
            }
            None => {
                self.carrier = None;
            }
        }
    }

    pub fn carrier_key(&mut self, note: u8, pressed: bool) {
        if let Some(c) = &mut self.carrier {
            c.key(note, pressed);
            self.asleep = false;
        }
    }

    pub fn set_sample_rate(&mut self, rate: u32) {
        let rate = f64::from(rate.max(1));
        if rate != self.rate {
            self.rate = rate;
            if let Some(c) = &mut self.carrier {
                c.set(c.settings, rate);
            }
            self.configure();
            self.reset();
        }
    }

    /// Forgets what the filters and envelopes hold.
    pub fn reset(&mut self) {
        if let Some(c) = &mut self.carrier {
            c.reset();
        }
        for g in &mut self.groups {
            g.reset_state();
        }
        self.hp_s = [State::default(); 2];
        self.lp_s = [State::default(); 2];
        self.nhp_s = State::default();
        self.sibilant_s = State::default();
        self.contour = 0.0;
        for g in &mut self.gains {
            g.v = g.to;
        }
        self.asleep = true;
    }

    fn configure(&mut self) {
        let p = self.p;
        let rate = self.rate;
        let oct = p.octaves();
        let centres = p.centres();
        let bands = centres.len();
        let centres: Vec<_> = centres.into_iter().enumerate().filter(|&(_, f)| f < rate * 0.45).collect();
        self.unison = p.unison.clamp(1, MAX_UNISON);
        let mut ratios = [1.0; MAX_UNISON];
        for (voice, ratio) in ratios[..self.unison].iter_mut().enumerate() {
            let offset = if self.unison == 1 { 0.0 } else { 2.0 * voice as f64 / (self.unison - 1) as f64 - 1.0 };
            *ratio = (-(p.pitch + offset * p.unison_shift) / 12.0).exp2();
            let pan = (p.unison_pan * offset).clamp(-1.0, 1.0);
            self.unison_gains[voice] = [(1.0 - pan.max(0.0)) / self.unison as f64, (1.0 + pan.min(0.0)) / self.unison as f64];
        }
        self.order = p.order.clamp(1, MAX_ORDER);
        self.hp = Coefs::pass(p.mod_hp_hz, rate, true);
        self.lp = Coefs::pass(p.car_lp_hz, rate, false);
        self.nhp = Coefs::pass(p.noise_hp_hz, rate, true);
        let step = |ms: f64| if ms <= 0.0 { 1.0 } else { 1.0 - (-1000.0 / (ms * rate)).exp() };
        self.sibilant = Coefs::pass(3500.0_f64.min(rate * 0.4), rate, true);
        self.contour_step = [step(2.0), step(35.0)];

        let n_groups = centres.len().div_ceil(4);
        self.groups.resize_with(n_groups, BandGroup::default);
        let mut any_pos_offset = false;

        for (gi, grp) in self.groups.iter_mut().enumerate() {
            grp.modulator.resize_with(self.unison, FollowerGroup::default);
            grp.has_pass = false;
            grp.has_sat = false;
            for lane in 0..4 {
                let idx = gi * 4 + lane;
                let Some(&(i, f)) = centres.get(idx) else {
                    grp.clear_lane(lane);
                    continue;
                };
                let x = i as f64 / (bands - 1) as f64;
                let map = |curve, neutral| p.mapping.as_ref().map_or(neutral, |m| m.get(curve, x));
                let time = |curve| (6.0 * (map(curve, 0.5) - 0.5)).exp2();
                let level = |curve| {
                    let t = map(curve, 0.5);
                    if t < 0.5 { 2.0 * t } else { (4.0 * (t - 0.5)).exp2() }
                };
                let pan = 2.0 * (map(MAP_PAN, 0.5) - 0.5);
                let gain = level(MAP_GAIN);
                grp.gain_l[lane] = gain * (1.0 - pan.max(0.0));
                grp.gain_r[lane] = gain * (1.0 + pan.min(0.0));
                let off = (map(MAP_OFFSET, 0.5) - 0.5) * 2.0;
                grp.offset[lane] = off;
                if off > 0.0 {
                    any_pos_offset = true;
                }
                grp.gate[lane] = map(MAP_NOISE, 0.0);
                let pass = map(MAP_PASS, 0.0) * 2.0;
                grp.pass[lane] = pass;
                if pass != 0.0 {
                    grp.has_pass = true;
                }
                let sat = map(MAP_SATURATION, 0.0);
                grp.saturation[lane] = sat;
                if sat > 0.0 {
                    grp.has_sat = true;
                }
                let hold_ms = p.hold_ms * time(MAP_HOLD);
                grp.attack[lane] = step(p.attack_ms * time(MAP_ATTACK));
                grp.release[lane] = step(p.release_ms * time(MAP_RELEASE));
                grp.window[lane] = step(hold_ms.max(0.5));
                grp.hold[lane] = (hold_ms.max(0.0) * rate / 1000.0).round();

                let band_oct = (oct * time(MAP_WIDTH)).clamp(0.01, 4.0);
                let c = Coefs::band(f, band_oct, rate);
                grp.b0[lane] = c.b0;
                grp.a1[lane] = c.a1;
                grp.a2[lane] = c.a2;

                let analysis_octaves = (band_oct * p.mod_width).clamp(0.01, 4.0);
                let shift = (2.0 * (0.5 - map(MAP_PITCH, 0.5))).exp2();
                for (m, &ratio) in grp.modulator[..self.unison].iter_mut().zip(&ratios) {
                    let hz = f * ratio * shift;
                    let mc = if hz < rate * 0.45 { Coefs::band(hz, analysis_octaves, rate) } else { Coefs::default() };
                    m.b0[lane] = mc.b0;
                    m.a1[lane] = mc.a1;
                    m.a2[lane] = mc.a2;
                }
            }
        }
        self.has_positive_offset = any_pos_offset;
        self.kg = step(10.0);
        // The bands' sum is louder with steeper filters' narrower skirts made up (each section narrows the band).
        let wet = p.wet * MAKEUP * (self.order as f64).sqrt();
        let to = [wet, p.mod_level, p.car_level, p.noise];
        for (g, t) in self.gains.iter_mut().zip(to) {
            g.to = t;
        }
    }

    #[inline]
    fn noise(&mut self) -> f64 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.seed as i32) / 2_147_483_648.0
    }

    /// Vocodes one block: `modulator` and `carrier` are (left, right) pairs of equal length; the result goes to `out`.
    pub fn process(&mut self, modulator: (&[f32], &[f32]), carrier: (&[f32], &[f32]), out: (&mut [f32], &mut [f32])) {
        const QUIET: f32 = 1e-7;
        let n = out.0.len().min(out.1.len()).min(modulator.0.len()).min(modulator.1.len()).min(carrier.0.len()).min(carrier.1.len());
        if n == 0 {
            return;
        }
        let mod_quiet = modulator.0[..n].iter().all(|v| v.abs() <= QUIET) && modulator.1[..n].iter().all(|v| v.abs() <= QUIET);
        let car_quiet = self.carrier.is_none()
            && carrier.0[..n].iter().all(|v| v.abs() <= QUIET)
            && carrier.1[..n].iter().all(|v| v.abs() <= QUIET);
        let gains_settled = self.gains.iter().all(|g| (g.v - g.to).abs() < 1e-12);
        let noise_off = self.gains[3].v == 0.0 && self.gains[3].to == 0.0;
        if self.asleep && mod_quiet && car_quiet && gains_settled && noise_off && !self.has_positive_offset {
            out.0[..n].fill(0.0);
            out.1[..n].fill(0.0);
            return;
        }
        self.asleep = false;

        let order = self.order;
        let unison = self.unison;
        let kg = self.kg;
        let contour = self.p.contour;
        let contour_active = contour.from != 0 && contour.to != 0;
        if !contour_active {
            self.contour = 0.0;
        }
        let fast_mode = unison == 1 && !self.p.rms && self.p.attack_curve == 1.0 && self.p.release_curve == 1.0;

        let mut m_buf = [0.0f64; CHUNK];
        let mut xl_buf = [0.0f64; CHUNK];
        let mut xr_buf = [0.0f64; CHUNK];
        let mut cl_buf = [0.0f64; CHUNK];
        let mut cr_buf = [0.0f64; CHUNK];
        let mut ptl_buf = [0.0f64; CHUNK];
        let mut ptr_buf = [0.0f64; CHUNK];
        let mut wet_buf = [0.0f64; CHUNK];
        let mut mod_buf = [0.0f64; CHUNK];
        let mut car_buf = [0.0f64; CHUNK];
        let mut yl_acc = [[0.0f64; 4]; CHUNK];
        let mut yr_acc = [[0.0f64; 4]; CHUNK];
        let mut dry_y = [[0.0f64; 4]; CHUNK];
        let mut out_peak = 0.0f32;

        let mut base = 0;
        while base < n {
            let k = (n - base).min(CHUNK);

            // Scalar pre-pass for this 64-frame tile.
            for i in 0..k {
                let idx = base + i;
                let (ml, mr) = (f64::from(modulator.0[idx]), f64::from(modulator.1[idx]));
                let (cl, cr) = if let Some(c) = &mut self.carrier {
                    let input = c.next();
                    (input, input)
                } else {
                    (f64::from(carrier.0[idx]), f64::from(carrier.1[idx]))
                };
                let wet = self.gains[0].next(kg);
                let mut mod_level = self.gains[1].next(kg);
                let car_level = self.gains[2].next(kg);
                let mut noise_level = self.gains[3].next(kg);
                let m = 0.5 * (ml + mr);
                if contour_active {
                    let carrier_lvl = if contour.from & 1 != 0 { cl.abs().max(cr.abs()) } else { 0.0 };
                    let consonant = if contour.from & 2 != 0 { 3.0 * self.sibilant_s.run(&self.sibilant, m).abs() } else { 0.0 };
                    let level = carrier_lvl.max(consonant).min(1.0);
                    self.contour += (level - self.contour) * self.contour_step[usize::from(level < self.contour)];
                    if contour.to & 1 != 0 {
                        mod_level *= self.contour;
                    }
                    if contour.to & 2 != 0 {
                        noise_level *= self.contour;
                    }
                }
                let nz = if noise_level > 0.0 {
                    let x = self.noise();
                    self.nhp_s.run(&self.nhp, x) * noise_level
                } else {
                    0.0
                };
                m_buf[i] = m;
                xl_buf[i] = cl + nz;
                xr_buf[i] = cr + nz;
                cl_buf[i] = cl;
                cr_buf[i] = cr;
                ptl_buf[i] = ml;
                ptr_buf[i] = mr;
                wet_buf[i] = wet;
                mod_buf[i] = mod_level;
                car_buf[i] = car_level;
            }
            for i in 0..k {
                yl_acc[i] = [0.0; 4];
                yr_acc[i] = [0.0; 4];
            }

            // 4-band SoA SIMD tile pass: each group's filter & envelope states stay in registers for all `k` frames.
            let mapping = self.p.mapping.as_ref();
            let unison_gains = &self.unison_gains;
            let rms = self.p.rms;
            let atk_curve = self.p.attack_curve;
            let rel_curve = self.p.release_curve;
            for g in &mut self.groups {
                if fast_mode && !g.has_sat {
                    run_group_fast(order, g, k, &m_buf[..k], &xl_buf[..k], &xr_buf[..k], &mut yl_acc[..k], &mut yr_acc[..k]);
                } else {
                    process_group_general(
                        order,
                        unison,
                        unison_gains,
                        rms,
                        atk_curve,
                        rel_curve,
                        mapping,
                        g,
                        k,
                        &m_buf[..k],
                        &xl_buf[..k],
                        &xr_buf[..k],
                        &mut yl_acc[..k],
                        &mut yr_acc[..k],
                    );
                }
                if g.has_pass {
                    for (ch, (src, dst)) in [
                        (0usize, (&modulator.0[base..base + k], &mut ptl_buf[..k])),
                        (1usize, (&modulator.1[base..base + k], &mut ptr_buf[..k])),
                    ] {
                        let mut inp64 = [0.0f64; CHUNK];
                        for i in 0..k {
                            inp64[i] = f64::from(src[i]);
                        }
                        let mut s1_tmp = [[0.0f64; 4]; MAX_ORDER];
                        let mut s2_tmp = [[0.0f64; 4]; MAX_ORDER];
                        s1_tmp[0] = g.dry_s1[ch];
                        s2_tmp[0] = g.dry_s2[ch];
                        run_bp_block(1, g.b0, g.a1, g.a2, &mut s1_tmp, &mut s2_tmp, &inp64[..k], &mut dry_y[..k]);
                        g.dry_s1[ch] = s1_tmp[0];
                        g.dry_s2[ch] = s2_tmp[0];
                        for i in 0..k {
                            dst[i] += dry_y[i][0] * g.pass[0]
                                + dry_y[i][1] * g.pass[1]
                                + dry_y[i][2] * g.pass[2]
                                + dry_y[i][3] * g.pass[3];
                        }
                    }
                }
            }

            // Scalar post-pass: reduce 4-lane accumulators, apply HP/LP pass-throughs, write output.
            for i in 0..k {
                let idx = base + i;
                let yl = (yl_acc[i][0] + yl_acc[i][1]) + (yl_acc[i][2] + yl_acc[i][3]);
                let yr = (yr_acc[i][0] + yr_acc[i][1]) + (yr_acc[i][2] + yr_acc[i][3]);
                let hl = self.hp_s[0].run(&self.hp, ptl_buf[i]);
                let hr = self.hp_s[1].run(&self.hp, ptr_buf[i]);
                let ll = self.lp_s[0].run(&self.lp, cl_buf[i]);
                let lr = self.lp_s[1].run(&self.lp, cr_buf[i]);
                let ol = (yl * wet_buf[i] + hl * mod_buf[i] + ll * car_buf[i]) as f32;
                let or = (yr * wet_buf[i] + hr * mod_buf[i] + lr * car_buf[i]) as f32;
                out.0[idx] = ol;
                out.1[idx] = or;
                out_peak = out_peak.max(ol.abs()).max(or.abs());
            }

            base += k;
        }

        let mut all_quiet = mod_quiet && car_quiet && gains_settled && noise_off && !self.has_positive_offset && out_peak < QUIET;
        for g in &mut self.groups {
            if !g.flush(order) {
                all_quiet = false;
            }
        }
        for s in self.hp_s.iter_mut().chain(self.lp_s.iter_mut()).chain(std::iter::once(&mut self.nhp_s)) {
            s.flush();
            if s.s1.abs() >= 1e-9 || s.s2.abs() >= 1e-9 {
                all_quiet = false;
            }
        }
        self.sibilant_s.flush();
        if self.sibilant_s.s1.abs() >= 1e-9 || self.sibilant_s.s2.abs() >= 1e-9 {
            all_quiet = false;
        }
        if self.contour < 1e-30 {
            self.contour = 0.0;
        } else if self.contour >= 1e-9 {
            all_quiet = false;
        }
        if all_quiet {
            for g in &mut self.groups {
                g.reset_state();
            }
            self.hp_s = [State::default(); 2];
            self.lp_s = [State::default(); 2];
            self.nhp_s = State::default();
            self.sibilant_s = State::default();
            self.contour = 0.0;
            self.asleep = true;
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The original's saved state (spec plugins/vocodex.md "Saved state")

/// The header int a state starts with (FL 2026 writes this one).
pub const HEADER: i32 = 0x0008_0003;
/// The mapping curves before the settings.
pub const CURVES: usize = 13;
/// The band distribution's curve (its first and last level give the lowest and the highest band).
pub const DISTRIBUTION: usize = 8;
const MAP_GAIN: usize = 0;
const MAP_PAN: usize = 1;
const MAP_OFFSET: usize = 2;
const MAP_NOISE: usize = 3;
const MAP_PASS: usize = 4;
const MAP_HOLD: usize = 5;
const MAP_ATTACK: usize = 6;
const MAP_RELEASE: usize = 7;
const MAP_WIDTH: usize = 9;
const MAP_PITCH: usize = 10;
const MAP_SATURATION: usize = 11;
const MAP_SAT_SHAPE: usize = 12;
/// The settings' ints after the curves.
pub const INTS: usize = 27;
/// The switch bytes after the ints.
pub const SWITCHES: usize = 21;

// The ints (spec plugins/vocodex.md "Settings").
pub const WET: usize = 0;
pub const SG: usize = 1;
pub const MOD: usize = 2;
pub const MOD_HP: usize = 3;
pub const CAR: usize = 4;
pub const CAR_LP: usize = 5;
pub const NOISE: usize = 6;
pub const NOISE_HP: usize = 7;
pub const HOLD: usize = 8;
pub const ATTACK: usize = 9;
pub const ATTACK_CURVE: usize = 10;
pub const RELEASE: usize = 11;
pub const RELEASE_CURVE: usize = 12;
pub const WIDTH: usize = 14;
pub const FLATNESS: usize = 15;
pub const MOUTH: usize = 16;
pub const PITCH: usize = 17;
pub const UNISON_SHIFT: usize = 18;
pub const UNISON_PAN: usize = 19;
pub const RMS: usize = 20;
pub const ORDER: usize = 21;
pub const UNISON_ORDER: usize = 22;
pub const BANDS: usize = 23;
pub const DRAFT: usize = 24;
pub const MOD_INPUT: usize = 25;
pub const CAR_INPUT: usize = 26;
/// The switch byte of the L/R interlaced input (the first after the ints).
pub const LR_BYTE: usize = 0;

/// A new instance's ints (FL 2026's; the inputs Lemon Studio's: the modulator from the slot's own audio, the carrier
/// from its first sidechain input).
pub const DEFAULTS: [i32; INTS] =
    [1000, 150, 12800, 55000, 0, 28000, 0, 55000, 1666, 1115, 0, 3500, 0, 0, 349, 100, 2000, 0, 250, 128, 0, 2, 0, 47, 0, 0, 1];
/// A new instance's switch bytes: L/R off, MIN TIMES on, contour to MOD and NOISE and from consonants on, THREADED on.
pub const DEFAULT_SWITCHES: [u8; SWITCHES] = [0, 1, 1, 1, 1, 1, 0, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0];
/// The default band distribution's levels (singles stored as doubles).
pub fn default_span() -> (f64, f64) {
    (f64::from_bits(0x3fc2_4bc3_6000_0000), f64::from_bits(0x3fef_bc77_e000_0000))
}

/// A new instance's saved state: the header, 13 two-point curves, the ints, the switches, an empty carrier name and
/// one latched note (60).
pub fn default_state() -> Vec<u8> {
    let mut b = HEADER.to_le_bytes().to_vec();
    for (y0, y1) in default_levels() {
        for v in [3i32, 3, 2] {
            b.extend(v.to_le_bytes());
        }
        for (dx, y, last) in [(0.0f64, y0, 0u8), (1.0, y1, 2)] {
            b.extend(dx.to_le_bytes());
            b.extend(f64::to_le_bytes(y));
            b.extend(0f32.to_le_bytes());
            b.extend([0, 0, 0, last]);
        }
        b.extend([0; 4]);
        b.extend([0xff; 16]);
    }
    b.extend(DEFAULTS.iter().flat_map(|v| v.to_le_bytes()));
    b.extend(DEFAULT_SWITCHES);
    b.push(0);
    b.extend(1i32.to_le_bytes());
    b.extend(60i32.to_le_bytes());
    b
}

fn default_levels() -> [(f64, f64); CURVES] {
    let (lo, hi) = default_span();
    [(0.5, 0.5), (0.5, 0.5), (0.5, 0.5), (0.0, 0.0), (0.0, 0.0), (0.5, 0.5), (0.5, 0.5), (0.5, 0.5), (lo, hi), (0.5, 0.5), (0.5, 0.5), (0.0, 0.0), (0.0, 1.0)]
}

/// The curves' points: for each, (start, count) of its points' bytes; `None` when they do not parse.
fn curves(b: &[u8]) -> Option<(usize, [(usize, usize); CURVES])> {
    let int = |o: usize| b.get(o..o + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()));
    let mut o = 4;
    let mut at = [(0, 0); CURVES];
    for c in &mut at {
        let (kind, format, count) = (int(o)?, int(o + 4)?, int(o + 8)?);
        if kind != 3 || !(2..=3).contains(&format) || !(0..=100_000).contains(&count) {
            return None;
        }
        *c = (o + 12, count as usize);
        o += 12 + 24 * count as usize + 20;
    }
    (o <= b.len()).then_some((o, at))
}

/// Where the settings' ints start in a saved state: after the header and the 13 curves (each: kind 3, format 2 or 3,
/// a point count, 24 bytes per point, 20 bytes after). `None` when the curves do not parse or the ints are missing.
pub fn settings_at(b: &[u8]) -> Option<usize> {
    let (o, _) = curves(b)?;
    (b.len() >= o + 4 * INTS).then_some(o)
}

/// Everything Lemon Studio plays from a saved state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub v: [i32; INTS],
    /// The L/R interlaced input switch.
    pub lr: bool,
    /// The band distribution's first and last level.
    pub span: (f64, f64),
    pub carrier: CarrierSettings,
    pub mapping: BandMappings,
    pub contour: Contour,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { v: DEFAULTS, lr: false, span: default_span(), carrier: CarrierSettings::default(), mapping: BandMappings::default(), contour: Contour::default() }
    }
}

impl Settings {
    pub fn from_state(b: &[u8]) -> Option<Settings> {
        let o = settings_at(b)?;
        let (_, at) = curves(b)?;
        let v = std::array::from_fn(|k| i32::from_le_bytes(b[o + 4 * k..o + 4 * k + 4].try_into().unwrap()));
        let lr = b.get(o + 4 * INTS + LR_BYTE).is_some_and(|x| x & 1 != 0);
        let carrier = b.get(o + 4 * INTS + SWITCHES..).and_then(CarrierSettings::from_state).unwrap_or_default();
        Some(Settings { v, lr, span: span_of(b, at[DISTRIBUTION]).unwrap_or(default_span()), carrier, mapping: BandMappings::of(b, &at), contour: Contour::default() })
    }

    /// The vocoder's settings in plain units.
    pub fn params(&self) -> Params {
        let v = &self.v;
        let (lo, hi) = self.span;
        Params {
            bands: v[BANDS].clamp(MIN_BANDS as i32, MAX_BANDS as i32) as usize,
            order: v[ORDER].clamp(1, MAX_ORDER as i32) as usize,
            low_hz: distribution_hz(lo.min(hi)),
            high_hz: distribution_hz(lo.max(hi)),
            width: 2.0 * width(v[WIDTH]),
            mod_width: mouth(v[MOUTH].clamp(0, 4000)),
            pitch: f64::from(v[PITCH].clamp(-2400, 2400)) / 100.0,
            unison: v[UNISON_ORDER].clamp(0, MAX_UNISON as i32) as usize,
            unison_shift: f64::from(v[UNISON_SHIFT].clamp(0, 2400)) / 100.0,
            unison_pan: (f64::from(v[UNISON_PAN]) / 128.0 - 1.0).clamp(-1.0, 1.0),
            attack_curve: curve_power(v[ATTACK_CURVE].clamp(-2000, 2000)),
            release_curve: curve_power(v[RELEASE_CURVE].clamp(-2000, 2000)),
            mapping: Some(self.mapping),
            attack_ms: time_ms(v[ATTACK], 1000.0),
            release_ms: time_ms(v[RELEASE], 2000.0),
            hold_ms: time_ms(v[HOLD], 250.0),
            rms: v[RMS] == 1,
            wet: wet(v[WET]),
            mod_level: f64::from(os_dsp::mixer::send_gain(v[MOD].max(0))),
            car_level: f64::from(os_dsp::mixer::send_gain(v[CAR].max(0))),
            noise: noise(v[NOISE]),
            mod_hp_hz: if v[MOD_HP] <= 0 { 0.0 } else { cutoff_hz(v[MOD_HP]) },
            car_lp_hz: if v[CAR_LP] >= 65536 { 0.0 } else { cutoff_hz(v[CAR_LP]) },
            noise_hp_hz: if v[NOISE_HP] <= 0 { 0.0 } else { cutoff_hz(v[NOISE_HP]) },
            contour: self.contour,
        }
    }

    pub fn internal_carrier(&self) -> Option<CarrierSettings> {
        (self.v[CAR_INPUT] < 0 && !self.lr).then_some(self.carrier)
    }

    pub fn routing(&self) -> Routing {
        Routing { modulator: self.v[MOD_INPUT].max(0), carrier: self.v[CAR_INPUT].max(-1), lr: self.lr }
    }
}

/// The first and last level of the curve whose points start at `at.0`.
fn span_of(b: &[u8], (o, n): (usize, usize)) -> Option<(f64, f64)> {
    let y = |k: usize| b.get(o + 24 * k + 8..o + 24 * k + 16).map(|s| f64::from_le_bytes(s.try_into().unwrap()));
    let (lo, hi) = (y(0)?, y(n.checked_sub(1)?)?);
    (lo.is_finite() && hi.is_finite()).then_some((lo.clamp(0.0, 1.0), hi.clamp(0.0, 1.0)))
}

/// The wet level's gain: `(7^(v / 1000) - 1) / 6` (0 at 0, 1 at 1000, 8 at 2000).
pub fn wet(v: i32) -> f64 {
    ((f64::from(v.max(0)) / 1000.0 * 7f64.ln()).exp() - 1.0) / 6.0
}

/// The added noise's level: `v / 12800`.
pub fn noise(v: i32) -> f64 {
    f64::from(v.max(0)) / 12800.0
}

/// The pass-through and noise filters' frequency: `40 * 375^(v / 65536)` Hz (40 Hz .. 15 kHz).
pub fn cutoff_hz(v: i32) -> f64 {
    40.0 * (f64::from(v) / 65536.0 * 375f64.ln()).exp()
}

/// An envelope time in ms of a knob reaching `top` ms: `top * (500^(v / 10000) - 1) / 499`.
pub fn time_ms(v: i32, top: f64) -> f64 {
    top * ((f64::from(v.max(0)) / 10000.0 * 500f64.ln()).exp() - 1.0) / 499.0
}

/// The attack and release curves: `4^(v / 2000)` (1 .. 4).
pub fn curve_power(v: i32) -> f64 {
    (f64::from(v) / 2000.0 * 4f64.ln()).exp()
}

/// The band width as a share: `5^(v / 1000) - 1` (0.75 at 349, 4 at 1000).
pub fn width(v: i32) -> f64 {
    (f64::from(v.max(0)) / 1000.0 * 5f64.ln()).exp() - 1.0
}

/// The modulator band width multiplier: `4^((v - 2000) / 2000)` (x0.25 .. x4).
pub fn mouth(v: i32) -> f64 {
    (f64::from(v - 2000) / 2000.0 * 4f64.ln()).exp()
}

/// A level of the band distribution curve as a frequency: measured on the original's editor, a 24th of an octave per
/// pixel: `20950 * 2^(9.275 * (u - 1))` Hz (85 Hz at the default's lowest level, 19.9 kHz at its highest). Below about
/// 80 Hz the original's scale bends down to 0 Hz at the bottom; Lemon Studio keeps the exponential, from 20 Hz.
pub fn distribution_hz(u: f64) -> f64 {
    (20950.0 * (9.275 * (u - 1.0)).exp2()).max(20.0)
}

/// Where the modulator and the carrier come from: each the number of the track's input counted from 1, 0 for the
/// slot's own audio, -1 for none (the carrier only); or the L/R interlaced input (the modulator on the left channel of
/// the slot's own audio, the carrier on the right).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Routing {
    pub modulator: i32,
    pub carrier: i32,
    pub lr: bool,
}

impl Routing {
    /// Reads the native selectors without preparing the band's DSP mappings.
    pub fn from_state(state: &[u8]) -> Option<Self> {
        let at = settings_at(state)?;
        let read = |index| i32::from_le_bytes(state[at + index * 4..at + index * 4 + 4].try_into().unwrap());
        Some(Self {
            modulator: read(MOD_INPUT).max(0),
            carrier: read(CAR_INPUT).max(-1),
            lr: state.get(at + INTS * 4 + LR_BYTE).is_some_and(|v| v & 1 != 0),
        })
    }

    /// The mixer inputs for the main and auxiliary buses. Two external sources put the modulator on main and carrier
    /// on aux. A single external source uses aux so the main bus still hears the slot's own audio.
    pub fn input_ports(&self) -> (usize, usize) {
        if self.lr {
            (0, 0)
        } else if self.carrier > 0 {
            (self.modulator.max(0) as usize, self.carrier as usize)
        } else {
            (0, self.modulator.max(0) as usize)
        }
    }

    /// The auxiliary input number, or zero if the effect uses only main.
    pub fn key_input(&self) -> usize {
        self.input_ports().1
    }

    /// Picks the modulator and carrier from the main and auxiliary buses. In a slot the host prepares them from
    /// `input_ports`; in a standalone instance the host assigns the sources to its buses.
    pub fn pick<'a>(&self, own: (&'a [f32], &'a [f32]), side: (&'a [f32], &'a [f32]), silent: &'a [f32]) -> ((&'a [f32], &'a [f32]), (&'a [f32], &'a [f32])) {
        if self.lr {
            return ((own.0, own.0), (own.1, own.1));
        }
        let none = (silent, silent);
        let car = match self.carrier {
            0 => own,
            c if c > 0 => side,
            _ => none,
        };
        let m = match self.modulator {
            m if m > 0 && self.carrier <= 0 => side,
            _ => own,
        };
        (m, car)
    }
}

#[derive(Default)]
struct VocoderFxScratch {
    own: [Vec<f32>; 2],
    side: [Vec<f32>; 2],
    out: [Vec<f32>; 2],
    silent: Vec<f32>,
}

thread_local! {
    static VOCODER_FX_SCRATCH: std::cell::RefCell<VocoderFxScratch> = std::cell::RefCell::new(VocoderFxScratch::default());
}

/// A slot effect playing a project's Vocodex with the inputs selected in its stored state.
pub struct VocoderFx {
    v: Vocoder,
    routing: Routing,
}

impl VocoderFx {
    pub fn new(rate: u32, s: &Settings) -> VocoderFx {
        let mut v = Vocoder::new(rate, s.params());
        v.set_internal_carrier(s.internal_carrier());
        VocoderFx { v, routing: s.routing() }
    }

    pub fn from_state(state: &[u8], rate: u32) -> Option<VocoderFx> {
        Some(VocoderFx::new(rate, &Settings::from_state(state)?))
    }

    fn run(&mut self, buf: &mut [f32], key: Option<&[f32]>) {
        let n = buf.len() / 2;
        VOCODER_FX_SCRATCH.with(|cell| {
            let sc = &mut *cell.borrow_mut();
            for v in sc.own.iter_mut().chain(sc.side.iter_mut()).chain(sc.out.iter_mut()).chain(std::iter::once(&mut sc.silent)) {
                if v.len() < n {
                    v.resize(n, 0.0);
                }
            }
            sc.silent[..n].fill(0.0);
            for i in 0..n {
                sc.own[0][i] = buf[2 * i];
                sc.own[1][i] = buf[2 * i + 1];
            }
            if let Some(k) = key {
                for i in 0..n {
                    sc.side[0][i] = k.get(2 * i).copied().unwrap_or(0.0);
                    sc.side[1][i] = k.get(2 * i + 1).copied().unwrap_or(0.0);
                }
            } else {
                sc.side[0][..n].fill(0.0);
                sc.side[1][..n].fill(0.0);
            }
            let (m, c) = self.routing.pick((&sc.own[0][..n], &sc.own[1][..n]), (&sc.side[0][..n], &sc.side[1][..n]), &sc.silent[..n]);
            let [ol, or] = &mut sc.out;
            self.v.process(m, c, (&mut ol[..n], &mut or[..n]));
            for i in 0..n {
                buf[2 * i] = sc.out[0][i];
                buf[2 * i + 1] = sc.out[1][i];
            }
        });
    }
}

impl Effect for VocoderFx {
    fn process(&mut self, buf: &mut [f32]) {
        self.run(buf, None);
    }

    fn reset(&mut self) {
        self.v.reset();
    }

    fn key_input(&self) -> usize {
        self.routing.key_input()
    }

    fn main_input(&self) -> usize {
        self.routing.input_ports().0
    }

    fn process_keyed(&mut self, buf: &mut [f32], key: &[f32]) {
        self.run(buf, Some(key));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    fn white(n: usize, seed: u32) -> Vec<f32> {
        let mut s = seed;
        (0..n)
            .map(|_| {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (f64::from(s as i32) / 2_147_483_648.0 * 0.5) as f32
            })
            .collect()
    }

    fn sine(n: usize, hz: f64, amp: f64) -> Vec<f32> {
        (0..n).map(|i| (amp * (TAU * hz * i as f64 / 44100.0).sin()) as f32).collect()
    }

    fn run(v: &mut Vocoder, m: &[f32], c: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        for (mb, cb) in m.chunks(512).zip(c.chunks(512)) {
            let (mut l, mut r) = (vec![0.0; mb.len()], vec![0.0; mb.len()]);
            v.process((mb, mb), (cb, cb), (&mut l, &mut r));
            out.extend(l);
        }
        out
    }

    /// The power of `x` at `hz` (a Goertzel-like projection over the whole signal).
    fn power_at(x: &[f32], hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, &s) in x.iter().enumerate() {
            let w = TAU * hz * i as f64 / 44100.0;
            re += f64::from(s) * w.cos();
            im += f64::from(s) * w.sin();
        }
        (re * re + im * im) / (x.len() as f64).powi(2)
    }

    /// The energy of `x` in a band around `hz` (a band-pass of a third of an octave).
    fn band_energy(x: &[f32], hz: f64) -> f64 {
        let c = Coefs::band(hz, 1.0 / 3.0, 44100.0);
        let (mut a, mut b) = (State::default(), State::default());
        x.iter().map(|&s| b.run(&c, a.run(&c, f64::from(s)))).map(|y| y * y).sum::<f64>() / x.len() as f64
    }

    #[test]
    fn silence_in_gives_silence_out() {
        for rms in [false, true] {
            let p = Params { noise: 0.5, mod_level: 1.0, car_level: 1.0, rms, ..Params::default() };
            let mut v = Vocoder::new(44100, p);
            let z = vec![0.0f32; 8192];
            assert!(run(&mut v, &z, &z).iter().all(|&s| s == 0.0));
            // A carrier with a silent modulator: nothing either (the pass-throughs off).
            let mut v = Vocoder::new(44100, Params { rms, ..Params::default() });
            assert!(run(&mut v, &z, &white(8192, 3)).iter().all(|&s| s == 0.0));
        }
    }

    #[test]
    fn a_modulator_in_one_band_passes_mostly_that_band_of_the_carrier() {
        let p = Params { bands: 16, ..Params::default() };
        let centres = p.centres();
        let n = 44100;
        let carrier = white(n, 7);
        for &k in &[3usize, 8, 12] {
            let f = centres[k];
            let mut v = Vocoder::new(44100, p);
            let out = run(&mut v, &sine(n, f, 0.25), &carrier);
            let tail = &out[n / 4..];
            let at = band_energy(tail, f);
            // Two bands or more away, an octave and more off.
            for &j in &[k - 3, k + 3] {
                let off = band_energy(tail, centres[j]);
                assert!(at > 30.0 * off, "band {k} ({f:.0} Hz): {at:e} against band {j}: {off:e}");
            }
            // The output is loud enough to hear: within 20 dB of the carrier's level in that band.
            assert!(at > band_energy(&carrier, f) * 0.01, "band {k}: {at:e}");
        }
        // A sine between bands is the same story; a sine carrier under a noise modulator comes out as that sine.
        let mut v = Vocoder::new(44100, p);
        let out = run(&mut v, &white(n, 11), &sine(n, 1000.0, 0.5));
        assert!(power_at(&out[n / 2..], 1000.0) > 100.0 * power_at(&out[n / 2..], 1500.0));
    }

    #[test]
    fn modulator_pitch_shifts_the_spectral_envelope_without_retuning_the_carrier() {
        let n = 16000;
        let m = sine(n, 500.0, 0.6);
        let c = white(n, 71);
        let p = Params { bands: 40, ..Params::default() };
        let base = run(&mut Vocoder::new(44100, p), &m, &c);
        let up = run(&mut Vocoder::new(44100, Params { pitch: 12.0, ..p }), &m, &c);
        assert!(band_energy(&base[4096..], 500.0) > 20.0 * band_energy(&base[4096..], 1000.0));
        assert!(band_energy(&up[4096..], 1000.0) > 20.0 * band_energy(&up[4096..], 500.0));
    }

    #[test]
    fn modulation_unison_detunes_and_pans_its_analysis_voices() {
        let n = 12000;
        let m = sine(n, 600.0, 0.5);
        let c = white(n, 7);
        let p = Params { bands: 60, unison: 2, unison_shift: 6.0, unison_pan: 1.0, ..Params::default() };
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        Vocoder::new(44100, p).process((&m, &m), (&c, &c), (&mut l, &mut r));
        let low = 600.0 / std::f64::consts::SQRT_2;
        let high = 600.0 * std::f64::consts::SQRT_2;
        assert!(band_energy(&l[4000..], low) > 10.0 * band_energy(&l[4000..], high));
        assert!(band_energy(&r[4000..], high) > 10.0 * band_energy(&r[4000..], low));
    }

    #[test]
    fn the_pass_throughs_filter_and_the_wet_level_scales() {
        let n = 22050;
        let m = sine(n, 200.0, 0.5);
        let c = sine(n, 8000.0, 0.5);
        // Wet off, the modulator through its high-pass (5 kHz: 200 Hz all but gone), the carrier through its low-pass.
        let p = Params { wet: 0.0, mod_level: 1.0, car_level: 1.0, ..Params::default() };
        let mut v = Vocoder::new(44100, p);
        let out = run(&mut v, &m, &c);
        let peak = out[n / 2..].iter().fold(0f32, |a, &s| a.max(s.abs()));
        assert!(peak < 0.05, "both filtered away: {peak}");
        let p = Params { wet: 0.0, mod_level: 1.0, mod_hp_hz: 20.0, ..Params::default() };
        let mut v = Vocoder::new(44100, p);
        let out = run(&mut v, &m, &c);
        let peak = out[n / 2..].iter().fold(0f32, |a, &s| a.max(s.abs()));
        assert!((peak - 0.5).abs() < 0.03, "the modulator passes: {peak}");
        // Half the wet level: half the output (once the glide is done).
        let full = run(&mut Vocoder::new(44100, Params::default()), &white(n, 1), &white(n, 2));
        let half = run(&mut Vocoder::new(44100, Params { wet: 0.5, ..Params::default() }), &white(n, 1), &white(n, 2));
        let e = |x: &[f32]| x[n / 2..].iter().map(|&s| f64::from(s).powi(2)).sum::<f64>();
        assert!((e(&half) / e(&full) - 0.25).abs() < 1e-3);
        let _ = PI;
    }

    /// A new instance's state is FL 2026's 1182 bytes; the measured laws give the original's texts at their marks
    /// (spec plugins/vocodex.md "Settings").
    #[test]
    fn the_state_reads_and_the_laws_match_the_measured_texts() {
        let b = default_state();
        assert_eq!(b.len(), 1182);
        assert_eq!(settings_at(&b), Some(1044));
        assert_eq!(Settings::from_state(&b), Some(Settings::default()));
        let close = |a: f64, b: f64, tol: f64| (a - b).abs() <= tol;
        assert!(close(wet(1000), 1.0, 1e-12) && close(wet(2000), 8.0, 1e-9) && close(wet(320), 0.14, 0.005));
        assert!(close(cutoff_hz(55000), 5785.0, 1.0) && close(cutoff_hz(28000), 503.0, 0.5) && close(cutoff_hz(10240), 101.0, 0.5));
        assert!(close(cutoff_hz(65536), 15000.0, 1.0) && close(cutoff_hz(0), 40.0, 1e-9));
        assert!(close(time_ms(1666, 250.0), 0.91, 0.005) && close(time_ms(1115, 1000.0), 2.0, 0.005));
        assert!(close(time_ms(3500, 2000.0), 31.24, 0.05) && close(time_ms(10000, 2000.0), 2000.0, 1e-9));
        assert!(close(width(349), 0.75, 0.005) && close(width(165), 0.30, 0.005) && close(width(1000), 4.0, 1e-9));
        assert!(close(curve_power(400), 1.32, 0.005) && close(mouth(640), 0.39, 0.005));
        assert!(close(distribution_hz(default_span().0), 85.0, 1.0) && close(distribution_hz(default_span().1), 19900.0, 150.0));
        let p = Settings::default().params();
        assert_eq!((p.bands, p.order, p.rms), (47, 2, false));
        assert!(p.car_level == 0.0 && (p.mod_level - 1.0).abs() < 1e-6);
        // A state whose first curve has eight points: the settings are found after it; the L/R byte reads.
        let mut s = b[..4].to_vec();
        s.extend([3i32, 3, 8].iter().flat_map(|v| v.to_le_bytes()));
        for k in 0..8 {
            s.extend(f64::to_le_bytes(if k == 0 { 0.0 } else { 0.125 }));
            s.extend(0.5f64.to_le_bytes());
            s.extend([0; 8]);
        }
        s.extend([0; 4]);
        s.extend([0xff; 16]);
        s.extend(&b[84..]);
        let mut v = DEFAULTS;
        (v[BANDS], v[MOD_INPUT], v[CAR_INPUT]) = (12, 1, 0);
        let o = settings_at(&s).unwrap();
        assert_eq!(o, 1044 + 6 * 24);
        s[o..o + 4 * INTS].copy_from_slice(&v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<_>>());
        s[o + 4 * INTS] = 1;
        let r = Settings::from_state(&s).unwrap();
        assert_eq!((r.v[BANDS], r.lr), (12, true));
        assert_eq!(r.routing(), Routing { modulator: 1, carrier: 0, lr: true });
        assert!(Settings::from_state(&s[..o + 50]).is_none());
        assert!(Settings::from_state(&s[..500]).is_none());
    }

    /// The slot effect takes the modulator from the sidechain when its selector names an input and the carrier is the
    /// slot's own audio (the original's production set-up), and the other way round.
    #[test]
    fn the_slot_effect_routes_its_inputs() {
        let n = 8192;
        let voice = sine(n, 1000.0, 0.3);
        let pad = white(n, 9);
        let stereo = |x: &[f32]| x.iter().flat_map(|&s| [s, s]).collect::<Vec<f32>>();
        let play = |s: &Settings, own: &[f32], side: Option<&[f32]>| {
            let mut fx = VocoderFx::new(44100, s);
            let (own, side) = (stereo(own), side.map(stereo));
            let mut out = Vec::new();
            for (k, b) in own.chunks(1024).enumerate() {
                let mut b = b.to_vec();
                let len = b.len();
                match &side {
                    Some(sd) => fx.process_keyed(&mut b, &sd[k * 1024..k * 1024 + len]),
                    None => fx.process(&mut b),
                }
                out.extend(b.iter().step_by(2).copied());
            }
            out
        };
        let mut s = Settings::default();
        s.v[MOD] = 0;
        (s.v[MOD_INPUT], s.v[CAR_INPUT]) = (1, 0);
        assert_eq!(VocoderFx::new(44100, &s).key_input(), 1);
        let out = play(&s, &pad, Some(&voice));
        assert!(band_energy(&out[n / 2..], 1000.0) > 1e-5, "the voice opens the pad's 1 kHz bands");
        // Carrier from the sidechain, modulator the own audio (Lemon Studio's default).
        let d = Settings { v: { let mut v = s.v; (v[MOD_INPUT], v[CAR_INPUT]) = (0, 1); v }, ..s };
        assert_eq!(VocoderFx::new(44100, &d).key_input(), 1);
        let out2 = play(&d, &voice, Some(&pad));
        assert!((band_energy(&out2[n / 2..], 1000.0) / band_energy(&out[n / 2..], 1000.0) - 1.0).abs() < 1e-6);
        // No sidechain: the carrier is silent.
        assert!(play(&d, &voice, None).iter().all(|&x| x == 0.0));
        // L/R interlaced: modulator left, carrier right of the own audio.
        let lr = Settings { lr: true, ..d };
        assert_eq!(VocoderFx::new(44100, &lr).key_input(), 0);
    }

    #[test]
    fn saved_band_maps_affect_the_filter_bank_and_stereo_gain() {
        let mut raw = default_state();
        let (_, points) = curves(&raw).unwrap();
        let write = |raw: &mut [u8], curve: usize, point: usize, level: f64| {
            let at = points[curve].0 + 24 * point + 8;
            raw[at..at + 8].copy_from_slice(&level.to_le_bytes());
        };
        write(&mut raw, MAP_PAN, 0, 0.0);
        write(&mut raw, MAP_PAN, 1, 0.0);
        write(&mut raw, DISTRIBUTION, 0, 0.2);
        write(&mut raw, DISTRIBUTION, 1, 0.8);

        let mut settings = Settings::from_state(&raw).unwrap();
        settings.v[MOD] = 0;
        let p = settings.params();
        let centres = p.centres();
        assert!((centres[0] - distribution_hz(0.2)).abs() < 0.05);
        assert!((centres[centres.len() - 1] - distribution_hz(0.8)).abs() < 0.05);

        let n = 15000;
        let m = sine(n, 1000.0, 0.5);
        let c = white(n, 11);
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        Vocoder::new(44100, p).process((&m, &m), (&c, &c), (&mut l, &mut r));
        assert!(band_energy(&l[4000..], 1000.0) > 1e-5);
        assert!(r.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn the_internal_carrier_uses_the_saved_chord_and_can_latch_new_notes() {
        let mut raw = default_state();
        let at = settings_at(&raw).unwrap();
        raw[at + CAR_INPUT * 4..at + CAR_INPUT * 4 + 4].copy_from_slice(&(-1i32).to_le_bytes());
        raw.truncate(at + 4 * INTS + SWITCHES);
        raw.extend([6, b'S', b'q', b'u', b'a', b'r', b'e']);
        raw.extend(2u32.to_le_bytes());
        raw.extend(60u32.to_le_bytes());
        raw.extend(72u32.to_le_bytes());
        let settings = Settings::from_state(&raw).unwrap();
        let mut dsp = Vocoder::new(44100, Params { car_level: 1.0, car_lp_hz: 0.0, ..Params::default() });
        dsp.set_internal_carrier(settings.internal_carrier());
        let silence = vec![0.0; 16000];
        let chord = run(&mut dsp, &silence, &silence);
        assert!(power_at(&chord, 523.25) > 0.001 && power_at(&chord, 1046.50) > 0.001);
        dsp.carrier_key(69, true);
        dsp.carrier_key(69, false);
        let latched = run(&mut dsp, &silence, &silence);
        assert!(power_at(&latched, 880.0) > 0.002 && power_at(&latched, 523.25) < 0.00001);
    }

    #[test]
    fn noise_reaches_the_bands_only() {
        let n = 22050;
        // Noise with a silent carrier: the modulator's bands play it.
        let p = Params { noise: 0.5, ..Params::default() };
        let out = run(&mut Vocoder::new(44100, p), &white(n, 5), &vec![0.0; n]);
        assert!(out[n / 2..].iter().any(|&s| s.abs() > 0.01));
    }

    #[test]
    fn contour_follows_the_selected_source_and_shapes_the_selected_path() {
        let n = 8192;
        let quiet = vec![0.0; n];
        let loud = vec![0.7; n];
        let bass = sine(n, 200.0, 0.5);
        let hiss = sine(n, 6500.0, 0.5);
        let level = |samples: &[f32]| samples[n / 2..].iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
        let dry = Params { wet: 0.0, mod_level: 1.0, mod_hp_hz: 0.0, ..Params::default() };
        let contour = |from, to, params| Vocoder::new(44100, Params { contour: Contour { from, to }, ..params });

        let dry_bass = level(&run(&mut contour(0, 1, dry), &bass, &quiet));
        assert!(dry_bass > 1.0);
        assert_eq!(level(&run(&mut contour(1, 1, dry), &bass, &quiet)), 0.0);
        assert!(level(&run(&mut contour(1, 1, dry), &bass, &loud)) > 0.4 * dry_bass);
        assert_eq!(level(&run(&mut contour(1, 2, dry), &bass, &quiet)), dry_bass);
        let bass_to_dry = level(&run(&mut contour(2, 1, dry), &bass, &quiet));
        let hiss_to_dry = level(&run(&mut contour(2, 1, dry), &hiss, &quiet));
        assert!(hiss_to_dry > 100.0 * bass_to_dry);

        let noisy = Params { noise: 1.0, ..Params::default() };
        let noise = white(n, 5);
        let shaped_noise = level(&run(&mut contour(2, 2, noisy), &noise, &quiet));
        assert!(shaped_noise > 1e-3);
        assert_eq!(level(&run(&mut contour(1, 3, noisy), &noise, &quiet)), 0.0);
    }
}
