// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Every factory preset, demo project and template plays, at a sensible level, in tune, and stops ([`crate::presets`]).
//! What may differ on purpose is listed here with the reason.

use super::{Check, Outcome, behaves};
use crate::lab::Lab;
use crate::live;
use crate::presets::{Song, Sound, all, copies, songs};

const AREA: &str = "Sounds and presets";

/// Presets that are off the key on purpose.
const UNTUNED: &[&str] = &[
    // Ring modulated or stretched partials.
    "Citrus/Synths/Ring Fence",
    "Smith/Synths/Static Bloom",
    // A fifth on top of the note.
    "Lemon Trio/Bass/Square bass",
    "Lemon Trio/Bass/Square bass 3",
    // A chord that the pitch LFO plays.
    "Lemon Trio/Keys and bells/Chip",
    "Lemon Trio/Keys and bells/Chip 3",
    // Two oscillators 60 cents apart, the key between them.
    "Lemon Trio/Leads/Trance lead",
];
/// Categories without a pitch to hold: drums, noises, voices that glide, and what moves the pitch.
const UNPITCHED: &[&str] = &["Drums", "Kicks", "Kits", "Loops", "Bells", "Effects", "Voices", "Motion"];
/// Lemon Sampler's presets that make the sample quieter or louder: that is what they are for.
const LEVELS: &[&str] = &["Lemon Sampler/Effects/Fade in and out", "Lemon Sampler/Effects/Loud and proud", "Lemon Sampler/Shape/Slow swell", "Lemon Sampler/Tone/Resonant"];
/// Plugins and presets that sound the same with this test's sounds and differ with others.
const ALIKE: &[&str] = &[
    // Shows a picture and leaves the sound alone.
    "Lemon Drop/",
    // The sample's own loop, end and silence, which the test's sample does not have.
    "Lemon Sampler/",
    // Noise gates, which open at the test's music.
    "Lemon Limiter/Gate and ducking/Noise gate",
    "Lemon Limiter/Loudness/Maximum loudness, noise gated",
    // Flat, with other kinds of bands to start from.
    "Lemon Parametric EQ/",
    // The same settings in FL Studio too.
    "Press/Mastering/Max loudness 2",
];

/// Passes when `wrong` finds nothing to say about any preset.
fn every(id: &str, expected: &str, wrong: impl Fn(&Sound) -> Option<String> + 'static) -> Check {
    behaves(id, AREA, "", expected, move |lab: &Lab| {
        let sounds = all(lab)?;
        let bad: Vec<String> = sounds.iter().filter_map(|s| wrong(s).map(|w| format!("{} {w}", s.title()))).collect();
        Ok(outcome(sounds.len(), "presets", &bad))
    })
}

fn outcome(of: usize, what: &str, bad: &[String]) -> Outcome {
    let found = if bad.is_empty() { format!("all {of} {what}") } else { format!("{} of {of} {what} do not: {}", bad.len(), bad.join("; ")) };
    Outcome { pass: bad.is_empty() && of > 0, measured: found }
}

fn every_song(id: &str, expected: &str, wrong: impl Fn(&Song) -> Option<String> + 'static) -> Check {
    behaves(id, AREA, "", expected, move |lab: &Lab| {
        let songs = songs(lab)?;
        let bad: Vec<String> = songs.iter().filter_map(|s| wrong(s).map(|w| format!("{} {w}", s.name))).collect();
        Ok(outcome(songs.len(), "demo projects and templates", &bad))
    })
}

pub fn checks() -> Vec<Check> {
    let named = |list: &[&str], s: &Sound| list.contains(&s.title().as_str());
    let checks = vec![
        every("presets.play", "every factory preset loads and makes a sound", |s| match &s.error {
            Some(e) => Some(e.clone()),
            None => (s.loud < -45.0).then(|| format!("is silent ({:.0} dB)", s.loud)),
        }),
        every("presets.level", "an instrument's presets are about equally loud and stay under full scale", move |s| {
            let fine = !s.instrument || named(LEVELS, s) || (s.peak < 1.0 && (-31.0..-6.0).contains(&s.loud));
            (!fine).then(|| format!("is at {:.1} dB, peak {:.1} dB", s.loud, s.peak))
        }),
        every("presets.effect-level", "an effect's preset gives back music about as loud as it got it (-15 dB)", |s| {
            (!s.instrument && !(-40.0..-4.0).contains(&s.loud)).then(|| format!("is at {:.1} dB", s.loud))
        }),
        every("presets.stop", "a preset is silent ten seconds after the note or the music", |s| (s.rest > -60.0).then(|| format!("is at {:.0} dB", s.rest))),
        every("presets.tune", "an instrument's presets play the key they are given", move |s| {
            let off = s.cents.unwrap_or(0.0);
            let tuned = UNPITCHED.contains(&s.category) || named(UNTUNED, s) || (off.abs() <= 15.0 && s.over <= 15.0);
            (!tuned).then(|| format!("is {off:.0} cents off, with a partial {:.0} dB over the key's own", s.over))
        }),
        behaves("presets.copies", AREA, "", "no two presets of a plugin are the same sound", |lab| {
            let sounds = all(lab)?;
            let known = |s: &Sound| ALIKE.iter().any(|a| s.title().starts_with(a));
            let bad: Vec<String> = copies(sounds).into_iter().filter(|(a, b)| !known(a) && !known(b)).map(|(a, b)| format!("{} is {}", a.title(), b.title())).collect();
            Ok(outcome(sounds.len(), "presets", &bad))
        }),
        every_song("presets.songs-level", "every demo project and template plays at a usual level, under full scale", |s| {
            let floor = if s.demo { -22.0 } else { -24.0 };
            (s.peak > 0.0 || !(floor..-8.0).contains(&s.loud)).then(|| format!("is at {:.1} dB, peak {:.1} dB", s.loud, s.peak))
        }),
        every_song("presets.songs-channels", "every channel of a demo project and a template can be heard", |s| {
            let silent: Vec<&str> = s.parts.iter().filter(|(_, level)| *level < -30.0).map(|(n, _)| n.as_str()).collect();
            (!silent.is_empty() || s.parts.is_empty()).then(|| format!("has silent channels: {}", silent.join(", ")))
        }),
        every_song("presets.songs-end", "a demo project and a template have no hole in them and end in silence", |s| {
            (s.gap > 1.0 || s.end > -60.0).then(|| format!("is silent for {:.1} s, ends at {:.0} dB", s.gap, s.end))
        }),
        behaves("presets.songs-live", AREA, "", "a demo project sounds the same played as exported", |lab| {
            let heard = live::demos(lab)?.iter().map(|(name, path)| live::hear_whole(name, path, 6)).collect::<Result<Vec<_>, _>>()?;
            let bad: Vec<String> = heard.iter().filter(|h| !h.same()).map(live::Heard::line).collect();
            Ok(outcome(heard.len(), "demo projects", &bad))
        }),
    ];
    // No page of the manual: this is what a user may expect of any preset.
    checks.into_iter().map(|c| Check { source: "https://github.com/ItsAlphaNeon/Lemon-Studio (docs/fl-parity.md, \"Presets and demos\")".into(), ..c }).collect()
}
