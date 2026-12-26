// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Smith's sound. Each note builds its spectrum once, from a seed pattern and the EQ maps, and lets every harmonic
//! decay at its own rate. Summing up to 32767 sines one by one would be too slow, so a note renders tables: one period
//! of the wave, built by an inverse FFT, read at the note's rate by every unison voice. What all harmonics share of
//! their decay is a gain ramp; what differs is carried by a new table each frame, faded into from the last.
//
// spec: plugins/ogun.md ("Harmonics" to "Unison"), plugins/smith.md ("Rendering")

use std::cell::RefCell;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use citrus::filter::{FilterRun, Inputs, SvfTables};
use citrus::fx::{Bus, Section, HOST_BLOCK};
use citrus::state as cs;
use citrus::voice::Levels;
use os_dsp::curve::{map_at, map_table, Curve, Lfo, Walk, SYNCED};
use os_dsp::num::round;

use crate::fft::{Ifft, Plan};
use crate::seed_words::SEED_WORDS;
use crate::state::*;

/// The harmonic at the end of the linear EQ scale.
pub const MAX_LINE: usize = 32767;
/// Harmonics a note can have at most: RICH 16's run past line `n`.
pub const MAX_TOP: usize = 61440;
/// Notes kept at most (the oldest goes first beyond it).
pub const MAX_NOTES: usize = 64;
/// The level at 128: the rms of a note at velocity 100 and level 128.
const RMS: f64 = 0.2114;
/// The harmonics above line `n` go on to this many times the key's frequency.
const TOP_U: f64 = 60.0;
/// A note whose key lies above this has lines only up to its line `n` times this over its key. Line `n + 1` of any RICH is 32
/// times the key, so that is 20 kHz.
const CUT_KEY: f64 = 625.0;
/// Key 60's frequency, which RICH 6 has as its fundamental.
const F60: f64 = 523.251_130_6;
/// The shortest time a line can take to fall by 40 dB, whatever its value and map.
const TIME_FLOOR: f64 = 0.025;
/// The smallest value PRE 1000 reads a line at.
const PRE_FLOOR: f64 = 1.0 / 600.0;
/// A note below this level has ended.
const SILENCE: f64 = 1e-5;
const LN100: f64 = 4.605_170_185_988_09;

/// `(3^x - 1) / 2`: the master level, and an EQ map's gain and time factor at `x = 2 l`.
#[inline]
pub fn c3(x: f64) -> f64 {
    ((x * 3f64.ln()).exp() - 1.0) * 0.5
}

/// `e^x` for a note's values and levels, within about 1e-9: where a note starts hangs on small differences between them.
#[inline(always)]
fn exact_exp(x: f64) -> f64 {
    if x < -700.0 {
        return 0.0;
    }
    let i = (x * std::f64::consts::LOG2_E + 0.5).floor();
    let f = x - i * std::f64::consts::LN_2;
    let p = 1.0 + f * (1.0 + f * (1.0 / 2.0 + f * (1.0 / 6.0 + f * (1.0 / 24.0 + f * (1.0 / 120.0 + f * (1.0 / 720.0 + f * (1.0 / 5040.0 + f / 40320.0)))))));
    p * f64::from_bits(((i as i64 + 1023) as u64) << 52)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn exact_exp_4x_avx2(x: std::arch::x86_64::__m256d) -> std::arch::x86_64::__m256d {
    use std::arch::x86_64::*;
    let lo = _mm256_set1_pd(-700.0);
    let in_range = _mm256_cmp_pd::<_CMP_GE_OQ>(x, lo);
    let xc = _mm256_max_pd(x, lo);
    let i = _mm256_floor_pd(_mm256_fmadd_pd(xc, _mm256_set1_pd(std::f64::consts::LOG2_E), _mm256_set1_pd(0.5)));
    let f = _mm256_fnmadd_pd(i, _mm256_set1_pd(std::f64::consts::LN_2), xc);
    let mut p = _mm256_fmadd_pd(f, _mm256_set1_pd(1.0 / 40320.0), _mm256_set1_pd(1.0 / 5040.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0 / 720.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0 / 120.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0 / 24.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0 / 6.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0 / 2.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0));
    p = _mm256_fmadd_pd(f, p, _mm256_set1_pd(1.0));
    // Convert integer `i` (4×f64 in [-1010..1023]) to 4×i32 -> 4×i64, add 1023, shift left 52 bits.
    let i32v = _mm256_cvttpd_epi32(i);
    let i64v = _mm256_cvtepi32_epi64(i32v);
    let exp_bits = _mm256_slli_epi64::<52>(_mm256_add_epi64(i64v, _mm256_set1_epi64x(1023)));
    let y = _mm256_mul_pd(p, _mm256_castsi256_pd(exp_bits));
    _mm256_and_pd(y, in_range)
}

/// `C(2 l)` by table: what a map's level does to a harmonic's gain or time.
fn map_gains() -> &'static [f32; 1025] {
    static T: OnceLock<[f32; 1025]> = OnceLock::new();
    T.get_or_init(|| std::array::from_fn(|i| c3(2.0 * i as f64 / 1024.0) as f32))
}

#[inline(always)]
fn map_gain(t: &[f32; 1025], l: f32) -> f32 {
    let p = l.clamp(0.0, 1.0) * 1024.0;
    let i = (p as usize).min(1023);
    t[i] + (t[i + 1] - t[i]) * (p - i as f32)
}

/// Linear interpolation in a table of `(x, y)`, flat outside it.
fn table_at(t: &[(f64, f64)], x: f64) -> f64 {
    if x <= t[0].0 {
        return t[0].1;
    }
    for w in t.windows(2) {
        if x <= w[1].0 {
            return w[0].1 + (w[1].1 - w[0].1) * (x - w[0].0) / (w[1].0 - w[0].0);
        }
    }
    t[t.len() - 1].1
}

/// The time in seconds a decay or release of `x` (0..1) takes to fall by 40 dB.
pub fn time_of(x: f64) -> f64 {
    0.05 + 0.9975 * (21f64.powf(x) - 1.0)
}

/// A line's own time to fall by 40 dB, from the plain time, its map's factor and its value.
#[inline(always)]
fn line_time(time: f64, factor: f64, value: f32) -> f64 {
    TIME_FLOOR + (time - TIME_FLOOR) * factor * f64::from(value)
}

/// What FULL does to a seed's values.
#[derive(Debug, Clone, Copy)]
struct FullCurve {
    c: f64,
    h: f64,
    up: bool,
}

impl FullCurve {
    fn new(full: f64) -> FullCurve {
        let h = (10f64.powf(0.007 * full.abs()) - 1.0) * 0.01;
        FullCurve { c: (1.0 + h).ln(), h, up: full > 0.0 }
    }

    #[inline(always)]
    fn at(&self, v: f64) -> f64 {
        if self.h <= 0.0 {
            v
        } else if self.up {
            1.0 - (exact_exp(self.c * (1.0 - v)) - 1.0) / self.h
        } else {
            (exact_exp(self.c * v) - 1.0) / self.h
        }
    }
}

/// The share of a cycle that spreads the unison's voices at PHS `x` (0..1, at most 1 with its map) and RICH `r`.
fn phase_law(x: f64, r: i32) -> f64 {
    let h = (101.0 - 101f64.powf(1.0 - x)) / 100.0;
    h.powi(r)
}

/// How far the lines of RICH 10 and up droop, in dB, at `u` times the key's frequency.
fn droop_db(u: f64) -> f64 {
    const T: [(f64, f64); 26] = [
        (10.0, 0.0),
        (12.0, -0.17),
        (14.0, -0.29),
        (16.0, -0.34),
        (18.0, -0.45),
        (20.0, -0.76),
        (22.0, -1.26),
        (24.0, -1.88),
        (26.0, -2.56),
        (28.0, -3.44),
        (30.0, -4.65),
        (32.0, -6.2),
        (34.0, -7.95),
        (36.0, -9.91),
        (38.0, -12.25),
        (40.0, -15.05),
        (42.0, -18.35),
        (44.0, -22.08),
        (46.0, -26.26),
        (48.0, -31.16),
        (50.0, -36.95),
        (52.0, -43.84),
        (54.0, -51.98),
        (56.0, -61.88),
        (58.0, -74.75),
        (60.0, -91.07),
    ];
    table_at(&T, u)
}

/// The line that sounds at line `k`: above line `n`, from RICH 10 up, an image of the line as far below the table's
/// middle. The middle itself is empty: line 0.
fn mirror_line(r: i32, k: usize) -> usize {
    let middle = 1usize << (r - 1);
    if r < 10 || k < middle {
        k
    } else if k == middle {
        0
    } else {
        (2 * middle).saturating_sub(k)
    }
}

/// The droop's gain per line of RICH 16; line `k` of RICH `r` reads it at `k << (16 - r)`.
fn droops() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| {
        (0..=MAX_TOP)
            .map(|i| {
                let u = i as f64 / 1024.0;
                if u < 10.0 { 1.0 } else { (droop_db(u) * std::f64::consts::LN_10 * 0.05).exp() as f32 }
            })
            .collect()
    })
}

/// The stream behind the line phases and the seed patterns: Marsaglia and Zaman's combined generator (1994), with its
/// wrap read from the top bit of the difference.
#[derive(Debug, Clone, Copy)]
struct Stream {
    x: u32,
    y: u32,
    z: u32,
    c: u32,
    m: u32,
}

impl Stream {
    const A: u32 = 69069;
    const B: u32 = 1_013_904_243;

    fn new(word: u32) -> Stream {
        let y = word.wrapping_mul(Self::A).wrapping_add(Self::B);
        let x = y.wrapping_mul(Self::A).wrapping_add(Self::B);
        Stream { x, y, z: word, c: 1, m: 1_131_199_209 }
    }

    /// The next value, 0..1.
    #[inline]
    fn next_value(&mut self) -> f64 {
        let mut s = self.y.wrapping_sub(self.x).wrapping_sub(self.c);
        if s >> 31 != 0 {
            s = s.wrapping_sub(18);
            self.c = 1;
        } else {
            self.c = 0;
        }
        self.x = self.y;
        self.y = self.z;
        self.z = s;
        self.m = self.m.wrapping_mul(Self::A).wrapping_add(Self::B);
        f64::from(s.wrapping_add(self.m) ^ 0x8000_0000) / 4_294_967_296.0
    }
}

/// The start word of a seed number (1 to 9999).
fn seed_word(seed: i32) -> u32 {
    SEED_WORDS[(seed.clamp(1, SEED_WORDS.len() as i32) - 1) as usize]
}

/// Process-wide deduplicated seed patterns keyed by seed number, reclaimed automatically when unused.
fn shared_seed(seed: i32) -> Arc<Vec<f32>> {
    static CACHE: OnceLock<Mutex<Vec<(i32, Weak<Vec<f32>>)>>> = OnceLock::new();
    let key = seed.clamp(1, SEED_WORDS.len() as i32);
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = cache.lock() {
        guard.retain(|(_, w)| w.strong_count() > 0);
        for (k, w) in guard.iter() {
            if *k == key {
                if let Some(arc) = w.upgrade() {
                    return arc;
                }
            }
        }
        let mut g = Vec::new();
        pattern(seed_word(key), MAX_TOP, &mut g);
        let arc = Arc::new(g);
        guard.push((key, Arc::downgrade(&arc)));
        return arc;
    }
    let mut g = Vec::new();
    pattern(seed_word(key), MAX_TOP, &mut g);
    Arc::new(g)
}

/// The start word of the pattern a note makes for itself when seed 2 is "none".
fn note_word(salt: u64, id: u64) -> u32 {
    let mut z = salt.wrapping_add(id).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((z ^ (z >> 31)) >> 33) as u32
}

/// A seed's pattern from its start word: per harmonic `k` (index `k`; 0 unused), its value, 0..1. The first lines stay the
/// same whatever the length.
pub fn pattern(word: u32, top: usize, out: &mut Vec<f32>) {
    let mut s = Stream::new(word);
    out.clear();
    out.reserve(top + 1);
    out.push(0.0);
    for _ in 1..=top {
        out.push(s.next_value() as f32);
    }
}

/// Every line's phase up to line `n` of RICH 16, split `(cos, sin)` for fused SIMD IFFT loading, the same for all notes.
fn phasors_soa() -> &'static (Vec<f32>, Vec<f32>) {
    static T: OnceLock<(Vec<f32>, Vec<f32>)> = OnceLock::new();
    T.get_or_init(|| {
        let mut s = Stream::new(3);
        let mut re = vec![1.0f32; MAX_LINE + 1];
        let mut im = vec![0.0f32; MAX_LINE + 1];
        for k in 1..=MAX_LINE {
            let a = s.next_value() * std::f64::consts::TAU;
            re[k] = a.cos() as f32;
            im[k] = a.sin() as f32;
        }
        (re, im)
    })
}

/// A harmonic's place on the linear EQ scale: the first line reads the map's left end.
#[inline]
fn linear_x(k: f64) -> f32 {
    ((k - 1.0) / MAX_LINE as f64).clamp(0.0, 1.0) as f32
}

/// A harmonic's place on one of the final map scales.
#[inline]
pub(crate) fn line_position(k: f64, natural: bool) -> f32 {
    if natural {
        (k.max(1.0).log2() / 15.0).min(1.0) as f32
    } else {
        linear_x(k)
    }
}

/// The first line past both EQ scales' right end: from here on a line reads the map's end.
const LINE_END: usize = MAX_LINE + 2;

/// A final map's level at each line, read exactly at the line's place on the EQ scale (a flat map: one entry).
fn line_table(c: &Curve, natural: bool) -> Vec<f32> {
    if c.is_flat() {
        return vec![map_at(c, 0.0, 0.0)];
    }
    let last = c.points.len() - 1;
    let level = |i: usize| c.level(i, 0.0, 0.0, true) as f32;
    // The segment ending on point `i`, from `start` to `end`.
    let (mut i, mut start, mut end) = (0usize, 0.0f32, c.points[0].dist as f32);
    let mut t = Vec::with_capacity(LINE_END + 1);
    t.push(level(0));
    for k in 1..=LINE_END {
        let k = k as f64;
        let x = if natural { (k.log2() / 15.0).min(1.0) } else { ((k - 1.0) / MAX_LINE as f64).min(1.0) };
        // The places add up in single, and compare in single: a line on a step takes the step's upper side.
        while i < last && end <= x as f32 {
            i += 1;
            start = end;
            end += c.points[i].dist as f32;
        }
        t.push(if i == 0 || end <= x as f32 {
            level(i)
        } else {
            let from = level(i - 1);
            from + c.progress(i, ((x - f64::from(start)) / f64::from(end - start)).clamp(0.0, 1.0)) * (level(i) - from)
        });
    }
    t
}

/// A state made ready to play: its maps as tables, its seeds' patterns, its effect settings.
#[derive(Debug, Clone)]
pub struct Patch {
    pub st: State,
    /// The final maps along their axis, levels as stored, for lines an EQ shift puts between two lines.
    finals: Arc<[Vec<f32>; FINALS]>,
    /// The final maps at each line, read exactly.
    lines: Arc<[Vec<f32>; FINALS]>,
    /// Mod X and Y tables per articulator (513 entries), `None` when a map is at its default.
    mods: Arc<Vec<[Option<Vec<f32>>; 2]>>,
    /// The seeds' values per line (`None` for "none").
    seeds: [Option<Arc<Vec<f32>>>; 2],
    fx: Arc<cs::State>,
}

/// The gain of one side of the chorus's crossfade at `x`: 1 at `x` = 0, 0 at `x` = 1, on past that.
fn chorus_law(x: f64) -> f64 {
    (5.0 - (x * 5f64.ln()).exp()) * 0.25
}

/// The effect settings in Kumquat's terms.
fn fx_state(st: &State) -> cs::State {
    let mut f = cs::State::default();
    let i = &st.ints;
    f.switches[1] = 0;
    for k in 0..7 {
        f.s[16 + k] = i[CHORUS + k];
    }
    // Smith's chorus crossfades: its volume sets the wet path by the law the dry path reads backwards. Below 0 the wet
    // path flips and the crossfade is that of the same volume above 0.
    let volume = f64::from(i[CHORUS + 6]) / 128.0;
    f.s[22] = round(128.0 * volume.signum() * chorus_law(1.0 - volume.abs())) as i32;
    f.s[24] = 0;
    f.delays[0] = cs::Delay {
        feedback: i[DELAY],
        time: i[DELAY + 1],
        stereo: i[DELAY + 2],
        level: i[DELAY + 3],
        mode: i[DELAY + 4],
        synced: st.delay_tempo,
        serial: false,
        on: st.delay_on,
    };
    f.reverb = cs::ReverbSettings { knobs: std::array::from_fn(|k| i[REVERB + k]), on: st.reverb_on, tempo: st.reverb_tempo };
    let gains = [i[EQ_LEVEL], i[EQ_LEVEL + 1], i[EQ_LEVEL + 2]];
    f.eq = cs::EqSettings {
        mode: if gains.iter().any(|&g| g != 0) { 1 } else { 0 },
        bands: std::array::from_fn(|k| [gains[k], i[EQ_FREQ + k], i[EQ_WIDTH + k], st.eq_types[k]]),
    };
    f
}

