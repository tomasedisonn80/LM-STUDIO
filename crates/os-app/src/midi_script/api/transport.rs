// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `transport`, and the commands of `transport.globalTransport` that `ui` has functions for too.

use std::time::{Duration, Instant};

use super::{Answer, App, Args, Device, NOTHING, is, unknown};
use crate::app::{Action, State, Win};
use crate::keys::{Key, NamedKey};
use crate::record::Opt;
use crate::song_pos_ui;

/// `midi.GT_Global`: Lemon Studio took the command. `GT_Cannot`: it has none like it.
const TOOK: i64 = 8;
const CANNOT: i64 = -1;
/// How fast `rewind` and `fastForward` go, in beats per second.
const WIND: f64 = 16.0;

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    match f {
        "start" => act(app, Action::Play),
        "stop" => act(app, Action::Stop),
        "record" => {
            app.toggle_record();
            NOTHING
        }
        "isPlaying" => is(s.session.transport.playing()),
        "isRecording" => is(s.session.rec.armed),
        "getLoopMode" => is(i32::from(s.song_mode())),
        "setLoopMode" => {
            let song = !s.song_mode();
            act(app, Action::PatSong(song))
        }
        "globalTransport" => is(command(app, a.int(0)?, a.int(1)?)?),
        "getSongPos" => {
            let at = position(s);
            if a.int(0)? < 0 {
                let length = length(s);
                return is(if length == 0 { 0.0 } else { (f64::from(at) / f64::from(length)).min(1.0) });
            }
            is(in_unit(s, at, a.int(0)?)?)
        }
        "setSongPos" => {
            let (to, length) = (a.float(0)?.max(0.0), f64::from(length(s)));
            let ticks = match a.int(1)? {
                -1 => to.min(1.0) * length,
                0 => to / 1000.0 / crate::edit::playlist::secs_per_tick(&s.session),
                1 => to / crate::edit::playlist::secs_per_tick(&s.session),
                2 => to,
                3 => to * f64::from(s.session.project.bar_ticks()),
                4 => to * step_ticks(s),
                5 => to,
                _ => return Err("Unknown position mode".into()),
            };
            seek(app, ticks);
            NOTHING
        }
        "getSongLength" => is(in_unit(s, length(s), a.int(0)?)?),
        "getSongPosHint" => is(hint(s, position(s))),
        "markerJumpJog" => {
            jump_to_marker(app, a.int(0)?, false);
            NOTHING
        }
        "markerSelJog" => {
            jump_to_marker(app, a.int(0)?, true);
            NOTHING
        }
        "getHWBeatLEDState" => is(beat_light(s)),
        "rewind" => wind(app, -WIND, a.on(0)),
        "fastForward" => wind(app, WIND, a.on(0)),
        // Speed 1 is that of playback.
        "continuousMove" | "continuousMovePos" => {
            let beats = s.tempo() / 60.0;
            wind(app, a.float(0)? * beats, a.on(1))
        }
        "setPlaybackSpeed" => {
            // Times the tempo, a quarter to four; it ends with the script.
            let speed = a.float(0)? as f32;
            if !speed.is_finite() || speed <= 0.0 {
                return Err("The speed must be more than 0".into());
            }
            let speeds = os_engine::engine::SPEEDS;
            crate::transport::speed_flag().store(speed.clamp(*speeds.start(), *speeds.end()).to_bits(), std::sync::atomic::Ordering::Relaxed);
            d.speed = true;
            NOTHING
        }
        _ => unknown(),
    }
}

fn act(app: &mut App, action: Action) -> Answer {
    app.act(action);
    app.invalidate();
    NOTHING
}

/// The play position, in ticks.
pub(super) fn position(s: &State) -> u32 {
    let t = &s.session.transport;
    if t.playing() && t.song() == s.song_mode() { t.tick().max(0.0) as u32 } else { song_pos_ui::stored(s) }
}

fn length(s: &State) -> u32 {
    song_pos_ui::range(s).unwrap_or(0)
}

pub(super) fn step_ticks(s: &State) -> f64 {
    f64::from(crate::edit::rack::per_step(&s.session).max(1))
}

