// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `playlist` and `arrangement`. Tracks are numbered from 1. The live functions are those of performance mode: a
//! track's blocks are its slots, one for each column of the zone (`crate::perform_ui`).

use std::time::{Duration, Instant};

use os_model::PerfSettings;

use super::{Answer, App, Args, Command, NOTHING, color, edit, hex, is, out_of_range, transport, unknown};
use crate::app::{Scroll, State};
use crate::edit::playlist as model;
use crate::perform_ui as live;
use crate::playlist::PlTool;

/// `Command::SetPlaylistTrack` for track `$t` (from 0) with the settings given.
macro_rules! track {
    ($app:expr, $t:expr, $name:literal, $($f:ident: $v:expr),+) => {{
        let values = ($(Some($v),)+);
        let mut c = crate::playlist::track_cmd($t);
        if let Command::SetPlaylistTrack { $($f,)+ .. } = &mut c {
            ($(*$f,)+) = values;
        }
        edit($app, $name, vec![c])
    }};
}

const FILLED: i64 = 1;
const SCHEDULED: i64 = 2;
const PLAYING: i64 = 4;

/// The track that index `v` names, from 0.
fn track(v: i64) -> Result<u16, String> {
    u16::try_from(v - 1).ok().filter(|&t| t < crate::playlist::TRACKS).ok_or_else(out_of_range)
}

fn perf(s: &State, t: u16) -> PerfSettings {
    model::track_info(&s.session, t).map(|i| i.perf).unwrap_or_default()
}

/// The play position while playing.
fn now(s: &State) -> Option<u32> {
    s.session.transport.playing().then(|| s.session.transport.tick().max(0.0) as u32)
}

/// The first clip of track `t`'s block `column`.
fn clip_in(s: &State, t: u16, column: usize) -> Option<usize> {
    (0..model::clips(&s.session).len()).filter(|&i| live::slot_of(s, i) == Some((t, column))).min_by_key(|&i| model::clips(&s.session)[i].position)
}

/// Whether track `t`'s block `column` (`None`: any) is filled, scheduled, playing.
fn status(s: &State, t: u16, column: Option<usize>) -> i64 {
    let filled = match column {
        Some(c) => clip_in(s, t, c).is_some(),
        None => live::zone(s).is_some_and(|z| model::clips(&s.session).iter().any(|c| c.track == t && c.position < z)),
    };
    let mut flags = if filled { FILLED } else { 0 };
    if let Some(l) = s.session.perform.live.get(&t).filter(|l| column.is_none_or(|c| c == l.column)) {
        match now(s) {
            Some(at) if at >= l.until() => {}
            Some(at) if l.pass_at(at).is_some() => flags |= PLAYING,
            _ => flags |= SCHEDULED,
        }
    }
    flags
}

/// Status `flags` as `midi.LB_Status_*` mode `mode` gives them.
fn in_mode(flags: i64, mode: i64) -> i64 {
    match mode {
        1 if flags & PLAYING != 0 => 2,
        1 if flags & SCHEDULED != 0 => 3,
        2 if flags & (PLAYING | SCHEDULED) != 0 => 2,
        1 | 2 => flags & FILLED,
        _ => flags,
    }
}

/// `patterns.getBlockSetStatus`: what the blocks from (`left`, `top`) up to (`right`, `bottom`) are doing.
pub(super) fn block_status(s: &State, left: i64, top: i64, right: i64, bottom: i64) -> i64 {
    let columns = live::columns(s).len() as i64;
    let mut all = 0;
    for t in top.max(1)..bottom.min(i64::from(crate::playlist::TRACKS) + 1) {
        let Ok(t) = track(t) else { continue };
        if status(s, t, None) == 0 {
            continue;
        }
        for c in left.max(0)..right.min(columns) {
            all |= status(s, t, Some(c as usize));
        }
    }
    in_mode(all, 2)
}

