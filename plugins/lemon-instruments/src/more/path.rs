// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What a key of [`super::traveler`] does with the sample: where its hand moves and how loud, two curves through any
//! number of points, and how a patch is written as a line of text.

use std::f32::consts::{FRAC_PI_2, PI};
use std::fmt::Write;

/// How a curve goes from a point to the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bow {
    HalfCosine,
    Line,
    /// By its two handles; `true`: locked, so the handles either side of a point stay opposite each other.
    Bezier(bool),
    Tension,
    QuarterSine,
    QuarterCosine,
}

pub const BOWS: [(Bow, &str); 7] = [
    (Bow::HalfCosine, "Half cosine"),
    (Bow::Line, "Line"),
    (Bow::Bezier(false), "Bezier"),
    (Bow::Bezier(true), "Bezier, locked"),
    (Bow::Tension, "Tension"),
    (Bow::QuarterSine, "Quarter sine"),
    (Bow::QuarterCosine, "Quarter cosine"),
];

/// A point of a curve, and the way to the next one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
    pub bow: Bow,
    /// -1..1.
    pub tension: f32,
    /// The Bezier's handles: a share of the way across, and a height.
    pub hands: [(f32, f32); 2],
}

impl Point {
    pub fn new(x: f32, y: f32, bow: Bow) -> Point {
        Point { x, y, bow, tension: 0.5, hands: [(1.0 / 3.0, y), (2.0 / 3.0, y)] }
    }
}

/// The steps a curve is worked out in for playing.
pub const FINE: usize = 4096;
/// The most points a curve takes.
pub const MOST: usize = 128;
/// The parts of the phrase that can be muted.
pub const MUTES: usize = 64;

/// The height of a curve at `x` (0..1).
pub fn height(points: &[Point], x: f32) -> f32 {
    let k = points.partition_point(|p| p.x <= x);
    let (Some(a), Some(b)) = (points.get(k.wrapping_sub(1)), points.get(k)) else {
        return points.get(k.min(points.len().saturating_sub(1))).map_or(0.0, |p| p.y);
    };
    let t = (x - a.x) / (b.x - a.x).max(1e-6);
    let share = match a.bow {
        Bow::HalfCosine => 0.5 - 0.5 * (PI * t).cos(),
        Bow::Line => t,
        Bow::Tension => t.powf(4f32.powf(a.tension)),
        Bow::QuarterSine => (FRAC_PI_2 * t).sin(),
        Bow::QuarterCosine => 1.0 - (FRAC_PI_2 * t).cos(),
        Bow::Bezier(_) => {
            // The handles stay between their points, so the curve never turns back: halving finds the place.
            let cubic = |p: [f32; 4], s: f32| {
                let r = 1.0 - s;
                r * r * r * p[0] + 3.0 * r * r * s * p[1] + 3.0 * r * s * s * p[2] + s * s * s * p[3]
            };
            let (mut low, mut high) = (0.0, 1.0);
            for _ in 0..20 {
                let s = 0.5 * (low + high);
                if cubic([0.0, a.hands[0].0, a.hands[1].0, 1.0], s) < t { low = s } else { high = s }
            }
            return cubic([a.y, a.hands[0].1, a.hands[1].1, b.y], 0.5 * (low + high)).clamp(0.0, 1.0);
        }
    };
    a.y + (b.y - a.y) * share
}

/// A key's patch.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The part of the sample it moves over, shares of it.
    pub start: f32,
    pub end: f32,
    /// Whether the phrase lasts `steps`, or as long as the part plays at `percent` of its speed.
    pub tempo: bool,
    pub steps: f32,
    pub percent: f32,
    /// Shares of the longest fade.
    pub attack: f32,
    pub release: f32,
    /// A bit for each muted part.
    pub mute: u64,
    pub path: Vec<Point>,
    pub volume: Vec<Point>,
}

impl Patch {
    /// The patch as text: seven numbers, the mutes, and the two curves' points.
    pub fn line(&self) -> String {
        let k = |x: f32| (x * 1000.0).round() as i32;
        let mut s = format!(
            "{} {} {} {} {} {} {} {:x}",
            k(self.start),
            k(self.end),
            i32::from(self.tempo),
            k(self.steps),
            k(self.percent),
            k(self.attack),
            k(self.release),
            self.mute
        );
        for curve in [&self.path, &self.volume] {
            s.push_str(" |");
            for p in curve {
                let bow = BOWS.iter().position(|b| b.0 == p.bow).unwrap_or(0);
                let _ = write!(s, " {},{},{bow}", k(p.x), k(p.y));
                match p.bow {
                    Bow::Tension => _ = write!(s, ",{}", k(p.tension)),
                    Bow::Bezier(_) => {
                        let [a, b] = p.hands;
                        _ = write!(s, ",{},{},{},{}", k(a.0), k(a.1), k(b.0), k(b.1));
                    }
                    _ => {}
                }
            }
        }
        s
    }