/// Tick `at` in the unit of `midi.SONGLENGTH_*`: bars, steps and ticks are the parts of one position.
fn in_unit(s: &State, at: u32, unit: i64) -> Result<i64, String> {
    let bar = s.session.project.bar_ticks().max(1);
    let step = step_ticks(s) as u32;
    let secs = f64::from(at) * crate::edit::playlist::secs_per_tick(&s.session);
    Ok(match unit {
        0 => (secs * 1000.0) as i64,
        1 => secs as i64,
        2 => i64::from(at),
        3 => i64::from(at / bar) + 1,
        4 => i64::from(at % bar / step) + 1,
        5 => i64::from(at % bar % step),
        _ => return Err("Unknown position mode".into()),
    })
}

/// Tick `at` as the clock shows it.
pub(super) fn hint(s: &State, at: u32) -> String {
    let secs = f64::from(at) * crate::edit::playlist::secs_per_tick(&s.session);
    let ticks = f64::from(at) * 96.0 / f64::from(s.session.project.ppq.max(1));
    let (x, y, z) = s.clock.reading(secs, ticks, s.session.project.signature().unwrap_or((4, 4)));
    format!("{x}:{y:02}:{z:02}")
}

pub(super) fn seek(app: &mut App, ticks: f64) {
    let last = f64::from(length(&app.state).saturating_sub(1));
    // Song position past the end is allowed in song mode only while the song is longer, as on the ruler.
    app.set_song_pos(ticks.round().clamp(0.0, last.max(0.0)) as u32, true);
    app.invalidate();
}

/// The beat light: 1 on a bar's first beat, 2 on the others, 0 between them and while stopped.
pub(in super::super) fn beat_light(s: &State) -> i64 {
    let t = &s.session.transport;
    if !t.playing() {
        return 0;
    }
    let (tick, ppq) = (t.tick().max(0.0) as u32, u32::from(s.session.project.ppq.max(1)));
    match () {
        () if tick % ppq >= ppq / 2 => 0,
        () if tick % s.session.project.bar_ticks().max(1) < ppq => 1,
        () => 2,
    }
}

/// Starts moving the position at `beats` a second, or with `on` false stops.
fn wind(app: &mut App, beats: f64, on: bool) -> Answer {
    app.midi_script.moving = (on && beats != 0.0).then(|| (beats, Instant::now()));
    NOTHING
}

/// The position moves on while `wind` is on.
pub(in super::super) fn keep_moving(app: &mut App) {
    let Some((beats, since)) = app.midi_script.moving else { return };
    let ticks = beats * f64::from(app.state.session.project.ppq) * since.elapsed().as_secs_f64();
    if since.elapsed() < Duration::from_millis(50) || ticks.abs() < 1.0 {
        return;
    }
    app.midi_script.moving = Some((beats, Instant::now()));
    let to = f64::from(position(&app.state)) + ticks;
    seek(app, to);
}

/// The song's time markers, in order.
pub(super) fn markers(s: &State) -> Vec<(u32, String)> {
    let mut all: Vec<(u32, String)> = crate::edit::playlist::markers(&s.session).iter()
        .filter(|m| m.kind != os_model::TimeMarker::SIGNATURE)
        .map(|m| (m.position, m.name.clone()))
        .collect();
    all.sort_by_key(|m| m.0);
    all
}

/// To the marker `by` places on from here; with `select`, the playlist selection becomes the part it starts.
pub(super) fn jump_to_marker(app: &mut App, by: i64, select: bool) {
    let all = markers(&app.state);
    let here = position(&app.state);
    let next = if by > 0 {
        all.iter().filter(|m| m.0 > here).nth(by as usize - 1)
    } else {
        // Shortly after a marker, back goes to the one before it.
        let near = u32::from(app.state.session.project.ppq) / 2;
        let playing = app.state.session.transport.playing();
        all.iter().rev().filter(|m| if playing { m.0 + near < here } else { m.0 < here }).nth((-by).max(1) as usize - 1)
    };
    let Some(&(at, _)) = next.filter(|_| by != 0) else { return };
    if select {
        let end = all.iter().map(|m| m.0).find(|&m| m > at).unwrap_or_else(|| length(&app.state)).max(at + 1);
        app.state.playlist.range = Some((at, end));
    }
    seek(app, f64::from(at));
}

fn press(app: &mut App, key: NamedKey) {
    app.key(&Key::Named(key), false, false);
}

