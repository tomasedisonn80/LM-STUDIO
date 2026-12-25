// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's convolution reverb (Lemon Convolver), after the public manual of Fruity Convolver: the input
//! convolved with an impulse from an audio file, with one made here, or with the drawn curve itself as a linear-phase
//! equalizer.
//!
//! A change to the impulse (its file, stretch, curve) is worked out on a thread of its own and fades in when it is
//! ready. How FL Studio stores the settings is not public, so the saved state and the scales are Lemon Studio's own.

use super::convolve::{Convolver as Engine, Fading, Kernel};
use super::eq::fft::Fft;
use super::impulse_edit::Edits;
use super::planar::{at, Glide, Planar};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

pub const PARAMS: usize = 10;
pub const DRY: usize = 0;
pub const IN_SEPARATION: usize = 1;
pub const WET: usize = 2;
pub const NORMALIZE: usize = 3;
pub const WET_SEPARATION: usize = 4;
pub const DELAY: usize = 5;
pub const SELF_CONVOLVE: usize = 6;
pub const STRETCH: usize = 7;
pub const EQ: usize = 8;
pub const REVERSE: usize = 9;

pub const FULL: i32 = 1000;
pub const RANGES: [(i32, i32); PARAMS] =
    [(0, FULL), (-FULL, FULL), (0, FULL), (0, 1), (-FULL, FULL), (0, FULL), (0, 1), (-FULL, FULL), (0, FULL), (0, 1)];
pub const DEFAULTS: [i32; PARAMS] = [FULL, 0, 300, 1, 0, 0, 0, 0, FULL, 0];

pub const VERSION: i32 = 1;
/// The curve's points, evenly spread over 20 Hz to 20 kHz on a logarithmic scale, 0 to 1000 with 500 for no change.
pub const POINTS: usize = 64;
const HEAD: usize = 4 * (1 + PARAMS);
const PATH: usize = HEAD + 2 * POINTS;

/// The impulses made here, by the names the saved state has in place of a file's path.
pub const ROOM: &str = ":room";
pub const HALL: &str = ":hall";
pub const PLATE: &str = ":plate";
/// The curve alone, as a linear-phase equalizer.
pub const EQUALIZER: &str = ":eq";

/// The longest impulse, in seconds.
pub const LONGEST: f64 = 20.0;
/// The curve's filter.
const TAPS: usize = 4096;

/// A new instance's saved state.
pub fn default_state() -> Vec<u8> {
    let mut b: Vec<u8> = std::iter::once(&VERSION).chain(&DEFAULTS).flat_map(|v| v.to_le_bytes()).collect();
    b.extend([500i16; POINTS].iter().flat_map(|v| v.to_le_bytes()));
    b.extend(HALL.as_bytes());
    b
}

pub fn curve_of(raw: &[u8]) -> [i16; POINTS] {
    let b = raw.get(HEAD..PATH).unwrap_or(&[]);
    std::array::from_fn(|k| b.get(2 * k..2 * k + 2).map_or(500, |x| i16::from_le_bytes([x[0], x[1]]).clamp(0, 1000)))
}

/// `raw` with another curve.
pub fn with_curve(raw: &[u8], curve: &[i16; POINTS]) -> Vec<u8> {
    let mut out = if raw.len() < PATH { default_state() } else { raw.to_vec() };
    out[HEAD..PATH].copy_from_slice(&curve.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>());
    out
}

/// The impulse's file, or one of the names above.
pub fn impulse_of(raw: &[u8]) -> String {
    raw.get(PATH..).map_or(HALL.into(), |b| String::from_utf8_lossy(b.split(|&c| c == 0).next().unwrap_or(b)).into_owned())
}

/// What the impulse editor does to it: after its name and a zero byte.
pub fn edits_of(raw: &[u8]) -> Edits {
    let name = raw.get(PATH..).unwrap_or(&[]);
    name.iter().position(|&c| c == 0).map_or_else(Edits::default, |end| Edits::read(&name[end + 1..]))
}

