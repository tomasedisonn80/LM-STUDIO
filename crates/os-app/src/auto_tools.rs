// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The tools of an automation clip's curve: Flip vertically, Normalize levels, Scale levels, Decimate points, Filter,
//! Smooth up, Smooth up abrupt changes, Turn all points smooth, Create sequence and Analyze audio file. The ones with
//! settings open as a sheet (`crate::sheet`) that shows the curve before and after; each result is one undo step.
// FL Studio manual: "Automation clips" (Options menu), "Envelope Filter Tool", "Smooth up", "Envelope Sequencer"

use std::path::Path;

use os_model::curve::value_at;
use os_model::{AutoMode, AutoPoint};

use crate::app::{App, State};
use crate::dialog::Then;
use crate::playlist::{Cmd, PItem};
use crate::sheet::{Preview, Purpose, Row, Sheet, Unit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Flip,
    Normalize,
    Scale,
    Decimate,
    Filter,
    SmoothUp,
    Abrupt,
    AllSmooth,
    Sequence,
    Analyze,
}

/// A sheet's work: the tool, the automation clip channel and its points as they were.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    pub tool: Tool,
    pub channel: u16,
    pub points: Vec<AutoPoint>,
}

/// The menu's entries, on the curve of automation clip channel `ch`.
pub fn menu(ch: u16) -> PItem {
    let it = |label: &'static str, t: Tool| PItem::new(label, Cmd::AutoTool(t, ch));
    PItem::sub(
        "Curve",
        vec![
            it("Flip vertically", Tool::Flip),
            it("Scale levels...", Tool::Scale),
            it("Normalize levels", Tool::Normalize),
            PItem::sep(),
            it("Decimate points...", Tool::Decimate),
            it("Filter...", Tool::Filter),
            it("Smooth up...", Tool::SmoothUp),
            it("Smooth up abrupt changes", Tool::Abrupt),
            it("Turn all points smooth", Tool::AllSmooth),
            PItem::sep(),
            it("Create sequence...", Tool::Sequence),
            it("Analyze audio file...", Tool::Analyze),
        ],
    )
}

pub const STEPS: usize = 16;
const IMPULSES: [&str; 5] = ["Bell", "Triangle", "Box", "Ramp up", "Ramp down"];
/// Samples per beat a curve is worked on at, and the most samples of one.
const RATE: f64 = 48.0;
const MOST: usize = 200_000;

