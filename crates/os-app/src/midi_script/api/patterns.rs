// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `patterns`. Patterns are numbered from 1; lengths are in beats.

use os_model::Pattern;

use super::{Answer, App, Args, Command, NOTHING, Value, color, edit, hex, is, out_of_range, unknown};
use crate::app::State;
use crate::edit::patterns as model;
use crate::patterns::{self as ui, Cmd, PatternFilter};

/// The pattern that index `v` names.
pub(super) fn number(v: i64) -> Result<u16, String> {
    u16::try_from(v).ok().filter(|n| (1..=model::MAX).contains(n)).ok_or_else(out_of_range)
}

/// An index where -1 stands for the current pattern.
fn or_current(s: &State, v: i64) -> Result<u16, String> {
    if v == -1 { Ok(s.pattern().max(1)) } else { number(v) }
}

/// One undo step named `name` on pattern `n`, which comes to be when the project has none with that number. `make`
/// gets its id.
pub(super) fn on_pattern(app: &mut App, n: u16, name: &'static str, make: impl FnOnce(&State, u32) -> Vec<Command>) -> Answer {
    crate::mixer::track_ids(&mut app.state);
    let id = app.state.session.project.pattern(n).map(|p| p.id.0).filter(|&id| id != 0);
    if let Some(id) = id {
        let c = make(&app.state, id);
        return edit(app, name, c);
    }
    let add = vec![Command::AddPattern { name: None, color: None, number: Some(n) }];
    crate::control_ui::command_then(&mut app.state, name, add, |s, r| {
        r.first().and_then(|v| v["pattern"].as_u64()).map(|id| make(s, id as u32)).unwrap_or_default()
    })?;
    app.invalidate();
    NOTHING
}

fn set(app: &mut App, n: u16, title: &'static str, new_name: Option<String>, new_color: Option<String>, ticks: Option<u32>) -> Answer {
    on_pattern(app, n, title, |_, pattern| vec![Command::SetPattern { pattern, name: new_name, color: new_color, length: ticks }])
}

fn beat(s: &State) -> u32 {
    u32::from(s.session.project.ppq.max(1))
}

/// Pattern `n`'s length in ticks: the one set, else whole bars up to its last note.
fn length(s: &State, n: u16) -> u32 {
    crate::edit::playlist::source_len(&s.session, os_model::ClipSource::Pattern(n))
}

fn get(s: &State, n: u16) -> Option<&Pattern> {
    s.session.project.pattern(n)
}

