// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's stereo delay (a recreation of FL's Fruity Delay 3 mixer effect), configured from its saved state.
//!
//! A delay line with feedback in four types (mono, true stereo, ping pong, off). The feedback path runs through a 10 Hz
//! high pass, a state-variable filter, a shaper (sample-rate and bit reduction, then a saturator or a limiter) and a
//! diffusion all-pass. Delay times follow the tempo when synced and glide or crossfade when they change; an LFO sways
//! the delay time and the filter's cutoff; a one-pole colour filter tints the echoes.
//!
// spec: plugins/fruity-delay-3.md, plugins/lemon-delay.md

use super::Effect;

/// The settings, in the saved state's order.
pub const PARAMS: usize = 26;
pub const INPUT: usize = 0;
pub const TYPE: usize = 1;
pub const SYNC: usize = 2;
pub const KEEP_PITCH: usize = 3;
pub const TIME: usize = 4;
pub const OFFSET: usize = 5;
pub const SMOOTH: usize = 6;
pub const SPREAD: usize = 7;
pub const MOD_RATE: usize = 8;
pub const MOD_TIME: usize = 9;
pub const MOD_CUTOFF: usize = 10;
pub const DIFF_LEVEL: usize = 11;
pub const DIFF_SPREAD: usize = 12;
pub const DIST_TYPE: usize = 13;
pub const FEEDBACK: usize = 14;
pub const FILTER: usize = 15;
pub const CUTOFF: usize = 16;
pub const RESONANCE: usize = 17;
pub const DRIVE: usize = 18;
pub const HARDNESS: usize = 19;
pub const SYMMETRY: usize = 20;
pub const RATE_RED: usize = 21;
pub const BITS: usize = 22;
pub const WET: usize = 23;
pub const TONE: usize = 24;
pub const DRY: usize = 25;

/// The settings' ranges (stored values are kept as they are; their normalised values are clamped).
pub const RANGES: [(i32, i32); PARAMS] = [
    (0, 6000),
    (0, 3),
    (0, 1),
    (0, 1),
    (1, 768),
    (0, 6000),
    (0, 1000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 1),
    (0, 6000),
    (0, 3),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 6000),
    (0, 60000),
    (0, 6000),
    (0, 6000),
    (-3000, 3000),
    (0, 6000),
];

/// A new instance without a state.
pub const DEFAULTS: [i32; PARAMS] =
    [6000, 0, 0, 0, 80, 3000, 500, 6000, 3000, 0, 0, 0, 3000, 0, 3000, 0, 3000, 3000, 0, 0, 0, 60000, 6000, 6000, 0, 6000];

/// Delay types.
pub const MONO: i32 = 0;
pub const TRUE_STEREO: i32 = 1;
pub const PING_PONG: i32 = 2;
pub const OFF: i32 = 3;

/// Filter modes.
pub const LOW_PASS: i32 = 0;
pub const HIGH_PASS: i32 = 1;
pub const BAND_PASS: i32 = 2;
pub const FILTER_OFF: i32 = 3;

/// The saved state: the version, then the 26 settings.
pub const VERSION: i32 = 1;
pub const STATE_LEN: usize = 108;

/// The settings that move to a new value in steps (the others take effect at once).
const SMOOTHED: [bool; PARAMS] = {
    let mut s = [false; PARAMS];
    let list = [INPUT, SPREAD, MOD_CUTOFF, DIFF_LEVEL, FEEDBACK, CUTOFF, RESONANCE, DRIVE, HARDNESS, SYMMETRY, RATE_RED, BITS, WET, TONE, DRY];
    let mut i = 0;
    while i < list.len() {
        s[list[i]] = true;
        i += 1;
    }
    s
};

/// The filter's and the colour's corner tables (Hz).
pub const LP: [f32; 5] = [270.0, 480.0, 1300.0, 7000.0, 22000.0];
pub const HP: [f32; 5] = [20.0, 90.0, 400.0, 1300.0, 4200.0];
/// The LFO's periods (s) over its speed.
pub const LFO_PERIODS: [f32; 8] = [8.872, 3.808, 1.833, 0.878, 0.398, 0.15, 0.05, 0.0];

/// Silence FL runs through a slot before the song (device buffers of 2048 frames; FL's count varies from 4 to 7).
pub const PREROLL: usize = 4 * 2048;

/// Everything the saved state says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Settings {
    pub v: [i32; PARAMS],
}

impl Default for Settings {
    fn default() -> Self {
        Settings { v: DEFAULTS }
    }
}

fn int_at(b: &[u8], at: usize) -> Option<i32> {
    b.get(at..at + 4).map(|s| i32::from_le_bytes(s.try_into().unwrap()))
}

impl Settings {
    /// A saved state of version 1 (0 reads as 1). Versions 2 and up are not read.
    pub fn from_state(b: &[u8]) -> Option<Settings> {
        let version = int_at(b, 0)?;
        if version >= 2 || b.len() < STATE_LEN {
            return None;
        }
        let mut v = [0; PARAMS];
        for (k, x) in v.iter_mut().enumerate() {
            *x = int_at(b, 4 + 4 * k)?;
        }
        Some(Settings { v })
    }