/// `raw` with other edits.
pub fn with_edits(raw: &[u8], edits: &Edits) -> Vec<u8> {
    let mut out = with_impulse(raw, &impulse_of(raw));
    if *edits != Edits::default() {
        out.push(0);
        out.extend(edits.to_bytes());
    }
    out
}

/// `raw` with another impulse, as it is.
pub fn with_impulse(raw: &[u8], name: &str) -> Vec<u8> {
    let mut out = if raw.len() < PATH { default_state() } else { raw.to_vec() };
    out.truncate(PATH);
    out.extend(name.as_bytes());
    out
}

/// A curve point as a gain: 12 dB at the top, silence at the bottom.
pub fn curve_gain(v: f32) -> f32 {
    let x = v / 500.0;
    if x >= 1.0 { 10f32.powf((x - 1.0) * 0.6) } else { x * x }
}

/// The length and pitch of the impulse: a quarter to four times.
pub fn stretch(v: i32) -> f64 {
    2f64.powf(f64::from(v) / 500.0)
}

/// Everything the kernel is made from.
#[derive(Clone, PartialEq)]
struct Recipe {
    rate: u32,
    impulse: String,
    stretch: i32,
    self_convolve: bool,
    normalize: bool,
    reverse: bool,
    eq: i32,
    curve: [i16; POINTS],
    edits: Edits,
}

/// A kernel ready to play.
struct Made {
    engine: Engine,
    /// Silence left out at its start, in frames.
    skipped: usize,
    /// Frames the wet sound is late by its nature.
    latency: usize,
}

pub type Pair = [Vec<f32>; 2];

impl Recipe {
    fn made(&self) -> Made {
        let equalizer = self.impulse == EQUALIZER;
        let mut x = if equalizer {
            let h = self.filter(true);
            [h.clone(), h]
        } else {
            self.shaped()
        };
        let top = x.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
        let heard = |v: &f32| v.abs() > 1e-5 * top;
        let mut skipped = 0;
        if !equalizer {
            let first = |x: &[f32]| x.iter().position(heard).unwrap_or(x.len());
            // Up to two seconds: what the delay line holds.
            skipped = first(&x[0]).min(first(&x[1])).min(2 * self.rate as usize);
            let last = |x: &[f32]| x.iter().rposition(heard).map_or(0, |i| i + 1);
            let end = last(&x[0]).max(last(&x[1])).max(skipped);
            for c in &mut x {
                c.truncate(end);
                c.drain(..skipped);
            }
        }
        Made { engine: Engine::new(Arc::new(Kernel::new(&x[0], &x[1]))), skipped, latency: if equalizer { TAPS / 2 } else { 0 } }
    }

    fn shaped(&self) -> Pair {
        let (x, total) = self.impulse();
        let mut x = self.edits.applied(x, total, self.rate);
        if self.reverse {
            x.iter_mut().for_each(|c| c.reverse());
        }
        if self.self_convolve {
            x = x.map(|c| convolved(&c, &c));
        }
        if self.eq > 0 && self.curve.iter().any(|&v| v != 500) {
            let h = self.filter(false);
            x = x.map(|c| convolved(&c, &h));
        }
        if self.normalize {
            // As loud as the input for noise.
            let power = x.iter().map(|c| c.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>()).fold(0.0, f64::max);
            if power > 0.0 {
                let k = power.sqrt().recip() as f32;
                x.iter_mut().flatten().for_each(|v| *v *= k);
            }
        }
        x
    }

