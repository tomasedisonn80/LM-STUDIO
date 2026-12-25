// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The six-stem network, a band-split transformer (Lu, Wang, Kong, Hung, "Music source separation with band-split RoPE
//! transformer", 2023). The spectrum is cut into 62 bands, narrow at the bottom, and each band of each frame becomes
//! 256 numbers. Twelve times over, every band looks along time and every frame looks across the bands. From the result
//! each stem's own layers make a complex mask that turns the mix's spectrum into the stem's.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::fft::{C, Stft};
use crate::matrix::Matrix;
use crate::{Cancel, each, mul, parallel};

const SIZE: usize = 2048;
const HOP: usize = 512;
const BINS: usize = SIZE / 2 + 1;
/// Numbers per band and frame.
const DIM: usize = 256;
const DEPTH: usize = 12;
const HEADS: usize = 8;
/// Numbers per head.
const HEAD: usize = 64;
const INNER: usize = HEADS * HEAD;
/// The width of each stem's hidden layer.
const HIDDEN: usize = 2 * DIM;
const BANDS: usize = 62;
/// Long sounds go through in pieces of 10 s, the length the model was trained on, which overlap by 1.25 s and are
/// blended there.
const PIECE: usize = 441_000;
const OVERLAP: usize = PIECE / 8;
/// Frames that one thread takes at a time where every frame is by itself.
const SOME: usize = 32;

/// How many of the spectrum's bins band `b` has.
fn bins(b: usize) -> usize {
    match b {
        0..24 => 2,
        24..36 => 4,
        36..44 => 12,
        44..52 => 24,
        52..60 => 48,
        60 => 128,
        _ => 129,
    }
}

/// A dense layer: its weights, and the outputs' offsets.
struct Dense {
    weights: Matrix,
    bias: Vec<f32>,
}

impl Dense {
    fn new(weights: &[f32], bias: Vec<f32>) -> Dense {
        Dense { weights: Matrix::new(weights, weights.len() / bias.len()), bias }
    }

    /// The outputs for all the inputs in `x`.
    fn run(&self, x: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0f32; self.weights.outputs(x)];
        self.weights.times(x, &mut out);
        for out in out.chunks_exact_mut(self.bias.len()) {
            out.iter_mut().zip(&self.bias).for_each(|(v, b)| *v += b);
        }
        out
    }
}

/// One look along a sequence, then two dense layers, each added to what was there.
struct Block {
    look_scale: Vec<f32>,
    /// Queries, keys and values, one after another.
    ask: Matrix,
    gates: Dense,
    answer: Matrix,
    think_scale: Vec<f32>,
    widen: Dense,
    narrow: Dense,
}

/// A stem's layers for one band.
struct Mask {
    hidden: Dense,
    out: Dense,
}

pub(crate) struct Net {
    /// Per band: scale and layer.
    bands: Vec<(Vec<f32>, Dense)>,
    /// Per depth: along time, across bands.
    blocks: Vec<[Block; 2]>,
    scale: Vec<f32>,
    /// Vocals, drums, bass, guitar, piano; each per band.
    stems: Vec<Vec<Mask>>,
}

fn half(b: [u8; 2]) -> f32 {
    let b = u32::from(u16::from_le_bytes(b));
    let (sign, exponent, fraction) = ((b & 0x8000) << 16, b >> 10 & 31, b & 0x3ff);
    if exponent == 0 {
        // Too close to zero to matter, and such numbers make processors slow.
        let v = fraction as f32 / 16_777_216.0;
        return if v < 1e-20 { 0.0 } else if sign != 0 { -v } else { v };
    }
    f32::from_bits(sign | (exponent + 112) << 23 | fraction << 13)
}

fn halves(bytes: &[u8]) -> Vec<f32> {
    bytes.chunks_exact(2).map(|b| half([b[0], b[1]])).collect()
}

/// The layers of one stem with their sizes, in the order the model lists them.
fn mask_layers() -> impl Iterator<Item = (String, usize)> {
    (0..BANDS).flat_map(|b| {
        let out = 8 * bins(b);
        [("0.weight", HIDDEN * DIM), ("0.bias", HIDDEN), ("2.weight", out * HIDDEN), ("2.bias", out)]
            .map(|(name, n)| (format!("mask_estimators.0.to_freqs.{b}.0.{name}"), n))
    })
}