    /// The saved state (108 bytes, version 1).
    pub fn to_state(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(STATE_LEN);
        b.extend_from_slice(&VERSION.to_le_bytes());
        for v in self.v {
            b.extend_from_slice(&v.to_le_bytes());
        }
        b
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Laws (also used by the editor's value texts)

/// Setting `k`'s normalised value for stored value `v`.
pub fn norm(k: usize, v: i32) -> f32 {
    if matches!(k, SYNC | KEEP_PITCH | DIST_TYPE) {
        return v as f32;
    }
    let (min, max) = RANGES[k];
    let r = 1.0 / f64::from(max - min);
    ((f64::from(v) - f64::from(min)) * r).clamp(0.0, 1.0) as f32
}

/// A four-position switch (type, filter mode) from its normalised value.
pub fn four_way(x: f32) -> i32 {
    (3.0 * f64::from(x) + 0.5).trunc() as i32
}

/// `(1 - u) T[i] + u T[i + 1]`, `i = Trunc(a)`.
pub fn lookup(t: &[f32], a: f32) -> f32 {
    let i = (a.trunc().max(0.0) as usize).min(t.len() - 2);
    let u = a - i as f32;
    (1.0 - u) * t[i] + u * t[i + 1]
}

/// The delay time in seconds for the Time setting's normalised value.
pub fn delay_seconds(x: f32, sync: bool, bpm: f64) -> f64 {
    if sync {
        let beats = sync_steps(x) as f32 / 192.0;
        f64::from(beats) * (1.0 / (bpm / 60.0))
    } else {
        let u = f64::from(x) * 0.94 + 0.06;
        ((u * u * u - 0.000216) * 1.0002160466660799) * 0.999 + 0.001
    }
}

/// The synced time in 1/192 beat steps (1..768).
pub fn sync_steps(x: f32) -> i32 {
    (767.0 * f64::from(x) + 0.5).trunc() as i32 + 1
}

/// The LFO's period (s) for a speed `s` (the setting's x times 0.99 in the sound).
pub fn lfo_period(s: f32) -> f32 {
    let a = s * 5.999_400_1;
    let i = (a.trunc().max(0.0) as usize).min(LFO_PERIODS.len() - 2);
    let u = a - i as f32;
    (1.0 - u) * LFO_PERIODS[i] + u * LFO_PERIODS[i + 1]
}

/// The rate reduction's hold period in frames at 44.1 kHz for an amount `t` (0..1).
pub fn hold_period(t: f32) -> f32 {
    let t = t * 127.0;
    ((((t * 0.0002) * t) * t - (t * 0.0171) * t) + t * 0.7435) + 1.0
}

/// The bit reduction's `1 - x`.
fn one_minus(x: f32) -> f32 {
    (1.0 - f64::from(x)) as f32
}

/// The bit reduction's resolution in bits (`steps = 2^bits`); 0 = off.
pub fn bits(x: f32) -> f32 {
    if x >= 1.0 {
        return 0.0;
    }
    let t = one_minus(x);
    let b = t * t;
    let q = b.sqrt().sqrt();
    (1.0 - q) * 14.0 + 2.0
}

/// `10^(db / 20)`, the division in single.
fn pow10_20(db: f32) -> f32 {
    10f64.powf(f64::from(db / 20.0)) as f32
}

// ---------------------------------------------------------------------------------------------------------------
// Building blocks

/// Flush to zero: the original runs with denormals off.
#[inline(always)]
fn ftz(x: f32) -> f32 {
    if x.abs() < f32::MIN_POSITIVE { 0.0 } else { x }
}

/// A ring read at fractional delays, allocated lazily to exact needed size (rounded to 64 floats) and grown geometrically.
#[derive(Clone, Default)]
struct Ring {
    buf: Vec<f32>,
    pos: usize,
}

impl Ring {
    fn empty() -> Ring {
        Ring { buf: Vec::new(), pos: 0 }
    }
    #[inline]
    fn ensure(&mut self, needed: usize, max_len: usize) {
        let min_want = (needed + 4).next_multiple_of(64).clamp(64, max_len);
        let old_len = self.buf.len();
        if old_len >= min_want {
            return;
        }
        let want = if old_len == 0 {
            min_want
        } else {
            (old_len * 2).max(min_want).min(max_len)
        };
        let mut next = vec![0.0f32; want];
        if old_len > 0 {
            let tail = old_len - self.pos;
            next[..tail].copy_from_slice(&self.buf[self.pos..old_len]);
            next[tail..old_len].copy_from_slice(&self.buf[..self.pos]);
            self.pos = old_len;
        }
        self.buf = next;
    }
    #[inline(always)]
    fn read(&self, d: f32) -> f32 {
        let len = self.buf.len();
        if len == 0 {
            return 0.0;
        }
        let ju = if d > 0.0 { d as usize } else { 0 };
        let f = d - ju as f32;
        let s0 = if ju < len {
            let idx = if self.pos >= ju { self.pos - ju } else { self.pos + len - ju };
            self.buf[idx]
        } else {
            0.0
        };
        let s1 = if ju + 1 < len {
            let idx = if self.pos >= ju + 1 { self.pos - (ju + 1) } else { self.pos + len - (ju + 1) };
            self.buf[idx]
        } else {
            0.0
        };
        (1.0 - f) * s0 + f * s1
    }
    #[inline(always)]
    fn write(&mut self, v: f32, needed: usize, max_len: usize) {
        let v = ftz(v);
        if self.buf.is_empty() {
            if v == 0.0 {
                return;
            }
            self.ensure(needed, max_len);
        } else if needed + 4 > self.buf.len() && self.buf.len() < max_len {
            self.ensure(needed, max_len);
        }
        let len = self.buf.len();
        self.buf[self.pos] = v;
        self.pos += 1;
        if self.pos == len {
            self.pos = 0;
        }
    }
    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }
    fn release(&mut self) {
        self.buf = Vec::new();
        self.pos = 0;
    }
}

/// `b0 x + b1 x1 + a1 y1`.
#[derive(Clone, Copy, Debug, Default)]
struct OnePole {
    b0: f32,
    b1: f32,
    a1: f32,
    x1: f32,
    y1: f32,
}

impl OnePole {
    #[inline(always)]
    fn run(&mut self, x: f32) -> f32 {
        let y = ftz((self.b0 * x + self.b1 * self.x1) + self.a1 * self.y1);
        self.x1 = x;
        self.y1 = y;
        y
    }
    #[inline(always)]
    fn is_flat(&self) -> bool {
        self.b0 == 1.0 && self.b1 == 0.0 && self.a1 == 0.0
    }
    fn clear(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
}

/// The feedback high pass: 10 Hz, always designed for 44100 Hz.
fn high_pass_10hz() -> OnePole {
    let w = (1.0f64 / 44100.0) as f32 * std::f32::consts::PI;
    let t = (f64::from(w) * 10.0).tan() as f32;
    let b0 = 1.0 / (t + 1.0);
    OnePole { b0, b1: -b0, a1: -(t - 1.0) / (t + 1.0), ..OnePole::default() }
}

/// The state-variable filter's coefficients.
#[derive(Clone, Copy, Debug, Default)]
struct SvfCoefs {
    a1: f32,
    a2: f32,
    a3: f32,
    m: [f32; 3],
    off: bool,
}

#[derive(Clone, Copy, Debug, Default)]
struct Svf {
    c1: f32,
    c2: f32,
}

impl Svf {
    #[inline(always)]
    fn run(&mut self, x: f32, k: &SvfCoefs) -> f32 {
        if k.off {
            return x;
        }
        let v3 = x - self.c2;
        let v1 = self.c1 * k.a1 + k.a2 * v3;
        let v2 = (self.c1 * k.a2 + self.c2) + v3 * k.a3;
        self.c1 = ftz((v1 + v1) - self.c1);
        self.c2 = ftz((v2 + v2) - self.c2);
        (v1 * k.m[1] + x * k.m[0]) + v2 * k.m[2]
    }
}

/// The saturator's numbers for one side of zero.
#[derive(Clone, Copy, Debug, Default)]
struct Side {
    knee: f32,
    span: f32,
    curve: f32,
}

impl Side {
    fn new(level: f32, hardness: f32) -> Side {
        let knee = level * hardness;
        let r = (level - knee).max(1e-11);
        Side { knee, span: r + r, curve: 0.25 / r }
    }
    #[inline(always)]
    fn run(&self, x: f32) -> f32 {
        if x < self.knee {
            return x;
        }
        let d = (x - self.knee).min(self.span);
        (1.0 - d * self.curve) * d + self.knee
    }
}

/// The saturator and the limiter's ceiling, from the drive, hardness and symmetry.
#[derive(Clone, Copy, Debug)]
pub struct Distortion {
    thr: f32,
    hardness: f32,
    symmetry: f32,
    gain: f32,
    ceiling: f32,
    pos: Side,
    neg: Side,
}

impl Default for Distortion {
    fn default() -> Self {
        let mut d = Distortion { thr: 0.0, hardness: 0.0, symmetry: 0.0, gain: 1.0, ceiling: 1.0, pos: Side::default(), neg: Side::default() };
        d.design();
        d
    }
}

impl Distortion {
    /// The drive setting's normalised value: the threshold, the make-up gain and the limiter's ceiling.
    pub fn set_drive(&mut self, x: f32) {
        let x = x * 0.95;
        self.thr = x * -30.0;
        self.design();
        let poly = (((((x * 2.9843) * x) * x) * x - ((x * 7.5177) * x) * x) + (x * 6.8819) * x - (x * 3.1787) * x) + 1.0;
        self.gain = (1.0 / f64::from(poly)).powf(f64::from(0.707f32)) as f32;
        self.ceiling = pow10_20(self.thr) * self.gain;
    }
    pub fn set_hardness(&mut self, x: f32) {
        self.hardness = x;
        self.design();
    }
    pub fn set_symmetry(&mut self, x: f32) {
        self.symmetry = x;
        self.design();
    }
    fn design(&mut self) {
        let top = pow10_20(self.thr);
        self.pos = Side::new((self.symmetry + 1.0) * top, self.hardness);
        self.neg = Side::new((1.0 - self.symmetry) * top, self.hardness);
    }
    /// The saturator: linear up to the knee, a parabola up to the side's level, then flat; times the gain.
    #[inline(always)]
    pub fn saturate(&self, y: f32) -> f32 {
        let v = if y >= 0.0 { self.pos.run(y) } else { -self.neg.run(-y) };
        v * self.gain
    }
    pub fn ceiling(&self) -> f32 {
        self.ceiling
    }
    /// The settings' distortion.
    pub fn of(v: &[i32; PARAMS]) -> Distortion {
        let mut d = Distortion::default();
        d.set_drive(norm(DRIVE, v[DRIVE]));
        d.set_hardness(norm(HARDNESS, v[HARDNESS]));
        d.set_symmetry(norm(SYMMETRY, v[SYMMETRY]));
        d
    }
    /// The static curve the editor draws: the saturator, or the limiter as a clip at its ceiling.
    pub fn curve(&self, saturate: bool, x: f32) -> f32 {
        if saturate { self.saturate(x) } else { x.clamp(-self.ceiling, self.ceiling) }
    }
}

/// Per-side shaper state.
#[derive(Clone, Copy, Debug, Default)]
struct Shaper {
    count: f32,
    held: f32,
    env: f32,
}

/// One set of the four delays: A (diffusion), then the reads (Mono: left and right; True stereo and Ping pong: the
/// echo delay C and the left and right input offsets).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Set {
    target: [i32; 4],
    live: [f64; 4],
}

// ---------------------------------------------------------------------------------------------------------------
// The delay

#[derive(Clone)]
pub struct Delay {
    rate: f64,
    bpm: f64,
    /// The stored values applied last.
    applied: [i32; PARAMS],
    /// Normalised values: where each setting is now and where it is going.
    now: [f32; PARAMS],
    target: [f32; PARAMS],
    moving: [bool; PARAMS],
    any_moving: bool,
    /// The smoothing's step factor.
    k: f32,
    /// Frames since creation (the smoothing and the filter's coefficients count them).
    frame: u64,

    // Derived values.
    input: f32,
    kind: i32,
    sync: bool,
    keep_pitch: bool,
    time: f32,
    pan: f32,
    w_ll: f32,
    w_lr: f32,
    w_rr: f32,
    w_rl: f32,
    glide: f64,
    straight: f32,
    crossed: f32,
    lfo_speed: f32,
    depth_setting: f32,
    filter_sway: f32,
    diff_gain: f32,
    diff_size: f32,
    saturate: bool,
    feedback: f32,
    filter: i32,
    cutoff: f32,
    resonance: f32,
    dist: Distortion,
    rate_amount: f32,
    hold: f32,
    steps: f32,
    wet: f32,
    colour: f32,
    colour_hz: Option<(f32, bool)>,
    dry: f32,

    // Delay times.
    sets: [Set; 2],
    gains: [f32; 2],
    current: usize,
    fading: bool,
    fade_pos: u32,
    fade_len: u32,
    marked: bool,
    times_moving: bool,
    svf_dirty: bool,
    max_line: usize,
    /// False while every delay ring, allpass, filter and envelope holds pure zero.
    has_energy: bool,
    quiet_frames: usize,

    // LFO.
    phase: f32,
    lfo_step: f32,
    lfo_scale: f32,
    depth: f32,
    depth_c: f32,
    lfo: f32,

    // Lines and states.
    lines: [Ring; 2],
    inputs: [Ring; 2],
    /// All-pass rings per side and set.
    allpass: [[Ring; 2]; 2],
    hp: [OnePole; 2],
    svf: [Svf; 2],
    svf_k: SvfCoefs,
    tone: [OnePole; 2],
    shaper: [Shaper; 2],
    attack: f32,
    release: f32,
    /// The mixer slot has run FL's start (pre-roll and two resets).
    started: bool,
}

fn line_len(rate: f64) -> usize {
    if rate > 126976.0 {
        1 << 22
    } else if rate > 61440.0 {
        1 << 21
    } else {
        1 << 20
    }
}

impl Delay {
    /// A new instance with the defaults at `sample_rate` (FL then sets the rate, which resets it).
    pub fn new(sample_rate: u32) -> Delay {
        let rate = f64::from(sample_rate.max(1));
        let max_line = line_len(rate);
        let mut d = Delay {
            rate,
            bpm: 120.0,
            applied: DEFAULTS,
            now: [0.0; PARAMS],
            target: [0.0; PARAMS],
            moving: [false; PARAMS],
            any_moving: false,
            k: 0.0,
            frame: 0,
            input: 0.0,
            kind: 0,
            sync: false,
            keep_pitch: false,
            time: 0.0,
            pan: 0.5,
            w_ll: 1.0,
            w_lr: 0.0,
            w_rr: 1.0,
            w_rl: 0.0,
            glide: 1.0,
            straight: 1.0,
            crossed: 0.0,
            lfo_speed: 0.0,
            depth_setting: 0.0,
            filter_sway: 0.0,
            diff_gain: 0.0,
            diff_size: 0.0,
            saturate: false,
            feedback: 0.0,
            filter: 0,
            cutoff: 0.0,
            resonance: 0.0,
            dist: Distortion::default(),
            rate_amount: 0.0,
            hold: 1.0,
            steps: 0.0,
            wet: 1.0,
            colour: 0.5,
            colour_hz: None,
            dry: 1.0,
            sets: [Set::default(); 2],
            gains: [1.0, 0.0],
            current: 0,
            fading: false,
            fade_pos: 0,
            fade_len: 1,
            marked: false,
            times_moving: false,
            svf_dirty: true,
            max_line,
            has_energy: false,
            quiet_frames: 0,
            phase: 0.0,
            lfo_step: 0.0,
            lfo_scale: 1.0,
            depth: 0.0,
            depth_c: 0.0,
            lfo: 0.5,
            lines: [Ring::empty(), Ring::empty()],
            inputs: [Ring::empty(), Ring::empty()],
            allpass: [[Ring::empty(), Ring::empty()], [Ring::empty(), Ring::empty()]],
            hp: [high_pass_10hz(); 2],
            svf: [Svf::default(); 2],
            svf_k: SvfCoefs::default(),
            tone: [OnePole::default(); 2],
            shaper: [Shaper::default(); 2],
            attack: 1.0 - 0.1f64.powf(1.0 / 441.0) as f32,
            release: 1.0 - 0.1f64.powf(1.0 / 4410.0) as f32,
            started: false,
        };
        d.rate_changed();
        for k in 0..PARAMS {
            let x = norm(k, DEFAULTS[k]);
            d.now[k] = x;
            d.target[k] = x;
            d.derive(k);
        }
        let t = d.targets(&d.sets[0].target);
        d.sets = [Set { target: t, live: t.map(f64::from) }; 2];
        d.reset();
        d
    }

    /// FL's start of a render: created with the defaults, the sample rate set (a reset), the state applied, the tempo.
    pub fn with_settings(sample_rate: u32, s: &Settings, bpm: f64) -> Delay {
        let mut d = Delay::new(sample_rate);
        d.set(s);
        d.set_tempo(bpm);
        d
    }

    pub fn from_state(state: &[u8], sample_rate: u32) -> Option<Delay> {
        Some(Delay::with_settings(sample_rate, &Settings::from_state(state)?, 120.0))
    }

    /// The stored values applied last.
    pub fn settings(&self) -> Settings {
        Settings { v: self.applied }
    }

    /// Applies the settings that differ from the ones applied last, in index order (each as a change of that setting).
    pub fn set(&mut self, s: &Settings) {
        for k in 0..PARAMS {
            if s.v[k] != self.applied[k] {
                self.apply(k, s.v[k]);
            }
        }
    }

    /// Applies setting `k` (smoothed settings start moving towards it).
    pub fn apply(&mut self, k: usize, v: i32) {
        self.applied[k] = v;
        let x = norm(k, v);
        if SMOOTHED[k] {
            self.target[k] = x;
            let mv = self.now[k] != x;
            self.moving[k] = mv;
            if mv {
                self.any_moving = true;
            }
        } else {
            self.now[k] = x;
            self.target[k] = x;
            self.derive(k);
        }
    }

    /// The host's tempo (read once per block): a change marks the delays to be recomputed.
    pub fn set_tempo(&mut self, bpm: f64) {
        if bpm > 0.0 && bpm != self.bpm {
            self.bpm = bpm;
            self.marked = true;
            self.times_moving = true;
        }
    }

    /// A new sample rate: new lines, a reset, and every rate-dependent value made again.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let rate = f64::from(sample_rate.max(1));
        if rate == self.rate {
            return;
        }
        self.rate = rate;
        self.max_line = line_len(rate);
        for r in self.lines.iter_mut().chain(self.inputs.iter_mut()) {
            r.release();
        }
        for side in &mut self.allpass {
            side.iter_mut().for_each(Ring::release);
        }
        self.rate_changed();
        if let Some((hz, high)) = self.colour_hz {
            self.design_colour(hz.min((0.49 * rate) as f32), high);
        }
        self.reset();
    }

    fn rate_changed(&mut self) {
        let rate = self.rate;
        self.k = (1.0 - 0.01f64.powf(1.0 / (rate * 0.005))) as f32;
        self.depth_c = (1.0 - 0.01f64.powf(1.0 / (0.1 * rate))) as f32;
        self.fade_len = ((0.1 * rate).trunc() as u32).max(1);
        for k in [MOD_RATE, SMOOTH, RATE_RED] {
            self.derive(k);
        }
        self.svf_dirty = true;
        self.make_filter();
    }

    /// The derived value(s) of setting `k` from its current normalised value.
    fn derive(&mut self, k: usize) {
        let x = self.now[k];
        match k {
            INPUT => self.input = x,
            TYPE => {
                let t = four_way(x);
                if t != self.kind {
                    self.kind = t;
                    self.reset();
                }
                self.marked = true;
                self.times_moving = true;
            }
            SYNC => {
                self.sync = x >= 0.5;
                self.marked = true;
                self.times_moving = true;
            }
            KEEP_PITCH => {
                let on = x >= 0.5;
                if self.keep_pitch && !on {
                    self.marked = true;
                }
                self.keep_pitch = on;
                self.times_moving = true;
            }
            TIME => {
                self.time = x;
                self.marked = true;
                self.times_moving = true;
            }
            OFFSET => {
                self.pan = x;
                let t = (x + x) - 1.0;
                if t >= 0.0 {
                    self.w_ll = 1.0 - t;
                    self.w_lr = (1.0 - self.w_ll) * 0.5;
                    self.w_rr = 1.0 - self.w_lr;
                    self.w_rl = 0.0;
                } else {
                    self.w_rr = t + 1.0;
                    self.w_rl = (1.0 - self.w_rr) * 0.5;
                    self.w_ll = 1.0 - self.w_rl;
                    self.w_lr = 0.0;
                }
                self.marked = true;
                self.times_moving = true;
            }
            SMOOTH => self.glide = if x == 0.0 { 1.0 } else { 1.0 - 0.01f64.powf(1.0 / (f64::from(x) * self.rate)) },
            SPREAD => {
                self.straight = x * 0.5 + 0.5;
                self.crossed = 1.0 - self.straight;
            }
            MOD_RATE => {
                self.lfo_speed = x * 0.99f32;
                let period = lfo_period(self.lfo_speed);
                self.lfo_step = 1.0 / (self.rate as f32 * period);
                // Over the slowest period as stored (single): 8.872 in double is a step off at some speeds.
                self.lfo_scale = (period / LFO_PERIODS[0]).sqrt();
            }
            MOD_TIME => self.depth_setting = (f64::from(x) * f64::from(x)) as f32 * 0.1,
            MOD_CUTOFF => {
                self.filter_sway = x * 0.5;
                self.svf_dirty = true;
            }
            DIFF_LEVEL => self.diff_gain = x,
            DIFF_SPREAD => {
                self.diff_size = x;
                self.marked = true;
                self.times_moving = true;
            }
            DIST_TYPE => self.saturate = (x + 0.5).trunc() != 0.0,
            FEEDBACK => self.feedback = x * 1.25,
            FILTER => {
                self.filter = four_way(x);
                self.svf_dirty = true;
            }
            CUTOFF => {
                self.cutoff = x;
                self.svf_dirty = true;
            }
            RESONANCE => {
                self.resonance = x;
                self.svf_dirty = true;
            }
            DRIVE => self.dist.set_drive(x),
            HARDNESS => self.dist.set_hardness(x),
            SYMMETRY => self.dist.set_symmetry(x),
            RATE_RED => {
                let t = one_minus(x);
                self.rate_amount = t * (t * t);
                self.hold = (hold_period(self.rate_amount) * (self.rate / 44100.0) as f32).max(1.0);
            }
            BITS => {
                self.steps = if x >= 1.0 {
                    0.0
                } else {
                    let t = one_minus(x);
                    let q = (t * t).sqrt().sqrt();
                    2f64.powf(f64::from((1.0 - q) * 14.0 + 2.0)) as f32
                };
            }
            WET => self.wet = x,
            TONE => self.set_colour(x),
            DRY => self.dry = x,
            _ => {}
        }
    }

    fn set_colour(&mut self, c: f32) {
        self.colour = c;
        if c < 0.5 {
            self.design_colour(lookup(&LP, (c + c) * 3.999_900_1), false);
        } else if c > 0.5 {
            self.design_colour(lookup(&HP, ((c - 0.5) + (c - 0.5)) * 3.999_900_1), true);
        } else {
            self.colour_hz = None;
            for t in &mut self.tone {
                (t.b0, t.b1, t.a1) = (1.0, 0.0, 0.0);
            }
        }
    }

    fn design_colour(&mut self, hz: f32, high: bool) {
        self.colour_hz = Some((hz, high));
        let w = (1.0 / self.rate) as f32 * std::f32::consts::PI;
        let t = (f64::from(hz) * f64::from(w)).tan() as f32;
        let (b0, b1) = if high {
            let b0 = 1.0 / (t + 1.0);
            (b0, -b0)
        } else {
            let b = t / (t + 1.0);
            (b, b)
        };
        for p in &mut self.tone {
            (p.b0, p.b1, p.a1) = (b0, b1, -(t - 1.0) / (t + 1.0));
        }
    }

    /// The filter's coefficients from the cutoff, its LFO sway and the resonance.
    fn make_filter(&mut self) {
        let at = (self.filter_sway * self.lfo + self.cutoff).clamp(0.0, 1.0);
        let q = self.resonance.clamp(0.0, 1.0) * 0.5;
        let q = q * q;
        let (hz, k, m) = match self.filter {
            LOW_PASS => {
                let k = 1.0 / (q * 4.0 + 0.707);
                (lookup(&LP, at * 3.999), k, [0.0, 0.0, 1.0])
            }
            HIGH_PASS => {
                let k = 1.0 / (q * 4.0 + 0.707);
                (lookup(&HP, at * 3.999), k, [1.0, -k, -1.0])
            }
            BAND_PASS => {
                let k = 1.0 / (q * 4.6 + 0.107);
                (lookup(&LP, at * 3.6), k, [0.0, k, 0.0])
            }
            _ => {
                self.svf_k.off = true;
                return;
            }
        };
        let hz = hz.min((0.49 * self.rate) as f32);
        let w = (std::f64::consts::PI / self.rate) as f32;
        // The product in single, the tangent in double.
        let g = f64::from(hz * w).tan() as f32;
        let a1 = 1.0 / ((g + k) * g + 1.0);
        let a2 = a1 * g;
        self.svf_k = SvfCoefs { a1, a2, a3: a2 * g, m, off: false };
    }

    /// The four delays' integer targets for the current settings (Off makes only A and keeps the rest).
    fn targets(&self, old: &[i32; 4]) -> [i32; 4] {
        let sec = delay_seconds(self.time, self.sync, self.bpm);
        let d = (sec * self.rate).trunc() as i32;
        let df = d as f32;
        let rate = self.rate as f32;
        let scale = (self.rate / 44100.0) as f32;
        let a = ((df / (rate * 0.015)).min(1.0) * (scale * (self.diff_size * 590.0 + 65.0))).max(1.0).trunc() as i32;
        let mut t = *old;
        t[0] = a;
        let w = ((self.pan - 0.5).abs() + (self.pan - 0.5).abs()) * 0.5;
        match self.kind {
            MONO => {
                let ra = (df - a as f32).max(1.0).trunc() as i32;
                let rb = ((df - (1.0 - w) * df) + ra as f32).trunc() as i32;
                (t[1], t[2]) = if self.pan < 0.5 { (rb, ra) } else { (ra, rb) };
            }
            TRUE_STEREO | PING_PONG => {
                t[1] = (df - a as f32).max(1.0).trunc() as i32;
                let o = ((w * df) * w).max(1.0).trunc() as i32;
                (t[2], t[3]) = if self.pan >= 0.5 { (o, 1) } else { (1, o) };
            }
            _ => {}
        }
        t
    }

    /// True when the delay lines have completely drained and no time/param glide, LFO modulation, or rate-hold is active.
    #[inline]
    pub fn is_quiet(&self) -> bool {
        !self.has_energy
            && !self.times_moving
            && !self.any_moving
            && !self.fading
            && self.rate_amount == 0.0
            && self.depth_setting == 0.0
            && self.depth == 0.0
            && self.filter_sway == 0.0
    }

    /// Zeros delay rings and filters after the tail has decayed below -140 dB without altering live delay times.
    fn clear_energy(&mut self) {
        for r in self.lines.iter_mut().chain(self.inputs.iter_mut()) {
            r.clear();
        }
        for side in &mut self.allpass {
            side.iter_mut().for_each(Ring::clear);
        }
        self.svf = [Svf::default(); 2];
        self.hp.iter_mut().for_each(OnePole::clear);
        self.tone.iter_mut().for_each(OnePole::clear);
        for s in &mut self.shaper {
            s.held = 0.0;
            s.env = 0.0;
        }
        self.has_energy = false;
        self.quiet_frames = 0;
    }

    /// Empties the lines and filters; the live delays take their targets, then the targets are made again.
    pub fn reset(&mut self) {
        self.clear_energy();
        for s in &mut self.sets {
            s.live = s.target.map(f64::from);
        }
        for i in 0..2 {
            self.sets[i].target = self.targets(&self.sets[i].target);
        }
        self.times_moving = true;
    }

    /// One smoothing step of every moving setting.
    fn smooth(&mut self) {
        if !self.any_moving {
            return;
        }
        let mut still = false;
        for k in 0..PARAMS {
            if !self.moving[k] {
                continue;
            }
            let mut n = self.now[k] + (self.target[k] - self.now[k]) * self.k;
            if (n - self.target[k]).abs() < 0.0001 {
                n = self.target[k];
                self.moving[k] = false;
            } else {
                still = true;
            }
            self.now[k] = n;
            self.derive(k);
        }
        self.any_moving = still;
    }

    /// The delay times before the frame: glide (Keep pitch off) or crossfade (on).
    fn update_times(&mut self) {
        if !self.keep_pitch {
            self.gains = [1.0, 0.0];
            if !self.marked && !self.times_moving {
                return;
            }
            if self.marked {
                self.marked = false;
                self.sets[0].target = self.targets(&self.sets[0].target);
            }
            let g = self.glide;
            let s = &mut self.sets[0];
            let mut moving = false;
            for i in 0..4 {
                let (t, l) = (f64::from(s.target[i]), s.live[i]);
                if l != t {
                    let next = if (t - l).abs() < 0.001 { t } else { (t - l) * g + l };
                    s.live[i] = next;
                    if next != t {
                        moving = true;
                    }
                }
            }
            self.times_moving = moving;
        } else if self.marked && !self.fading {
            self.marked = false;
            let o = 1 - self.current;
            let t = self.targets(&self.sets[o].target);
            self.sets[o] = Set { target: t, live: t.map(f64::from) };
            self.fading = true;
            self.fade_pos = 0;
        }
    }

    /// After the frame: the crossfade moves on.
    fn advance_fade(&mut self) {
        if !self.keep_pitch || !self.fading {
            return;
        }
        let t = self.fade_pos as f32 * (1.0 / self.fade_len as f32);
        let o = 1 - self.current;
        self.gains[self.current] = 1.0 - t;
        self.gains[o] = t;
        self.fade_pos += 1;
        if self.fade_pos >= self.fade_len {
            self.current = o;
            self.fading = false;
            self.fade_pos = 0;
        }
    }

    /// Both sets' reads of `ring` at their delay `i` (plus a sway in frames), added by their gains.
    #[inline]
    fn tap(&self, ring: &Ring, i: usize, sway: f32, mono: bool) -> f32 {
        let g0 = self.gains[0];
        let g1 = self.gains[1];
        let d = |s: &Set| if mono { s.live[i] as f32 + sway } else { (f64::from(sway) + s.live[i]) as f32 };
        if g1 == 0.0 {
            ring.read(d(&self.sets[0])) * g0
        } else if g0 == 0.0 {
            ring.read(d(&self.sets[1])) * g1
        } else {
            ring.read(d(&self.sets[0])) * g0 + ring.read(d(&self.sets[1])) * g1
        }
    }

    #[inline]
    fn needed_line(&self, i1: usize, i2: usize, sway: f32) -> usize {
        let mut d = self.sets[0].live[i1].max(self.sets[0].live[i2]);
        d = d.max(f64::from(self.sets[0].target[i1])).max(f64::from(self.sets[0].target[i2]));
        if self.keep_pitch || self.gains[1] != 0.0 {
            d = d.max(self.sets[1].live[i1]).max(self.sets[1].live[i2]);
            d = d.max(f64::from(self.sets[1].target[i1])).max(f64::from(self.sets[1].target[i2]));
        }
        let max_sway = sway.max(1.5 * self.depth).max(1.5 * self.depth_setting * 0.5 * self.rate as f32 * self.lfo_scale);
        (d.ceil() as usize).saturating_add(max_sway.ceil() as usize)
    }

    /// The diffusion all-passes of `side`, one per set, added by the sets' gains.
    #[inline]
    fn diffuse(&mut self, side: usize, x: f32) -> f32 {
        let h = self.diff_gain * 0.499;
        if !self.keep_pitch && self.gains[1] == 0.0 {
            let d0 = self.sets[0].live[0] as f32;
            let need0 = (self.sets[0].live[0].max(f64::from(self.sets[0].target[0])).ceil() as usize).min(32768);
            let ring = &mut self.allpass[side][0];
            let z = ring.read(d0);
            if h == 0.0 {
                ring.write(x, need0, 32768);
                return z * self.gains[0];
            }
            ring.write(x - z * h, need0, 32768);
            return ((1.0 - h * h) * z + h * x) * self.gains[0];
        }
        let mut out = [0.0f32; 2];
        for (s, o) in out.iter_mut().enumerate() {
            let need = (self.sets[s].live[0].max(f64::from(self.sets[s].target[0])).ceil() as usize).min(32768);
            let ring = &mut self.allpass[side][s];
            let z = ring.read(self.sets[s].live[0] as f32);
            ring.write(x - z * h, need, 32768);
            *o = (1.0 - h * h) * z + h * x;
        }
        out[1] * self.gains[1] + out[0] * self.gains[0]
    }

    /// Rate reduction, bit reduction, then the saturator or the limiter.
    #[inline]
    fn shape(&mut self, side: usize, x: f32) -> f32 {
        let s = &mut self.shaper[side];
        let mut y = x;
        if self.rate_amount > 0.0 {
            s.count += 1.0;
            if s.count >= self.hold {
                s.held = y;
                if s.count < 0.0 || self.hold <= 0.0 {
                    s.count = 0.0;
                } else {
                    let r = s.count / self.hold;
                    s.count = (r - r.trunc()) * s.count;
                }
            } else {
                y = s.held;
            }
        }
        if self.steps > 0.0 {
            y = (self.steps * y).trunc() / self.steps;
        }
        if self.saturate {
            self.dist.saturate(y)
        } else {
            let mut v = y / self.dist.ceiling;
            let a = v.abs();
            let d = a - s.env;
            s.env = ftz(s.env + d * if a >= s.env { self.attack } else { self.release });
            if s.env > 1.0 {
                v /= s.env;
            }
            self.dist.ceiling * v
        }
    }

    #[inline]
    fn out_mix(&self, yl: f32, yr: f32, il: f32, ir: f32) -> (f32, f32) {
        let l = (self.crossed * yr + self.straight * yl) * self.wet + (il * self.dry) * 1.0;
        let r = (self.crossed * yl + self.straight * yr) * self.wet + (ir * self.dry) * 1.0;
        (l, r)
    }

    /// One stereo frame.
    #[inline]
    pub fn frame(&mut self, il: f32, ir: f32) -> (f32, f32) {
        let il = if il.abs() <= 9.999_999_8e-14 { 0.0 } else { il };
        let ir = if ir.abs() <= 9.999_999_8e-14 { 0.0 } else { ir };
        if self.frame & 7 == 0 && self.any_moving {
            self.smooth();
        }
        self.update_times();
        let old = self.phase;
        let p = old + self.lfo_step;
        self.phase = if p >= 1.0 { p - 1.0 } else { p };
        if self.phase >= 1.0 {
            self.phase -= self.phase.trunc();
        }
        let mod_active = self.depth_setting != 0.0 || self.depth != 0.0 || self.filter_sway != 0.0;
        if mod_active {
            // FL's single-precision sine: on Windows `f32::sin` is the C runtime's `sinf`, which gives FL's values.
            self.lfo = ((old * 6.283_185_5).sin() + 1.0) * 0.5;
            if self.kind != OFF {
                let half = 0.5 * self.rate as f32;
                self.depth = ftz(((self.depth_setting * half) * self.lfo_scale - self.depth) * self.depth_c + self.depth);
            }
        }
        if self.frame & 3 == 0 && (self.svf_dirty || self.filter_sway != 0.0) {
            self.make_filter();
            self.svf_dirty = false;
        }
        if !self.has_energy {
            if il == 0.0 && ir == 0.0 && self.rate_amount == 0.0 {
                self.advance_fade();
                self.frame += 1;
                return (0.0, 0.0);
            }
            self.has_energy = true;
        }
        let sway = if self.depth != 0.0 { (self.lfo + 0.5) * self.depth } else { 0.0 };
        let max_line = self.max_line;
        let out = match self.kind {
            MONO => {
                let m = ((il + ir) * 0.5) * self.input;
                let e1 = self.tap(&self.lines[0], 1, sway, true);
                let e2 = self.tap(&self.lines[0], 2, sway, true);
                let feed = if self.pan < 0.5 { e2 } else { e1 };
                let x = self.hp[0].run(self.feedback * feed) + m;
                let x = self.shape(0, x);
                let x = self.svf[0].run(x, &self.svf_k);
                let x = self.diffuse(0, x);
                let need = self.needed_line(1, 2, sway);
                self.lines[0].write(x, need, max_line);
                let yl = self.tone[0].run(e1);
                let yr = self.tone[1].run(e2);
                self.out_mix(yl, yr, il, ir)
            }
            TRUE_STEREO => {
                let e = [self.tap(&self.lines[0], 1, sway, false), self.tap(&self.lines[1], 1, sway, false)];
                let inp = [il, ir];
                let mut x = [0.0f32; 2];
                for s in 0..2 {
                    let need_in = self.needed_line(2 + s, 2 + s, 0.0);
                    self.inputs[s].write(inp[s], need_in, max_line);
                    let n = self.tap(&self.inputs[s], 2 + s, 0.0, false);
                    let v = n * self.input + self.hp[s].run(e[s] * self.feedback);
                    let v = self.svf[s].run(v, &self.svf_k);
                    let v = self.shape(s, v);
                    x[s] = self.diffuse(s, v);
                }
                let need = self.needed_line(1, 1, sway);
                self.lines[0].write(x[0], need, max_line);
                self.lines[1].write(x[1], need, max_line);
                let yl = self.tone[0].run(e[0]);
                let yr = self.tone[1].run(e[1]);
                self.out_mix(yl, yr, il, ir)
            }
            PING_PONG => {
                let e = [self.tap(&self.lines[0], 1, sway, false), self.tap(&self.lines[1], 1, sway, false)];
                let to = [ir * self.w_rl + il * self.w_ll, ir * self.w_rr + il * self.w_lr];
                let mut x = [0.0f32; 2];
                for s in 0..2 {
                    let v = to[s] * self.input + self.hp[s].run(e[s] * self.feedback);
                    let v = self.svf[s].run(v, &self.svf_k);
                    let v = self.shape(s, v);
                    x[s] = self.diffuse(s, v);
                }
                let need = self.needed_line(1, 1, sway);
                // Each side feeds the other's line.
                self.lines[1].write(x[0], need, max_line);
                self.lines[0].write(x[1], need, max_line);
                let y = [self.tone[0].run(e[0]), self.tone[1].run(e[1])];
                let mut o = [self.straight * y[0] + self.crossed * y[1], self.straight * y[1] + self.crossed * y[0]];
                if self.saturate {
                    for (s, o) in o.iter_mut().enumerate() {
                        let sh = &mut self.shaper[s];
                        let a = o.abs();
                        let d = a - sh.env;
                        sh.env = ftz(sh.env + d * if a >= sh.env { self.attack } else { self.release });
                        if sh.env > 1.0 {
                            *o /= sh.env;
                        }
                    }
                }
                ((il * self.dry) * 1.0 + o[0] * self.wet, (ir * self.dry) * 1.0 + o[1] * self.wet)
            }
            _ => {
                let mut y = [0.0f32; 2];
                for (s, v) in [il, ir].into_iter().enumerate() {
                    let f = self.svf[s].run(v, &self.svf_k);
                    let sh = self.shape(s, f);
                    y[s] = self.tone[s].run(sh);
                }
                ((self.crossed * y[1] + self.straight * y[0]) * self.wet + self.dry * il, (self.crossed * y[0] + self.straight * y[1]) * self.wet + self.dry * ir)
            }
        };
        self.advance_fade();
        self.frame += 1;
        out
    }

    #[inline]
    fn can_fast_block(&self) -> bool {
        !self.any_moving
            && !self.keep_pitch
            && !self.fading
            && !self.svf_dirty
            && self.depth_setting == 0.0
            && self.depth == 0.0
            && self.filter_sway == 0.0
            && self.gains[0] == 1.0
            && self.gains[1] == 0.0
            && self.rate_amount == 0.0
            && self.steps == 0.0
    }

    /// Processes a stereo block in place using register-hoisted, pre-ensured fast paths for both static and gliding delay times.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        if n == 0 {
            return;
        }
        let (left, right) = (&mut left[..n], &mut right[..n]);
        if !self.can_fast_block() {
            self.quiet_frames = 0;
            for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                (*l, *r) = self.frame(*l, *r);
            }
            return;
        }
        // Resolve a pending target change once up front (safe because `!any_moving`).
        if self.marked {
            self.marked = false;
            self.sets[0].target = self.targets(&self.sets[0].target);
            self.times_moving = true;
        }
        let in_quiet = left.iter().all(|x| x.abs() <= 1e-7) && right.iter().all(|x| x.abs() <= 1e-7);
        if !self.has_energy {
            if left.iter().all(|x| x.abs() <= 9.999_999_8e-14) && right.iter().all(|x| x.abs() <= 9.999_999_8e-14) {
                left.fill(0.0);
                right.fill(0.0);
                if self.times_moving {
                    let g = self.glide;
                    let s = &mut self.sets[0];
                    for _ in 0..n {
                        let mut moving = false;
                        for i in 0..4 {
                            let (t, l) = (f64::from(s.target[i]), s.live[i]);
                            if l != t {
                                let next = if (t - l).abs() < 0.001 { t } else { (t - l) * g + l };
                                s.live[i] = next;
                                if next != t {
                                    moving = true;
                                }
                            }
                        }
                        if !moving {
                            self.times_moving = false;
                            break;
                        }
                    }
                }
                let p = f64::from(self.phase) + f64::from(self.lfo_step) * n as f64;
                self.phase = (p - p.trunc()) as f32;
                self.frame += n as u64;
                return;
            }
            self.has_energy = true;
            self.quiet_frames = 0;
        }
        // Advance LFO phase for the block (unmodulated, so value is unused until modulation is later turned on).
        let p = f64::from(self.phase) + f64::from(self.lfo_step) * n as f64;
        self.phase = (p - p.trunc()) as f32;
        self.frame += n as u64;

        let max_line = self.max_line;
        let gliding = self.times_moving;
        let glide = self.glide;
        let tgt = self.sets[0].target.map(f64::from);
        let mut live = self.sets[0].live;
        let max_d = [
            live[0].max(tgt[0]).ceil() as usize,
            live[1].max(tgt[1]).ceil() as usize,
            live[2].max(tgt[2]).ceil() as usize,
            live[3].max(tgt[3]).ceil() as usize,
        ];
        let need_ap = (max_d[0] + 1).min(32768);
        let h = self.diff_gain * 0.499;
        let omh2 = 1.0 - h * h;
        let inp_g = self.input;
        let fb = self.feedback;
        let svf_k = self.svf_k;
        let svf_off = svf_k.off;
        let saturate = self.saturate;
        let dist = self.dist;
        let ceil = dist.ceiling;
        let ceil_one = ceil == 1.0;
        let attack = self.attack;
        let release = self.release;
        let dry = self.dry;
        let wet = self.wet;
        let straight = self.straight;
        let crossed = self.crossed;

        #[inline(always)]
        fn ring_r_int(buf: &[f32], len: usize, pos: usize, j: usize) -> f32 {
            let idx = if pos >= j { pos - j } else { pos + len - j };
            // SAFETY: `pos < len == buf.len()` and `j < len`.
            unsafe { *buf.get_unchecked(idx) }
        }
        #[inline(always)]
        fn ring_r_frac(buf: &[f32], len: usize, pos: usize, d: f32) -> f32 {
            let ju = if d > 0.0 { d as usize } else { 0 };
            let f = d - ju as f32;
            let i0 = if pos >= ju { pos - ju } else { pos + len - ju };
            let i1 = if i0 == 0 { len - 1 } else { i0 - 1 };
            // SAFETY: `pos < len == buf.len()` and `ju + 1 < len`.
            let s0 = unsafe { *buf.get_unchecked(i0) };
            let s1 = unsafe { *buf.get_unchecked(i1) };
            (1.0 - f) * s0 + f * s1
        }
        #[inline(always)]
        fn ring_w(buf: &mut [f32], len: usize, pos: &mut usize, v: f32) {
            let p = *pos;
            // SAFETY: `p < len == buf.len()`.
            unsafe { *buf.get_unchecked_mut(p) = ftz(v) };
            let next = p + 1;
            *pos = if next == len { 0 } else { next };
        }
        #[inline(always)]
        fn ring_advance_input(ring: &mut Ring, src: &[f32]) {
            let len = ring.buf.len();
            let n = src.len();
            let m = n.min(len);
            let mut p = (ring.pos + (n - m)) % len;
            for &x in &src[n - m..] {
                let v = if x.abs() <= 9.999_999_8e-14 { 0.0 } else { x };
                ring.buf[p] = v;
                p += 1;
                if p == len {
                    p = 0;
                }
            }
            ring.pos = p;
        }
        #[inline(always)]
        fn step_glide(live: &mut [f64; 4], tgt: &[f64; 4], glide: f64) -> bool {
            let mut moving = false;
            for i in 0..4 {
                let (t, l) = (tgt[i], live[i]);
                if l != t {
                    let next = if (t - l).abs() < 0.001 { t } else { (t - l) * glide + l };
                    live[i] = next;
                    if next != t {
                        moving = true;
                    }
                }
            }
            moving
        }
        #[inline(always)]
        fn shape_inline(x: f32, env: &mut f32, saturate: bool, dist: &Distortion, ceil: f32, ceil_one: bool, attack: f32, release: f32) -> f32 {
            if saturate {
                return dist.saturate(x);
            }
            let mut v = if ceil_one { x } else { x / ceil };
            let a = v.abs();
            let d = a - *env;
            *env = ftz(*env + d * if a >= *env { attack } else { release });
            if *env > 1.0 {
                v /= *env;
            }
            if ceil_one { v } else { ceil * v }
        }

        #[cfg(target_arch = "x86_64")]
        #[inline(always)]
        fn ring_delay_input(ring: &mut Ring, src: &[f32], dst: &mut [f32], d: f32) {
            let len = ring.buf.len();
            let mut p = ring.pos;
            let buf = &mut ring.buf[..];
            let j = if d > 0.0 { d as usize } else { 0 };
            let f = d - j as f32;
            if f == 0.0 {
                for (&x, out) in src.iter().zip(dst.iter_mut()) {
                    let v = if x.abs() <= 9.999_999_8e-14 { 0.0 } else { x };
                    ring_w(buf, len, &mut p, v);
                    *out = ring_r_int(buf, len, p, j);
                }
            } else {
                for (&x, out) in src.iter().zip(dst.iter_mut()) {
                    let v = if x.abs() <= 9.999_999_8e-14 { 0.0 } else { x };
                    ring_w(buf, len, &mut p, v);
                    *out = ring_r_frac(buf, len, p, d);
                }
            }
            ring.pos = p;
        }

        #[cfg(target_arch = "x86_64")]
        #[allow(clippy::too_many_arguments)]
        unsafe fn process_stereo_static_sse2<const PING_PONG: bool, const FRAC_LN: bool, const FRAC_AP: bool>(
            left: &mut [f32],
            right: &mut [f32],
            src_override: Option<(&[f32], &[f32])>,
            ln0_b: &mut [f32],
            ln0_p: &mut usize,
            ln1_b: &mut [f32],
            ln1_p: &mut usize,
            ap0_b: &mut [f32],
            ap0_p: &mut usize,
            ap1_b: &mut [f32],
            ap1_p: &mut usize,
            j0: usize,
            f0: f32,
            j1: usize,
            f1: f32,
            hp: &mut [OnePole; 2],
            svf: &mut [Svf; 2],
            tone: &mut [OnePole; 2],
            env0: &mut f32,
            env1: &mut f32,
            inp_g: f32,
            fb: f32,
            svf_k: &SvfCoefs,
            saturate: bool,
            dist: &Distortion,
            ceil: f32,
            ceil_one: bool,
            attack: f32,
            release: f32,
            h: f32,
            omh2: f32,
            dry: f32,
            wet: f32,
            straight: f32,
            crossed: f32,
            w_ll: f32,
            w_lr: f32,
            w_rr: f32,
            w_rl: f32,
        ) {
            use std::arch::x86_64::*;
            let n = left.len();
            let ln0_len = ln0_b.len();
            let ln1_len = ln1_b.len();
            let ap0_len = ap0_b.len();
            let ap1_len = ap1_b.len();
            let mut l0p = *ln0_p;
            let mut l1p = *ln1_p;
            let mut a0p = *ap0_p;
            let mut a1p = *ap1_p;
            let mut l0r = if l0p >= j1 { l0p - j1 } else { l0p + ln0_len - j1 };
            let mut l1r = if l1p >= j1 { l1p - j1 } else { l1p + ln1_len - j1 };
            let mut l0r1 = if l0r == 0 { ln0_len - 1 } else { l0r - 1 };
            let mut l1r1 = if l1r == 0 { ln1_len - 1 } else { l1r - 1 };
            let mut a0r = if a0p >= j0 { a0p - j0 } else { a0p + ap0_len - j0 };
            let mut a1r = if a1p >= j0 { a1p - j0 } else { a1p + ap1_len - j0 };
            let mut a0r1 = if a0r == 0 { ap0_len - 1 } else { a0r - 1 };
            let mut a1r1 = if a1r == 0 { ap1_len - 1 } else { a1r - 1 };

            let svf_off = svf_k.off;
            let h_zero = h == 0.0;
            let tone_flat = tone[0].is_flat() && tone[1].is_flat();

            unsafe {
                let sign_mask = _mm_set1_ps(-0.0);
                let min_pos = _mm_set1_ps(f32::MIN_POSITIVE);
                let thr_v = _mm_set1_ps(9.999_999_8e-14);
                let zero_v = _mm_setzero_ps();
                let one_v = _mm_set1_ps(1.0);
                let f0_v = _mm_set1_ps(f0);
                let omf0_v = _mm_set1_ps(1.0 - f0);
                let f1_v = _mm_set1_ps(f1);
                let omf1_v = _mm_set1_ps(1.0 - f1);
                let inp_v = _mm_set1_ps(inp_g);
                let fb_v = _mm_set1_ps(fb);
                let hp_b0 = _mm_set_ps(0.0, 0.0, hp[1].b0, hp[0].b0);
                let hp_b1 = _mm_set_ps(0.0, 0.0, hp[1].b1, hp[0].b1);
                let hp_a1 = _mm_set_ps(0.0, 0.0, hp[1].a1, hp[0].a1);
                let mut hp_x1 = _mm_set_ps(0.0, 0.0, hp[1].x1, hp[0].x1);
                let mut hp_y1 = _mm_set_ps(0.0, 0.0, hp[1].y1, hp[0].y1);

                let svf_a1 = _mm_set1_ps(svf_k.a1);
                let svf_a2 = _mm_set1_ps(svf_k.a2);
                let svf_a3 = _mm_set1_ps(svf_k.a3);
                let svf_m0 = _mm_set1_ps(svf_k.m[0]);
                let svf_m1 = _mm_set1_ps(svf_k.m[1]);
                let svf_m2 = _mm_set1_ps(svf_k.m[2]);
                let mut svf_c1 = _mm_set_ps(0.0, 0.0, svf[1].c1, svf[0].c1);
                let mut svf_c2 = _mm_set_ps(0.0, 0.0, svf[1].c2, svf[0].c2);

                let ceil_v = _mm_set1_ps(ceil);
                let atk_v = _mm_set1_ps(attack);
                let rel_v = _mm_set1_ps(release);
                let mut env_v = _mm_set_ps(0.0, 0.0, *env1, *env0);
                let pos_knee = _mm_set1_ps(dist.pos.knee);
                let pos_span = _mm_set1_ps(dist.pos.span);
                let pos_curve = _mm_set1_ps(dist.pos.curve);
                let neg_knee = _mm_set1_ps(dist.neg.knee);
                let neg_span = _mm_set1_ps(dist.neg.span);
                let neg_curve = _mm_set1_ps(dist.neg.curve);
                let dist_gain = _mm_set1_ps(dist.gain);

                let h_v = _mm_set1_ps(h);
                let omh2_v = _mm_set1_ps(omh2);

                let t_b0 = _mm_set_ps(0.0, 0.0, tone[1].b0, tone[0].b0);
                let t_b1 = _mm_set_ps(0.0, 0.0, tone[1].b1, tone[0].b1);
                let t_a1 = _mm_set_ps(0.0, 0.0, tone[1].a1, tone[0].a1);
                let mut t_x1 = _mm_set_ps(0.0, 0.0, tone[1].x1, tone[0].x1);
                let mut t_y1 = _mm_set_ps(0.0, 0.0, tone[1].y1, tone[0].y1);
                let mut last_e = zero_v;

                let dry_v = _mm_set1_ps(dry);
                let wet_v = _mm_set1_ps(wet);
                let straight_v = _mm_set1_ps(straight);
                let crossed_v = _mm_set1_ps(crossed);
                let w_l_v = _mm_set_ps(0.0, 0.0, w_lr, w_ll);
                let w_r_v = _mm_set_ps(0.0, 0.0, w_rr, w_rl);

                #[inline(always)]
                unsafe fn ftz2(v: __m128, sign_mask: __m128, min_pos: __m128) -> __m128 {
                    unsafe {
                        let abs = _mm_andnot_ps(sign_mask, v);
                        let sub = _mm_cmplt_ps(abs, min_pos);
                        _mm_andnot_ps(sub, v)
                    }
                }

                let lp = left.as_mut_ptr();
                let rp = right.as_mut_ptr();
                let (has_src_ov, slp_base, srp_base) = match src_override {
                    Some((sl, sr)) => (true, sl.as_ptr(), sr.as_ptr()),
                    None => (false, left.as_ptr(), right.as_ptr()),
                };
                let l0p_base = ln0_b.as_mut_ptr();
                let l1p_base = ln1_b.as_mut_ptr();
                let a0p_base = ap0_b.as_mut_ptr();
                let a1p_base = ap1_b.as_mut_ptr();

                let mut i = 0;
                while i < n {
                    let mut step = (n - i)
                        .min(ln0_len - l0p)
                        .min(ln0_len - l0r)
                        .min(ln1_len - l1p)
                        .min(ln1_len - l1r)
                        .min(ap0_len - a0p)
                        .min(ap0_len - a0r)
                        .min(ap1_len - a1p)
                        .min(ap1_len - a1r);
                    if FRAC_LN {
                        step = step.min(ln0_len - l0r1).min(ln1_len - l1r1);
                    }
                    if FRAC_AP {
                        step = step.min(ap0_len - a0r1).min(ap1_len - a1r1);
                    }
                    let l_s = lp.add(i);
                    let r_s = rp.add(i);
                    let sl_s = slp_base.add(i);
                    let sr_s = srp_base.add(i);
                    let l0w = l0p_base.add(l0p);
                    let l0rd = l0p_base.add(l0r);
                    let l0rd1 = l0p_base.add(l0r1);
                    let l1w = l1p_base.add(l1p);
                    let l1rd = l1p_base.add(l1r);
                    let l1rd1 = l1p_base.add(l1r1);
                    let a0w = a0p_base.add(a0p);
                    let a0rd = a0p_base.add(a0r);
                    let a0rd1 = a0p_base.add(a0r1);
                    let a1w = a1p_base.add(a1p);
                    let a1rd = a1p_base.add(a1r);
                    let a1rd1 = a1p_base.add(a1r1);

                    for k in 0..step {
                        let raw = _mm_unpacklo_ps(_mm_load_ss(l_s.add(k)), _mm_load_ss(r_s.add(k)));
                        let in_v = _mm_andnot_ps(_mm_cmple_ps(_mm_andnot_ps(sign_mask, raw), thr_v), raw);
                        let e = if FRAC_LN {
                            let s0 = _mm_unpacklo_ps(_mm_load_ss(l0rd.add(k)), _mm_load_ss(l1rd.add(k)));
                            let s1 = _mm_unpacklo_ps(_mm_load_ss(l0rd1.add(k)), _mm_load_ss(l1rd1.add(k)));
                            _mm_add_ps(_mm_mul_ps(omf1_v, s0), _mm_mul_ps(f1_v, s1))
                        } else {
                            _mm_unpacklo_ps(_mm_load_ss(l0rd.add(k)), _mm_load_ss(l1rd.add(k)))
                        };
                        last_e = e;

                        let src_v = if PING_PONG {
                            let il_b = _mm_shuffle_ps::<0x00>(in_v, in_v);
                            let ir_b = _mm_shuffle_ps::<0x55>(in_v, in_v);
                            _mm_add_ps(_mm_mul_ps(ir_b, w_r_v), _mm_mul_ps(il_b, w_l_v))
                        } else if has_src_ov {
                            _mm_unpacklo_ps(_mm_load_ss(sl_s.add(k)), _mm_load_ss(sr_s.add(k)))
                        } else {
                            in_v
                        };

                        let hx = _mm_mul_ps(e, fb_v);
                        let hy = ftz2(_mm_add_ps(_mm_add_ps(_mm_mul_ps(hp_b0, hx), _mm_mul_ps(hp_b1, hp_x1)), _mm_mul_ps(hp_a1, hp_y1)), sign_mask, min_pos);
                        hp_x1 = hx;
                        hp_y1 = hy;
                        let mut v = _mm_add_ps(_mm_mul_ps(src_v, inp_v), hy);

                        if !svf_off {
                            let v3 = _mm_sub_ps(v, svf_c2);
                            let v1 = _mm_add_ps(_mm_mul_ps(svf_c1, svf_a1), _mm_mul_ps(svf_a2, v3));
                            let v2 = _mm_add_ps(_mm_add_ps(_mm_mul_ps(svf_c1, svf_a2), svf_c2), _mm_mul_ps(v3, svf_a3));
                            svf_c1 = ftz2(_mm_sub_ps(_mm_add_ps(v1, v1), svf_c1), sign_mask, min_pos);
                            svf_c2 = ftz2(_mm_sub_ps(_mm_add_ps(v2, v2), svf_c2), sign_mask, min_pos);
                            v = _mm_add_ps(_mm_add_ps(_mm_mul_ps(v1, svf_m1), _mm_mul_ps(v, svf_m0)), _mm_mul_ps(v2, svf_m2));
                        }

                        if saturate {
                            let ge0 = _mm_cmpge_ps(v, zero_v);
                            let av = _mm_or_ps(_mm_and_ps(ge0, v), _mm_andnot_ps(ge0, _mm_sub_ps(zero_v, v)));
                            let knee = _mm_or_ps(_mm_and_ps(ge0, pos_knee), _mm_andnot_ps(ge0, neg_knee));
                            let span = _mm_or_ps(_mm_and_ps(ge0, pos_span), _mm_andnot_ps(ge0, neg_span));
                            let curve = _mm_or_ps(_mm_and_ps(ge0, pos_curve), _mm_andnot_ps(ge0, neg_curve));
                            let d = _mm_min_ps(_mm_sub_ps(av, knee), span);
                            let shaped = _mm_add_ps(_mm_mul_ps(_mm_sub_ps(one_v, _mm_mul_ps(d, curve)), d), knee);
                            let lt = _mm_cmplt_ps(av, knee);
                            let mag = _mm_or_ps(_mm_and_ps(lt, av), _mm_andnot_ps(lt, shaped));
                            let signed = _mm_or_ps(_mm_and_ps(ge0, mag), _mm_andnot_ps(ge0, _mm_xor_ps(mag, sign_mask)));
                            v = _mm_mul_ps(signed, dist_gain);
                        } else {
                            let mut sv = if ceil_one { v } else { _mm_div_ps(v, ceil_v) };
                            let a = _mm_andnot_ps(sign_mask, sv);
                            let d = _mm_sub_ps(a, env_v);
                            let ge = _mm_cmpge_ps(a, env_v);
                            let coeff = _mm_or_ps(_mm_and_ps(ge, atk_v), _mm_andnot_ps(ge, rel_v));
                            env_v = ftz2(_mm_add_ps(env_v, _mm_mul_ps(d, coeff)), sign_mask, min_pos);
                            let gt = _mm_cmpgt_ps(env_v, one_v);
                            if _mm_movemask_ps(gt) & 3 != 0 {
                                let div = _mm_or_ps(_mm_and_ps(gt, env_v), _mm_andnot_ps(gt, one_v));
                                sv = _mm_div_ps(sv, div);
                            }
                            v = if ceil_one { sv } else { _mm_mul_ps(ceil_v, sv) };
                        }

                        let z = if FRAC_AP {
                            let zs0 = _mm_unpacklo_ps(_mm_load_ss(a0rd.add(k)), _mm_load_ss(a1rd.add(k)));
                            let zs1 = _mm_unpacklo_ps(_mm_load_ss(a0rd1.add(k)), _mm_load_ss(a1rd1.add(k)));
                            _mm_add_ps(_mm_mul_ps(omf0_v, zs0), _mm_mul_ps(f0_v, zs1))
                        } else {
                            _mm_unpacklo_ps(_mm_load_ss(a0rd.add(k)), _mm_load_ss(a1rd.add(k)))
                        };
                        let x = if h_zero {
                            let wv = ftz2(v, sign_mask, min_pos);
                            _mm_store_ss(a0w.add(k), wv);
                            _mm_store_ss(a1w.add(k), _mm_shuffle_ps::<0x55>(wv, wv));
                            z
                        } else {
                            let wv = ftz2(_mm_sub_ps(v, _mm_mul_ps(z, h_v)), sign_mask, min_pos);
                            _mm_store_ss(a0w.add(k), wv);
                            _mm_store_ss(a1w.add(k), _mm_shuffle_ps::<0x55>(wv, wv));
                            _mm_add_ps(_mm_mul_ps(omh2_v, z), _mm_mul_ps(h_v, v))
                        };

                        let xw = ftz2(x, sign_mask, min_pos);
                        if PING_PONG {
                            _mm_store_ss(l1w.add(k), xw);
                            _mm_store_ss(l0w.add(k), _mm_shuffle_ps::<0x55>(xw, xw));
                        } else {
                            _mm_store_ss(l0w.add(k), xw);
                            _mm_store_ss(l1w.add(k), _mm_shuffle_ps::<0x55>(xw, xw));
                        }

                        let y = if tone_flat {
                            e
                        } else {
                            let ty = ftz2(_mm_add_ps(_mm_add_ps(_mm_mul_ps(t_b0, e), _mm_mul_ps(t_b1, t_x1)), _mm_mul_ps(t_a1, t_y1)), sign_mask, min_pos);
                            t_x1 = e;
                            t_y1 = ty;
                            ty
                        };

                        let y_swap = _mm_shuffle_ps::<0x01>(y, y);
                        let out_v = if PING_PONG {
                            let mut o = _mm_add_ps(_mm_mul_ps(straight_v, y), _mm_mul_ps(crossed_v, y_swap));
                            if saturate {
                                let a = _mm_andnot_ps(sign_mask, o);
                                let d = _mm_sub_ps(a, env_v);
                                let ge = _mm_cmpge_ps(a, env_v);
                                let coeff = _mm_or_ps(_mm_and_ps(ge, atk_v), _mm_andnot_ps(ge, rel_v));
                                env_v = ftz2(_mm_add_ps(env_v, _mm_mul_ps(d, coeff)), sign_mask, min_pos);
                                let gt = _mm_cmpgt_ps(env_v, one_v);
                                if _mm_movemask_ps(gt) & 3 != 0 {
                                    let div = _mm_or_ps(_mm_and_ps(gt, env_v), _mm_andnot_ps(gt, one_v));
                                    o = _mm_div_ps(o, div);
                                }
                            }
                            _mm_add_ps(_mm_mul_ps(in_v, dry_v), _mm_mul_ps(o, wet_v))
                        } else {
                            let o = _mm_add_ps(_mm_mul_ps(crossed_v, y_swap), _mm_mul_ps(straight_v, y));
                            _mm_add_ps(_mm_mul_ps(o, wet_v), _mm_mul_ps(in_v, dry_v))
                        };

                        _mm_store_ss(l_s.add(k), out_v);
                        _mm_store_ss(r_s.add(k), _mm_shuffle_ps::<0x55>(out_v, out_v));
                    }

                    i += step;
                    l0p += step;
                    if l0p == ln0_len { l0p = 0; }
                    l0r += step;
                    if l0r == ln0_len { l0r = 0; }
                    l1p += step;
                    if l1p == ln1_len { l1p = 0; }
                    l1r += step;
                    if l1r == ln1_len { l1r = 0; }
                    if FRAC_LN {
                        l0r1 += step;
                        if l0r1 == ln0_len { l0r1 = 0; }
                        l1r1 += step;
                        if l1r1 == ln1_len { l1r1 = 0; }
                    }
                    a0p += step;
                    if a0p == ap0_len { a0p = 0; }
                    a0r += step;
                    if a0r == ap0_len { a0r = 0; }
                    a1p += step;
                    if a1p == ap1_len { a1p = 0; }
                    a1r += step;
                    if a1r == ap1_len { a1r = 0; }
                    if FRAC_AP {
                        a0r1 += step;
                        if a0r1 == ap0_len { a0r1 = 0; }
                        a1r1 += step;
                        if a1r1 == ap1_len { a1r1 = 0; }
                    }
                }

                let mut tmp = [0.0f32; 4];
                _mm_storeu_ps(tmp.as_mut_ptr(), hp_x1);
                (hp[0].x1, hp[1].x1) = (tmp[0], tmp[1]);
                _mm_storeu_ps(tmp.as_mut_ptr(), hp_y1);
                (hp[0].y1, hp[1].y1) = (tmp[0], tmp[1]);
                _mm_storeu_ps(tmp.as_mut_ptr(), svf_c1);
                (svf[0].c1, svf[1].c1) = (tmp[0], tmp[1]);
                _mm_storeu_ps(tmp.as_mut_ptr(), svf_c2);
                (svf[0].c2, svf[1].c2) = (tmp[0], tmp[1]);
                _mm_storeu_ps(tmp.as_mut_ptr(), env_v);
                (*env0, *env1) = (tmp[0], tmp[1]);
                if tone_flat {
                    _mm_storeu_ps(tmp.as_mut_ptr(), last_e);
                    (tone[0].x1, tone[0].y1, tone[1].x1, tone[1].y1) = (tmp[0], tmp[0], tmp[1], tmp[1]);
                } else {
                    _mm_storeu_ps(tmp.as_mut_ptr(), t_x1);
                    (tone[0].x1, tone[1].x1) = (tmp[0], tmp[1]);
                    _mm_storeu_ps(tmp.as_mut_ptr(), t_y1);
                    (tone[0].y1, tone[1].y1) = (tmp[0], tmp[1]);
                }
            }
            *ln0_p = l0p;
            *ln1_p = l1p;
            *ap0_p = a0p;
            *ap1_p = a1p;
        }

        #[cfg(target_arch = "x86_64")]
        #[allow(clippy::too_many_arguments)]
        unsafe fn dispatch_stereo_static_sse2<const PING_PONG: bool>(
            left: &mut [f32],
            right: &mut [f32],
            src_override: Option<(&[f32], &[f32])>,
            ln0_b: &mut [f32],
            ln0_p: &mut usize,
            ln1_b: &mut [f32],
            ln1_p: &mut usize,
            ap0_b: &mut [f32],
            ap0_p: &mut usize,
            ap1_b: &mut [f32],
            ap1_p: &mut usize,
            d0: f32,
            d1: f32,
            hp: &mut [OnePole; 2],
            svf: &mut [Svf; 2],
            tone: &mut [OnePole; 2],
            env0: &mut f32,
            env1: &mut f32,
            inp_g: f32,
            fb: f32,
            svf_k: &SvfCoefs,
            saturate: bool,
            dist: &Distortion,
            ceil: f32,
            ceil_one: bool,
            attack: f32,
            release: f32,
            h: f32,
            omh2: f32,
            dry: f32,
            wet: f32,
            straight: f32,
            crossed: f32,
            w_ll: f32,
            w_lr: f32,
            w_rr: f32,
            w_rl: f32,
        ) {
            let j0 = if d0 > 0.0 { d0 as usize } else { 0 };
            let f0 = d0 - j0 as f32;
            let j1 = if d1 > 0.0 { d1 as usize } else { 0 };
            let f1 = d1 - j1 as f32;
            unsafe {
                match (f1 != 0.0, f0 != 0.0) {
                    (false, false) => process_stereo_static_sse2::<PING_PONG, false, false>(
                        left, right, src_override, ln0_b, ln0_p, ln1_b, ln1_p, ap0_b, ap0_p, ap1_b, ap1_p,
                        j0, 0.0, j1, 0.0, hp, svf, tone, env0, env1,
                        inp_g, fb, svf_k, saturate, dist, ceil, ceil_one, attack, release,
                        h, omh2, dry, wet, straight, crossed, w_ll, w_lr, w_rr, w_rl,
                    ),
                    (true, false) => process_stereo_static_sse2::<PING_PONG, true, false>(
                        left, right, src_override, ln0_b, ln0_p, ln1_b, ln1_p, ap0_b, ap0_p, ap1_b, ap1_p,
                        j0, 0.0, j1, f1, hp, svf, tone, env0, env1,
                        inp_g, fb, svf_k, saturate, dist, ceil, ceil_one, attack, release,
                        h, omh2, dry, wet, straight, crossed, w_ll, w_lr, w_rr, w_rl,
                    ),
                    (false, true) => process_stereo_static_sse2::<PING_PONG, false, true>(
                        left, right, src_override, ln0_b, ln0_p, ln1_b, ln1_p, ap0_b, ap0_p, ap1_b, ap1_p,
                        j0, f0, j1, 0.0, hp, svf, tone, env0, env1,
                        inp_g, fb, svf_k, saturate, dist, ceil, ceil_one, attack, release,
                        h, omh2, dry, wet, straight, crossed, w_ll, w_lr, w_rr, w_rl,
                    ),
                    (true, true) => process_stereo_static_sse2::<PING_PONG, true, true>(
                        left, right, src_override, ln0_b, ln0_p, ln1_b, ln1_p, ap0_b, ap0_p, ap1_b, ap1_p,
                        j0, f0, j1, f1, hp, svf, tone, env0, env1,
                        inp_g, fb, svf_k, saturate, dist, ceil, ceil_one, attack, release,
                        h, omh2, dry, wet, straight, crossed, w_ll, w_lr, w_rr, w_rl,
                    ),
                }
            }
        }

        match self.kind {
            MONO => {
                self.allpass[0][0].ensure(need_ap, 32768);
                self.lines[0].ensure(max_d[1].max(max_d[2]) + 1, max_line);
                let ap_buf = &mut self.allpass[0][0].buf;
                let mut ap_pos = self.allpass[0][0].pos;
                let ap_len = ap_buf.len();
                let ln_buf = &mut self.lines[0].buf;
                let mut ln_pos = self.lines[0].pos;
                let ln_len = ln_buf.len();
                if max_d[0] + 1 >= ap_len || max_d[1].max(max_d[2]) + 1 >= ln_len {
                    self.frame -= n as u64;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        (*l, *r) = self.frame(*l, *r);
                    }
                    return;
                }
                let pan_lt = self.pan < 0.5;
                let mut hp0 = self.hp[0];
                let mut svf0 = self.svf[0];
                let mut tone0 = self.tone[0];
                let mut tone1 = self.tone[1];
                let tone_flat = tone0.is_flat() && tone1.is_flat();
                let mut env0 = self.shaper[0].env;
                let static_int = !gliding
                    && (live[0] as f32).fract() == 0.0
                    && (live[1] as f32).fract() == 0.0
                    && (live[2] as f32).fract() == 0.0;
                if static_int {
                    let j0 = (live[0] as f32).max(0.0) as usize;
                    let j1 = (live[1] as f32).max(0.0) as usize;
                    let j2 = (live[2] as f32).max(0.0) as usize;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let m = ((il + ir) * 0.5) * inp_g;
                        let e1 = ring_r_int(ln_buf, ln_len, ln_pos, j1);
                        let e2 = ring_r_int(ln_buf, ln_len, ln_pos, j2);
                        let feed = if pan_lt { e2 } else { e1 };
                        let x = hp0.run(fb * feed) + m;
                        let x = shape_inline(x, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let x = if svf_off { x } else { svf0.run(x, &svf_k) };
                        let z = ring_r_int(ap_buf, ap_len, ap_pos, j0);
                        let x = if h == 0.0 {
                            ring_w(ap_buf, ap_len, &mut ap_pos, x);
                            z
                        } else {
                            ring_w(ap_buf, ap_len, &mut ap_pos, x - z * h);
                            omh2 * z + h * x
                        };
                        ring_w(ln_buf, ln_len, &mut ln_pos, x);
                        let (yl, yr) = if tone_flat {
                            (e1, e2)
                        } else {
                            (tone0.run(e1), tone1.run(e2))
                        };
                        *l = (crossed * yr + straight * yl) * wet + il * dry;
                        *r = (crossed * yl + straight * yr) * wet + ir * dry;
                    }
                    if tone_flat {
                        let e1 = ring_r_int(ln_buf, ln_len, if ln_pos == 0 { ln_len - 1 } else { ln_pos - 1 }, j1);
                        let e2 = ring_r_int(ln_buf, ln_len, if ln_pos == 0 { ln_len - 1 } else { ln_pos - 1 }, j2);
                        (tone0.x1, tone0.y1, tone1.x1, tone1.y1) = (e1, e1, e2, e2);
                    }
                } else {
                    let mut moving = gliding;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        if moving {
                            moving = step_glide(&mut live, &tgt, glide);
                        }
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let m = ((il + ir) * 0.5) * inp_g;
                        let e1 = ring_r_frac(ln_buf, ln_len, ln_pos, live[1] as f32);
                        let e2 = ring_r_frac(ln_buf, ln_len, ln_pos, live[2] as f32);
                        let feed = if pan_lt { e2 } else { e1 };
                        let x = hp0.run(fb * feed) + m;
                        let x = shape_inline(x, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let x = if svf_off { x } else { svf0.run(x, &svf_k) };
                        let z = ring_r_frac(ap_buf, ap_len, ap_pos, live[0] as f32);
                        let x = if h == 0.0 {
                            ring_w(ap_buf, ap_len, &mut ap_pos, x);
                            z
                        } else {
                            ring_w(ap_buf, ap_len, &mut ap_pos, x - z * h);
                            omh2 * z + h * x
                        };
                        ring_w(ln_buf, ln_len, &mut ln_pos, x);
                        let yl = tone0.run(e1);
                        let yr = tone1.run(e2);
                        *l = (crossed * yr + straight * yl) * wet + il * dry;
                        *r = (crossed * yl + straight * yr) * wet + ir * dry;
                    }
                    self.times_moving = moving;
                    self.sets[0].live = live;
                }
                self.allpass[0][0].pos = ap_pos;
                self.lines[0].pos = ln_pos;
                self.hp[0] = hp0;
                self.svf[0] = svf0;
                self.tone[0] = tone0;
                self.tone[1] = tone1;
                self.shaper[0].env = env0;
            }
            TRUE_STEREO => {
                self.inputs[0].ensure(max_d[2] + 1, max_line);
                self.inputs[1].ensure(max_d[3] + 1, max_line);
                self.allpass[0][0].ensure(need_ap, 32768);
                self.allpass[1][0].ensure(need_ap, 32768);
                self.lines[0].ensure(max_d[1] + 1, max_line);
                self.lines[1].ensure(max_d[1] + 1, max_line);
                let [in0, in1] = &mut self.inputs;
                let [ap0s, ap1s] = &mut self.allpass;
                let ap0 = &mut ap0s[0];
                let ap1 = &mut ap1s[0];
                let [ln0, ln1] = &mut self.lines;
                if max_d[2] + 1 >= in0.buf.len()
                    || max_d[3] + 1 >= in1.buf.len()
                    || max_d[0] + 1 >= ap0.buf.len()
                    || max_d[0] + 1 >= ap1.buf.len()
                    || max_d[1] + 1 >= ln0.buf.len()
                    || max_d[1] + 1 >= ln1.buf.len()
                {
                    self.frame -= n as u64;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        (*l, *r) = self.frame(*l, *r);
                    }
                    return;
                }
                #[cfg(target_arch = "x86_64")]
                if !gliding {
                    let d0 = live[0] as f32;
                    let d1 = live[1] as f32;
                    let d2 = live[2] as f32;
                    let d3 = live[3] as f32;
                    let mut env0 = self.shaper[0].env;
                    let mut env1 = self.shaper[1].env;
                    if d2 == 1.0 && d3 == 1.0 {
                        ring_advance_input(in0, left);
                        ring_advance_input(in1, right);
                        // SAFETY: SSE2 is baseline on x86_64; max_d[0] + 1 < ap_len, max_d[1] + 1 < ln_len checked above.
                        unsafe {
                            dispatch_stereo_static_sse2::<false>(
                                left, right, None,
                                &mut ln0.buf, &mut ln0.pos,
                                &mut ln1.buf, &mut ln1.pos,
                                &mut ap0.buf, &mut ap0.pos,
                                &mut ap1.buf, &mut ap1.pos,
                                d0, d1,
                                &mut self.hp, &mut self.svf, &mut self.tone,
                                &mut env0, &mut env1,
                                inp_g, fb, &svf_k, saturate, &dist, ceil, ceil_one, attack, release,
                                h, omh2, dry, wet, straight, crossed,
                                0.0, 0.0, 0.0, 0.0,
                            );
                        }
                    } else {
                        let mut nv_l = [0.0f32; 64];
                        let mut nv_r = [0.0f32; 64];
                        let mut off = 0;
                        while off < n {
                            let k = (n - off).min(64);
                            let sl = &mut left[off..off + k];
                            let sr = &mut right[off..off + k];
                            ring_delay_input(in0, sl, &mut nv_l[..k], d2);
                            ring_delay_input(in1, sr, &mut nv_r[..k], d3);
                            // SAFETY: SSE2 is baseline on x86_64; max_d bounds checked above.
                            unsafe {
                                dispatch_stereo_static_sse2::<false>(
                                    sl, sr, Some((&nv_l[..k], &nv_r[..k])),
                                    &mut ln0.buf, &mut ln0.pos,
                                    &mut ln1.buf, &mut ln1.pos,
                                    &mut ap0.buf, &mut ap0.pos,
                                    &mut ap1.buf, &mut ap1.pos,
                                    d0, d1,
                                    &mut self.hp, &mut self.svf, &mut self.tone,
                                    &mut env0, &mut env1,
                                    inp_g, fb, &svf_k, saturate, &dist, ceil, ceil_one, attack, release,
                                    h, omh2, dry, wet, straight, crossed,
                                    0.0, 0.0, 0.0, 0.0,
                                );
                            }
                            off += k;
                        }
                    }
                    self.shaper[0].env = env0;
                    self.shaper[1].env = env1;
                    return;
                }
                let static_int = !gliding
                    && (live[0] as f32).fract() == 0.0
                    && (live[1] as f32).fract() == 0.0
                    && (live[2] as f32).fract() == 0.0
                    && (live[3] as f32).fract() == 0.0;
                let (in0_len, mut in0_p, in0_b) = (in0.buf.len(), in0.pos, &mut in0.buf[..]);
                let (in1_len, mut in1_p, in1_b) = (in1.buf.len(), in1.pos, &mut in1.buf[..]);
                let (ap0_len, mut ap0_p, ap0_b) = (ap0.buf.len(), ap0.pos, &mut ap0.buf[..]);
                let (ap1_len, mut ap1_p, ap1_b) = (ap1.buf.len(), ap1.pos, &mut ap1.buf[..]);
                let (ln0_len, mut ln0_p, ln0_b) = (ln0.buf.len(), ln0.pos, &mut ln0.buf[..]);
                let (ln1_len, mut ln1_p, ln1_b) = (ln1.buf.len(), ln1.pos, &mut ln1.buf[..]);
                let mut hp0 = self.hp[0];
                let mut hp1 = self.hp[1];
                let mut svf0 = self.svf[0];
                let mut svf1 = self.svf[1];
                let mut tone0 = self.tone[0];
                let mut tone1 = self.tone[1];
                let mut env0 = self.shaper[0].env;
                let mut env1 = self.shaper[1].env;
                if static_int {
                    let j0 = (live[0] as f32).max(0.0) as usize;
                    let j1 = (live[1] as f32).max(0.0) as usize;
                    let j2 = (live[2] as f32).max(0.0) as usize;
                    let j3 = (live[3] as f32).max(0.0) as usize;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let e0 = ring_r_int(ln0_b, ln0_len, ln0_p, j1);
                        let e1 = ring_r_int(ln1_b, ln1_len, ln1_p, j1);
                        ring_w(in0_b, in0_len, &mut in0_p, il);
                        let nv0 = ring_r_int(in0_b, in0_len, in0_p, j2);
                        let v0 = nv0 * inp_g + hp0.run(e0 * fb);
                        let v0 = if svf_off { v0 } else { svf0.run(v0, &svf_k) };
                        let v0 = shape_inline(v0, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let z0 = ring_r_int(ap0_b, ap0_len, ap0_p, j0);
                        let x0 = if h == 0.0 {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0);
                            z0
                        } else {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0 - z0 * h);
                            omh2 * z0 + h * v0
                        };

                        ring_w(in1_b, in1_len, &mut in1_p, ir);
                        let nv1 = ring_r_int(in1_b, in1_len, in1_p, j3);
                        let v1 = nv1 * inp_g + hp1.run(e1 * fb);
                        let v1 = if svf_off { v1 } else { svf1.run(v1, &svf_k) };
                        let v1 = shape_inline(v1, &mut env1, saturate, &dist, ceil, ceil_one, attack, release);
                        let z1 = ring_r_int(ap1_b, ap1_len, ap1_p, j0);
                        let x1 = if h == 0.0 {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1);
                            z1
                        } else {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1 - z1 * h);
                            omh2 * z1 + h * v1
                        };

                        ring_w(ln0_b, ln0_len, &mut ln0_p, x0);
                        ring_w(ln1_b, ln1_len, &mut ln1_p, x1);
                        let yl = tone0.run(e0);
                        let yr = tone1.run(e1);
                        *l = (crossed * yr + straight * yl) * wet + il * dry;
                        *r = (crossed * yl + straight * yr) * wet + ir * dry;
                    }
                } else {
                    let mut moving = gliding;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        if moving {
                            moving = step_glide(&mut live, &tgt, glide);
                        }
                        let d0 = live[0] as f32;
                        let d1 = live[1] as f32;
                        let d2 = live[2] as f32;
                        let d3 = live[3] as f32;
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let e0 = ring_r_frac(ln0_b, ln0_len, ln0_p, d1);
                        let e1 = ring_r_frac(ln1_b, ln1_len, ln1_p, d1);

                        ring_w(in0_b, in0_len, &mut in0_p, il);
                        let nv0 = ring_r_frac(in0_b, in0_len, in0_p, d2);
                        let v0 = nv0 * inp_g + hp0.run(e0 * fb);
                        let v0 = if svf_off { v0 } else { svf0.run(v0, &svf_k) };
                        let v0 = shape_inline(v0, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let z0 = ring_r_frac(ap0_b, ap0_len, ap0_p, d0);
                        let x0 = if h == 0.0 {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0);
                            z0
                        } else {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0 - z0 * h);
                            omh2 * z0 + h * v0
                        };

                        ring_w(in1_b, in1_len, &mut in1_p, ir);
                        let nv1 = ring_r_frac(in1_b, in1_len, in1_p, d3);
                        let v1 = nv1 * inp_g + hp1.run(e1 * fb);
                        let v1 = if svf_off { v1 } else { svf1.run(v1, &svf_k) };
                        let v1 = shape_inline(v1, &mut env1, saturate, &dist, ceil, ceil_one, attack, release);
                        let z1 = ring_r_frac(ap1_b, ap1_len, ap1_p, d0);
                        let x1 = if h == 0.0 {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1);
                            z1
                        } else {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1 - z1 * h);
                            omh2 * z1 + h * v1
                        };

                        ring_w(ln0_b, ln0_len, &mut ln0_p, x0);
                        ring_w(ln1_b, ln1_len, &mut ln1_p, x1);
                        let yl = tone0.run(e0);
                        let yr = tone1.run(e1);
                        *l = (crossed * yr + straight * yl) * wet + il * dry;
                        *r = (crossed * yl + straight * yr) * wet + ir * dry;
                    }
                    self.times_moving = moving;
                    self.sets[0].live = live;
                }
                in0.pos = in0_p;
                in1.pos = in1_p;
                ap0.pos = ap0_p;
                ap1.pos = ap1_p;
                ln0.pos = ln0_p;
                ln1.pos = ln1_p;
                self.hp[0] = hp0;
                self.hp[1] = hp1;
                self.svf[0] = svf0;
                self.svf[1] = svf1;
                self.tone[0] = tone0;
                self.tone[1] = tone1;
                self.shaper[0].env = env0;
                self.shaper[1].env = env1;
            }
            PING_PONG => {
                self.allpass[0][0].ensure(need_ap, 32768);
                self.allpass[1][0].ensure(need_ap, 32768);
                self.lines[0].ensure(max_d[1] + 1, max_line);
                self.lines[1].ensure(max_d[1] + 1, max_line);
                let [ap0s, ap1s] = &mut self.allpass;
                let ap0 = &mut ap0s[0];
                let ap1 = &mut ap1s[0];
                let [ln0, ln1] = &mut self.lines;
                if max_d[0] + 1 >= ap0.buf.len()
                    || max_d[0] + 1 >= ap1.buf.len()
                    || max_d[1] + 1 >= ln0.buf.len()
                    || max_d[1] + 1 >= ln1.buf.len()
                {
                    self.frame -= n as u64;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        (*l, *r) = self.frame(*l, *r);
                    }
                    return;
                }
                let (w_rl, w_ll, w_rr, w_lr) = (self.w_rl, self.w_ll, self.w_rr, self.w_lr);
                #[cfg(target_arch = "x86_64")]
                if !gliding {
                    let d0 = live[0] as f32;
                    let d1 = live[1] as f32;
                    let mut env0 = self.shaper[0].env;
                    let mut env1 = self.shaper[1].env;
                    // SAFETY: SSE2 is baseline on x86_64; max_d[0] + 1 < ap_len, max_d[1] + 1 < ln_len checked above.
                    unsafe {
                        dispatch_stereo_static_sse2::<true>(
                            left, right, None,
                            &mut ln0.buf, &mut ln0.pos,
                            &mut ln1.buf, &mut ln1.pos,
                            &mut ap0.buf, &mut ap0.pos,
                            &mut ap1.buf, &mut ap1.pos,
                            d0, d1,
                            &mut self.hp, &mut self.svf, &mut self.tone,
                            &mut env0, &mut env1,
                            inp_g, fb, &svf_k, saturate, &dist, ceil, ceil_one, attack, release,
                            h, omh2, dry, wet, straight, crossed,
                            w_ll, w_lr, w_rr, w_rl,
                        );
                    }
                    self.shaper[0].env = env0;
                    self.shaper[1].env = env1;
                    return;
                }
                let static_int = !gliding && (live[0] as f32).fract() == 0.0 && (live[1] as f32).fract() == 0.0;
                let (ap0_len, mut ap0_p, ap0_b) = (ap0.buf.len(), ap0.pos, &mut ap0.buf[..]);
                let (ap1_len, mut ap1_p, ap1_b) = (ap1.buf.len(), ap1.pos, &mut ap1.buf[..]);
                let (ln0_len, mut ln0_p, ln0_b) = (ln0.buf.len(), ln0.pos, &mut ln0.buf[..]);
                let (ln1_len, mut ln1_p, ln1_b) = (ln1.buf.len(), ln1.pos, &mut ln1.buf[..]);
                let mut hp0 = self.hp[0];
                let mut hp1 = self.hp[1];
                let mut svf0 = self.svf[0];
                let mut svf1 = self.svf[1];
                let mut tone0 = self.tone[0];
                let mut tone1 = self.tone[1];
                let mut env0 = self.shaper[0].env;
                let mut env1 = self.shaper[1].env;
                if static_int {
                    let j0 = (live[0] as f32).max(0.0) as usize;
                    let j1 = (live[1] as f32).max(0.0) as usize;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let e0 = ring_r_int(ln0_b, ln0_len, ln0_p, j1);
                        let e1 = ring_r_int(ln1_b, ln1_len, ln1_p, j1);
                        let to0 = ir * w_rl + il * w_ll;
                        let to1 = ir * w_rr + il * w_lr;

                        let v0 = to0 * inp_g + hp0.run(e0 * fb);
                        let v0 = if svf_off { v0 } else { svf0.run(v0, &svf_k) };
                        let v0 = shape_inline(v0, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let z0 = ring_r_int(ap0_b, ap0_len, ap0_p, j0);
                        let x0 = if h == 0.0 {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0);
                            z0
                        } else {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0 - z0 * h);
                            omh2 * z0 + h * v0
                        };

                        let v1 = to1 * inp_g + hp1.run(e1 * fb);
                        let v1 = if svf_off { v1 } else { svf1.run(v1, &svf_k) };
                        let v1 = shape_inline(v1, &mut env1, saturate, &dist, ceil, ceil_one, attack, release);
                        let z1 = ring_r_int(ap1_b, ap1_len, ap1_p, j0);
                        let x1 = if h == 0.0 {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1);
                            z1
                        } else {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1 - z1 * h);
                            omh2 * z1 + h * v1
                        };

                        ring_w(ln1_b, ln1_len, &mut ln1_p, x0);
                        ring_w(ln0_b, ln0_len, &mut ln0_p, x1);
                        let y0 = tone0.run(e0);
                        let y1 = tone1.run(e1);
                        let mut o0 = straight * y0 + crossed * y1;
                        let mut o1 = straight * y1 + crossed * y0;
                        if saturate {
                            let a0 = o0.abs();
                            env0 = ftz(env0 + (a0 - env0) * if a0 >= env0 { attack } else { release });
                            if env0 > 1.0 {
                                o0 /= env0;
                            }
                            let a1 = o1.abs();
                            env1 = ftz(env1 + (a1 - env1) * if a1 >= env1 { attack } else { release });
                            if env1 > 1.0 {
                                o1 /= env1;
                            }
                        }
                        *l = il * dry + o0 * wet;
                        *r = ir * dry + o1 * wet;
                    }
                } else {
                    let mut moving = gliding;
                    for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                        if moving {
                            moving = step_glide(&mut live, &tgt, glide);
                        }
                        let d0 = live[0] as f32;
                        let d1 = live[1] as f32;
                        let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                        let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                        let e0 = ring_r_frac(ln0_b, ln0_len, ln0_p, d1);
                        let e1 = ring_r_frac(ln1_b, ln1_len, ln1_p, d1);
                        let to0 = ir * w_rl + il * w_ll;
                        let to1 = ir * w_rr + il * w_lr;

                        let v0 = to0 * inp_g + hp0.run(e0 * fb);
                        let v0 = if svf_off { v0 } else { svf0.run(v0, &svf_k) };
                        let v0 = shape_inline(v0, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                        let z0 = ring_r_frac(ap0_b, ap0_len, ap0_p, d0);
                        let x0 = if h == 0.0 {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0);
                            z0
                        } else {
                            ring_w(ap0_b, ap0_len, &mut ap0_p, v0 - z0 * h);
                            omh2 * z0 + h * v0
                        };

                        let v1 = to1 * inp_g + hp1.run(e1 * fb);
                        let v1 = if svf_off { v1 } else { svf1.run(v1, &svf_k) };
                        let v1 = shape_inline(v1, &mut env1, saturate, &dist, ceil, ceil_one, attack, release);
                        let z1 = ring_r_frac(ap1_b, ap1_len, ap1_p, d0);
                        let x1 = if h == 0.0 {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1);
                            z1
                        } else {
                            ring_w(ap1_b, ap1_len, &mut ap1_p, v1 - z1 * h);
                            omh2 * z1 + h * v1
                        };

                        ring_w(ln1_b, ln1_len, &mut ln1_p, x0);
                        ring_w(ln0_b, ln0_len, &mut ln0_p, x1);
                        let y0 = tone0.run(e0);
                        let y1 = tone1.run(e1);
                        let mut o0 = straight * y0 + crossed * y1;
                        let mut o1 = straight * y1 + crossed * y0;
                        if saturate {
                            let a0 = o0.abs();
                            env0 = ftz(env0 + (a0 - env0) * if a0 >= env0 { attack } else { release });
                            if env0 > 1.0 {
                                o0 /= env0;
                            }
                            let a1 = o1.abs();
                            env1 = ftz(env1 + (a1 - env1) * if a1 >= env1 { attack } else { release });
                            if env1 > 1.0 {
                                o1 /= env1;
                            }
                        }
                        *l = il * dry + o0 * wet;
                        *r = ir * dry + o1 * wet;
                    }
                    self.times_moving = moving;
                    self.sets[0].live = live;
                }
                ap0.pos = ap0_p;
                ap1.pos = ap1_p;
                ln0.pos = ln0_p;
                ln1.pos = ln1_p;
                self.hp[0] = hp0;
                self.hp[1] = hp1;
                self.svf[0] = svf0;
                self.svf[1] = svf1;
                self.tone[0] = tone0;
                self.tone[1] = tone1;
                self.shaper[0].env = env0;
                self.shaper[1].env = env1;
            }
            _ => {
                let mut svf0 = self.svf[0];
                let mut svf1 = self.svf[1];
                let mut tone0 = self.tone[0];
                let mut tone1 = self.tone[1];
                let mut env0 = self.shaper[0].env;
                let mut env1 = self.shaper[1].env;
                if gliding {
                    let mut moving = true;
                    for _ in 0..n {
                        if moving {
                            moving = step_glide(&mut live, &tgt, glide);
                        }
                    }
                    self.times_moving = moving;
                    self.sets[0].live = live;
                }
                for (l, r) in left.iter_mut().zip(right.iter_mut()) {
                    let il = if l.abs() <= 9.999_999_8e-14 { 0.0 } else { *l };
                    let ir = if r.abs() <= 9.999_999_8e-14 { 0.0 } else { *r };
                    let f0 = if svf_off { il } else { svf0.run(il, &svf_k) };
                    let sh0 = shape_inline(f0, &mut env0, saturate, &dist, ceil, ceil_one, attack, release);
                    let y0 = tone0.run(sh0);
                    let f1 = if svf_off { ir } else { svf1.run(ir, &svf_k) };
                    let sh1 = shape_inline(f1, &mut env1, saturate, &dist, ceil, ceil_one, attack, release);
                    let y1 = tone1.run(sh1);
                    *l = (crossed * y1 + straight * y0) * wet + dry * il;
                    *r = (crossed * y0 + straight * y1) * wet + dry * ir;
                }
                self.svf[0] = svf0;
                self.svf[1] = svf1;
                self.tone[0] = tone0;
                self.tone[1] = tone1;
                self.shaper[0].env = env0;
                self.shaper[1].env = env1;
            }
        }
        if in_quiet
            && !self.times_moving
            && (self.wet >= 0.01 || self.feedback == 0.0)
            && left.iter().all(|x| x.abs() <= 1e-7)
            && right.iter().all(|x| x.abs() <= 1e-7)
        {
            self.quiet_frames = self.quiet_frames.saturating_add(n);
            let flush = if self.kind == OFF {
                1024
            } else {
                let d = self.sets[0].live;
                ((d[1].max(d[2]).max(d[3]) * 2.0 + d[0]).ceil() as usize) + 2048
            };
            if self.quiet_frames >= flush {
                self.clear_energy();
            }
        } else {
            self.quiet_frames = 0;
        }
    }

    /// Runs `frames` of silence through the delay.
    pub fn preroll(&mut self, frames: usize) {
        for _ in 0..frames {
            self.frame(0.0, 0.0);
        }
    }

    /// What FL runs between loading a slot and the song: silence, then two resets.
    pub fn start(&mut self) {
        self.preroll(PREROLL);
        self.reset();
        self.reset();
        self.started = true;
    }

    /// The live delay of read `i` in the current set (frames; tests and the editor).
    pub fn live_delay(&self, i: usize) -> f64 {
        self.sets[self.current].live[i]
    }

    /// The two sets' gains (tests).
    pub fn set_gains(&self) -> [f32; 2] {
        self.gains
    }
}

