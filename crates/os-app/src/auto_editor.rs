// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The curve in an automation clip's own window: its points are added, moved, selected and bent there, over any stretch
//! of the clip. Also the Step and Slide switches, which the curve and the playlist's clips share, and the clip as events.
// FL Studio manual: "Automation clips" (Automation Clip Channel Settings, Working with Automation Clips)

use os_model::{AutoMode, AutoPoint, ClipSource};
use os_ui::{Color, Rect};

use crate::app::{Action, App, Drag, State, Ui, Win};
use crate::knobs::KnobId;
use crate::playlist as pl;

/// The curve's height in the window.
pub const HEIGHT: f32 = 150.0;
const STEP: &str = "Automation clip edit";
/// Beats across at the closest.
const CLOSEST: f64 = 0.25;

/// What the curve shows and which points are selected, on clip `of` (its channel index).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Editor {
    pub of: u16,
    /// The first beat in view and the beats across; none: the whole clip.
    pub view: Option<(f64, f64)>,
    pub sel: Vec<usize>,
    /// A selection box being drawn.
    band: Option<Rect>,
    /// Step: a drag draws a point on every snap step. Slide: the later points move along with a dragged one.
    pub step: bool,
    pub slide: bool,
}

/// What a press on the curve started.
#[derive(Debug, Clone, PartialEq)]
pub enum Held {
    /// The selected points, from where they were.
    Points { x0: f32, y0: f32, i: usize, orig: Vec<AutoPoint> },
    Tension { i: usize, last_y: f32 },
    Band { x0: f32, y0: f32, base: Vec<usize> },
    /// Step: the previous beat and value.
    Draw { last: (f64, f64) },
}

/// The clip whose window is shown.
fn channel(s: &State) -> Option<u16> {
    let ch = s.session.project.channels.get(s.plugin_channel)?.index;
    s.session.project.automation(ch).map(|_| ch)
}

fn points(s: &State, ch: u16) -> &[AutoPoint] {
    s.session.project.automation(ch).map_or(&[], |a| &a.points)
}

/// The curve's place on screen.
pub fn rect(s: &State) -> Rect {
    let w = crate::views::channel_win::rect(s);
    Rect::new(w.x + 13.0, w.bottom() - 6.0 - crate::auto_targets::LINKS_H - HEIGHT, w.w - 27.0, HEIGHT - 6.0)
}

/// The first beat in view and the beats across.
pub fn view(s: &State, ch: u16) -> (f64, f64) {
    let whole = points(s, ch).last().map_or(4.0, |p| p.beat).max(1.0);
    s.auto_editor.view.filter(|_| s.auto_editor.of == ch).unwrap_or((0.0, whole))
}

fn x_of(r: Rect, (from, len): (f64, f64), beat: f64) -> f32 {
    r.x + 4.0 + ((beat - from) / len) as f32 * (r.w - 8.0)
}

fn beat_at(r: Rect, (from, len): (f64, f64), x: f32) -> f64 {
    from + f64::from((x - r.x - 4.0) / (r.w - 8.0)) * len
}

/// Where a point is on screen.
pub fn at(s: &State, ch: u16, i: usize) -> Option<(f32, f32)> {
    let (r, p) = (rect(s), points(s, ch).get(i)?);
    Some((x_of(r, view(s, ch), p.beat), pl::value_y(r, p.value)))
}

/// Where the handle of the segment that ends at point `i` is.
pub fn handle(s: &State, ch: u16, i: usize) -> Option<(f32, f32)> {
    let a = s.session.project.automation(ch)?;
    let (p, q) = (a.points.get(i.checked_sub(1)?)?, a.points.get(i)?);
    let (r, v) = (rect(s), view(s, ch));
    if !q.mode.has_tension() || x_of(r, v, q.beat) - x_of(r, v, p.beat) <= 16.0 {
        return None;
    }
    let mid = (p.beat + q.beat) / 2.0;
    Some((x_of(r, v, mid), pl::value_y(r, a.value_at(mid)?)))
}