    pub fn read(line: &str) -> Option<Patch> {
        let mut parts = line.split('|');
        let head: Vec<&str> = parts.next()?.split_whitespace().collect();
        let [start, end, tempo, steps, percent, attack, release, mute] = head[..] else { return None };
        let k = |s: &str| s.parse::<i32>().ok().map(|x| x as f32 / 1000.0);
        let unit = |s: &str| Some(k(s)?.clamp(0.0, 1.0));
        let mut curve = || -> Option<Vec<Point>> {
            let mut out: Vec<Point> = Vec::new();
            for p in parts.next()?.split_whitespace().take(MOST) {
                let n: Vec<&str> = p.split(',').collect();
                let bow = BOWS.get(n.get(2)?.parse::<usize>().ok()?)?.0;
                let mut p = Point::new(unit(n[0])?, unit(n[1])?, bow);
                match (bow, &n[3..]) {
                    (Bow::Tension, [t]) => p.tension = k(t)?.clamp(-1.0, 1.0),
                    (Bow::Bezier(_), [a, b, c, d]) => p.hands = [(unit(a)?, unit(b)?), (unit(c)?, unit(d)?)],
                    _ => {}
                }
                out.push(p);
            }
            let whole = out.len() >= 2 && out[0].x == 0.0 && out[out.len() - 1].x == 1.0 && out.is_sorted_by(|a, b| a.x <= b.x);
            whole.then_some(out)
        };
        Some(Patch {
            start: unit(start)?,
            end: unit(end)?,
            tempo: tempo != "0",
            steps: k(steps)?.clamp(STEPS.0, STEPS.1),
            percent: k(percent)?.clamp(PERCENT.0, PERCENT.1),
            attack: unit(attack)?,
            release: unit(release)?,
            mute: u64::from_str_radix(mute, 16).ok()?,
            path: curve()?,
            volume: curve()?,
        })
    }
}

/// How long a phrase is, in steps, and how fast one plays, as a share of the sample's speed.
pub const STEPS: (f32, f32) = (0.5, 64.0);
pub const PERCENT: (f32, f32) = (0.05, 8.0);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_curve_goes_from_point_to_point() {
        for (bow, name) in BOWS {
            let mut a = Point::new(0.0, 0.2, bow);
            a.hands = [(0.5, 0.2), (0.5, 0.9)];
            let c = [a, Point::new(0.5, 0.9, Bow::Line), Point::new(1.0, 0.0, Bow::Line)];
            assert!((height(&c, 0.0) - 0.2).abs() < 1e-3 && (height(&c, 0.4999) - 0.9).abs() < 2e-2, "{name}");
            assert!((height(&c, 0.75) - 0.45).abs() < 1e-3 && height(&c, 1.0) == 0.0);
            let rises = (0..50).all(|k| height(&c, k as f32 * 0.01) <= height(&c, (k + 1) as f32 * 0.01 - 1e-5) + 1e-4);
            assert!(rises, "{name}");
        }
    }

    #[test]
    fn a_patch_is_a_line_of_text() {
        let mut p = Point::new(0.25, 0.5, Bow::Bezier(true));
        p.hands = [(0.1, 0.9), (0.8, 0.05)];
        let mut q = Point::new(0.5, 0.125, Bow::Tension);
        q.tension = -0.75;
        let ends = [Point::new(0.0, 0.0, Bow::HalfCosine), Point::new(1.0, 1.0, Bow::Line)];
        let patch = Patch {
            start: 0.1,
            end: 0.9,
            tempo: false,
            steps: 4.5,
            percent: 1.25,
            attack: 0.06,
            release: 0.2,
            mute: 1 << 63 | 5,
            path: vec![ends[0], p, q, ends[1]],
            volume: ends.to_vec(),
        };
        assert_eq!(Patch::read(&patch.line()), Some(patch.clone()));
        // Whatever is cut off or mixed up gives a patch that can be played, or none.
        let line = patch.line();
        for n in 0..line.len() {
            if let Some(p) = Patch::read(&line[..n]) {
                assert!(p.path.len() >= 2 && p.volume.len() >= 2);
            }
        }
        assert_eq!(Patch::read(&line.replace("250,500", "1000,500").replace("500,125", "100,0")), None);
    }
}