fn shared_layers() -> Vec<(String, usize)> {
    let mut all = vec![("final_norm.gamma".to_string(), DIM)];
    for b in 0..BANDS {
        let n = 4 * bins(b);
        all.extend([("0.gamma", n), ("1.weight", n * DIM), ("1.bias", DIM)].map(|(name, n)| (format!("band_split.to_features.{b}.{name}"), n)));
    }
    for (d, way) in (0..DEPTH).flat_map(|d| [(d, 0), (d, 1)]) {
        let parts = [
            ("0.norm.gamma", DIM),
            ("0.to_qkv.weight", 3 * INNER * DIM),
            ("0.to_gates.weight", HEADS * DIM),
            ("0.to_gates.bias", HEADS),
            ("0.to_out.0.weight", DIM * INNER),
            ("1.net.0.gamma", DIM),
            ("1.net.1.weight", 4 * DIM * DIM),
            ("1.net.1.bias", 4 * DIM),
            ("1.net.4.weight", 4 * DIM * DIM),
            ("1.net.4.bias", DIM),
        ];
        all.extend(parts.map(|(name, n)| (format!("layers.{d}.{way}.layers.0.{name}"), n)));
    }
    all
}

type Layers = HashMap<String, Vec<f32>>;

/// The layers in a safetensors file: after a header (its length comes first), sorted by name.
fn sorted_file(bytes: &[u8]) -> Layers {
    let header = u64::from_le_bytes(bytes[..8].try_into().expect("eight bytes")) as usize;
    let mut names: Vec<_> = shared_layers().into_iter().chain(mask_layers()).collect();
    names.sort();
    let mut at = 8 + header;
    names.into_iter().map(|(name, n)| {
        let v = halves(&bytes[at..at + 2 * n]);
        at += 2 * n;
        (name, v)
    }).collect()
}

/// The first layer's number in the PyTorch file of the stems that come from it: vocals, drums, bass, piano.
const FIRST: [usize; 4] = [12_603, 4_171, 1_443, 8_635];

/// One stem's layers in a range of a PyTorch file. That is a zip archive without compression, in which every layer is
/// a file named after its number; layers of other stems lie in between.
fn archive_part(bytes: &[u8], first: usize) -> Layers {
    const NAME: &[u8] = b"raw_checkpoint_inf/data/";
    let mut found = HashMap::new();
    for at in 0..bytes.len().saturating_sub(30 + NAME.len()) {
        let entry = &bytes[at..];
        if !entry.starts_with(b"PK\x03\x04") || !entry[30..].starts_with(NAME) {
            continue;
        }
        let size = |i: usize| usize::from(u16::from_le_bytes([entry[i], entry[i + 1]]));
        let (name, extra) = (size(26), size(28));
        if let Some(number) = entry.get(30 + NAME.len()..30 + name).and_then(|n| std::str::from_utf8(n).ok()?.parse::<usize>().ok()) {
            found.insert(number, at + 30 + name + extra);
        }
    }
    mask_layers().enumerate().map(|(i, (name, n))| {
        let at = found[&(first + i)];
        (name, halves(&bytes[at..at + 2 * n]))
    }).collect()
}

impl Net {
    /// `files`: those of [`crate::Kind::Six`], checked by [`crate::weights`].
    pub fn new(files: &[Vec<u8>]) -> Net {
        let mut shared = sorted_file(&files[0]);
        let mut take = |name: String| shared.remove(&name).expect("the layer was read");
        let bands = (0..BANDS).map(|b| {
            let mut part = |name: &str| take(format!("band_split.to_features.{b}.{name}"));
            (part("0.gamma"), Dense::new(&part("1.weight"), part("1.bias")))
        }).collect();
        let blocks = (0..DEPTH).map(|d| {
            [0, 1].map(|way| {
                let mut part = |name: &str| take(format!("layers.{d}.{way}.layers.0.{name}"));
                Block {
                    look_scale: part("0.norm.gamma"),
                    ask: Matrix::new(&part("0.to_qkv.weight"), DIM),
                    gates: Dense::new(&part("0.to_gates.weight"), part("0.to_gates.bias")),
                    answer: Matrix::new(&part("0.to_out.0.weight"), INNER),
                    think_scale: part("1.net.0.gamma"),
                    widen: Dense::new(&part("1.net.1.weight"), part("1.net.1.bias")),
                    narrow: Dense::new(&part("1.net.4.weight"), part("1.net.4.bias")),
                }
            })
        }).collect();
        let scale = take("final_norm.gamma".into());
        let mut stems: Vec<Vec<Mask>> = files[1..].iter().zip(FIRST).map(|(f, first)| masks(archive_part(f, first))).collect();
        stems.insert(3, masks(shared));
        Net { bands, blocks, scale, stems }
    }

