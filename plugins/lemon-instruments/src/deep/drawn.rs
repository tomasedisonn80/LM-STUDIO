// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What is drawn in an editor and kept in an instrument's text: rows of small numbers, one letter each.

/// A letter for each step from 0 to [`TOP`]; none of them is a space or one of the marks between rows.
const LETTERS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz+-";
pub(crate) const TOP: u8 = 63;
/// The middle of a row that goes both ways.
pub(crate) const MIDDLE: u8 = 32;

/// The row as letters, without the ones at its end that are `rest`.
pub(crate) fn letters(row: &[u8], rest: u8) -> String {
    let end = row.iter().rposition(|x| *x != rest).map_or(0, |k| k + 1);
    row[..end].iter().map(|x| char::from(LETTERS[usize::from((*x).min(TOP))])).collect()
}

/// The row letters stand for, filled up with `rest`.
pub(crate) fn row<const N: usize>(text: &str, rest: u8) -> [u8; N] {
    let mut to = [rest; N];
    for (to, c) in to.iter_mut().zip(text.bytes()) {
        *to = LETTERS.iter().position(|l| *l == c).map_or(rest, |k| k as u8);
    }
    to
}

/// A step as a level, 0..1: fine at the quiet end.
pub(crate) fn level(x: u8) -> f32 {
    (f32::from(x.min(TOP)) / f32::from(TOP)).powi(2)
}

/// The step nearest to a level.
pub(crate) fn step(level: f32) -> u8 {
    (level.clamp(0.0, 1.0).sqrt() * f32::from(TOP)).round() as u8
}

/// A step as a share both ways, -1..1.
pub(crate) fn share(x: u8) -> f32 {
    ((f32::from(x) - f32::from(MIDDLE)) / f32::from(TOP - MIDDLE)).max(-1.0)
}

pub(crate) fn share_step(x: f32) -> u8 {
    (f32::from(MIDDLE) + x.clamp(-1.0, 1.0) * f32::from(TOP - MIDDLE)).round() as u8
}

/// The longest time an editor's ruler shows, seconds.
pub(crate) const LONGEST: f32 = 20.0;

/// Where a time is on a ruler that is wider at its start, 0..1, and back.
pub(crate) fn ruler(t: f32) -> f32 {
    (t / LONGEST).clamp(0.0, 1.0).sqrt()
}

pub(crate) fn time(x: f32) -> f32 {
    LONGEST * x.clamp(0.0, 1.0).powi(2)
}

/// The most points of a curve.
pub(crate) const POINTS: usize = 32;

/// The kinds of line between two points; [`Knee::bend`] bends the first five, and sets how often the others turn.
pub(crate) const LINES: [&str; 10] =
    ["Curve", "S curve", "Sine", "S sine", "Hold", "Stairs", "Smooth stairs", "Pulse", "Wave", "Triangle"];

/// How far a line of a kind is from one point to the next at `f` of the way, 0..1.
fn along(kind: u8, f: f32, bend: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let bent = |f: f32| if bend == 0.0 { f } else { f.powf(8f32.powf(bend)) };
    // Both halves of an S bend towards the middle.
    let double = |f: f32| if f < 0.5 { 0.5 * bent(2.0 * f) } else { 1.0 - 0.5 * bent(2.0 - 2.0 * f) };
    // 1 to 32 turns, 6 in the middle.
    let turns = (0.5 * (1.0 + bend) * 32f32.log2()).exp2().round();
    let turn = (f * turns).fract();
    match kind {
        1 => double(f),
        2 => (0.5 * PI * bent(f)).sin(),
        3 => 0.5 - 0.5 * (PI * double(f)).cos(),
        4 => {
            if f < 1.0 {
                0.0
            } else {
                1.0
            }
        }
        5 => ((f * (turns + 1.0)).floor() / turns).min(1.0),
        6 => {
            let x = turn;
            ((f * turns).floor() + x * x * (3.0 - 2.0 * x)) / turns
        }
        7 => {
            if f >= 1.0 || turn >= 0.5 {
                1.0
            } else {
                0.0
            }
        }
        // They end on the point: half a turn is left out.
        8 => 0.5 - 0.5 * (TAU * f * (turns - 0.5)).cos(),
        9 => 1.0 - (2.0 * (f * (turns - 0.5)).fract() - 1.0).abs(),
        _ => bent(f),
    }
}