impl Effect for Delay {
    /// Echoes may come after a long silence: the hold is the whole delay line.
    fn quiet_hold(&self) -> Option<f32> {
        Some((line_len(self.rate) as f64 / self.rate) as f32)
    }
    fn process(&mut self, buf: &mut [f32]) {
        if !self.started {
            self.start();
        }
        let n = buf.len() / 2;
        if n <= 512 && self.can_fast_block() {
            let mut l = [0.0f32; 512];
            let mut r = [0.0f32; 512];
            for (i, f) in buf.chunks_exact(2).enumerate() {
                l[i] = f[0];
                r[i] = f[1];
            }
            Delay::process(self, &mut l[..n], &mut r[..n]);
            for (i, f) in buf.chunks_exact_mut(2).enumerate() {
                f[0] = l[i];
                f[1] = r[i];
            }
            return;
        }
        for f in buf.chunks_exact_mut(2) {
            (f[0], f[1]) = self.frame(f[0], f[1]);
        }
    }

    fn reset(&mut self) {
        Delay::reset(self);
    }

    fn set_tempo(&mut self, bpm: f64) {
        Delay::set_tempo(self, bpm);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(pairs: &[(usize, i32)]) -> Settings {
        let mut s = Settings::default();
        for &(k, v) in pairs {
            s.v[k] = v;
        }
        s
    }

    /// A delay at 44.1 kHz past FL's start sequence.
    fn started(s: &Settings, bpm: f64) -> Delay {
        let mut d = Delay::with_settings(44100, s, bpm);
        d.start();
        d
    }

    fn impulse(d: &mut Delay, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0f32; n];
        let mut r = vec![0.0f32; n];
        l[0] = 1.0;
        r[0] = 1.0;
        d.process(&mut l, &mut r);
        (l, r)
    }