/// The snap step in beats (none with Alt).
fn step(s: &State, alt: bool) -> Option<f64> {
    let ppq = f64::from(s.session.project.ppq.max(1));
    let unit = f64::from(pl::snap_unit(s, s.playlist_bar_w)) / ppq;
    (!alt && unit > 1.0 / ppq).then_some(unit)
}

fn snapped(beat: f64, step: Option<f64>) -> f64 {
    step.map_or(beat, |u| (beat / u).round() * u).max(0.0)
}

pub fn paint(ui: &mut Ui, s: &State, ch: u16) {
    let Some(a) = s.session.project.automation(ch) else { return };
    let (r, v, t) = (rect(s), view(s, ch), ui.t);
    ui.hit(r, Action::AutoCurve, "Automation curve: drag a point, right-click adds one, wheel zooms, Home shows it all");
    let back = t.s(0x1c1e21);
    ui.c.fill_rect(r, back);
    ui.c.push_clip(r);
    let ppq = f64::from(s.session.project.ppq.max(1));
    let bar = f64::from(s.session.project.bar_ticks()) / ppq;
    let every = if v.1 > 64.0 * bar { 16.0 * bar } else if v.1 > 8.0 * bar { bar } else { 1.0 };
    let mut beat = (v.0 / every).floor() * every;
    while beat <= v.0 + v.1 {
        let strong = (beat / bar).fract() == 0.0;
        ui.c.fill_rect(Rect::new(x_of(r, v, beat).floor(), r.y, 1.0, r.h), t.s(if strong { 0x3a3f43 } else { 0x2a2e30 }));
        beat += every;
    }
    let line = Color::rgb(0xd8e0b0);
    let mut pts: Vec<(f32, f32)> = Vec::new();
    let mut x = r.x;
    while x <= r.right() {
        if let Some(value) = a.value_at(beat_at(r, v, x).max(0.0)) {
            pts.push((x, pl::value_y(r, value)));
        }
        x += 1.0;
    }
    ui.c.polyline(&pts, 1.5, line);
    let own = s.auto_editor.of == ch;
    for i in 0..a.points.len() {
        if let Some((x, y)) = handle(s, ch, i) {
            ui.c.stroke_rrect(Rect::new(x - 2.5, y - 2.5, 5.0, 5.0), 2.5, 1.0, t.text_dim);
        }
        if let Some((x, y)) = at(s, ch, i) {
            let chosen = own && s.auto_editor.sel.contains(&i);
            ui.c.fill_rect(Rect::new(x - 3.0, y - 3.0, 6.0, 6.0), if chosen { t.led(0xa0dd48) } else { line });
        }
    }
    if let Some(band) = s.auto_editor.band {
        ui.c.stroke_rrect(band, 0.0, 1.0, t.text);
    }
    ui.c.pop_clip();
}