impl Patch {
    pub fn new(st: State) -> Patch {
        let finals = Arc::new(std::array::from_fn(|f| {
            let c = &st.finals[f];
            if c.is_flat() { vec![map_at(c, 0.0, 0.0)] } else { map_table(c, 0.0, 1.0 / (MAX_LINE + 1) as f64, MAX_LINE + 1) }
        }));
        let lines = Arc::new(std::array::from_fn(|f| line_table(&st.finals[f], st.natural_scale)));
        let mods = (0..ARTS)
            .map(|a| {
                let centre = if bipolar(a) { 0.5 } else { 0.0 };
                let def = if bipolar(a) { 0.5 } else { 1.0 };
                let table = |m: usize| {
                    let c = &st.arts[a].maps[m];
                    (!c.points.iter().all(|p| f64::from(p.level) == def)).then(|| map_table(c, centre, 1.0 / 512.0, 512))
                };
                [table(MAP_X), table(MAP_Y)]
            })
            .collect();
        let seeds = [SEED1, SEED2].map(|f| {
            let seed = st.ints[f];
            (seed != 0).then(|| shared_seed(seed))
        });
        let fx = Arc::new(fx_state(&st));
        Patch { st, finals, lines, mods: Arc::new(mods), seeds, fx }
    }

    /// Process-wide shared default patch.
    pub fn default_patch_arc() -> Arc<Patch> {
        static DEF: OnceLock<Arc<Patch>> = OnceLock::new();
        DEF.get_or_init(|| Arc::new(Patch::new(State::default()))).clone()
    }

    /// The default patch, as a new instance plays it.
    pub fn default_patch() -> Patch {
        (*Self::default_patch_arc()).clone()
    }

    /// A final map's level at line `k`, the map moved along by `shift` lines.
    #[inline]
    fn final_line(&self, f: usize, k: usize, shift: f64) -> f32 {
        if shift == 0.0 {
            let t = &self.lines[f];
            return t[k.min(t.len() - 1)];
        }
        let t = &self.finals[f];
        let x = self.line_x(k as f64 - shift);
        t[((x * (t.len() - 1) as f32 + 0.5) as usize).min(t.len() - 1)]
    }

    /// Where a harmonic between two lines reads the final maps.
    #[inline]
    fn line_x(&self, k: f64) -> f32 {
        line_position(k, self.st.natural_scale)
    }

    /// What the decay or release map makes of line `k`'s time, 1 on a line its comb skips. `shift` is the EQ shift in lines.
    #[inline]
    fn time_factor(&self, which: usize, k: usize, shift: f64) -> f64 {
        if !comb_gate(self.st.combs[which], k) {
            return 1.0;
        }
        f64::from(map_gain(map_gains(), self.final_line(which, k, shift)))
    }
}

/// A note-on from the host.
#[derive(Debug, Clone, Copy)]
pub struct NoteOn {
    pub levels: Levels,
    /// Velocity 0..1 (velocity / 128).
    pub velocity: f32,
}

/// What the rendering shares (one engine's rate and tables).
struct Ctx<'a> {
    patch: &'a Arc<Patch>,
    rate: f64,
    big_b: usize,
    seconds: f64,
    tempo: f64,
    offline: bool,
    kf: f32,
    ramp_a: f32,
    svf: &'a SvfTables,
}

impl Ctx<'_> {
    fn step_of(&self, flags: u8) -> f64 {
        if flags & SYNCED != 0 { self.seconds * self.tempo / 60.0 } else { self.seconds * 2.0 }
    }
}

/// One live articulator.
#[derive(Debug, Clone)]
struct ArtRun {
    env: Walk,
    lfo: Lfo,
    env_on: bool,
    lfo_on: bool,
    bip: bool,
    fixed: f32,
}

impl ArtRun {
    fn new(ctx: &Ctx, patch: &Patch, a: usize, kmap: f64, vel: f64) -> ArtRun {
        let art = &patch.st.arts[a];
        let bip = bipolar(a);
        let centre = if bip { 0.5 } else { 0.0 };
        let kv = map_at(&art.maps[MAP_KEY], kmap, centre);
        let vv = map_at(&art.maps[MAP_VEL], vel, centre);
        let fixed = if bip { kv + vv } else { kv * vv };
        let limit = a != A_PITCH;
        ArtRun {
            env: Walk::new(&art.env, ctx.step_of(art.env.flags), centre, limit),
            lfo: Lfo::new(&art.lfo, ctx.step_of(art.lfo.flags), None),
            env_on: art.env.enabled,
            lfo_on: art.lfo.enabled,
            bip,
            fixed,
        }
    }

    /// The value now; `dt` control blocks later than the last call.
    fn advance(&mut self, patch: &Patch, a: usize, dt: f64, idx: [usize; 2]) -> f32 {
        let art = &patch.st.arts[a];
        let mut v = self.fixed;
        for m in 0..2 {
            if let Some(t) = &patch.mods[a][m] {
                let y = t[idx[m]];
                v = if self.bip { v + y } else { v * y };
            }
        }
        if self.env_on {
            self.env.advance(&art.env, dt);
            let y = self.env.out * art.env_amount;
            v = if self.bip { v + y } else { v * y };
        }
        if self.lfo_on {
            self.lfo.advance(&art.lfo, dt);
            let y = self.lfo.value * art.lfo_amount;
            v = if self.bip { v + y } else { v * (y * 2.0 + 1.0) };
        }
        v
    }
}

/// An articulator's value at note-on, without its envelope or LFO running.
fn note_on_value(ctx: &Ctx, patch: &Patch, a: usize, kmap: f64, vel: f64, idx: [usize; 2]) -> f64 {
    let mut r = ArtRun::new(ctx, patch, a, kmap, vel);
    f64::from(r.advance(patch, a, 0.0, idx))
}

/// One unison voice.
#[derive(Debug, Clone, Copy, Default)]
struct UniVoice {
    pos: f64,
    inc: f64,
    target: f64,
    dinc: f64,
    gl: f32,
    gr: f32,
    /// `sign * |f| * D`, the detune's shape.
    shape: f64,
}

const DETUNE: [f64; 9] = [0.877, 1.069, 0.929, 1.181, 1.031, 1.129, 0.887, 1.117, 0.977];

/// The unison's positions, gains and detune shape.
fn unison(st: &State, table_len: f64, phase: f64) -> Vec<UniVoice> {
    let o = st.ints[U_ORD].clamp(1, 9) as usize;
    let mut out = vec![UniVoice::default(); o];
    if o == 1 {
        out[0].gl = 1.0;
        out[0].gr = 1.0;
        return out;
    }
    let m = f64::from(st.ints[U_VOL]) / 128.0;
    let gain = if o == 2 { 1.0 } else { 1.0 / (o as f64).sqrt() };
    let pan = f64::from(st.ints[U_PAN]) / 128.0;
    for (j, u) in out.iter_mut().enumerate() {
        let f = 2.0 * j as f64 / (o - 1) as f64 - 1.0;
        let p = (1.0 + f * pan) * 0.5;
        let a = std::f64::consts::FRAC_PI_2 * p;
        let v = gain * (m + 2.0 * (1.0 - f.abs()) * (1.0 - m));
        u.gl = (v * a.cos()) as f32;
        u.gr = (v * a.sin()) as f32;
        let mut sign = f.abs();
        if j % 2 == 1 {
            sign = -sign;
        }
        if o % 2 == 1 && 2 * j > o {
            sign = -sign;
        }
        u.shape = sign * DETUNE[j % 9];
        // The voices sit evenly about the one-voice phase, the first (the left one) behind and the last ahead.
        let ahead = (j as f64 - (o - 1) as f64 / 2.0) / o as f64 * phase;
        u.pos = (ahead * table_len).rem_euclid(table_len);
    }
    out
}

const SINC_PHASES: usize = 16;
const GUARD_PRE: usize = 31;
const GUARD_POST: usize = 33;
const GUARD_TOTAL: usize = GUARD_PRE + GUARD_POST;
/// Notes whose scale drops below -24 dB quantize new wave tables to scaled i16 (< -122 dB absolute noise floor).
const COMPACT_THRESHOLD: f64 = 0.063;

fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let hx2 = (0.5 * x) * (0.5 * x);
    for k in 1..=28 {
        term *= hx2 / ((k * k) as f64);
        sum += term;
        if term < 1e-17 * sum {
            break;
        }
    }
    sum
}

/// L1-resident 16-phase cubic-Hermite polyphase Kaiser-windowed sinc table for `CHUNKS * 8` taps.
/// Layout: `phases[p][c] = [c0, c1, c2, c3]` where each `c_k` is an 8-float aligned vector; each chunk sits in
/// 128 contiguous 64-byte-aligned bytes (`4 KB` for 16-tap, `8 KB` for 32-tap, `16 KB` for 64-tap).
#[repr(align(64))]
struct CubicSinc<const CHUNKS: usize> {
    phases: [[[[f32; 8]; 4]; CHUNKS]; SINC_PHASES],
}

impl<const CHUNKS: usize> CubicSinc<CHUNKS> {
    fn build(beta: f64) -> Box<Self> {
        let taps = CHUNKS * 8;
        let half = taps as f64 * 0.5;
        let pre = (taps / 2 - 1) as f64;
        let inv_i0 = 1.0 / bessel_i0(beta);
        let eval_norm = |f: f64| -> Vec<f64> {
            let mut row = vec![0.0f64; taps];
            let mut sum = 0.0;
            for (m, dst) in row.iter_mut().enumerate() {
                let x = (m as f64 - pre) - f;
                let s = if x.abs() < 1e-12 {
                    1.0
                } else {
                    let px = std::f64::consts::PI * x;
                    px.sin() / px
                };
                let u = x / half;
                let w = if u.abs() >= 1.0 { 0.0 } else { bessel_i0(beta * (1.0 - u * u).sqrt()) * inv_i0 };
                *dst = s * w;
                sum += *dst;
            }
            let inv_sum = if sum != 0.0 { 1.0 / sum } else { 1.0 };
            for v in &mut row {
                *v *= inv_sum;
            }
            row
        };
        let eps = 1e-5;
        let h = 1.0 / SINC_PHASES as f64;
        let deriv = |f: f64, y: &[f64]| -> Vec<f64> {
            if f <= 0.0 {
                let y1 = eval_norm(eps);
                let y2 = eval_norm(2.0 * eps);
                (0..taps).map(|m| (-3.0 * y[m] + 4.0 * y1[m] - y2[m]) / (2.0 * eps) * h).collect()
            } else if f >= 1.0 {
                let ym1 = eval_norm(1.0 - eps);
                let ym2 = eval_norm(1.0 - 2.0 * eps);
                (0..taps).map(|m| (3.0 * y[m] - 4.0 * ym1[m] + ym2[m]) / (2.0 * eps) * h).collect()
            } else {
                let yp = eval_norm(f + eps);
                let ym = eval_norm(f - eps);
                (0..taps).map(|m| (yp[m] - ym[m]) / (2.0 * eps) * h).collect()
            }
        };
        let mut tbl = Box::new(CubicSinc { phases: [[[[0.0f32; 8]; 4]; CHUNKS]; SINC_PHASES] });
        for p in 0..SINC_PHASES {
            let f0 = p as f64 * h;
            let f1 = (p + 1) as f64 * h;
            let y0 = eval_norm(f0);
            let y1 = eval_norm(f1);
            let d0 = deriv(f0, &y0);
            let d1 = deriv(f1, &y1);
            for c in 0..CHUNKS {
                for l in 0..8 {
                    let m = c * 8 + l;
                    let c0 = y0[m];
                    let c1 = d0[m];
                    let c2 = 3.0 * (y1[m] - y0[m]) - 2.0 * d0[m] - d1[m];
                    let c3 = 2.0 * (y0[m] - y1[m]) + d0[m] + d1[m];
                    tbl.phases[p][c][0][l] = c0 as f32;
                    tbl.phases[p][c][1][l] = c1 as f32;
                    tbl.phases[p][c][2][l] = c2 as f32;
                    tbl.phases[p][c][3][l] = c3 as f32;
                }
            }
        }
        tbl
    }
}

/// 16-tap cubic-Hermite Kaiser sinc (`4 KB`, `< -120.8 dB` up to `0.20 * len`).
fn sinc16_table() -> &'static CubicSinc<2> {
    static T: OnceLock<Box<CubicSinc<2>>> = OnceLock::new();
    T.get_or_init(|| CubicSinc::build(13.0))
}

/// 32-tap cubic-Hermite Kaiser sinc (`8 KB`, `< -126.0 dB` up to `0.35 * len`).
fn sinc32_table() -> &'static CubicSinc<4> {
    static T: OnceLock<Box<CubicSinc<4>>> = OnceLock::new();
    T.get_or_init(|| CubicSinc::build(12.8))
}

/// 64-tap cubic-Hermite Kaiser sinc (`16 KB`, `< -130.4 dB` on RICH 14 drooping and `< -122 dB` up to `0.37 * len`).
fn sinc64_table() -> &'static CubicSinc<8> {
    static T: OnceLock<Box<CubicSinc<8>>> = OnceLock::new();
    T.get_or_init(|| CubicSinc::build(12.2))
}

/// One period of a note's wave with `GUARD_PRE` cyclic samples before and `GUARD_POST` after.
/// Quiet release tables (`scale < COMPACT_THRESHOLD`) are stored as peak-scaled `i16` (2× smaller, < -122 dB noise).
enum WaveTable {
    Empty,
    F32(Vec<f32>),
    I16 { data: Vec<i16>, scale: f32 },
}

impl Default for WaveTable {
    fn default() -> Self {
        WaveTable::Empty
    }
}

impl WaveTable {
    #[inline]
    fn is_empty(&self) -> bool {
        matches!(self, WaveTable::Empty)
    }

    #[inline]
    fn scale(&self) -> f32 {
        match self {
            WaveTable::Empty | WaveTable::F32(_) => 1.0,
            WaveTable::I16 { scale, .. } => *scale,
        }
    }

    fn take_f32(&mut self) -> Option<Vec<f32>> {
        match std::mem::take(self) {
            WaveTable::F32(v) => Some(v),
            _ => None,
        }
    }

    fn take_i16(&mut self) -> Option<Vec<i16>> {
        match std::mem::take(self) {
            WaveTable::I16 { data, .. } => Some(data),
            _ => None,
        }
    }

    /// Loads `wave` into this table with cyclic guard points, compacting to scaled `i16` when `compact` is set.
    fn load_from_ifft(&mut self, wave: &Ifft, compact: bool, spare: &mut Spare) {
        let len = wave.len();
        let total = len + GUARD_TOTAL;
        if !compact {
            let mut v = match std::mem::take(self) {
                WaveTable::F32(v) => v,
                WaveTable::I16 { data, .. } => {
                    spare.put_i16(data);
                    spare.tables.pop().unwrap_or_default()
                }
                WaveTable::Empty => spare.tables.pop().unwrap_or_default(),
            };
            v.clear();
            v.reserve(total);
            // SAFETY: `f32` is Copy; `wave.take` writes `GUARD_PRE..GUARD_PRE + len`, then guard copies write both ends.
            #[allow(clippy::uninit_vec)]
            unsafe {
                v.set_len(total);
            }
            wave.take(&mut v[GUARD_PRE..GUARD_PRE + len]);
            let (pre, rest) = v.split_at_mut(GUARD_PRE);
            pre.copy_from_slice(&rest[len - GUARD_PRE..len]);
            let (body, post) = rest.split_at_mut(len);
            post.copy_from_slice(&body[..GUARD_POST]);
            *self = WaveTable::F32(v);
        } else {
            let peak = wave.peak_abs();
            let mut data = match std::mem::take(self) {
                WaveTable::I16 { data, .. } => data,
                WaveTable::F32(v) => {
                    spare.put_table(v);
                    spare.i16_tables.pop().unwrap_or_default()
                }
                WaveTable::Empty => spare.i16_tables.pop().unwrap_or_default(),
            };
            data.clear();
            data.reserve(total);
            // SAFETY: `i16` is Copy; either `take_i16` + guard copies or `fill(0)` initializes all `total` entries.
            #[allow(clippy::uninit_vec)]
            unsafe {
                data.set_len(total);
            }
            let scale = if peak > 0.0 {
                let inv = 32767.0 / peak;
                wave.take_i16(&mut data[GUARD_PRE..GUARD_PRE + len], inv);
                let (pre, rest) = data.split_at_mut(GUARD_PRE);
                pre.copy_from_slice(&rest[len - GUARD_PRE..len]);
                let (body, post) = rest.split_at_mut(len);
                post.copy_from_slice(&body[..GUARD_POST]);
                peak / 32767.0
            } else {
                data.fill(0);
                0.0
            };
            *self = WaveTable::I16 { data, scale };
        }
    }

    /// Blends `self * ca + other * cb` in place (used once at note release).
    fn blend_with(&mut self, other: &WaveTable, ca: f32, cb: f32, spare: &mut Spare) {
        match (self, other) {
            (WaveTable::F32(a), WaveTable::F32(b)) => {
                for (x, &y) in a.iter_mut().zip(b) {
                    *x = *x * ca + y * cb;
                }
            }
            (this, other) => {
                let len = match (&*this, other) {
                    (WaveTable::F32(v), _) => v.len(),
                    (WaveTable::I16 { data, .. }, _) => data.len(),
                    _ => return,
                };
                let sa = this.scale() * ca;
                let sb = other.scale() * cb;
                let mut out = spare.tables.pop().unwrap_or_default();
                out.resize(len, 0.0);
                match (&*this, other) {
                    (WaveTable::F32(a), WaveTable::I16 { data: b, .. }) => {
                        for j in 0..len {
                            out[j] = a[j] * sa + f32::from(b[j]) * sb;
                        }
                    }
                    (WaveTable::I16 { data: a, .. }, WaveTable::F32(b)) => {
                        for j in 0..len {
                            out[j] = f32::from(a[j]) * sa + b[j] * sb;
                        }
                    }
                    (WaveTable::I16 { data: a, .. }, WaveTable::I16 { data: b, .. }) => {
                        for j in 0..len {
                            out[j] = f32::from(a[j]) * sa + f32::from(b[j]) * sb;
                        }
                    }
                    _ => {}
                }
                if let Some(old) = this.take_i16() {
                    spare.put_i16(old);
                } else if let Some(old) = this.take_f32() {
                    spare.put_table(old);
                }
                *this = WaveTable::F32(out);
            }
        }
    }
}

