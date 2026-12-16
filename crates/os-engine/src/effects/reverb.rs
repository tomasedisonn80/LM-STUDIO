// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's plate reverb (a recreation of FL's Fruity Reeverb 2 mixer effect), configured from its saved state.
//!
//! The two sides are summed to mono, filtered (high cut, low cut), diffused by four all-passes, delayed (pre-delay)
//! and fed into a tank of two halves that feed each other; seven taps per side make the reverb, one tap per side from a
//! line behind the first diffuser makes the early reflections.
//!
// spec: plugins/fruity-reeverb-2.md ("Behaviour: what both builds share", "The mixer effect"), plugins/lemon-reverb.md

use std::f64::consts::PI;

use super::Effect;

/// The knobs, in the saved state's order.
pub const PARAMS: usize = 15;
pub const LOW_CUT: usize = 0;
pub const HIGH_CUT: usize = 1;
pub const PREDELAY: usize = 2;
pub const ROOM: usize = 3;
pub const DIFFUSION: usize = 4;
pub const DECAY: usize = 5;
pub const DAMPING: usize = 6;
pub const BASS: usize = 7;
pub const CROSSOVER: usize = 8;
pub const SEPARATION: usize = 9;
pub const DRY: usize = 10;
pub const EARLY: usize = 11;
pub const WET: usize = 12;
pub const MOD_SPEED: usize = 13;
pub const MOD_DEPTH: usize = 14;

/// The knobs' ranges (stored values are used as they are, also outside them).
pub const RANGES: [(i32, i32); PARAMS] = [
    (19, 3000),
    (5, 221),
    (0, 384),
    (1, 100),
    (0, 100),
    (1, 200),
    (5, 221),
    (20, 300),
    (25, 2000),
    (-64, 64),
    (0, 160),
    (0, 160),
    (0, 160),
    (0, 2048),
    (0, 2048),
];

/// A fresh instance (FL's Default preset, with its wet level at 100 %).
pub const DEFAULTS: [i32; PARAMS] = [75, 40, 0, 50, 100, 15, 40, 100, 500, 0, 128, 128, 128, 684, 0];

/// The value that switches a filter off: low cut 19, high cut / high damping 221.
pub const LOW_CUT_OFF: i32 = 19;
pub const LOWPASS_OFF: i32 = 221;

/// Saved-state versions (the first int).
pub const VERSION: i32 = 10001;
pub const VERSION_NO_MOD: i32 = 10000;
/// The current saved state's size: the version, fifteen knobs, two switches.
pub const STATE_LEN: usize = 66;
pub const TEMPO_BYTE: usize = 64;
pub const MID_SIDE_BYTE: usize = 65;

/// Line lengths for the largest room at 20 kHz (lines 0..3 diffusers, 4..7 tank half A, 8..11 tank half B).
const LINES: [i32; 12] = [142, 107, 379, 277, 672, 4453, 1800, 3720, 908, 4217, 2656, 3163];
/// Reverb taps (line, offset at 20 kHz).
const TAPS_L: [(usize, i32); 7] = [(9, 266), (9, 2974), (10, 1913), (11, 2496), (5, 1690), (6, 187), (7, 1566)];
const TAPS_R: [(usize, i32); 7] = [(5, 3627), (5, 353), (6, 1728), (7, 3173), (9, 1811), (10, 335), (11, 621)];

/// Everything the saved state says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub knobs: [i32; PARAMS],
    /// The pre-delay counts 1/192 beat steps instead of 1/384 s.
    pub tempo_sync: bool,
    /// The side signal (left − right) feeds the reverb instead of the sum.
    pub mid_side: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { knobs: DEFAULTS, tempo_sync: false, mid_side: false }
    }
}

fn int_at(b: &[u8], at: usize) -> Option<i32> {
    b.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()))
}

impl Settings {
    /// A saved state: version 10001 (fifteen knobs and two switches), 10000 (thirteen knobs, no modulation) or a
    /// state without a version (FL's factory presets: thirteen knobs and one byte).
    pub fn from_state(b: &[u8]) -> Option<Settings> {
        let mut s = Settings { knobs: DEFAULTS, tempo_sync: false, mid_side: false };
        let first = int_at(b, 0)?;
        let (at, n, bytes) = match first {
            VERSION => (4, 15, 2),
            VERSION_NO_MOD => (4, 13, 2),
            _ => (0, 13, 1),
        };
        for k in 0..n {
            s.knobs[k] = int_at(b, at + 4 * k)?;
        }
        if n == 13 {
            // No modulation: the speed knob's default, no depth.
            s.knobs[MOD_SPEED] = 684;
            s.knobs[MOD_DEPTH] = 0;
        }
        let sw = at + 4 * n;
        // The presets' single byte is 0 in all of FL's; read as the tempo switch.
        s.tempo_sync = b.get(sw).is_some_and(|&x| x != 0);
        if bytes == 2 {
            s.mid_side = b.get(sw + 1).is_some_and(|&x| x != 0);
        }
        Some(s)
    }

