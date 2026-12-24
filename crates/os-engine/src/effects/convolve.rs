// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Convolution with a long kernel and no delay: the kernel's first frames directly, the rest in blocks of two sizes
//! by FFT. The large blocks' work is spread over the time before their output is due.

use super::eq::fft::Fft;
use std::sync::Arc;

/// The kernel frames convolved directly, and the small blocks' length.
const HEAD: usize = 128;
/// The large blocks' length. Their kernel starts two of them in, so that a block has the time of one to be worked out.
const BIG: usize = 4096;

/// A block's transform for both channels: one complex signal, the left real and the right imaginary.
#[derive(Clone, Default)]
struct Spectrum {
    re: Vec<f32>,
    im: Vec<f32>,
}

/// The transforms of a stretch of the kernel, cut into blocks of `n`.
struct Part {
    fft: Fft,
    n: usize,
    /// Per block, each channel's transform.
    blocks: Vec<[Spectrum; 2]>,
}

/// A kernel made ready: a stereo pair of impulse responses.
pub struct Kernel {
    head: [Vec<f32>; 2],
    parts: Vec<Part>,
    pub frames: usize,
}

impl Kernel {
    pub fn new(left: &[f32], right: &[f32]) -> Kernel {
        let n = left.len().max(right.len());
        let cut = |x: &[f32], a: usize, len: usize| -> Vec<f32> { (a..a + len).map(|i| x.get(i).copied().unwrap_or(0.0)).collect() };
        // Newest input last, so the kernel runs backwards.
        let head = [left, right].map(|x| cut(x, 0, HEAD).into_iter().rev().collect());
        let mut parts = Vec::new();
        for (size, from, to) in [(HEAD, HEAD, 2 * BIG), (BIG, 2 * BIG, usize::MAX)] {
            if n <= from {
                break;
            }
            let fft = Fft::new(2 * size);
            let blocks = (from..n.min(to)).step_by(size).map(|a| {
                [left, right].map(|x| {
                    let mut re: Vec<f64> = cut(x, a, size).into_iter().map(f64::from).collect();
                    re.resize(2 * size, 0.0);
                    let mut im = vec![0.0; 2 * size];
                    fft.run(&mut re, &mut im, false);
                    let k = 1.0 / (2 * size) as f64;
                    Spectrum { re: re.iter().map(|v| (v * k) as f32).collect(), im: im.iter().map(|v| (v * k) as f32).collect() }
                })
            }).collect();
            parts.push(Part { fft, n: size, blocks });
        }
        Kernel { head, parts, frames: n }
    }
}

/// One part's running state.
struct Run {
    /// The input's transforms, newest at `at`.
    past: Vec<Spectrum>,
    at: usize,
    /// The input of this block and the one before.
    input: [Vec<f64>; 2],
    /// The sum being gathered, how many kernel blocks are in it.
    sum: [Vec<f64>; 2],
    done: usize,
    /// What plays during this block.
    out: [Vec<f32>; 2],
    fill: usize,
}

pub struct Convolver {
    kernel: Arc<Kernel>,
    /// The last inputs, twice over so that a stretch of `HEAD` always lies in one piece.
    recent: [Vec<f32>; 2],
    pos: usize,
    runs: Vec<Run>,
}

impl Convolver {
    pub fn new(kernel: Arc<Kernel>) -> Convolver {
        let runs = kernel.parts.iter().map(|p| Run {
            past: vec![Spectrum { re: vec![0.0; 2 * p.n], im: vec![0.0; 2 * p.n] }; p.blocks.len()],
            at: 0,
            input: [vec![0.0; 2 * p.n], vec![0.0; 2 * p.n]],
            sum: [vec![0.0; 2 * p.n], vec![0.0; 2 * p.n]],
            done: 0,
            out: [vec![0.0; p.n], vec![0.0; p.n]],
            fill: 0,
        }).collect();
        Convolver { kernel, recent: [vec![0.0; 2 * HEAD], vec![0.0; 2 * HEAD]], pos: 0, runs }
    }

    pub fn frames(&self) -> usize {
        self.kernel.frames
    }

    pub fn reset(&mut self) {
        for r in &mut self.runs {
            for s in &mut r.past {
                s.re.fill(0.0);
                s.im.fill(0.0);
            }
            for b in r.input.iter_mut().chain(&mut r.sum) {
                b.fill(0.0);
            }
            for b in &mut r.out {
                b.fill(0.0);
            }
            (r.at, r.done, r.fill) = (0, 0, 0);
        }
        for b in &mut self.recent {
            b.fill(0.0);
        }
        self.pos = 0;
    }