    /// The five stems of a stereo sound at 44.1 kHz.
    pub fn separate(&self, left: &[f32], right: &[f32], threads: usize, cancel: &Cancel, progress: &(dyn Fn(f32) + Sync)) -> Option<Vec<[Vec<f32>; 2]>> {
        let n = left.len();
        let stft = Stft::new(SIZE, HOP);
        let mut out: Vec<[Vec<f32>; 2]> = self.stems.iter().map(|_| [vec![0.0; n], vec![0.0; n]]).collect();
        let pieces = n.saturating_sub(PIECE).div_ceil(PIECE - OVERLAP) + 1;
        let mut end = 0;
        for p in 0..pieces {
            // The last piece ends with the sound, so that it is a whole one too.
            let from = (p * (PIECE - OVERLAP)).min(n.saturating_sub(PIECE));
            let to = (from + PIECE).min(n);
            let share = |x: f32| progress((p as f32 + x) / pieces as f32);
            let stems = self.piece(&stft, &left[from..to], &right[from..to], threads, cancel, &share)?;
            let blend = end - from;
            for (out, stem) in out.iter_mut().flatten().zip(stems.iter().flatten()) {
                for (i, (out, v)) in out[from..to].iter_mut().zip(stem).enumerate() {
                    let w = if i < blend { (i as f32 + 0.5) / blend as f32 } else { 1.0 };
                    *out += (v - *out) * w;
                }
            }
            end = to;
        }
        Some(out)
    }

    fn piece(&self, stft: &Stft, left: &[f32], right: &[f32], threads: usize, cancel: &Cancel, progress: &(dyn Fn(f32) + Sync)) -> Option<Vec<[Vec<f32>; 2]>> {
        let mix = stft.forward(left, right);
        let frames = stft.frames(left.len());
        // Band after band, each with all its frames.
        let mut x = vec![0.0f32; BANDS * frames * DIM];
        each(&mut x, frames * DIM, threads, cancel, |b, x| {
            let first: usize = (0..b).map(bins).sum();
            let mut heard = Vec::with_capacity(frames * 4 * bins(b));
            for frame in mix.chunks_exact(2 * BINS) {
                for k in first..first + bins(b) {
                    heard.extend([frame[k], frame[BINS + k]].as_flattened());
                }
            }
            let (scale, layer) = &self.bands[b];
            normalise(&mut heard, scale);
            x.copy_from_slice(&layer.run(&heard));
        })?;
        let turns = turns(frames.max(BANDS));
        for (i, [time, across]) in self.blocks.iter().enumerate() {
            each(&mut x, frames * DIM, threads, cancel, |_, x| time.run(x, &turns))?;
            let mut by_frame = swap(&x, BANDS, frames);
            each(&mut by_frame, SOME * BANDS * DIM, threads, cancel, |_, x| {
                x.chunks_exact_mut(BANDS * DIM).for_each(|x| across.run(x, &turns));
            })?;
            x = swap(&by_frame, frames, BANDS);
            progress(0.93 * (i + 1) as f32 / DEPTH as f32);
        }
        each(&mut x, frames * DIM, threads, cancel, |_, x| normalise(x, &self.scale))?;
        let done = AtomicUsize::new(0);
        let stems = parallel(self.stems.len(), threads, |s| {
            let mut spec: Vec<C> = vec![[0.0; 2]; mix.len()];
            let mut first = 0;
            for (b, (mask, x)) in self.stems[s].iter().zip(x.chunks_exact(frames * DIM)).enumerate() {
                if cancel.is_set() {
                    return None;
                }
                let mut hidden = mask.hidden.run(x);
                hidden.iter_mut().for_each(|v| *v = v.tanh());
                let values = mask.out.run(&hidden);
                let half = 4 * bins(b);
                for (t, values) in values.chunks_exact(2 * half).enumerate() {
                    let (value, gate) = values.split_at(half);
                    let at = |i: usize| value[i] / (1.0 + (-gate[i]).exp());
                    for k in 0..bins(b) {
                        // The model leaves the lowest bin, which is no sound, silent.
                        for side in (0..2).filter(|_| first + k > 0) {
                            let (i, to) = (4 * k + 2 * side, (2 * t + side) * BINS + first + k);
                            spec[to] = mul(mix[to], [at(i), at(i + 1)]);
                        }
                    }
                }
                first += bins(b);
            }
            let sound = stft.inverse(&spec, left.len());
            progress(0.93 + 0.07 * (done.fetch_add(1, Ordering::Relaxed) + 1) as f32 / self.stems.len() as f32);
            Some(sound)
        });
        stems.into_iter().collect()
    }
}

