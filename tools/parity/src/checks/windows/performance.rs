// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Performance mode: launching the clips before the Start marker, with the mouse and the typing keyboard.

use os_app::app::Action;
use os_app::perform_ui;
use os_app::playlist::clip_at;
use os_app::views::menus::{MENUS, TOOLS_MENU};
use os_model::{Clip, ClipSource, PerfSettings, TimeMarker};

use super::{both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};
use crate::lab::BEAT;

const PAGE: &str = "playlist_performance.htm";
const BAR: u32 = 4 * BEAT;

type Done = Result<Outcome, String>;

/// The Start marker at bar 5; before it pattern 1 at bars 1 and 2 of track 1 and pattern 2 at bar 1 of track 2.
fn stage(id: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("performance.{id}"), "Playlist and arranging", PAGE, expected, move |d| {
        let p = d.app.state.session.project.get_mut();
        p.performance = Some(true);
        p.arrangements[0].markers = vec![TimeMarker { kind: TimeMarker::START, ..TimeMarker::new(4 * BAR, "Start") }];
        d.focus(os_app::app::Win::Playlist);
        act(d)
    })
}

/// Clicks the clip that starts at a bar of a track, both from 0.
fn press(d: &mut Desk, button: Button, held: &str, bar: u32, track: u16) -> Result<(), String> {
    let g = super::playlist::geom(d)?;
    let at = (g.x_of((bar * BAR + BEAT) as f32), (g.y_of(track) + g.y_of(track + 1)) / 2.0);
    clip_at(&d.app.state.session, &g, at.0, at.1).ok_or("no clip there")?;
    d.click_at(button, held, at);
    Ok(())
}

/// The tracks that play, from 0, each with the column its clip is in.
fn live(d: &Desk) -> Vec<(u16, usize)> {
    d.app.state.session.perform.live.iter().map(|(&t, l)| (t, l.column)).collect()
}

fn add(d: &mut Desk, bar: u32, track: u16, pattern: u16) {
    let clip = Clip::new(bar * BAR, BAR, track, ClipSource::Pattern(pattern));
    d.app.state.session.project.get_mut().arrangements[0].clips.push(clip);
    d.settle();
}

fn set(d: &mut Desk, track: usize, perf: PerfSettings) {
    let a = &mut d.app.state.session.project.get_mut().arrangements[0];
    if let Some(t) = a.tracks.get_mut(track) {
        t.perf = perf;
    }
}

/// The bars, from the Start marker, that track 1's launched copies come from, by the pattern they play.
fn played(d: &Desk, passes: usize) -> Vec<(u32, ClipSource)> {
    let live = d.app.state.session.perform.live.get(&0);
    live.iter().flat_map(|l| &l.passes).take(passes).map(|c| (c.position / BAR, c.source)).collect()
}