#[inline(always)]
fn sinc_cubic_scalar_wt<const CHUNKS: usize>(wt: &WaveTable, i: usize, f: f32, tbl: &CubicSinc<CHUNKS>) -> f32 {
    let guard_off = GUARD_PRE - (CHUNKS * 4 - 1);
    let sf = f * SINC_PHASES as f32;
    let p = (sf as usize).min(SINC_PHASES - 1);
    let u = sf - p as f32;
    let ph = &tbl.phases[p];
    let base = i + guard_off;
    let mut acc = 0.0f32;
    match wt {
        WaveTable::F32(t) => {
            for c in 0..CHUNKS {
                let s = &t[base + c * 8..base + c * 8 + 8];
                let [c0, c1, c2, c3] = &ph[c];
                for l in 0..8 {
                    let w = c0[l] + u * (c1[l] + u * (c2[l] + u * c3[l]));
                    acc += s[l] * w;
                }
            }
        }
        WaveTable::I16 { data, .. } => {
            for c in 0..CHUNKS {
                let s = &data[base + c * 8..base + c * 8 + 8];
                let [c0, c1, c2, c3] = &ph[c];
                for l in 0..8 {
                    let w = c0[l] + u * (c1[l] + u * (c2[l] + u * c3[l]));
                    acc += f32::from(s[l]) * w;
                }
            }
        }
        WaveTable::Empty => {}
    }
    acc
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn hsum256_ps(v: std::arch::x86_64::__m256) -> f32 {
    use std::arch::x86_64::*;
    let lo = _mm256_castps256_ps128(v);
    let hi = _mm256_extractf128_ps::<1>(v);
    let s = _mm_add_ps(lo, hi);
    let sh = _mm_movehdup_ps(s);
    let s2 = _mm_add_ps(s, sh);
    let sh2 = _mm_movehl_ps(s2, s2);
    _mm_cvtss_f32(_mm_add_ss(s2, sh2))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[inline]
unsafe fn load8_sample_avx2<const IS_F32: bool>(pf: *const f32, pi: *const i16, off: usize) -> std::arch::x86_64::__m256 {
    use std::arch::x86_64::*;
    unsafe {
        if IS_F32 {
            _mm256_loadu_ps(pf.add(off))
        } else {
            _mm256_cvtepi32_ps(_mm256_cvtepi16_epi32(_mm_loadu_si128(pi.add(off) as *const __m128i)))
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_voice_fade_avx2_inner<const CHUNKS: usize, const A_F32: bool, const B_F32: bool>(
    pa_f: *const f32,
    pa_i: *const i16,
    pb_f: *const f32,
    pb_i: *const i16,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: &mut [f32],
    ca: f32,
    dca: f32,
    cb: f32,
    dcb: f32,
    tbl: &CubicSinc<CHUNKS>,
) {
    use std::arch::x86_64::*;
    let len = len_usize as f64;
    let max_i = len_usize - 1;
    let m = l.len();
    let (mut pos, mut inc) = (u.pos, u.inc);
    let dinc = u.dinc;
    let (gl, gr) = (u.gl, u.gr);
    let lp = l.as_mut_ptr();
    let rp = r.as_mut_ptr();
    unsafe {
        for j in 0..m {
            if pos >= len {
                pos -= len;
            }
            let i = (pos as usize).min(max_i);
            let f = (pos - i as f64) as f32;
            let sf = f * SINC_PHASES as f32;
            let p = (sf as usize).min(SINC_PHASES - 1);
            let uv = _mm256_set1_ps(sf - p as f32);
            let pp = tbl.phases.get_unchecked(p).as_ptr() as *const f32;

            // Chunk 0 & 1 initialize dual accumulators to hide FMA latency with zero extra zeroes.
            let w0 = _mm256_fmadd_ps(
                uv,
                _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(pp.add(24)), _mm256_load_ps(pp.add(16))), _mm256_load_ps(pp.add(8))),
                _mm256_load_ps(pp),
            );
            let mut va0 = _mm256_mul_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i), w0);
            let mut vb0 = _mm256_mul_ps(load8_sample_avx2::<B_F32>(pb_f, pb_i, i), w0);

            let w1 = _mm256_fmadd_ps(
                uv,
                _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(pp.add(56)), _mm256_load_ps(pp.add(48))), _mm256_load_ps(pp.add(40))),
                _mm256_load_ps(pp.add(32)),
            );
            let mut va1 = _mm256_mul_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i + 8), w1);
            let mut vb1 = _mm256_mul_ps(load8_sample_avx2::<B_F32>(pb_f, pb_i, i + 8), w1);

            let mut c = 2usize;
            while c < CHUNKS {
                let cp0 = pp.add(c * 32);
                let wa = _mm256_fmadd_ps(
                    uv,
                    _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(cp0.add(24)), _mm256_load_ps(cp0.add(16))), _mm256_load_ps(cp0.add(8))),
                    _mm256_load_ps(cp0),
                );
                let off0 = i + c * 8;
                va0 = _mm256_fmadd_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, off0), wa, va0);
                vb0 = _mm256_fmadd_ps(load8_sample_avx2::<B_F32>(pb_f, pb_i, off0), wa, vb0);

                let cp1 = cp0.add(32);
                let wb = _mm256_fmadd_ps(
                    uv,
                    _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(cp1.add(24)), _mm256_load_ps(cp1.add(16))), _mm256_load_ps(cp1.add(8))),
                    _mm256_load_ps(cp1),
                );
                let off1 = off0 + 8;
                va1 = _mm256_fmadd_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, off1), wb, va1);
                vb1 = _mm256_fmadd_ps(load8_sample_avx2::<B_F32>(pb_f, pb_i, off1), wb, vb1);
                c += 2;
            }

            let va = _mm256_add_ps(va0, va1);
            let vb = _mm256_add_ps(vb0, vb1);
            let at = j as f32;
            let combined = _mm256_fmadd_ps(va, _mm256_set1_ps(ca + dca * at), _mm256_mul_ps(vb, _mm256_set1_ps(cb + dcb * at)));
            let v = hsum256_ps(combined);
            *lp.add(j) += v * gl;
            *rp.add(j) += v * gr;
            pos += inc;
            if pos >= len {
                pos -= len;
            }
            inc += dinc;
        }
    }
    u.pos = pos;
    u.inc = inc;
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_voice_fade_avx2<const CHUNKS: usize>(
    ta: &WaveTable,
    tb: &WaveTable,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: &mut [f32],
    ca: f32,
    dca: f32,
    cb: f32,
    dcb: f32,
    tbl: &CubicSinc<CHUNKS>,
) {
    let guard_off = GUARD_PRE - (CHUNKS * 4 - 1);
    let sa = ta.scale();
    let sb = tb.scale();
    let (ca, dca, cb, dcb) = (ca * sa, dca * sa, cb * sb, dcb * sb);
    unsafe {
        match (ta, tb) {
            (WaveTable::F32(a), WaveTable::F32(b)) => mix_voice_fade_avx2_inner::<CHUNKS, true, true>(
                a.as_ptr().add(guard_off), std::ptr::null(), b.as_ptr().add(guard_off), std::ptr::null(),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::F32(a), WaveTable::I16 { data: b, .. }) => mix_voice_fade_avx2_inner::<CHUNKS, true, false>(
                a.as_ptr().add(guard_off), std::ptr::null(), std::ptr::null(), b.as_ptr().add(guard_off),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::I16 { data: a, .. }, WaveTable::F32(b)) => mix_voice_fade_avx2_inner::<CHUNKS, false, true>(
                std::ptr::null(), a.as_ptr().add(guard_off), b.as_ptr().add(guard_off), std::ptr::null(),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::I16 { data: a, .. }, WaveTable::I16 { data: b, .. }) => mix_voice_fade_avx2_inner::<CHUNKS, false, false>(
                std::ptr::null(), a.as_ptr().add(guard_off), std::ptr::null(), b.as_ptr().add(guard_off),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            _ => {}
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn mix_voice_single_avx2_inner<const CHUNKS: usize, const A_F32: bool>(
    pa_f: *const f32,
    pa_i: *const i16,
    sa: f32,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: Option<&mut [f32]>,
    tbl: &CubicSinc<CHUNKS>,
) {
    use std::arch::x86_64::*;
    let len = len_usize as f64;
    let max_i = len_usize - 1;
    let m = l.len();
    let (mut pos, mut inc) = (u.pos, u.inc);
    let dinc = u.dinc;
    let (gl, gr) = (u.gl * sa, u.gr * sa);
    let lp = l.as_mut_ptr();
    let rp = r.map_or(std::ptr::null_mut(), |s| s.as_mut_ptr());
    unsafe {
        for j in 0..m {
            if pos >= len {
                pos -= len;
            }
            let i = (pos as usize).min(max_i);
            let f = (pos - i as f64) as f32;
            let sf = f * SINC_PHASES as f32;
            let p = (sf as usize).min(SINC_PHASES - 1);
            let uv = _mm256_set1_ps(sf - p as f32);
            let pp = tbl.phases.get_unchecked(p).as_ptr() as *const f32;

            let w0 = _mm256_fmadd_ps(
                uv,
                _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(pp.add(24)), _mm256_load_ps(pp.add(16))), _mm256_load_ps(pp.add(8))),
                _mm256_load_ps(pp),
            );
            let mut va0 = _mm256_mul_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i), w0);

            let w1 = _mm256_fmadd_ps(
                uv,
                _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(pp.add(56)), _mm256_load_ps(pp.add(48))), _mm256_load_ps(pp.add(40))),
                _mm256_load_ps(pp.add(32)),
            );
            let mut va1 = _mm256_mul_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i + 8), w1);

            let mut c = 2usize;
            while c < CHUNKS {
                let cp0 = pp.add(c * 32);
                let wa = _mm256_fmadd_ps(
                    uv,
                    _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(cp0.add(24)), _mm256_load_ps(cp0.add(16))), _mm256_load_ps(cp0.add(8))),
                    _mm256_load_ps(cp0),
                );
                va0 = _mm256_fmadd_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i + c * 8), wa, va0);

                let cp1 = cp0.add(32);
                let wb = _mm256_fmadd_ps(
                    uv,
                    _mm256_fmadd_ps(uv, _mm256_fmadd_ps(uv, _mm256_load_ps(cp1.add(24)), _mm256_load_ps(cp1.add(16))), _mm256_load_ps(cp1.add(8))),
                    _mm256_load_ps(cp1),
                );
                va1 = _mm256_fmadd_ps(load8_sample_avx2::<A_F32>(pa_f, pa_i, i + c * 8 + 8), wb, va1);
                c += 2;
            }

            let v = hsum256_ps(_mm256_add_ps(va0, va1));
            if rp.is_null() {
                *lp.add(j) += v * sa;
            } else {
                *lp.add(j) += v * gl;
                *rp.add(j) += v * gr;
            }
            pos += inc;
            if pos >= len {
                pos -= len;
            }
            inc += dinc;
        }
    }
    u.pos = pos;
    u.inc = inc;
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn mix_voice_single_avx2<const CHUNKS: usize>(
    ta: &WaveTable,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: Option<&mut [f32]>,
    tbl: &CubicSinc<CHUNKS>,
) {
    let guard_off = GUARD_PRE - (CHUNKS * 4 - 1);
    let sa = ta.scale();
    unsafe {
        match ta {
            WaveTable::F32(a) => mix_voice_single_avx2_inner::<CHUNKS, true>(
                a.as_ptr().add(guard_off), std::ptr::null(), sa, len_usize, u, l, r, tbl,
            ),
            WaveTable::I16 { data: a, .. } => mix_voice_single_avx2_inner::<CHUNKS, false>(
                std::ptr::null(), a.as_ptr().add(guard_off), sa, len_usize, u, l, r, tbl,
            ),
            WaveTable::Empty => {}
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[inline]
unsafe fn load8_sample_neon<const IS_F32: bool>(
    pf: *const f32,
    pi: *const i16,
    off: usize,
) -> (std::arch::aarch64::float32x4_t, std::arch::aarch64::float32x4_t) {
    use std::arch::aarch64::*;
    unsafe {
        if IS_F32 {
            (vld1q_f32(pf.add(off)), vld1q_f32(pf.add(off + 4)))
        } else {
            let s = vld1q_s16(pi.add(off));
            (vcvtq_f32_s32(vmovl_s16(vget_low_s16(s))), vcvtq_f32_s32(vmovl_s16(vget_high_s16(s))))
        }
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_voice_fade_neon_inner<const CHUNKS: usize, const A_F32: bool, const B_F32: bool>(
    pa_f: *const f32,
    pa_i: *const i16,
    pb_f: *const f32,
    pb_i: *const i16,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: &mut [f32],
    ca: f32,
    dca: f32,
    cb: f32,
    dcb: f32,
    tbl: &CubicSinc<CHUNKS>,
) {
    use std::arch::aarch64::*;
    let len = len_usize as f64;
    let max_i = len_usize - 1;
    let m = l.len();
    let (mut pos, mut inc) = (u.pos, u.inc);
    let dinc = u.dinc;
    let (gl, gr) = (u.gl, u.gr);
    unsafe {
        for j in 0..m {
            if pos >= len {
                pos -= len;
            }
            let i = (pos as usize).min(max_i);
            let f = (pos - i as f64) as f32;
            let sf = f * SINC_PHASES as f32;
            let p = (sf as usize).min(SINC_PHASES - 1);
            let uv = vdupq_n_f32(sf - p as f32);
            let pp = tbl.phases.get_unchecked(p).as_ptr() as *const f32;
            let mut va0 = vdupq_n_f32(0.0);
            let mut va1 = vdupq_n_f32(0.0);
            let mut vb0 = vdupq_n_f32(0.0);
            let mut vb1 = vdupq_n_f32(0.0);
            for c in 0..CHUNKS {
                let cp = pp.add(c * 32);
                let wl = vfmaq_f32(vld1q_f32(cp), uv, vfmaq_f32(vld1q_f32(cp.add(8)), uv, vfmaq_f32(vld1q_f32(cp.add(16)), uv, vld1q_f32(cp.add(24)))));
                let wh = vfmaq_f32(vld1q_f32(cp.add(4)), uv, vfmaq_f32(vld1q_f32(cp.add(12)), uv, vfmaq_f32(vld1q_f32(cp.add(20)), uv, vld1q_f32(cp.add(28)))));
                let (al, ah) = load8_sample_neon::<A_F32>(pa_f, pa_i, i + c * 8);
                let (bl, bh) = load8_sample_neon::<B_F32>(pb_f, pb_i, i + c * 8);
                va0 = vfmaq_f32(va0, al, wl);
                va1 = vfmaq_f32(va1, ah, wh);
                vb0 = vfmaq_f32(vb0, bl, wl);
                vb1 = vfmaq_f32(vb1, bh, wh);
            }
            let va = vaddq_f32(va0, va1);
            let vb = vaddq_f32(vb0, vb1);
            let at = j as f32;
            let v = vaddvq_f32(vfmaq_f32(vmulq_f32(vb, vdupq_n_f32(cb + dcb * at)), va, vdupq_n_f32(ca + dca * at)));
            l[j] += v * gl;
            r[j] += v * gr;
            pos += inc;
            if pos >= len {
                pos -= len;
            }
            inc += dinc;
        }
    }
    u.pos = pos;
    u.inc = inc;
}

#[cfg(target_arch = "aarch64")]
#[allow(clippy::too_many_arguments)]
unsafe fn mix_voice_fade_neon<const CHUNKS: usize>(
    ta: &WaveTable,
    tb: &WaveTable,
    len_usize: usize,
    u: &mut UniVoice,
    l: &mut [f32],
    r: &mut [f32],
    ca: f32,
    dca: f32,
    cb: f32,
    dcb: f32,
    tbl: &CubicSinc<CHUNKS>,
) {
    let guard_off = GUARD_PRE - (CHUNKS * 4 - 1);
    let sa = ta.scale();
    let sb = tb.scale();
    let (ca, dca, cb, dcb) = (ca * sa, dca * sa, cb * sb, dcb * sb);
    unsafe {
        match (ta, tb) {
            (WaveTable::F32(a), WaveTable::F32(b)) => mix_voice_fade_neon_inner::<CHUNKS, true, true>(
                a.as_ptr().add(guard_off), std::ptr::null(), b.as_ptr().add(guard_off), std::ptr::null(),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::F32(a), WaveTable::I16 { data: b, .. }) => mix_voice_fade_neon_inner::<CHUNKS, true, false>(
                a.as_ptr().add(guard_off), std::ptr::null(), std::ptr::null(), b.as_ptr().add(guard_off),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::I16 { data: a, .. }, WaveTable::F32(b)) => mix_voice_fade_neon_inner::<CHUNKS, false, true>(
                std::ptr::null(), a.as_ptr().add(guard_off), b.as_ptr().add(guard_off), std::ptr::null(),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            (WaveTable::I16 { data: a, .. }, WaveTable::I16 { data: b, .. }) => mix_voice_fade_neon_inner::<CHUNKS, false, false>(
                std::ptr::null(), a.as_ptr().add(guard_off), std::ptr::null(), b.as_ptr().add(guard_off),
                len_usize, u, l, r, ca, dca, cb, dcb, tbl,
            ),
            _ => {}
        }
    }
}

/// A frame's length in samples: a note's level goes in a straight line from one frame's end to the next.
fn frame_len(quality: i32, rate: f64) -> usize {
    let seconds = if quality >= 3 { 0.025 } else { 0.05 };
    (seconds * rate).round().max(1.0) as usize
}

/// A note's table length for `top` lines: sized tightly for periodic bandlimited reconstruction via adaptive
/// 16/32/64-tap cubic-Hermite Kaiser-windowed sinc (`len >= 2.13 * top` for drooping high lines and
/// `len >= 2.7 * min(top, lines_n)` for un-drooped lines, giving < -120 dB accuracy at compact table sizes).
fn table_len(top: usize, lines_n: usize, _quality: i32) -> usize {
    let need = (top * 213 / 100).max(top.min(lines_n) * 27 / 10).max(4096);
    need.next_power_of_two().min(1 << 17)
}

/// A fixed pitch uses C5 as its root. Pitch expression still offsets the note from that root.
fn tracked_pitch(pitch: f32, key: i32, tracked: bool) -> f64 {
    f64::from(pitch) - if tracked { 0.0 } else { 100.0 * f64::from(key - 60) }
}

/// A playing note.
struct Note {
    id: u64,
    key: i32,
    patch: Arc<Patch>,
    levels: Levels,
    velocity_gain: f64,
    released: bool,
    /// The release's rates are in use.
    timbre_released: bool,
    finished: bool,
    first: bool,
    block_left: usize,
    /// The note's end waits for the frame's end: the audio thread had no time to finish its next table.
    release_due: bool,
    arts: Vec<ArtRun>,
    mod_now: [f64; 2],
    // Spectrum.
    r: i32,
    top: usize,
    /// The lines of the table being made, with the fall they share kept out; each frame's factor per line; the line's value
    /// (1 with no seed; freed upon release); and (alt decay) what the line settles at.
    a: Vec<f32>,
    fac: Vec<f32>,
    gb: Vec<f32>,
    settle: Vec<f32>,
    power: f64,
    tau_dec: f64,
    tau_rel: f64,
    shift: f64,
    // Decay.
    alt_on: bool,
    /// What the lines' shared fall does to the level in a frame.
    step: f64,
    /// The lines fall at rates of their own, so each frame needs a table.
    shaped: bool,
    /// The level moves, so frames run.
    running: bool,
    // Tables.
    plan: Arc<Plan>,
    ifft: Option<Ifft>,
    ta: WaveTable,
    tb: WaveTable,
    /// Scales of `ta`, of `tb`, and of the table being made. A frame fades from `ta * sa` to `tb * sb`, or from `ta * sa`
    /// to `ta * sb` when `two` is false.
    sa: f64,
    sb: f64,
    sn: f64,
    two: bool,
    /// `ifft` (or offline `self.a[..=self.top_now]`) is making the table after `tb`.
    building: bool,
    passes_done: usize,
    frame: usize,
    frame_at: usize,
    // Output.
    uni: Vec<UniVoice>,
    gain: f64,
    dgain: f64,
    /// Declick: samples into its opening, how long that takes, and what the filter holds per channel.
    declick: usize,
    declick_len: usize,
    declick_held: [f32; 2],
    filters: Option<[FilterRun; 2]>,
    f_key: (i32, i32, bool),
    inputs: Inputs,
    /// The pitch of the fundamental last set.
    f0: f64,
    top_now: usize,
    top_a: usize,
    top_b: usize,
    /// Lines past Nyquist stay in, and fold back.
    folds: bool,
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn step_lines_avx2(a: &mut [f32], fac: &[f32], top: usize) -> f64 {
    use std::arch::x86_64::*;
    let ap = a.as_mut_ptr();
    let fp = fac.as_ptr();
    let mut k = 1usize;
    let mut acc0 = _mm256_setzero_pd();
    let mut acc1 = _mm256_setzero_pd();
    unsafe {
        while k + 8 <= top + 1 {
            let av = _mm256_loadu_ps(ap.add(k));
            let fv = _mm256_loadu_ps(fp.add(k));
            let v = _mm256_mul_ps(av, fv);
            _mm256_storeu_ps(ap.add(k), v);
            let lo = _mm256_cvtps_pd(_mm256_castps256_ps128(v));
            let hi = _mm256_cvtps_pd(_mm256_extractf128_ps::<1>(v));
            acc0 = _mm256_fmadd_pd(lo, lo, acc0);
            acc1 = _mm256_fmadd_pd(hi, hi, acc1);
            k += 8;
        }
        let s = _mm256_add_pd(acc0, acc1);
        let mut buf = [0.0f64; 4];
        _mm256_storeu_pd(buf.as_mut_ptr(), s);
        let mut sum = (buf[0] + buf[1]) + (buf[2] + buf[3]);
        while k <= top {
            let v = *ap.add(k) * *fp.add(k);
            *ap.add(k) = v;
            sum += f64::from(v) * f64::from(v);
            k += 1;
        }
        sum
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn set_rates_exp_avx2(rates: &mut [f32], span: f64) {
    use std::arch::x86_64::*;
    let n = rates.len();
    let rp = rates.as_mut_ptr();
    let neg_span = _mm256_set1_pd(-span);
    let mut i = 0usize;
    unsafe {
        while i + 4 <= n {
            let v = _mm256_cvtps_pd(_mm_loadu_ps(rp.add(i)));
            let y = exact_exp_4x_avx2(_mm256_mul_pd(v, neg_span));
            _mm_storeu_ps(rp.add(i), _mm256_cvtpd_ps(y));
            i += 4;
        }
    }
    while i < n {
        rates[i] = exact_exp(-f64::from(rates[i]) * span) as f32;
        i += 1;
    }
}

/// Trims trailing near-zero harmonics whose combined RMS energy is strictly < -134 dB below total table energy,
/// unlocking sparse IFFT pruning and lower sinc tap counts on decaying notes without audible error.
#[inline]
fn trim_used(a: &[f32], top_now: usize, power: f64) -> usize {
    let budget = power * 2.0 * 4e-14;
    let mut tail = 0.0f64;
    let mut used = top_now;
    while used > 1 {
        let v = f64::from(a[used]);
        let sq = v * v;
        if tail + sq > budget {
            break;
        }
        tail += sq;
        used -= 1;
    }
    used
}

impl Note {
    #[allow(clippy::too_many_arguments)]
    fn new(ctx: &Ctx, n: NoteOn, id: u64, previous: Option<f32>, knob_mods: [f64; 2], salt: u64, spare: &mut Spare) -> Note {
        let patch = ctx.patch.clone();
        let st = &patch.st;
        let key = round(f64::from(n.levels.pitch) * 0.01) as i32 + 60;
        let kmap = ((f64::from(n.levels.pitch) * 0.01 + 60.0).max(0.0)) / 120.0;
        let vel = f64::from(n.velocity);
        let idx = mod_index(knob_mods, n.levels);
        let value = |a: usize| note_on_value(ctx, &patch, a, kmap, vel, idx);

        let r = st.ints[RICH].clamp(6, 16);
        let lines_n = (1usize << (r - 1)) - 1;
        let cents = tracked_pitch(n.levels.pitch, key, st.key_pitch != 0) + 100.0 * f64::from(st.ints[COARSE]) + f64::from(st.ints[FINE]);
        let f_key = F60 * (cents / 1200.0).exp2();
        let f0 = f_key * f64::from(6 - r).exp2();

        // The top line. A note whose line `n` lies above the cut stops at the cut, further if an articulator can lower it; any
        // other runs on, and what lies past Nyquist folds back.
        let pitch_moves = st.arts[A_PITCH].env.enabled || st.arts[A_PITCH].lfo.enabled;
        let upper = if r <= 9 { lines_n } else { ((TOP_U * f64::from(r - 6).exp2()) as usize).min(MAX_TOP) };
        let folds = f_key <= CUT_KEY;
        let nyquist = if folds { usize::MAX } else { (0.5 * ctx.rate / f0) as usize };
        let below_cut = ((lines_n as f64 * (CUT_KEY / f_key)) as usize).clamp(1, lines_n);
        let cut = if folds { upper } else { below_cut };
        let reach = if pitch_moves { cut.saturating_mul(4) } else { cut };
        let top = upper.min(reach).max(1);
        // The level counts every line up to `n`, heard or not. A flat impulse map with no comb leaves the spectrum as the
        // seed stage made it. Any shape is normalised over half as many lines again, though those past `n` are not heard
        // as themselves: it reads quieter.
        let shaped = st.combs[M_IMPULSE] != 0 || st.finals[M_IMPULSE].points.windows(2).any(|p| p[0].level != p[1].level);
        let counted = if shaped { (3usize << (r - 2)).min(MAX_LINE) } else { lines_n };
        let calc = top.max(upper).max(counted);

        // The lines' values: each seed's through FULL, mixed by morphing, an empty first seed counting as 1.
        let morph = (f64::from(st.ints[MORPH]) / 1000.0 * value(A_MORPH)).clamp(0.0, 1.0);
        let seed_on = patch.seeds[0].is_some() || morph > 0.0;
        let full = (f64::from(st.ints[FULL]) + 2000.0 * value(A_FULL)).clamp(-1000.0, 1000.0);
        let curve = FullCurve::new(full);
        let mut g = spare.lines.pop().unwrap_or_default();
        g.clear();
        g.resize(calc + 1, 1.0);
        if seed_on {
            let rotation = round(value(A_ROT) * (lines_n + 1) as f64);
            let wrap = (lines_n + 1).min(MAX_TOP) as i64;
            // A second seed of "none" is a new pattern for each note.
            let mut fresh = spare.lines.pop().unwrap_or_default();
            if patch.seeds[1].is_none() && morph > 0.0 {
                pattern(note_word(salt, id), calc.max(lines_n + 1), &mut fresh);
            }
            {
                let second: &[f32] = patch.seeds[1].as_deref().map_or(&fresh[..], |v| &v[..]);
                if rotation == 0 && morph == 0.0 && curve.h <= 0.0 {
                    if let Some(v) = &patch.seeds[0] {
                        g[1..=calc].copy_from_slice(&v[1..=calc]);
                    }
                } else {
                    for k in 1..=calc {
                        let at = if rotation == 0 { k } else { ((k as i64 - 1 - rotation).rem_euclid(wrap) + 1) as usize };
                        let first = match &patch.seeds[0] {
                            Some(v) if morph < 1.0 => curve.at(f64::from(v[at])),
                            _ => 1.0,
                        };
                        let other = if morph > 0.0 { curve.at(f64::from(second[at])) } else { 0.0 };
                        g[k] = ((1.0 - morph) * first + morph * other) as f32;
                    }
                }
            }
            spare.put_line(fresh);
        }
        // PRE below 1 plays as 1.
        let pre = (f64::from(st.ints[PRE]) * value(A_PRE)).max(1.0) / 1000.0;
        let pre_floor = PRE_FLOOR * pre;

        // Where each line reads the maps.
        let shift = f64::from(value(A_SHIFT)) * (lines_n + 1) as f64;

        let [comb_forced, comb_impulse, comb_decay, _] = st.combs;
        let forced_flat = st.finals[M_FORCED].points.iter().all(|p| p.level == 0.0);
        let weigh = st.natural_weight;
        let mut a = spare.lines.pop().unwrap_or_default();
        a.clear();
        a.resize(calc + 1, 0.0);
        let mut settle = Vec::new();
        let alt = st.alt_decay;
        if alt {
            settle.resize(calc + 1, 0.0);
        }
        let gains = map_gains();
        // The seed stage alone, for the level without auto loudness.
        let mut seed_power = 0.0f64;
        let imp_flat = comb_impulse == 0 && st.finals[M_IMPULSE].is_flat();
        if forced_flat && !alt && imp_flat && !weigh {
            let imp_g = map_gain(gains, patch.lines[M_IMPULSE][0]);
            #[cfg(target_arch = "x86_64")]
            let k_start = if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                // SAFETY: AVX2+FMA checked above; `g` and `a` have length `calc + 1`.
                unsafe {
                    use std::arch::x86_64::*;
                    let one = _mm256_set1_pd(1.0);
                    let pf = _mm256_set1_pd(pre_floor);
                    let om_pf = _mm256_set1_pd(1.0 - pre_floor);
                    let c_pre = _mm256_set1_pd(-LN100 * pre);
                    let ig = _mm_set1_ps(imp_g);
                    let gp = g.as_ptr();
                    let ap = a.as_mut_ptr();
                    let mut k = 1usize;
                    let mut sp_acc = _mm256_setzero_pd();
                    while k + 4 <= calc + 1 {
                        let u = _mm256_cvtps_pd(_mm_loadu_ps(gp.add(k)));
                        let ge1 = _mm256_cmp_pd::<_CMP_GE_OQ>(u, one);
                        let denom = _mm256_fmadd_pd(om_pf, u, pf);
                        let arg = _mm256_mul_pd(c_pre, _mm256_sub_pd(_mm256_div_pd(one, denom), one));
                        let ev = _mm256_blendv_pd(exact_exp_4x_avx2(arg), one, ge1);
                        let vf = _mm256_cvtpd_ps(ev);
                        _mm_storeu_ps(ap.add(k), _mm_mul_ps(vf, ig));
                        if k + 3 <= lines_n {
                            let vd = _mm256_cvtps_pd(vf);
                            sp_acc = _mm256_fmadd_pd(vd, vd, sp_acc);
                        } else if k <= lines_n {
                            let mut tmp = [0.0f32; 4];
                            _mm_storeu_ps(tmp.as_mut_ptr(), vf);
                            for j in 0..(lines_n + 1 - k) {
                                seed_power += f64::from(tmp[j]) * f64::from(tmp[j]);
                            }
                        }
                        k += 4;
                    }
                    let mut sb = [0.0f64; 4];
                    _mm256_storeu_pd(sb.as_mut_ptr(), sp_acc);
                    seed_power += (sb[0] + sb[1]) + (sb[2] + sb[3]);
                    k
                }
            } else {
                1
            };
            #[cfg(not(target_arch = "x86_64"))]
            let k_start = 1;
            for k in k_start..=calc {
                let u = f64::from(g[k]);
                let v = if u >= 1.0 { 1.0 } else { exact_exp(-LN100 * pre * (1.0 / (pre_floor + (1.0 - pre_floor) * u) - 1.0)) as f32 };
                if k <= lines_n {
                    seed_power += f64::from(v) * f64::from(v);
                }
                a[k] = v * imp_g;
            }
        } else {
            for k in 1..=calc {
                if !forced_flat && comb_gate(comb_forced, k) {
                    let l = patch.final_line(M_FORCED, k, shift);
                    g[k] += (1.0 - g[k]) * l;
                }
                let u = f64::from(g[k]);
                let v = if u >= 1.0 { 1.0 } else { exact_exp(-LN100 * pre * (1.0 / (pre_floor + (1.0 - pre_floor) * u) - 1.0)) as f32 };
                if k <= lines_n {
                    seed_power += f64::from(v) * f64::from(v);
                }
                let w = if weigh { 1.0 / (k as f32).sqrt() } else { 1.0 };
                if alt {
                    let c = if comb_gate(comb_decay, k) { map_gain(gains, patch.final_line(M_DECAY, k, shift)) } else { 1.0 };
                    settle[k] = v * w * c;
                }
                // A comb on the impulse map silences the lines it leaves out.
                a[k] = if comb_gate(comb_impulse, k) { v * w * map_gain(gains, patch.final_line(M_IMPULSE, k, shift)) } else { 0.0 };
            }
        }
        let powers = |v: &[f32], last: usize| -> f64 { v.iter().take(last + 1).skip(1).map(|&y| f64::from(y) * f64::from(y)).sum::<f64>() * 0.5 };
        let scale = if st.auto_loudness {
            let p = powers(&a, counted).max(if alt { powers(&settle, counted) } else { 0.0 });
            if p > 0.0 { RMS / p.sqrt() } else { 1.0 }
        } else {
            let p = seed_power * 0.5;
            if p > 0.0 { 2.0 * RMS / p.sqrt() } else { 1.0 }
        };
        // Past line `n` what sounds is an image of the lines below it, drooping.
        for k in lines_n + 1..=calc {
            let m = mirror_line(r, k);
            a[k] = a.get(m).copied().unwrap_or(0.0);
            g[k] = g.get(m).copied().unwrap_or(1.0);
            if alt {
                settle[k] = settle.get(m).copied().unwrap_or(0.0);
            }
        }
        // Decay and release times, with their maps.
        let time = |field: usize, art: usize| -> f64 {
            let x = (f64::from(st.ints[field]) / 10000.0).clamp(0.0, 1.0);
            let t0 = time_of(x);
            0.05 + (t0 - 0.05) * value(art).max(0.0)
        };
        let tau_dec = if st.ints[DEC] >= 10000 { f64::INFINITY } else { time(DEC, A_DEC) / LN100 };
        let tau_rel = time(REL, A_REL) / LN100;

        let quality = if ctx.offline { 4 } else { st.quality };
        let frame = frame_len(quality, ctx.rate);
        let span = frame as f64 / ctx.rate;
        // Where the note starts in its wave: the search reads the lines up to `n` as they are at the end of the first frame.
        let start = {
            let (plain, fade) = (tau_dec * LN100, (-span / tau_dec).exp());
            let look = |k: usize| -> f64 {
                let level = f64::from(a[k]);
                if alt {
                    let s = f64::from(settle[k]);
                    s + (level - s) * fade
                } else if tau_dec.is_finite() {
                    level * exact_exp(-LN100 * span / line_time(plain, patch.time_factor(M_DECAY, k, shift), g[k]))
                } else {
                    level
                }
            };
            start_place(r, below_cut, look, spare)
        };

        let droops = droops();
        let droop = |k: usize| -> f32 { if r < 10 { 1.0 } else { droops[(k << (16 - r)).min(MAX_TOP)] } };
        let mut power = 0.0f64;
        for k in 1..=top {
            let d = droop(k) * scale as f32;
            a[k] *= d;
            power += f64::from(a[k]) * f64::from(a[k]);
            if alt {
                settle[k] *= d;
            }
        }
        a.truncate(top + 1);
        g.truncate(top + 1);
        settle.truncate(top + 1);

        // The live articulators.
        let mut arts: Vec<ArtRun> = (0..=A_U_PITCH).map(|i| ArtRun::new(ctx, &patch, i, kmap, vel)).collect();
        if st.key_pitch != 0 && st.porta && st.arts[A_PITCH].env.enabled && st.arts[A_PITCH].env.decay >= 0 {
            if let Some(prev) = previous {
                let mut d = f64::from(prev) - f64::from(n.levels.pitch);
                match st.porta_limit {
                    1 => {
                        while d.abs() > 1250.0 {
                            d -= 1200.0 * d.signum();
                        }
                    }
                    k @ 2..=5 => {
                        let lim = f64::from(6 - i32::from(k)) * 100.0;
                        d = d.clamp(-lim, lim);
                    }
                    _ => {}
                }
                let run = &mut arts[A_PITCH];
                let c = &st.arts[A_PITCH].env;
                if st.porta_variable {
                    run.env.scales[0] *= (d.abs() * (1.0 / 1200.0)) as f32;
                }
                run.env.reset(c, (d / 1200.0) as f32);
            }
        }

        // The first table.
        let len = table_len(top, lines_n, quality);
        let plan = plan_for(len);
        let mut ifft = spare.take_ifft(plan.clone());
        let top_now = trim_used(&a, top.min(nyquist).max(1), power * 0.5);
        let (h_re, h_im) = phasors_soa();
        ifft.load_smith(&a, h_re, h_im, top_now, 1usize << (r - 1));
        ifft.finish();
        let mut ta = WaveTable::Empty;
        ta.load_from_ifft(&ifft, false, spare);
        let note_ifft = if ctx.offline {
            spare.put_ifft(ifft);
            None
        } else {
            Some(ifft)
        };

        // The unison.
        let phs = (f64::from(st.ints[U_PHS]) / 128.0 * value(A_U_PHASE)).clamp(0.0, 1.0);
        let mut uni = unison(st, len as f64, phase_law(phs, r));
        for u in &mut uni {
            u.pos = (u.pos + start * len as f64).rem_euclid(len as f64);
        }
        // The filter opens over a time that grows with the square of the rate, as measured from 22.05 to 192 kHz.
        let declick_len = if st.declick { (96.0 * (ctx.rate / 44100.0).powi(2)).round() as usize } else { 0 };

        let fac = spare.lines.pop().unwrap_or_default();
        let mut note = Note {
            id,
            key,
            levels: n.levels,
            velocity_gain: vel.clamp(0.0, 1.0) / (100.0 / 128.0),
            released: false,
            timbre_released: false,
            finished: false,
            first: true,
            block_left: 0,
            release_due: false,
            arts,
            mod_now: knob_mods,
            r,
            top,
            a,
            fac,
            gb: g,
            settle,
            power: power * 0.5,
            tau_dec,
            tau_rel,
            shift,
            alt_on: alt,
            step: 1.0,
            shaped: false,
            running: false,
            plan,
            ifft: note_ifft,
            ta,
            tb: WaveTable::Empty,
            sa: 1.0,
            sb: 1.0,
            sn: 1.0,
            two: false,
            building: false,
            passes_done: 0,
            frame,
            frame_at: 0,
            uni,
            gain: 0.0,
            dgain: 0.0,
            declick: 0,
            declick_len,
            declick_held: [0.0; 2],
            filters: None,
            f_key: (-1, -1, false),
            inputs: Inputs::default(),
            f0,
            top_now,
            top_a: top_now,
            top_b: top_now,
            folds,
            patch,
        };
        note.set_rates(ctx, false, spare);
        note.first_frame(ctx, spare);
        if !note.building {
            if let Some(ifft) = note.ifft.take() {
                spare.put_ifft(ifft);
            }
            if !note.two && !note.tb.is_empty() {
                spare.put_wave(std::mem::take(&mut note.tb));
            }
        }
        note
    }

    /// Works out what a frame does in this phase: what the lines share goes to the table's scale, the rest to the per-line
    /// factors.
    fn set_rates(&mut self, ctx: &Ctx, release: bool, spare: &mut Spare) {
        let tau = if release { self.tau_rel } else { self.tau_dec };
        let which = if release { M_RELEASE } else { M_DECAY };
        self.alt_on = !release && self.patch.st.alt_decay;
        self.step = 1.0;
        self.shaped = false;
        if !tau.is_finite() {
            if release && !self.gb.is_empty() {
                spare.put_line(std::mem::take(&mut self.gb));
            }
            return;
        }
        self.running = true;
        let span = self.frame as f64 / ctx.rate;
        let top = self.top;
        let mut rates = std::mem::take(&mut self.fac);
        rates.clear();
        rates.resize(top + 1, 1.0);
        let plain = tau * LN100;
        let eq_flat = self.patch.st.finals[which].points.iter().all(|p| p.level == 0.5);
        let peak = self.a.iter().fold(0.0f32, |m, &v| m.max(v));
        let floor = peak * 1e-4;
        let mut low = f64::INFINITY;
        if eq_flat {
            let dt = plain - TIME_FLOOR;
            for k in 1..=top {
                let v = LN100 / (TIME_FLOOR + dt * f64::from(self.gb[k]));
                rates[k] = v as f32;
                if self.a[k] >= floor && v < low {
                    low = v;
                }
            }
        } else {
            for k in 1..=top {
                let c = self.patch.time_factor(which, mirror_line(self.r, k), self.shift);
                let v = LN100 / line_time(plain, c, self.gb[k]);
                rates[k] = v as f32;
                if self.a[k] >= floor && v < low {
                    low = v;
                }
            }
        }
        if !low.is_finite() {
            low = 1.0 / tau;
        }
        let mut any = self.alt_on;
        for k in 1..=top {
            let e = (f64::from(rates[k]) - low).max(0.0);
            rates[k] = e as f32;
            if e * span > 1e-5 && self.a[k] >= floor {
                any = true;
            }
        }
        if self.alt_on {
            let f = exact_exp(-span / tau) as f32;
            rates.iter_mut().for_each(|v| *v = f);
            self.fac = rates;
        } else {
            self.step = exact_exp(-low * span);
            if any {
                #[cfg(target_arch = "x86_64")]
                if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                    // SAFETY: AVX2+FMA checked above.
                    unsafe { set_rates_exp_avx2(&mut rates, span) };
                } else {
                    for v in rates.iter_mut() {
                        *v = exact_exp(-f64::from(*v) * span) as f32;
                    }
                }
                #[cfg(not(target_arch = "x86_64"))]
                for v in rates.iter_mut() {
                    *v = exact_exp(-f64::from(*v) * span) as f32;
                }
                self.fac = rates;
            } else {
                // Uniform decay: per-line factors are unused.
                spare.put_line(rates);
            }
        }
        self.shaped = any;
        // Release is the final timbre phase: `gb` will never be read again.
        if release && !self.gb.is_empty() {
            spare.put_line(std::mem::take(&mut self.gb));
        }
    }

    /// The frames from the note's start: the first fades to the lines at its end, which a note needs to play at all.
    fn first_frame(&mut self, ctx: &Ctx, spare: &mut Spare) {
        if !self.running {
            return;
        }
        self.sb = self.step;
        if self.shaped {
            self.make_lines(ctx, spare);
            self.finish_spec_into_tb(spare);
        }
        self.next_table(ctx, spare);
    }

    /// Finishes the table being built into `self.tb`, borrowing a shared `Ifft` from `spare`
    /// when `self.ifft` is `None` (offline mode).
    fn finish_spec_into_tb(&mut self, spare: &mut Spare) {
        let compact = self.sn < COMPACT_THRESHOLD;
        if let Some(ifft) = &mut self.ifft {
            ifft.finish();
            self.tb.load_from_ifft(ifft, compact, spare);
        } else {
            let (h_re, h_im) = phasors_soa();
            let mut ifft = spare.take_ifft(self.plan.clone());
            ifft.load_smith(&self.a, h_re, h_im, self.top_now, 1usize << (self.r - 1));
            ifft.finish();
            self.tb.load_from_ifft(&ifft, compact, spare);
            spare.put_ifft(ifft);
        }
        self.top_b = self.top_now;
        self.two = true;
        self.building = false;
    }

    /// One step of the lines, loaded for making into a table.
    fn make_lines(&mut self, ctx: &Ctx, spare: &mut Spare) {
        self.step_lines(1);
        let nyquist = if self.folds { usize::MAX } else { (0.5 * ctx.rate / (self.f0 * self.widest())) as usize };
        let top = self.top;
        self.top_now = trim_used(&self.a, top.min(nyquist).max(1), self.power);
        if !ctx.offline {
            let (h_re, h_im) = phasors_soa();
            let ifft = self.ifft.get_or_insert_with(|| spare.take_ifft(self.plan.clone()));
            ifft.load_smith(&self.a, h_re, h_im, self.top_now, 1usize << (self.r - 1));
        }
        self.building = true;
        self.passes_done = 0;
    }

    /// Starts the table for after `tb`, if the lines need one.
    fn next_table(&mut self, ctx: &Ctx, spare: &mut Spare) {
        self.sn = self.sb * self.step;
        if self.shaped {
            self.make_lines(ctx, spare);
        }
    }

    /// `tb` takes the table that has been made, if one has.
    fn take_table(&mut self, spare: &mut Spare) {
        if self.building {
            self.finish_spec_into_tb(spare);
        }
        self.sb = self.sn;
    }

    /// A frame ends: the next fades from where this one ended.
    fn knot(&mut self, ctx: &Ctx, spare: &mut Spare) {
        if self.two {
            std::mem::swap(&mut self.ta, &mut self.tb);
            self.top_a = self.top_b;
            self.two = false;
        }
        self.sa = self.sb;
        self.take_table(spare);
        self.frame_at = 0;
        if self.release_due {
            self.release_due = false;
            self.set_rates(ctx, true, spare);
        }
        self.next_table(ctx, spare);
    }

    /// What finishing the table in the making takes, in lines.
    fn table_cost(&self) -> f64 {
        match (&self.ifft, self.building) {
            (Some(ifft), true) => self.top as f64 * (1.0 - self.passes_done as f64 / ifft.passes().max(1) as f64),
            _ => 0.0,
        }
    }

    /// The lines take up the release's rates. A new frame starts now from where the level is, and fades to the table made
    /// next under the old rates: only after it do the new rates sound. With no time for the table, the note takes them up
    /// at the frame's end.
    fn take_release(&mut self, ctx: &Ctx, credit: &mut f64, spare: &mut Spare) {
        let cost = self.table_cost();
        if *credit < cost {
            self.release_due = true;
            return;
        }
        *credit -= cost;
        let w = self.frame_at as f64 / self.frame as f64;
        if self.two {
            let (ca, cb) = ((self.sa * (1.0 - w)) as f32, (self.sb * w) as f32);
            self.ta.blend_with(&self.tb, ca, cb, spare);
            self.top_a = self.top_a.max(self.top_b);
            self.sa = 1.0;
        } else {
            self.sa += (self.sb - self.sa) * w;
        }
        self.take_table(spare);
        self.frame_at = 0;
        self.set_rates(ctx, true, spare);
        self.next_table(ctx, spare);
    }

    /// Runs a share of the next table's work, finishing the table by the frame's end.
    fn table_work(&mut self, ctx: &Ctx) {
        if !self.building {
            return;
        }
        let Some(ifft) = &mut self.ifft else { return };
        let total = ifft.passes();
        let due = (total * (self.frame_at + ctx.big_b)).div_ceil(self.frame).min(total);
        while self.passes_done < due && !ifft.done() {
            ifft.pass();
            self.passes_done += 1;
        }
    }

    /// One step of the lines' decay; `power` follows.
    fn step_lines(&mut self, steps: u32) {
        let mut sum = 0.0f64;
        if self.alt_on {
            for _ in 0..steps {
                for k in 1..=self.top {
                    let f = self.fac[k];
                    self.a[k] = self.settle[k] + (self.a[k] - self.settle[k]) * f;
                }
            }
            for k in 1..=self.top {
                sum += f64::from(self.a[k]) * f64::from(self.a[k]);
            }
        } else if steps == 1 {
            #[cfg(target_arch = "x86_64")]
            if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                // SAFETY: AVX2+FMA checked above; `self.a` and `self.fac` both have length `>= self.top + 1`.
                sum = unsafe { step_lines_avx2(&mut self.a, &self.fac, self.top) };
            } else {
                for k in 1..=self.top {
                    let v = self.a[k] * self.fac[k];
                    self.a[k] = v;
                    sum += f64::from(v) * f64::from(v);
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            for k in 1..=self.top {
                let v = self.a[k] * self.fac[k];
                self.a[k] = v;
                sum += f64::from(v) * f64::from(v);
            }
        } else {
            let p = steps as i32;
            for k in 1..=self.top {
                let v = self.a[k] * self.fac[k].powi(p);
                self.a[k] = v;
                sum += f64::from(v) * f64::from(v);
            }
        }
        self.power = sum * 0.5;
    }

    /// The widest detune now: for the Nyquist cut.
    fn widest(&self) -> f64 {
        let top = self.uni.iter().map(|u| u.target).fold(0.0, f64::max);
        let low = self.uni.iter().map(|u| u.target).fold(f64::INFINITY, f64::min);
        if low > 0.0 && low.is_finite() { (top / low).sqrt().max(1.0) } else { 1.0 }
    }

    /// The control block's work.
    fn control(&mut self, ctx: &Ctx, credit: &mut f64, spare: &mut Spare) {
        let live = &ctx.patch.st;
        let dt = if self.first { 0.0 } else { 1.0 };
        // Mod X and Y.
        let knobs = [f64::from(live.ints[MOD_X]), f64::from(live.ints[MOD_Y])];
        for m in 0..2 {
            self.mod_now[m] = if live.smooth {
                let c = (0.01f64.ln() * ctx.big_b as f64 / 96.0 * 44100.0 / ctx.rate).exp();
                knobs[m] + (self.mod_now[m] - knobs[m]) * c
            } else {
                knobs[m]
            };
        }
        let idx = mod_index(self.mod_now, self.levels);
        let mut values = [0.0f32; 5];
        let patch = self.patch.clone();
        for (a, run) in self.arts.iter_mut().enumerate() {
            values[a] = run.advance(&patch, a, dt, idx);
        }
        // Link timbre release to volume decay.
        if live.link_release && !self.timbre_released && self.arts[A_VOLUME].env_on && self.arts[A_VOLUME].env.passed_decay {
            self.timbre_released = true;
            self.take_release(ctx, credit, spare);
        }
        // Pitch. The key and velocity maps move it four times as far as the X and Y maps, the envelope and the LFO.
        let fixed = f64::from(self.arts[A_PITCH].fixed);
        let moving = f64::from(values[A_PITCH]) - fixed;
        let pitch = tracked_pitch(self.levels.pitch, self.key, live.key_pitch != 0);
        let cents = pitch + 100.0 * f64::from(live.ints[COARSE]) + f64::from(live.ints[FINE]) + fixed * 4800.0 + moving * 1200.0;
        let f0 = F60 * (cents / 1200.0).exp2() * f64::from(6 - self.r).exp2();
        self.f0 = f0;
        let len = self.plan.len as f64;
        let base = f0 * len / ctx.rate;
        let range = ((f64::from(live.ints[U_PITCH]) * f64::from(values[A_U_PITCH].max(0.0)) / 256.0 * 11f64.ln()).exp() - 1.0) * 5.0;
        let b = ctx.big_b as f64;
        for u in self.uni.iter_mut() {
            let target = (base * (u.shape * range / 1200.0).exp2()).min(len * 0.9);
            u.target = target;
            if self.first {
                u.inc = target;
                u.dinc = 0.0;
            } else {
                u.dinc = (target - u.inc) / b;
            }
        }
        // The gain.
        let level = c3(f64::from(live.ints[LEVEL]) / 128.0);
        let velocity = if live.vel_vol != 0 { self.velocity_gain } else { 1.0 };
        let target = level * velocity * f64::from(self.levels.vol) * f64::from(values[A_VOLUME]).max(0.0);
        if self.first {
            self.gain = target;
            self.dgain = 0.0;
        } else {
            self.dgain = (target - self.gain) / b;
        }
        // The filter.
        let fk = (live.ints[F_TYPE].clamp(0, 3), live.ints[F_MODE].clamp(0, 3), live.ints[FLAT] != 0);
        if fk != self.f_key {
            self.f_key = fk;
            self.filters = (fk.1 != 0).then(|| {
                let mut h = [0i32; 10];
                h[0] = fk.1;
                let kind = [3u8, 4, 5, 6][fk.0 as usize];
                let make = || FilterRun::new(h, kind, true, fk.2, ctx.rate as u32, 1.0);
                [make(), make()]
            });
        }
        self.inputs = Inputs {
            c: live.ints[CUT] as f32 / 256.0 + values[A_CUT],
            r: live.ints[RES] as f32 / 256.0 + values[A_RES],
            volume: 1.0,
            ..Inputs::default()
        };
        // The tables.
        self.table_work(ctx);
        // The end: the volume envelope after the release, or silence.
        let vol_done = self.arts[A_VOLUME].env_on && self.arts[A_VOLUME].env.finished();
        let quiet = target.abs() * self.sb.max(self.sa) * self.power.sqrt() < SILENCE && !self.first;
        if (self.released && vol_done) || (quiet && (self.released || self.sb < 1e-3 || self.power < 1e-12)) {
            self.finished = true;
        }
        self.first = false;
    }

    /// Sums `m` frames into `l` and `r` (which hold 0s), gain and filter applied.
    fn mix(&mut self, ctx: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let m = l.len();
        let len_usize = self.plan.len;
        let fade = self.two;
        let single = self.uni.len() == 1;
        // Where the frame is: the level goes in a straight line.
        let dw = 1.0 / self.frame as f64;
        let w0 = self.frame_at as f64 * dw;
        let (ca, dca, cb, dcb) = (
            (self.sa * (1.0 - w0)) as f32,
            (-self.sa * dw) as f32,
            (self.sb * w0) as f32,
            (self.sb * dw) as f32,
        );
        let eff_top = if fade { self.top_a.max(self.top_b) } else { self.top_a };
        if eff_top * 5 <= len_usize {
            mix_voices(&self.ta, &self.tb, len_usize, &mut self.uni, l, r, fade, single, ca, dca, cb, dcb, sinc16_table());
        } else if eff_top * 20 <= len_usize * 7 {
            mix_voices(&self.ta, &self.tb, len_usize, &mut self.uni, l, r, fade, single, ca, dca, cb, dcb, sinc32_table());
        } else {
            mix_voices(&self.ta, &self.tb, len_usize, &mut self.uni, l, r, fade, single, ca, dca, cb, dcb, sinc64_table());
        }
        if self.running {
            self.frame_at += m;
        }
        // The gain. One table takes its frame's line here. Declick: a one-pole filter that opens from shut.
        let (c0, dc) = if fade { (1.0, 0.0) } else { (ca + cb, dca + dcb) };
        let (mut g, dg) = (self.gain, self.dgain);
        if self.declick >= self.declick_len {
            for j in 0..m {
                let v = g as f32 * (c0 + dc * j as f32);
                l[j] *= v;
                r[j] *= v;
                g += dg;
            }
        } else {
            for j in 0..m {
                let v = g as f32 * (c0 + dc * j as f32);
                l[j] *= v;
                r[j] *= v;
                if self.declick < self.declick_len {
                    let open = self.declick as f32 / self.declick_len as f32;
                    let [hl, hr] = &mut self.declick_held;
                    *hl += open * (l[j] - *hl);
                    *hr += open * (r[j] - *hr);
                    l[j] = *hl;
                    r[j] = *hr;
                    self.declick += 1;
                }
                g += dg;
            }
        }
        self.gain = g;
        // The filter.
        if let Some(f) = &mut self.filters {
            f[0].run(l, self.inputs, ctx.kf, ctx.ramp_a, ctx.svf, None, false);
            f[1].run(r, self.inputs, ctx.kf, ctx.ramp_a, ctx.svf, None, false);
        }
    }

    fn release(&mut self, ctx: &Ctx, credit: &mut f64, spare: &mut Spare) {
        if self.released {
            return;
        }
        self.released = true;
        for (a, run) in self.arts.iter_mut().enumerate() {
            let art = &self.patch.st.arts[a];
            run.env.release(&art.env);
            run.lfo.walk.release(&art.lfo);
        }
        if !self.timbre_released {
            self.timbre_released = true;
            self.take_release(ctx, credit, spare);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn mix_voices<const CHUNKS: usize>(
    ta: &WaveTable,
    tb: &WaveTable,
    len_usize: usize,
    uni: &mut [UniVoice],
    l: &mut [f32],
    r: &mut [f32],
    fade: bool,
    single: bool,
    ca: f32,
    dca: f32,
    cb: f32,
    dcb: f32,
    tbl: &CubicSinc<CHUNKS>,
) {
    let m = l.len();
    let len = len_usize as f64;
    let max_i = len_usize - 1;
    #[cfg(target_arch = "x86_64")]
    let avx2_fma = std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma");
    for u in uni.iter_mut() {
        #[cfg(target_arch = "x86_64")]
        if avx2_fma {
            if fade {
                // SAFETY: AVX2+FMA checked above; `ta`/`tb` have `len_usize + GUARD_TOTAL` entries.
                unsafe { mix_voice_fade_avx2(ta, tb, len_usize, u, l, r, ca, dca, cb, dcb, tbl) };
            } else if single {
                unsafe { mix_voice_single_avx2(ta, len_usize, u, l, None, tbl) };
                r.copy_from_slice(l);
            } else {
                unsafe { mix_voice_single_avx2(ta, len_usize, u, l, Some(r), tbl) };
            }
            continue;
        }
        #[cfg(target_arch = "aarch64")]
        if fade {
            unsafe { mix_voice_fade_neon(ta, tb, len_usize, u, l, r, ca, dca, cb, dcb, tbl) };
            continue;
        }
        let (mut pos, mut inc) = (u.pos, u.inc);
        let dinc = u.dinc;
        let (gl, gr) = (u.gl, u.gr);
        let sa = ta.scale();
        let sb = tb.scale();
        if fade {
            let (ca, dca, cb, dcb) = (ca * sa, dca * sa, cb * sb, dcb * sb);
            for j in 0..m {
                if pos >= len {
                    pos -= len;
                }
                let i = (pos as usize).min(max_i);
                let f = (pos - i as f64) as f32;
                let a = sinc_cubic_scalar_wt(ta, i, f, tbl);
                let b = sinc_cubic_scalar_wt(tb, i, f, tbl);
                let at = j as f32;
                let v = a * (ca + dca * at) + b * (cb + dcb * at);
                l[j] += v * gl;
                r[j] += v * gr;
                pos += inc;
                if pos >= len {
                    pos -= len;
                }
                inc += dinc;
            }
        } else if single {
            for x in l.iter_mut() {
                if pos >= len {
                    pos -= len;
                }
                let i = (pos as usize).min(max_i);
                let f = (pos - i as f64) as f32;
                *x += sinc_cubic_scalar_wt(ta, i, f, tbl) * sa;
                pos += inc;
                if pos >= len {
                    pos -= len;
                }
                inc += dinc;
            }
            r.copy_from_slice(l);
        } else {
            let (gl, gr) = (gl * sa, gr * sa);
            for j in 0..m {
                if pos >= len {
                    pos -= len;
                }
                let i = (pos as usize).min(max_i);
                let f = (pos - i as f64) as f32;
                let v = sinc_cubic_scalar_wt(ta, i, f, tbl);
                l[j] += v * gl;
                r[j] += v * gr;
                pos += inc;
                if pos >= len {
                    pos -= len;
                }
                inc += dinc;
            }
        }
        u.pos = pos;
        u.inc = inc;
    }
}

/// Where a note of RICH `r` starts in its wave, in cycles: the sample nearest zero of one period of its lines `1..=lines` at
/// the levels `level(k)`, with no images, on a coarse grid.
fn start_place(r: i32, lines: usize, level: impl Fn(usize) -> f64, spare: &mut Spare) -> f64 {
    let size = 1usize << if r <= 9 { r + 1 } else { r };
    let (h_re, h_im) = phasors_soa();
    let mut amps = spare.lines.pop().unwrap_or_default();
    amps.clear();
    amps.reserve(lines + 1);
    amps.push(0.0);
    for k in 1..=lines {
        amps.push(level(k) as f32);
    }
    let mut ifft = spare.take_ifft(plan_for(size));
    ifft.load_smith(&amps, h_re, h_im, lines, 1usize << (r - 1));
    ifft.finish();
    let mut wave = spare.tables.pop().unwrap_or_default();
    wave.clear();
    wave.reserve(size);
    // SAFETY: `ifft.take` writes all `size` floats.
    #[allow(clippy::uninit_vec)]
    unsafe {
        wave.set_len(size);
    }
    ifft.take(&mut wave);
    let mut best = (f32::INFINITY, 0usize);
    for (i, v) in wave.iter().enumerate() {
        if v.abs() < best.0 {
            best = (v.abs(), i);
        }
    }
    spare.put_table(wave);
    spare.put_line(amps);
    spare.put_ifft(ifft);
    best.1 as f64 / size as f64
}

/// The mod tables' index for a note.
fn mod_index(knobs: [f64; 2], l: Levels) -> [usize; 2] {
    [
        round(knobs[0] + f64::from(l.mod_x) * 256.0).clamp(0, 512) as usize,
        round(knobs[1] + f64::from(l.mod_y) * 256.0).clamp(0, 512) as usize,
    ]
}

/// The FFT plan of a length (the start search's from 2^7, `table_len`'s 2^12 to 2^17), initialized lazily per size
/// so unused lengths never allocate megabytes of twiddle tables.
fn plan_for(len: usize) -> Arc<Plan> {
    static T: [OnceLock<Arc<Plan>>; 12] = [const { OnceLock::new() }; 12];
    let b = (len.trailing_zeros() as usize).clamp(7, 18);
    T[b - 7].get_or_init(|| Plan::new(1 << b)).clone()
}

/// What finished notes leave for the next ones, shared per thread across all `Smith` instances with tight bounds.
#[derive(Default)]
struct Spare {
    lines: Vec<Vec<f32>>,
    tables: Vec<Vec<f32>>,
    i16_tables: Vec<Vec<i16>>,
    iffts: Vec<Ifft>,
}

impl Spare {
    fn take_ifft(&mut self, plan: Arc<Plan>) -> Ifft {
        match self.iffts.pop() {
            Some(mut ifft) => {
                ifft.rebind(plan);
                ifft
            }
            None => Ifft::new(plan),
        }
    }

    fn put_ifft(&mut self, ifft: Ifft) {
        if self.iffts.is_empty() {
            self.iffts.push(ifft);
        } else if ifft.capacity() > self.iffts[0].capacity() {
            self.iffts[0] = ifft;
        }
    }

    fn put_line(&mut self, v: Vec<f32>) {
        if v.capacity() > 0 && self.lines.len() < 3 {
            self.lines.push(v);
        }
    }

    fn put_table(&mut self, v: Vec<f32>) {
        if v.capacity() > 0 && self.tables.len() < 2 {
            self.tables.push(v);
        }
    }

    fn put_i16(&mut self, v: Vec<i16>) {
        if v.capacity() > 0 && self.i16_tables.len() < 2 {
            self.i16_tables.push(v);
        }
    }

    fn put_wave(&mut self, w: WaveTable) {
        match w {
            WaveTable::F32(v) => self.put_table(v),
            WaveTable::I16 { data, .. } => self.put_i16(data),
            WaveTable::Empty => {}
        }
    }

    fn keep(&mut self, note: Note) {
        for v in [note.a, note.fac, note.gb] {
            self.put_line(v);
        }
        self.put_wave(note.ta);
        self.put_wave(note.tb);
        if let Some(ifft) = note.ifft {
            self.put_ifft(ifft);
        }
    }
}

thread_local! {
    static SMITH_SPARE: RefCell<Spare> = RefCell::new(Spare::default());
    static SMITH_AUDIO_SCRATCH: RefCell<(Bus, Bus, Vec<f32>, Vec<f32>)> = const {
        RefCell::new(([Vec::new(), Vec::new()], [Vec::new(), Vec::new()], Vec::new(), Vec::new()))
    };
}

/// A note-on waiting for its turn to start.
struct Waiting {
    n: NoteOn,
    id: u64,
    released: bool,
}

/// How many lines the audio thread takes on starting per second: half its time, at about 80 ns per line. A note always
/// fits when none has started for a while; the others of a big chord at high RICH wait a block or so rather than miss
/// the block's deadline.
const START_LINES_PER_SECOND: f64 = 6.25e6;

/// What starting a note of RICH `r` takes, in lines at most.
fn start_cost(r: i32) -> f64 {
    let r = r.clamp(6, 16);
    let lines = if r <= 9 { (1usize << (r - 1)) - 1 } else { ((TOP_U * f64::from(r - 6).exp2()) as usize).min(MAX_TOP) };
    lines.max(1024) as f64
}

/// The synthesizer as a host sees it: a patch, notes in and out, and render calls of stereo.
pub struct Smith {
    rate: f64,
    offline: bool,
    tempo: f64,
    patch: Arc<Patch>,
    big_b: usize,
    seconds: f64,
    kf: f32,
    ramp_a: f32,
    svf: Arc<SvfTables>,
    section: Option<Section>,
    fx_used: bool,
    notes: Vec<Note>,
    next_id: u64,
    previous: Option<f32>,
    salt: u64,
    waiting: Vec<Waiting>,
    start_credit: f64,
}

/// Whether the effects run at all.
fn fx_used(f: &cs::State) -> bool {
    f.s[16] != 0 || f.delays[0].on || f.reverb.on || f.eq.mode != 0
}

impl Smith {
    pub fn new(rate: u32) -> Smith {
        let rate = rate.max(1);
        let patch = Patch::default_patch_arc();
        let used = fx_used(&patch.fx);
        let mut s = Smith {
            rate: f64::from(rate),
            offline: false,
            tempo: 120.0,
            patch,
            big_b: 96,
            seconds: 96.0 / 44100.0,
            kf: 1.0,
            ramp_a: 0.01,
            svf: SvfTables::shared(1.0),
            section: None,
            fx_used: used,
            notes: Vec::new(),
            next_id: 1,
            previous: None,
            salt: 0x5EED,
            waiting: Vec::new(),
            start_credit: MAX_TOP as f64,
        };
        let _ = (phasors_soa(), plan_for(1 << 12), map_gains(), droops(), sinc16_table(), sinc32_table(), sinc64_table());
        s.setup_rate();
        s
    }

    fn setup_rate(&mut self) {
        let rate = self.rate;
        self.big_b = (round(96.0 * rate / 44100.0 / 4.0) * 4).max(4) as usize;
        self.seconds = self.big_b as f64 / rate;
        let k44 = 44100.0 / rate;
        self.kf = k44 as f32;
        self.ramp_a = (f64::from(0.001f32) * k44 * 10.0) as f32;
        self.svf = SvfTables::shared(self.kf);
        self.section = if self.fx_used { Some(Section::new(&self.patch.fx, rate as u32, 0, self.tempo as f32)) } else { None };
    }

    pub fn patch(&self) -> &Patch {
        &self.patch
    }

    /// Loads a state (event 213's bytes); stops what plays. `false` when it is no state.
    pub fn load_state(&mut self, bytes: &[u8]) -> bool {
        match State::from_bytes(bytes) {
            Some(st) => {
                self.set_patch(Patch::new(st));
                true
            }
            None => false,
        }
    }

    /// Plays `p` from now on; stops what plays.
    pub fn set_patch(&mut self, p: Patch) {
        self.set_patch_arc(Arc::new(p));
    }

    /// Plays a shared patch `p` from now on; stops what plays.
    pub fn set_patch_arc(&mut self, p: Arc<Patch>) {
        self.notes.clear();
        self.waiting.clear();
        self.patch = p;
        self.fx_used = fx_used(&self.patch.fx);
        self.section = if self.fx_used { Some(Section::new(&self.patch.fx, self.rate as u32, 0, self.tempo as f32)) } else { None };
    }

    /// Plays an edited patch: the notes keep playing as they began; live controls follow at once. The effects
    /// section is rebuilt only when an effects setting changes.
    pub fn edit(&mut self, p: Patch) {
        let same = fx_same(&self.patch.fx, &p.fx);
        self.patch = Arc::new(p);
        if !same {
            self.fx_used = fx_used(&self.patch.fx);
            self.section = if self.fx_used { Some(Section::new(&self.patch.fx, self.rate as u32, 0, self.tempo as f32)) } else { None };
        }
    }

    pub fn set_rate(&mut self, rate: u32) {
        let rate = f64::from(rate.max(1));
        if rate != self.rate {
            self.rate = rate;
            self.notes.clear();
            self.waiting.clear();
            self.setup_rate();
        }
    }

    pub fn set_tempo(&mut self, bpm: f64) {
        if (bpm - self.tempo).abs() > 1e-3 && bpm > 0.0 {
            self.tempo = bpm;
            if self.fx_used {
                self.section = Some(Section::new(&self.patch.fx, self.rate as u32, 0, self.tempo as f32));
            }
        }
    }

    /// Rendering offline uses the top quality.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    #[allow(clippy::too_many_arguments)]
    fn ctx<'a>(patch: &'a Arc<Patch>, svf: &'a SvfTables, rate: f64, big_b: usize, seconds: f64, tempo: f64, offline: bool, kf: f32, ramp_a: f32) -> Ctx<'a> {
        Ctx { patch, rate, big_b, seconds, tempo, offline, kf, ramp_a, svf }
    }

    /// Starts a note, now or when the audio thread has the time; returns its id.
    pub fn note_on(&mut self, n: NoteOn) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        if self.waiting.is_empty() && self.can_start() {
            self.start_note(n, id);
        } else {
            self.waiting.push(Waiting { n, id, released: false });
        }
        id
    }

    /// Whether a note may start now; takes its cost if so.
    fn can_start(&mut self) -> bool {
        if self.offline {
            return true;
        }
        let cost = start_cost(self.patch.st.ints[RICH]);
        let can = self.start_credit >= cost;
        if can {
            self.start_credit -= cost;
        }
        can
    }

    /// Before a render: the time of `n` samples for starting notes, and the notes it covers.
    fn start_waiting(&mut self, n: usize) {
        let lines = n as f64 * START_LINES_PER_SECOND / self.rate;
        self.start_credit = (self.start_credit + lines).min(lines.max(MAX_TOP as f64));
        while !self.waiting.is_empty() && self.can_start() {
            let w = self.waiting.remove(0);
            self.start_note(w.n, w.id);
            if w.released {
                self.note_off(w.id);
            }
        }
    }

    fn start_note(&mut self, n: NoteOn, id: u64) {
        let ctx = Self::ctx(&self.patch, &self.svf, self.rate, self.big_b, self.seconds, self.tempo, self.offline, self.kf, self.ramp_a);
        let knobs = [f64::from(self.patch.st.ints[MOD_X]), f64::from(self.patch.st.ints[MOD_Y])];
        let note = SMITH_SPARE.with(|cell| {
            let mut spare = cell.borrow_mut();
            let note = Note::new(&ctx, n, id, self.previous, knobs, self.salt, &mut spare);
            // A note whose lines fall apart made two tables, the second on the credit of the blocks to come.
            if note.two && !self.offline {
                self.start_credit -= start_cost(self.patch.st.ints[RICH]);
            }
            if self.patch.st.one_voice {
                for other in self.notes.iter_mut().filter(|o| o.key == note.key && !o.released) {
                    other.release(&ctx, &mut self.start_credit, &mut spare);
                }
            }
            note
        });
        self.previous = Some(n.levels.pitch);
        if let Some(sec) = &mut self.section {
            sec.started_send = true;
        }
        self.notes.push(note);
        if self.notes.len() > MAX_NOTES {
            let old = self.notes.remove(0);
            SMITH_SPARE.with(|cell| cell.borrow_mut().keep(old));
        }
    }

    pub fn note_off(&mut self, id: u64) {
        for w in self.waiting.iter_mut().filter(|w| w.id == id) {
            w.released = true;
        }
        if self.notes.is_empty() {
            return;
        }
        let ctx = Self::ctx(&self.patch, &self.svf, self.rate, self.big_b, self.seconds, self.tempo, self.offline, self.kf, self.ramp_a);
        let mut none = f64::INFINITY;
        let credit = if self.offline { &mut none } else { &mut self.start_credit };
        SMITH_SPARE.with(|cell| {
            let mut spare = cell.borrow_mut();
            for n in self.notes.iter_mut().filter(|n| n.id == id) {
                n.release(&ctx, credit, &mut spare);
            }
        });
    }

    pub fn all_off(&mut self) {
        self.waiting.iter_mut().for_each(|w| w.released = true);
        if self.notes.is_empty() {
            return;
        }
        let ctx = Self::ctx(&self.patch, &self.svf, self.rate, self.big_b, self.seconds, self.tempo, self.offline, self.kf, self.ramp_a);
        let mut none = f64::INFINITY;
        let credit = if self.offline { &mut none } else { &mut self.start_credit };
        SMITH_SPARE.with(|cell| {
            let mut spare = cell.borrow_mut();
            for n in self.notes.iter_mut() {
                n.release(&ctx, credit, &mut spare);
            }
        });
    }

    /// Stops everything at once.
    pub fn panic(&mut self) {
        self.notes.clear();
        self.waiting.clear();
    }

    /// Stops everything, tails included.
    pub fn reset(&mut self) {
        self.notes.clear();
        self.waiting.clear();
        self.previous = None;
        self.section = if self.fx_used { Some(Section::new(&self.patch.fx, self.rate as u32, 0, self.tempo as f32)) } else { None };
    }

    pub fn note_pan(&mut self, id: u64, pan: f32) {
        for w in self.waiting.iter_mut().filter(|w| w.id == id) {
            w.n.levels.pan = pan;
        }
        for n in self.notes.iter_mut().filter(|n| n.id == id) {
            n.levels.pan = pan;
        }
    }

    /// A note's mod X (`k` 0) or mod Y (1), -1..1.
    pub fn note_mod(&mut self, id: u64, k: usize, value: f32) {
        for w in self.waiting.iter_mut().filter(|w| w.id == id) {
            if k == 0 {
                w.n.levels.mod_x = value;
            } else {
                w.n.levels.mod_y = value;
            }
        }
        for n in self.notes.iter_mut().filter(|n| n.id == id) {
            if k == 0 {
                n.levels.mod_x = value;
            } else {
                n.levels.mod_y = value;
            }
        }
    }

    /// A note's pitch in cents from key 60.
    pub fn bend(&mut self, id: u64, pitch: f32) {
        for w in self.waiting.iter_mut().filter(|w| w.id == id) {
            w.n.levels.pitch = pitch;
        }
        for n in self.notes.iter_mut().filter(|n| n.id == id) {
            n.levels.pitch = pitch;
        }
    }

    /// Whether note `id` still sounds or waits to.
    pub fn sounds(&self, id: u64) -> bool {
        self.notes.iter().any(|n| n.id == id) || self.waiting.iter().any(|w| w.id == id)
    }

    pub fn voices(&self) -> usize {
        self.notes.len() + self.waiting.len()
    }

    /// Renders into `left` and `right` (overwritten).
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        self.start_waiting(n);
        if self.notes.is_empty() && self.section.is_none() {
            left[..n].fill(0.0);
            right[..n].fill(0.0);
            return;
        }
        let mut at = 0;
        while at < n {
            let m = (n - at).min(HOST_BLOCK);
            self.render_block(&mut left[at..at + m], &mut right[at..at + m]);
            at += m;
        }
    }

    fn render_block(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len();
        left.fill(0.0);
        right.fill(0.0);
        let alive = !self.notes.is_empty();
        if !alive && self.section.is_none() {
            return;
        }
        SMITH_AUDIO_SCRATCH.with(|audio_cell| {
            let mut audio = audio_cell.borrow_mut();
            let (dry, fx, nl, nr) = &mut *audio;
            if alive {
                if nl.len() < n {
                    nl.resize(n, 0.0);
                }
                if nr.len() < n {
                    nr.resize(n, 0.0);
                }
                SMITH_SPARE.with(|spare_cell| {
                    let mut spare = spare_cell.borrow_mut();
                    let ctx = Self::ctx(&self.patch, &self.svf, self.rate, self.big_b, self.seconds, self.tempo, self.offline, self.kf, self.ramp_a);
                    let mut none = f64::INFINITY;
                    let credit = if self.offline { &mut none } else { &mut self.start_credit };
                    for note in self.notes.iter_mut() {
                        let mut done = 0;
                        nl[..n].fill(0.0);
                        nr[..n].fill(0.0);
                        while done < n && !note.finished {
                            if note.block_left == 0 {
                                note.control(&ctx, credit, &mut spare);
                                note.block_left = ctx.big_b;
                                if note.finished {
                                    break;
                                }
                            }
                            if note.running && note.frame_at >= note.frame {
                                note.knot(&ctx, &mut spare);
                            }
                            let mut m = note.block_left.min(n - done);
                            if note.running {
                                m = m.min(note.frame - note.frame_at);
                            }
                            note.mix(&ctx, &mut nl[done..done + m], &mut nr[done..done + m]);
                            note.block_left -= m;
                            done += m;
                        }
                        // The note's pan, unity at the centre.
                        let pan = note.levels.pan;
                        if pan == 0.0 {
                            for j in 0..n {
                                left[j] += nl[j];
                                right[j] += nr[j];
                            }
                        } else {
                            let (gl, gr) = os_dsp::level::pan_split(std::f32::consts::SQRT_2, pan);
                            for j in 0..n {
                                left[j] += nl[j] * gl;
                                right[j] += nr[j] * gr;
                            }
                        }
                    }
                    for i in (0..self.notes.len()).rev() {
                        if self.notes[i].finished {
                            let note = self.notes.remove(i);
                            spare.keep(note);
                        }
                    }
                });
            }
            if let Some(sec) = &mut self.section {
                for ch in 0..2 {
                    dry[ch].clear();
                    fx[ch].clear();
                }
                let keep = if self.patch.st.ints[CHORUS] > 0 { chorus_law(f64::from(self.patch.st.ints[CHORUS + 6].abs()) / 128.0) as f32 } else { 1.0 };
                dry[0].extend(left.iter().map(|v| v * keep));
                dry[1].extend(right.iter().map(|v| v * keep));
                fx[0].extend_from_slice(left);
                fx[1].extend_from_slice(right);
                sec.fx_keep = keep;
                sec.process(dry, fx, n, alive);
                left.copy_from_slice(&dry[0][..n]);
                right.copy_from_slice(&dry[1][..n]);
            }
        });
    }
}

fn fx_same(a: &cs::State, b: &cs::State) -> bool {
    a.s[16..=24] == b.s[16..=24] && a.delays == b.delays && a.reverb == b.reverb && a.eq == b.eq
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(key: i32, velocity: f32) -> NoteOn {
        NoteOn { levels: Levels { vol: 1.0, pan: 0.0, pitch: (key - 60) as f32 * 100.0, mod_x: 0.0, mod_y: 0.0 }, velocity }
    }

    /// A chorus volume below 0 is the same crossfade as above 0, with the wet path flipped.
    #[test]
    fn chorus_volume_below_zero_flips_the_wet_path() {
        let wet = |v: i32| {
            let mut st = State::default();
            st.ints[CHORUS + 6] = v;
            fx_state(&st).s[22]
        };
        assert_eq!(wet(-64), -wet(64));
        assert_eq!(wet(64), 88);
        assert_eq!(wet(0), 0);
    }

    /// A note whose lines fall apart makes two tables at its start, and pays for both.
    #[test]
    fn a_note_with_two_tables_costs_two() {
        let mut st = flat();
        st.ints[RICH] = 12;
        st.ints[DEC] = 3000;
        st.finals[M_DECAY].points[0].level = 1.0;
        let mut s = Smith::new(48000);
        s.set_patch(Patch::new(st));
        s.start_credit = 100_000.0;
        s.note_on(note(60, 0.8));
        assert!(s.notes[0].two);
        assert_eq!(s.start_credit, 100_000.0 - 2.0 * start_cost(12));
    }

    /// At or below 625 Hz a note's lines run on to their top, past Nyquist; above it they stop at `n * 625 / key`. The last
    /// three are the lines Ogun's start reads at RICH 12.
    #[test]
    fn the_lines_stop_at_a_cut_on_the_key() {
        let top = |key: i32| {
            let mut st = flat();
            st.ints[RICH] = 12;
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            s.note_on(note(key, 0.8));
            s.notes[0].top
        };
        assert_eq!(top(62), 3840);
        assert_eq!(top(67), 1631);
        assert_eq!(top(70), 1372);
        assert_eq!(top(74), 1089);
    }

    /// A chord that would not fit in a block at RICH 16 starts over blocks, a note let go while it waits still sounds
    /// and ends, and offline every note starts at once.
    #[test]
    fn a_big_chord_starts_over_blocks() {
        let mut st = State::default();
        st.ints[RICH] = 16;
        st.ints[DEC] = 10000;
        let mut s = Smith::new(48000);
        s.set_patch(Patch::new(st.clone()));
        let ids: Vec<u64> = (0..3).map(|k| s.note_on(note(60 + k, 0.8))).collect();
        assert_eq!((s.notes.len(), s.voices()), (1, 3));
        s.note_off(ids[2]);
        let (mut l, mut r) = (vec![0.0f32; 256], vec![0.0f32; 256]);
        s.render(&mut l, &mut r);
        assert_eq!(s.notes.len(), 1);
        s.render(&mut l, &mut r);
        assert_eq!(s.notes.len(), 2);
        s.render(&mut l, &mut r);
        assert_eq!(s.notes.len(), 2);
        s.render(&mut l, &mut r);
        assert_eq!((s.notes.len(), s.voices()), (3, 3));
        assert_eq!(s.notes.iter().map(|n| n.released).collect::<Vec<_>>(), [false, false, true]);
        assert!(s.notes.iter().map(|n| n.id).eq(ids.iter().copied()));

        let mut s = Smith::new(48000);
        s.set_offline(true);
        s.set_patch(Patch::new(st));
        for k in 0..3 {
            s.note_on(note(60 + k, 0.8));
        }
        assert_eq!(s.notes.len(), 3);
    }

    fn rms(x: &[f32]) -> f64 {
        (x.iter().map(|&v| f64::from(v) * f64::from(v)).sum::<f64>() / x.len() as f64).sqrt()
    }

    fn render(s: &mut Smith, n: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mut at = 0;
        while at < n {
            let m = (n - at).min(256);
            s.render(&mut l[at..at + m], &mut r[at..at + m]);
            at += m;
        }
        (l, r)
    }

    /// A flat patch: no seed, no decay, level 128.
    fn flat() -> State {
        let mut st = State::default();
        st.ints[SEED1] = 0;
        st.ints[MORPH] = 0;
        st.ints[DEC] = 10000;
        st.ints[LEVEL] = 128;
        st.ints[U_ORD] = 1;
        st.ints[RICH] = 8;
        st.arts[A_VOLUME].env.enabled = false;
        st
    }

    #[test]
    fn keyboard_pitch_and_velocity_volume_links_can_be_switched_off() {
        let play = |key_pitch, vel_vol, key, velocity| {
            let mut state = flat();
            (state.key_pitch, state.vel_vol) = (key_pitch, vel_vol);
            let mut synth = Smith::new(44100);
            synth.set_patch(Patch::new(state));
            synth.note_on(note(key, velocity));
            let (left, _) = render(&mut synth, 8000);
            (synth.notes[0].f0, rms(&left[2000..]))
        };
        let (c, normal) = play(1, 1, 60, 100.0 / 128.0);
        assert!((play(1, 1, 72, 100.0 / 128.0).0 / c - 2.0).abs() < 1e-9);
        assert!((play(0, 1, 72, 100.0 / 128.0).0 - c).abs() < 1e-9);
        assert!((play(1, 1, 60, 50.0 / 128.0).1 / normal - 0.5).abs() < 1e-5);
        assert!((play(1, 0, 60, 50.0 / 128.0).1 / normal - 1.0).abs() < 1e-5);
    }

    #[test]
    fn a_flat_note_has_the_measured_level() {
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(flat()));
        s.note_on(note(60, 0.78));
        let (l, r) = render(&mut s, 44100);
        assert_eq!(l, r, "no pan with one voice");
        let v = rms(&l[4410..]);
        assert!((v - RMS).abs() < 0.004, "{v}");
    }

    #[test]
    fn the_master_level_follows_its_law() {
        assert!((c3(1.0) - 1.0).abs() < 1e-12);
        assert!((c3(0.25) * RMS - 0.0334).abs() < 0.001);
        assert!((c3(1.25) * RMS - 0.3116).abs() < 0.002);
        assert!((c3(2.0) * RMS - 0.8454).abs() < 0.002);
    }

    #[test]
    fn times_match_the_table() {
        for (x, t) in [(0.0, 0.05), (0.1, 0.405), (0.2, 0.886), (0.4, 2.424), (0.6, 5.25), (0.8, 10.45), (0.9, 14.51), (0.99, 19.4), (1.0, 20.0)] {
            assert!((time_of(x) - t).abs() < 0.03, "{x}: {} vs {t}", time_of(x));
        }
    }

    #[test]
    fn a_decay_falls_40_db_in_its_time() {
        let mut st = flat();
        st.ints[DEC] = 2000;
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(st));
        s.note_on(note(60, 0.78));
        let (l, _) = render(&mut s, 66150);
        let at = |t: f64| rms(&l[(t * 44100.0) as usize..][..2205]);
        let drop = (at(0.1) / at(0.1 + 0.886)).log10() * 20.0;
        assert!((drop - 40.0).abs() < 1.5, "{drop}");
    }

    #[test]
    fn lines_with_their_own_decay_fall_apart() {
        let mut st = flat();
        st.ints[DEC] = 4000;
        st.ints[RICH] = 6;
        // The decay EQ shortens the high lines' times.
        st.finals[M_DECAY].points[1].level = 0.0;
        st.finals[M_DECAY].keep_sytrus();
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(st));
        s.note_on(note(48, 0.78));
        let (l, _) = render(&mut s, 44100 * 2);
        let amp = |t0: usize, f: f64| -> f64 {
            let n = 8820;
            let (mut c, mut d) = (0.0, 0.0);
            for j in 0..n {
                let a = std::f64::consts::TAU * f * j as f64 / 44100.0;
                c += f64::from(l[t0 + j]) * a.cos();
                d += f64::from(l[t0 + j]) * a.sin();
            }
            2.0 * (c * c + d * d).sqrt() / n as f64
        };
        let f = 261.625;
        let ratio = |t| amp(t, f * 8.0) / amp(t, f);
        assert!(ratio(44100) < ratio(4410) * 0.7, "{} then {}", ratio(4410), ratio(44100));
    }

    /// The size of the partial at `f` in the 0.2 s from sample `t0`.
    fn partial(x: &[f32], t0: usize, f: f64) -> f64 {
        let n = 8820;
        let (mut c, mut d) = (0.0, 0.0);
        for j in 0..n {
            let a = std::f64::consts::TAU * f * j as f64 / 44100.0;
            c += f64::from(x[t0 + j]) * a.cos();
            d += f64::from(x[t0 + j]) * a.sin();
        }
        2.0 * (c * c + d * d).sqrt() / n as f64
    }

    fn set_flat_map(st: &mut State, m: usize, level: f32) {
        st.finals[m].points.iter_mut().for_each(|p| p.level = level);
        st.finals[m].keep_sytrus();
    }

    #[test]
    fn a_comb_on_the_impulse_map_silences_what_it_skips() {
        for (comb, on) in [(1, [true, false, true, false]), (2, [true, true, false, true]), (5, [true, false, false, true])] {
            let mut st = flat();
            st.ints[RICH] = 6;
            st.combs[M_IMPULSE] = comb;
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            s.note_on(note(60, 0.78));
            let (l, _) = render(&mut s, 22050);
            for (i, &v) in on.iter().enumerate() {
                let a = partial(&l, 2205, 523.25 * (i + 1) as f64);
                assert_eq!(a > 1e-3, v, "comb {comb} line {} reads {a}", i + 1);
            }
        }
    }

    #[test]
    fn a_comb_on_a_time_map_leaves_what_it_skips_on_the_plain_time() {
        for m in [M_DECAY, M_RELEASE] {
            let mut st = flat();
            st.ints[RICH] = 6;
            st.ints[DEC] = if m == M_DECAY { 6000 } else { 9000 };
            st.ints[REL] = 6000;
            set_flat_map(&mut st, m, 0.125);
            // "-2": the odd lines take the map.
            st.combs[m] = 1;
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            let id = s.note_on(note(60, 0.78));
            if m == M_RELEASE {
                s.note_off(id);
            }
            let (l, _) = render(&mut s, 44100);
            let (one, two) = (partial(&l, 30870, 523.25), partial(&l, 30870, 1046.5));
            assert!(two > one * 20.0, "map {m}: line 1 {one}, line 2 {two}");
        }
    }

    #[test]
    fn a_shaped_impulse_map_counts_half_as_many_lines_again() {
        let level = |r: i32, shape: bool, comb: i32| -> f64 {
            let mut st = flat();
            st.ints[RICH] = r;
            st.combs[M_IMPULSE] = comb;
            if shape {
                st.finals[M_IMPULSE].points[1].level = 0.5005;
                st.finals[M_IMPULSE].keep_sytrus();
            }
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            s.note_on(note(60, 0.78));
            rms(&render(&mut s, 4410).0)
        };
        for r in [8, 10, 12] {
            let plain = level(r, false, 0);
            for got in [level(r, true, 0), level(r, false, 1)] {
                let db = 20.0 * (got / plain).log10();
                assert!((db + 1.76).abs() < 0.3, "r{r}: {db}");
            }
        }
        // At RICH 16 line 1.5 n is past the last line a map has.
        let db = 20.0 * (level(16, true, 0) / level(16, false, 0)).log10();
        assert!(db.abs() < 0.3, "r16: {db}");
    }

    #[test]
    fn lines_past_n_are_images() {
        assert_eq!(mirror_line(9, 400), 400);
        assert_eq!(mirror_line(10, 511), 511);
        assert_eq!(mirror_line(10, 512), 0);
        assert_eq!(mirror_line(10, 513), 511);
        assert_eq!(mirror_line(16, 61440), 4096);
    }

    /// A plain note against the same note under `edit`: how far the level has come at a few samples.
    fn levels_against_held(edit: impl Fn(&mut State), off: Option<usize>, at: &[usize]) -> Vec<f64> {
        let play = |st: State, off: Option<usize>| {
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            let id = s.note_on(note(60, 0.78));
            let first = off.unwrap_or(0);
            let (mut l, _) = render(&mut s, first);
            if off.is_some() {
                s.note_off(id);
            }
            l.extend(render(&mut s, 22050 - first).0);
            l
        };
        let mut st = flat();
        st.ints[RICH] = 6;
        let plain = play(st.clone(), None);
        edit(&mut st);
        let moved = play(st, off);
        at.iter()
            .map(|&i| {
                let (mut c, mut d) = (0.0, 0.0);
                for j in i - 10..i + 10 {
                    c += f64::from(moved[j]) * f64::from(plain[j]);
                    d += f64::from(plain[j]) * f64::from(plain[j]);
                }
                c / d
            })
            .collect()
    }

    /// A note's level goes in a straight line from one frame's end to the next, not smoothly down.
    #[test]
    fn a_note_falls_in_straight_lines_between_frames() {
        let v = levels_against_held(|st| st.ints[DEC] = 0, None, &[551, 1102, 1653, 2205, 3307]);
        // 40 dB in the 50 ms of a frame.
        for (got, want) in v.iter().zip([0.7525, 0.505, 0.2575, 0.01, 0.00505]) {
            assert!((got - want).abs() < 0.003, "{v:?}");
        }
    }

    /// At a note's end a frame starts: the release's rates sound only after it.
    #[test]
    fn a_note_holds_for_a_frame_after_its_end() {
        let v = levels_against_held(|st| st.ints[REL] = 0, Some(3000), &[3100, 5100, 5205 + 1102, 5205 + 2205]);
        assert!((v[0] - 1.0).abs() < 1e-3 && (v[1] - 1.0).abs() < 1e-3, "{v:?}");
        assert!((v[2] - 0.505).abs() < 0.003 && (v[3] - 0.01).abs() < 0.003, "{v:?}");
    }

    /// With a decay running, a note's end fades from where the level is to the table already made.
    #[test]
    fn a_note_ending_mid_frame_fades_from_where_it_is() {
        // A frame is 40 dB here. At 3000, 795 / 2205 into the second frame, the level is .01 * (1 - .361) + .0001 * .361.
        let v = levels_against_held(
            |st| {
                st.ints[DEC] = 0;
                st.ints[REL] = 10000;
            },
            Some(3000),
            &[2990, 3010, 4102, 5195],
        );
        let (start, end) = (0.01 * (1.0 - 795.0 / 2205.0) + 0.0001 * 795.0 / 2205.0, 1e-6);
        for (got, want) in v.iter().zip([0.01 + (0.0001 - 0.01) * 785.0 / 2205.0, start + (end - start) * 10.0 / 2205.0, start + (end - start) * 0.5, end]) {
            assert!((got - want).abs() < 1e-4, "{v:?} {want}");
        }
    }

    /// A chord let go with no time left to finish its tables takes up the release at the frame's end.
    #[test]
    fn a_note_with_no_time_for_its_table_ends_at_the_frame_end() {
        let mut st = flat();
        st.ints[DEC] = 4000;
        st.ints[RICH] = 12;
        st.finals[M_DECAY].points[1].level = 0.0;
        st.finals[M_DECAY].keep_sytrus();
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(st));
        let id = s.note_on(note(60, 0.78));
        render(&mut s, 256);
        assert!(s.notes[0].building);
        s.start_credit = 0.0;
        s.note_off(id);
        assert!(s.notes[0].release_due);
        s.start_credit = f64::INFINITY;
        render(&mut s, 2205);
        assert!(!s.notes[0].release_due);
    }

    /// Declick is a one-pole filter opening from shut to open, over 96 samples at 44.1 kHz.
    #[test]
    fn declick_opens_a_filter_over_the_first_block() {
        let play = |on: bool| {
            let mut st = flat();
            st.ints[RICH] = 6;
            st.declick = on;
            let mut s = Smith::new(44100);
            s.set_patch(Patch::new(st));
            s.note_on(note(62, 0.78));
            render(&mut s, 400).0
        };
        let (with, without) = (play(true), play(false));
        let mut y = 0.0f32;
        for i in 0..96 {
            y += i as f32 / 96.0 * (without[i] - y);
            assert!((with[i] - y).abs() < 1e-5, "{i}: {} {y}", with[i]);
        }
        assert_eq!(with[96..], without[96..]);
    }

    #[test]
    fn notes_end_after_their_release() {
        let mut st = flat();
        st.ints[DEC] = 4000;
        st.ints[REL] = 0;
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(st));
        let id = s.note_on(note(60, 0.78));
        render(&mut s, 4410);
        s.note_off(id);
        render(&mut s, 44100);
        assert_eq!(s.voices(), 0);
    }

    #[test]
    fn two_unison_voices_pan_apart() {
        let mut st = flat();
        st.ints[U_ORD] = 2;
        st.ints[U_PITCH] = 0;
        st.ints[U_PHS] = 0;
        let mut s = Smith::new(44100);
        s.set_patch(Patch::new(st));
        s.note_on(note(60, 0.78));
        let (l, r) = render(&mut s, 44100);
        assert!((rms(&l[4410..]) - RMS).abs() < 0.004 && (rms(&r[4410..]) - RMS).abs() < 0.004);
    }

    #[test]
    fn the_unison_spread_follows_phs_and_rich() {
        assert_eq!(phase_law(0.0, 9), 0.0);
        assert!((phase_law(1.0, 9) - 1.0).abs() < 1e-12);
        // Read from Ogun: PHS 64 at r 9 and r 11.
        assert!((phase_law(0.5, 9) - 0.42582).abs() < 1e-4);
        assert!((phase_law(0.5, 11) - 0.35224).abs() < 1e-4);
    }

    #[test]
    fn the_first_line_reads_the_left_end_of_the_linear_scale() {
        assert_eq!(linear_x(1.0), 0.0);
        assert!((linear_x(4.0) - 3.0 / 32767.0).abs() < 1e-9);
    }

    #[test]
    fn a_seed_keeps_its_first_lines() {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        pattern(seed_word(7), 100, &mut a);
        pattern(seed_word(7), 2000, &mut b);
        assert_eq!(a[1..=100], b[1..=100]);
    }

    /// The first line phases and a few seed words, as read from Ogun.
    #[test]
    fn the_stream_gives_the_read_values() {
        let mut s = Stream::new(3);
        for want in [0.66883002, 0.13011109, 0.87958005, 0.73525399] {
            assert!((s.next_value() - want).abs() < 1e-7);
        }
        assert_eq!(seed_word(1), 0x74c3_fff3);
        assert_eq!(seed_word(8), 0x3446_9ff6);
        assert_eq!(seed_word(8506), 457_089_444);
        assert_eq!(seed_word(816), 1_178_541_116);
    }

    #[test]
    fn fullness_bends_the_values_and_keeps_their_ends() {
        for full in [-1000.0, -400.0, 400.0, 1000.0] {
            let c = FullCurve::new(full);
            assert!(c.at(0.0).abs() < 1e-7 && (c.at(1.0) - 1.0).abs() < 1e-7, "{full}");
            assert_eq!(c.at(0.5) < 0.5, full < 0.0, "{full}");
        }
        assert_eq!(FullCurve::new(0.0).at(0.3), 0.3);
    }

    #[test]
    fn exact_exp_is_close() {
        for x in [-300.0, -20.0, -1.5, -0.25, 0.0, 0.25, 1.0, 11.5] {
            assert!((exact_exp(x) / f64::exp(x) - 1.0).abs() < 1e-9, "{x}");
        }
    }

    /// Start samples as read from Ogun at RICH 9: a flat spectrum, and two seeds at PRE 30.
    #[test]
    fn a_note_starts_where_ogun_starts_it() {
        let mut spare = Spare::default();
        assert_eq!(start_place(9, 255, |_| 1.0, &mut spare), 938 as f64 / 1024.0);
        for (seed, want) in [(7, 37), (1000, 486), (8506, 993)] {
            let mut g = Vec::new();
            pattern(seed_word(seed), 255, &mut g);
            let e = PRE_FLOOR * 0.03;
            let level = |k: usize| exact_exp(-LN100 * 0.03 * (1.0 / (e + (1.0 - e) * f64::from(g[k])) - 1.0));
            assert_eq!(start_place(9, 255, level, &mut spare), want as f64 / 1024.0, "seed {seed}");
        }
    }

    /// Below line `n`, every default-patch note plays, stops and leaves nothing behind.
    #[test]
    fn the_default_patch_plays() {
        let mut s = Smith::new(44100);
        let id = s.note_on(note(60, 0.78));
        let (l, _) = render(&mut s, 22050);
        assert!(l.iter().all(|v| v.is_finite()));
        assert!(rms(&l) > 0.01);
        s.note_off(id);
        render(&mut s, 44100 * 3);
        assert_eq!(s.voices(), 0);
    }

    #[test]
    fn sinc32_reconstructs_bandlimited_table_below_minus_120_db() {
        // Test exact periodic reconstruction at compact len = 32768 vs direct f64 reference
        // for RICH 14 drooping harmonics (64-tap), un-drooped up to 0.35 * len (32-tap), and <= 0.20 * len (16-tap).
        let len = table_len(15360, 8191, 2);
        assert_eq!(len, 32768);
        let (h_re, h_im) = phasors_soa();
        let dr = droops();

        // 1) RICH 14 drooping spectrum with 64-tap cubic table
        let mut spec = vec![[0.0f32; 2]; 15361];
        let test_ks = [1usize, 7, 64, 513, 2048, 6000, 8191, 10000, 12000, 14000, 15000];
        let mut amps = Vec::new();
        for &k in &test_ks {
            let g = f64::from(dr[k << 2]);
            let v = (0.5 * g / (test_ks.len() as f64).sqrt()) as f32;
            spec[k] = [v * h_re[k], v * h_im[k]];
            amps.push((k, 2.0 * f64::from(v), f64::from(h_re[k]), f64::from(h_im[k])));
        }
        let mut ifft = Ifft::new(plan_for(len));
        ifft.load(&spec);
        ifft.finish();
        let mut wt = WaveTable::Empty;
        let mut spare = Spare::default();
        wt.load_from_ifft(&ifft, false, &mut spare);
        let check_snr = |wt: &WaveTable, amps: &[(usize, f64, f64, f64)], eval: &dyn Fn(&WaveTable, usize, f32) -> f32| -> f64 {
            let mut err_sq = 0.0f64;
            let mut sig_sq = 0.0f64;
            let n_pts = 512;
            for p in 0..n_pts {
                let phase = (p as f64 + 0.3719) / n_pts as f64;
                let pos = phase * len as f64;
                let i = pos.floor() as usize % len;
                let f = (pos - i as f64) as f32;
                let got = f64::from(eval(wt, i, f)) * f64::from(wt.scale());
                let mut want = 0.0f64;
                for &(k, a, cr, ci) in amps {
                    let th = std::f64::consts::TAU * k as f64 * phase;
                    want += a * (cr * th.cos() - ci * th.sin());
                }
                let d = got - want;
                err_sq += d * d;
                sig_sq += want * want;
            }
            10.0 * (err_sq / sig_sq).log10()
        };
        let snr64 = check_snr(&wt, &amps, &|w, i, f| sinc_cubic_scalar_wt(w, i, f, sinc64_table()));
        assert!(snr64 < -120.0, "SINC64 RICH14 SNR = {snr64:.2} dB (expected < -120 dB)");

        // 2) Un-drooped harmonics up to 0.35 * len with 32-tap cubic table
        spec.fill([0.0; 2]);
        amps.clear();
        for &k in &[1usize, 13, 257, 2048, 8191, 11468] {
            let v = (0.5 / 6.0f64.sqrt()) as f32;
            spec[k] = [v * h_re[k], v * h_im[k]];
            amps.push((k, 2.0 * f64::from(v), f64::from(h_re[k]), f64::from(h_im[k])));
        }
        ifft.load(&spec);
        ifft.finish();
        wt.load_from_ifft(&ifft, false, &mut spare);
        let snr32 = check_snr(&wt, &amps, &|w, i, f| sinc_cubic_scalar_wt(w, i, f, sinc32_table()));
        assert!(snr32 < -120.0, "SINC32 (f<=0.35) SNR = {snr32:.2} dB (expected < -120 dB)");

        // 3) Un-drooped harmonics up to 0.20 * len with 16-tap cubic table
        spec.fill([0.0; 2]);
        amps.clear();
        for &k in &[1usize, 17, 513, 3000, 6553] {
            let v = (0.5 / 5.0f64.sqrt()) as f32;
            spec[k] = [v * h_re[k], v * h_im[k]];
            amps.push((k, 2.0 * f64::from(v), f64::from(h_re[k]), f64::from(h_im[k])));
        }
        ifft.load(&spec);
        ifft.finish();
        wt.load_from_ifft(&ifft, false, &mut spare);
        let snr16 = check_snr(&wt, &amps, &|w, i, f| sinc_cubic_scalar_wt(w, i, f, sinc16_table()));
        assert!(snr16 < -120.0, "SINC16 (f<=0.20) SNR = {snr16:.2} dB (expected < -120 dB)");

        // 4) Compact i16 table roundtrip + AVX2 fade equivalence
        let mut wt_i16 = WaveTable::Empty;
        wt_i16.load_from_ifft(&ifft, true, &mut spare);
        let mut uni_simd = [UniVoice { pos: 12.345, inc: 3.719, target: 3.719, dinc: 0.001, gl: 0.8, gr: 0.6, shape: 0.0 }];
        let uni_ref = uni_simd;
        let (mut l_s, mut r_s) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        let (mut l_r, mut r_r) = (vec![0.0f32; 64], vec![0.0f32; 64]);
        mix_voices(&wt, &wt_i16, len, &mut uni_simd, &mut l_s, &mut r_s, true, false, 0.9, -0.01, 0.1, 0.01, sinc16_table());
        let (sa, sb) = (wt.scale(), wt_i16.scale());
        let (mut pos, mut inc) = (uni_ref[0].pos, uni_ref[0].inc);
        for j in 0..64 {
            if pos >= len as f64 { pos -= len as f64; }
            let i = (pos as usize).min(len - 1);
            let f = (pos - i as f64) as f32;
            let a = sinc_cubic_scalar_wt(&wt, i, f, sinc16_table()) * sa;
            let b = sinc_cubic_scalar_wt(&wt_i16, i, f, sinc16_table()) * sb;
            let v = a * (0.9 - 0.01 * j as f32) + b * (0.1 + 0.01 * j as f32);
            l_r[j] += v * 0.8;
            r_r[j] += v * 0.6;
            pos += inc;
            if pos >= len as f64 { pos -= len as f64; }
            inc += uni_ref[0].dinc;
        }
        let max_err = l_s.iter().zip(&l_r).chain(r_s.iter().zip(&r_r)).map(|(x, y)| (x - y).abs()).fold(0.0f32, f32::max);
        assert!(max_err < 1e-6, "SIMD fade vs scalar mismatch: {max_err}");
    }
}
