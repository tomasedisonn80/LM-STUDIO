// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Stem separation: a finished mix taken apart by a trained model (see [`weights`] for their origins and licences).
//!
//! The quick one (Open-Unmix UMX-HQ) finds vocals, drums, bass and everything else. Its network estimates how loud each stem is at
//! every time and frequency, and a multichannel Wiener filter (Nugraha, Liutkus, Vincent, "Multichannel audio source
//! separation with deep neural networks", 2016) turns the four estimates into sound that adds up to the mix.
//!
//! The thorough one (MVSep Mega 53, in [`bands`]) also finds guitar and piano. It takes many times longer.
//!
//! Everything runs on the processor, in this crate's own code.

mod bands;
mod fft;
mod matrix;
mod net;
pub mod weights;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use fft::{C, Stft};
use net::Net;
use os_dsp::resample::{self, Quality};

pub(crate) const SIZE: usize = 4096;
pub(crate) const HOP: usize = 1024;
pub(crate) const BINS: usize = SIZE / 2 + 1;
/// The rate the model was trained at.
const RATE: u32 = 44_100;
/// Long sounds go through in pieces of this many frames (about 42 s), each with some of its neighbours heard on both
/// sides (6 s), so that memory does not grow with the song.
const PIECE: usize = 1800;
const AROUND: usize = 256;
/// Frames the Wiener filter takes together.
const WIENER_FRAMES: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stem {
    Vocals,
    Drums,
    Bass,
    Other,
    Guitar,
    Piano,
}

impl Stem {
    pub fn name(self) -> &'static str {
        match self {
            Stem::Vocals => "Vocals",
            Stem::Drums => "Drums",
            Stem::Bass => "Bass",
            Stem::Other => "Instruments",
            Stem::Guitar => "Guitar",
            Stem::Piano => "Piano",
        }
    }
}

/// Which model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Four,
    Six,
}

impl Kind {
    /// The stems it makes, in the order [`Model::separate`] gives them. [`Stem::Other`] is always the last.
    pub const fn stems(self) -> &'static [Stem] {
        match self {
            Kind::Four => &[Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Other],
            Kind::Six => &[Stem::Vocals, Stem::Drums, Stem::Bass, Stem::Guitar, Stem::Piano, Stem::Other],
        }
    }
}

/// Stops a separation from another thread.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    pub fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The loaded model (about 140 MB for four stems, 350 MB for six).
pub struct Model(Loaded);

enum Loaded {
    Four(Vec<Net>),
    Six(Box<bands::Net>),
}

impl Model {
    /// Loads the model's files from `dir`, checking each.
    pub fn load(kind: Kind, dir: &Path) -> std::io::Result<Model> {
        let files = kind.files().iter().map(|f| weights::read(dir, f));
        Ok(Model(match kind {
            Kind::Four => Loaded::Four(files.enumerate().map(|(i, f)| Ok(Net::new(i, &f?))).collect::<std::io::Result<_>>()?),
            Kind::Six => Loaded::Six(Box::new(bands::Net::new(&files.collect::<std::io::Result<Vec<_>>>()?))),
        }))
    }

    /// Takes a stereo sound apart, on up to `threads` threads. The stems come in the order of [`Kind::stems`], as long
    /// as the sound and at its rate, and add up to it: what the model gives to no stem goes to [`Stem::Other`].
    /// `progress` hears how much is done, 0 to 1. `None` when cancelled.
    pub fn separate(&self, left: &[f32], right: &[f32], rate: u32, threads: usize, cancel: &Cancel, progress: &(dyn Fn(f32) + Sync)) -> Option<Vec<[Vec<f32>; 2]>> {
        let mut stems = self.estimate(left, right, rate, threads, cancel, progress)?;
        let (rest, others) = stems.split_last_mut().expect("the model makes stems");
        for (c, mix) in [left, right].into_iter().enumerate() {
            for (i, v) in rest[c].iter_mut().enumerate() {
                *v = mix[i] - others.iter().map(|s| s[c][i]).sum::<f32>();
            }
        }
        Some(stems)
    }

