// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `channels`. An index counts the channels of the group shown in the rack, or with `useGlobalIndex` all of them.

use os_model::{ChannelKind, Note, target};

use super::mixer::put;
use super::patterns::on_pattern;
use super::{Answer, App, Args, Command, Device, NOTHING, Value, color, edit, events, hex, is, out_of_range, unknown};
use crate::app::{State, Win};
use crate::control::command::{LoopIn, NoteIn};
use crate::edit::rack as model;
use crate::rack::Tab;
use crate::session::Live;

const NOTES: &str = "Step sequencer edit";

/// `Command::SetChannel` for row `$r` with the settings given.
macro_rules! channel {
    ($app:expr, $r:expr, $name:literal, $($f:ident: $v:expr),+) => {{
        let values = ($(Some($v),)+);
        crate::mixer::track_ids(&mut $app.state);
        let id = $app.state.session.project.channels.get($r).ok_or_else(out_of_range)?.id.0;
        let mut c = Command::set_channel(id);
        if let Command::SetChannel { $($f,)+ .. } = &mut c {
            ($(*$f,)+) = values;
        }
        edit($app, $name, vec![c])
    }};
}

/// The row that index `v` names.
pub(super) fn row(s: &State, v: i64, global: bool) -> Result<usize, String> {
    let i = usize::try_from(v).map_err(|_| out_of_range())?;
    if global {
        return if i < s.session.project.channels.len() { Ok(i) } else { Err(out_of_range()) };
    }
    model::shown(&s.session).get(i).copied().ok_or_else(out_of_range)
}

fn step(v: i64) -> Result<u32, String> {
    u32::try_from(v).ok().filter(|&k| k < 1 << 16).ok_or_else(out_of_range)
}

