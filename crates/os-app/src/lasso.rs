// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Magic lasso and the overlap selections of the playlist and the piano roll. With Magic lasso on (each window's Select
//! menu) and nothing selected, moving the pointer in a loop, no button held, selects what the loop encloses.
// FL Studio manual: "Playlist" and "Piano roll menu" (Select ▸ Magic lasso, Select overlapping, Select stacked)

use std::time::{Duration, Instant};

use crate::app::{Action, App, State, Win};
use crate::playlist::PGeom;
use crate::prefs::Check;

pub const PLAYLIST: Check = Check { key: "playlist_magic_lasso", label: "Magic lasso", default: false };
pub const PIANO: Check = Check { key: "piano_magic_lasso", label: "Magic lasso", default: false };

/// Points of the trail are at least this far apart (px); a loop smaller than `MIN_AREA` (px²) is a wobble of the hand.
const SPACING: f32 = 4.0;
const MIN_AREA: f32 = 900.0;
/// The trail forgets what is older than its last `KEEP` points, and starts anew after a rest.
const KEEP: usize = 400;
const REST: Duration = Duration::from_millis(600);

/// The pointer's trail over the window it is in.
#[derive(Default)]
pub struct Trail {
    pub win: Option<Win>,
    pub points: Vec<(f32, f32)>,
    at: Option<Instant>,
}

impl Trail {
    /// The pointer came to `p` at `now`: the loop it closed, as its corners, if it crossed its own trail.
    fn go(&mut self, win: Win, p: (f32, f32), now: Instant) -> Option<Vec<(f32, f32)>> {
        if self.win != Some(win) || self.at.is_some_and(|t| now.saturating_duration_since(t) > REST) {
            self.points.clear();
        }
        (self.win, self.at) = (Some(win), Some(now));
        let Some(&last) = self.points.last() else {
            self.points.push(p);
            return None;
        };
        if (p.0 - last.0).hypot(p.1 - last.1) < SPACING {
            return None;
        }
        // The segment before the newest shares its end with it.
        let n = self.points.len();
        let crossed = (0..n.saturating_sub(2)).rev().find_map(|i| crossing(self.points[i], self.points[i + 1], last, p).map(|c| (i, c)));
        self.points.push(p);
        if self.points.len() > KEEP {
            self.points.remove(0);
        }
        let (i, c) = crossed?;
        let mut ring = vec![c];
        ring.extend_from_slice(&self.points[i + 1..self.points.len() - 1]);
        if area(&ring) < MIN_AREA {
            return None;
        }
        self.points.clear();
        Some(ring)
    }

    /// Whether there was a trail to forget.
    pub fn clear(&mut self) -> bool {
        let any = !self.points.is_empty();
        self.points.clear();
        any
    }
}