    /// The impulse at the rate it plays at, stretched, and how many frames it would have without a limit.
    fn impulse(&self) -> (Pair, usize) {
        let ratio = stretch(self.stretch);
        let decay = |seconds: f64, before: f64, bright: f32| {
            let x = decaying(f64::from(self.rate), seconds * ratio, before * ratio, bright / ratio as f32);
            let n = x[0].len();
            (x, n)
        };
        match self.impulse.as_str() {
            ROOM => decay(0.45, 0.004, 7000.0),
            HALL => decay(2.4, 0.022, 5500.0),
            PLATE => decay(1.5, 0.0, 12000.0),
            path => {
                let longest = (LONGEST * 192_000.0) as usize;
                let Ok(s) = crate::sample::load_bounded(Path::new(path), longest) else { return Default::default() };
                let (l, r): (Vec<f32>, Vec<f32>) = (0..s.frames()).map(|i| s.frame(i)).unzip();
                let by = f64::from(self.rate) / f64::from(s.rate.max(1)) * ratio;
                let most = (LONGEST * f64::from(self.rate)) as usize;
                // More frames a second add up to more, so each counts for less.
                let share = s.rate.max(1) as f32 / self.rate as f32;
                let part = |x: &[f32]| resampled(x, by, most).into_iter().map(|v| v * share).collect::<Vec<f32>>();
                ([part(&l), part(&r)], (l.len() as f64 * by).ceil() as usize)
            }
        }
    }

    /// The curve as a filter: symmetric about the middle of its taps, or with all of it as early as can be (minimum
    /// phase), so that an impulse keeps its onset.
    fn filter(&self, linear: bool) -> Vec<f32> {
        let n = 2 * TAPS;
        let fft = Fft::new(n);
        let amount = self.eq.clamp(0, FULL) as f32 / FULL as f32;
        let size = |i: usize| -> f64 {
            let hz = i.min(n - i) as f32 * self.rate as f32 / n as f32;
            let p = ((hz.max(1.0) / 20.0).ln() / 1000f32.ln()).clamp(0.0, 1.0) * (POINTS - 1) as f32;
            let k = (p as usize).min(POINTS - 2);
            let (a, b) = (f32::from(self.curve[k]), f32::from(self.curve[k + 1]));
            f64::from(1.0 + (curve_gain(a + (b - a) * (p - k as f32)) - 1.0) * amount)
        };
        let mut im = vec![0.0; n];
        if linear {
            let mut re: Vec<f64> = (0..n).map(size).collect();
            fft.run(&mut re, &mut im, true);
            return (0..TAPS).map(|i| {
                // A Hann window about the middle.
                let from = i as f64 - (TAPS / 2) as f64;
                let w = 0.5 + 0.5 * (std::f64::consts::PI * from / (TAPS / 2) as f64).cos();
                (re[(i + n - TAPS / 2) % n] * w / n as f64) as f32
            }).collect();
        }
        // The folded cepstrum.
        let mut re: Vec<f64> = (0..n).map(|i| size(i).max(1e-4).ln()).collect();
        fft.run(&mut re, &mut im, true);
        for (i, (a, b)) in re.iter_mut().zip(&mut im).enumerate() {
            let k = if i == 0 || i == n / 2 { 1.0 } else if i < n / 2 { 2.0 } else { 0.0 };
            *a *= k / n as f64;
            *b = 0.0;
        }
        fft.run(&mut re, &mut im, false);
        for (a, b) in re.iter_mut().zip(&mut im) {
            let (g, p) = (a.exp(), *b);
            (*a, *b) = (g * p.cos(), g * p.sin());
        }
        fft.run(&mut re, &mut im, true);
        // Its end fades out.
        (0..TAPS).map(|i| (re[i] / n as f64 * (4.0 * (TAPS - i) as f64 / TAPS as f64).min(1.0)) as f32).collect()
    }
}

/// An impulse as the editor pictures it, neither stretched nor edited, and its rate.
pub fn picture(impulse: &str) -> Option<(Pair, u32)> {
    let rate = match impulse {
        "" | EQUALIZER => return None,
        ROOM | HALL | PLATE => 48000,
        path => crate::sample::load_bounded(Path::new(path), (LONGEST * 192_000.0) as usize).ok()?.rate.max(1),
    };
    let r = Recipe {
        rate,
        impulse: impulse.into(),
        stretch: 0,
        self_convolve: false,
        normalize: false,
        reverse: false,
        eq: 0,
        curve: [500; POINTS],
        edits: Edits::default(),
    };
    Some((r.impulse().0, rate)).filter(|(x, _)| !x[0].is_empty())
}