pub fn checks() -> Vec<Check> {
    use ClipSource::Pattern;
    let motion = |id: &'static str, expected: &'static str, motion: u8, wanted: Vec<(u32, ClipSource)>| {
        stage(id, expected, move |d| {
            d.app.state.session.project.get_mut().arrangements[0].clips.retain(|c| c.track != 0);
            add(d, 0, 0, 1);
            add(d, 1, 0, 2);
            set(d, 0, PerfSettings { motion, ..PerfSettings::default() });
            press(d, Left, "", 0, 0)?;
            Ok(same(played(d, 4), wanted.clone()))
        })
    };
    vec![
        stage("launch", "a click launches a clip before the Start marker, one on each track", |d| {
            press(d, Left, "", 0, 0)?;
            press(d, Left, "", 0, 1)?;
            let two = live(d);
            press(d, Left, "", 1, 0)?;
            Ok(both(same(two, vec![(0, 0), (1, 0)]), same(live(d), vec![(0, 1), (1, 0)])))
        }),
        stage("stop", "a right click stops the clip", |d| {
            press(d, Left, "", 0, 0)?;
            press(d, Left, "", 0, 1)?;
            press(d, Right, "", 0, 0)?;
            Ok(same(live(d), vec![(1, 0)]))
        }),
        stage("scene", "Ctrl+click launches every clip of the column", |d| {
            press(d, Left, "Ctrl", 0, 0)?;
            Ok(same(live(d), vec![(0, 0), (1, 0)]))
        }),
        stage("columns", "without time markers every bar is a column, with them every region between two is one", |d| {
            let bars = perform_ui::columns(&d.app.state).len();
            let markers = &mut d.app.state.session.project.get_mut().arrangements[0].markers;
            markers.insert(0, TimeMarker::new(0, ""));
            markers.insert(1, TimeMarker::new(2 * BAR, ""));
            Ok(same((bars, perform_ui::columns(&d.app.state)), (4, vec![0, 2 * BAR])))
        }),
        stage("round-robin", "more clips of a track in one column take turns", |d| {
            let markers = &mut d.app.state.session.project.get_mut().arrangements[0].markers;
            markers.insert(0, TimeMarker::new(0, ""));
            markers.insert(1, TimeMarker::new(2 * BAR, ""));
            d.app.state.session.project.get_mut().arrangements[0].clips.retain(|c| c.track != 0);
            add(d, 0, 0, 1);
            add(d, 1, 0, 2);
            let mut heard = Vec::new();
            for _ in 0..3 {
                press(d, Left, "", 0, 0)?;
                heard.extend(played(d, 1).iter().map(|p| p.1));
            }
            Ok(same(heard, vec![Pattern(1), Pattern(2), Pattern(1)]))
        }),
        stage("latch", "with Latch a second press stops the clip", |d| {
            set(d, 0, PerfSettings { press: 3, ..PerfSettings::default() });
            press(d, Left, "", 0, 0)?;
            let on = live(d);
            press(d, Left, "", 0, 0)?;
            Ok(both(same(on, vec![(0, 0)]), same(live(d), vec![])))
        }),
        stage("hold", "with Hold & stop the clip stops when the button is let go", |d| {
            set(d, 0, PerfSettings { press: 1, ..PerfSettings::default() });
            press(d, Left, "", 0, 0)?;
            Ok(same(live(d), vec![]))
        }),
        motion("stay", "Stay plays the clip over and over", 0, (4..8).map(|b| (b, Pattern(1))).collect()),
        motion("one-shot", "One shot plays it once", 1, vec![(4, Pattern(1))]),
        motion("march-wrap", "March & wrap goes from clip to clip and back to the first", 2, vec![(4, Pattern(1)), (5, Pattern(2)), (6, Pattern(1)), (7, Pattern(2))]),
        motion("march-stay", "March & stay stays on the last clip", 3, vec![(4, Pattern(1)), (5, Pattern(2)), (6, Pattern(2)), (7, Pattern(2))]),
        motion("march-stop", "March & stop ends after the last clip", 4, vec![(4, Pattern(1)), (5, Pattern(2))]),
        stage("outside", "clips after the Start marker are not launched", |d| {
            add(d, 4, 0, 1);
            let index = d.clips().len() - 1;
            let hint = perform_ui::trigger(&mut d.app.state, index, None, false, false);
            Ok(same((hint, live(d)), (None, vec![])))
        }),
        stage("notes", "MIDI notes launch twelve clips of a track in each octave, from C0 on track 1", |d| {
            perform_ui::midi_note(&mut d.app.state, 1, 100, true, None);
            perform_ui::midi_note(&mut d.app.state, 12, 100, true, None);
            Ok(same(live(d), vec![(0, 1), (1, 0)]))
        }),
        used("performance.prepare", "Playlist and arranging", PAGE, "the macro sets performance mode up: a Start marker with 16 time markers before it, and notes cut by clips play", |d| {
            let items = MENUS[TOOLS_MENU].cols.iter().flat_map(|(_, items)| items.iter());
            let i = items.enumerate().find(|(_, i)| i.label == "Set up for live performance").ok_or("no such entry")?.0;
            d.app.act(Action::MenuItem(TOOLS_MENU, i));
            d.settle();
            d.keys(&["Enter", "Enter"])?;
            let p = d.project();
            let markers = &p.arrangements[0].markers;
            let start = markers.iter().find(|m| m.kind == TimeMarker::START).ok_or("no Start marker")?.position;
            let columns = markers.iter().filter(|m| m.kind == TimeMarker::PLAIN && m.position < start).count();
            Ok(same((perform_ui::on(&d.app.state), columns, p.play_truncated), (true, 16, true)))
        }),
    ]
}