    fn first_peak(v: &[f32], from: usize) -> usize {
        from + v[from..].iter().position(|x| x.abs() > 1e-3).expect("an echo")
    }

    #[test]
    fn states_round_trip_and_newer_versions_are_not_read() {
        let s = with(&[(TYPE, 2), (TIME, 192), (TONE, -1200), (RATE_RED, 0)]);
        let b = s.to_state();
        assert_eq!(b.len(), STATE_LEN);
        assert_eq!(Settings::from_state(&b), Some(s));
        let mut v0 = b.clone();
        v0[0] = 0;
        assert_eq!(Settings::from_state(&v0), Some(s));
        let mut v2 = b;
        v2[0] = 2;
        assert_eq!(Settings::from_state(&v2), None);
        assert_eq!(Settings::from_state(&[1, 0, 0, 0]), None);
    }

    #[test]
    fn normalised_values_and_laws() {
        assert_eq!(norm(TIME, 1), 0.0);
        assert_eq!(norm(TIME, 768), 1.0);
        assert_eq!(norm(TONE, 0), 0.5);
        assert_eq!(norm(TIME, 0), 0.0, "out of range: clamped");
        assert_eq!(norm(SYNC, 1), 1.0);
        assert_eq!(four_way(norm(TYPE, 2)), 2);
        assert!((delay_seconds(0.0, false, 120.0) - 0.001).abs() < 1e-12);
        assert!((delay_seconds(1.0, false, 120.0) - 1.0).abs() < 1e-9);
        assert!((delay_seconds(0.5, false, 120.0) - 0.1495).abs() < 1e-3);
        // Synced: v / 192 beats; 192 = one beat = 0.5 s at 120 BPM.
        assert_eq!(sync_steps(norm(TIME, 192)), 192);
        assert!((delay_seconds(norm(TIME, 192), true, 120.0) - 0.5).abs() < 1e-9);
        assert_eq!(bits(1.0), 0.0);
        assert!((bits(0.0) - 2.0).abs() < 1e-6);
        assert!((lfo_period(0.0) - 8.872).abs() < 1e-6);
    }