/// A point of a curve: where, how high (0..1), and how the line to it bends (-1 early, 1 late).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Knee {
    pub x: f32,
    pub y: f32,
    pub bend: f32,
    /// The kind of the line to it, of [`LINES`].
    pub kind: u8,
}

/// A line through points, over seconds or over a range from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Curve {
    /// Rising, one at least.
    pub knees: Vec<Knee>,
    /// The points it goes round between while a note is held; the same one twice: it waits there.
    pub around: Option<(usize, usize)>,
    /// Its seconds are beats.
    pub beats: bool,
}

impl Curve {
    pub fn of(points: &[(f32, f32)]) -> Curve {
        let knees = points.iter().map(|&(x, y)| Knee { x, y, bend: 0.0, kind: 0 }).collect();
        Curve { knees, around: None, beats: false }
    }

    /// `x y bend`, and the line's kind where it is not the first, for each point, `|` between them; before them `loop a b` and `beats`.
    pub fn read(line: &str) -> Option<Curve> {
        let mut parts = line.split('|');
        let mut head = parts.next()?.split_whitespace();
        let (mut around, mut beats) = (None, false);
        while let Some(word) = head.next() {
            match word {
                "beats" => beats = true,
                "loop" => around = Some((head.next()?.parse().ok()?, head.next()?.parse().ok()?)),
                _ => {}
            }
        }
        let mut knees = parts
            .take(POINTS)
            .map(|p| {
                let mut words = p.split_whitespace().map(|w| w.parse::<f32>().ok().filter(|x| x.is_finite()));
                let mut next = || words.next().flatten();
                let (x, y) = (next()?.clamp(0.0, LONGEST), next()?.clamp(0.0, 1.0));
                let bend = next().unwrap_or(0.0).clamp(-1.0, 1.0);
                let kind = next().map_or(0, |k| k.clamp(0.0, LINES.len() as f32 - 1.0) as u8);
                Some(Knee { x, y, bend, kind })
            })
            .collect::<Option<Vec<_>>>()?;
        knees.sort_by(|a, b| a.x.total_cmp(&b.x));
        let last = knees.len().checked_sub(1)?;
        let around = around.map(|(a, b): (usize, usize)| (a.min(b).min(last), a.max(b).min(last)));
        Some(Curve { knees, around, beats })
    }

    pub fn write(&self) -> String {
        let mut out = String::from(if self.beats { "beats" } else { "" });
        if let Some((a, b)) = self.around {
            out.push_str(&format!(" loop {a} {b}"));
        }
        for k in &self.knees {
            out.push_str(&format!("|{:.4} {:.3} {:.2}", k.x, k.y, k.bend));
            if k.kind != 0 {
                out.push_str(&format!(" {}", k.kind));
            }
        }
        out.trim().into()
    }

    pub fn at(&self, x: f32) -> f32 {
        let j = self.knees.partition_point(|k| k.x <= x);
        if j == 0 {
            return self.knees[0].y;
        }
        let a = self.knees[j - 1];
        let Some(b) = self.knees.get(j) else { return a.y };
        let f = ((x - a.x) / (b.x - a.x).max(1e-6)).clamp(0.0, 1.0);
        a.y + (b.y - a.y) * along(b.kind, f, b.bend)
    }

    /// The height `t` seconds into a note that was let go at `gone`.
    pub fn over(&self, t: f32, gone: Option<f32>, tempo: f32) -> f32 {
        let pace = if self.beats { tempo / 60.0 } else { 1.0 };
        let Some((a, b)) = self.around else { return self.at(t * pace) };
        let (a, b) = (self.knees[a].x, self.knees[b].x);
        let held = |t: f32| if t < b || b <= a { t.min(b) } else { a + (t - b).rem_euclid(b - a) };
        self.at(match gone {
            None => held(t * pace),
            // On from where it was let go, past the loop.
            Some(gone) => held(gone * pace) + (t - gone) * pace,
        })
    }

    /// The height at 256 places from 0 to 1.
    pub fn table(&self) -> Table {
        Table(std::array::from_fn(|k| self.at(k as f32 / 255.0)))
    }

    /// The point near a place of the editor, `ruled` over seconds.
    fn near(&self, (x, y): (f32, f32), ruled: bool) -> Option<usize> {
        (0..self.knees.len()).find(|&k| {
            let n = self.knees[k];
            (Self::across(n.x, ruled) - x).abs() < 0.012 && (n.y - y).abs() < 0.07
        })
    }

    fn across(x: f32, ruled: bool) -> f32 {
        if ruled { ruler(x) } else { x }
    }