    /// The current saved-state layout (66 bytes).
    pub fn to_state(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(STATE_LEN);
        b.extend_from_slice(&VERSION.to_le_bytes());
        for v in self.knobs {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b.push(u8::from(self.tempo_sync));
        b.push(u8::from(self.mid_side));
        b
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Coefficients

/// `single(1 / irate)`.
fn q_of(irate: i32) -> f32 {
    (1.0 / f64::from(irate)) as f32
}

/// The one-pole low-pass coefficient for `h` (in 100 Hz); 1 (no filtering) for 221.
pub fn lowpass(h: i32, irate: i32) -> f32 {
    if h == LOWPASS_OFF {
        return 1.0;
    }
    let q = f64::from(q_of(irate));
    let x = (2.0 - (f64::from(h) * 628.3185307179587 * q).cos()) as f32;
    let xx = (f64::from(x) * f64::from(x)) as f32;
    (1.0 - (f64::from(x) - (f64::from(xx) - 1.0).sqrt())) as f32
}

/// The low cut's all-pass coefficient; 0 (off) for 19.
pub fn low_cut(hz: i32, irate: i32) -> f32 {
    if hz == LOW_CUT_OFF {
        return 0.0;
    }
    let t = f64::from((f64::from(hz) * PI * f64::from(q_of(irate))).tan() as f32);
    ((t - 1.0) / (t + 1.0)) as f32
}

const LN001: f64 = -6.907755278982137; // ln(0.001)

/// A diffuser / tank all-pass coefficient for `n` samples of line at diffusion `d` (0 when `d` is 0).
fn diff_coef(n: i32, spread: f64, d: f32, q: f32) -> f32 {
    if d == 0.0 {
        return 0.0;
    }
    let a = (f64::from(n) * f64::from(q * 0.5)) as f32;
    (LN001 * f64::from(a) / (f64::from(d) * spread)).exp() as f32
}

/// `single(exp(0.25 * ln(exp(ln001 * loop / t))))`: the gain for a quarter of the tank's loop at decay time `t`.
fn quarter_gain(lp: f32, t: f32) -> f32 {
    (0.25 * (LN001 * f64::from(lp) / f64::from(t)).exp().ln()).exp() as f32
}

/// `slider(x)`: the level knobs' law.
pub fn slider(x: f32) -> f32 {
    if x == 1.0 {
        return 1.0;
    }
    let ln11 = 11f64.ln() as f32;
    (((f64::from(x * ln11)).exp() - 1.0) * f64::from(0.1f32)) as f32
}

/// A 2x2 output matrix `(LL, RR, RL, LR)` for level `v` and separation `sep` (−64..64).
pub fn matrix(v: f32, separation: i32, mid_side: bool) -> [f32; 4] {
    let sep = separation as f32 / 64.0;
    let mut m = if sep == 0.0 {
        [v, v, 0.0, 0.0]
    } else if v == 0.0 {
        [0.0; 4]
    } else {
        // The pan's cosine and sine stay double until the product is rounded (FL renders: a single cosine leaves
        // l one step below v and the separated cases 1 ulp off).
        let u = v * (1.0 / (PI / 4.0).cos()) as f32;
        let l = (f64::from(u) * (PI / 4.0).cos()) as f32;
        let r = (f64::from(u) * (PI / 4.0).sin()) as f32;
        let merge = if sep < 0.0 { sep } else { ((f64::from(sep) * 5f64.ln()).exp() - 1.0) as f32 * 0.25 }.min(1.0);
        [l * (1.0 - merge * 0.5), r * (1.0 - merge * 0.5), l * merge * 0.5, r * merge * 0.5]
    };
    if mid_side {
        m[1] = -m[1];
        m[3] = -m[3];
    }
    m
}

/// The pre-delay in samples (at least 1).
pub fn predelay_samples(steps: i32, tempo_sync: bool, irate: i32, bpm: f64) -> usize {
    let p = if tempo_sync {
        (f64::from(steps) * f64::from(irate) * 0.3125 / f64::from(bpm as f32)) as f32
    } else {
        (steps as i64 * i64::from(irate)) as f32 / 384.0
    };
    (p.round_ties_even() as i64).max(1) as usize
}

/// Line lengths and tap offsets for a room size.
#[derive(Clone, Debug, PartialEq)]
pub struct Geometry {
    pub lengths: [usize; 12],
    pub taps_l: [(usize, usize); 7],
    pub taps_r: [(usize, usize); 7],
    /// Early reflections: offsets (samples ago) and gains per side.
    pub early: (usize, usize, f32, f32),
}

impl Geometry {
    pub fn new(room: i32, irate: i32) -> Geometry {
        let scale = i64::from(room + 15) * i64::from(irate) / 115;
        let len = |t: i32| ((scale * i64::from(t) / 20000).max(1)) as usize;
        let off = |t: i32| (scale * i64::from(t) / 20000).max(0) as usize;
        let lengths = LINES.map(len);
        let taps_l = TAPS_L.map(|(l, o)| (l, off(o) % lengths[l]));
        let taps_r = TAPS_R.map(|(l, o)| (l, off(o) % lengths[l]));
        let e = (f64::from(irate) * f64::from(room + 3) * 3.3022917905026087e-7) as f32;
        let ol = ((1102.0 * e).round_ties_even() as i64).max(1) as usize;
        let or = ((837.0 * e).round_ties_even() as i64).max(1) as usize;
        let lo = ol.min(or) as f64;
        let gl = ((lo / ol as f64) * 0.5) as f32;
        let gr = ((lo / or as f64) * 0.36) as f32;
        Geometry { lengths, taps_l, taps_r, early: (ol, or, gl, gr) }
    }
}

/// The per-sample constants for a setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Coefs {
    pub high_cut: f32,
    pub low_cut: f32,
    pub damping: f32,
    pub diffuser: f32,
    pub t0: f32,
    pub t1: f32,
    pub decay: f32,
    pub c06: f32,
    pub c025: f32,
    pub c07: f32,
    pub c02: f32,
    pub c05: f32,
    pub shelf: f32,
    pub shelf_gain: f32,
    pub predelay: usize,
    pub step: f32,
    pub step_sin: f64,
    pub step_cos: f64,
    pub target: f32,
    pub slew: f32,
    pub dry: f32,
    pub early: [f32; 4],
    pub reverb: [f32; 4],
    pub mid_side: bool,
}

impl Coefs {
    pub fn new(s: &Settings, g: &Geometry, irate: i32, bpm: f64) -> Coefs {
        let k = &s.knobs;
        let q = q_of(irate);
        let rate = irate as f32;
        let len = |i: usize| g.lengths[i] as i32;

        let d = (f64::from(k[DIFFUSION]) * 0.01) as f32;
        let diffuser = diff_coef(len(0) + len(1), 0.07, d, q);
        let t0 = diff_coef(len(4) + len(8), 0.35, d, q);
        let t1 = diff_coef(len(6) + len(10), 0.51, d, q);

        let lp = (len(5) + len(7) + len(9) + len(11)) as f32;
        let t = (k[DECAY] as i64 * i64::from(irate)) as f32 * 0.1;
        let decay = quarter_gain(lp, t);
        let k_dec = 1.0 - decay;
        let tb = t * (k[BASS] as f32 * 0.01f32);
        let mut bass = quarter_gain(lp, tb) / decay;
        let shelf_gain = ((f64::from(bass) - 1.0) * 0.5) as f32;
        bass = bass.min(1.0);
        let tc = (f64::from(k[CROSSOVER]) * PI * f64::from(q)).tan() as f32;
        let shelf = (tc - bass) / (tc + bass);

        let sp = k[MOD_SPEED] as f32 / 2048.0;
        let step = (sp * sp * sp * 9.9 + 0.1) / rate;
        let (step_sin, step_cos) = (f64::from(step) * 2.0 * PI).sin_cos();
        let target = (k[MOD_DEPTH] as f32 / 2048.0) * 0.004_535_147_5 * rate;
        let slew = 1.0 - 0.01f64.powf(f64::from(1.0 / (rate * 0.1))) as f32;

        Coefs {
            high_cut: lowpass(k[HIGH_CUT], irate),
            low_cut: low_cut(k[LOW_CUT], irate),
            damping: lowpass(k[DAMPING], irate),
            diffuser,
            t0,
            t1,
            decay,
            c06: k_dec * 0.6 + decay,
            c025: k_dec * 0.25 + decay,
            c07: k_dec * 0.7 + decay,
            c02: k_dec * 0.2 + decay,
            c05: k_dec * 0.5 + decay,
            shelf,
            shelf_gain,
            predelay: predelay_samples(k[PREDELAY], s.tempo_sync, irate, bpm),
            step,
            step_sin,
            step_cos,
            target,
            slew,
            dry: slider(k[DRY] as f32 / 128.0),
            early: matrix(slider(k[EARLY] as f32 / 256.0), k[SEPARATION], s.mid_side),
            reverb: matrix(slider(k[WET] as f32 / 256.0), k[SEPARATION], s.mid_side),
            mid_side: s.mid_side,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Lines

/// A history: the input `k` samples ago (k ≥ 1 before this sample's write, k ≥ 0 after it).
#[derive(Clone, Debug, Default)]
struct History {
    buf: Vec<f32>,
    /// Where the next value goes.
    w: usize,
}

impl History {
    fn new(len: usize) -> History {
        History { buf: vec![0.0; len.max(2)], w: 0 }
    }
    /// Before this sample's write: the input `k` samples ago.
    #[inline]
    fn before(&self, k: usize) -> f32 {
        let n = self.buf.len();
        let k = if k < n { k } else { k % n };
        let idx = if self.w >= k { self.w - k } else { self.w + n - k };
        self.buf[idx]
    }
    #[inline]
    fn push(&mut self, v: f32) {
        self.buf[self.w] = v;
        self.w += 1;
        if self.w == self.buf.len() {
            self.w = 0;
        }
    }
    fn grow(&mut self, len: usize) {
        if len > self.buf.len() {
            // Keep what was written, in order (the newest last).
            let n = self.buf.len();
            let mut v: Vec<f32> = (0..n).map(|i| self.buf[(self.w + i) % n]).collect();
            v.splice(0..0, std::iter::repeat_n(0.0, len - n));
            self.buf = v;
            self.w = 0;
        }
    }
}

#[inline]
fn line_out(buf: &[f32], pos: usize) -> f32 {
    buf[pos]
}

#[inline]
fn line_push(buf: &mut [f32], pos: &mut usize, v: f32) {
    buf[*pos] = v;
    *pos += 1;
    if *pos == buf.len() {
        *pos = 0;
    }
}

#[inline]
fn line_delay(buf: &mut [f32], pos: &mut usize, x: f32) -> f32 {
    let y = line_out(buf, *pos);
    line_push(buf, pos, x);
    y
}

#[inline]
fn line_allpass(buf: &mut [f32], pos: &mut usize, x: f32, f: f32, b: f32) -> f32 {
    let y = line_out(buf, *pos) - f * x;
    line_push(buf, pos, b * y + x);
    y
}

#[inline]
fn line_tap(buf: &[f32], pos: usize, k: usize) -> f32 {
    let n = buf.len();
    let idx = if pos >= k { pos - k } else { pos + n - k };
    buf[idx]
}

#[inline]
fn hist_ago(buf: &[f32], w: usize, k: usize) -> f32 {
    let n = buf.len();
    let k = if k < n { k } else { k % n };
    let d = k + 1;
    let idx = if w >= d { w - d } else { w + n - d };
    buf[idx]
}

#[inline]
fn hist_before(buf: &[f32], w: usize, k: usize) -> f32 {
    let n = buf.len();
    let k = if k < n { k } else { k % n };
    let idx = if w >= k { w - k } else { w + n - k };
    buf[idx]
}

#[inline]
fn hist_push(buf: &mut [f32], w: &mut usize, v: f32) {
    buf[*w] = v;
    *w += 1;
    if *w == buf.len() {
        *w = 0;
    }
}

/// One half of the tank's filter states.
#[derive(Clone, Copy, Debug, Default)]
struct Half {
    x: f32,
    s: f32,
    d: f32,
}

/// Level ramps for knob moves while the reverb plays (Lemon Studio's own: FL ramps its levels, how is not described).
#[derive(Clone, Debug)]
struct Ramp {
    from: [f32; 9],
    left: u32,
}

const RAMP: u32 = 1024;

/// The reverb.
#[derive(Clone)]
pub struct Reverb {
    irate: i32,
    bpm: f64,
    settings: Settings,
    geom: Geometry,
    c: Coefs,
    room: Option<i32>,
    allocated: bool,
    asleep: bool,
    quiet_frames: usize,
    /// Single contiguous backing slab holding `lines[0..12]`, `early`, `mod_a`, `mod_b` (~116 KiB).
    /// Allocated lazily on first audio and freed via `munmap` on `sleep_drain()`.
    slab: Vec<f32>,
    line_len: [usize; 12],
    line_pos: [usize; 12],
    early_len: usize,
    early_w: usize,
    mod_len: usize,
    mod_a_w: usize,
    mod_b_w: usize,
    pre: History,
    half_a: Half,
    half_b: Half,
    lp: f32,
    lc_x: f32,
    lc_a: f32,
    ph: f32,
    depth: f32,
    ramp: Option<Ramp>,
    /// Peak of the reverb output since the editor last asked (for its display).
    pub peak: f32,
}

impl Reverb {
    pub fn new(sample_rate: u32, settings: Settings, bpm: f64) -> Reverb {
        let irate = sample_rate.max(1) as i32;
        let geom = Geometry::new(settings.knobs[ROOM], irate);
        let c = Coefs::new(&settings, &geom, irate, bpm);
        Reverb {
            irate,
            bpm,
            settings,
            geom,
            c,
            room: None,
            allocated: false,
            asleep: true,
            quiet_frames: 0,
            slab: Vec::new(),
            line_len: [0; 12],
            line_pos: [0; 12],
            early_len: 0,
            early_w: 0,
            mod_len: 0,
            mod_a_w: 0,
            mod_b_w: 0,
            pre: History::default(),
            half_a: Half::default(),
            half_b: Half::default(),
            lp: 0.0,
            lc_x: 0.0,
            lc_a: 0.0,
            ph: 0.0,
            depth: 0.0,
            ramp: None,
            peak: 0.0,
        }
    }

    pub fn from_state(state: &[u8], sample_rate: u32) -> Option<Reverb> {
        Some(Reverb::new(sample_rate, Settings::from_state(state)?, 120.0))
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn coefs(&self) -> &Coefs {
        &self.c
    }

    /// True when the reverb tail has decayed below -140 dB and no level ramp or tank modulation is active.
    #[inline]
    pub fn is_quiet(&self) -> bool {
        self.asleep && self.ramp.is_none() && self.depth == 0.0 && self.c.target == 0.0
    }

    /// Splits `slab` into disjoint mutable slices for the 12 delay lines, early history, and mod histories.
    #[inline(always)]
    fn split_slab<'a>(
        slab: &'a mut [f32],
        line_len: &[usize; 12],
        early_len: usize,
        mod_len: usize,
    ) -> ([&'a mut [f32]; 12], &'a mut [f32], &'a mut [f32], &'a mut [f32]) {
        let (b0, r) = slab.split_at_mut(line_len[0]);
        let (b1, r) = r.split_at_mut(line_len[1]);
        let (b2, r) = r.split_at_mut(line_len[2]);
        let (b3, r) = r.split_at_mut(line_len[3]);
        let (b4, r) = r.split_at_mut(line_len[4]);
        let (b5, r) = r.split_at_mut(line_len[5]);
        let (b6, r) = r.split_at_mut(line_len[6]);
        let (b7, r) = r.split_at_mut(line_len[7]);
        let (b8, r) = r.split_at_mut(line_len[8]);
        let (b9, r) = r.split_at_mut(line_len[9]);
        let (b10, r) = r.split_at_mut(line_len[10]);
        let (b11, r) = r.split_at_mut(line_len[11]);
        let (eb, r) = r.split_at_mut(early_len);
        let (mab, r) = r.split_at_mut(mod_len);
        let (mbb, _) = r.split_at_mut(mod_len);
        ([b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11], eb, mab, mbb)
    }

    /// Allocates delay lines and histories lazily on first non-silent audio in one contiguous slab.
    #[inline]
    fn ensure_allocated(&mut self) {
        if self.allocated {
            return;
        }
        let room = self.settings.knobs[ROOM];
        self.room = Some(room);
        self.geom = Geometry::new(room, self.irate);
        self.line_len = self.geom.lengths.map(|l| l.max(1));
        self.line_pos = [0; 12];
        let (ol, or, _, _) = self.geom.early;
        self.early_len = (ol.max(or) + 2).max(2);
        self.early_w = 0;
        self.mod_len = ((0.004_535_147_5 * f64::from(self.irate)).ceil() as usize + 4).max(2);
        self.mod_a_w = 0;
        self.mod_b_w = 0;
        let total: usize = self.line_len.iter().sum::<usize>() + self.early_len + self.mod_len * 2;
        self.slab = vec![0.0; total];
        self.pre = History::new(self.c.predelay + 2);
        self.allocated = true;
    }

    /// Minimum consecutive silent input+wet frames required to guarantee the tank and pre-delay are fully drained.
    #[inline]
    fn min_flush_frames(&self) -> usize {
        let (ol, or, _, _) = self.geom.early;
        self.c.predelay + ol.max(or) + self.geom.lengths.iter().sum::<usize>() + 256
    }

    /// Advances the modulation LFO phase while sleeping so modulation stays phase-coherent on wake.
    #[inline]
    fn advance_sleep_phase(&mut self, n: usize) {
        if self.c.step > 0.0 && n > 0 {
            let ph = f64::from(self.ph) + f64::from(self.c.step) * n as f64;
            self.ph = (ph - ph.floor()) as f32;
        }
    }

    /// Lines for the current room size: cleared whenever the size differs from the one last used.
    fn size_lines(&mut self) {
        let room = self.settings.knobs[ROOM];
        if self.room == Some(room) {
            return;
        }
        self.geom = Geometry::new(room, self.irate);
        if !self.allocated {
            return;
        }
        // Preserve existing mod_a/mod_b histories across room resize.
        let old_mod_off = self.line_len.iter().sum::<usize>() + self.early_len;
        let mod_len = self.mod_len;
        let new_line_len = self.geom.lengths.map(|l| l.max(1));
        let (ol, or, _, _) = self.geom.early;
        let new_early_len = (ol.max(or) + 2).max(2);
        let new_mod_off: usize = new_line_len.iter().sum::<usize>() + new_early_len;
        let mut new_slab = vec![0.0; new_mod_off + mod_len * 2];
        new_slab[new_mod_off..new_mod_off + mod_len * 2]
            .copy_from_slice(&self.slab[old_mod_off..old_mod_off + mod_len * 2]);
        self.room = Some(room);
        self.line_len = new_line_len;
        self.line_pos = [0; 12];
        self.early_len = new_early_len;
        self.early_w = 0;
        self.slab = new_slab;
    }

    /// New settings (from the editor or the host). Levels glide when they change.
    pub fn set(&mut self, s: Settings) {
        if s == self.settings {
            return;
        }
        let old = self.levels();
        self.settings = s;
        self.size_lines();
        self.c = Coefs::new(&self.settings, &self.geom, self.irate, self.bpm);
        if old != self.levels() {
            self.ramp = Some(Ramp { from: self.current_levels(old), left: RAMP });
        }
    }

    /// The host's tempo (for the tempo-based pre-delay).
    pub fn set_tempo(&mut self, bpm: f64) {
        if bpm > 0.0 && bpm != self.bpm {
            self.bpm = bpm;
            if self.settings.tempo_sync {
                self.c.predelay = predelay_samples(self.settings.knobs[PREDELAY], true, self.irate, bpm);
            }
        }
    }

    fn levels(&self) -> [f32; 9] {
        let c = &self.c;
        [c.dry, c.early[0], c.early[1], c.early[2], c.early[3], c.reverb[0], c.reverb[1], c.reverb[2], c.reverb[3]]
    }

    /// The levels heard right now (a glide in progress counts where it is).
    fn current_levels(&self, target_before: [f32; 9]) -> [f32; 9] {
        match &self.ramp {
            Some(r) => {
                let a = r.left as f32 / RAMP as f32;
                std::array::from_fn(|i| r.from[i] * a + target_before[i] * (1.0 - a))
            }
            None => target_before,
        }
    }

    /// Releases delay lines and clears filters when a silent tail drains without resetting settled modulation depth.
    fn sleep_drain(&mut self) {
        if self.allocated {
            self.slab = Vec::new();
            self.pre = History::default();
            self.line_pos = [0; 12];
            self.early_w = 0;
            self.mod_a_w = 0;
            self.mod_b_w = 0;
            self.allocated = false;
            self.room = None;
        }
        self.half_a = Half::default();
        self.half_b = Half::default();
        self.lp = 0.0;
        self.lc_x = 0.0;
        self.lc_a = 0.0;
        self.asleep = true;
        self.quiet_frames = 0;
    }

    /// Empties every line and filter (the modulation's phase runs on).
    pub fn clear(&mut self) {
        self.sleep_drain();
        self.depth = 0.0;
    }

    /// One sample: the early reflections and the reverb signal per side (they do not depend on this sample's input),
    /// then the input `m` is fed in.
    #[inline]
    fn tick(&mut self, m: f32) -> (f32, f32, f32, f32) {
        let modulated = self.depth != 0.0 || self.c.target != 0.0;
        let sine = if modulated {
            (f64::from(self.ph) * 2.0 * PI).sin() as f32
        } else {
            0.0
        };
        self.tick_with_sine(m, modulated, sine)
    }

    #[inline(always)]
    fn tick_with_sine(&mut self, m: f32, modulated: bool, sine: f32) -> (f32, f32, f32, f32) {
        let c = &self.c;
        self.ph += c.step;
        if self.ph >= 1.0 {
            self.ph -= 1.0;
            if self.ph >= 1.0 {
                self.ph -= self.ph.trunc();
            }
        }
        let (n, f) = if !modulated {
            (0usize, 0.0f32)
        } else {
            if self.depth != c.target {
                self.depth = if (c.target - self.depth).abs() < 0.01 {
                    c.target
                } else {
                    (c.target - self.depth) * c.slew + self.depth + 1e-30
                };
            }
            let sweep = self.depth * ((sine + 1.0) * 0.5);
            let nu = if sweep > 0.0 { sweep as usize } else { 0 };
            (nu, sweep - nu as f32)
        };

        let (lb, eb, mab, mbb) = Self::split_slab(&mut self.slab, &self.line_len, self.early_len, self.mod_len);
        let lp = &mut self.line_pos;

        // 2. Early reflections.
        let (ol, or, gl, gr) = self.geom.early;
        let er_l = hist_before(eb, self.early_w, ol) * gl;
        let er_r = hist_before(eb, self.early_w, or) * gr;

        // 3. Tank.
        let pre = self.pre.before(c.predelay) + 1e-20;
        let x = line_out(lb[11], lp[11]) * c.decay;
        let y = if modulated {
            half(&mut self.half_a, x, pre, c, mab, &mut self.mod_a_w, n, f)
        } else {
            half_unmod(&mut self.half_a, x, pre, c, mab, &mut self.mod_a_w)
        };
        let y = line_allpass(lb[4], &mut lp[4], y, c.t0, c.t0);
        let y = line_delay(lb[5], &mut lp[5], y) * c.decay;
        let y = line_allpass(lb[6], &mut lp[6], y, c.t1, c.t1);
        line_push(lb[7], &mut lp[7], y);
        let x = line_out(lb[7], lp[7]) * c.decay;
        let y = if modulated {
            half(&mut self.half_b, x, pre, c, mbb, &mut self.mod_b_w, n, f)
        } else {
            half_unmod(&mut self.half_b, x, pre, c, mbb, &mut self.mod_b_w)
        };
        let y = line_allpass(lb[8], &mut lp[8], y, c.t0, c.t0);
        let y = line_delay(lb[9], &mut lp[9], y) * c.decay;
        let y = line_allpass(lb[10], &mut lp[10], y, c.t1, c.t1);
        line_push(lb[11], &mut lp[11], y);

        let tl = |i: usize| {
            let (li, off) = self.geom.taps_l[i];
            line_tap(lb[li], lp[li], off)
        };
        let tr = |i: usize| {
            let (li, off) = self.geom.taps_r[i];
            line_tap(lb[li], lp[li], off)
        };
        let left = (((tl(0) - c.c025 * tl(1)) - c.c07 * tl(2)) - c.c02 * tl(3)) + c.c06 * tl(4) + tl(5) + c.c05 * tl(6);
        let right = ((((c.c025 * tr(0) + tr(1)) - c.c07 * tr(2)) - c.c02 * tr(3)) - c.c06 * tr(4)) + tr(5) + c.c05 * tr(6);

        // 4. Feeding the input.
        let x = ((m + 1e-30) - self.lp) * c.high_cut + self.lp;
        self.lp = x;
        let a = (x - self.lc_a) * c.low_cut + self.lc_x;
        self.lc_x = x;
        self.lc_a = a;
        let mut x = if c.low_cut != 0.0 { (x - a) * 0.5 + 1e-30 } else { x };
        x = line_allpass(lb[0], &mut lp[0], x, c.diffuser, c.diffuser);
        hist_push(eb, &mut self.early_w, x);
        x = line_allpass(lb[1], &mut lp[1], x, c.diffuser, c.diffuser);
        x = line_allpass(lb[2], &mut lp[2], x, c.diffuser, c.diffuser);
        x = line_allpass(lb[3], &mut lp[3], x, c.diffuser, c.diffuser);
        self.pre.push(x);

        (er_l, er_r, left, right)
    }

    /// One stereo frame through the reverb.
    #[inline]
    pub fn frame(&mut self, il: f32, ir: f32) -> (f32, f32) {
        self.ensure_allocated();
        self.fit_predelay();
        self.asleep = false;
        self.quiet_frames = 0;
        let m = if self.c.mid_side { il - ir } else { il + ir };
        let (el, er, wl, wr) = self.tick(m);
        let (dry, e, w) = match &mut self.ramp {
            None => (self.c.dry, self.c.early, self.c.reverb),
            Some(rp) => {
                rp.left -= 1;
                let a = rp.left as f32 / RAMP as f32;
                let c = &self.c;
                let to = [c.dry, c.early[0], c.early[1], c.early[2], c.early[3], c.reverb[0], c.reverb[1], c.reverb[2], c.reverb[3]];
                let v: [f32; 9] = std::array::from_fn(|i| rp.from[i] * a + to[i] * (1.0 - a));
                if rp.left == 0 {
                    self.ramp = None;
                }
                (v[0], [v[1], v[2], v[3], v[4]], [v[5], v[6], v[7], v[8]])
            }
        };
        let (mut ol, mut or) = if dry == 0.0 {
            (0.0, 0.0)
        } else if dry == 1.0 {
            (il, ir)
        } else {
            (il * dry, ir * dry)
        };
        mix(&mut ol, &mut or, el, er, &e);
        mix(&mut ol, &mut or, wl, wr, &w);
        self.peak = self.peak.max(wl.abs()).max(wr.abs()).max(el.abs()).max(er.abs());
        (ol, or)
    }

    /// Makes room for the pre-delay in force (allocates only when already active and it grew).
    fn fit_predelay(&mut self) {
        if self.allocated && self.pre.buf.len() < self.c.predelay + 1 {
            self.pre.grow(self.c.predelay + 1);
        }
    }

    /// Register-resident, wrap-free chunked static block processor (no active level ramp) shared by split and
    /// interleaved stereo entry points. Splits each 64-frame chunk into decoupled passes (Input/Diffusers -> Early/Pre
    /// -> Tank A -> Tank B -> 14-tap Output Mix) so each inner loop has <= 7 live pointers and zero wrap branches.
    /// Returns this block's wet+early peak amplitude.
    #[inline(always)]
    fn process_static_pairs(&mut self, n_frames: usize, mut get: impl FnMut(usize) -> (f32, f32), mut put: impl FnMut(usize, f32, f32)) -> f32 {
        if n_frames == 0 {
            return 0.0;
        }
        const CHUNK: usize = 64;
        let modulated = self.depth != 0.0 || self.c.target != 0.0;
        let c = self.c.clone();
        let (ol_off, or_off, gl, gr) = self.geom.early;
        let taps_l = self.geom.taps_l;
        let taps_r = self.geom.taps_r;

        let ([b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11], eb, mab, mbb) =
            Self::split_slab(&mut self.slab, &self.line_len, self.early_len, self.mod_len);
        let (n0, mut p0) = (b0.len(), self.line_pos[0]);
        let (n1, mut p1) = (b1.len(), self.line_pos[1]);
        let (n2, mut p2) = (b2.len(), self.line_pos[2]);
        let (n3, mut p3) = (b3.len(), self.line_pos[3]);
        let (n4, mut p4) = (b4.len(), self.line_pos[4]);
        let (n5, mut p5) = (b5.len(), self.line_pos[5]);
        let (n6, mut p6) = (b6.len(), self.line_pos[6]);
        let (n7, mut p7) = (b7.len(), self.line_pos[7]);
        let (n8, mut p8) = (b8.len(), self.line_pos[8]);
        let (n9, mut p9) = (b9.len(), self.line_pos[9]);
        let (n10, mut p10) = (b10.len(), self.line_pos[10]);
        let (n11, mut p11) = (b11.len(), self.line_pos[11]);

        let (en, mut ew) = (eb.len(), self.early_w);
        let (pn, mut pw, pb) = (self.pre.buf.len(), self.pre.w, &mut self.pre.buf[..]);
        let (man, mut maw) = (mab.len(), self.mod_a_w);
        let (mbn, mut mbw) = (mbb.len(), self.mod_b_w);

        let mut el_i = (ew + en - (ol_off % en)) % en;
        let mut er_i = (ew + en - (or_off % en)) % en;
        let mut pre_i = (pw + pn - (c.predelay % pn)) % pn;

        // TAPS_L: (9, 9, 10, 11, 5, 6, 7), TAPS_R: (5, 5, 6, 7, 9, 10, 11) — all read right after lines 4..=11 push.
        debug_assert_eq!([taps_l[0].0, taps_l[1].0, taps_l[2].0, taps_l[3].0, taps_l[4].0, taps_l[5].0, taps_l[6].0], [9, 9, 10, 11, 5, 6, 7]);
        debug_assert_eq!([taps_r[0].0, taps_r[1].0, taps_r[2].0, taps_r[3].0, taps_r[4].0, taps_r[5].0, taps_r[6].0], [5, 5, 6, 7, 9, 10, 11]);
        let mut tl0 = (p9 + 1 + n9 - (taps_l[0].1 % n9)) % n9;
        let mut tl1 = (p9 + 1 + n9 - (taps_l[1].1 % n9)) % n9;
        let mut tl2 = (p10 + 1 + n10 - (taps_l[2].1 % n10)) % n10;
        let mut tl3 = (p11 + 1 + n11 - (taps_l[3].1 % n11)) % n11;
        let mut tl4 = (p5 + 1 + n5 - (taps_l[4].1 % n5)) % n5;
        let mut tl5 = (p6 + 1 + n6 - (taps_l[5].1 % n6)) % n6;
        let mut tl6 = (p7 + 1 + n7 - (taps_l[6].1 % n7)) % n7;

        let mut tr0 = (p5 + 1 + n5 - (taps_r[0].1 % n5)) % n5;
        let mut tr1 = (p5 + 1 + n5 - (taps_r[1].1 % n5)) % n5;
        let mut tr2 = (p6 + 1 + n6 - (taps_r[2].1 % n6)) % n6;
        let mut tr3 = (p7 + 1 + n7 - (taps_r[3].1 % n7)) % n7;
        let mut tr4 = (p9 + 1 + n9 - (taps_r[4].1 % n9)) % n9;
        let mut tr5 = (p10 + 1 + n10 - (taps_r[5].1 % n10)) % n10;
        let mut tr6 = (p11 + 1 + n11 - (taps_r[6].1 % n11)) % n11;

        let safe_tap = |len: usize, off: usize| -> usize {
            let o = off % len;
            if o == 0 { 1 } else if o == 1 { len } else { len + 1 - o }
        };
        let k_max = CHUNK
            .min(n7.saturating_sub(1))
            .min(n11)
            .min(safe_tap(n9, taps_l[0].1))
            .min(safe_tap(n9, taps_l[1].1))
            .min(safe_tap(n10, taps_l[2].1))
            .min(safe_tap(n11, taps_l[3].1))
            .min(safe_tap(n5, taps_l[4].1))
            .min(safe_tap(n6, taps_l[5].1))
            .min(safe_tap(n7, taps_l[6].1))
            .min(safe_tap(n5, taps_r[0].1))
            .min(safe_tap(n5, taps_r[1].1))
            .min(safe_tap(n6, taps_r[2].1))
            .min(safe_tap(n7, taps_r[3].1))
            .min(safe_tap(n9, taps_r[4].1))
            .min(safe_tap(n10, taps_r[5].1))
            .min(safe_tap(n11, taps_r[6].1))
            .max(1);

        let mut ha = self.half_a;
        let mut hb = self.half_b;
        let mut lp = self.lp;
        let mut lc_x = self.lc_x;
        let mut lc_a = self.lc_a;
        let mut ph = self.ph;
        let mut depth = self.depth;
        let mut peak = 0.0f32;

        let has_low_cut = c.low_cut != 0.0;
        let e = c.early;
        let w = c.reverb;
        let e_cross = e[2] != 0.0 || e[3] != 0.0;
        let e_on = e_cross || e[0] != 0.0 || e[1] != 0.0;
        let w_cross = w[2] != 0.0 || w[3] != 0.0;
        let w_on = w_cross || w[0] != 0.0 || w[1] != 0.0;
        let dry = c.dry;
        let mid_side = c.mid_side;

        #[cfg(target_arch = "x86_64")]
        let use_avx2 = std::arch::is_x86_feature_detected!("avx2");

        let (ss, cs) = (c.step_sin, c.step_cos);
        let (mut ms, mut mc) = if modulated { (f64::from(ph) * 2.0 * PI).sin_cos() } else { (0.0, 1.0) };

        let mut in_l = [0.0f32; CHUNK];
        let mut in_r = [0.0f32; CHUNK];
        let mut diff_in = [0.0f32; CHUNK];
        let mut early_in = [0.0f32; CHUNK];
        let mut pre_in = [0.0f32; CHUNK];
        let mut er_l = [0.0f32; CHUNK];
        let mut er_r = [0.0f32; CHUNK];
        let mut pre_buf = [0.0f32; CHUNK];
        let mut xb_in = [0.0f32; CHUNK];
        let mut ya_buf = [0.0f32; CHUNK];
        let mut yb_buf = [0.0f32; CHUNK];
        let mut out_l = [0.0f32; CHUNK];
        let mut out_r = [0.0f32; CHUNK];
        let mut nu_buf = [0usize; CHUNK];
        let mut f_buf = [0.0f32; CHUNK];

        #[inline(always)]
        fn adv(p: &mut usize, step: usize, len: usize) {
            *p += step;
            if *p == len {
                *p = 0;
            }
        }

        // SAFETY: all cursors stay strictly `< len`, and each sub-chunk `step` fits before every participating line wraps.
        unsafe {
            let mut off = 0;
            while off < n_frames {
                let k = (n_frames - off).min(k_max);

                for i in 0..k {
                    let (il, ir) = get(off + i);
                    *in_l.get_unchecked_mut(i) = il;
                    *in_r.get_unchecked_mut(i) = ir;
                }

                // Pass 1a-i: Serial 1-pole input LP + LC filter into `diff_in[0..k]`.
                {
                    let hc = c.high_cut;
                    let lc = c.low_cut;
                    if !has_low_cut {
                        for idx in 0..k {
                            let il = *in_l.get_unchecked(idx);
                            let ir = *in_r.get_unchecked(idx);
                            let m = if mid_side { il - ir } else { il + ir };
                            let x = ((m + 1e-30) - lp) * hc + lp;
                            lp = x;
                            let a = (x - lc_a) * lc + lc_x;
                            lc_x = x;
                            lc_a = a;
                            *diff_in.get_unchecked_mut(idx) = x;
                        }
                    } else {
                        for idx in 0..k {
                            let il = *in_l.get_unchecked(idx);
                            let ir = *in_r.get_unchecked(idx);
                            let m = if mid_side { il - ir } else { il + ir };
                            let x = ((m + 1e-30) - lp) * hc + lp;
                            lp = x;
                            let a = (x - lc_a) * lc + lc_x;
                            lc_x = x;
                            lc_a = a;
                            *diff_in.get_unchecked_mut(idx) = (x - a) * 0.5 + 1e-30;
                        }
                    }
                }

                // Pass 1a-ii: 4 input diffusers (b0..b3) -> early_in, pre_in (8-wide bit-exact AVX2 / 4-wide NEON).
                {
                    let mut j = 0;
                    let df = c.diffuser;
                    while j < k {
                        let step = (k - j).min(n0 - p0).min(n1 - p1).min(n2 - p2).min(n3 - p3);
                        let pb0 = b0.as_mut_ptr().add(p0);
                        let pb1 = b1.as_mut_ptr().add(p1);
                        let pb2 = b2.as_mut_ptr().add(p2);
                        let pb3 = b3.as_mut_ptr().add(p3);
                        let pin = diff_in.as_ptr().add(j);
                        let pei = early_in.as_mut_ptr().add(j);
                        let ppi = pre_in.as_mut_ptr().add(j);
                        let mut u = 0;
                        #[cfg(target_arch = "x86_64")]
                        if use_avx2 && step >= 8 {
                            u = diffusers_step_avx2(pin, pb0, pb1, pb2, pb3, pei, ppi, df, step);
                        }
                        #[cfg(target_arch = "aarch64")]
                        if step >= 4 {
                            u = diffusers_step_neon(pin, pb0, pb1, pb2, pb3, pei, ppi, df, step);
                        }
                        while u < step {
                            let x = *pin.add(u);
                            let y0 = *pb0.add(u) - df * x;
                            *pb0.add(u) = df * y0 + x;
                            *pei.add(u) = y0;
                            let y1 = *pb1.add(u) - df * y0;
                            *pb1.add(u) = df * y1 + y0;
                            let y2 = *pb2.add(u) - df * y1;
                            *pb2.add(u) = df * y2 + y1;
                            let y3 = *pb3.add(u) - df * y2;
                            *pb3.add(u) = df * y3 + y2;
                            *ppi.add(u) = y3;
                            u += 1;
                        }
                        adv(&mut p0, step, n0);
                        adv(&mut p1, step, n1);
                        adv(&mut p2, step, n2);
                        adv(&mut p3, step, n3);
                        j += step;
                    }
                }

                // Pass 1b: Early reflection history read-before-write.
                {
                    let mut j = 0;
                    while j < k {
                        let step = (k - j).min(en - ew).min(en - el_i).min(en - er_i);
                        let pe = eb.as_mut_ptr();
                        for u in 0..step {
                            let idx = j + u;
                            *er_l.get_unchecked_mut(idx) = *pe.add(el_i + u) * gl;
                            *er_r.get_unchecked_mut(idx) = *pe.add(er_i + u) * gr;
                            *pe.add(ew + u) = *early_in.get_unchecked(idx);
                        }
                        adv(&mut ew, step, en);
                        adv(&mut el_i, step, en);
                        adv(&mut er_i, step, en);
                        j += step;
                    }
                }

                // Pass 1c: Pre-delay history read-before-write.
                {
                    let mut j = 0;
                    while j < k {
                        let step = (k - j).min(pn - pw).min(pn - pre_i);
                        let pp = pb.as_mut_ptr();
                        for u in 0..step {
                            let idx = j + u;
                            *pre_buf.get_unchecked_mut(idx) = *pp.add(pre_i + u) + 1e-20;
                            *pp.add(pw + u) = *pre_in.get_unchecked(idx);
                        }
                        adv(&mut pw, step, pn);
                        adv(&mut pre_i, step, pn);
                        j += step;
                    }
                }

                // Phase & modulation LFO for the k frames.
                if !modulated {
                    for _ in 0..k {
                        ph += c.step;
                        if ph >= 1.0 {
                            ph -= 1.0;
                            if ph >= 1.0 {
                                ph -= ph.trunc();
                            }
                        }
                    }
                } else {
                    for i in 0..k {
                        ph += c.step;
                        if ph >= 1.0 {
                            ph -= 1.0;
                            if ph >= 1.0 {
                                ph -= ph.trunc();
                            }
                        }
                        if depth != c.target {
                            depth = if (c.target - depth).abs() < 0.01 {
                                c.target
                            } else {
                                (c.target - depth) * c.slew + depth + 1e-30
                            };
                        }
                        let sweep = depth * ((ms as f32 + 1.0) * 0.5);
                        let nms = ms * cs + mc * ss;
                        mc = mc * cs - ms * ss;
                        ms = nms;
                        let nu = if sweep > 0.0 { sweep as usize } else { 0 };
                        *nu_buf.get_unchecked_mut(i) = nu;
                        *f_buf.get_unchecked_mut(i) = sweep - nu as f32;
                    }
                }

                // Snapshot Tank B's reads from b7 before Tank A overwrites b7[p7..p7+k].
                {
                    let mut r7 = if p7 + 1 == n7 { 0 } else { p7 + 1 };
                    let first = k.min(n7 - r7);
                    xb_in[..first].copy_from_slice(&b7[r7..r7 + first]);
                    if first < k {
                        r7 = 0;
                        xb_in[first..k].copy_from_slice(&b7[r7..k - first]);
                    }
                }

                // Pass 2a: Serial 2-lane shelf + damping IIR for Tank A (from old b11) and Tank B (from xb_in)
                // into `ya_buf[0..k]` and `yb_buf[0..k]`, updating `mod_a`/`mod_b` ring buffers.
                {
                    let mut p11_r = p11;
                    let mut j = 0;
                    #[cfg(target_arch = "x86_64")]
                    {
                        use std::arch::x86_64::*;
                        let decay_v = _mm_set1_ps(c.decay);
                        let shelf_v = _mm_set1_ps(c.shelf);
                        let sgain_v = _mm_set1_ps(c.shelf_gain);
                        let damp_v = _mm_set1_ps(c.damping);
                        let mut hx_v = _mm_set_ps(0.0, 0.0, hb.x, ha.x);
                        let mut hs_v = _mm_set_ps(0.0, 0.0, hb.s, ha.s);
                        let mut hd_v = _mm_set_ps(0.0, 0.0, hb.d, ha.d);

                        if !modulated {
                            while j < k {
                                let step = (k - j).min(n11 - p11_r).min(man - maw).min(mbn - mbw);
                                let pr11 = b11.as_ptr().add(p11_r);
                                let pma = mab.as_mut_ptr().add(maw);
                                let pmb = mbb.as_mut_ptr().add(mbw);
                                for u in 0..step {
                                    let idx = j + u;
                                    let x_in = _mm_unpacklo_ps(_mm_load_ss(pr11.add(u)), _mm_load_ss(xb_in.as_ptr().add(idx)));
                                    let xv = _mm_mul_ps(x_in, decay_v);
                                    let sv = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(xv, hs_v), shelf_v), hx_v);
                                    hx_v = xv;
                                    hs_v = sv;
                                    let pre_v = _mm_set1_ps(*pre_buf.get_unchecked(idx));
                                    let sum = _mm_add_ps(_mm_add_ps(_mm_mul_ps(_mm_add_ps(sv, xv), sgain_v), xv), pre_v);
                                    let yv = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(sum, hd_v), damp_v), hd_v);
                                    hd_v = yv;
                                    let ya = _mm_cvtss_f32(yv);
                                    let yb = _mm_cvtss_f32(_mm_shuffle_ps::<0x55>(yv, yv));
                                    *pma.add(u) = ya;
                                    *pmb.add(u) = yb;
                                    *ya_buf.get_unchecked_mut(idx) = ya;
                                    *yb_buf.get_unchecked_mut(idx) = yb;
                                }
                                adv(&mut p11_r, step, n11);
                                adv(&mut maw, step, man);
                                adv(&mut mbw, step, mbn);
                                j += step;
                            }
                        } else {
                            while j < k {
                                let step = (k - j).min(n11 - p11_r);
                                let pr11 = b11.as_ptr().add(p11_r);
                                for u in 0..step {
                                    let idx = j + u;
                                    let x_in = _mm_unpacklo_ps(_mm_load_ss(pr11.add(u)), _mm_load_ss(xb_in.as_ptr().add(idx)));
                                    let xv = _mm_mul_ps(x_in, decay_v);
                                    let sv = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(xv, hs_v), shelf_v), hx_v);
                                    hx_v = xv;
                                    hs_v = sv;
                                    let pre_v = _mm_set1_ps(*pre_buf.get_unchecked(idx));
                                    let sum = _mm_add_ps(_mm_add_ps(_mm_mul_ps(_mm_add_ps(sv, xv), sgain_v), xv), pre_v);
                                    let y0v = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(sum, hd_v), damp_v), hd_v);
                                    hd_v = y0v;
                                    *mab.get_unchecked_mut(maw) = _mm_cvtss_f32(y0v);
                                    *mbb.get_unchecked_mut(mbw) = _mm_cvtss_f32(_mm_shuffle_ps::<0x55>(y0v, y0v));
                                    maw += 1;
                                    if maw == man { maw = 0; }
                                    mbw += 1;
                                    if mbw == mbn { mbw = 0; }
                                    let nu = *nu_buf.get_unchecked(idx);
                                    let f = *f_buf.get_unchecked(idx);
                                    let da0 = (if nu < man { nu } else { nu % man }) + 1;
                                    let da1 = (if nu + 1 < man { nu + 1 } else { (nu + 1) % man }) + 1;
                                    let ia0 = if maw >= da0 { maw - da0 } else { maw + man - da0 };
                                    let ia1 = if maw >= da1 { maw - da1 } else { maw + man - da1 };
                                    let db0 = (if nu < mbn { nu } else { nu % mbn }) + 1;
                                    let db1 = (if nu + 1 < mbn { nu + 1 } else { (nu + 1) % mbn }) + 1;
                                    let ib0 = if mbw >= db0 { mbw - db0 } else { mbw + mbn - db0 };
                                    let ib1 = if mbw >= db1 { mbw - db1 } else { mbw + mbn - db1 };
                                    let omf = 1.0 - f;
                                    *ya_buf.get_unchecked_mut(idx) = f * *mab.get_unchecked(ia1) + omf * *mab.get_unchecked(ia0);
                                    *yb_buf.get_unchecked_mut(idx) = f * *mbb.get_unchecked(ib1) + omf * *mbb.get_unchecked(ib0);
                                }
                                adv(&mut p11_r, step, n11);
                                j += step;
                            }
                        }
                        let mut tmp = [0.0f32; 4];
                        _mm_storeu_ps(tmp.as_mut_ptr(), hx_v);
                        (ha.x, hb.x) = (tmp[0], tmp[1]);
                        _mm_storeu_ps(tmp.as_mut_ptr(), hs_v);
                        (ha.s, hb.s) = (tmp[0], tmp[1]);
                        _mm_storeu_ps(tmp.as_mut_ptr(), hd_v);
                        (ha.d, hb.d) = (tmp[0], tmp[1]);
                    }
                    #[cfg(not(target_arch = "x86_64"))]
                    {
                        let (decay, shelf, sgain, damp) = (c.decay, c.shelf, c.shelf_gain, c.damping);
                        if !modulated {
                            while j < k {
                                let step = (k - j).min(n11 - p11_r).min(man - maw).min(mbn - mbw);
                                let pr11 = b11.as_ptr().add(p11_r);
                                let pma = mab.as_mut_ptr().add(maw);
                                let pmb = mbb.as_mut_ptr().add(mbw);
                                for u in 0..step {
                                    let idx = j + u;
                                    let pre = *pre_buf.get_unchecked(idx);
                                    let xa = *pr11.add(u) * decay;
                                    let sa = (xa - ha.s) * shelf + ha.x;
                                    ha.x = xa;
                                    ha.s = sa;
                                    let ya = (((sa + xa) * sgain + xa + pre) - ha.d) * damp + ha.d;
                                    ha.d = ya;
                                    *pma.add(u) = ya;
                                    *ya_buf.get_unchecked_mut(idx) = ya;

                                    let xb = *xb_in.get_unchecked(idx) * decay;
                                    let sb = (xb - hb.s) * shelf + hb.x;
                                    hb.x = xb;
                                    hb.s = sb;
                                    let yb = (((sb + xb) * sgain + xb + pre) - hb.d) * damp + hb.d;
                                    hb.d = yb;
                                    *pmb.add(u) = yb;
                                    *yb_buf.get_unchecked_mut(idx) = yb;
                                }
                                adv(&mut p11_r, step, n11);
                                adv(&mut maw, step, man);
                                adv(&mut mbw, step, mbn);
                                j += step;
                            }
                        } else {
                            while j < k {
                                let step = (k - j).min(n11 - p11_r);
                                let pr11 = b11.as_ptr().add(p11_r);
                                for u in 0..step {
                                    let idx = j + u;
                                    let pre = *pre_buf.get_unchecked(idx);
                                    let xa = *pr11.add(u) * decay;
                                    let sa = (xa - ha.s) * shelf + ha.x;
                                    ha.x = xa;
                                    ha.s = sa;
                                    let ya0 = (((sa + xa) * sgain + xa + pre) - ha.d) * damp + ha.d;
                                    ha.d = ya0;
                                    *mab.get_unchecked_mut(maw) = ya0;
                                    maw += 1;
                                    if maw == man { maw = 0; }

                                    let xb = *xb_in.get_unchecked(idx) * decay;
                                    let sb = (xb - hb.s) * shelf + hb.x;
                                    hb.x = xb;
                                    hb.s = sb;
                                    let yb0 = (((sb + xb) * sgain + xb + pre) - hb.d) * damp + hb.d;
                                    hb.d = yb0;
                                    *mbb.get_unchecked_mut(mbw) = yb0;
                                    mbw += 1;
                                    if mbw == mbn { mbw = 0; }

                                    let nu = *nu_buf.get_unchecked(idx);
                                    let f = *f_buf.get_unchecked(idx);
                                    let da0 = (if nu < man { nu } else { nu % man }) + 1;
                                    let da1 = (if nu + 1 < man { nu + 1 } else { (nu + 1) % man }) + 1;
                                    let ia0 = if maw >= da0 { maw - da0 } else { maw + man - da0 };
                                    let ia1 = if maw >= da1 { maw - da1 } else { maw + man - da1 };
                                    let db0 = (if nu < mbn { nu } else { nu % mbn }) + 1;
                                    let db1 = (if nu + 1 < mbn { nu + 1 } else { (nu + 1) % mbn }) + 1;
                                    let ib0 = if mbw >= db0 { mbw - db0 } else { mbw + mbn - db0 };
                                    let ib1 = if mbw >= db1 { mbw - db1 } else { mbw + mbn - db1 };
                                    let omf = 1.0 - f;
                                    *ya_buf.get_unchecked_mut(idx) = f * *mab.get_unchecked(ia1) + omf * *mab.get_unchecked(ia0);
                                    *yb_buf.get_unchecked_mut(idx) = f * *mbb.get_unchecked(ib1) + omf * *mbb.get_unchecked(ib0);
                                }
                                adv(&mut p11_r, step, n11);
                                j += step;
                            }
                        }
                    }
                }

                // Pass 2b: Tank A (b4..b7) and Tank B (b8..b11) delay-line chains in bit-exact 8-wide AVX2 / 4-wide NEON.
                {
                    let (t0, t1, decay) = (c.t0, c.t1, c.decay);
                    let mut j = 0;
                    while j < k {
                        let step = (k - j).min(n4 - p4).min(n5 - p5).min(n6 - p6).min(n7 - p7);
                        let py = ya_buf.as_ptr().add(j);
                        let pb4 = b4.as_mut_ptr().add(p4);
                        let pb5 = b5.as_mut_ptr().add(p5);
                        let pb6 = b6.as_mut_ptr().add(p6);
                        let pb7 = b7.as_mut_ptr().add(p7);
                        let mut u = 0;
                        #[cfg(target_arch = "x86_64")]
                        if use_avx2 && step >= 8 {
                            u = tank_half_step_avx2(py, pb4, pb5, pb6, pb7, t0, t1, decay, step);
                        }
                        #[cfg(target_arch = "aarch64")]
                        if step >= 4 {
                            u = tank_half_step_neon(py, pb4, pb5, pb6, pb7, t0, t1, decay, step);
                        }
                        while u < step {
                            let ya = *py.add(u);
                            let y4 = *pb4.add(u) - t0 * ya;
                            *pb4.add(u) = t0 * y4 + ya;
                            let y5 = *pb5.add(u) * decay;
                            *pb5.add(u) = y4;
                            let y6 = *pb6.add(u) - t1 * y5;
                            *pb6.add(u) = t1 * y6 + y5;
                            *pb7.add(u) = y6;
                            u += 1;
                        }
                        adv(&mut p4, step, n4);
                        adv(&mut p5, step, n5);
                        adv(&mut p6, step, n6);
                        adv(&mut p7, step, n7);
                        j += step;
                    }

                    let mut j = 0;
                    while j < k {
                        let step = (k - j).min(n8 - p8).min(n9 - p9).min(n10 - p10).min(n11 - p11);
                        let py = yb_buf.as_ptr().add(j);
                        let pb8 = b8.as_mut_ptr().add(p8);
                        let pb9 = b9.as_mut_ptr().add(p9);
                        let pb10 = b10.as_mut_ptr().add(p10);
                        let pb11 = b11.as_mut_ptr().add(p11);
                        let mut u = 0;
                        #[cfg(target_arch = "x86_64")]
                        if use_avx2 && step >= 8 {
                            u = tank_half_step_avx2(py, pb8, pb9, pb10, pb11, t0, t1, decay, step);
                        }
                        #[cfg(target_arch = "aarch64")]
                        if step >= 4 {
                            u = tank_half_step_neon(py, pb8, pb9, pb10, pb11, t0, t1, decay, step);
                        }
                        while u < step {
                            let yb = *py.add(u);
                            let y8 = *pb8.add(u) - t0 * yb;
                            *pb8.add(u) = t0 * y8 + yb;
                            let y9 = *pb9.add(u) * decay;
                            *pb9.add(u) = y8;
                            let y10 = *pb10.add(u) - t1 * y9;
                            *pb10.add(u) = t1 * y10 + y9;
                            *pb11.add(u) = y10;
                            u += 1;
                        }
                        adv(&mut p8, step, n8);
                        adv(&mut p9, step, n9);
                        adv(&mut p10, step, n10);
                        adv(&mut p11, step, n11);
                        j += step;
                    }
                }

                // Pass 3: 14-tap output mix (8-wide bit-exact IEEE-754 AVX2 / 4-wide NEON, scalar tail).
                {
                    let mut j = 0;
                    let (c025, c07, c02, c06, c05) = (c.c025, c.c07, c.c02, c.c06, c.c05);
                    while j < k {
                        let step = (k - j)
                            .min(n9 - tl0).min(n9 - tl1).min(n10 - tl2).min(n11 - tl3)
                            .min(n5 - tl4).min(n6 - tl5).min(n7 - tl6)
                            .min(n5 - tr0).min(n5 - tr1).min(n6 - tr2).min(n7 - tr3)
                            .min(n9 - tr4).min(n10 - tr5).min(n11 - tr6);
                        let p_tl0 = b9.as_ptr().add(tl0);
                        let p_tl1 = b9.as_ptr().add(tl1);
                        let p_tl2 = b10.as_ptr().add(tl2);
                        let p_tl3 = b11.as_ptr().add(tl3);
                        let p_tl4 = b5.as_ptr().add(tl4);
                        let p_tl5 = b6.as_ptr().add(tl5);
                        let p_tl6 = b7.as_ptr().add(tl6);

                        let p_tr0 = b5.as_ptr().add(tr0);
                        let p_tr1 = b5.as_ptr().add(tr1);
                        let p_tr2 = b6.as_ptr().add(tr2);
                        let p_tr3 = b7.as_ptr().add(tr3);
                        let p_tr4 = b9.as_ptr().add(tr4);
                        let p_tr5 = b10.as_ptr().add(tr5);
                        let p_tr6 = b11.as_ptr().add(tr6);

                        let mut u = 0;
                        #[cfg(target_arch = "x86_64")]
                        if use_avx2 && step >= 8 {
                            let (done, pk) = mix_taps_step_avx2(
                                [p_tl0, p_tl1, p_tl2, p_tl3, p_tl4, p_tl5, p_tl6],
                                [p_tr0, p_tr1, p_tr2, p_tr3, p_tr4, p_tr5, p_tr6],
                                er_l.as_ptr().add(j),
                                er_r.as_ptr().add(j),
                                in_l.as_ptr().add(j),
                                in_r.as_ptr().add(j),
                                out_l.as_mut_ptr().add(j),
                                out_r.as_mut_ptr().add(j),
                                [c025, c07, c02, c06, c05],
                                dry,
                                e,
                                w,
                                e_on,
                                e_cross,
                                w_on,
                                w_cross,
                                peak,
                                step,
                            );
                            u = done;
                            peak = pk;
                        }
                        #[cfg(target_arch = "aarch64")]
                        if step >= 4 {
                            let (done, pk) = mix_taps_step_neon(
                                [p_tl0, p_tl1, p_tl2, p_tl3, p_tl4, p_tl5, p_tl6],
                                [p_tr0, p_tr1, p_tr2, p_tr3, p_tr4, p_tr5, p_tr6],
                                er_l.as_ptr().add(j),
                                er_r.as_ptr().add(j),
                                in_l.as_ptr().add(j),
                                in_r.as_ptr().add(j),
                                out_l.as_mut_ptr().add(j),
                                out_r.as_mut_ptr().add(j),
                                [c025, c07, c02, c06, c05],
                                dry,
                                e,
                                w,
                                e_on,
                                e_cross,
                                w_on,
                                w_cross,
                                peak,
                                step,
                            );
                            u = done;
                            peak = pk;
                        }

                        while u < step {
                            let idx = j + u;
                            let wl = (((*p_tl0.add(u) - c025 * *p_tl1.add(u)) - c07 * *p_tl2.add(u)) - c02 * *p_tl3.add(u))
                                + c06 * *p_tl4.add(u) + *p_tl5.add(u) + c05 * *p_tl6.add(u);
                            let wr = ((((c025 * *p_tr0.add(u) + *p_tr1.add(u)) - c07 * *p_tr2.add(u)) - c02 * *p_tr3.add(u))
                                - c06 * *p_tr4.add(u)) + *p_tr5.add(u) + c05 * *p_tr6.add(u);
                            let el = *er_l.get_unchecked(idx);
                            let er = *er_r.get_unchecked(idx);
                            let il = *in_l.get_unchecked(idx);
                            let ir = *in_r.get_unchecked(idx);

                            let (mut ol, mut or) = if dry == 0.0 {
                                (0.0, 0.0)
                            } else if dry == 1.0 {
                                (il, ir)
                            } else {
                                (il * dry, ir * dry)
                            };
                            if e_on {
                                if !e_cross {
                                    ol = el * e[0] + ol;
                                    or = er * e[1] + or;
                                } else {
                                    ol = el * e[0] + er * e[2] + ol;
                                    or = er * e[1] + el * e[3] + or;
                                }
                            }
                            if w_on {
                                if !w_cross {
                                    ol = wl * w[0] + ol;
                                    or = wr * w[1] + or;
                                } else {
                                    ol = wl * w[0] + wr * w[2] + ol;
                                    or = wr * w[1] + wl * w[3] + or;
                                }
                            }
                            peak = peak.max(wl.abs()).max(wr.abs()).max(el.abs()).max(er.abs());
                            *out_l.get_unchecked_mut(idx) = ol;
                            *out_r.get_unchecked_mut(idx) = or;
                            u += 1;
                        }
                        adv(&mut tl0, step, n9);
                        adv(&mut tl1, step, n9);
                        adv(&mut tl2, step, n10);
                        adv(&mut tl3, step, n11);
                        adv(&mut tl4, step, n5);
                        adv(&mut tl5, step, n6);
                        adv(&mut tl6, step, n7);
                        adv(&mut tr0, step, n5);
                        adv(&mut tr1, step, n5);
                        adv(&mut tr2, step, n6);
                        adv(&mut tr3, step, n7);
                        adv(&mut tr4, step, n9);
                        adv(&mut tr5, step, n10);
                        adv(&mut tr6, step, n11);
                        j += step;
                    }
                }

                for i in 0..k {
                    put(off + i, *out_l.get_unchecked(i), *out_r.get_unchecked(i));
                }

                off += k;
            }
        }

        self.line_pos = [p0, p1, p2, p3, p4, p5, p6, p7, p8, p9, p10, p11];
        self.early_w = ew;
        self.pre.w = pw;
        self.mod_a_w = maw;
        self.mod_b_w = mbw;
        self.half_a = ha;
        self.half_b = hb;
        self.lp = lp;
        self.lc_x = lc_x;
        self.lc_a = lc_a;
        self.ph = ph;
        self.depth = depth;
        self.peak = self.peak.max(peak);
        peak
    }

    /// Processes a stereo block in place.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        const QUIET: f32 = 1e-7;
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let in_quiet = left[..n].iter().all(|v| v.abs() <= QUIET) && right[..n].iter().all(|v| v.abs() <= QUIET);
        if self.asleep && in_quiet && self.ramp.is_none() && self.depth == self.c.target {
            self.advance_sleep_phase(n);
            let dry = self.c.dry;
            if dry == 0.0 {
                left[..n].fill(0.0);
                right[..n].fill(0.0);
            } else if dry != 1.0 {
                for v in &mut left[..n] { *v *= dry; }
                for v in &mut right[..n] { *v *= dry; }
            }
            return;
        }
        self.ensure_allocated();
        self.fit_predelay();
        self.asleep = false;
        if self.ramp.is_some() {
            self.quiet_frames = 0;
            for (l, r) in left[..n].iter_mut().zip(right[..n].iter_mut()) {
                (*l, *r) = self.frame(*l, *r);
            }
            return;
        }
        let lp = left.as_mut_ptr();
        let rp = right.as_mut_ptr();
        // SAFETY: `i < n <= left.len().min(right.len())`, and `get`/`put` access distinct disjoint index `i` sequentially.
        let block_peak = self.process_static_pairs(
            n,
            |i| unsafe { (*lp.add(i), *rp.add(i)) },
            |i, ol, or| unsafe {
                *lp.add(i) = ol;
                *rp.add(i) = or;
            },
        );
        if in_quiet && block_peak < QUIET && self.depth == self.c.target {
            self.quiet_frames = self.quiet_frames.saturating_add(n);
            if self.quiet_frames >= self.min_flush_frames() {
                self.sleep_drain();
            }
        } else {
            self.quiet_frames = 0;
        }
    }

    /// Runs `frames` samples of silence through the reverb (what FL processes after loading, before the song).
    pub fn preroll(&mut self, frames: usize) {
        if self.asleep && self.ramp.is_none() && self.depth == self.c.target {
            self.advance_sleep_phase(frames);
            return;
        }
        let mut a = vec![0.0f32; 2048];
        let mut b = vec![0.0f32; 2048];
        let mut left = frames;
        while left > 0 {
            let n = left.min(2048);
            a[..n].fill(0.0);
            b[..n].fill(0.0);
            self.process(&mut a[..n], &mut b[..n]);
            left -= n;
        }
    }
}