    /// The model's own stems; the last one is empty where the model has none for everything else.
    fn estimate(&self, left: &[f32], right: &[f32], rate: u32, threads: usize, cancel: &Cancel, progress: &(dyn Fn(f32) + Sync)) -> Option<Vec<[Vec<f32>; 2]>> {
        let n = left.len().min(right.len());
        let (left, right) = (&left[..n], &right[..n]);
        if n == 0 || rate == 0 {
            return Some(vec![Default::default(); match self.0 { Loaded::Four(_) => 4, Loaded::Six(_) => 6 }]);
        }
        if rate != RATE {
            let (l, r) = at_rate(left, right, rate, RATE, None);
            let stems = self.estimate(&l, &r, RATE, threads, cancel, progress)?;
            return Some(stems.into_iter().map(|[l, r]| at_rate(&l, &r, RATE, rate, Some(n)).into()).collect());
        }
        let nets = match &self.0 {
            Loaded::Four(nets) => nets,
            Loaded::Six(net) => {
                let mut stems = net.separate(left, right, threads.max(1), cancel, progress)?;
                stems.push([vec![0.0; n], vec![0.0; n]]);
                return Some(stems);
            }
        };
        let stft = Stft::new(SIZE, HOP);
        let mut out: Vec<[Vec<f32>; 2]> = (0..4).map(|_| [Vec::with_capacity(n), Vec::with_capacity(n)]).collect();
        let pieces = n.div_ceil(PIECE * HOP);
        for p in 0..pieces {
            let (from, to) = (p * PIECE * HOP, ((p + 1) * PIECE * HOP).min(n));
            let (a, b) = (from.saturating_sub(AROUND * HOP), (to + AROUND * HOP).min(n));
            let share = |x: f32| progress((p as f32 + x) / pieces as f32);
            let stems = piece(nets, &stft, &left[a..b], &right[a..b], threads.max(1), cancel, &share)?;
            for (out, stem) in out.iter_mut().zip(stems) {
                for (out, side) in out.iter_mut().zip(stem) {
                    // Where the pieces meet they are blended over a tenth of a second.
                    let blend = (RATE as usize / 10).min(out.len()).min(from - a);
                    let at = out.len() - blend;
                    for k in 0..blend {
                        let w = (k as f32 + 0.5) / blend as f32;
                        out[at + k] += (side[from - a - blend + k] - out[at + k]) * w;
                    }
                    out.extend_from_slice(&side[from - a..to - a]);
                }
            }
        }
        Some(out)
    }
}

fn piece(nets: &[Net], stft: &Stft, left: &[f32], right: &[f32], threads: usize, cancel: &Cancel, progress: &(dyn Fn(f32) + Sync)) -> Option<Vec<[Vec<f32>; 2]>> {
    let mix = stft.forward(left, right);
    let loud: Vec<f32> = mix.iter().map(|c| c[0].hypot(c[1])).collect();
    progress(0.02);
    let done = AtomicUsize::new(0);
    let estimates = parallel(4, threads, |i| {
        let r = nets[i].run(&loud, cancel);
        progress(0.02 + 0.2 * (done.fetch_add(1, Ordering::Relaxed) + 1) as f32);
        r
    });
    let estimates: Vec<Vec<f32>> = estimates.into_iter().collect::<Option<_>>()?;
    drop(loud);
    let block = WIENER_FRAMES * 2 * BINS;
    let blocks = mix.len().div_ceil(block);
    let filtered = parallel(blocks, threads, |b| {
        let range = b * block..((b + 1) * block).min(mix.len());
        (!cancel.is_set()).then(|| wiener(&mix[range.clone()], std::array::from_fn(|j| &estimates[j][range.clone()])))
    });
    let filtered: Vec<[Vec<C>; 4]> = filtered.into_iter().collect::<Option<_>>()?;
    progress(0.92);
    let stems = parallel(4, threads, |j| {
        let spec: Vec<C> = filtered.iter().flat_map(|b| b[j].iter().copied()).collect();
        stft.inverse(&spec, left.len())
    });
    progress(1.0);
    (!cancel.is_set()).then_some(stems)
}

/// `f` on every `size` values of `x`, with the piece's number, on up to `threads` threads. `None` when cancelled.
fn each(x: &mut [f32], size: usize, threads: usize, cancel: &Cancel, f: impl Fn(usize, &mut [f32]) + Sync) -> Option<()> {
    let pieces = Mutex::new(x.chunks_mut(size).enumerate());
    std::thread::scope(|s| {
        for _ in 0..threads {
            s.spawn(|| {
                while !cancel.is_set() {
                    let next = pieces.lock().expect("no thread panicked").next();
                    let Some((i, piece)) = next else { break };
                    f(i, piece);
                }
            });
        }
    });
    (!cancel.is_set()).then_some(())
}