    /// A stroke on the curve; the point it is about, and whether the curve changed. A drag moves a point, or bends the
    /// line it started on; a right click adds or removes a point.
    pub fn draw_on(&mut self, s: &mut lemon_small_fx::Stroke, ruled: bool) -> Option<(usize, bool)> {
        /// Added to a held number: the line to the point is bent.
        const LINE: usize = 1000;
        let back = |x: f32| if ruled { time(x) } else { x.clamp(0.0, 1.0) };
        let to = (back(s.to.0), s.to.1.clamp(0.0, 1.0));
        let shift = |around: &mut Option<(usize, usize)>, f: &dyn Fn(usize) -> usize| {
            *around = around.map(|(a, b)| (f(a), f(b)));
        };
        if s.first {
            let hit = self.near(s.to, ruled);
            let next = self.knees.partition_point(|k| k.x <= to.0);
            s.held = usize::MAX;
            return match (s.right, hit) {
                (true, Some(k)) if self.knees.len() > 1 => {
                    self.knees.remove(k);
                    let last = self.knees.len() - 1;
                    shift(&mut self.around, &|n| if n > k { n - 1 } else { n }.min(last));
                    Some((k.min(last), true))
                }
                (true, None) if self.knees.len() < POINTS => {
                    self.knees.insert(next, Knee { x: to.0, y: to.1, bend: 0.0, kind: 0 });
                    shift(&mut self.around, &|n| if n >= next { n + 1 } else { n });
                    Some((next, true))
                }
                (false, Some(k)) => {
                    s.held = k;
                    Some((k, false))
                }
                (false, None) if (1..self.knees.len()).contains(&next) => {
                    s.held = LINE + next;
                    Some((next, false))
                }
                _ => None,
            };
        }
        if let Some(k) = s.held.checked_sub(LINE).filter(|k| *k < self.knees.len()) {
            // Up lifts the line, whichever way it goes.
            let turns = self.knees[k].kind > 4;
            let way = if turns {
                2.0
            } else if self.knees[k].y >= self.knees[k - 1].y {
                -2.0
            } else {
                2.0
            };
            let bend = &mut self.knees[k].bend;
            *bend = (*bend + way * (s.to.1 - s.from.1)).clamp(-1.0, 1.0);
            return Some((k, true));
        }
        let k = s.held;
        if k >= self.knees.len() {
            return None;
        }
        let low = if k == 0 { 0.0 } else { self.knees[k - 1].x };
        let high = self.knees.get(k + 1).map_or(back(1.0), |n| n.x);
        (self.knees[k].x, self.knees[k].y) = (to.0.clamp(low, high.max(low)), to.1);
        Some((k, true))
    }

    pub fn paint(&self, c: &mut os_ui::Canvas, r: os_ui::Rect, ruled: bool, chosen: usize) {
        use os_ui::Rect;
        let (lemon, white) = (os_theme::design::lemon::MAIN, os_theme::Color::rgb(0xffffff));
        let (right, bottom) = (r.x + r.w, r.y + r.h);
        for k in 1..8 {
            let x = r.x + r.w * k as f32 / 8.0;
            if !ruled {
                c.fill_rect(Rect::span(x, x + 1.0, r.y, bottom), white.with_alpha(18));
            }
        }
        for t in [0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 7.0, 10.0, 15.0].into_iter().filter(|_| ruled) {
            let x = r.x + r.w * ruler(t);
            c.fill_rect(
                Rect::span(x, x + 1.0, r.y, bottom),
                white.with_alpha(if t == 1.0 || t == 10.0 { 40 } else { 18 }),
            );
        }
        let middle = r.y + r.h / 2.0;
        c.fill_rect(Rect::span(r.x, right, middle, middle + 1.0), white.with_alpha(40));
        if let Some((a, b)) = self.around.filter(|_| ruled) {
            let [a, b] = [a, b].map(|k| r.x + r.w * ruler(self.knees[k].x));
            c.fill_rect(Rect::span(a, b.max(a + 2.0), r.y, bottom), lemon.with_alpha(28));
        }
        let steps = (r.w / 2.0) as usize;
        let line: Vec<(f32, f32)> = (0..=steps)
            .map(|k| k as f32 / steps as f32)
            .map(|x| (r.x + r.w * x, r.y + r.h * (1.0 - self.at(if ruled { time(x) } else { x }))))
            .collect();
        c.polyline(&line, 1.5, white.with_alpha(170));
        for (n, k) in self.knees.iter().enumerate() {
            let (x, y) = (r.x + r.w * Self::across(k.x, ruled), r.y + r.h * (1.0 - k.y));
            let col = if n == chosen { lemon } else { white.with_alpha(190) };
            let (x0, x1) = ((x - 4.0).max(r.x), (x + 4.0).min(right));
            c.fill_rect(Rect::span(x0, x1, (y - 4.0).max(r.y), (y + 4.0).min(bottom)), col);
        }
    }
}