/// Noise that dies away (60 dB in `seconds`), the higher the faster.
fn decaying(rate: f64, seconds: f64, before: f64, bright: f32) -> Pair {
    let n = (seconds * 1.2 * rate) as usize;
    let quiet = (before * rate) as usize;
    let mut out = [0x1234_5678u32, 0x9abc_def1].map(|mut seed| {
        let mut low = [0.0f32; 2];
        let mut x = vec![0.0; quiet];
        x.extend((0..n).map(|i| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let noise = seed as i32 as f32 / 2f32.powi(31);
            let t = i as f64 / (seconds * rate);
            // The top closes over the first half of the time.
            let hz = (bright * 0.15f32.powf((2.0 * t).min(1.0) as f32)).min(0.45 * rate as f32);
            let k = 1.0 - (-std::f32::consts::TAU * hz / rate as f32).exp();
            low[0] += (noise - low[0]) * k;
            low[1] += (low[0] - low[1]) * k;
            // It swells over a few milliseconds.
            low[1] * 10f64.powf(-3.0 * t) as f32 * (i as f32 / (0.004 * rate as f32)).min(1.0)
        }));
        x
    });
    // Nothing under the room's lowest tones.
    for c in &mut out {
        let k = (1.0 - (-std::f64::consts::TAU * 60.0 / rate).exp()) as f32;
        let mut low = 0.0;
        for v in c {
            low += (*v - low) * k;
            *v -= low;
        }
    }
    out
}

/// `x` at `by` times its rate, through a windowed sinc.
fn resampled(x: &[f32], by: f64, most: usize) -> Vec<f32> {
    if x.is_empty() || (by - 1.0).abs() < 1e-9 {
        return x[..x.len().min(most)].to_vec();
    }
    const SIDE: f64 = 24.0;
    let cut = by.min(1.0);
    let reach = SIDE / cut;
    let n = ((x.len() as f64 * by).ceil() as usize).min(most);
    (0..n).map(|i| {
        let at = i as f64 / by;
        let (a, b) = ((at - reach).ceil().max(0.0) as usize, ((at + reach).floor() as usize).min(x.len() - 1));
        let sum: f64 = (a..=b).map(|k| {
            let d = k as f64 - at;
            let t = std::f64::consts::PI * d * cut;
            let sinc = if t.abs() < 1e-9 { 1.0 } else { t.sin() / t };
            f64::from(x[k]) * sinc * (0.5 + 0.5 * (std::f64::consts::PI * d / reach).cos())
        }).sum();
        (sum * cut) as f32
    }).collect()
}

/// `a` convolved with `b`, whole.
fn convolved(a: &[f32], b: &[f32]) -> Vec<f32> {
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    let len = a.len() + b.len() - 1;
    let n = len.next_power_of_two();
    let fft = Fft::new(n);
    // Both in one transform: (a + ib) squared is a*a - b*b + 2i a*b.
    let part = |x: &[f32]| -> Vec<f64> { x.iter().map(|&v| f64::from(v)).chain(std::iter::repeat(0.0)).take(n).collect() };
    let (mut re, mut im) = (part(a), part(b));
    fft.run(&mut re, &mut im, false);
    for (r, i) in re.iter_mut().zip(&mut im) {
        (*r, *i) = (*r * *r - *i * *i, 2.0 * *r * *i);
    }
    fft.run(&mut re, &mut im, true);
    im[..len].iter().map(|v| (v * 0.5 / n as f64) as f32).collect()
}