pub fn run(app: &mut App, tool: Tool, channel: u16) -> Option<String> {
    let points = app.state.session.project.automation(channel)?.points.clone();
    if points.is_empty() {
        return Some("The automation clip has no points".into());
    }
    let work = Work { tool, channel, points };
    let p = &work.points;
    let beat = |key, label, hint, v, max| Row::slider(key, label, hint, v, 0.0, max, Unit::Beats);
    let density = || Row::percent("keep", "Decimation", "Fewer points to the right; the curve follows less closely", 0.1);
    let offset = || Row::slider("offset", "Offset", "Moves the result earlier or later", 0.0, -1.0, 1.0, Unit::Beats);
    let (title, rows) = match tool {
        Tool::Flip => return put(&mut app.state, channel, flipped(p)),
        Tool::Normalize => return put(&mut app.state, channel, normalized(p)),
        Tool::Abrupt => return put(&mut app.state, channel, smooth_up(p, &Smooth::ABRUPT)),
        Tool::AllSmooth => return put(&mut app.state, channel, all_smooth(p)),
        Tool::Analyze => {
            let dlg = crate::filedlg::FileDlg::new(crate::filedlg::Mode::Open, "Analyze audio file", "audio", Then::AnalyzeAudio(channel))
                .filter("Audio", &["wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "wv", "rx2", "rex", "rcy", "ds"]);
            app.file_dialog(dlg);
            return None;
        }
        Tool::Scale => (
            "Scale levels",
            vec![
                Row::slider("mul", "Multiply", "Scales the levels away from or toward the center", 1.0, -2.0, 2.0, Unit::Times),
                Row::percent("center", "Center", "The level that stays where it is", 0.5),
                Row::slider("add", "Offset", "Raises or lowers every level", 0.0, -1.0, 1.0, Unit::Signed),
            ],
        ),
        Tool::Decimate => ("Decimate points", vec![density()]),
        Tool::Filter => (
            "Filter",
            vec![
                beat("width", "Width", "How much of the curve around each moment is averaged", 0.5, 4.0),
                Row::choice("impulse", "Impulse", "The weight of what is around each moment", IMPULSES, 0),
                offset(),
                density(),
            ],
        ),
        Tool::SmoothUp => (
            "Smooth up",
            vec![
                beat("attack", "Attack", "How slowly the curve rises", 0.25, 4.0),
                Row::percent("attack_slope", "Attack slope", "Left: rises fast, then slows down. Right: rises evenly", 0.0),
                beat("release", "Release", "How slowly the curve falls", 0.25, 4.0),
                Row::percent("release_slope", "Release slope", "Left: falls fast, then slows down. Right: falls evenly", 0.0),
                Row::check("link", "Link", "The release follows the attack", false),
                offset(),
                density(),
            ],
        ),
        Tool::Sequence => (
            "Create sequence",
            vec![
                Row::cells("steps", "Steps", "Off, a step, a step without gate, or merged with the next one", &["", "•", "—", ">"], vec![1; STEPS]),
                Row::bars("level", "Attack level", "The level each step reaches", vec![1.0; STEPS]),
                Row::bars("hold", "Sustain level", "The part of its level each step falls to", vec![1.0; STEPS]),
                Row::choice("mode", "Mode", "Ping-pong plays every other round backwards", ["Normal", "Ping-pong"], 0),
                Row::slider("time", "Time mul", "The length of a step, in quarters of a beat", 1.0, 0.25, 8.0, Unit::Times),
                Row::percent("swing", "Swing", "Every second step comes later", 0.0),
                Row::percent("attack", "Attack", "How much of a step it takes to rise", 0.0),
                Row::percent("decay", "Decay", "How much of a step it takes to fall to its sustain level", 0.25),
                Row::percent("sustain", "Sustain", "Scales every step's sustain level", 1.0),
                Row::percent("gate", "Gate", "How much of a step sounds", 0.5),
            ],
        ),
    };
    let mut sheet = Sheet::single(title, Purpose::Automation(work), rows);
    sheet.random = tool == Tool::Sequence;
    app.open_sheet(sheet);
    None
}

/// Puts `points` on the clip as one step; a message when that did not work or changed nothing.
pub fn put(s: &mut State, ch: u16, points: Vec<AutoPoint>) -> Option<String> {
    crate::playlist::auto_begin(s, ch, "Automation curve");
    crate::edit::playlist::put_points(&mut s.session, ch, points);
    let n = s.session.project.automation(ch).map_or(0, |a| a.points.len());
    if crate::playlist::auto_commit(s) { s.message.take().or_else(|| Some(format!("Automation curve: {n} points"))) } else { Some("The curve is already like that".into()) }
}

/// The chosen file's loudness becomes the curve of channel `ch`, at the project's tempo.
pub fn analyze(app: &mut App, ch: u16, file: &Path) -> Option<String> {
    let sample = match os_engine::sample::load(file) {
        Ok(s) => s,
        Err(e) => return Some(format!("{} could not be read: {e}", file.display())),
    };
    let (l, r) = sample.to_stereo_f32();
    let points = loudness(&l, &r, f64::from(sample.rate), app.state.tempo());
    if points.is_empty() {
        return Some("The file holds no sound".into());
    }
    put(&mut app.state, ch, points)
}

/// The curve sheet `s` makes of `w`'s points.
pub fn result(s: &Sheet, w: &Work) -> Vec<AutoPoint> {
    let keep = s.num("keep");
    match w.tool {
        Tool::Scale => scaled(&w.points, s.num("mul"), s.num("center"), s.num("add")),
        Tool::Decimate => decimated(&w.points, keep),
        Tool::Filter => filtered(&w.points, s.num("width"), s.pick("impulse"), s.num("offset"), keep),
        Tool::SmoothUp => {
            let (attack, attack_slope) = (s.num("attack"), s.num("attack_slope"));
            let link = s.check("link");
            let release = if link { attack } else { s.num("release") };
            let release_slope = if link { attack_slope } else { s.num("release_slope") };
            smooth_up(&w.points, &Smooth { attack, attack_slope, release, release_slope, offset: s.num("offset"), keep })
        }
        Tool::Sequence => {
            let at = |v: &[f32], k: usize| v.get(k).map_or(1.0, |&v| f64::from(v));
            let steps = (0..STEPS)
                .map(|k| Step { state: s.cells("steps").get(k).copied().unwrap_or(0), level: at(s.bars("level"), k), hold: at(s.bars("hold"), k) })
                .collect();
            sequence(&w.points, &Sequence {
                steps,
                ping_pong: s.pick("mode") == 1,
                step: s.num("time") * 0.25,
                swing: s.num("swing"),
                attack: s.num("attack"),
                decay: s.num("decay"),
                sustain: s.num("sustain"),
                gate: s.num("gate"),
            })
        }
        Tool::Flip | Tool::Normalize | Tool::Abrupt | Tool::AllSmooth | Tool::Analyze => w.points.clone(),
    }
}

pub fn preview(s: &Sheet) -> Option<Preview> {
    let Purpose::Automation(w) = &s.purpose else { return None };
    let after = result(s, w);
    let end = last(&w.points).max(last(&after)).max(f64::MIN_POSITIVE);
    let line = |p: &[AutoPoint]| (0..=480).filter_map(|k| value_at(p, end * f64::from(k) / 480.0).map(|v| (k as f32 / 480.0, v as f32))).collect();
    Some(Preview { before: line(&w.points), after: line(&after) })
}

fn last(p: &[AutoPoint]) -> f64 {
    p.last().map_or(0.0, |p| p.beat)
}

fn map(p: &[AutoPoint], f: impl Fn(f64) -> f64) -> Vec<AutoPoint> {
    p.iter().map(|q| AutoPoint { value: f(q.value).clamp(0.0, 1.0), ..q.clone() }).collect()
}

pub fn flipped(p: &[AutoPoint]) -> Vec<AutoPoint> {
    map(p, |v| 1.0 - v)
}

/// The lowest level at 0 and the highest at 1; a flat curve stays.
pub fn normalized(p: &[AutoPoint]) -> Vec<AutoPoint> {
    let (lo, hi) = p.iter().fold((f64::MAX, f64::MIN), |(lo, hi), q| (lo.min(q.value), hi.max(q.value)));
    if hi - lo < 1e-9 { p.to_vec() } else { map(p, |v| (v - lo) / (hi - lo)) }
}

pub fn scaled(p: &[AutoPoint], mul: f64, center: f64, add: f64) -> Vec<AutoPoint> {
    map(p, |v| center + (v - center) * mul + add)
}

/// Every segment an S curve, which has no corner at its points.
pub fn all_smooth(p: &[AutoPoint]) -> Vec<AutoPoint> {
    p.iter().map(|q| AutoPoint { mode: AutoMode::Smooth, tension: 0.0, ..q.clone() }).collect()
}

/// The curve sampled evenly over its length, and the beats between the samples.
fn sampled(p: &[AutoPoint]) -> (Vec<f64>, f64) {
    let end = last(p);
    let n = ((end * RATE).ceil() as usize).clamp(1, MOST);
    let step = end / n as f64;
    ((0..=n).map(|k| value_at(p, k as f64 * step).unwrap_or(0.0)).collect(), step)
}

/// Straight segments through as few of the samples as keep within `tolerance` of the rest (Douglas and Peucker).
fn fitted(v: &[f64], step: f64, tolerance: f64) -> Vec<AutoPoint> {
    let Some(end) = v.len().checked_sub(1) else { return Vec::new() };
    let mut keep = vec![false; v.len()];
    (keep[0], keep[end]) = (true, true);
    let mut work = vec![(0, end)];
    while let Some((a, b)) = work.pop() {
        let line = |k: usize| v[a] + (v[b] - v[a]) * (k - a) as f64 / (b - a) as f64;
        let far = (a + 1..b).map(|k| (k, (v[k] - line(k)).abs())).max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((k, d)) = far.filter(|&(_, d)| d > tolerance) {
            debug_assert!(d > 0.0);
            keep[k] = true;
            work.extend([(a, k), (k, b)]);
        }
    }
    keep.iter().enumerate().filter(|(_, k)| **k).map(|(k, _)| AutoPoint::new(k as f64 * step, v[k].clamp(0.0, 1.0))).collect()
}

/// The Decimation knob (0..=1) as the distance the fitted curve may keep.
fn tolerance(keep: f64) -> f64 {
    0.002 + 0.25 * keep * keep
}

pub fn decimated(p: &[AutoPoint], keep: f64) -> Vec<AutoPoint> {
    let (v, step) = sampled(p);
    fitted(&v, step, tolerance(keep))
}

fn moved(v: &[f64], by: i64) -> Vec<f64> {
    let end = v.len() as i64 - 1;
    (0..=end).map(|k| v[(k - by).clamp(0, end) as usize]).collect()
}

pub fn filtered(p: &[AutoPoint], width: f64, impulse: usize, offset: f64, keep: f64) -> Vec<AutoPoint> {
    let (v, step) = sampled(p);
    if step <= 0.0 {
        return p.to_vec();
    }
    let half = ((width / 2.0 / step).round() as i64).min(v.len() as i64);
    if half == 0 && offset == 0.0 && keep == 0.0 {
        return p.to_vec();
    }
    let weights: Vec<f64> = (-half..=half)
        .map(|k| {
            let x = k as f64 / (half + 1) as f64;
            match impulse {
                0 => 0.5 + 0.5 * (std::f64::consts::PI * x).cos(),
                1 => 1.0 - x.abs(),
                2 => 1.0,
                3 => (1.0 + x) / 2.0,
                _ => (1.0 - x) / 2.0,
            }
        })
        .collect();
    let total: f64 = weights.iter().sum();
    let end = v.len() as i64 - 1;
    let out: Vec<f64> = (0..=end).map(|k| weights.iter().zip(-half..).map(|(w, d)| w * v[(k + d).clamp(0, end) as usize]).sum::<f64>() / total).collect();
    fitted(&moved(&out, (offset / step).round() as i64), step, tolerance(keep))
}

/// Smooth up's settings, times in beats.
pub struct Smooth {
    pub attack: f64,
    pub attack_slope: f64,
    pub release: f64,
    pub release_slope: f64,
    pub offset: f64,
    pub keep: f64,
}

impl Smooth {
    /// Smooth up abrupt changes: jumps take a sixteenth note or so.
    pub const ABRUPT: Smooth = Smooth { attack: 0.06, attack_slope: 0.0, release: 0.06, release_slope: 0.0, offset: 0.0, keep: 0.1 };
}

/// The level follows the curve no faster than the attack going up and the release going down: a slope of 0 closes in
/// on it by a part of what is left, a slope of 1 at an even speed.
pub fn smooth_up(p: &[AutoPoint], s: &Smooth) -> Vec<AutoPoint> {
    let (v, step) = sampled(p);
    if step <= 0.0 {
        return p.to_vec();
    }
    let mut at = v[0];
    let out: Vec<f64> = v
        .iter()
        .map(|&to| {
            let (time, slope) = if to > at { (s.attack, s.attack_slope) } else { (s.release, s.release_slope) };
            let left = to - at;
            at = if time <= step {
                to
            } else {
                let ease = left * (1.0 - (-3.0 * step / time).exp());
                let even = left.signum() * (step / time).min(left.abs());
                at + ease + (even - ease) * slope
            };
            at
        })
        .collect();
    fitted(&moved(&out, (s.offset / step).round() as i64), step, tolerance(s.keep))
}

pub struct Step {
    /// 0 off, 1 a step, 2 a step without gate (held to its end), 3 merged with the next one.
    pub state: u8,
    pub level: f64,
    pub hold: f64,
}

/// Create sequence's settings: `step` in beats, the rest 0..=1.
pub struct Sequence {
    pub steps: Vec<Step>,
    pub ping_pong: bool,
    pub step: f64,
    pub swing: f64,
    pub attack: f64,
    pub decay: f64,
    pub sustain: f64,
    pub gate: f64,
}

/// The steps over and over, for as long as the curve was (at least one round when it was a single point).
pub fn sequence(p: &[AutoPoint], q: &Sequence) -> Vec<AutoPoint> {
    let n = q.steps.len();
    if n == 0 || q.step <= 0.0 {
        return p.to_vec();
    }
    let round = n as f64 * q.step;
    let end = if last(p) > 0.0 { last(p) } else { round };
    let count = ((end / q.step).ceil() as usize).min(20_000);
    let start = |k: usize| k as f64 * q.step + if k % 2 == 1 { q.swing * q.step * 0.5 } else { 0.0 };
    let which = |k: usize| if q.ping_pong && (k / n) % 2 == 1 { n - 1 - k % n } else { k % n };
    let mut out: Vec<AutoPoint> = Vec::new();
    let add = |out: &mut Vec<AutoPoint>, beat: f64, value: f64| {
        if beat < end || out.is_empty() {
            out.push(AutoPoint::new(beat, value.clamp(0.0, 1.0)));
        }
    };
    let mut k = 0;
    while k < count {
        let s = &q.steps[which(k)];
        let a = start(k);
        // What the last step left stays up to this one's start.
        if let Some(before) = out.last().map(|p| p.value) {
            add(&mut out, a, before);
        }
        // Merged steps sound as one, as the first of them.
        let mut to = k + 1;
        while q.steps[which(to - 1)].state == 3 && to < count {
            to += 1;
        }
        let b = start(to);
        if s.state == 0 {
            add(&mut out, a, 0.0);
            k += 1;
            continue;
        }
        let gated = q.steps[which(to - 1)].state != 2;
        let off = if gated { a + (b - a) * q.gate.max(0.02) } else { b };
        let (rise, fall) = (q.attack * (off - a), q.decay * (off - a));
        let hold = s.level * s.hold * q.sustain;
        if rise > 0.0 {
            add(&mut out, a, 0.0);
        }
        let peak = (a + rise).min(off);
        add(&mut out, peak, s.level);
        let settled = (peak + fall).min(off);
        add(&mut out, settled, hold);
        add(&mut out, off, hold);
        if off < b {
            add(&mut out, off, 0.0);
        }
        // Back to nothing before the next step's own start.
        add(&mut out, b, if gated { 0.0 } else { hold });
        k = to;
    }
    let level = value_at(&out, end).unwrap_or(0.0);
    out.push(AutoPoint::new(end, level));
    out.dedup_by(|b, a| a.beat == b.beat && a.value == b.value);
    out
}

/// The loudness of a sound over time as a curve, its loudest moment at 1: the peak of each 10 ms, let fall over 50 ms.
pub fn loudness(l: &[f32], r: &[f32], rate: f64, bpm: f64) -> Vec<AutoPoint> {
    let win = ((rate * 0.01) as usize).max(1);
    let mut fall = 0.0f64;
    let keep = (-0.01f64 / 0.05).exp();
    let v: Vec<f64> = l
        .chunks(win)
        .zip(r.chunks(win))
        .map(|(l, r)| {
            let peak = l.iter().chain(r).fold(0.0f32, |m, s| m.max(s.abs()));
            fall = f64::from(peak).max(fall * keep);
            fall
        })
        .collect();
    let top = v.iter().copied().fold(0.0, f64::max);
    if top <= 0.0 {
        return Vec::new();
    }
    let v: Vec<f64> = v.iter().map(|x| x / top).collect();
    fitted(&v, win as f64 / rate * bpm / 60.0, 0.02)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialog::{Body, DHit};
    use crate::sheet::SHit;

    fn pts(v: &[(f64, f64)]) -> Vec<AutoPoint> {
        v.iter().map(|&(b, v)| AutoPoint::new(b, v)).collect()
    }

    fn at(p: &[AutoPoint], b: f64) -> f64 {
        value_at(p, b).unwrap()
    }

    #[test]
    fn levels() {
        let p = pts(&[(0.0, 0.25), (1.0, 0.5), (2.0, 0.375)]);
        let v = |p: Vec<AutoPoint>| p.iter().map(|q| q.value).collect::<Vec<_>>();
        assert_eq!(v(normalized(&p)), [0.0, 1.0, 0.5]);
        assert_eq!(v(normalized(&pts(&[(0.0, 0.4), (1.0, 0.4)]))), [0.4, 0.4]);
        assert_eq!(v(flipped(&p)), [0.75, 0.5, 0.625]);
        assert_eq!(v(scaled(&p, 2.0, 0.5, 0.0)), [0.0, 0.5, 0.25]);
        assert!(all_smooth(&p).iter().all(|q| q.mode == AutoMode::Smooth));
    }

    #[test]
    fn decimation_keeps_the_shape_with_fewer_points() {
        let wave: Vec<(f64, f64)> = (0..=400).map(|k| (f64::from(k) / 50.0, 0.5 + 0.5 * (f64::from(k) / 40.0).sin())).collect();
        let p = pts(&wave);
        let d = decimated(&p, 0.0);
        assert!(d.len() < 120 && d.last().unwrap().beat == 8.0, "{}", d.len());
        assert!((0..80).all(|k| (at(&d, f64::from(k) / 10.0) - at(&p, f64::from(k) / 10.0)).abs() < 0.01));
        assert!(decimated(&p, 0.6).len() < d.len() / 2);
    }

    /// A jump becomes a slope as wide as the window; the filter's smallest width gives the curve back.
    #[test]
    fn filter_and_smooth_up() {
        let p = pts(&[(0.0, 0.0), (2.0, 0.0), (2.0, 1.0), (4.0, 1.0)]);
        assert_eq!(filtered(&p, 0.0, 0, 0.0, 0.0), p);
        let f = filtered(&p, 1.0, 2, 0.0, 0.0);
        assert!((at(&f, 2.0) - 0.5).abs() < 0.05 && at(&f, 1.4) < 0.01 && at(&f, 2.6) > 0.99 && (at(&f, 1.75) - 0.25).abs() < 0.05);
        let f = filtered(&p, 0.0, 2, 0.5, 0.01);
        assert!(at(&f, 2.3) < 0.01 && at(&f, 2.6) > 0.99, "later by the offset");
        let slow = smooth_up(&p, &Smooth { attack: 1.0, attack_slope: 1.0, release: 0.0, release_slope: 0.0, offset: 0.0, keep: 0.0 });
        assert!((at(&slow, 2.5) - 0.5).abs() < 0.05 && at(&slow, 3.2) > 0.98);
        let a = smooth_up(&p, &Smooth::ABRUPT);
        assert!(at(&a, 2.03) < 0.95 && at(&a, 2.2) > 0.9);
    }

    #[test]
    fn a_sequence_repeats_its_steps() {
        let steps = |s: &[u8]| s.iter().map(|&state| Step { state, level: 1.0, hold: 0.5 }).collect::<Vec<_>>();
        let mut q = Sequence { steps: steps(&[1, 0, 2, 3]), ping_pong: false, step: 1.0, swing: 0.0, attack: 0.0, decay: 0.0, sustain: 1.0, gate: 0.5 };
        let p = pts(&[(0.0, 0.3), (8.0, 0.3)]);
        let s = sequence(&p, &q);
        assert_eq!(s.last().unwrap().beat, 8.0);
        assert!((at(&s, 0.25) - 0.5).abs() < 1e-6 && at(&s, 0.75) == 0.0, "gated");
        assert_eq!(at(&s, 1.5), 0.0);
        assert!((at(&s, 2.9) - 0.5).abs() < 1e-6, "without gate");
        assert!((at(&s, 3.9) - 0.5).abs() < 1e-6 && at(&s, 4.2) == 0.0, "the last step runs on into the first, gated over both");
        assert!(s.windows(2).all(|w| w[0].beat <= w[1].beat));
        q.ping_pong = true;
        q.steps = steps(&[1, 0, 0, 0]);
        let s = sequence(&p, &q);
        assert!(at(&s, 0.2) > 0.4 && at(&s, 4.2) == 0.0 && at(&s, 7.2) > 0.4);
    }

    #[test]
    fn loudness_follows_the_sound() {
        let rate = 48_000.0;
        let l: Vec<f32> = (0..96_000).map(|k| if k < 48_000 { 0.5 } else { 0.0 }).collect();
        let p = loudness(&l, &l, rate, 120.0);
        assert!((at(&p, 1.0) - 1.0).abs() < 0.02 && at(&p, 3.5) < 0.02, "one second is two beats at 120");
        assert!((last(&p) - 4.0).abs() < 0.05 && p.len() < 20);
        assert!(loudness(&[0.0; 480], &[0.0; 480], rate, 120.0).is_empty());
    }

    /// Through the app: a direct tool and a sheet are each one undo step; closing the sheet changes nothing.
    #[test]
    fn tools_change_the_clip_in_one_step() {
        let mut app = App::new(None);
        app.state.selected_channel = 0;
        crate::playlist::run(&mut app, Cmd::CreateAutomation(os_model::target::MAIN_VOLUME, "Main volume".into(), 0.4));
        let ch = app.state.session.project.channels.iter().find(|c| app.state.session.project.automation(c.index).is_some()).expect("a clip").index;
        crate::edit::playlist::put_points(&mut app.state.session, ch, pts(&[(0.0, 0.2), (4.0, 0.6)]));
        let points = |app: &App| app.state.session.project.automation(ch).unwrap().points.iter().map(|p| p.value).collect::<Vec<_>>();
        let steps = app.state.session.history.at();
        crate::playlist::run(&mut app, Cmd::AutoTool(Tool::Normalize, ch));
        assert_eq!(points(&app), [0.0, 1.0]);
        assert_eq!(app.state.session.history.at(), steps + 1);
        crate::history_ui::undo(&mut app.state);
        assert_eq!(points(&app), [0.2, 0.6]);
        crate::playlist::run(&mut app, Cmd::AutoTool(Tool::Scale, ch));
        app.sheet().expect("a sheet").set_num("mul", -1.0);
        app.sheet_changed();
        let shown = app.sheet().unwrap().preview.clone().unwrap();
        assert!(shown.after[0].1 > shown.after[480].1 && shown.before[0].1 < shown.before[480].1);
        assert_eq!(points(&app), [0.2, 0.6], "only a preview");
        app.dialog_click(DHit::Close);
        assert_eq!(points(&app), [0.2, 0.6]);
        crate::playlist::run(&mut app, Cmd::AutoTool(Tool::Scale, ch));
        app.sheet().unwrap().set_num("mul", -1.0);
        app.dialog_click(DHit::Accept);
        assert!(app.state.dialogs.is_empty());
        assert_eq!(points(&app), [0.8, 0.4]);
        crate::playlist::run(&mut app, Cmd::AutoTool(Tool::Sequence, ch));
        app.dialog_click(DHit::Sheet(SHit::Cell(0, 1)));
        assert_eq!(app.sheet().unwrap().cells("steps")[..3], [1, 2, 1]);
        app.dialog_click(DHit::Sheet(SHit::Reset));
        assert_eq!(app.sheet().unwrap().cells("steps")[1], 1);
        let Ok(mut c) = os_ui::Canvas::new(1280, 800, 1.0) else { return };
        app.paint(&mut c, None);
        assert!(matches!(app.state.dialogs.last().unwrap().body, Body::Sheet(_)));
    }
}