fn masks(mut layers: Layers) -> Vec<Mask> {
    (0..BANDS).map(|b| {
        let mut part = |name: &str| layers.remove(&format!("mask_estimators.0.to_freqs.{b}.0.{name}")).expect("the layer was read");
        Mask { hidden: Dense::new(&part("0.weight"), part("0.bias")), out: Dense::new(&part("2.weight"), part("2.bias")) }
    }).collect()
}

/// `a` rows of `b` groups of [`DIM`] numbers as `b` rows of `a` groups.
fn swap(x: &[f32], a: usize, b: usize) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len());
    for j in 0..b {
        for i in 0..a {
            out.extend_from_slice(&x[(i * b + j) * DIM..][..DIM]);
        }
    }
    out
}

/// Gives every group of values the same size, then scales each value.
fn normalise(x: &mut [f32], scale: &[f32]) {
    let size = (scale.len() as f32).sqrt();
    for x in x.chunks_exact_mut(scale.len()) {
        let gain = size / x.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-12);
        x.iter_mut().zip(scale).for_each(|(v, s)| *v *= gain * s);
    }
}

/// How far each pair of a head's numbers is turned at every place of a sequence (cosine and sine).
fn turns(places: usize) -> Vec<C> {
    (0..places)
        .flat_map(|t| (0..HEAD / 2).map(move |i| {
            let a = t as f64 * 10_000f64.powf(-((2 * i) as f64) / HEAD as f64);
            [a.cos() as f32, a.sin() as f32]
        }))
        .collect()
}

impl Block {
    /// Works on one sequence of groups of [`DIM`] numbers.
    fn run(&self, x: &mut [f32], turns: &[C]) {
        let n = x.len() / DIM;
        let mut seen = x.to_vec();
        normalise(&mut seen, &self.look_scale);
        let mut asked = vec![0.0f32; n * 3 * INNER];
        self.ask.times(&seen, &mut asked);
        let gates = self.gates.run(&seen);
        let mut heads = vec![0.0f32; n * INNER];
        // Queries (scaled as the comparison wants them) and keys.
        let (mut q, mut k) = (vec![0.0f32; n * HEAD], vec![0.0f32; n * HEAD]);
        let (mut keys, mut values) = (Matrix::default(), Matrix::default());
        const ROWS: usize = 48;
        let (mut match_, mut found) = (vec![0.0f32; ROWS * n], vec![0.0f32; ROWS * HEAD]);
        for h in 0..HEADS {
            for (t, asked) in asked.chunks_exact(3 * INNER).enumerate() {
                let part = |i: usize| &asked[i * INNER + h * HEAD..][..HEAD];
                let turns = &turns[t * HEAD / 2..][..HEAD / 2];
                for (to, from, gain) in [(&mut q, part(0), 1.0 / (HEAD as f32).sqrt()), (&mut k, part(1), 1.0)] {
                    for ((to, from), turn) in to[t * HEAD..][..HEAD].chunks_exact_mut(2).zip(from.chunks_exact(2)).zip(turns) {
                        let [a, b] = mul([from[0], from[1]], *turn);
                        to.copy_from_slice(&[a * gain, b * gain]);
                    }
                }
            }
            keys.fill(HEAD, n, |t, i| k[t * HEAD + i]);
            values.fill(n, HEAD, |i, t| asked[t * 3 * INNER + 2 * INNER + h * HEAD + i]);
            for (r, q) in q.chunks(ROWS * HEAD).enumerate() {
                let rows = q.len() / HEAD;
                let (match_, found) = (&mut match_[..rows * n], &mut found[..rows * HEAD]);
                keys.times(q, match_);
                match_.chunks_exact_mut(n).for_each(shares);
                values.times(match_, found);
                for (i, found) in found.chunks_exact(HEAD).enumerate() {
                    let t = r * ROWS + i;
                    let gate = 1.0 / (1.0 + (-gates[t * HEADS + h]).exp());
                    heads[t * INNER + h * HEAD..][..HEAD].iter_mut().zip(found).for_each(|(to, v)| *to = v * gate);
                }
            }
        }
        self.answer.times(&heads, &mut seen);
        x.iter_mut().zip(&seen).for_each(|(x, v)| *x += v);

        seen.copy_from_slice(x);
        normalise(&mut seen, &self.think_scale);
        for (x, seen) in x.chunks_mut(SOME * DIM).zip(seen.chunks(SOME * DIM)) {
            let mut wide = self.widen.run(seen);
            soft_step(&mut wide);
            x.iter_mut().zip(self.narrow.run(&wide)).for_each(|(x, v)| *x += v);
        }
    }
}

