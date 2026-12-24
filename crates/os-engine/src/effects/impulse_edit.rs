// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What Lemon Convolver's impulse editor does to an impulse before it is played: the part that is kept, and envelopes
//! for its volume, side and width. The file stays as it is.

/// A place along the impulse (0 to 1) and a value (0 to 1, the middle changing nothing). `bend` (-1 to 1) is how the
/// line to the next point curves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub bend: f32,
}

pub const VOLUME: usize = 0;
pub const PAN: usize = 1;
pub const WIDTH: usize = 2;
pub const ENVELOPES: usize = 3;
/// The most points an envelope has.
pub const MOST: usize = 64;
/// The shortest part of the impulse that can be kept.
pub const SHORTEST: f32 = 0.001;

#[derive(Clone, Debug, PartialEq)]
pub struct Edits {
    /// The part that is played.
    pub from: f32,
    pub to: f32,
    /// The envelope the editor shows.
    pub shown: usize,
    pub envelopes: [Vec<Point>; ENVELOPES],
}

impl Default for Edits {
    fn default() -> Self {
        Edits { from: 0.0, to: 1.0, shown: VOLUME, envelopes: Default::default() }
    }
}

impl Edits {
    /// Reads [`Self::to_bytes`]; what breaks off or makes no sense changes nothing.
    pub fn read(b: &[u8]) -> Edits {
        let mut e = Edits::default();
        let mut at = 0;
        let mut next = || {
            let x = b.get(at..at + 4).map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]])).filter(|x| x.is_finite());
            at += 4;
            x
        };
        let (Some(from), Some(to), Some(shown)) = (next(), next(), next()) else { return e };
        if from >= 0.0 && to <= 1.0 && to - from >= 0.5 * SHORTEST {
            (e.from, e.to) = (from, to);
        }
        e.shown = (shown.max(0.0) as usize).min(ENVELOPES - 1);
        for points in &mut e.envelopes {
            let Some(n) = next() else { break };
            for _ in 0..(n.max(0.0) as usize).min(MOST) {
                let (Some(x), Some(y), Some(bend)) = (next(), next(), next()) else { break };
                points.push(Point { x: x.clamp(0.0, 1.0), y: y.clamp(0.0, 1.0), bend: bend.clamp(-1.0, 1.0) });
            }
            points.sort_by(|a, b| a.x.total_cmp(&b.x));
        }
        e
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut x = vec![self.from, self.to, self.shown as f32];
        for points in &self.envelopes {
            x.push(points.len().min(MOST) as f32);
            x.extend(points.iter().take(MOST).flat_map(|p| [p.x, p.y, p.bend]));
        }
        x.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// Whether the impulse sounds as it is.
    pub fn is_plain(&self) -> bool {
        self.from <= 0.0 && self.to >= 1.0 && self.envelopes.iter().flatten().all(|p| p.y == 0.5)
    }

    /// The impulse with the edits; `total` is how many frames the whole of it has when `x` holds only the first ones.
    pub fn applied(&self, mut x: [Vec<f32>; 2], total: usize, rate: u32) -> [Vec<f32>; 2] {
        if self.is_plain() || total == 0 {
            return x;
        }
        let n = x[0].len().min(x[1].len());
        let [volume, pan, width] = &self.envelopes;
        let (a, b) = x.split_at_mut(1);
        for (i, (l, r)) in a[0].iter_mut().zip(&mut b[0]).enumerate() {
            let at = i as f32 / total as f32;
            let (g, p, w) = (2.0 * value(volume, at), 2.0 * value(pan, at) - 1.0, 2.0 * value(width, at) - 1.0);
            let (mid, side) = (0.5 * (*l + *r) * (1.0 - w).min(1.0), 0.5 * (*l - *r) * (1.0 + w));
            *l = (mid + side) * g * (1.0 - p).min(1.0);
            *r = (mid - side) * g * (1.0 + p).min(1.0);
        }
        let place = |share: f32| ((f64::from(share) * total as f64).round() as usize).min(n);
        let (from, to) = (place(self.from), place(self.to));
        // Cut before its end, it fades out over 5 ms.
        let fade = (rate as usize / 200).min(to - from);
        for c in &mut x {
            c.truncate(to);
            if self.to < 1.0 {
                for (i, v) in c.iter_mut().rev().take(fade).enumerate() {
                    *v *= i as f32 / fade as f32;
                }
            }
            c.drain(..from);
        }
        x
    }
}

