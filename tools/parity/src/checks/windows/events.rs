// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The event editor: opening it, its tools with their modifier keys, its menu, keys and time markers.

use os_app::app::{Action, Win};
use os_app::knobs::KnobId;
use os_app::events::{self, EvAct, Tool};
use os_app::playlist::Snap;
use os_app::snap::EditorSnap;
use os_app::views::events as view;

use super::{SHORTCUTS, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};
use crate::lab::BEAT;

const PAGE: &str = "automation_eventeditor.htm";
const AREA: &str = "Automation";

type Done = Result<Outcome, String>;

/// A check with the editor open on channel 1's volume in pattern 1 (one bar), a beat 100 pixels wide, on the beat snap.
fn editor(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("events.{id}"), AREA, page, expected, move |d| {
        open(d)?;
        act(d)
    })
}

fn open(d: &mut Desk) -> Result<(), String> {
    d.focus(Win::ChannelRack);
    d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
    d.choose("Edit automation")?;
    let e = &mut d.app.state.events;
    (e.px_per_beat, e.scroll) = (100.0, 0.0);
    e.snap = EditorSnap::Grid(Snap::Beat);
    d.settle();
    Ok(())
}

/// The point `beat` beats in, at a level from 0 to 1.
fn at(d: &Desk, beat: f32, level: f32) -> (f32, f32) {
    let g = view::graph(&d.app.state);
    (view::x_of(&d.app.state, f64::from(beat * BEAT as f32)), g.bottom() - level * g.h)
}

fn drag(d: &mut Desk, button: Button, held: &str, from: (f32, f32), to: (f32, f32)) {
    let (a, b) = (at(d, from.0, from.1), at(d, to.0, to.1));
    d.drag(button, held, a, b);
}

fn tool(d: &mut Desk, tool: Tool) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::Events(EvAct::Tool(tool)))
}

/// The editor's events: ticks and levels in percent.
fn shown(d: &Desk) -> Vec<(u32, u32)> {
    let s = &d.app.state;
    events::points(s).iter().map(|&(t, v)| (t, (events::level(s.events.range, v) * 100.0).round() as u32)).collect()
}

/// An event on each of these ticks, by level in percent.
fn put(d: &mut Desk, points: &[(u32, u32)]) {
    let s = &mut d.app.state;
    let stored: Vec<(u32, i32)> = points.iter().map(|&(t, v)| (t, events::value(s.events.range, f64::from(v) / 100.0))).collect();
    events::replace(s, 0, u32::MAX, &stored);
    d.settle();
}

/// A falling line, an event a beat.
const FALL: [(u32, u32); 4] = [(0, 100), (BEAT, 75), (2 * BEAT, 50), (3 * BEAT, 25)];

fn menu(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::Events(EvAct::Menu))?;
    d.choose(entry)
}

/// On the falling line with beats 2 and 3 selected.
fn on_selection(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    editor(id, page, expected, move |d| {
        put(d, &FALL);
        d.app.state.events.sel = Some((BEAT, 3 * BEAT));
        act(d)
    })
}

fn picks(key: &'static str, wanted: Tool) -> Check {
    editor(&format!("tool-{}", key.to_lowercase()), PAGE, &format!("{key} picks the {wanted:?} tool"), move |d| {
        d.app.state.events.tool = if wanted == Tool::Draw { Tool::Paint } else { Tool::Draw };
        d.key(key)?;
        Ok(same(d.app.state.events.tool, wanted))
    })
}

fn markers(d: &Desk) -> Vec<(u32, String)> {
    d.project().patterns[0].markers.iter().map(|m| (m.position, m.name.clone())).collect()
}

/// Beats across the graph.
fn across(d: &Desk) -> f32 {
    (view::graph(&d.app.state).w / d.app.state.events.px_per_beat * 10.0).round() / 10.0
}