/// Where the parameter `useGlobalIndex` of function `f` is.
fn global_at(f: &str) -> usize {
    match f {
        "isGridBitAssigned" | "getChannelName" | "getChannelColor" | "isChannelMuted" | "isChannelSolo" | "getChannelPan" | "getChannelType"
        | "isChannelSelected" | "selectOneChannel" | "getChannelMidiInPort" | "getTargetFxTrack" | "getRecEventId" | "focusEditor"
        | "getActivityLevel" | "getPlayingNotes" | "rerollLoopStarterLoop" => 1,
        "getGridBit" | "getGridBitWithLoop" | "setChannelName" | "setChannelColor" | "muteChannel" | "soloChannel" | "getChannelVolume"
        | "getChannelPitch" | "selectChannel" | "setTargetFxTrack" | "showEditor" | "showCSForm" | "quickQuantize" | "setNoteFeedback" => 2,
        "setGridBit" | "getCurrentStepParam" | "setChannelVolume" | "setChannelPan" => 3,
        "setChannelPitch" => 4,
        "setStepParameterByIndex" => 5,
        _ => usize::MAX,
    }
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    match f {
        "getStepParam" => {
            // Of the focused channel; the step counts from `offset` in rows of `padsStride` pads.
            let k = step(a.int(0)? + a.int(2)? + a.int(3)?)?;
            return is(step_value(s, s.selected_channel, k, a.int(1)?)?);
        }
        "updateGraphEditor" => {
            app.invalidate();
            return NOTHING;
        }
        "closeGraphEditor" => {
            app.finish_rack_graph();
            app.state.rack.graph_open = false;
            app.invalidate();
            return NOTHING;
        }
        "selectedChannel" | "channelNumber" => {
            let shown = model::shown(&s.session);
            let global = f == "selectedChannel" && a.on(2);
            let mut picked: Vec<usize> = s.rack.sel.iter().copied().filter(|r| global || shown.contains(r)).collect();
            if picked.is_empty() && !a.on(0) {
                picked = vec![s.selected_channel];
            }
            let r = picked.get(usize::try_from(a.int(1)?).unwrap_or(0)).or(picked.first());
            return is(r.and_then(|r| if global { Some(*r) } else { shown.iter().position(|x| x == r) }).map_or(-1, |i| i as i64));
        }
        "channelCount" => return is(if a.on(0) { s.session.project.channels.len() } else { model::shown(&s.session).len() }),
        "selectAll" => {
            app.state.rack.sel = model::shown(&app.state.session).into_iter().collect();
            app.invalidate();
            return NOTHING;
        }
        "deselectAll" => {
            app.state.rack.sel.clear();
            app.invalidate();
            return NOTHING;
        }
        // The global index of a channel of the group shown.
        "getChannelIndex" => return is(row(s, a.int(0)?, false)?),
        "incEventValue" => return events::incremented(s, a),
        "processRECEvent" => return events::process(app, a),
        "isHighLighted" => return is(app.midi_script.highlight.is_some_and(|t| t > std::time::Instant::now())),
        "showGraphEditor" => {
            let tab = usize::try_from(a.int(1)?).ok().and_then(|p| tab(p as i64)).ok_or("Unknown step parameter")?;
            let r = row(s, a.int(3)?, a.on(4))?;
            app.finish_rack_graph();
            app.focus_channel(r);
            app.state.rack.graph_open = true;
            app.state.rack.graph_tab = tab;
            app.invalidate();
            return NOTHING;
        }
        "isGraphEditorVisible" => return is(s.rack.graph_open && s.shown(Win::ChannelRack)),
        "midiNoteOn" => {
            let r = row(s, a.int(0)?, true)?;
            let key = u16::try_from(a.int(1)?).ok().filter(|&k| k < 132).ok_or_else(out_of_range)?;
            let velocity = a.int(2)?.clamp(0, 127) as u8;
            let midi = a.int(3)?.clamp(0, 15) as u8;
            app.state.session.sync_live();
            app.state.session.live(if velocity > 0 { Live::NoteOn { row: r, key, velocity, midi } } else { Live::NoteOff { row: r, key } });
            return NOTHING;
        }
        "getShuffle" => return is(events::level(s, target::MAIN_SWING).unwrap_or(0.0)),
        "setShuffle" => {
            events::set(app, target::MAIN_SWING, a.float(0)?)?;
            return NOTHING;
        }
        _ => {}
    }

    let r = row(s, a.int(0)?, a.on(global_at(f)))?;
    let ch = &s.session.project.channels[r];
    let index = ch.index;
    match f {
        "getGridBit" => is(i32::from(bit(s, r, step(a.int(1)?)?))),
        "getGridBitWithLoop" => {
            let k = step(a.int(1)?)?;
            is(i32::from(bit(s, r, k % model::row_len(&s.session, r).max(1))))
        }
        "setGridBit" => {
            let (k, on) = (step(a.int(1)?)?, a.on(2));
            if bit(s, r, k) != on {
                crate::rack::set_step(&mut app.state, r, k, on);
                app.invalidate();
            }
            NOTHING
        }
        "isGridBitAssigned" => is(!model::row_notes(&s.session, r).is_empty()),
        "getCurrentStepParam" => is(step_value(s, r, step(a.int(1)?)?, a.int(2)?)?),
        "setStepParameterByIndex" => {
            let n = super::patterns::number(a.int(1)?)?;
            let (k, param, value) = (step(a.int(2)?)?, a.int(3)?, a.int(4)?);
            let ps = model::per_step(&s.session).max(1);
            let notes = s.session.project.pattern(n).map(|p| p.notes.iter().filter(|x| x.channel == index).cloned().collect::<Vec<Note>>());
            let mut notes = notes.unwrap_or_default();
            let Some(note) = notes.iter_mut().find(|x| x.position / ps == k) else { return NOTHING };
            set_param(note, param, value, ps)?;
            put_notes(app, n, r, notes)
        }
        "getChannelName" => is(model::channel_name(&s.session, r)),
        "setChannelName" => {
            let name = a.str(1)?.to_string();
            channel!(app, r, "Channel name", name: name)
        }
        "getChannelColor" => is(color(ch.color)),
        "setChannelColor" => {
            let c = hex(a.int(1)?);
            channel!(app, r, "Channel color", color: c)
        }
        "isChannelMuted" => is(!ch.enabled),
        "muteChannel" => {
            let muted = a.switch(1, !ch.enabled)?;
            if muted == ch.enabled {
                crate::rack::toggle_mute(&mut app.state, r);
                app.invalidate();
            }
            NOTHING
        }
        "isChannelSolo" => is(model::solo_of(&s.session, r)),
        "soloChannel" => {
            let now = model::solo_of(&s.session, r);
            if a.switch(1, now)? != now {
                crate::rack::solo(&mut app.state, r);
                app.invalidate();
            }
            NOTHING
        }
        "getChannelVolume" => {
            is(if a.on(1) {
                if ch.volume <= 0.0 { -700.0 } else { os_engine::laws::channel_gain(ch.volume).log10() * 20.0 }
            } else {
                ch.volume
            })
        }
        "setChannelVolume" => put(app, d, target::channel(index, 0), a.float(1)?, a.int(2)?),
        "getChannelPan" => is(ch.pan),
        "setChannelPan" => put(app, d, target::channel(index, 1), 0.5 + a.float(1)? / 2.0, a.int(2)?),
        "getChannelPitch" => {
            let (cents, range) = (f64::from(ch.pitch_cents), pitch_range(ch));
            match a.int(1)? {
                0 => is((cents / 100.0 / range).clamp(-1.0, 1.0)),
                1 => is(cents / 100.0),
                2 => is(range as i64),
                _ => Err("Unknown pitch mode".into()),
            }
        }
        "setChannelPitch" => {
            // The unit: the knob's -1 to 1, semitones, or the range itself.
            let v = a.float(1)?;
            let semitones = match a.int(2)? {
                0 => v.clamp(-1.0, 1.0) * pitch_range(ch),
                1 => v,
                2 => {
                    let range = (v.clamp(1.0, 48.0)) as u8;
                    return channel!(app, r, "Channel pitch range", pitch_range: range);
                }
                _ => return Err("Unknown pitch unit".into()),
            };
            put(app, d, target::channel(index, 4), (semitones * 100.0 + 4800.0) / 9600.0, a.int(3)?)
        }
        "getChannelType" => is(match ch.kind {
            ChannelKind::Sampler => 0,
            ChannelKind::Plugin => 2,
            ChannelKind::Layer => 3,
            ChannelKind::AudioClip => 4,
            ChannelKind::Automation => 5,
            ChannelKind::Other(_) => 1,
        }),
        "isChannelSelected" => is(s.rack.sel.contains(&r)),
        "selectOneChannel" => {
            select_only(app, r);
            NOTHING
        }
        "selectChannel" => {
            let on = a.switch(1, s.rack.sel.contains(&r))?;
            if on {
                app.focus_channel(r);
                app.state.rack.sel.insert(r);
            } else {
                app.state.rack.sel.remove(&r);
            }
            app.invalidate();
            NOTHING
        }
        "getChannelMidiInPort" => is(s.session.midi_channel.filter(|&id| id == ch.id.0 && id != 0).map_or(-1, |_| 0)),
        "getTargetFxTrack" => is(ch.mixer_track),
        "setTargetFxTrack" => {
            let t = u16::try_from(a.int(1)?).ok().filter(|&t| t <= crate::edit::mixer::inserts(&s.session)).ok_or_else(out_of_range)?;
            crate::rack::set_mixer_track(&mut app.state, r, t, None);
            app.invalidate();
            NOTHING
        }
        "getRecEventId" => is(target::channel(index, 0)),
        "showEditor" | "focusEditor" => {
            let open = s.shown(Win::Hosted(r)) || s.shown(Win::Plugin) && s.plugin_channel == r;
            let on = if f == "focusEditor" { true } else { a.switch(1, open)? };
            if on != open {
                app.toggle_channel_window(r);
            }
            app.invalidate();
            NOTHING
        }
        "showCSForm" => {
            let open = s.shown(Win::Plugin) && s.plugin_channel == r;
            if a.switch(1, open)? != open {
                app.toggle_channel_window(r);
            }
            app.invalidate();
            NOTHING
        }
        "getActivityLevel" => is(if s.session.transport.sounding().iter().any(|n| usize::from(n.0) == r) { 1.0 } else { 0.0 }),
        "quickQuantize" => {
            let (starts, ps) = (a.on(1), model::per_step(&s.session).max(1));
            let mut notes = model::row_notes(&s.session, r);
            for n in &mut notes {
                n.position = (n.position + ps / 2) / ps * ps;
                if !starts {
                    n.length = ((n.length + ps / 2) / ps * ps).max(ps);
                }
            }
            let n = s.pattern().max(1);
            put_notes(app, n, r, notes)
        }
        "setNoteFeedback" => {
            if a.on(1) {
                let already = playing(s, r).into_iter().map(|n| n.0).collect();
                d.feedback.entry(index).or_insert(already);
            } else {
                d.feedback.remove(&index);
            }
            NOTHING
        }
        "getPlayingNotes" => {
            // Pairs of a note and its velocity, of the notes that started since the script asked for them.
            let Some(already) = d.feedback.get_mut(&index) else { return Ok(Value::Tuple(Vec::new())) };
            let now = playing(s, r);
            already.retain(|k| now.contains_key(k));
            let new = now.into_iter().filter(|n| !already.contains(&n.0));
            Ok(Value::Tuple(new.map(|(k, v)| Value::Tuple(vec![k.into(), i32::from(v).into()])).collect()))
        }
        "rerollLoopStarterLoop" => {
            let name = crate::loop_starter_ui::reroll(app, r)?;
            app.state.message = Some(format!("Replaced with {name}"));
            app.invalidate();
            NOTHING
        }
        _ => unknown(),
    }
}