/// Ctrl and a letter.
pub(super) fn shortcut(app: &mut App, letter: &str) {
    app.key(&Key::Character(letter.into()), true, false);
}

fn times(app: &mut App, value: i64, forward: NamedKey, back: NamedKey) {
    for _ in 0..value.unsigned_abs().min(64) {
        press(app, if value > 0 { forward } else { back });
    }
}

fn option(app: &mut App, o: Opt) {
    app.toggle_record_option(o);
}

/// The windows that `nextWindow` goes through.
pub(super) const WINDOWS: [Win; 5] = [Win::Mixer, Win::ChannelRack, Win::Playlist, Win::PianoRoll, Win::Browser];

/// The window in front, unless none has the focus.
pub(super) fn focused(s: &State) -> Option<Win> {
    s.z.last().copied().filter(|_| !s.no_focus)
}

/// `midi.FPT_*` command `c`. Buttons send 1 (or more) when pressed and 0 when let go, which does nothing here but for
/// the ones held down; the jogs send how far they turned.
pub(super) fn command(app: &mut App, c: i64, value: i64) -> Result<i64, String> {
    const HELD: [i64; 3] = [4, 13, 14];
    if value == 0 && !HELD.contains(&c) {
        return Ok(TOOK);
    }
    match c {
        // Jog, Jog2, Strip, StripJog, MoveJog.
        0 | 1 | 3 | 8 => jog(app, value),
        2 => {
            let to = value as f64 / 65536.0 * f64::from(length(&app.state));
            seek(app, to);
        }
        4 => return Ok(CANNOT),
        5 => times(app, 1, NamedKey::ArrowUp, NamedKey::ArrowUp),
        6 => times(app, 1, NamedKey::ArrowDown, NamedKey::ArrowDown),
        7 => times(app, value, NamedKey::ArrowDown, NamedKey::ArrowUp),
        10 => app.act(Action::Play),
        11 => app.act(Action::Stop),
        12 => app.toggle_record(),
        13 | 14 => {
            wind(app, if c == 13 { -WIND } else { WIND }, value != 0)?;
        }
        15 | 17 => {
            let song = !app.state.song_mode();
            app.act(Action::PatSong(song));
        }
        16 => {
            let track = app.state.selected_mixer;
            super::mixer::mute(app, track, None)?;
        }
        20 => said(app, crate::history_ui::ctrl_z),
        21 => said(app, crate::history_ui::undo),
        22 => {
            for _ in 0..value.unsigned_abs().min(64) {
                said(app, if value > 0 { crate::history_ui::redo } else { crate::history_ui::undo });
            }
        }
        30 | 31 | 32 => punch(app, c),
        33 | 34 => {
            let at = position(&app.state);
            super::playlist::add_marker(app, at, "")?;
        }
        35 | 36 => jump_to_marker(app, value, c == 36),
        40 => press(app, NamedKey::ArrowUp),
        41 => press(app, NamedKey::ArrowDown),
        42 => press(app, NamedKey::ArrowLeft),
        43 => press(app, NamedKey::ArrowRight),
        44 | 45 => zoom(app, value, c == 45),
        48 => {
            let m = crate::snap::toggle(&mut app.state);
            app.state.message = Some(m);
        }
        49 => {
            let m = crate::snap::wheel(&mut app.state, -(value.clamp(-14, 14) as i32));
            app.state.message = Some(m);
        }
        50 => shortcut(app, "x"),
        51 => shortcut(app, "c"),
        52 => shortcut(app, "v"),
        53 => press(app, NamedKey::Insert),
        54 => press(app, NamedKey::Delete),
        58 => next_window(app, 1),
        59 => next_window(app, value),
        60..=71 => {
            use NamedKey::{F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12};
            press(app, [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12][c as usize - 60]);
        }
        80 | 82 => press(app, NamedKey::Enter),
        81 | 83 => press(app, NamedKey::Escape),
        92 => shortcut(app, "s"),
        93 => shortcut(app, "n"),
        100 => {
            let n = (i64::from(app.state.pattern()) + value).clamp(1, i64::from(crate::edit::patterns::MAX));
            crate::patterns::select(&mut app.state, n as u16);
        }
        101 => {
            let last = i64::from(crate::mixer::inserts(&app.state.session)) + 1;
            let track = (i64::from(app.state.selected_mixer) + value).clamp(0, last) as u16;
            super::mixer::select_only(app, track);
        }
        102 => super::channels::select_next(app, value),
        105 => {
            // In tenths, as the jog of FL Studio's surfaces.
            let bpm = app.state.tempo() + value as f64 / 10.0;
            crate::typein_ui::set_tempo_in(&mut app.state, bpm, Some(crate::history::Run::Tempo));
        }
        106 => app.tap_tempo(),
        107 | 108 => {
            let ticks = f64::from(position(&app.state)) + if c == 107 { -1.0 } else { 1.0 };
            seek(app, ticks);
        }
        110 => app.act(Action::Metronome),
        111 => option(app, Opt::Wait),
        112 => option(app, Opt::Blend),
        113 => option(app, Opt::Loop),
        114 => app.toggle_step_edit(),
        115 => option(app, Opt::Precount),
        120 | 121 => return Ok(CANNOT),
        122 => {
            let to = super::events::level(&app.state, os_model::target::MAIN_SWING).unwrap_or(0.0) + value as f64 / 128.0;
            super::events::set(app, os_model::target::MAIN_SWING, to)?;
        }
        123 => {
            let all: Vec<u16> = app.state.session.project.arrangements.iter().map(|a| a.number).collect();
            let now = app.state.session.project.arrangement().and_then(|n| all.iter().position(|&x| x == n.number)).unwrap_or(0);
            let to = (now as i64 + value).clamp(0, all.len().max(1) as i64 - 1) as usize;
            if let Some(&n) = all.get(to) {
                crate::playlist::show_arrangement(&mut app.state, n);
            }
        }
        // The menus of the right mouse button need a place to open at.
        _ => return Ok(CANNOT),
    }
    app.invalidate();
    Ok(TOOK)
}