    #[test]
    fn echoes_arrive_after_the_delay_time() {
        // True stereo, 100 ms, no feedback, dry off.
        let x = (0..768).find(|&v| delay_seconds(norm(TIME, v), false, 120.0) >= 0.1).unwrap();
        let s = with(&[(TYPE, TRUE_STEREO), (TIME, x), (FEEDBACK, 0), (DRY, 0)]);
        let mut d = started(&s, 120.0);
        let (l, r) = impulse(&mut d, 10000);
        let want = (delay_seconds(norm(TIME, x), false, 120.0) * 44100.0).trunc() as usize;
        let at = first_peak(&l, 0);
        assert!((at as i64 - want as i64).abs() <= 2, "{at} vs {want}");
        assert_eq!(first_peak(&r, 0), at);
        // No feedback: one echo only.
        assert!(l[at + 200..].iter().all(|v| v.abs() < 1e-3));
    }

    #[test]
    fn feedback_repeats_and_decays() {
        let s = with(&[(TYPE, TRUE_STEREO), (TIME, 100), (FEEDBACK, 3000), (DRY, 0), (FILTER, FILTER_OFF)]);
        let mut d = started(&s, 120.0);
        let (l, _) = impulse(&mut d, 44100);
        let e1 = first_peak(&l, 0);
        let e2 = first_peak(&l, e1 + 50);
        let p1 = l[e1 - 2..e1 + 3].iter().fold(0f32, |a, v| a.max(v.abs()));
        let p2 = l[e2 - 2..e2 + 3].iter().fold(0f32, |a, v| a.max(v.abs()));
        assert!(p2 < p1 && p2 > p1 * 0.3, "{p1} {p2}");
    }