impl App {
    /// A press on the curve.
    pub fn auto_curve_press(&mut self, right: bool) {
        let (x, y) = self.mouse;
        let (ctrl, shift, alt) = (self.ctrl, self.shift, self.alt);
        let s = &mut self.state;
        let Some(ch) = channel(s) else { return };
        if s.auto_editor.of != ch {
            (s.auto_editor.of, s.auto_editor.view) = (ch, None);
            s.auto_editor.sel.clear();
        }
        let (r, v) = (rect(s), view(s, ch));
        let n = points(s, ch).len();
        let near = |p: Option<(f32, f32)>, d: f32| p.is_some_and(|(px, py)| (px - x).hypot(py - y) <= d);
        let point = (0..n).find(|&i| near(at(s, ch, i), 7.0));
        let bend = (1..n).find(|&i| near(handle(s, ch, i), 6.0));
        let held = if ctrl && !right {
            let base = if shift { s.auto_editor.sel.clone() } else { Vec::new() };
            Held::Band { x0: x, y0: y, base }
        } else if let Some(i) = point {
            if self.ralt {
                pl::run(self, pl::Cmd::PointDelete(ch, i));
                self.state.auto_editor.sel.clear();
                return self.invalidate();
            }
            if right {
                s.playlist.popup = Some(pl::point_menu(s, ch, i, x, y));
                return self.invalidate();
            }
            if !s.auto_editor.sel.contains(&i) {
                s.auto_editor.sel = vec![i];
            }
            pl::auto_begin(s, ch, STEP);
            Held::Points { x0: x, y0: y, i, orig: points(s, ch).to_vec() }
        } else if let Some(i) = bend {
            pl::auto_begin(s, ch, STEP);
            if right {
                crate::edit::playlist::set_point_tension(&mut s.session, ch, i, 0.0);
                pl::auto_commit(s);
                return self.invalidate();
            }
            Held::Tension { i, last_y: y }
        } else if right {
            pl::auto_begin(s, ch, STEP);
            let (beat, value) = (snapped(beat_at(r, v, x), step(s, alt)), pl::value_at_y(r, y));
            if shift {
                // The curve stays as it is.
                let level = s.session.project.automation(ch).and_then(|a| a.value_at(beat)).unwrap_or(value);
                crate::edit::playlist::split_point(&mut s.session, ch, beat, level);
                pl::auto_commit(s);
                return self.invalidate();
            }
            let Some(i) = crate::edit::playlist::add_point(&mut s.session, ch, beat, value) else { return };
            s.auto_editor.sel = vec![i];
            Held::Points { x0: x, y0: y, i, orig: points(s, ch).to_vec() }
        } else if s.auto_editor.step {
            pl::auto_begin(s, ch, STEP);
            let last = (beat_at(r, v, x), pl::value_at_y(r, y));
            draw_steps(s, ch, last, last, step(s, false), shift);
            Held::Draw { last }
        } else {
            s.auto_editor.sel.clear();
            return self.invalidate();
        };
        self.drag = Some(Drag::AutoCurve(held));
        self.invalidate();
    }

    pub fn auto_curve_drag(&mut self, held: Held, x: f32, y: f32) {
        let (ctrl, shift, alt) = (self.ctrl, self.shift, self.alt);
        let s = &mut self.state;
        let Some(ch) = channel(s) else { return };
        let (r, v) = (rect(s), view(s, ch));
        let next = match held {
            Held::Points { x0, y0, i, orig } => {
                let mut dt = beat_at(r, v, x) - beat_at(r, v, x0);
                let dv = if shift { 0.0 } else { f64::from((y0 - y) / (r.h - 4.0)) };
                if ctrl || x == x0 {
                    dt = 0.0;
                } else if let Some(from) = orig.get(i) {
                    dt = snapped(from.beat + dt, step(s, alt)) - from.beat;
                }
                let moved = moved(&orig, &s.auto_editor.sel, dt, dv, s.auto_editor.slide);
                self.hint = moved.get(i).map_or_else(String::new, |p| pl::value_text(s, ch, p.value)).into();
                crate::edit::playlist::put_points(&mut s.session, ch, moved);
                Held::Points { x0, y0, i, orig }
            }
            Held::Tension { i, last_y } => {
                let old = points(s, ch).get(i).map_or(0.0, |p| p.tension);
                let new = (old + (last_y - y) / if ctrl { 800.0 } else { 80.0 }).clamp(-1.0, 1.0);
                crate::edit::playlist::set_point_tension(&mut s.session, ch, i, new);
                self.hint = format!("Curve tension {new:+.2}").into();
                Held::Tension { i, last_y: y }
            }
            Held::Band { x0, y0, base } => {
                let band = Rect::span(x0.min(x), x0.max(x), y0.min(y), y0.max(y));
                let mut sel = base.clone();
                sel.extend((0..points(s, ch).len()).filter(|i| !base.contains(i) && at(s, ch, *i).is_some_and(|(px, py)| band.contains(px, py))));
                sel.sort_unstable();
                (s.auto_editor.sel, s.auto_editor.band) = (sel, Some(band));
                Held::Band { x0, y0, base }
            }
            Held::Draw { last } => {
                let now = (beat_at(r, v, x), pl::value_at_y(r, y));
                draw_steps(s, ch, last, now, step(s, false), shift);
                Held::Draw { last: now }
            }
        };
        self.drag = Some(Drag::AutoCurve(next));
        self.invalidate();
    }