/// A curve from 0 to 1, quick to read.
pub(crate) struct Table([f32; 256]);

impl Table {
    pub fn at(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0) * 255.0;
        let i = (x as usize).min(254);
        self.0[i] + (self.0[i + 1] - self.0[i]) * (x - i as f32)
    }
}

/// The `index`-th way to order `N` things; 0 leaves them as they are.
pub(crate) fn order<const N: usize>(index: i32) -> [usize; N] {
    let (mut index, mut used) = (index.max(0) as usize, [false; N]);
    std::array::from_fn(|k| {
        let ways: usize = (1..N - k).product();
        let at = (index / ways).min(N - k - 1);
        index %= ways;
        let n = (0..N).filter(|n| !used[*n]).nth(at).unwrap_or(0);
        used[n] = true;
        n
    })
}

/// How many ways there are, less one.
pub(crate) const fn orders(n: i32) -> i32 {
    let (mut all, mut k) = (1, 2);
    while k <= n {
        all *= k;
        k += 1;
    }
    all - 1
}

/// The number [`order`] makes this order of.
pub(crate) fn order_index<const N: usize>(order: &[usize; N]) -> i32 {
    (0..N).fold(0, |sum, k| {
        let below = order[k + 1..].iter().filter(|x| **x < order[k]).count();
        sum + below * (1..N - k).product::<usize>()
    }) as i32
}

/// A list whose order can be changed, the first at the top.
pub(crate) fn paint_order<const N: usize>(
    c: &mut os_ui::Canvas,
    r: os_ui::Rect,
    names: &[&str; N],
    index: i32,
    mouse: Option<(f32, f32)>,
) {
    const FONT: os_ui::Font = os_ui::Font::new(10).bold();
    let (h, over) = (r.h / N as f32, mouse.map(|m| ((1.0 - m.1) * N as f32) as usize));
    let lh = c.line_height(FONT);
    for (k, n) in order::<N>(index).into_iter().enumerate() {
        let y = r.y + h * k as f32;
        let at = (y + (h - lh) / 2.0).round();
        let white = os_theme::Color::rgb(0xffffff);
        if over == Some(k) {
            c.fill_rect(os_ui::Rect::new(r.x + 1.0, y + 1.0, r.w - 2.0, h - 2.0), white.with_alpha(20));
        }
        c.text(FONT, r.x + 8.0, at, os_theme::design::lemon::MAIN, &(k + 1).to_string());
        c.text(FONT, r.x + 24.0, at, white.with_alpha(210), os_ui::lang::t(names[n]));
    }
}

/// A click moves an entry down, a right click up; the new number.
pub(crate) fn edit_order<const N: usize>(index: i32, s: &lemon_small_fx::Stroke) -> Option<i32> {
    let at = ((1.0 - s.to.1) * N as f32) as usize;
    let other = if s.right { at.checked_sub(1)? } else { at + 1 };
    if !s.first || at >= N || other >= N {
        return None;
    }
    let mut all = order::<N>(index);
    all.swap(at, other);
    Some(order_index(&all))
}