    #[test]
    fn ping_pong_alternates_sides() {
        let s = with(&[(TYPE, PING_PONG), (TIME, 100), (FEEDBACK, 3000), (DRY, 0), (OFFSET, 0), (FILTER, FILTER_OFF)]);
        let mut d = started(&s, 120.0);
        let mut l = vec![0.0f32; 44100];
        let mut r = vec![0.0f32; 44100];
        l[0] = 1.0;
        d.process(&mut l, &mut r);
        // Pan -100 %: the left input goes into the left side, whose loop writes the right line first.
        let a = first_peak(&r, 0);
        let b = first_peak(&l, 0);
        assert!(a < b, "the first echo is on the right ({a} vs {b})");
    }

    #[test]
    fn the_first_reset_keeps_the_delays_the_second_takes_new_ones() {
        let mut d = Delay::with_settings(44100, &with(&[(TYPE, TRUE_STEREO), (KEEP_PITCH, 1)]), 120.0);
        d.start();
        let before = d.live_delay(1);
        d.apply(TIME, 400);
        d.reset();
        assert_eq!(d.live_delay(1), before);
        d.reset();
        assert!(d.live_delay(1) > before * 10.0);
    }

    #[test]
    fn keep_pitch_crossfades_and_leaves_the_old_set_at_one_nth() {
        let mut d = started(&with(&[(TYPE, TRUE_STEREO), (KEEP_PITCH, 1)]), 120.0);
        let was = d.current;
        d.apply(TIME, 300);
        d.preroll(100);
        let g = d.set_gains();
        assert!(g[was] < 1.0 && g[1 - was] > 0.0, "fading: {g:?}");
        d.preroll(4410);
        let g = d.set_gains();
        assert_eq!(d.current, 1 - was);
        assert!((g[was] - 1.0 / 4410.0).abs() < 1e-7 && (g[1 - was] - (1.0 - 1.0 / 4410.0)).abs() < 1e-6, "{g:?}");
    }