/// An envelope's value at a place: that of its first and last point outside of them, the middle without any.
pub fn value(points: &[Point], x: f32) -> f32 {
    let k = points.partition_point(|p| p.x <= x);
    match (k.checked_sub(1).map(|k| points[k]), points.get(k)) {
        (None, None) => 0.5,
        (Some(p), None) => p.y,
        (None, Some(p)) => p.y,
        (Some(a), Some(b)) => {
            let t = (x - a.x) / (b.x - a.x).max(1e-9);
            a.y + (b.y - a.y) * if a.bend == 0.0 { t } else { t.powf(BENT.powf(a.bend)) }
        }
    }
}

const BENT: f32 = 16.0;

/// The bend with which the line from `a` to `b` has the value `y` halfway.
pub fn bend_through(a: f32, b: f32, y: f32) -> f32 {
    if (b - a).abs() < 1e-6 {
        return 0.0;
    }
    let share = ((y - a) / (b - a)).clamp(1e-5, 1.0 - 1e-5);
    ((share.ln() / 0.5f32.ln()).ln() / BENT.ln()).clamp(-1.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Point {
        Point { x, y, bend: 0.0 }
    }

    #[test]
    fn edits_read_back_and_broken_ones_change_nothing() {
        let mut e = Edits { from: 0.25, to: 0.75, shown: PAN, ..Default::default() };
        e.envelopes[WIDTH] = vec![point(0.1, 0.2), Point { x: 0.5, y: 1.0, bend: -0.5 }];
        let b = e.to_bytes();
        assert_eq!(Edits::read(&b), e);
        assert_eq!(Edits::read(&[]), Edits::default());
        assert_eq!(Edits::read(&[255; 200]), Edits::default());
        assert_eq!(Edits::read(&b[..b.len() - 3]).envelopes[WIDTH].len(), 1);
    }

    #[test]
    fn a_bent_line_goes_through_its_handle() {
        for (a, b, y) in [(0.0, 1.0, 0.8), (1.0, 0.0, 0.8), (0.2, 0.6, 0.3)] {
            let points = [Point { x: 0.0, y: a, bend: bend_through(a, b, y) }, point(1.0, b)];
            assert!((value(&points, 0.5) - y).abs() < 1e-3, "{a} {b} {y}");
        }
    }

    #[test]
    fn the_part_kept_and_the_envelopes_are_heard() {
        let ones = || [vec![1.0f32; 48000], vec![1.0; 48000]];
        let mut e = Edits { from: 0.25, to: 0.5, ..Default::default() };
        let x = e.applied(ones(), 48000, 48000);
        assert!(x[0].len() == 12000 && x[0][0] == 1.0 && x[0][11000] == 1.0 && x[0][11999] == 0.0);
        e = Edits::default();
        e.envelopes[VOLUME] = vec![point(0.0, 0.5), point(1.0, 0.0)];
        e.envelopes[PAN] = vec![point(0.0, 1.0)];
        let x = e.applied(ones(), 48000, 48000);
        assert!(x[0].iter().all(|&v| v == 0.0) && (x[1][24000] - 0.5).abs() < 1e-3 && x[1][47999] < 1e-3);
        // Fully apart, nothing the sides share is left; the start of a longer sound gets the start of the envelope.
        e = Edits::default();
        e.envelopes[WIDTH] = vec![point(0.0, 1.0)];
        assert!(e.applied(ones(), 48000, 48000)[0].iter().all(|&v| v == 0.0));
        e = Edits::default();
        e.envelopes[VOLUME] = vec![point(0.0, 0.5), point(1.0, 0.0)];
        assert!((e.applied(ones(), 96000, 48000)[0][47999] - 0.5).abs() < 1e-3);
    }
}