    pub fn auto_curve_release(&mut self) {
        self.state.auto_editor.band = None;
        pl::auto_commit(&mut self.state);
        self.invalidate();
    }

    /// The wheel over the curve zooms about the mouse, with Shift it scrolls.
    pub fn auto_curve_wheel(&mut self, notches: f32, shift: bool) {
        let s = &mut self.state;
        let Some(ch) = channel(s) else { return };
        let (r, (from, len)) = (rect(s), view(s, ch));
        let whole = points(s, ch).last().map_or(4.0, |p| p.beat).max(1.0);
        let next = if shift {
            (from - f64::from(notches) * len / 8.0, len)
        } else {
            let under = beat_at(r, (from, len), self.mouse.0);
            let k = 1.25f64.powf(-f64::from(notches));
            let new = (len * k).clamp(CLOSEST, whole * 4.0);
            (under - (under - from) * new / len, new)
        };
        s.auto_editor.of = ch;
        s.auto_editor.view = Some((next.0.max(0.0), next.1));
        self.invalidate();
    }

    /// Home in the clip's window: the whole curve. Whether the window is in front.
    pub fn auto_curve_home(&mut self) -> bool {
        if self.front_window() != Some(Win::Plugin) || channel(&self.state).is_none() {
            return false;
        }
        self.state.auto_editor.view = None;
        self.invalidate();
        true
    }
}

/// The points with the selected ones moved by `dt` beats and `dv`, in order and the first at 0. With `slide` every point
/// after the first selected one keeps its distance to it.
fn moved(orig: &[AutoPoint], sel: &[usize], dt: f64, dv: f64, slide: bool) -> Vec<AutoPoint> {
    let mut out = orig.to_vec();
    let Some(first) = sel.iter().copied().filter(|&i| i > 0).min() else {
        for &i in sel {
            if let Some(p) = out.get_mut(i) {
                p.value = (p.value + dv).clamp(0.0, 1.0);
            }
        }
        return out;
    };
    let goes = |i: usize| i > 0 && if slide { i >= first } else { sel.contains(&i) };
    // How far the moving points can go before they meet one that stays.
    let (mut lo, mut hi) = (f64::MIN, f64::MAX);
    for i in 1..orig.len() {
        if goes(i) && !goes(i - 1) {
            lo = lo.max(orig[i - 1].beat - orig[i].beat);
        }
        if !goes(i) && goes(i - 1) {
            hi = hi.min(orig[i].beat - orig[i - 1].beat);
        }
    }
    let dt = dt.clamp(lo, hi.max(lo));
    for (i, p) in out.iter_mut().enumerate() {
        if goes(i) {
            p.beat += dt;
        }
        if sel.contains(&i) {
            p.value = (p.value + dv).clamp(0.0, 1.0);
        }
    }
    out
}

/// Slide on a clip in the playlist: moves point `i` and every later one along with it.
pub fn slide_point(s: &mut State, ch: u16, i: usize, beat: f64, value: f64) {
    let now = points(s, ch);
    let Some(p) = now.get(i) else { return };
    let out = moved(now, &[i], beat - p.beat, value - p.value, true);
    crate::edit::playlist::put_points(&mut s.session, ch, out);
    s.session.dirty = true;
}