pub(super) fn call(app: &mut App, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    let groups: Vec<String> = ui::groups(s).into_iter().map(String::from).collect();
    match f {
        "getActivePatternGroup" => is(match ui::picker_filter(s) {
            PatternFilter::Group(g) => groups.iter().position(|x| x == g).map_or(-1, |i| i as i64),
            _ => -1,
        }),
        "getPatternGroupCount" => is(groups.len()),
        "getPatternGroupName" => match a.int(0)? {
            -1 => is("All patterns"),
            i => is(usize::try_from(i).ok().and_then(|i| groups.get(i)).ok_or_else(out_of_range)?.clone()),
        },
        "getPatternsInGroup" => {
            let group = match a.int(0)? {
                -1 => None,
                i => Some(usize::try_from(i).ok().and_then(|i| groups.get(i)).ok_or_else(out_of_range)?),
            };
            let inside = |n: &u16| group.is_none_or(|g| get(s, *n).and_then(|p| p.group.as_ref()) == Some(g));
            Ok(Value::Tuple(ui::listed(s).into_iter().filter(inside).map(Value::from).collect()))
        }
        "patternNumber" => is(s.pattern()),
        "patternCount" => is(ui::listed(s).len()),
        "patternMax" => is(model::MAX),
        "getPatternName" => is(model::name_of(&s.session, number(a.int(0)?)?)),
        "setPatternName" => {
            let (n, name) = (number(a.int(0)?)?, a.str(1)?.to_string());
            set(app, n, "Pattern name", Some(name), None, None)
        }
        "getPatternColor" => is(color(get(s, number(a.int(0)?)?).and_then(|p| p.color))),
        "setPatternColor" => {
            let (n, c) = (number(a.int(0)?)?, hex(a.int(1)?));
            set(app, n, "Pattern color", None, Some(c), None)
        }
        "getPatternLength" => is(length(s, number(a.int(0)?)?).div_ceil(beat(s))),
        "setPatternLength" | "incrementPatternLength" => {
            let n = number(a.int(0)?)?;
            let beats = if f == "setPatternLength" { a.int(1)? } else { i64::from(length(s, n).div_ceil(beat(s))) + a.int(1)? };
            let ticks = u32::try_from(beats.clamp(1, 4096)).unwrap_or(1) * beat(s);
            set(app, n, "Pattern length", None, None, Some(ticks))
        }
        "jumpToPattern" => {
            let n = number(a.int(0)?)?;
            ui::select(&mut app.state, n);
            app.invalidate();
            NOTHING
        }
        "findFirstNextEmptyPat" => {
            let flags = a.int(0)?;
            // FFNEP_DontPromptName; FFNEP_FindFirst is no flag at all.
            if flags & 2 != 0 {
                let n = model::next_empty(&s.session, s.pattern());
                ui::select(&mut app.state, n);
            } else {
                let at = (a.int(1)?.max(0) as f32, a.int(2)?.max(0) as f32);
                ui::run(&mut app.state, Cmd::FindFirst, at);
            }
            app.invalidate();
            NOTHING
        }
        "isPatternSelected" => is(ui::is_selected(s, number(a.int(0)?)?)),
        "selectPattern" => {
            let n = number(a.int(0)?)?;
            let mut all = ui::selected(s);
            if a.switch(1, all.contains(&n))? {
                all.insert(n);
                // The one selected last is the current pattern.
                ui::select(&mut app.state, n);
            } else {
                all.remove(&n);
            }
            app.state.pat_ui.picked = Some((app.state.pattern(), all));
            app.invalidate();
            NOTHING
        }
        "selectAll" | "deselectAll" => {
            let all = if f == "selectAll" { ui::filtered_patterns(s).into_iter().collect() } else { Default::default() };
            app.state.pat_ui.picked = Some((s.pattern(), all));
            app.invalidate();
            NOTHING
        }
        "burnLoop" => {
            let r = super::channels::row(s, a.int(0)?, false)?;
            super::channels::burn_loop(app, r)
        }
        "isPatternDefault" => is(!model::is_used(&s.session, number(a.int(0)?)?)),
        "clonePattern" | "duplicatePatternData" => {
            let n = or_current(s, a.int(0)?)?;
            if !model::is_used(&s.session, n) {
                return Err("The pattern is empty".into());
            }
            let to = if f == "clonePattern" { a.int(1)? } else { -1 };
            if to == -1 && f == "clonePattern" {
                ui::select(&mut app.state, n);
                ui::run(&mut app.state, Cmd::Clone, (0.0, 0.0));
                app.invalidate();
                return NOTHING;
            }
            if f == "duplicatePatternData" {
                return duplicate(app, n);
            }
            edit(app, "Clone pattern", vec![Command::CopyPattern { from: n, to: number(to)?, name: None }])
        }
        "getChannelLoopStyle" => {
            let (n, r) = (number(a.int(0)?)?, super::channels::row(s, a.int(1)?, false)?);
            let ch = s.session.project.channels[r].index;
            let value = get(s, n).and_then(|p| p.loops.iter().find(|l| l.0 == ch)).map(|l| l.1);
            is(value.and_then(crate::edit::rack::length_of).unwrap_or(0))
        }
        "setChannelLoop" => {
            let r = super::channels::row(s, a.int(0)?, false)?;
            super::channels::set_loop(app, r, a.int(1)?)
        }
        "getBlockSetStatus" => {
            let (left, top, right, bottom) = (a.int(0)?, a.int(1)?, a.int(2)?, a.int(3)?);
            is(super::playlist::block_status(s, left, top, right, bottom))
        }
        "ensureValidNoteRecord" => {
            // The pattern is there to take notes; `playNow` starts it.
            let (n, play) = (number(a.int(0)?)?, a.on(1));
            if get(s, n).is_none() {
                edit(app, "Add pattern", vec![Command::AddPattern { name: None, color: None, number: Some(n) }])?;
            }
            if play {
                ui::select(&mut app.state, n);
                if app.state.song_mode() {
                    app.act(crate::app::Action::PatSong(false));
                }
                if !app.state.session.transport.playing() {
                    app.act(crate::app::Action::Play);
                }
                app.invalidate();
            }
            NOTHING
        }
        "clearPattern" => {
            let n = or_current(s, a.int(0)?)?;
            if !model::is_used(&s.session, n) {
                return NOTHING;
            }
            on_pattern(app, n, "Clear pattern", |_, pattern| vec![Command::SetNotes { pattern, channel: None, notes: vec![] }])
        }
        "movePattern" => {
            let cmd = if a.int(0)? > 0 { Cmd::MoveDown } else { Cmd::MoveUp };
            ui::run(&mut app.state, cmd, (0.0, 0.0));
            app.invalidate();
            NOTHING
        }
        _ => unknown(),
    }
}

/// The pattern becomes twice as long, its second half like its first.
fn duplicate(app: &mut App, n: u16) -> Answer {
    use crate::control::command::NoteIn;
    let long = length(&app.state, n).max(1);
    let Some(p) = get(&app.state, n) else { return NOTHING };
    let first: Vec<os_model::Note> = p.notes.iter().filter(|x| x.position < long).cloned().collect();
    let mut notes = p.notes.clone();
    notes.retain(|x| x.position < long);
    notes.extend(first.into_iter().map(|x| os_model::Note { position: x.position + long, id: os_model::Id(0), ..x }));
    on_pattern(app, n, "Duplicate pattern data", |s, pattern| {
        let of = |x: &os_model::Note| Some(NoteIn::of(x, s.session.project.channel(x.channel)?.id.0));
        vec![
            Command::SetNotes { pattern, channel: None, notes: notes.iter().filter_map(of).collect() },
            Command::SetPattern { pattern, name: None, color: None, length: Some(long * 2) },
        ]
    })
}