    #[test]
    fn glide_moves_the_delay_without_keep_pitch() {
        let mut d = started(&with(&[(TYPE, TRUE_STEREO)]), 120.0);
        let a = d.live_delay(1);
        d.apply(TIME, 400);
        d.preroll(100);
        let b = d.live_delay(1);
        d.preroll(4 * 44100);
        let c = d.live_delay(1);
        assert!(a < b && b < c, "{a} {b} {c}");
        assert_eq!(c, f64::from(d.sets[0].target[1]));
    }

    #[test]
    fn a_tempo_change_moves_synced_echoes() {
        let mut d = started(&with(&[(TYPE, TRUE_STEREO), (SYNC, 1), (TIME, 192), (SMOOTH, 0)]), 120.0);
        let at120 = d.live_delay(1);
        d.set_tempo(60.0);
        d.preroll(1);
        assert!((d.live_delay(1) - (at120 + 22050.0)).abs() < 2.0, "{} {}", at120, d.live_delay(1));
    }

    #[test]
    fn smoothed_settings_move_in_steps() {
        let mut d = started(&Settings::default(), 120.0);
        d.apply(WET, 0);
        d.preroll(8);
        assert!(d.wet < 1.0 && d.wet > 0.9);
        d.preroll(44100);
        assert_eq!(d.wet, 0.0);
    }