/// A tank half's input stage: bass shelf, damping and the modulated delay.
#[inline]
#[allow(clippy::too_many_arguments)]
fn half(h: &mut Half, x: f32, pre: f32, c: &Coefs, md: &mut [f32], mw: &mut usize, n: usize, f: f32) -> f32 {
    let s = (x - h.s) * c.shelf + h.x;
    h.x = x;
    h.s = s;
    let y = (((s + x) * c.shelf_gain + x + pre) - h.d) * c.damping + h.d;
    h.d = y;
    hist_push(md, mw, y);
    f * hist_ago(md, *mw, n + 1) + (1.0 - f) * hist_ago(md, *mw, n)
}

/// Unmodulated tank half (`n == 0`, `f == 0`): pushes `y` to keep history coherent if modulation turns on later, and returns `y` directly.
#[inline]
fn half_unmod(h: &mut Half, x: f32, pre: f32, c: &Coefs, md: &mut [f32], mw: &mut usize) -> f32 {
    let s = (x - h.s) * c.shelf + h.x;
    h.x = x;
    h.s = s;
    let y = (((s + x) * c.shelf_gain + x + pre) - h.d) * c.damping + h.d;
    h.d = y;
    hist_push(md, mw, y);
    y
}

/// Adds a signal pair through a matrix `(LL, RR, RL, LR)`.
#[inline]
fn mix(ol: &mut f32, or: &mut f32, xl: f32, xr: f32, m: &[f32; 4]) {
    if m[2] == 0.0 && m[3] == 0.0 {
        if m[0] == 0.0 && m[1] == 0.0 {
            return;
        }
        *ol = xl * m[0] + *ol;
        *or = xr * m[1] + *or;
    } else {
        *ol = xl * m[0] + xr * m[2] + *ol;
        *or = xr * m[1] + xl * m[3] + *or;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn diffusers_step_avx2(
    pin: *const f32,
    pb0: *mut f32,
    pb1: *mut f32,
    pb2: *mut f32,
    pb3: *mut f32,
    pei: *mut f32,
    ppi: *mut f32,
    df: f32,
    step: usize,
) -> usize {
    use std::arch::x86_64::*;
    unsafe {
        let vdf = _mm256_set1_ps(df);
        let mut u = 0;
        while u + 8 <= step {
            let x = _mm256_loadu_ps(pin.add(u));
            let b0 = _mm256_loadu_ps(pb0.add(u));
            let y0 = _mm256_sub_ps(b0, _mm256_mul_ps(vdf, x));
            _mm256_storeu_ps(pb0.add(u), _mm256_add_ps(_mm256_mul_ps(vdf, y0), x));
            _mm256_storeu_ps(pei.add(u), y0);

            let b1 = _mm256_loadu_ps(pb1.add(u));
            let y1 = _mm256_sub_ps(b1, _mm256_mul_ps(vdf, y0));
            _mm256_storeu_ps(pb1.add(u), _mm256_add_ps(_mm256_mul_ps(vdf, y1), y0));

            let b2 = _mm256_loadu_ps(pb2.add(u));
            let y2 = _mm256_sub_ps(b2, _mm256_mul_ps(vdf, y1));
            _mm256_storeu_ps(pb2.add(u), _mm256_add_ps(_mm256_mul_ps(vdf, y2), y1));

            let b3 = _mm256_loadu_ps(pb3.add(u));
            let y3 = _mm256_sub_ps(b3, _mm256_mul_ps(vdf, y2));
            _mm256_storeu_ps(pb3.add(u), _mm256_add_ps(_mm256_mul_ps(vdf, y3), y2));
            _mm256_storeu_ps(ppi.add(u), y3);

            u += 8;
        }
        u
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn tank_half_step_avx2(
    py: *const f32,
    pb0: *mut f32,
    pb1: *mut f32,
    pb2: *mut f32,
    pb3: *mut f32,
    t0: f32,
    t1: f32,
    decay: f32,
    step: usize,
) -> usize {
    use std::arch::x86_64::*;
    unsafe {
        let vt0 = _mm256_set1_ps(t0);
        let vt1 = _mm256_set1_ps(t1);
        let vdec = _mm256_set1_ps(decay);
        let mut u = 0;
        while u + 8 <= step {
            let y = _mm256_loadu_ps(py.add(u));
            let b0 = _mm256_loadu_ps(pb0.add(u));
            let y0 = _mm256_sub_ps(b0, _mm256_mul_ps(vt0, y));
            _mm256_storeu_ps(pb0.add(u), _mm256_add_ps(_mm256_mul_ps(vt0, y0), y));

            let b1 = _mm256_loadu_ps(pb1.add(u));
            let y1 = _mm256_mul_ps(b1, vdec);
            _mm256_storeu_ps(pb1.add(u), y0);

            let b2 = _mm256_loadu_ps(pb2.add(u));
            let y2 = _mm256_sub_ps(b2, _mm256_mul_ps(vt1, y1));
            _mm256_storeu_ps(pb2.add(u), _mm256_add_ps(_mm256_mul_ps(vt1, y2), y1));
            _mm256_storeu_ps(pb3.add(u), y2);

            u += 8;
        }
        u
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_taps_step_avx2(
    tl: [*const f32; 7],
    tr: [*const f32; 7],
    er_l: *const f32,
    er_r: *const f32,
    in_l: *const f32,
    in_r: *const f32,
    out_l: *mut f32,
    out_r: *mut f32,
    coefs: [f32; 5],
    dry: f32,
    e: [f32; 4],
    w: [f32; 4],
    e_on: bool,
    e_cross: bool,
    w_on: bool,
    w_cross: bool,
    mut peak: f32,
    step: usize,
) -> (usize, f32) {
    use std::arch::x86_64::*;
    unsafe {
        let vc025 = _mm256_set1_ps(coefs[0]);
        let vc07 = _mm256_set1_ps(coefs[1]);
        let vc02 = _mm256_set1_ps(coefs[2]);
        let vc06 = _mm256_set1_ps(coefs[3]);
        let vc05 = _mm256_set1_ps(coefs[4]);
        let vdry = _mm256_set1_ps(dry);
        let ve0 = _mm256_set1_ps(e[0]);
        let ve1 = _mm256_set1_ps(e[1]);
        let ve2 = _mm256_set1_ps(e[2]);
        let ve3 = _mm256_set1_ps(e[3]);
        let vw0 = _mm256_set1_ps(w[0]);
        let vw1 = _mm256_set1_ps(w[1]);
        let vw2 = _mm256_set1_ps(w[2]);
        let vw3 = _mm256_set1_ps(w[3]);
        let abs_mask = _mm256_set1_ps(-0.0);
        let mut vpeak = _mm256_set1_ps(peak);
        let dry_zero = dry == 0.0;
        let dry_one = dry == 1.0;

        let mut u = 0;
        while u + 8 <= step {
            let mut wl = _mm256_sub_ps(
                _mm256_loadu_ps(tl[0].add(u)),
                _mm256_mul_ps(vc025, _mm256_loadu_ps(tl[1].add(u))),
            );
            wl = _mm256_sub_ps(wl, _mm256_mul_ps(vc07, _mm256_loadu_ps(tl[2].add(u))));
            wl = _mm256_sub_ps(wl, _mm256_mul_ps(vc02, _mm256_loadu_ps(tl[3].add(u))));
            wl = _mm256_add_ps(wl, _mm256_mul_ps(vc06, _mm256_loadu_ps(tl[4].add(u))));
            wl = _mm256_add_ps(wl, _mm256_loadu_ps(tl[5].add(u)));
            wl = _mm256_add_ps(wl, _mm256_mul_ps(vc05, _mm256_loadu_ps(tl[6].add(u))));

            let mut wr = _mm256_add_ps(
                _mm256_mul_ps(vc025, _mm256_loadu_ps(tr[0].add(u))),
                _mm256_loadu_ps(tr[1].add(u)),
            );
            wr = _mm256_sub_ps(wr, _mm256_mul_ps(vc07, _mm256_loadu_ps(tr[2].add(u))));
            wr = _mm256_sub_ps(wr, _mm256_mul_ps(vc02, _mm256_loadu_ps(tr[3].add(u))));
            wr = _mm256_sub_ps(wr, _mm256_mul_ps(vc06, _mm256_loadu_ps(tr[4].add(u))));
            wr = _mm256_add_ps(wr, _mm256_loadu_ps(tr[5].add(u)));
            wr = _mm256_add_ps(wr, _mm256_mul_ps(vc05, _mm256_loadu_ps(tr[6].add(u))));

            let el = _mm256_loadu_ps(er_l.add(u));
            let er = _mm256_loadu_ps(er_r.add(u));

            let (mut ol, mut or) = if dry_zero {
                (_mm256_setzero_ps(), _mm256_setzero_ps())
            } else if dry_one {
                (_mm256_loadu_ps(in_l.add(u)), _mm256_loadu_ps(in_r.add(u)))
            } else {
                (
                    _mm256_mul_ps(_mm256_loadu_ps(in_l.add(u)), vdry),
                    _mm256_mul_ps(_mm256_loadu_ps(in_r.add(u)), vdry),
                )
            };

            if e_on {
                if !e_cross {
                    ol = _mm256_add_ps(_mm256_mul_ps(el, ve0), ol);
                    or = _mm256_add_ps(_mm256_mul_ps(er, ve1), or);
                } else {
                    ol = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(el, ve0), _mm256_mul_ps(er, ve2)), ol);
                    or = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(er, ve1), _mm256_mul_ps(el, ve3)), or);
                }
            }
            if w_on {
                if !w_cross {
                    ol = _mm256_add_ps(_mm256_mul_ps(wl, vw0), ol);
                    or = _mm256_add_ps(_mm256_mul_ps(wr, vw1), or);
                } else {
                    ol = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(wl, vw0), _mm256_mul_ps(wr, vw2)), ol);
                    or = _mm256_add_ps(_mm256_add_ps(_mm256_mul_ps(wr, vw1), _mm256_mul_ps(wl, vw3)), or);
                }
            }

            let m0 = _mm256_max_ps(_mm256_andnot_ps(abs_mask, wl), _mm256_andnot_ps(abs_mask, wr));
            let m1 = _mm256_max_ps(_mm256_andnot_ps(abs_mask, el), _mm256_andnot_ps(abs_mask, er));
            vpeak = _mm256_max_ps(vpeak, _mm256_max_ps(m0, m1));

            _mm256_storeu_ps(out_l.add(u), ol);
            _mm256_storeu_ps(out_r.add(u), or);
            u += 8;
        }

        let mut tmp = [0.0f32; 8];
        _mm256_storeu_ps(tmp.as_mut_ptr(), vpeak);
        for v in tmp {
            peak = peak.max(v);
        }
        (u, peak)
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::too_many_arguments)]
unsafe fn diffusers_step_neon(
    pin: *const f32,
    pb0: *mut f32,
    pb1: *mut f32,
    pb2: *mut f32,
    pb3: *mut f32,
    pei: *mut f32,
    ppi: *mut f32,
    df: f32,
    step: usize,
) -> usize {
    use std::arch::aarch64::*;
    unsafe {
        let vdf = vdupq_n_f32(df);
        let mut u = 0;
        while u + 4 <= step {
            let x = vld1q_f32(pin.add(u));
            let b0 = vld1q_f32(pb0.add(u));
            let y0 = vsubq_f32(b0, vmulq_f32(vdf, x));
            vst1q_f32(pb0.add(u), vaddq_f32(vmulq_f32(vdf, y0), x));
            vst1q_f32(pei.add(u), y0);

            let b1 = vld1q_f32(pb1.add(u));
            let y1 = vsubq_f32(b1, vmulq_f32(vdf, y0));
            vst1q_f32(pb1.add(u), vaddq_f32(vmulq_f32(vdf, y1), y0));

            let b2 = vld1q_f32(pb2.add(u));
            let y2 = vsubq_f32(b2, vmulq_f32(vdf, y1));
            vst1q_f32(pb2.add(u), vaddq_f32(vmulq_f32(vdf, y2), y1));

            let b3 = vld1q_f32(pb3.add(u));
            let y3 = vsubq_f32(b3, vmulq_f32(vdf, y2));
            vst1q_f32(pb3.add(u), vaddq_f32(vmulq_f32(vdf, y3), y2));
            vst1q_f32(ppi.add(u), y3);

            u += 4;
        }
        u
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::too_many_arguments)]
unsafe fn tank_half_step_neon(
    py: *const f32,
    pb0: *mut f32,
    pb1: *mut f32,
    pb2: *mut f32,
    pb3: *mut f32,
    t0: f32,
    t1: f32,
    decay: f32,
    step: usize,
) -> usize {
    use std::arch::aarch64::*;
    unsafe {
        let vt0 = vdupq_n_f32(t0);
        let vt1 = vdupq_n_f32(t1);
        let vdec = vdupq_n_f32(decay);
        let mut u = 0;
        while u + 4 <= step {
            let y = vld1q_f32(py.add(u));
            let b0 = vld1q_f32(pb0.add(u));
            let y0 = vsubq_f32(b0, vmulq_f32(vt0, y));
            vst1q_f32(pb0.add(u), vaddq_f32(vmulq_f32(vt0, y0), y));

            let b1 = vld1q_f32(pb1.add(u));
            let y1 = vmulq_f32(b1, vdec);
            vst1q_f32(pb1.add(u), y0);

            let b2 = vld1q_f32(pb2.add(u));
            let y2 = vsubq_f32(b2, vmulq_f32(vt1, y1));
            vst1q_f32(pb2.add(u), vaddq_f32(vmulq_f32(vt1, y2), y1));
            vst1q_f32(pb3.add(u), y2);

            u += 4;
        }
        u
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_taps_step_neon(
    tl: [*const f32; 7],
    tr: [*const f32; 7],
    er_l: *const f32,
    er_r: *const f32,
    in_l: *const f32,
    in_r: *const f32,
    out_l: *mut f32,
    out_r: *mut f32,
    coefs: [f32; 5],
    dry: f32,
    e: [f32; 4],
    w: [f32; 4],
    e_on: bool,
    e_cross: bool,
    w_on: bool,
    w_cross: bool,
    mut peak: f32,
    step: usize,
) -> (usize, f32) {
    use std::arch::aarch64::*;
    unsafe {
        let vc025 = vdupq_n_f32(coefs[0]);
        let vc07 = vdupq_n_f32(coefs[1]);
        let vc02 = vdupq_n_f32(coefs[2]);
        let vc06 = vdupq_n_f32(coefs[3]);
        let vc05 = vdupq_n_f32(coefs[4]);
        let vdry = vdupq_n_f32(dry);
        let ve0 = vdupq_n_f32(e[0]);
        let ve1 = vdupq_n_f32(e[1]);
        let ve2 = vdupq_n_f32(e[2]);
        let ve3 = vdupq_n_f32(e[3]);
        let vw0 = vdupq_n_f32(w[0]);
        let vw1 = vdupq_n_f32(w[1]);
        let vw2 = vdupq_n_f32(w[2]);
        let vw3 = vdupq_n_f32(w[3]);
        let mut vpeak = vdupq_n_f32(peak);
        let dry_zero = dry == 0.0;
        let dry_one = dry == 1.0;

        let mut u = 0;
        while u + 4 <= step {
            let mut wl = vsubq_f32(vld1q_f32(tl[0].add(u)), vmulq_f32(vc025, vld1q_f32(tl[1].add(u))));
            wl = vsubq_f32(wl, vmulq_f32(vc07, vld1q_f32(tl[2].add(u))));
            wl = vsubq_f32(wl, vmulq_f32(vc02, vld1q_f32(tl[3].add(u))));
            wl = vaddq_f32(wl, vmulq_f32(vc06, vld1q_f32(tl[4].add(u))));
            wl = vaddq_f32(wl, vld1q_f32(tl[5].add(u)));
            wl = vaddq_f32(wl, vmulq_f32(vc05, vld1q_f32(tl[6].add(u))));

            let mut wr = vaddq_f32(vmulq_f32(vc025, vld1q_f32(tr[0].add(u))), vld1q_f32(tr[1].add(u)));
            wr = vsubq_f32(wr, vmulq_f32(vc07, vld1q_f32(tr[2].add(u))));
            wr = vsubq_f32(wr, vmulq_f32(vc02, vld1q_f32(tr[3].add(u))));
            wr = vsubq_f32(wr, vmulq_f32(vc06, vld1q_f32(tr[4].add(u))));
            wr = vaddq_f32(wr, vld1q_f32(tr[5].add(u)));
            wr = vaddq_f32(wr, vmulq_f32(vc05, vld1q_f32(tr[6].add(u))));

            let el = vld1q_f32(er_l.add(u));
            let er = vld1q_f32(er_r.add(u));

            let (mut ol, mut or) = if dry_zero {
                (vdupq_n_f32(0.0), vdupq_n_f32(0.0))
            } else if dry_one {
                (vld1q_f32(in_l.add(u)), vld1q_f32(in_r.add(u)))
            } else {
                (vmulq_f32(vld1q_f32(in_l.add(u)), vdry), vmulq_f32(vld1q_f32(in_r.add(u)), vdry))
            };

            if e_on {
                if !e_cross {
                    ol = vaddq_f32(vmulq_f32(el, ve0), ol);
                    or = vaddq_f32(vmulq_f32(er, ve1), or);
                } else {
                    ol = vaddq_f32(vaddq_f32(vmulq_f32(el, ve0), vmulq_f32(er, ve2)), ol);
                    or = vaddq_f32(vaddq_f32(vmulq_f32(er, ve1), vmulq_f32(el, ve3)), or);
                }
            }
            if w_on {
                if !w_cross {
                    ol = vaddq_f32(vmulq_f32(wl, vw0), ol);
                    or = vaddq_f32(vmulq_f32(wr, vw1), or);
                } else {
                    ol = vaddq_f32(vaddq_f32(vmulq_f32(wl, vw0), vmulq_f32(wr, vw2)), ol);
                    or = vaddq_f32(vaddq_f32(vmulq_f32(wr, vw1), vmulq_f32(wl, vw3)), or);
                }
            }

            let m0 = vmaxq_f32(vabsq_f32(wl), vabsq_f32(wr));
            let m1 = vmaxq_f32(vabsq_f32(el), vabsq_f32(er));
            vpeak = vmaxq_f32(vpeak, vmaxq_f32(m0, m1));

            vst1q_f32(out_l.add(u), ol);
            vst1q_f32(out_r.add(u), or);
            u += 4;
        }

        let mut tmp = [0.0f32; 4];
        vst1q_f32(tmp.as_mut_ptr(), vpeak);
        for v in tmp {
            peak = peak.max(v);
        }
        (u, peak)
    }
}

impl Effect for Reverb {
    fn process(&mut self, buf: &mut [f32]) {
        const QUIET: f32 = 1e-7;
        let n = buf.len() / 2;
        if n == 0 {
            return;
        }
        let in_quiet = buf[..2 * n].iter().all(|v| v.abs() <= QUIET);
        if self.asleep && in_quiet && self.ramp.is_none() && self.depth == self.c.target {
            self.advance_sleep_phase(n);
            let dry = self.c.dry;
            if dry == 0.0 {
                buf[..2 * n].fill(0.0);
            } else if dry != 1.0 {
                for v in &mut buf[..2 * n] { *v *= dry; }
            }
            return;
        }
        self.ensure_allocated();
        self.fit_predelay();
        self.asleep = false;
        if self.ramp.is_some() {
            self.quiet_frames = 0;
            for f in buf.chunks_exact_mut(2) {
                (f[0], f[1]) = self.frame(f[0], f[1]);
            }
            return;
        }
        let bp = buf.as_mut_ptr();
        // SAFETY: `2 * i + 1 < buf.len()` for all `i < n`.
        let block_peak = self.process_static_pairs(
            n,
            |i| unsafe { (*bp.add(2 * i), *bp.add(2 * i + 1)) },
            |i, ol, or| unsafe {
                *bp.add(2 * i) = ol;
                *bp.add(2 * i + 1) = or;
            },
        );
        if in_quiet && block_peak < QUIET && self.depth == self.c.target {
            self.quiet_frames = self.quiet_frames.saturating_add(n);
            if self.quiet_frames >= self.min_flush_frames() {
                self.sleep_drain();
            }
        } else {
            self.quiet_frames = 0;
        }
    }

    fn reset(&mut self) {
        self.clear();
    }

    fn set_tempo(&mut self, bpm: f64) {
        Reverb::set_tempo(self, bpm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_of_every_version_load() {
        let s = Settings { knobs: [33, 21, 27, 90, 100, 45, 31, 150, 298, 0, 128, 128, 90, 700, 20], tempo_sync: true, mid_side: true };
        let b = s.to_state();
        assert_eq!(b.len(), STATE_LEN);
        assert_eq!(Settings::from_state(&b), Some(s));
        // Version 10000: thirteen knobs, no modulation.
        let mut old = 10000i32.to_le_bytes().to_vec();
        for v in &s.knobs[..13] {
            old.extend_from_slice(&v.to_le_bytes());
        }
        old.extend_from_slice(&[0, 1]);
        let o = Settings::from_state(&old).unwrap();
        assert_eq!((o.knobs[MOD_SPEED], o.knobs[MOD_DEPTH], o.tempo_sync, o.mid_side), (684, 0, false, true));
        // A factory preset (no version, one byte).
        let mut p = Vec::new();
        for v in [400, 60, 31, 60, 65, 23, 37, 70, 330, 0, 128, 128, 102] {
            p.extend_from_slice(&i32::to_le_bytes(v));
        }
        p.push(0);
        let v = Settings::from_state(&p).unwrap();
        assert_eq!(v.knobs[LOW_CUT], 400);
        assert_eq!(v.knobs[WET], 102);
        assert!(!v.tempo_sync && !v.mid_side);
    }

    #[test]
    fn line_geometry_follows_the_room() {
        let g = Geometry::new(100, 20000);
        assert_eq!(g.lengths, LINES.map(|v| v as usize));
        assert_eq!(g.taps_l[0], (9, 266));
        let g = Geometry::new(50, 44100);
        // scale = 65 * 44100 / 115 = 24926
        assert_eq!(g.lengths[0], 24926 * 142 / 20000);
        // The early side with the smaller offset gets exactly 0.36.
        assert!(g.early.0 > g.early.1);
        assert_eq!(g.early.3, 0.36f32);
    }

    #[test]
    fn levels_follow_the_slider_law() {
        assert_eq!(slider(1.0), 1.0);
        assert_eq!(slider(0.0), 0.0);
        assert!((slider(0.5) - 0.2317).abs() < 1e-3);
        let m = matrix(0.5, 0, false);
        assert_eq!(m, [0.5, 0.5, 0.0, 0.0]);
        let m = matrix(0.5, 0, true);
        assert_eq!(m, [0.5, -0.5, 0.0, -0.0]);
        let m = matrix(0.5, -64, false);
        assert!(m[2] < 0.0 && m[0] > 0.5);
        let m = matrix(0.5, 64, false);
        assert!((m[0] - m[2]).abs() < 1e-6, "fully merged: the cross terms equal the direct ones");
        // The pan's cosine and sine stay double: FL's entries at wet 50 %, half merged and fully separated (fitted to
        // its renders).
        let v = slider(0.5);
        let m = matrix(v, 32, false);
        assert_eq!((m[0].to_bits(), m[2].to_bits()), (0x3e48_91cd, 0x3d12_9c8c));
        assert_eq!(matrix(v, -64, false)[0], v * 1.5);
    }

    #[test]
    fn the_output_does_not_depend_on_this_samples_input() {
        let mut a = Reverb::new(44100, Settings::default(), 120.0);
        let mut b = Reverb::new(44100, Settings { knobs: { let mut k = DEFAULTS; k[DRY] = 0; k }, ..Settings::default() }, 120.0);
        let _ = &mut a;
        let mut l = vec![1.0f32];
        let mut r = vec![0.5f32];
        b.process(&mut l, &mut r);
        assert_eq!((l[0], r[0]), (0.0, 0.0));
        // and later samples do hear it
        let mut l = vec![0.0f32; 8000];
        let mut r = vec![0.0f32; 8000];
        b.process(&mut l, &mut r);
        assert!(l.iter().any(|v| v.abs() > 1e-6));
    }

    #[test]
    fn a_tail_decays() {
        let mut rv = Reverb::new(44100, Settings::default(), 120.0);
        let mut l = vec![0.0f32; 44100 * 4];
        let mut r = vec![0.0f32; 44100 * 4];
        l[0] = 1.0;
        r[0] = 1.0;
        rv.process(&mut l, &mut r);
        let e = |a: usize, b: usize| l[a..b].iter().map(|v| v * v).sum::<f32>();
        let first = e(4410, 22050);
        let last = e(22050 * 6, 22050 * 7);
        assert!(first > 0.0 && last < first * 0.01, "{first} {last}");
    }

    #[test]
    fn pre_delay_counts_steps() {
        assert_eq!(predelay_samples(0, false, 44100, 120.0), 1);
        assert_eq!(predelay_samples(384, false, 44100, 120.0), 44100);
        // 192 steps = one beat: 0.5 s at 120 BPM.
        assert_eq!(predelay_samples(192, true, 44100, 120.0), 22050);
    }
}
