// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Automation clips: making them, their points and curves in the playlist, and the clip's own window.

use os_app::app::{Action, Win};
use os_app::auto_editor;
use os_app::auto_targets::THit;
use os_app::knobs::{KnobId, LfoKnob};
use os_app::playlist::{self as pl, PGeom, Snap};
use os_app::snap::EditorSnap;
use os_model::{AutoMode, AutoPoint, ClipSource};

use super::{SHORTCUTS, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};
use crate::lab::BEAT;

const PAGE: &str = "playlist_automationclip.htm";
const AREA: &str = "Automation";

type Done = Result<Outcome, String>;
/// A point: its beat and its level, in hundredths.
type P = (i64, i64);

fn auto(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("automation.{id}"), AREA, page, expected, act)
}

/// A check with a clip on channel 1's volume on playlist track 3: points at beats 0, 2 and 4, at 50, 100 and 0 %.
fn clip(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    auto(id, page, expected, move |d| {
        make(d)?;
        act(d)
    })
}

fn make(d: &mut Desk) -> Result<(), String> {
    d.focus(Win::ChannelRack);
    d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
    d.choose("Create automation clip")?;
    let ch = channel(d)?;
    let i = d.clips().iter().position(|c| c.source == ClipSource::Channel(ch)).ok_or("no clip in the playlist")?;
    let p = d.app.state.session.project.get_mut();
    let a = p.automations.iter_mut().find(|a| a.channel == ch).ok_or("no curve")?;
    a.points = vec![AutoPoint::new(0.0, 0.5), AutoPoint::new(2.0, 1.0), AutoPoint::new(4.0, 0.0)];
    let c = &mut p.arrangements[0].clips[i];
    (c.position, c.length, c.track, c.window) = (0, 4 * BEAT, 2, None);
    // The rack shows the new clip's group; the checks use the other channels too.
    d.focus(Win::ChannelRack);
    d.click(Left, "", |a| *a == Action::RackFilter)?;
    d.choose("All")?;
    d.focus(Win::Playlist);
    d.app.state.playlist_bar_w = 320.0;
    d.app.state.playlist.sel.clear();
    d.app.state.playlist.snap = EditorSnap::Grid(Snap::Beat);
    d.settle();
    Ok(())
}

/// The automation clip's channel index.
fn channel(d: &Desk) -> Result<u16, String> {
    d.project().automations.last().map(|a| a.channel).ok_or_else(|| "no automation clip".into())
}

fn curve(d: &Desk) -> Vec<AutoPoint> {
    d.project().automations.last().map_or(Vec::new(), |a| a.points.clone())
}

fn points(d: &Desk) -> Vec<P> {
    curve(d).iter().map(|p| ((p.beat * 100.0).round() as i64, (p.value * 100.0).round() as i64)).collect()
}

/// Close to these beats and levels, a few hundredths off at most: a pixel is a hundredth or two.
fn close(got: Vec<P>, wanted: &[P]) -> Outcome {
    let pass = got.len() == wanted.len() && got.iter().zip(wanted).all(|(g, w)| (g.0 - w.0).abs() <= 3 && (g.1 - w.1).abs() <= 4);
    Outcome { pass, measured: format!("{got:?}") }
}

/// The place in the clip at a beat and level.
fn at(d: &Desk, beat: f32, level: f64) -> Result<(f32, f32), String> {
    let grid = d.find(|a| *a == Action::PlaylistArea)?;
    let g = PGeom::new(&d.app.state, grid);
    let ch = channel(d)?;
    let c = d.clips().iter().find(|c| c.source == ClipSource::Channel(ch)).copied().ok_or("no clip")?;
    Ok((g.x_of(beat * BEAT as f32), pl::value_y(g.body(&c), level)))
}

fn drag(d: &mut Desk, button: Button, held: &str, from: (f32, f64), to: (f32, f64)) -> Result<(), String> {
    let (a, b) = (at(d, from.0, from.1)?, at(d, to.0, to.1)?);
    d.drag(button, held, a, b);
    Ok(())
}

