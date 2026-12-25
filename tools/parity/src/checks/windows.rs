// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the windows do when they are used: each check does an action the manual describes ([`crate::desk`]) and looks at
//! what changed.

mod automation;
mod browser;
mod channel;
mod events;
mod extras;
mod menus;
mod mixer;
mod performance;
mod piano;
mod playlist;
mod preset_map;
mod rack;
mod sampler;
mod surface;
mod tools;
mod transport;

use os_model::{Clip, ClipSource, MixerTrack, Note, Pattern, Project};

use super::{Check, Outcome, behaves};
use crate::desk::Desk;
use crate::lab::{BEAT, Lab, note, sampler, song};

const SHORTCUTS: &str = "basics_shortcuts.htm";
const SEQUENCER: &str = "Channel rack and sequencer";

/// A check on the opened [`studio`].
fn used(id: &str, area: &'static str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Result<Outcome, String> + 'static) -> Check {
    behaves(id, area, page, expected, move |lab| {
        let mut desk = Desk::open(lab, &studio(lab)?)?;
        act(&mut desk)
    })
}

/// Passes when `got` is `wanted`; the report shows what it was.
fn same<T: PartialEq + std::fmt::Debug>(got: T, wanted: T) -> Outcome {
    Outcome { pass: got == wanted, measured: format!("{got:?}") }
}

/// Passes when `first` and `second` hold, one after the other.
fn both(first: Outcome, second: Outcome) -> Outcome {
    Outcome { pass: first.pass && second.pass, measured: format!("{}, then {}", first.measured, second.measured) }
}

/// The project the checks work on: four samplers, `Channel 1` to `Channel 4`, on mixer tracks 1 to 4. Pattern 1 has steps
/// 1, 5, 9 and 13 on channel 1 and step 5 on channel 2; pattern 2 has a chord of two long notes on channel 3; pattern 3
/// is empty. The playlist has pattern 1 at bars 1 and 2 of track 1 and pattern 2 at bar 1 of track 2.
fn studio(lab: &Lab) -> Result<Project, String> {
    let sample = lab.sine(441.0, 0.2)?;
    let channels = (0..4).map(|i| {
        let mut c = sampler(i, sample.clone());
        c.mixer_track = i + 1;
        c
    });
    let mut p = song(channels.collect(), vec![], 4);
    let mut steps: Vec<Note> = (0..4).map(|i| note(0, i * BEAT, 0, 60)).collect();
    steps.push(note(1, BEAT, 0, 60));
    steps.sort_by_key(|n| (n.position, n.channel));
    let chord = vec![note(2, 0, 2 * BEAT, 60), note(2, 0, 2 * BEAT, 64)];
    p.patterns = vec![
        Pattern { number: 1, notes: steps, ..Default::default() },
        Pattern { number: 2, notes: chord, ..Default::default() },
    ];
    p.mixer = (0..=20).map(MixerTrack::new).collect();
    let bar = 4 * BEAT;
    let mut clips = vec![
        Clip::new(0, bar, 0, ClipSource::Pattern(1)),
        Clip::new(0, bar, 1, ClipSource::Pattern(2)),
        Clip::new(bar, bar, 0, ClipSource::Pattern(1)),
    ];
    for (id, c) in (1..).zip(&mut clips) {
        c.set_id(id);
    }
    p.arrangements[0].clips = clips;
    Ok(p)
}

pub fn checks() -> Vec<Check> {
    let mut checks = Vec::new();
    checks.extend(rack::checks());
    checks.extend(piano::checks());
    checks.extend(playlist::checks());
    checks.extend(mixer::checks());
    checks.extend(browser::checks());
    checks.extend(transport::checks());
    checks.extend(surface::checks());
    checks.extend(events::checks());
    checks.extend(automation::checks());
    checks.extend(channel::checks());
    checks.extend(sampler::checks());
    checks.extend(menus::checks());
    checks.extend(extras::checks());
    checks.extend(performance::checks());
    checks.extend(tools::checks());
    checks.extend(preset_map::checks());
    checks
}