/// The keys sounding on row `r`, by playback or held on a keyboard, with their velocities (0 to 128).
fn playing(s: &State, r: usize) -> std::collections::BTreeMap<u16, u8> {
    let index = s.session.project.channels[r].index;
    let held = s.session.rec.log.held().filter(|n| n.0 == index).map(|n| (n.1, n.2));
    let played = s.session.transport.sounding_velocities().into_iter().filter(|n| usize::from(n.0) == r).map(|n| (n.1, n.2));
    held.chain(played).collect()
}

/// The semitones either side of the pitch knob's middle.
fn pitch_range(ch: &os_model::Channel) -> f64 {
    f64::from(ch.misc.pitch_range).max(1.0)
}

fn bit(s: &State, r: usize, k: u32) -> bool {
    crate::rack::step_on(&model::row_notes(&s.session, r), s.session.project.channels[r].index, k, model::per_step(&s.session))
}

fn select_only(app: &mut App, r: usize) {
    app.focus_channel(r);
    app.state.rack.select_only(r);
    crate::rack::scroll_to_row(&mut app.state, r);
    app.invalidate();
}

/// The channel `by` rows on in the group shown is selected.
pub(super) fn select_next(app: &mut App, by: i64) {
    let shown = model::shown(&app.state.session);
    let now = shown.iter().position(|&r| r == app.state.selected_channel).unwrap_or(0) as i64;
    if let Some(&r) = shown.get((now + by).clamp(0, shown.len().max(1) as i64 - 1) as usize) {
        select_only(app, r);
    }
}