/// `e` to the `x`, written so that the compiler can do many at once. Right to about seven digits; 0 far below 0.
#[inline(always)]
fn exp(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 88.0);
    let t = x * std::f32::consts::LOG2_E + ROUND;
    let whole = t - ROUND;
    let r = x - whole * 0.693_145_75 - whole * 1.428_606_8e-6;
    let p = 1.0 + r * (1.0 + r * (0.5 + r * (0.166_666_67 + r * (0.041_666_67 + r * (0.008_333_334 + r * 0.001_388_889)))));
    p * f32::from_bits(t.to_bits().wrapping_add(127) << 23)
}

/// Runs a function compiled for the processor's vector unit where it has one.
macro_rules! vectorised {
    ($(#[$doc:meta])* $name:ident, $avx:ident, $x:ident, $body:block) => {
        $(#[$doc])*
        fn $name($x: &mut [f32]) {
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn $avx($x: &mut [f32]) $body
                if std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") {
                    // SAFETY: the processor has the features the function is compiled for.
                    unsafe { $avx($x) };
                    return;
                }
            }
            $body
        }
    };
}

vectorised! {
    /// Turns how well places match into shares that add up to 1 (softmax).
    shares, shares_avx2, x, {
        let mut most = [f32::MIN; 16];
        for x in x.chunks(16) {
            most.iter_mut().zip(x).for_each(|(m, v)| *m = if *v > *m { *v } else { *m });
        }
        let most = most.iter().copied().fold(f32::MIN, f32::max);
        x.iter_mut().for_each(|v| *v = exp(*v - most));
        let mut sums = [0.0f32; 16];
        for x in x.chunks(16) {
            sums.iter_mut().zip(x).for_each(|(s, v)| *s += *v);
        }
        let gain = 1.0 / sums.iter().sum::<f32>();
        x.iter_mut().for_each(|v| *v *= gain);
    }
}

vectorised! {
    /// Each value times the chance that a normally distributed one is below it (GELU), after Abramowitz and Stegun 7.1.26.
    soft_step, soft_step_avx2, x, {
        for v in x.iter_mut() {
            let z = v.abs() * std::f32::consts::FRAC_1_SQRT_2;
            let t = 1.0 / (1.0 + 0.327_591_1 * z);
            let p = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
            let above = 0.5 * p * exp(-z * z);
            *v *= if *v < 0.0 { above } else { 1.0 - above };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bands_cover_the_spectrum() {
        assert_eq!((0..BANDS).map(bins).sum::<usize>(), BINS);
    }

    #[test]
    fn half_precision_numbers_are_read() {
        for (bits, v) in [(0x3c00u16, 1.0), (0xc000, -2.0), (0x3555, 0.333_251_95), (0x0000, 0.0), (0x0001, 5.960_464_5e-8), (0x7bff, 65504.0)] {
            assert_eq!(half(bits.to_le_bytes()), v);
        }
    }

    #[test]
    fn the_quick_functions_are_right() {
        for i in -800..800 {
            let x = i as f32 * 0.1;
            assert!((exp(x) / x.exp() - 1.0).abs() < 1e-5, "{x}: {} {}", exp(x), x.exp());
        }
        let mut x = [0.0, 1.0, -1.0, 3.0, -8.0];
        soft_step(&mut x);
        for (x, want) in x.iter().zip([0.0, 0.841_344_7, -0.158_655_25, 2.995_950_3, 0.0]) {
            assert!((x - want).abs() < 2e-6, "{x} {want}");
        }
        let mut x: Vec<f32> = (0..37).map(|i| (i as f32 * 0.7).sin() * 5.0).collect();
        let whole: f32 = x.iter().map(|v| v.exp()).sum();
        let want: Vec<f32> = x.iter().map(|v| v.exp() / whole).collect();
        shares(&mut x);
        assert!(x.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn layers_are_found_in_a_part_of_an_archive() {
        let mut bytes = b"the end of a layer of another stem".to_vec();
        for (i, (_, n)) in mask_layers().enumerate() {
            let name = format!("raw_checkpoint_inf/data/{}", 7 + i);
            bytes.extend(b"PK\x03\x04");
            bytes.extend([0; 22]);
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(3u16.to_le_bytes());
            bytes.extend(name.as_bytes());
            bytes.extend(b"pad");
            bytes.extend(std::iter::repeat_n([0x00, 0x3c + (i % 2) as u8 * 4], n).flatten());
        }
        let layers = archive_part(&bytes, 7);
        assert!(layers["mask_estimators.0.to_freqs.61.0.2.weight"].iter().all(|v| *v == 1.0));
        assert!(layers["mask_estimators.0.to_freqs.61.0.2.bias"].iter().all(|v| *v == 2.0));
    }
}