    /// Convolves a block in place.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let n = left.len().min(right.len());
        let mut a = 0;
        while a < n {
            // Up to the end of the small block.
            let len = (HEAD - self.pos).min(n - a);
            self.piece(&mut left[a..a + len], &mut right[a..a + len]);
            a += len;
        }
    }

    fn piece(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = left.len();
        for (p, r) in self.kernel.parts.iter().zip(&mut self.runs) {
            for (i, (l, x)) in left.iter().zip(&*right).enumerate() {
                r.input[0][p.n + r.fill + i] = f64::from(*l);
                r.input[1][p.n + r.fill + i] = f64::from(*x);
            }
        }
        for (c, buf) in [&mut *left, &mut *right].into_iter().enumerate() {
            let (recent, head) = (&mut self.recent[c], &self.kernel.head[c][..]);
            for (i, s) in buf.iter_mut().enumerate() {
                let at = self.pos + i;
                (recent[at], recent[at + HEAD]) = (*s, *s);
                let window = &recent[at + 1..at + 1 + HEAD];
                // Eight sums side by side, which the compiler turns into vector code.
                let mut sums = [0.0f32; 8];
                for (x, h) in window.chunks_exact(8).zip(head.chunks_exact(8)) {
                    for k in 0..8 {
                        sums[k] += x[k] * h[k];
                    }
                }
                *s = sums.iter().sum();
            }
        }
        for r in &self.runs {
            for (buf, out) in [&mut *left, &mut *right].into_iter().zip(&r.out) {
                for (s, o) in buf.iter_mut().zip(&out[r.fill..]) {
                    *s += o;
                }
            }
        }
        self.pos = (self.pos + len) % HEAD;
        for (p, r) in self.kernel.parts.iter().zip(&mut self.runs) {
            r.fill += len;
            if r.fill % HEAD == 0 {
                r.advance(p);
            }
        }
    }
}

impl Run {
    /// At the end of every small block: some of the sum, and at the end of the part's own block the next output.
    fn advance(&mut self, p: &Part) {
        let small = p.n == HEAD;
        if !small {
            // The last small block is left for the transforms.
            let share = p.blocks.len().div_ceil(p.n / HEAD - 1);
            self.gather(p, share);
        }
        if self.fill < p.n {
            return;
        }
        self.fill = 0;
        if small {
            self.take(p);
            self.gather(p, usize::MAX);
            self.play(p);
        } else {
            self.gather(p, usize::MAX);
            self.play(p);
            self.take(p);
        }
    }

    /// Transforms the block that just ended and moves on to the next.
    fn take(&mut self, p: &Part) {
        self.at = (self.at + p.blocks.len() - 1) % p.blocks.len();
        let [re, im] = &mut self.sum;
        re.copy_from_slice(&self.input[0]);
        im.copy_from_slice(&self.input[1]);
        p.fft.run(re, im, false);
        let s = &mut self.past[self.at];
        for (to, from) in s.re.iter_mut().zip(&*re).chain(s.im.iter_mut().zip(&*im)) {
            *to = *from as f32;
        }
        re.fill(0.0);
        im.fill(0.0);
        self.done = 0;
        for x in &mut self.input {
            x.copy_within(p.n.., 0);
        }
    }

    /// Adds up to `count` more kernel blocks to the sum.
    fn gather(&mut self, p: &Part, count: usize) {
        let end = p.blocks.len().min(self.done.saturating_add(count));
        let m = 2 * p.n;
        for k in self.done..end {
            let x = &self.past[(self.at + k) % p.blocks.len()];
            let [hl, hr] = &p.blocks[k];
            let [sre, sim] = &mut self.sum;
            for i in 0..m {
                let j = (m - i) & (m - 1);
                let (a, b, c, d) = (x.re[i], x.im[i], x.re[j], x.im[j]);
                // The two channels apart: L = (Z + Z*) / 2, R = (Z - Z*) / 2i.
                let (lr, li) = (0.5 * (a + c), 0.5 * (b - d));
                let (rr, ri) = (0.5 * (b + d), 0.5 * (c - a));
                let (yl, yli) = (lr * hl.re[i] - li * hl.im[i], lr * hl.im[i] + li * hl.re[i]);
                let (yr, yri) = (rr * hr.re[i] - ri * hr.im[i], rr * hr.im[i] + ri * hr.re[i]);
                sre[i] += f64::from(yl - yri);
                sim[i] += f64::from(yli + yr);
            }
        }
        self.done = end;
    }

    /// The sum's second half is the next block's output.
    fn play(&mut self, p: &Part) {
        let [re, im] = &mut self.sum;
        p.fft.run(re, im, true);
        for (out, sum) in self.out.iter_mut().zip([re, im]) {
            for (o, s) in out.iter_mut().zip(&sum[p.n..]) {
                *o = *s as f32;
            }
        }
    }
}