/// `f(0)` to `f(n - 1)`, on up to `threads` threads.
fn parallel<T: Send>(n: usize, threads: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<T>>> = Mutex::new((0..n).map(|_| None).collect());
    std::thread::scope(|s| {
        for _ in 0..threads.min(n) {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        break;
                    }
                    let v = f(i);
                    out.lock().expect("no thread panicked")[i] = Some(v);
                }
            });
        }
    });
    out.into_inner().expect("no thread panicked").into_iter().map(|v| v.expect("every place was filled")).collect()
}

fn at_rate(left: &[f32], right: &[f32], from: u32, to: u32, frames: Option<usize>) -> (Vec<f32>, Vec<f32>) {
    let ratio = f64::from(from) / f64::from(to);
    let n = frames.unwrap_or_else(|| (left.len() as f64 / ratio).ceil() as usize);
    (0..n).map(|i| resample::read(left, right, i as f64 * ratio, ratio, Quality::default())).unzip()
}

fn mul(a: C, b: C) -> C {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// One round of expectation maximisation over some frames. Each stem starts as its estimated magnitudes with the
/// mix's phase. From that come its power at every point and, per frequency, how it spreads over the two sides (a 2 x 2
/// covariance); the filter then gives each stem the part of the mix its share of the total covariance explains.
fn wiener(mix: &[C], estimates: [&[f32]; 4]) -> [Vec<C>; 4] {
    const EPS: f32 = 1e-10;
    let frames = mix.len() / (2 * BINS);
    // Loud mixes are scaled down, to keep the numbers in range.
    let scale = (mix.iter().map(|c| c[0].hypot(c[1])).fold(0.0f32, f32::max) / 10.0).max(1.0);
    let mut out: [Vec<C>; 4] = std::array::from_fn(|_| vec![[0.0; 2]; mix.len()]);
    let mut power = vec![[0.0f32; 4]; frames];
    for k in 0..BINS {
        // Per stem: the covariance's left, right and cross terms.
        let mut cov = [([0.0f32; 2], [0.0f32; 2]); 4];
        for j in 0..4 {
            let (mut diagonal, mut cross, mut weight) = ([0.0f32; 2], [0.0f32; 2], EPS);
            for (t, power) in power.iter_mut().enumerate() {
                let at = |side: usize| t * 2 * BINS + side * BINS + k;
                let y = [0, 1].map(|side| {
                    let (x, e) = (mix[at(side)], estimates[j][at(side)] / scale);
                    let size = x[0].hypot(x[1]);
                    if size > 0.0 { [x[0] / size * e, x[1] / size * e] } else { [e, 0.0] }
                });
                let e = y.map(|y| y[0] * y[0] + y[1] * y[1]);
                power[j] = 0.5 * (e[0] + e[1]);
                weight += power[j];
                diagonal = [diagonal[0] + e[0], diagonal[1] + e[1]];
                let c = mul(y[0], [y[1][0], -y[1][1]]);
                cross = [cross[0] + c[0], cross[1] + c[1]];
            }
            cov[j] = (diagonal.map(|v| v / weight), cross.map(|v| v / weight));
        }
        for (t, power) in power.iter().enumerate() {
            let (mut a, mut d, mut b) = (EPS.sqrt(), EPS.sqrt(), [0.0f32; 2]);
            for (v, (diagonal, cross)) in power.iter().zip(&cov) {
                a += v * diagonal[0];
                d += v * diagonal[1];
                b = [b[0] + v * cross[0], b[1] + v * cross[1]];
            }
            let (l, r) = (t * 2 * BINS + k, t * 2 * BINS + BINS + k);
            let x = [mix[l], mix[r]];
            // The inverse of [[a, b], [conj b, d]] times the mix.
            let det = f64::from(a) * f64::from(d) - f64::from(b[0]).powi(2) - f64::from(b[1]).powi(2);
            let inv = (1.0 / det.max(1e-30)) as f32;
            let (bx, cx) = (mul(b, x[1]), mul([b[0], -b[1]], x[0]));
            let w = [
                [(d * x[0][0] - bx[0]) * inv, (d * x[0][1] - bx[1]) * inv],
                [(a * x[1][0] - cx[0]) * inv, (a * x[1][1] - cx[1]) * inv],
            ];
            for (j, out) in out.iter_mut().enumerate() {
                let (v, (diagonal, cross)) = (power[j], cov[j]);
                let (to_l, to_r) = (mul(cross, w[1]), mul([cross[0], -cross[1]], w[0]));
                out[l] = [v * (diagonal[0] * w[0][0] + to_l[0]), v * (diagonal[0] * w[0][1] + to_l[1])];
                out[r] = [v * (diagonal[1] * w[1][0] + to_r[0]), v * (diagonal[1] * w[1][1] + to_r[1])];
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