enum Job {
    Make(Box<Recipe>),
    /// An engine no longer played, to be freed off the audio thread.
    Free(#[allow(dead_code)] Engine),
}

/// The thread that makes kernels. It ends when this is dropped.
struct Worker {
    jobs: Sender<Job>,
    made: Receiver<Made>,
}

impl Worker {
    fn start() -> Worker {
        let (jobs, todo) = channel::<Job>();
        let (done, made) = channel();
        std::thread::spawn(move || {
            while let Ok(first) = todo.recv() {
                // Only the newest of the recipes waiting is worth making.
                let recipe = std::iter::once(first).chain(todo.try_iter()).filter_map(|j| match j {
                    Job::Make(r) => Some(r),
                    Job::Free(_) => None,
                }).last();
                if let Some(r) = recipe {
                    if done.send(r.made()).is_err() {
                        return;
                    }
                }
            }
        });
        Worker { jobs, made }
    }
}

/// Seconds of the line that delays the wet sound: the setting's one and the silence cut from an impulse.
const LINE: usize = 3;

pub struct Convolver {
    rate: u32,
    v: [i32; PARAMS],
    impulse: String,
    curve: [i16; POINTS],
    edits: Edits,
    /// The recipe last asked for.
    asked: Option<Recipe>,
    worker: Option<Worker>,
    fading: Fading,
    skipped: usize,
    latency: usize,
    /// The wet sound's delay line, and where it is written.
    line: Pair,
    head: usize,
    /// The delays read: the present one and the one faded from, and how far the fade is.
    delay: [usize; 2],
    turned: f32,
    /// The dry sound, as late as the wet one is by its nature.
    dry_line: Pair,
    dry_at: usize,
    wet: Pair,
    levels: [Glide; 4],
}

impl Convolver {
    /// It is silent but for its dry sound until [`Planar::set_state`] gives it an impulse.
    pub fn new(rate: u32, v: &[i32]) -> Convolver {
        let g = Glide::new(rate, 0.0);
        let mut c = Convolver {
            rate,
            v: std::array::from_fn(|k| v[k]),
            impulse: String::new(),
            curve: [500; POINTS],
            edits: Edits::default(),
            asked: None,
            worker: None,
            fading: Fading::new(rate),
            skipped: 0,
            latency: 0,
            line: Default::default(),
            head: 0,
            delay: [0; 2],
            turned: 1.0,
            dry_line: [vec![0.0; TAPS / 2], vec![0.0; TAPS / 2]],
            dry_at: 0,
            wet: Default::default(),
            levels: [g; 4],
        };
        c.set_sample_rate(rate);
        c
    }

    fn recipe(&self) -> Recipe {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        Recipe {
            rate: self.rate,
            impulse: self.impulse.clone(),
            stretch: v[STRETCH],
            self_convolve: v[SELF_CONVOLVE] != 0,
            normalize: v[NORMALIZE] != 0,
            reverse: v[REVERSE] != 0,
            eq: v[EQ],
            curve: self.curve,
            edits: self.edits.clone(),
        }
    }

    /// Asks for a kernel when what it is made from changed. The first one of a rate is made here and now, so that a
    /// render starts with it.
    fn ask(&mut self) {
        let r = self.recipe();
        if self.asked.as_ref() == Some(&r) {
            return;
        }
        if self.asked.is_none() {
            let made = r.made();
            self.play(made);
            self.fading.end();
            self.levels.iter_mut().for_each(Glide::end);
            (self.delay[1], self.turned) = (self.delay[0], 1.0);
        } else {
            let w = self.worker.get_or_insert_with(Worker::start);
            let _ = w.jobs.send(Job::Make(Box::new(r.clone())));
        }
        self.asked = Some(r);
    }

    fn play(&mut self, made: Made) {
        (self.skipped, self.latency) = (made.skipped, made.latency);
        if let Some(old) = self.fading.put(made.engine) {
            self.free(old);
        }
        self.derive();
    }

    fn free(&self, old: Engine) {
        if let Some(w) = &self.worker {
            let _ = w.jobs.send(Job::Free(old));
        }
    }

    fn derive(&mut self) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, RANGES[k]));
        let share = |k: usize| v[k] as f32 / FULL as f32;
        for (g, to) in self.levels.iter_mut().zip([share(DRY), share(WET), share(IN_SEPARATION), share(WET_SEPARATION)]) {
            g.set(to);
        }
        let delay = (v[DELAY] as usize * self.rate as usize / FULL as usize + self.skipped).min(LINE * self.rate as usize - 1);
        if delay != self.delay[0] {
            // A fade under way ends at once.
            (self.delay, self.turned) = ([delay, self.delay[0]], 0.0);
        }
    }
}