/// Step: from `a` to `b` (beat, value) a point on every snap step, in place of those there. With `pulse` the levels hold
/// and jump. New segments bend as the clip's last one does.
pub fn draw_steps(s: &mut State, ch: u16, a: (f64, f64), b: (f64, f64), step: Option<f64>, pulse: bool) {
    let u = step.unwrap_or(0.25);
    let ((t0, v0), (t1, v1)) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let (k0, k1) = ((t0 / u).round().max(0.0) as i64, (t1 / u).round().max(0.0) as i64);
    let mut all = points(s, ch).to_vec();
    let tension = all.last().map_or(0.0, |p| p.tension);
    for k in k0..=k1 {
        let beat = k as f64 * u;
        let v = if k1 == k0 { b.1 } else { v0 + (v1 - v0) * (k - k0) as f64 / (k1 - k0) as f64 };
        if let Some(p) = all.iter_mut().find(|p| (p.beat - beat).abs() < u / 100.0) {
            p.value = v;
            if pulse {
                (p.mode, p.flag) = (AutoMode::Hold, 0);
            }
            continue;
        }
        all.retain(|p| p.beat == 0.0 || (p.beat - beat).abs() > u / 2.0);
        let mut p = AutoPoint::new(beat, v);
        if pulse {
            (p.mode, p.flag) = (AutoMode::Hold, 0);
        } else {
            p.tension = tension;
        }
        all.push(p);
    }
    all.sort_by(|p, q| p.beat.total_cmp(&q.beat));
    crate::edit::playlist::put_points(&mut s.session, ch, all);
    s.session.dirty = true;
}

/// The Step and Slide entries of an automation clip's menus.
pub fn items(s: &State) -> [pl::PItem; 2] {
    let check = |label, cmd, on| pl::PItem::new(label, cmd).mark(pl::Mark::Check(on));
    [check("Step editing", pl::Cmd::AutoStep, s.auto_editor.step), check("Slide later points", pl::Cmd::AutoSlide, s.auto_editor.slide)]
}

/// Convert to events: what the clip plays, as events of each of its targets in the current pattern. The clip stays.
pub fn to_events(s: &mut State, ch: u16) -> Option<String> {
    let row = s.session.project.channels.iter().position(|c| c.index == ch)?;
    let (min, max) = (f64::from(s.knob(KnobId::ChanPan(row))), f64::from(s.knob(KnobId::ChanVol(row))));
    let a = s.session.project.automation(ch)?.clone();
    if a.targets.is_empty() {
        return Some("The clip has no targets to make events for".into());
    }
    let ppq = f64::from(s.session.project.ppq.max(1));
    let end = (a.points.last()?.beat * ppq).round() as u32;
    let mut levels: Vec<(u32, f64)> = Vec::new();
    for tick in 0..=end {
        let v = min + a.value_at(f64::from(tick) / ppq)? * (max - min);
        // An event wherever the level has moved by a thousandth.
        if tick == end || levels.last().is_none_or(|l| (l.1 - v).abs() >= 0.001) {
            levels.push((tick, v));
        }
    }
    crate::piano::snapshot_as(&mut s.session, crate::events::EDIT);
    let mut made = 0;
    for &target in &a.targets {
        crate::events::change_target(s, target);
        if !os_model::target::same(s.events.target, target) {
            continue;
        }
        let range = s.events.range;
        let events: Vec<(u32, i32)> = levels.iter().map(|&(t, v)| (t, crate::events::value(range, v))).collect();
        crate::events::replace(s, 0, end + 1, &events);
        made += events.len();
    }
    Some(os_lang::tr!("{} events written to the pattern", made))
}

/// Select in the playlist: every clip of this channel.
pub fn select_clips(s: &mut State, ch: u16) {
    s.playlist.sel = pl::clips(&s.session).iter().enumerate().filter(|(_, c)| c.source == ClipSource::Channel(ch)).map(|(i, _)| i).collect();
    s.raise(Win::Playlist);
}