/// The graph editor's tab for step parameter `midi.p*`.
fn tab(param: i64) -> Option<Tab> {
    Some(match param {
        0 => Tab::Note,
        1 => Tab::Vel,
        2 => Tab::Rel,
        3 => Tab::Fine,
        4 => Tab::Pan,
        5 => Tab::X,
        6 => Tab::Y,
        7 => Tab::Shift,
        8 => Tab::Rep,
        _ => return None,
    })
}

/// Step parameter `param` of the step's note, in the note's own units; -1 without one.
fn step_value(s: &State, r: usize, k: u32, param: i64) -> Result<i64, String> {
    let ps = model::per_step(&s.session).max(1);
    tab(param).ok_or("Unknown step parameter")?;
    let notes = model::row_notes(&s.session, r);
    let Some(n) = notes.iter().find(|n| n.position / ps == k) else { return Ok(-1) };
    Ok(match param {
        0 => n.key.into(),
        1 => n.velocity.into(),
        2 => n.release.into(),
        3 => n.fine_pitch.into(),
        4 => n.pan.into(),
        5 => n.mod_x.into(),
        6 => n.mod_y.into(),
        7 => (n.position % ps).into(),
        _ => n.repeat.into(),
    })
}

fn set_param(n: &mut Note, param: i64, v: i64, ps: u32) -> Result<(), String> {
    let to = |max: u8| v.clamp(0, max.into()) as u8;
    match param {
        0 => n.key = v.clamp(0, 131) as u16,
        1 => n.velocity = to(128),
        2 => n.release = to(128),
        3 => n.fine_pitch = to(240),
        4 => n.pan = to(128),
        5 => n.mod_x = to(255),
        6 => n.mod_y = to(255),
        7 => n.position = n.position / ps * ps + v.clamp(0, i64::from(ps) - 1) as u32,
        8 => n.repeat = to(14),
        _ => return Err("Unknown step parameter".into()),
    }
    Ok(())
}