    #[test]
    fn off_passes_the_dry_signal_and_shapes_the_wet() {
        let s = with(&[(TYPE, OFF), (FILTER, FILTER_OFF), (WET, 0)]);
        let mut d = started(&s, 120.0);
        let mut l = vec![0.25f32; 64];
        let mut r = vec![-0.5f32; 64];
        d.process(&mut l, &mut r);
        assert_eq!((l[63], r[63]), (0.25, -0.5));
    }

    #[test]
    fn the_saturator_bends_to_its_level_and_stays_flat() {
        let mut d = started(&with(&[(DIST_TYPE, 1), (HARDNESS, 3000)]), 120.0);
        d.preroll(44100);
        assert_eq!(d.shape(0, 0.25), 0.25);
        assert!((d.shape(0, 5.0) - 1.0).abs() < 1e-6);
        assert!((d.shape(0, -5.0) + 1.0).abs() < 1e-6);
    }

    #[test]
    fn every_type_stays_finite_at_extreme_settings() {
        for kind in 0..4 {
            let s = with(&[(TYPE, kind), (TIME, 2), (FEEDBACK, 6000), (RESONANCE, 6000), (DRIVE, 6000), (RATE_RED, 0), (BITS, 0), (MOD_TIME, 6000), (MOD_RATE, 6000), (DIFF_LEVEL, 6000), (TONE, 3000)]);
            let mut d = started(&s, 120.0);
            let mut l: Vec<f32> = (0..20000).map(|i| ((i as f32) * 0.05).sin()).collect();
            let mut r = l.clone();
            d.process(&mut l, &mut r);
            assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 100.0), "type {kind}");
        }
    }
}