/// A convolver whose kernel can be changed while it plays: the new one fades in over the old.
pub struct Fading {
    now: Option<Convolver>,
    next: Option<Convolver>,
    /// Frames of the fade that are done.
    faded: usize,
    fade: usize,
    buf: [Vec<f32>; 2],
}

impl Fading {
    pub fn new(rate: u32) -> Fading {
        Fading { now: None, next: None, faded: 0, fade: (rate as usize / 50).max(1), buf: Default::default() }
    }
    pub fn is_empty(&self) -> bool {
        self.now.is_none()
    }
    pub fn frames(&self) -> usize {
        self.next.as_ref().or(self.now.as_ref()).map_or(0, Convolver::frames)
    }
    /// `c` takes over; what it replaces is given back, to be dropped where time allows.
    pub fn put(&mut self, c: Convolver) -> Option<Convolver> {
        if self.now.is_none() {
            self.now = Some(c);
            return None;
        }
        let old = self.next.take();
        if let Some(next) = old {
            let before = self.now.replace(next);
            (self.next, self.faded) = (Some(c), 0);
            return before;
        }
        (self.next, self.faded) = (Some(c), 0);
        None
    }
    /// Ends a fade at once.
    pub fn end(&mut self) {
        if let Some(c) = self.next.take() {
            self.now = Some(c);
        }
    }
    pub fn reset(&mut self) {
        self.end();
        if let Some(c) = &mut self.now {
            c.reset();
        }
    }
    /// Convolves in place; silence while there is no kernel.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) -> Option<Convolver> {
        let Some(now) = &mut self.now else {
            left.fill(0.0);
            right.fill(0.0);
            return None;
        };
        let Some(next) = &mut self.next else {
            now.process(left, right);
            return None;
        };
        let [bl, br] = &mut self.buf;
        bl.clear();
        bl.extend_from_slice(left);
        br.clear();
        br.extend_from_slice(right);
        now.process(left, right);
        next.process(bl, br);
        for (i, ((l, r), (a, b))) in left.iter_mut().zip(right).zip(bl.iter().zip(&*br)).enumerate() {
            let k = ((self.faded + i) as f32 / self.fade as f32).min(1.0);
            *l += (a - *l) * k;
            *r += (b - *r) * k;
        }
        self.faded += bl.len();
        if self.faded >= self.fade {
            let next = self.next.take();
            return std::mem::replace(&mut self.now, next);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(n: usize, mut seed: u32) -> Vec<f32> {
        (0..n).map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as i32 as f32 / 2f32.powi(31)
        }).collect()
    }

    #[test]
    fn equals_the_definition_for_every_length_of_kernel_and_block() {
        for frames in [1, 100, 129, 5000, 8192, 8200, 21000] {
            let (hl, hr) = (noise(frames, 1), noise(frames, 2));
            // Few clicks, so that the definition is quick to work out.
            let clicks = [(0, 0.5), (3, -1.0), (200, 0.7), (4095, 0.3), (9000, -0.4)];
            let n = 32000;
            let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
            let (mut wl, mut wr) = (vec![0.0f32; n], vec![0.0f32; n]);
            for (at, v) in clicks {
                (l[at], r[at + 1]) = (v, 0.5 * v);
                for i in 0..frames.min(n - at - 1) {
                    wl[at + i] += v * hl[i];
                    wr[at + 1 + i] += 0.5 * v * hr[i];
                }
            }
            let mut c = Convolver::new(Arc::new(Kernel::new(&hl, &hr)));
            let (mut a, mut k) = (0, 0);
            while a < n {
                let len = [512, 1, 77, 1300, 128][k % 5].min(n - a);
                c.process(&mut l[a..a + len], &mut r[a..a + len]);
                (a, k) = (a + len, k + 1);
            }
            for i in 0..n {
                assert!((l[i] - wl[i]).abs() < 1e-4 && (r[i] - wr[i]).abs() < 1e-4, "{frames} frames, at {i}: {} {}", l[i], wl[i]);
            }
        }
    }

    #[test]
    fn a_new_kernel_fades_in() {
        let one = |g: f32| Convolver::new(Arc::new(Kernel::new(&[g], &[g])));
        let mut f = Fading::new(48000);
        assert!(f.put(one(1.0)).is_none() && f.put(one(0.0)).is_none());
        let (mut l, mut r) = (vec![1.0; 2000], vec![1.0; 2000]);
        f.process(&mut l, &mut r);
        assert!(l[0] == 1.0 && (l[480] - 0.5).abs() < 1e-3 && l[1000] == 0.0);
        assert!(l.windows(2).all(|w| (w[0] - w[1]).abs() < 0.01));
    }
}