/// `l` and `r` apart (below 0, up to nothing they share) or together (up to one channel).
#[inline]
fn spread(l: f32, r: f32, by: f32) -> (f32, f32) {
    let (mid, side) = (0.5 * (l + r), 0.5 * (l - r));
    let (mid, side) = (mid * (1.0 + by).min(1.0), side * (1.0 - by));
    (mid + side, mid - side)
}

impl Planar for Convolver {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive();
            if self.asked.is_some() {
                self.ask();
            }
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        (self.impulse, self.curve, self.edits) = (impulse_of(raw), curve_of(raw), edits_of(raw));
        self.ask();
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate.max(1);
        self.levels.iter_mut().for_each(|g| g.set_rate(rate));
        let n = LINE * self.rate as usize;
        self.line = [vec![0.0; n], vec![0.0; n]];
        self.head = 0;
        self.fading = Fading::new(self.rate);
        self.worker = None;
        let known = self.asked.take().is_some();
        self.derive();
        if known {
            self.ask();
        }
        self.reset();
    }
    fn reset(&mut self) {
        self.fading.reset();
        self.line.iter_mut().chain(&mut self.dry_line).for_each(|c| c.fill(0.0));
        self.levels.iter_mut().for_each(Glide::end);
        (self.delay[1], self.turned) = (self.delay[0], 1.0);
    }
    fn latency(&self) -> usize {
        self.latency
    }
    fn hold(&self) -> f32 {
        (self.fading.frames() + self.delay[0] + self.latency) as f32 / self.rate as f32 + 0.1
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        while let Some(made) = self.worker.as_ref().and_then(|w| w.made.try_recv().ok()) {
            self.play(made);
        }
        let n = left.len().min(right.len());
        let [wl, wr] = &mut self.wet;
        wl.clear();
        wr.clear();
        for (l, r) in left[..n].iter().zip(&right[..n]) {
            let (l, r) = spread(*l, *r, self.levels[2].next());
            wl.push(l);
            wr.push(r);
        }
        if let Some(old) = self.fading.process(wl, wr) {
            self.free(old);
        }
        let len = self.line[0].len();
        // 20 ms from one delay to the next.
        let step = 50.0 / self.rate as f32;
        for i in 0..n {
            (self.line[0][self.head], self.line[1][self.head]) = (self.wet[0][i], self.wet[1][i]);
            let read = |d: usize| {
                let k = (self.head + len - d) % len;
                (self.line[0][k], self.line[1][k])
            };
            let (mut l, mut r) = read(self.delay[0]);
            if self.turned < 1.0 {
                let (a, b) = read(self.delay[1]);
                (l, r) = (a + (l - a) * self.turned, b + (r - b) * self.turned);
                self.turned += step;
            }
            self.head = (self.head + 1) % len;
            let (l, r) = spread(l, r, self.levels[3].next());
            let (dry, wet) = (self.levels[0].next(), self.levels[1].next());
            let (mut x, mut y) = (left[i], right[i]);
            let k = self.dry_at;
            let (dx, dy) = (self.dry_line[0][k], self.dry_line[1][k]);
            (self.dry_line[0][k], self.dry_line[1][k]) = (x, y);
            self.dry_at = (k + 1) % (TAPS / 2);
            if self.latency > 0 {
                (x, y) = (dx, dy);
            }
            (left[i], right[i]) = (x * dry + l * wet, y * dry + r * wet);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(changes: &[(usize, i32)], impulse: &str, curve: impl Fn(usize) -> i16) -> Convolver {
        let mut v = DEFAULTS;
        changes.iter().for_each(|&(k, x)| v[k] = x);
        let mut c = Convolver::new(RATE, &v);
        c.set_state(&with_impulse(&with_curve(&default_state(), &std::array::from_fn(curve)), impulse));
        c
    }

    fn click(c: &mut Convolver, n: usize) -> (Vec<f32>, Vec<f32>) {
        let mut x = vec![0.0; n];
        x[0] = 1.0;
        run(c, &x, &x)
    }

    const FLAT: fn(usize) -> i16 = |_| 500;

    /// A 16-bit stereo WAV: 100 silent frames, 1/2 on the left, 1/4 on the right ten frames on.
    fn wav(name: &str) -> std::path::PathBuf {
        let mut frames = vec![[0i16; 2]; 400];
        (frames[100][0], frames[110][1]) = (16384, 8192);
        let data: Vec<u8> = frames.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
        let mut b = b"RIFF".to_vec();
        b.extend((36 + data.len() as u32).to_le_bytes());
        b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
        b.extend(RATE.to_le_bytes());
        b.extend((RATE * 4).to_le_bytes());
        b.extend(b"\x04\0\x10\0data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        let path = std::env::temp_dir().join(format!("lemon-convolver-{}-{name}.wav", std::process::id()));
        std::fs::write(&path, b).unwrap();
        path
    }

    #[test]
    fn the_state_reads_back_and_a_missing_file_leaves_the_dry_sound() {
        let raw = with_impulse(&with_curve(&default_state(), &[250; POINTS]), "/tmp/ü.wav");
        assert_eq!((impulse_of(&raw).as_str(), curve_of(&raw)), ("/tmp/ü.wav", [250; POINTS]));
        assert_eq!((impulse_of(&[]).as_str(), curve_of(&[])), (HALL, [500; POINTS]));
        let x = sine(440.0, 0.5, 4800);
        assert_eq!(run(&mut with(&[], "/nowhere/at all.wav", FLAT), &x, &x).0, x);
    }

    #[test]
    fn a_files_impulse_plays_where_it_is_stretched_and_with_itself() {
        let path = wav("plays");
        let name = path.to_str().unwrap();
        let wet = [(DRY, 0), (WET, 1000), (NORMALIZE, 0)];
        let near = |x: f32, y: f32| (x - y).abs() < 1e-3;
        let (l, r) = click(&mut with(&wet, name, FLAT), 1000);
        assert!(near(l[100], 0.5) && near(r[110], 0.25) && near(l[110], 0.0) && near(l[99], 0.0));
        // Delayed by 10 ms, and with itself.
        let (l, _) = click(&mut with(&[&wet[..], &[(DELAY, 10)]].concat(), name, FLAT), 1000);
        assert!(near(l[580], 0.5));
        let (l, r) = click(&mut with(&[&wet[..], &[(SELF_CONVOLVE, 1)]].concat(), name, FLAT), 1000);
        assert!(near(l[200], 0.25) && near(r[220], 0.0625));
        // Twice as long: at twice the time, and half as loud a peak.
        let (l, _) = click(&mut with(&[&wet[..], &[(STRETCH, 500)]].concat(), name, FLAT), 1000);
        assert!(near(l[200], 0.5), "{}", l[200]);
        let (l, _) = click(&mut with(&[&wet[..], &[(REVERSE, 1)]].concat(), name, FLAT), 1000);
        assert!(near(l[299], 0.5));
        // One channel in, or none of what the two share.
        let (l, r) = click(&mut with(&[&wet[..], &[(WET_SEPARATION, 1000)]].concat(), name, FLAT), 1000);
        assert!(near(l[100], 0.25) && near(r[100], 0.25));
        let (l, _) = click(&mut with(&[&wet[..], &[(IN_SEPARATION, -1000)]].concat(), name, FLAT), 1000);
        assert!(l.iter().all(|&v| near(v, 0.0)));
        // The part from its first click on, half as loud on the way; another file is as it is.
        let mut edits = Edits { from: 0.25, ..Default::default() };
        edits.envelopes[0] = vec![super::super::impulse_edit::Point { x: 0.0, y: 0.25, bend: 0.0 }];
        let mut v = DEFAULTS;
        wet.iter().for_each(|&(k, x)| v[k] = x);
        let raw = with_edits(&with_impulse(&default_state(), name), &edits);
        assert!(edits_of(&raw) == edits && impulse_of(&raw) == name);
        assert!(edits_of(&with_impulse(&raw, HALL)) == Edits::default() && with_edits(&raw, &Edits::default()) == with_impulse(&raw, name));
        let mut c = Convolver::new(RATE, &v);
        c.set_state(&raw);
        let (l, r) = click(&mut c, 1000);
        assert!(near(l[0], 0.25) && near(r[10], 0.125), "{} {}", l[0], r[10]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn the_curve_alone_is_a_linear_phase_equalizer() {
        // Nothing below about 630 Hz, 12 dB more above.
        let mut c = with(&[(DRY, 0), (WET, 1000)], EQUALIZER, |k| if k < 32 { 0 } else { 1000 });
        assert_eq!(c.latency(), 2048);
        let (l, _) = click(&mut c, 4097);
        for i in 1..2000 {
            assert!((l[2048 - i] - l[2048 + i]).abs() < 1e-5, "{i}");
        }
        let at = |hz| {
            let mut c = with(&[(DRY, 0), (WET, 1000)], EQUALIZER, |k| if k < 32 { 0 } else { 1000 });
            db(steady(&mut c, hz, 0.1) / 0.1)
        };
        assert!((at(4000.0) - 12.0).abs() < 0.1 && at(200.0) < -60.0, "{} {}", at(4000.0), at(200.0));
        // Dry and flat wet sound line up.
        let mut c = with(&[(WET, 1000)], EQUALIZER, FLAT);
        assert!((steady(&mut c, 3000.0, 0.1) - 0.2).abs() < 1e-3);
    }

    #[test]
    fn the_curve_shapes_a_reverb_without_moving_its_start() {
        let energy = |curve: fn(usize) -> i16| {
            let mut c = with(&[(DRY, 0), (WET, 1000), (NORMALIZE, 0)], PLATE, curve);
            let (l, _) = click(&mut c, 48000);
            assert!(l.iter().take(4800).any(|v| v.abs() > 1e-4));
            [200.0, 3000.0].map(|hz| {
                // Around the tone: a reverb's spectrum is ragged.
                (0..40).map(|k| level(&l, hz * (0.9 + 0.005 * f64::from(k))).powi(2)).sum::<f64>()
            })
        };
        let (flat, cut) = (energy(FLAT), energy(|k| if k < 32 { 500 } else { 0 }));
        assert!((0.8..1.25).contains(&(cut[0] / flat[0])) && cut[1] / flat[1] < 1e-3, "{:?}", (flat, cut));
    }

    #[test]
    fn the_built_in_reverbs_are_as_loud_as_noise_and_die_away() {
        for (name, seconds) in [(ROOM, 0.45), (HALL, 2.4), (PLATE, 1.5)] {
            let mut c = with(&[(DRY, 0), (WET, 1000)], name, FLAT);
            let n = (4.0 * f64::from(RATE)) as usize;
            let (l, r) = click(&mut c, n);
            let power = |a: f64, b: f64| l[(a * f64::from(RATE)) as usize..(b * f64::from(RATE)) as usize].iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
            assert!((0.8..=1.001).contains(&power(0.0, 4.0)), "{name}");
            assert!(power(0.5 * seconds, seconds) < 0.05 && l != r, "{name}");
            assert!(f64::from(c.hold()) > seconds);
        }
    }

    #[test]
    fn a_change_is_made_on_the_side_and_fades_in() {
        let mut c = with(&[(DRY, 0), (WET, 1000), (NORMALIZE, 0)], EQUALIZER, FLAT);
        assert!((steady(&mut c, 1000.0, 0.5) - 0.5).abs() < 1e-3);
        c.set_state(&with_impulse(&default_state(), "/nowhere/at all.wav"));
        let x = sine(1000.0, 0.5, 480);
        let mut seen = 1.0;
        for _ in 0..500 {
            let (mut l, mut r) = (x.clone(), x.clone());
            c.process(&mut l, &mut r);
            seen = level(&l, 1000.0);
            if seen < 1e-3 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(seen < 1e-3 && c.latency() == 0);
    }
}