/// A check in the clip's own window.
fn window(id: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    clip(&format!("window-{id}"), PAGE, expected, move |d| {
        open_window(d)?;
        act(d)
    })
}

fn open_window(d: &mut Desk) -> Result<(), String> {
    let ch = channel(d)?;
    let row = d.project().channels.iter().position(|c| c.index == ch).ok_or("no channel")?;
    d.app.open_channel_window(row);
    d.settle();
    if d.shown(Win::Plugin) { Ok(()) } else { Err("the window did not open".into()) }
}

/// The place in the window's curve at a beat and level.
fn spot(d: &Desk, beat: f32, level: f64) -> Result<(f32, f32), String> {
    let r = d.find(|a| *a == Action::AutoCurve)?;
    let (from, len) = auto_editor::view(&d.app.state, channel(d)?);
    Ok((r.x + 4.0 + ((f64::from(beat) - from) / len) as f32 * (r.w - 8.0), pl::value_y(r, level)))
}

fn drag_in(d: &mut Desk, button: Button, held: &str, from: (f32, f64), to: (f32, f64)) -> Result<(), String> {
    let (a, b) = (spot(d, from.0, from.1)?, spot(d, to.0, to.1)?);
    d.drag(button, held, a, b);
    Ok(())
}

fn row(d: &Desk) -> usize {
    d.app.state.plugin_channel
}

/// Turns a switch or a knob of the clip's window.
fn turn(d: &mut Desk, knob: impl Fn(usize) -> KnobId, up: f32) -> Result<(), String> {
    let id = knob(row(d));
    let r = d.find(|a| *a == Action::Knob(id))?;
    d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() - up));
    Ok(())
}