fn zoom_key(key: &'static str, beats: f32) -> Check {
    editor(&format!("zoom-{}", key.to_lowercase().replace('+', "-")), PAGE, &format!("{key} shows {beats} beats"), move |d| {
        d.app.state.session.project.get_mut().patterns[0].length = Some(16 * BEAT);
        d.key(key)?;
        Ok(same(across(d), beats))
    })
}

/// A MIDI file at 96 ticks a beat with controller 74 at 0, 64 and 127, a beat apart, and with `more`, controller 1 too.
fn midi(more: bool) -> Vec<u8> {
    let mut track = vec![0, 0xB0, 74, 0, 96, 0xB0, 74, 64, 96, 0xB0, 74, 127];
    if more {
        track.extend([0, 0xB0, 1, 127]);
    }
    track.extend([0, 0xFF, 0x2F, 0]);
    let mut file = b"MThd\0\0\0\x06\0\0\0\x01\0\x60MTrk\0\0\0".to_vec();
    file.push(track.len() as u8);
    file.extend(track);
    file
}

pub fn checks() -> Vec<Check> {
    let mut checks = vec![
        editor("open", PAGE, "Edit events on a control's right-click menu opens the editor on it", |d| {
            Ok(same((d.shown(Win::Events), d.app.state.events.name.contains("Channel 1")), (true, true)))
        }),
        editor("draw", PAGE, "Draw follows the mouse, an event on each snap step", |d| {
            drag(d, Left, "", (0.1, 1.0), (3.1, 0.25));
            Ok(same(shown(d).iter().map(|p| p.0).collect::<Vec<_>>(), vec![0, BEAT, 2 * BEAT, 3 * BEAT]))
        }),
        editor("draw-line", PAGE, "the right button draws a straight line", |d| {
            drag(d, Right, "", (0.0, 1.0), (3.0, 0.25));
            Ok(same(shown(d), FALL.to_vec()))
        }),
        editor("draw-shift", PAGE, "Shift keeps the height while drawing", |d| {
            drag(d, Left, "Shift", (0.1, 0.5), (3.1, 1.0));
            Ok(same(shown(d), vec![(0, 50), (BEAT, 50), (2 * BEAT, 50), (3 * BEAT, 50)]))
        }),
        editor("draw-alt", PAGE, "Alt draws without the snap", |d| {
            drag(d, Left, "Alt", (0.0, 0.5), (1.0, 0.5));
            let n = shown(d).len() as u32;
            Ok(Outcome { pass: n > BEAT / 2, measured: format!("{n} events in a beat") })
        }),
        editor("draw-ctrl", PAGE, "Ctrl selects time in the Draw tool", |d| {
            drag(d, Left, "Ctrl", (1.1, 0.5), (2.9, 0.5));
            Ok(same((d.app.state.events.sel, shown(d).len()), (Some((BEAT, 3 * BEAT)), 0)))
        }),
        editor("paint", PAGE, "Paint ignores the snap", |d| {
            tool(d, Tool::Paint)?;
            drag(d, Left, "", (0.0, 0.5), (1.0, 0.5));
            let n = shown(d).len() as u32;
            Ok(Outcome { pass: n > BEAT / 2, measured: format!("{n} events in a beat") })
        }),
        editor("paint-line", PAGE, "the right button draws a straight line with Paint", |d| {
            tool(d, Tool::Paint)?;
            drag(d, Right, "", (0.0, 0.01), (1.0, 0.99));
            let all = shown(d);
            let half = all.iter().find(|p| p.0 == BEAT / 2).map(|p| p.1);
            Ok(Outcome { pass: half.is_some_and(|v| v.abs_diff(50) <= 1), measured: format!("{half:?} % half way") })
        }),
        editor("erase", PAGE, "Erase removes the events under the drag", |d| {
            put(d, &FALL);
            tool(d, Tool::Erase)?;
            drag(d, Left, "", (0.9, 0.5), (2.1, 0.5));
            Ok(same(shown(d), vec![FALL[0], FALL[3]]))
        }),
        editor("interpolate", PAGE, "Interpolate puts the events under the drag on a straight line", |d| {
            put(d, &[(0, 100), (BEAT, 10), (2 * BEAT, 90), (3 * BEAT, 25)]);
            tool(d, Tool::Interpolate)?;
            drag(d, Left, "", (0.0, 1.0), (3.0, 0.25));
            Ok(same(shown(d), FALL.to_vec()))
        }),
        editor("interpolate-smooth", PAGE, "Interpolate with the right button makes a curve", |d| {
            put(d, &[(0, 100), (BEAT, 100), (2 * BEAT, 100), (3 * BEAT, 100), (4 * BEAT, 100)]);
            tool(d, Tool::Interpolate)?;
            drag(d, Right, "", (0.0, 0.01), (4.0, 0.99));
            let v: Vec<u32> = shown(d).iter().map(|p| p.1).collect();
            Ok(Outcome { pass: v.len() == 5 && v[1] < 24 && v[2] == 50 && v[3] > 76, measured: format!("{v:?}") })
        }),
        editor("select", PAGE, "Select marks a stretch of time", |d| {
            tool(d, Tool::Select)?;
            drag(d, Left, "", (1.1, 0.5), (2.9, 0.5));
            Ok(same(d.app.state.events.sel, Some((BEAT, 3 * BEAT))))
        }),
        editor("ruler", PAGE, "a drag on the time ruler selects in the Draw tool", |d| {
            let r = d.find(|a| *a == Action::Events(EvAct::Ruler))?;
            let (a, b) = (at(d, 1.1, 0.0).0, at(d, 2.9, 0.0).0);
            d.drag(Left, "", (a, r.cy()), (b, r.cy()));
            Ok(same(d.app.state.events.sel, Some((BEAT, 3 * BEAT))))
        }),
        editor("zoom-tool", PAGE, "Zoom shows less time, its right button more", |d| {
            tool(d, Tool::Zoom)?;
            let before = across(d);
            drag(d, Left, "", (2.0, 0.5), (2.0, 0.5));
            let near = across(d);
            drag(d, Right, "", (2.0, 0.5), (2.0, 0.5));
            Ok(Outcome { pass: near < before && (across(d) - before).abs() < 0.2, measured: format!("{before}, {near}, {} beats", across(d)) })
        }),
        on_selection("cut", PAGE, "Ctrl+X takes the selected events out and Ctrl+V puts them back", |d| {
            d.key("Ctrl+X")?;
            let cut = shown(d);
            d.key("Ctrl+V")?;
            Ok(same((cut, shown(d)), (vec![FALL[0], FALL[3]], FALL.to_vec())))
        }),
        on_selection("paste-start", PAGE, "without a selection Ctrl+V pastes at the pattern's start", |d| {
            d.key("Ctrl+C")?;
            d.app.state.events.sel = None;
            d.key("Ctrl+V")?;
            Ok(same(shown(d), vec![(0, 75), (BEAT, 50), FALL[2], FALL[3]]))
        }),
        on_selection("delete", PAGE, "Del deletes the selected events", |d| {
            d.key("Del")?;
            Ok(same(shown(d), vec![FALL[0], FALL[3]]))
        }),
        editor("delete-all", PAGE, "Del without a selection deletes them all", |d| {
            put(d, &FALL);
            d.key("Del")?;
            Ok(same(shown(d), vec![]))
        }),
        editor("select-all", PAGE, "Ctrl+A selects the whole pattern", |d| {
            d.key("Ctrl+A")?;
            Ok(same(d.app.state.events.sel, Some((0, 4 * BEAT))))
        }),
        on_selection("select-next", PAGE, "Ctrl+Right moves the selection to its end", |d| {
            d.key("Ctrl+Right")?;
            Ok(same(d.app.state.events.sel, Some((3 * BEAT, 5 * BEAT))))
        }),
        editor("select-previous", PAGE, "Ctrl+Left moves the selection to before its start", |d| {
            d.app.state.events.sel = Some((2 * BEAT, 4 * BEAT));
            d.key("Ctrl+Left")?;
            Ok(same(d.app.state.events.sel, Some((0, 2 * BEAT))))
        }),
        on_selection("insert-space", PAGE, "Ctrl+Ins moves the later events on by the selection", |d| {
            d.key("Ctrl+Ins")?;
            Ok(same(shown(d), vec![FALL[0], (3 * BEAT, 75), (4 * BEAT, 50), (5 * BEAT, 25)]))
        }),
        on_selection("delete-space", PAGE, "Ctrl+Del deletes the selection and closes the gap", |d| {
            d.key("Ctrl+Del")?;
            Ok(same(shown(d), vec![FALL[0], (BEAT, 25)]))
        }),
        editor("insert-value", PAGE, "Ctrl+I puts the control's value at the selection's start", |d| {
            d.app.state.events.sel = Some((2 * BEAT, 3 * BEAT));
            let now = (d.app.state.events.value * 100.0).round() as u32;
            d.key("Ctrl+I")?;
            Ok(same(shown(d), vec![(2 * BEAT, now)]))
        }),
        editor("turn-into-clip", PAGE, "Turn into automation clip makes a clip channel that follows the events", |d| {
            put(d, &[(0, 100), (BEAT, 10), (2 * BEAT, 90), (3 * BEAT, 25)]);
            let before = d.project().channels.len();
            menu(d, "Turn into automation clip")?;
            let clip = d.project().channels.last().map(|c| c.index).and_then(|c| d.project().automation(c).map(|a| a.points.len() > 3));
            Ok(same((d.project().channels.len() - before, clip), (1, Some(true))))
        }),
        on_selection("scale-levels", PAGE, "Alt+X opens Scale levels", |d| {
            d.key("Alt+X")?;
            Ok(same(d.shown(Win::PianoDlg), true))
        }),
        editor("lfo", PAGE, "Alt+O opens the LFO tool", |d| {
            d.key("Alt+O")?;
            Ok(same(d.shown(Win::PianoDlg), true))
        }),
        editor("zoom-pages", PAGE, "PgUp zooms in and PgDn out", |d| {
            let before = across(d);
            d.key("PgUp")?;
            let near = across(d);
            d.key("PgDn")?;
            Ok(Outcome { pass: near < before && (across(d) - before).abs() < 0.2, measured: format!("{before}, {near}, {} beats", across(d)) })
        }),
        on_selection("zoom-selection", PAGE, "Shift+5 zooms on the selection", |d| {
            d.key("Shift+5")?;
            Ok(same((across(d), d.app.state.events.scroll), (2.0, f64::from(BEAT))))
        }),
        zoom_key("Shift+1", 32.0),
        zoom_key("Shift+2", 16.0),
        zoom_key("Shift+3", 4.0),
        zoom_key("Shift+4", 16.0),
        editor("center", PAGE, "Shift+0 puts the playing position in the middle", |d| {
            d.app.state.session.pat_pos = 40 * BEAT;
            d.key("Shift+0")?;
            let g = view::graph(&d.app.state);
            let off = (view::x_of(&d.app.state, f64::from(40 * BEAT)) - g.cx()).abs();
            Ok(Outcome { pass: off < 2.0, measured: format!("{off:.0} pixels from the middle") })
        }),
        editor("marker", PAGE, "Alt+T adds a time marker", |d| {
            d.key("Alt+T")?;
            Ok(same(markers(d).len(), 1))
        }),
        editor("marker-auto", PAGE, "Ctrl+T adds a time marker named Auto", |d| {
            d.key("Ctrl+T")?;
            Ok(same(markers(d), vec![(0, "Auto".to_string())]))
        }),
        on_selection("marker-two", PAGE, "Add two puts a marker at each end of the selection", |d| {
            menu(d, "Time markers > Add two")?;
            Ok(same(markers(d).iter().map(|m| m.0).collect::<Vec<_>>(), vec![BEAT, 3 * BEAT]))
        }),
        editor("marker-every", PAGE, "Add one every puts a marker every few bars of the selection", |d| {
            d.app.state.events.sel = Some((0, 16 * BEAT));
            menu(d, "Time markers > Add one every > 2 bars")?;
            Ok(same(markers(d).iter().map(|m| m.0).collect::<Vec<_>>(), vec![0, 8 * BEAT]))
        }),
        editor("marker-delete", PAGE, "Delete takes the markers in the selection, or all of them", |d| {
            d.app.state.events.sel = Some((0, 16 * BEAT));
            menu(d, "Time markers > Add one every > Bar")?;
            d.app.state.events.sel = Some((0, 5 * BEAT));
            menu(d, "Time markers > Delete")?;
            let left = markers(d).len();
            d.app.state.events.sel = None;
            menu(d, "Time markers > Delete")?;
            Ok(same((left, markers(d).len()), (2, 0)))
        }),
        editor("target", PAGE, "the target menu lists the pattern's other events", |d| {
            put(d, &FALL);
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(1)))?;
            d.choose("Edit automation")?;
            let first = shown(d).len();
            d.click(Left, "", |a| *a == Action::Events(EvAct::Menu))?;
            let label = d.menu().into_iter().find(|l| l.contains("Channel 1")).ok_or("channel 1 is not listed")?;
            d.choose(&format!("Target > {label}"))?;
            Ok(same((first, shown(d)), (0, FALL.to_vec())))
        }),
        on_selection("relocate", PAGE, "with Relocate events a cut closes the gap", |d| {
            menu(d, "Relocate events")?;
            d.key("Ctrl+X")?;
            Ok(same(shown(d), vec![FALL[0], (BEAT, 25)]))
        }),
        editor("smoothing", PAGE, "Auto smoothing evens out what was drawn", |d| {
            menu(d, "Auto smoothing")?;
            put(d, &[(0, 0), (BEAT, 0), (2 * BEAT, 0), (3 * BEAT, 0)]);
            drag(d, Left, "", (0.1, 0.0), (3.1, 0.9));
            Ok(same(d.app.state.events.auto_smooth, true))
        }),
        editor("detached", PAGE, "Detached makes it a window of its own", |d| {
            menu(d, "View > Detached")?;
            Ok(same(d.app.state.is_detached(Win::Events), true))
        }),
        editor("midi", PAGE, "Import MIDI puts a file's controller in", |d| {
            d.app.import_event_midi(Some(midi(false)));
            d.settle();
            Ok(same(shown(d), vec![(0, 0), (BEAT, 50), (2 * BEAT, 100)]))
        }),
        editor("midi-pick", PAGE, "with several controllers in the file one is picked", |d| {
            d.app.import_event_midi(Some(midi(true)));
            d.choose("CC 1, channel 1 (1 events)")?;
            Ok(same(shown(d), vec![(2 * BEAT, 100)]).pass).map(|pass| Outcome { pass, measured: format!("{:?}", shown(d)) })
        }),
        editor("undo", SHORTCUTS, "Ctrl+Z takes back a drawn line", |d| {
            drag(d, Right, "", (0.0, 1.0), (3.0, 0.25));
            let drawn = shown(d).len();
            d.key("Ctrl+Z")?;
            Ok(same((drawn, shown(d).len()), (4, 0)))
        }),
    ];
    checks.extend([("P", Tool::Draw), ("B", Tool::Paint), ("D", Tool::Erase), ("I", Tool::Interpolate), ("Z", Tool::Zoom)].map(|(k, t)| picks(k, t)));
    for (entry, wanted) in [("Line", Snap::Line), ("Cell", Snap::Cell), ("(none)", Snap::None), ("Bar", Snap::Bar)] {
        checks.push(editor(&format!("snap-{}", entry.trim_matches(['(', ')']).to_lowercase()), PAGE, &format!("Snap > {entry}"), move |d| {
            menu(d, &format!("Snap > {entry}"))?;
            Ok(same(d.app.state.events.snap, EditorSnap::Grid(wanted)))
        }));
    }
    checks
}