/// The state with some of the settings changed.
pub(crate) fn with_values(raw: &[u8], count: usize, set: &[(usize, i32)]) -> Option<Vec<u8>> {
    let mut block = crate::state::Block::read(raw, count)?;
    for &(k, v) in set {
        block.values[k] = v;
    }
    Some(block.to_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_loops_while_held_and_goes_on_after() {
        let line = "beats loop 1 2|0 0|1 1|3 0.5 0.5|4 0";
        let c = Curve::read(line).unwrap();
        assert_eq!(Curve::read(&c.write()).unwrap(), c);
        assert!(Curve::read("").is_none() && Curve::read("|x").is_none());
        let c = Curve { beats: false, ..Curve::of(&[(0.0, 0.0), (1.0, 1.0), (3.0, 0.5), (4.0, 0.0)]) };
        let c = Curve { around: Some((1, 2)), ..c };
        assert_eq!([0.5, 2.0, 4.0, 5.0].map(|t| c.over(t, None, 60.0)), [0.5, 0.75, 0.75, 1.0]);
        // Let go in the middle of the loop: from there to the end.
        assert_eq!([c.over(5.0, Some(4.0), 60.0), c.over(9.0, Some(4.0), 60.0)], [0.5, 0.0]);
        let wait = Curve { around: Some((1, 1)), ..c.clone() };
        assert_eq!([wait.over(9.0, None, 60.0), wait.over(11.0, Some(9.0), 60.0)], [1.0, 0.5]);
        let fast = Curve { beats: true, around: None, ..c.clone() };
        assert_eq!(fast.over(0.25, None, 120.0), 0.5);
        assert!((c.table().at(0.5) - 0.5).abs() < 0.01);
    }

    #[test]
    fn every_line_goes_from_point_to_point() {
        for kind in 0..LINES.len() as u8 {
            for bend in [-1.0, -0.4, 0.0, 0.5, 1.0] {
                let ends = [0.0, 1.0].map(|f| along(kind, f, bend));
                assert!(ends[0].abs() < 1e-4 && (ends[1] - 1.0).abs() < 1e-4, "{kind} {bend}: {ends:?}");
                assert!((0..=100).all(|k| (-1e-4..1.0001).contains(&along(kind, k as f32 / 100.0, bend))), "{kind}");
            }
        }
        let c = Curve::read("|0 0 0|1 1 0.5 5").unwrap();
        assert_eq!((c.knees[1].kind, Curve::read(&c.write()).unwrap()), (5, c.clone()));
    }

    #[test]
    fn every_order_has_its_number() {
        assert_eq!((order::<4>(0), orders(4)), ([0, 1, 2, 3], 23));
        assert!((0..24).all(|k| order_index(&order::<4>(k)) == k));
        let click = |y, right| lemon_small_fx::Stroke { to: (0.5, y), first: true, right, ..Default::default() };
        assert_eq!(edit_order::<4>(0, &click(0.9, false)).map(order), Some([1, 0, 2, 3]));
        assert_eq!(edit_order::<4>(0, &click(0.1, true)).map(order), Some([0, 1, 3, 2]));
        assert!(edit_order::<4>(0, &click(0.1, false)).is_none() && edit_order::<4>(0, &click(0.9, true)).is_none());
    }

    #[test]
    fn a_curve_is_drawn_on() {
        let mut c = Curve::of(&[(0.0, 0.0), (1.0, 1.0)]);
        let mut s = lemon_small_fx::Stroke {
            from: (0.5, 0.2),
            to: (0.5, 0.2),
            first: true,
            right: true,
            held: 0,
            ..Default::default()
        };
        assert_eq!(c.draw_on(&mut s, false), Some((1, true)));
        assert_eq!((c.knees.len(), c.at(0.5)), (3, 0.2));
        (s.first, s.right) = (true, false);
        assert_eq!(c.draw_on(&mut s, false), Some((1, false)));
        (s.first, s.to) = (false, (2.0, 0.6));
        c.draw_on(&mut s, false);
        assert_eq!((c.knees[1].x, c.knees[1].y), (1.0, 0.6));
        // A drag up on the first line lifts it.
        c.knees[1].x = 0.6;
        s = lemon_small_fx::Stroke {
            from: (0.3, 0.9),
            to: (0.3, 0.9),
            first: true,
            right: false,
            held: 0,
            ..Default::default()
        };
        c.draw_on(&mut s, false);
        (s.first, s.to) = (false, (0.3, 1.0));
        c.draw_on(&mut s, false);
        assert!(c.at(0.3) > 0.35, "{}", c.at(0.3));
    }

    #[test]
    fn rows_come_back() {
        let mut x = [0u8; 70];
        x.iter_mut().take(64).enumerate().for_each(|(k, x)| *x = k as u8);
        assert_eq!(row::<70>(&letters(&x, 0), 0), x);
        assert_eq!((letters(&[0; 9], 0), letters(&[MIDDLE, 63], MIDDLE)), (String::new(), "W-".into()));
        assert!((0..64).all(|k| step(level(k)) == k && share_step(share(k.max(1))) == k.max(1)));
        assert_eq!((share(MIDDLE), share(TOP), share(0)), (0.0, 1.0, -1.0));
        assert!((time(ruler(3.0)) - 3.0).abs() < 1e-3);
    }
}
