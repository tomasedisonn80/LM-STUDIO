// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A granular pitch shifter for any sound: overlapping windows of the last moments played faster or slower.

use super::parts::{Line, Noise};

const MOST: usize = 24;

#[derive(Clone, Copy, Default)]
struct Grain {
    /// Frames into the grain, and its length; 0 when free.
    at: f32,
    len: f32,
    /// How far behind the present its first frame is.
    back: f32,
}

pub(crate) struct Grains {
    lines: [Line; 2],
    grains: [Grain; MOST],
    until: f32,
    /// The grain started last, and how long ago and at what speed.
    last: Option<Grain>,
    age: f32,
    speed: f32,
    noise: Noise,
}

/// What the grains are like now.
#[derive(Clone, Copy)]
pub(crate) struct Shape {
    pub ratio: f32,
    /// Frames of a grain.
    pub length: f32,
    /// How many overlap.
    pub density: f32,
    /// Randomness of when they start and of what they start on, 0 to 1.
    pub jitter: f32,
    pub random: f32,
}

impl Grains {
    pub fn new(frames: usize) -> Grains {
        Grains { lines: std::array::from_fn(|_| Line::new(frames * 5)), grains: Default::default(), until: 0.0, last: None, age: 0.0, speed: 1.0, noise: Noise::default() }
    }

    /// How much further back a grain is to start, so that its waves fall in with those of the last one.
    fn in_step(&self, back: f32, len: f32) -> f32 {
        let Some(last) = self.last else { return 0.0 };
        let here = last.back - self.age * (self.speed - 1.0);
        if here < 0.0 || self.age > last.len {
            return 0.0;
        }
        let (a, b) = (here.round() as usize, back.round() as usize);
        let mono = |i: usize| self.lines[0].back(i) + self.lines[1].back(i);
        let like = |d: usize| {
            let (mut p, mut e) = (0.0f32, 1e-9f32);
            for k in (0..640).step_by(5) {
                let (x, y) = (mono(a + k), mono(b + d + k));
                p += x * y;
                e += y * y;
            }
            p / e.sqrt()
        };
        // Up to 20 ms of a common rate, first roughly, then to the frame.
        let most = (len / 2.0).min(960.0) as usize;
        let mut best = (like(0), 0);
        for d in (4..most).step_by(4) {
            let l = like(d);
            if l > best.0 * 1.001 + 1e-6 {
                best = (l, d);
            }
        }
        let near = best.1;
        for d in near.saturating_sub(3)..near + 4 {
            let l = like(d);
            if l > best.0 {
                best = (l, d);
            }
        }
        best.1 as f32
    }

    #[inline]
    pub fn next(&mut self, x: [f32; 2], s: &Shape) -> [f32; 2] {
        for (line, x) in self.lines.iter_mut().zip(x) {
            line.write(x);
        }
        self.until -= 1.0;
        if self.until <= 0.0 {
            let len = s.length.max(16.0);
            let any = 0.5 + 0.5 * self.noise.next();
            // A grain that reads faster than time starts far enough back never to overtake it.
            let back = (len * (s.ratio - 1.0)).max(0.0) + s.random * any * len;
            let back = back + if s.random > 0.0 { 0.0 } else { self.in_step(back, len) };
            if let Some(g) = self.grains.iter_mut().find(|g| g.len == 0.0) {
                *g = Grain { at: 0.0, len, back };
                self.last = Some(*g);
                self.age = 0.0;
            }
            self.until += (len / s.density.max(0.5) * (1.0 + s.jitter * self.noise.next())).max(1.0);
        }
        self.age += 1.0;
        self.speed = s.ratio;
        let mut y = [0.0; 2];
        for g in self.grains.iter_mut().filter(|g| g.len > 0.0) {
            let w = 0.5 - 0.5 * (std::f32::consts::TAU * g.at / g.len).cos();
            let back = g.back - g.at * (s.ratio - 1.0);
            y[0] += w * self.lines[0].read(back);
            y[1] += w * self.lines[1].read(back);
            g.at += 1.0;
            if g.at >= g.len {
                g.len = 0.0;
            }
        }
        // Two windows at a time add up to one; more would be louder.
        let level = (2.0 / s.density.max(1.0)).min(1.0).powf(if s.jitter + s.random > 0.05 { 0.75 } else { 1.0 });
        y.map(|y| y * level)
    }
}