pub(super) fn call(app: &mut App, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    match f {
        "getDisplayZone" => {
            let zone = app.midi_script.zone.filter(|z| z.1.is_none_or(|t| t > Instant::now()));
            return is(i32::from(zone.is_some()));
        }
        "lockDisplayZone" => {
            if !a.on(1) {
                app.midi_script.zone = None;
            }
            return NOTHING;
        }
        "liveDisplayZone" => {
            let area = [a.int(0)?, a.int(1)?, a.int(2)?, a.int(3)?];
            let ms = a.int(4)?.clamp(0, 600_000) as u64;
            app.midi_script.zone = (area[2] > area[0] && area[3] > area[1])
                .then(|| (area, (ms > 0).then(|| Instant::now() + Duration::from_millis(ms))));
            return NOTHING;
        }
        "refreshLiveClips" => {
            app.invalidate();
            return NOTHING;
        }
        "getVisTimeBar" | "getVisTimeStep" | "getVisTimeTick" => {
            let at = transport::position(s);
            let (bar, step) = (s.session.project.bar_ticks().max(1), transport::step_ticks(s) as u32);
            return is(match f {
                "getVisTimeBar" => at / bar,
                "getVisTimeStep" => at % bar / step,
                _ => at % bar % step,
            });
        }
        "getPerformanceModeState" => return is(i32::from(live::on(s))),
        "getSongStartTickPos" => return is(model::start_marker(&s.session).unwrap_or(0)),
        "liveBlockNumToTime" => {
            let i = usize::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            return is(live::columns(s).get(i).copied().or(live::zone(s)).unwrap_or(0));
        }
        "liveTimeToBlockNum" => {
            let at = u32::try_from(a.int(0)?).unwrap_or(0);
            let cols = live::columns(s);
            return is(if cols.is_empty() { -1 } else { crate::perform::column_of(&cols, at) as i64 });
        }
        "scrollTo" => {
            // The first and last bar and track to show: the first ones come to the corner.
            let (bar, t) = (a.int(1)?.max(0) as f32, a.int(2)?.max(0) as f32);
            let (x, y) = (bar * app.state.playlist_bar_w, t * app.state.playlist.row_h);
            app.scroll_set(Scroll::PlaylistX, x);
            app.scroll_set(Scroll::PlaylistY, y);
            app.invalidate();
            return NOTHING;
        }
        "trackCount" => return is(crate::playlist::TRACKS),
        "selectAll" | "deselectAll" => {
            let all = if f == "selectAll" { (0..crate::playlist::TRACKS).collect() } else { Default::default() };
            app.state.playlist.picked = Some((s.playlist.track, all));
            app.invalidate();
            return NOTHING;
        }
        "selectTool" => {
            let tool = usize::try_from(a.int(0)?).ok().and_then(|i| PlTool::ALL.get(i)).ok_or_else(out_of_range)?;
            app.state.playlist.tool = *tool;
            app.invalidate();
            return NOTHING;
        }
        _ => {}
    }

    let t = track(a.int(0)?)?;
    let info = model::track_info(&s.session, t);
    let set = perf(s, t);
    match f {
        "getLiveLoopMode" => is(i32::from(set.motion)),
        "getLiveTriggerMode" => is(i32::from(set.press)),
        "getLivePosSnap" => is(i32::from(set.position_sync)),
        "getLiveTrigSnap" => is(i32::from(set.trigger_sync)),
        "incLiveLoopMode" => {
            let v = next(set.motion, a.int(1)?, PerfSettings::MOTIONS.len());
            track!(app, t, "Performance settings", motion: v)
        }
        "incLiveTrigMode" => {
            let v = next(set.press, a.int(1)?, PerfSettings::PRESSES.len());
            track!(app, t, "Performance settings", press: v)
        }
        "incLivePosSnap" => {
            let v = next(set.position_sync, a.int(1)?, PerfSettings::SYNCS.len());
            track!(app, t, "Performance settings", position_sync: v)
        }
        "incLiveTrigSnap" => {
            let v = next(set.trigger_sync, a.int(1)?, PerfSettings::SYNCS.len());
            track!(app, t, "Performance settings", trigger_sync: v)
        }
        "getLiveStatus" => is(in_mode(status(s, t, None), a.int(1)?)),
        "getLiveBlockStatus" => {
            let c = usize::try_from(a.int(1)?).map_err(|_| out_of_range())?;
            is(in_mode(status(s, t, Some(c)), a.int(2)?))
        }
        "getLiveBlockColor" => {
            let c = usize::try_from(a.int(1)?).map_err(|_| out_of_range())?;
            let clip = clip_in(s, t, c).map(|i| model::clips(&s.session)[i]);
            is(clip.map_or(0, |c| color(model::source_color(&s.session, c.source))))
        }
        "triggerLiveClip" => {
            trigger(app, t, a.int(1)?, a.int(2)?);
            NOTHING
        }
        "getTrackName" => is(model::track_name(&s.session, t)),
        "setTrackName" => {
            let name = a.str(1)?.to_string();
            track!(app, t, "Playlist track name", name: name)
        }
        "getTrackColor" => is(color(info.and_then(|i| i.color))),
        "setTrackColor" => {
            let c = hex(a.int(1)?);
            track!(app, t, "Playlist track color", color: c)
        }
        "isTrackMuted" => is(!model::track_on(&s.session, t)),
        "muteTrack" => {
            let muted = !model::track_on(&s.session, t);
            if a.switch(1, muted)? != muted {
                crate::playlist::toggle_track(&mut app.state, t);
                app.invalidate();
            }
            NOTHING
        }
        "isTrackMuteLock" => is(info.is_some_and(|i| i.locked)),
        "muteTrackLock" => {
            let locked = !info.is_some_and(|i| i.locked);
            track!(app, t, "Lock mute state", locked: locked)
        }
        "isTrackSolo" => is(solo(s, t)),
        "soloTrack" => {
            let now = solo(s, t);
            if a.switch(1, now)? != now {
                crate::playlist::toggle_solo(&mut app.state, t);
                app.invalidate();
            }
            NOTHING
        }
        "isTrackSelected" => is(crate::playlist::track_selected(s, t)),
        "selectTrack" => {
            let mut all = crate::playlist::tracks_selected(s);
            if !all.remove(&t) {
                all.insert(t);
                app.state.playlist.track = t;
            }
            app.state.playlist.picked = Some((app.state.playlist.track, all));
            app.invalidate();
            NOTHING
        }
        "getTrackActivityLevel" | "getTrackActivityLevelVis" => {
            let song = now(s).filter(|_| s.session.transport.song() && model::track_on(&s.session, t));
            let plays = song.is_some_and(|at| {
                model::clips(&s.session).iter().any(|c| c.track == t && !c.muted && (c.position..c.position + c.length).contains(&at))
                    || s.session.perform.live.get(&t).is_some_and(|l| l.pass_at(at).is_some())
            });
            is(if plays { 1.0 } else { 0.0 })
        }
        _ => unknown(),
    }
}