/// Where segments a-b and c-d cross.
fn crossing(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> Option<(f32, f32)> {
    let (r, s) = ((b.0 - a.0, b.1 - a.1), (d.0 - c.0, d.1 - c.1));
    let den = r.0 * s.1 - r.1 * s.0;
    if den.abs() < 1e-6 {
        return None;
    }
    let q = (c.0 - a.0, c.1 - a.1);
    let (t, u) = ((q.0 * s.1 - q.1 * s.0) / den, (q.0 * r.1 - q.1 * r.0) / den);
    ((0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u)).then_some((a.0 + t * r.0, a.1 + t * r.1))
}

fn area(ring: &[(f32, f32)]) -> f32 {
    let next = ring.iter().cycle().skip(1);
    (ring.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0).abs()
}

/// Whether the polygon `ring` holds the point (even-odd rule).
pub fn inside(ring: &[(f32, f32)], x: f32, y: f32) -> bool {
    let next = ring.iter().cycle().skip(1);
    ring.iter().zip(next).filter(|&(a, b)| (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0).count() % 2 == 1
}

impl App {
    /// The pointer moved with no button held: the lasso of the window under it. Whether a loop selected something.
    pub fn lasso_move(&mut self, x: f32, y: f32) -> bool {
        let win = match self.top_hit(x, y) {
            Some(h) if h.win == Some(Win::Playlist) && self.pl_grid.is_some_and(|g| g.contains(x, y)) => Some(Win::Playlist),
            Some(h) if matches!(h.action, Action::PianoGrid | Action::PianoNote(_)) => Some(Win::PianoRoll),
            _ => None,
        };
        let on = win.filter(|&w| armed(&self.state, w));
        let Some(win) = on else {
            if let Some(old) = self.state.lasso.win.filter(|_| self.state.lasso.points.len() > 1) {
                self.damage_win(old);
            }
            self.state.lasso.clear();
            return false;
        };
        self.damage_win(win);
        let Some(ring) = self.state.lasso.go(win, (x, y), crate::anim::now()) else { return false };
        let s = &mut self.state;
        if win == Win::Playlist {
            let Some(g) = self.pl_grid.map(|r| PGeom::new(s, r)) else { return false };
            let clips = crate::playlist::clips(&s.session);
            let hit = |c: &os_model::Clip| {
                let r = g.clip_rect(c);
                inside(&ring, r.cx(), r.cy())
            };
            s.playlist.sel = clips.iter().enumerate().filter(|(_, c)| hit(c)).map(|(i, _)| i).collect();
            return !s.playlist.sel.is_empty();
        }
        let (Some(g), Some(ch)) = (self.piano_grid.map(|r| crate::piano::Geom::new(s, r)), crate::piano::channel(s)) else { return false };
        let notes = crate::piano::notes(&s.session);
        let hit = |n: &os_model::Note| n.channel == ch && g.note_rect(n).is_some_and(|r| inside(&ring, r.cx(), r.cy()));
        let sel: Vec<usize> = notes.iter().enumerate().filter(|(_, n)| hit(n)).map(|(i, _)| i).collect();
        let any = !sel.is_empty();
        if any {
            s.piano.select(s.pattern(), ch, sel);
        }
        any
    }
}

/// The lasso of window `w` is on and nothing there is selected.
fn armed(s: &State, w: Win) -> bool {
    match w {
        Win::Playlist => s.session.settings.check(&PLAYLIST) && s.playlist.sel.is_empty(),
        _ => s.session.settings.check(&PIANO) && s.piano.selection(s.pattern(), crate::piano::channel(s)).is_empty(),
    }
}

/// Draws the trail over window `win`'s grid.
pub fn paint(ui: &mut crate::app::Ui, s: &State, win: Win) {
    if s.lasso.win == Some(win) {
        let col = ui.t.pill.with_alpha(170);
        for p in s.lasso.points.windows(2) {
            ui.c.line(p[0].0, p[0].1, p[1].0, p[1].1, 1.5, col);
        }
    }
}

/// Something with a length on a lane (a playlist track, a key): `lane`, `start`, `end`.
pub type Span = (u32, u32, u32);

/// Every span but the lowest of those that overlap on their lane: the spans with an earlier-listed one under them, any
/// part of it, or with `stacked` one that covers them whole.
pub fn overlapping(spans: &[Span], stacked: bool) -> Vec<usize> {
    let mut lanes: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
    for (i, s) in spans.iter().enumerate() {
        lanes.entry(s.0).or_default().push(i);
    }
    let over = |a: Span, b: Span| if stacked { b.1 <= a.1 && a.2 <= b.2 } else { a.1 < b.2 && b.1 < a.2 };
    let mut out: Vec<usize> = lanes
        .values()
        .flat_map(|l| l.iter().enumerate().filter(|&(k, &i)| l[..k].iter().any(|&j| over(spans[i], spans[j]))).map(|(_, &i)| i))
        .collect();
    out.sort_unstable();
    out
}

/// The time selection moved by its own width, back (-1) or on (1); back stops at the start, keeping its width.
pub fn shift_range((a, b): (u32, u32), dir: i32) -> (u32, u32) {
    let w = b.saturating_sub(a);
    let a = if dir < 0 { a.saturating_sub(w) } else { a.saturating_add(w) };
    (a, a.saturating_add(w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use os_model::{Clip, ClipSource};

    #[test]
    fn overlaps_leave_the_lowest() {
        let spans = [(0, 0, 100), (0, 50, 150), (1, 50, 150), (0, 100, 200), (0, 0, 100), (1, 60, 70), (2, 0, 10)];
        assert_eq!(overlapping(&spans, false), [1, 3, 4, 5]);
        assert_eq!(overlapping(&spans, true), [4, 5]);
    }

    #[test]
    fn a_range_moves_by_its_width() {
        assert_eq!(shift_range((100, 150), 1), (150, 200));
        assert_eq!(shift_range((100, 150), -1), (50, 100));
        assert_eq!(shift_range((20, 70), -1), (0, 50));
    }

    fn circle(t: &mut Trail, c: (f32, f32), r: f32, now: Instant) -> Option<Vec<(f32, f32)>> {
        (0..40).find_map(|k| {
            let a = k as f32 * 0.2;
            t.go(Win::Playlist, (c.0 + r * a.cos(), c.1 + r * a.sin()), now)
        })
    }

    #[test]
    fn a_loop_closes_where_it_crosses_itself() {
        let now = Instant::now();
        let mut t = Trail::default();
        assert!((0..50).all(|k| t.go(Win::Playlist, (10.0 * k as f32, 5.0), now).is_none()), "a straight line is no loop");
        t.clear();
        let ring = circle(&mut t, (200.0, 200.0), 80.0, now).expect("a loop");
        assert!(inside(&ring, 200.0, 200.0) && !inside(&ring, 320.0, 200.0));
        assert!(t.points.is_empty());
        assert!(circle(&mut t, (200.0, 200.0), 8.0, now).is_none(), "too small");
        t.clear();
        t.go(Win::Playlist, (0.0, 0.0), now);
        t.go(Win::Playlist, (50.0, 0.0), now);
        t.go(Win::Playlist, (60.0, 0.0), now + REST * 2);
        assert_eq!(t.points.len(), 1, "a rest starts a new trail");
    }

    /// The pointer's loop around a clip selects it, only with the lasso on and nothing selected.
    #[test]
    fn a_loop_in_the_playlist_selects_the_clips_in_it() {
        let Ok(mut c) = os_ui::Canvas::new(1920, 1080, 1.0) else { return };
        let mut app = App::new(None);
        crate::playlist::arr_mut(&mut app.state.session).clips =
            vec![Clip::new(384, 384, 3, ClipSource::Pattern(1)), Clip::new(384 * 9, 384, 3, ClipSource::Pattern(1))];
        app.state.raise(Win::Playlist);
        app.paint(&mut c, None);
        let g = PGeom::new(&app.state, app.pl_grid.expect("the grid"));
        let r = g.clip_rect(&crate::playlist::clips(&app.state.session)[0]);
        let around = |app: &mut App| {
            for k in 0..40 {
                let a = k as f32 * 0.2;
                app.mouse_move(r.cx() + (r.w / 2.0 + 30.0) * a.cos(), r.cy() + 50.0 * a.sin());
            }
        };
        around(&mut app);
        assert!(app.state.playlist.sel.is_empty(), "off by default");
        app.state.session.settings.set_check(&PLAYLIST, true);
        around(&mut app);
        assert_eq!(app.state.playlist.sel, [0]);
        app.state.playlist.sel = vec![1];
        around(&mut app);
        assert_eq!(app.state.playlist.sel, [1], "a selection is kept");
    }
}