pub fn checks() -> Vec<Check> {
    let mut checks = vec![
        auto("create", PAGE, "Create automation clip adds a channel linked to the control and a clip in the playlist", |d| {
            let before = (d.project().channels.len(), d.clips().len());
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
            d.choose("Create automation clip")?;
            let targets = d.project().automations.last().map_or(0, |a| a.targets.len());
            Ok(same((d.project().channels.len() - before.0, d.clips().len() - before.1, targets), (1, 1, 1)))
        }),
        auto("create-whole", PAGE, "without a time selection the clip spans the song", |d| {
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
            d.choose("Create automation clip")?;
            let ch = channel(d)?;
            let c = d.clips().iter().find(|c| c.source == ClipSource::Channel(ch)).copied().ok_or("no clip")?;
            Ok(same((c.position / BEAT, c.end() / BEAT), (0, 8)))
        }),
        auto("create-range", PAGE, "with a time selection the clip has its length", |d| {
            d.app.state.playlist.range = Some((4 * BEAT, 8 * BEAT));
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
            d.choose("Create automation clip")?;
            let ch = channel(d)?;
            let c = d.clips().iter().find(|c| c.source == ClipSource::Channel(ch)).copied().ok_or("no clip")?;
            Ok(same((c.position / BEAT, c.end() / BEAT), (4, 8)))
        }),
        clip("add-point", PAGE, "a right click adds a point and holds it", |d| {
            drag(d, Right, "", (1.0, 0.5), (1.0, 0.25))?;
            Ok(close(points(d), &[(0, 50), (100, 25), (200, 100), (400, 0)]))
        }),
        clip("add-point-shift", PAGE, "Shift with a right click adds a point without changing the curve", |d| {
            drag(d, Right, "Shift", (1.0, 0.2), (1.0, 0.2))?;
            Ok(close(points(d), &[(0, 50), (100, 75), (200, 100), (400, 0)]))
        }),
        clip("move", PAGE, "a point is dragged and snaps in time", |d| {
            drag(d, Left, "", (2.0, 1.0), (3.1, 0.4))?;
            Ok(close(points(d), &[(0, 50), (300, 40), (400, 0)]))
        }),
        clip("move-alt", PAGE, "Alt turns the snap off", |d| {
            drag(d, Left, "Alt", (2.0, 1.0), (2.6, 0.4))?;
            Ok(close(points(d), &[(0, 50), (260, 40), (400, 0)]))
        }),
        clip("move-shift", PAGE, "Shift keeps the height while a point moves in time", |d| {
            drag(d, Left, "Shift", (2.0, 1.0), (3.0, 0.8))?;
            Ok(close(points(d), &[(0, 50), (300, 100), (400, 0)]))
        }),
        clip("move-stops", PAGE, "a point stops at the next one", |d| {
            drag(d, Left, "", (2.0, 1.0), (6.0, 1.0))?;
            Ok(close(points(d), &[(0, 50), (400, 100), (400, 0)]))
        }),
        clip("length", PAGE, "dragging the last point changes the clip's length", |d| {
            drag(d, Left, "", (3.98, 0.0), (5.98, 0.0))?;
            let ch = channel(d)?;
            let c = d.clips().iter().find(|c| c.source == ClipSource::Channel(ch)).copied().ok_or("no clip")?;
            Ok(same((points(d).last().copied(), c.length / BEAT), (Some((600, 0)), 6)))
        }),
        clip("slide", PAGE, "with Slide the later points move along", |d| {
            d.app.state.auto_editor.slide = true;
            drag(d, Left, "", (2.0, 1.0), (3.0, 1.0))?;
            Ok(close(points(d), &[(0, 50), (300, 100), (500, 0)]))
        }),
        clip("step", PAGE, "with Step a drag sets a point on every snap step", |d| {
            d.app.state.auto_editor.step = true;
            drag(d, Left, "", (1.0, 0.3), (3.0, 0.3))?;
            Ok(close(points(d), &[(0, 50), (100, 30), (200, 30), (300, 30), (400, 0)]))
        }),
        clip("step-shift", PAGE, "Step with Shift draws straight steps", |d| {
            d.app.state.auto_editor.step = true;
            drag(d, Left, "Shift", (1.0, 0.3), (3.0, 0.3))?;
            let held = curve(d).iter().filter(|p| p.mode == AutoMode::Hold).count();
            Ok(same(held, 3))
        }),
        clip("menu-delete", PAGE, "a point's right click menu deletes it", |d| {
            drag(d, Right, "", (2.0, 1.0), (2.0, 1.0))?;
            d.choose("Delete")?;
            Ok(close(points(d), &[(0, 50), (400, 0)]))
        }),
        clip("right-alt-delete", PAGE, "right Alt with a left click deletes a point", |d| {
            drag(d, Left, "RAlt", (2.0, 1.0), (2.0, 1.0))?;
            Ok(close(points(d), &[(0, 50), (400, 0)]))
        }),
        clip("copy-value", PAGE, "Copy value and Paste value carry a level to another point", |d| {
            drag(d, Right, "", (2.0, 1.0), (2.0, 1.0))?;
            d.choose("Copy value")?;
            drag(d, Right, "", (0.0, 0.5), (0.0, 0.5))?;
            d.choose("Paste value (100%)")?;
            Ok(close(points(d), &[(0, 100), (200, 100), (400, 0)]))
        }),
        clip("type-value", PAGE, "a value from 0 to 1 can be typed", |d| {
            drag(d, Right, "", (2.0, 1.0), (2.0, 1.0))?;
            d.choose("Enter value...")?;
            Ok(same(d.app.state.playlist.edit.is_some(), true))
        }),
        clip("tension", PAGE, "a tension handle bends the curve, its right button resets it", |d| {
            let h = handle(d)?;
            d.drag(Left, "", h, (h.0, h.1 - 20.0));
            let bent = curve(d)[1].tension;
            let h = handle(d)?;
            d.click_at(Right, "", h);
            let back = curve(d)[1].tension;
            Ok(Outcome { pass: bent != 0.0 && back == 0.0, measured: format!("{bent:+.2}, then {back:+.2}") })
        }),
        clip("tension-fine", PAGE, "Ctrl bends it finely", |d| {
            let h = handle(d)?;
            d.drag(Left, "Ctrl", h, (h.0, h.1 - 20.0));
            let fine = curve(d)[1].tension;
            Ok(Outcome { pass: fine > 0.0 && fine < 0.05, measured: format!("{fine:+.3} for 20 pixels") })
        }),
        clip("window", PAGE, "a double click on the clip opens its settings", |d| {
            let p = at(d, 1.0, 0.2)?;
            let p = (p.0, p.1);
            d.click_at(Left, "", p);
            d.click_at(Left, "", p);
            Ok(same(d.shown(Win::Plugin), true))
        }),
        clip("undo", SHORTCUTS, "Ctrl+Z takes a moved point back", |d| {
            drag(d, Left, "", (2.0, 1.0), (3.0, 0.4))?;
            d.key("Ctrl+Z")?;
            Ok(close(points(d), &[(0, 50), (200, 100), (400, 0)]))
        }),
        window("move", "a point is dragged in the clip's own window", |d| {
            drag_in(d, Left, "", (2.0, 1.0), (3.0, 0.5))?;
            Ok(close(points(d), &[(0, 50), (300, 50), (400, 0)]))
        }),
        window("add", "a right click there adds a point", |d| {
            drag_in(d, Right, "", (1.0, 0.25), (1.0, 0.25))?;
            Ok(close(points(d), &[(0, 50), (100, 25), (200, 100), (400, 0)]))
        }),
        window("select", "Ctrl and a drag selects several points, which move together", |d| {
            let ch = channel(d)?;
            let level = [0.5, 0.8, 0.3, 0.8, 0.2];
            let points_at = level.iter().enumerate().map(|(i, &v)| AutoPoint::new(i as f64 * 2.0, v)).collect();
            d.app.state.session.project.get_mut().automations.iter_mut().find(|a| a.channel == ch).ok_or("no curve")?.points = points_at;
            d.settle();
            drag_in(d, Left, "Ctrl", (1.5, 0.95), (2.5, 0.7))?;
            drag_in(d, Left, "Ctrl+Shift", (3.5, 0.4), (4.5, 0.1))?;
            let sel = d.app.state.auto_editor.sel.clone();
            drag_in(d, Left, "", (2.0, 0.8), (3.0, 0.9))?;
            let moved = close(points(d), &[(0, 50), (300, 90), (500, 40), (600, 80), (800, 20)]);
            Ok(Outcome { pass: moved.pass && sel == [1, 2], measured: format!("{sel:?}, {}", moved.measured) })
        }),
        window("deselect", "a click on the background selects nothing", |d| {
            drag_in(d, Left, "", (2.0, 1.0), (2.0, 1.0))?;
            let before = d.app.state.auto_editor.sel.len();
            drag_in(d, Left, "", (1.0, 0.1), (1.0, 0.1))?;
            Ok(same((before, d.app.state.auto_editor.sel.len()), (1, 0)))
        }),
        window("zoom", "the wheel zooms the curve and Home shows all of it", |d| {
            let p = spot(d, 2.0, 0.5)?;
            let whole = auto_editor::view(&d.app.state, channel(d)?).1;
            d.wheel("", p, 3.0);
            let near = auto_editor::view(&d.app.state, channel(d)?).1;
            d.key("Home")?;
            let back = auto_editor::view(&d.app.state, channel(d)?).1;
            Ok(Outcome { pass: near < whole && back == whole, measured: format!("{whole}, {near:.2}, {back} beats") })
        }),
        window("lfo", "the LFO switch turns the LFO on", |d| {
            let r = row(d);
            d.click(Left, "", |a| *a == Action::Knob(KnobId::AutoLfo(r, LfoKnob::On)))?;
            let on = d.project().automations.last().map(|a| a.lfo.switch != 0);
            Ok(same((on, points(d).len()), (Some(true), 3)))
        }),
        window("min", "MIN raises the lowest value and leaves the curve", |d| {
            turn(d, KnobId::ChanPan, 40.0)?;
            let min = d.app.state.knob(KnobId::ChanPan(row(d)));
            let (all, shown) = (points(d), curve(d).len());
            Ok(Outcome { pass: min > 0.0 && all[2] == (400, 0) && shown == 3, measured: format!("{:.0} %", min * 100.0) })
        }),
        window("add-target", "Add takes every control moved until it is clicked again", |d| {
            d.click(Left, "", |a| *a == Action::Targets(THit::Add))?;
            d.focus(Win::ChannelRack);
            let r = d.find(|a| *a == Action::Knob(KnobId::ChanVol(1)))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() + 20.0));
            let r = d.find(|a| *a == Action::Knob(KnobId::ChanPan(1)))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() + 20.0));
            d.focus(Win::Plugin);
            d.click(Left, "", |a| *a == Action::Targets(THit::Add))?;
            let n = d.project().automations.last().map_or(0, |a| a.targets.len());
            Ok(same((n, d.app.state.auto_links.adding), (3, None)))
        }),
        window("delete-target", "Delete takes the selected target off", |d| {
            d.click(Left, "", |a| *a == Action::Targets(THit::Delete))?;
            Ok(same(d.project().automations.last().map(|a| a.targets.len()), Some(0)))
        }),
        window("edit-target", "Edit opens the target's link settings", |d| {
            d.click(Left, "", |a| *a == Action::Targets(THit::Edit))?;
            Ok(same(d.app.state.link_box.is_some(), true))
        }),
        window("to-events", "Convert to events writes the curve to the pattern and leaves the clip", |d| {
            let ch = channel(d)?;
            d.click(Left, "", |a| *a == Action::Targets(THit::ToEvents))?;
            let n = d.project().pattern(d.app.state.pattern()).map_or(0, |p| p.controls.len());
            let kept = d.project().automation(ch).map(|a| (a.points.len(), a.targets.len()));
            Ok(Outcome { pass: n > 50 && kept == Some((3, 1)), measured: format!("{n} events, the clip {kept:?}") })
        }),
        window("select-clips", "Select in the playlist selects its clips", |d| {
            d.click(Left, "", |a| *a == Action::Targets(THit::Select))?;
            Ok(same(d.app.state.playlist.sel.len(), 1))
        }),
        window("flip", "the options menu flips the curve", |d| {
            let ch = channel(d)?;
            d.click(Left, "", |a| *a == Action::AutomationClipOptions(ch))?;
            d.choose("Flip vertically")?;
            Ok(close(points(d), &[(0, 50), (200, 0), (400, 100)]))
        }),
        window("normalize", "Normalize levels stretches the curve to the whole range", |d| {
            let ch = channel(d)?;
            drag_in(d, Left, "", (2.0, 1.0), (2.0, 0.6))?;
            d.click(Left, "", |a| *a == Action::AutomationClipOptions(ch))?;
            d.choose("Normalize levels")?;
            Ok(close(points(d), &[(0, 83), (200, 100), (400, 0)]))
        }),
        window("copy-state", "Copy state and Paste state carry the curve to another clip", |d| {
            let first = channel(d)?;
            d.click(Left, "", |a| *a == Action::AutomationClipOptions(first))?;
            d.choose("Copy state")?;
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(1)))?;
            d.choose("Create automation clip")?;
            open_window(d)?;
            let second = channel(d)?;
            d.click(Left, "", |a| *a == Action::AutomationClipOptions(second))?;
            d.choose("Paste state")?;
            Ok(Outcome { pass: first != second && points(d) == [(0, 50), (200, 100), (400, 0)], measured: format!("{:?}", points(d)) })
        }),
    ];
    for mode in AutoMode::MENU {
        checks.push(clip(&format!("curve-{}", mode.name().to_lowercase().replace(' ', "-")), PAGE, &format!("the segment before a point can be {}", mode.name()), move |d| {
            drag(d, Right, "", (2.0, 1.0), (2.0, 1.0))?;
            d.choose(mode.name())?;
            Ok(same(curve(d)[1].mode, mode))
        }));
    }
    checks
}

/// The tension handle of the first segment.
fn handle(d: &Desk) -> Result<(f32, f32), String> {
    let g = PGeom::new(&d.app.state, d.find(|a| *a == Action::PlaylistArea)?);
    let ch = channel(d)?;
    let c = d.clips().iter().find(|c| c.source == ClipSource::Channel(ch)).copied().ok_or("no clip")?;
    let a = d.project().automation(ch).ok_or("no curve")?;
    pl::tension_handle(&d.app.state.session, &g, &c, a, 1).ok_or_else(|| "no tension handle".into())
}