/// Setting `v` of `n` choices, `by` on, wrapping.
fn next(v: u8, by: i64, n: usize) -> u8 {
    (i64::from(v) + by).rem_euclid(n.max(1) as i64) as u8
}

fn solo(s: &State, t: u16) -> bool {
    model::track_on(&s.session, t) && s.playlist.solo.as_ref().is_some_and(|x| x.0 == t)
}

/// Block `block` of track `t` starts, or with -1 the track's stops, by the flags `midi.TLC_*`.
fn trigger(app: &mut App, t: u16, block: i64, flags: i64) {
    const MUTE_OTHERS: i64 = 1;
    const QUEUE: i64 = 4;
    const NO_SNAP: i64 = 16;
    const RELEASE: i64 = 32;
    const COLUMN: i64 = 128 | 256;
    let s = &mut app.state;
    let (at, instant) = (now(s), flags & NO_SNAP != 0);
    let message = match usize::try_from(block) {
        Err(_) => {
            live::stop(s, t, at, instant);
            None
        }
        Ok(_) if flags & RELEASE != 0 => {
            // Letting go stops what plays only while held.
            if matches!(perf(s, t).press, 1 | 2) {
                live::stop(s, t, at, instant);
            }
            None
        }
        Ok(c) if flags & COLUMN != 0 => live::trigger_scene(s, c, at, instant, flags & MUTE_OTHERS == 0),
        Ok(c) => match clip_in(s, t, c) {
            Some(i) => live::trigger(s, i, at, instant, flags & QUEUE != 0),
            None => {
                live::stop(s, t, at, instant);
                None
            }
        },
    };
    if message.is_some() {
        s.message = message;
    }
    app.invalidate();
}

/// A time marker at tick `at`.
pub(super) fn add_marker(app: &mut App, at: u32, name: &str) -> Answer {
    let marker = crate::control::command::MarkerIn { position: at, name: Some(name.into()), ..Default::default() };
    edit(app, "Add time marker", vec![Command::AddMarker { marker }])
}

pub(super) fn arrangement(app: &mut App, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    match f {
        "currentTime" => {
            let at = transport::position(s);
            let unit = if a.on(0) { crate::playlist::snap_unit(s, s.playlist_bar_w).max(1) } else { 1 };
            is(at / unit * unit)
        }
        "currentTimeHint" => {
            let at = u32::try_from(a.int(1)?).unwrap_or(0);
            is(transport::hint(s, at))
        }
        "jumpToMarker" => {
            transport::jump_to_marker(app, a.int(0)?, a.on(1));
            NOTHING
        }
        "getMarkerName" => {
            let i = usize::try_from(a.int(0)?).ok();
            is(i.and_then(|i| transport::markers(s).into_iter().nth(i)).map_or(String::new(), |m| m.1))
        }
        "addAutoTimeMarker" => {
            let at = u32::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            add_marker(app, at, a.str(1)?)
        }
        "selectionStart" => is(s.playlist.range.map_or(-1, |r| i64::from(r.0))),
        "selectionEnd" => is(s.playlist.range.map_or(-1, |r| i64::from(r.1))),
        "liveSelection" => {
            let at = u32::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            let now = s.playlist.range;
            app.state.playlist.range = Some(match (a.on(1), now) {
                (true, Some((start, _))) => (start.min(at), at.max(start.min(at) + 1)),
                (true, None) => (0, at.max(1)),
                (false, Some((_, end))) if end > at => (at, end),
                (false, _) => (at, at + app.state.session.project.bar_ticks().max(1)),
            });
            app.invalidate();
            NOTHING
        }
        "liveSelectionStart" => is(s.playlist.range.map_or(-1, |r| i64::from(r.0))),
        _ => unknown(),
    }
}