fn said(app: &mut App, f: fn(&mut State) -> Option<String>) {
    let message = f(&mut app.state);
    if message.is_some() {
        app.state.message = message;
    }
}

/// The song position moves by `value` steps, or what the focused window's jog moves: the mixer's track, the rack's
/// channel, the browser's row.
pub(super) fn jog(app: &mut App, value: i64) {
    match focused(&app.state) {
        Some(Win::Mixer) => {
            let _ = command(app, 101, value);
        }
        Some(Win::ChannelRack) => super::channels::select_next(app, value),
        Some(Win::Browser) => times(app, value, NamedKey::ArrowDown, NamedKey::ArrowUp),
        _ => {
            let to = f64::from(position(&app.state)) + value as f64 * step_ticks(&app.state);
            seek(app, to);
        }
    }
}

/// Punch in and out: the ends of the playlist selection.
fn punch(app: &mut App, c: i64) {
    let at = position(&app.state);
    let now = app.state.playlist.range;
    app.state.playlist.range = match (c, now) {
        (31, Some((_, end))) if end > at => Some((at, end)),
        (31, _) => Some((at, length(&app.state).max(at + 1))),
        (32, Some((start, _))) if start < at => Some((start, at)),
        (32, _) if at > 0 => Some((0, at)),
        _ => None,
    };
}

fn next_window(app: &mut App, by: i64) {
    let now = focused(&app.state).and_then(|w| WINDOWS.iter().position(|&x| x == w)).map_or(-1, |i| i as i64);
    let to = (now + by).rem_euclid(WINDOWS.len() as i64) as usize;
    app.state.raise(WINDOWS[to]);
}

/// The focused window's zoom, as its keys and wheel do it.
fn zoom(app: &mut App, value: i64, vertical: bool) {
    let f = 1.1f32.powi(value.clamp(-32, 32) as i32);
    let s = &mut app.state;
    match (focused(s), vertical) {
        (Some(Win::PianoRoll), false) => s.piano.px_per_beat = (s.piano.px_per_beat * f).clamp(4.0, 2000.0),
        (Some(Win::Playlist), false) => s.playlist_bar_w = (s.playlist_bar_w * f).clamp(4.0, 4000.0),
        (Some(Win::Playlist), true) => s.playlist.row_h = (s.playlist.row_h * f).clamp(16.0, 192.0),
        _ => {}
    }
}
