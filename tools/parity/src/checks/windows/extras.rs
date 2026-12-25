// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Smaller features the manual describes in passing: ghost notes from other patterns and automatic chords.

use os_app::app::{Action, Win};
use os_app::ghosts;
use os_model::{Clip, ClipSource};

use super::piano::{click, empty, mine, tune};
use super::{both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};
use crate::lab::BEAT;

const PIANO: &str = "pianoroll.htm";

/// The other patterns' ghosts: channel from 1, start in beats, key.
fn others(d: &Desk) -> Vec<(u16, u32, u16)> {
    ghosts::others(&d.app.state).iter().map(|n| (n.channel + 1, n.position / BEAT, n.key)).collect()
}

fn keys(d: &Desk) -> Vec<u16> {
    mine(d).iter().map(|n| n.key).collect()
}

fn stamp(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::PianoStampMenu)?;
    d.choose(entry)
}

/// Whether every key is a white one.
fn white(keys: &[u16]) -> bool {
    keys.iter().all(|k| [0, 2, 4, 5, 7, 9, 11].contains(&(k % 12)))
}

pub fn checks() -> Vec<Check> {
    vec![
        empty("ghost-patterns", PIANO, "notes of patterns whose clips overlap this one's in the playlist show as ghosts", |d| {
            Ok(same(others(d), vec![(3, 0, 60), (3, 0, 64)]))
        }),
        empty("ghost-time", PIANO, "they are placed as the clips are against the one the piano roll was opened from", |d| {
            let p = d.app.state.session.project.get_mut();
            p.arrangements[0].clips.retain(|c| c.source != ClipSource::Pattern(2));
            p.arrangements[0].clips.push(Clip::new(5 * BEAT, 4 * BEAT, 1, ClipSource::Pattern(2)));
            d.settle();
            let first = same(others(d), vec![]);
            let second = d.clips().iter().position(|c| c.position == 4 * BEAT && c.source == ClipSource::Pattern(1)).ok_or("no second clip")?;
            os_app::playlist::run(&mut d.app, os_app::playlist::Cmd::ClipEditSource(second));
            d.settle();
            Ok(both(first, same(others(d), vec![(3, 1, 60), (3, 1, 64)])))
        }),
        empty("ghost-list", PIANO, "a click on the ghost notes icon lists the channels, and a click on one hides its ghosts", |d| {
            d.click(Left, "", |a| *a == Action::PianoGhosts)?;
            d.click(Left, "", |a| *a == Action::PianoGhostChannel(2))?;
            Ok(same(others(d), vec![]))
        }),
        empty("ghost-menu", PIANO, "a right click on the icon has Show all, Show none and the ghost tracks and clips", |d| {
            d.click(Right, "", |a| *a == Action::PianoGhosts)?;
            let menu = d.menu();
            let all = ["Show all", "Show none", "Ghost tracks", "Ghost pattern clips"].iter().all(|w| menu.iter().any(|m| m == w));
            d.choose("Show none")?;
            let none = others(d).is_empty() && !d.app.state.piano.ghosts;
            Ok(Outcome { pass: all && none, measured: menu.join(", ") })
        }),
        used("piano.ghost-track", "Piano roll", "playlist_trackmenu.htm", "Show ghost notes in a playlist track's menu hides the notes of its clips", |d| {
            d.focus(Win::Playlist);
            d.app.state.playlist.popup = Some(os_app::playlist::track_menu(&d.app.state, 1, 300.0, 200.0));
            d.settle();
            d.choose("Show ghost notes")?;
            Ok(same(others(d), vec![]))
        }),
        empty("chord-top-down", PIANO, "Automatic chord (top down) builds a chord in the scale below the clicked note", |d| {
            stamp(d, "Automatic chord (top down)")?;
            click(d, Left, "", 4.0, 67)?;
            let k = keys(d);
            Ok(Outcome { pass: k.len() >= 3 && k.last() == Some(&67) && white(&k), measured: format!("{k:?}") })
        }),
        empty("chord-bottom-up", PIANO, "Automatic chord (bottom up) places a chord in the scale around the clicked note", |d| {
            stamp(d, "Automatic chord (bottom up)")?;
            click(d, Left, "", 4.0, 66)?;
            let k = keys(d);
            Ok(Outcome { pass: k.len() == 3 && white(&k) && k[0] <= 66 && k[2] >= 62, measured: format!("{k:?}") })
        }),
        tune("create-chords", PIANO, "a right click on the stamp icon makes chords under the notes of the melody, as groups", |d| {
            d.click(Right, "", |a| *a == Action::PianoStampMenu)?;
            d.choose("Create chords from all notes")?;
            let notes = mine(d);
            let chords: Vec<_> = (0..4).map(|b| notes.iter().filter(|n| n.position == b * BEAT).collect::<Vec<_>>()).collect();
            let tops: Vec<u16> = chords.iter().filter_map(|c| c.last().map(|n| n.key)).collect();
            let groups = chords.iter().all(|c| c.len() >= 3 && c[0].unk14 != 0 && c.iter().all(|n| n.unk14 == c[0].unk14));
            Ok(Outcome { pass: tops == [60, 62, 64, 60] && groups && white(&keys(d)), measured: format!("{:?}", keys(d)) })
        }),
        empty("same-type", PIANO, "Only show channels of the same type leaves other instruments out of the channel menu", |d| {
            d.app.state.session.project.get_mut().channels[0].kind = os_model::ChannelKind::Layer;
            let count = |d: &Desk| os_app::piano_tools::target_menu(&d.app.state, 0.0, 0.0).items.iter().filter(|i| i.label == "Channel 1").count();
            let before = count(d);
            d.click(Left, "", |a| *a == Action::PianoTarget)?;
            d.choose("Only show channels of the same type")?;
            Ok(same((before > 0, count(d)), (true, 0)))
        }),
    ]
}