/// Row `r`'s notes in pattern `n` become `notes`.
fn put_notes(app: &mut App, n: u16, r: usize, notes: Vec<Note>) -> Answer {
    on_pattern(app, n, NOTES, |s, pattern| {
        let channel = s.session.project.channels[r].id.0;
        vec![Command::SetNotes { pattern, channel: Some(channel), notes: notes.iter().map(|x| NoteIn::of(x, channel)).collect() }]
    })
}

/// `patterns.setChannelLoop`: row `r` loops after `steps` steps, 0 not at all. What its loop box then shows.
pub(super) fn set_loop(app: &mut App, r: usize, steps: i64) -> Answer {
    let n = app.state.pattern().max(1);
    let value = u32::try_from(steps).ok().filter(|&v| v > 0);
    on_pattern(app, n, "Step sequencer looping", |s, pattern| {
        vec![Command::SetLoops { pattern, mode: Some(0), loops: vec![LoopIn { channel: s.session.project.channels[r].id.0, value }] }]
    })?;
    is(value.map_or("-".to_string(), |v| v.to_string()))
}

/// `patterns.burnLoop`: row `r`'s loop becomes notes up to the pattern's length, and it stops looping.
pub(super) fn burn_loop(app: &mut App, r: usize) -> Answer {
    if model::loop_span(&app.state.session, r).is_none() {
        return NOTHING;
    }
    let mut project = (*app.state.session.project).clone();
    model::expand_loops(&mut project, Some(&[r]));
    let n = app.state.pattern().max(1);
    let index = project.channels[r].index;
    let notes: Vec<Note> = project.pattern(n).map(|p| p.notes.iter().filter(|x| x.channel == index).cloned().collect()).unwrap_or_default();
    on_pattern(app, n, "Burn loop", |s, pattern| {
        let channel = s.session.project.channels[r].id.0;
        vec![
            Command::SetNotes { pattern, channel: Some(channel), notes: notes.iter().map(|x| NoteIn::of(x, channel)).collect() },
            Command::SetLoops { pattern, mode: None, loops: vec![LoopIn { channel, value: None }] },
        ]
    })
}
