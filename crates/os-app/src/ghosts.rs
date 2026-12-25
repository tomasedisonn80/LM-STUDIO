// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The piano roll's ghost notes: which are shown, and the ones of other patterns. Those are the notes of pattern clips
//! that overlap, in the arranger, the clip the piano roll was opened from, at the time they have against it.
//!
//! What is shown belongs to the session, not the project: where FL keeps it is not public.

use std::collections::BTreeSet;

use os_model::{Clip, ClipSource, Id, Note};

use crate::app::{App, State};
use crate::edit::playlist::window;
use crate::piano;
use crate::playlist::{clips, track_shown, Cmd, Mark, PItem, Popup};

/// What `Cmd::Ghosts` does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GCmd {
    /// Show all, Show none.
    All(bool),
    /// The notes of other patterns.
    Patterns,
    /// The list of channels in the grid's corner.
    Panel,
    /// A channel (its index), a playlist track or a clip shown or not.
    Channel(u16),
    Track(u16),
    Clip(u32),
}

#[derive(Debug, Clone, Default)]
pub struct GhostUi {
    /// Notes of other patterns are left out.
    pub own_only: bool,
    pub panel: bool,
    pub off_channels: BTreeSet<u16>,
    pub off_tracks: BTreeSet<u16>,
    pub off_clips: BTreeSet<u32>,
    /// The clip the piano roll was opened from.
    pub clip: Option<Id>,
}

/// Whether the ghost notes of channel `ch` show.
pub fn shows(s: &State, ch: u16) -> bool {
    s.piano.ghosts && !s.piano.ghost.off_channels.contains(&ch)
}

fn is_pattern(c: &Clip) -> Option<u16> {
    match c.source {
        ClipSource::Pattern(n) => Some(n),
        ClipSource::Channel(_) => None,
    }
}

/// The clip the pattern in the piano roll is seen at: the one it was opened from, else its first in the arranger.
fn opened(s: &State) -> Option<(usize, Clip)> {
    let all = || clips(&s.session).iter().enumerate().filter(|(_, c)| is_pattern(c) == Some(s.pattern()));
    let last = s.piano.ghost.clip.filter(|id| id.0 != 0);
    all().find(|(_, c)| last.is_some_and(|id| id.0 == c.id.0)).or_else(|| all().min_by_key(|(_, c)| (c.position, c.track))).map(|(i, c)| (i, *c))
}

/// The pattern clips that overlap the opened one, by track and time.
pub fn overlapping(s: &State) -> Vec<Clip> {
    let Some((at, open)) = opened(s) else { return Vec::new() };
    let mut v: Vec<Clip> = clips(&s.session)
        .iter()
        .enumerate()
        .filter(|&(i, c)| i != at && is_pattern(c).is_some() && !c.muted && c.position < open.end() && c.end() > open.position)
        .map(|(_, c)| *c)
        .collect();
    v.sort_by_key(|c| (c.track, c.position));
    v
}

/// The notes of other patterns to show, at their place in this one; a note that began before it is cut there.
pub fn others(s: &State) -> Vec<Note> {
    if !s.piano.ghosts || s.piano.ghost.own_only {
        return Vec::new();
    }
    let Some((_, open)) = opened(s) else { return Vec::new() };
    let g = &s.piano.ghost;
    let origin = |c: &Clip| f64::from(c.position) - window(&s.session, c).0;
    let zero = origin(&open);
    let mut out = Vec::new();
    for c in overlapping(s) {
        if g.off_tracks.contains(&c.track) || g.off_clips.contains(&c.id.0) || c.source == open.source && origin(&c) == zero {
            continue;
        }
        let Some(p) = is_pattern(&c).and_then(|n| s.session.project.pattern(n)) else { continue };
        let (from, to) = window(&s.session, &c);
        let shift = origin(&c) - zero;
        for n in p.notes.iter().filter(|n| shows(s, n.channel) && !n.muted()) {
            let start = f64::from(n.position);
            if !(from..to).contains(&start) {
                continue;
            }
            let end = (start + f64::from(piano::shown_len(&s.session, n))).min(to) + shift;
            let start = (start + shift).max(0.0);
            if end > start {
                out.push(Note { position: start.round() as u32, length: ((end - start).round() as u32).max(1), ..*n });
            }
        }
    }
    out
}

/// The channels with notes the piano roll could show as ghosts, in the rack's order: index and name.
pub fn channels(s: &State) -> Vec<(u16, String)> {
    let own = piano::channel(s);
    let mut with: BTreeSet<u16> = piano::notes(&s.session).iter().map(|n| n.channel).filter(|c| Some(*c) != own).collect();
    for p in overlapping(s).iter().filter_map(is_pattern).filter_map(|n| s.session.project.pattern(n)) {
        with.extend(p.notes.iter().map(|n| n.channel));
    }
    let rack = s.session.project.channels.iter().enumerate();
    rack.filter(|(_, c)| with.contains(&c.index)).map(|(row, c)| (c.index, crate::edit::rack::channel_name(&s.session, row))).collect()
}

/// The ghost notes button's right-click menu.
pub fn menu(s: &State, x: f32, y: f32) -> Popup {
    let g = &s.piano.ghost;
    let check = |label: String, c: GCmd, on: bool| PItem::new(label, Cmd::Ghosts(c)).mark(Mark::Check(on));
    let sub = |label: &'static str, items: Vec<PItem>| if items.is_empty() { PItem::new(label, Cmd::Nothing).off() } else { PItem::sub(label, items) };
    let over = overlapping(s);
    let tracks: BTreeSet<u16> = over.iter().map(|c| c.track).collect();
    let items = vec![
        PItem::new("Show all", Cmd::Ghosts(GCmd::All(true))),
        PItem::new("Show none", Cmd::Ghosts(GCmd::All(false))).key("Alt+V"),
        PItem::new("Notes of other patterns", Cmd::Ghosts(GCmd::Patterns)).mark(Mark::Check(!g.own_only)),
        PItem::new("Channel list", Cmd::Ghosts(GCmd::Panel)).mark(Mark::Check(g.panel)),
        PItem::sep(),
        sub("Ghost channels", channels(s).into_iter().map(|(ch, name)| check(name, GCmd::Channel(ch), !g.off_channels.contains(&ch))).collect()),
        sub("Ghost tracks", tracks.into_iter().map(|t| check(track_shown(&s.session, t), GCmd::Track(t), !g.off_tracks.contains(&t))).collect()),
        sub(
            "Ghost pattern clips",
            over.iter()
                .map(|c| {
                    let name = crate::edit::patterns::name_of(&s.session, is_pattern(c).unwrap_or(1));
                    check(format!("{} / {}", track_shown(&s.session, c.track), name), GCmd::Clip(c.id.0), !g.off_clips.contains(&c.id.0))
                })
                .collect(),
        ),
    ];
    Popup { x, y, items, sub: None, scroll: [0; 2] }
}

fn flip<T: Ord>(set: &mut BTreeSet<T>, v: T) {
    if let Some(v) = (!set.remove(&v)).then_some(v) {
        set.insert(v);
    }
}

pub fn run(app: &mut App, c: GCmd) {
    let p = &mut app.state.piano;
    let g = &mut p.ghost;
    match c {
        GCmd::All(on) => {
            p.ghosts = on;
            if on {
                *g = GhostUi { panel: g.panel, clip: g.clip, ..GhostUi::default() };
            }
        }
        GCmd::Patterns => g.own_only = !g.own_only,
        GCmd::Panel => g.panel = !g.panel,
        GCmd::Channel(ch) => flip(&mut g.off_channels, ch),
        GCmd::Clip(id) => flip(&mut g.off_clips, id),
        // With several playlist tracks selected, all of them.
        GCmd::Track(t) => {
            let on = g.off_tracks.contains(&t);
            for t in crate::playlist::tracks_with(&app.state, t) {
                let off = &mut app.state.piano.ghost.off_tracks;
                if on { off.remove(&t) } else { off.insert(t) };
            }
        }
    }
    app.invalidate();
}
