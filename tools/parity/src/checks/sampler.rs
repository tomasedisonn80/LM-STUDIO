// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The sampler's own settings: declicking and the stretch methods.

use os_model::{Project, stretch_mode};

use super::{Check, Outcome, behaves, near};
use crate::compare::{compare, db};
use crate::lab::{BEAT, RATE, clip_song};

const PAGE: &str = "chansettings_sampler.htm";
const STRETCHING: &str = "Time stretching";

pub fn checks() -> Vec<Check> {
    let mut checks = Vec::new();
    // Where a cosine fade is halfway: half its length.
    for (mode, id, name, ms) in [(3u8, "generic", "Generic (bleeding)", 20.0), (4, "smooth", "Smooth (bleeding)", 100.0)] {
        checks.push(behaves(
            &format!("sampler.declick-{id}-in"),
            "Playlist",
            PAGE,
            &format!("declicking {name} fades a clip in over {ms} ms along a cosine"),
            move |lab| {
                let mut project = clip_song(lab.constant(2.0)?, 4);
                project.channels[0].sound.declick = mode;
                let audio = lab.render(&project)?;
                let full = audio.left[RATE as usize / 2];
                let at = |share: f32| audio.left.iter().position(|v| *v >= full * share).map_or(f64::NAN, |i| i as f64 * 1000.0 / f64::from(RATE));
                let (half, end) = (at(0.5), at(0.9999));
                let pass = (half - ms / 2.0).abs() < ms * 0.03 && (end - ms).abs() < ms * 0.05;
                Ok(Outcome { pass, measured: format!("half way after {half:.1} ms, full after {end:.1} ms") })
            },
        ));
    }
    checks.push(behaves("sampler.declick-out", "Playlist", PAGE, "declicking Out only fades a cut clip out over 10 ms, inside the clip or after it, with no fade in", |lab| {
        let mut project = clip_song(lab.constant(2.0)?, 4);
        project.arrangements[0].clips[0].length = 2 * BEAT;
        let audio = lab.render(&project)?;
        let full = audio.left[RATE as usize / 2];
        let last = |share: f32| audio.left.iter().rposition(|v| *v >= full * share).map_or(f64::NAN, |i| i as f64 * 1000.0 / f64::from(RATE));
        let length = last(0.0001) - last(0.9999);
        Ok(Outcome { pass: (length - 10.0).abs() < 1.0 && audio.left[1] > full * 0.99, measured: format!("fades out over {length:.1} ms") })
    }));

    // A clip stretched to twice its length: a method keeps the pitch, resampling halves it.
    let methods = [
        (stretch_mode::RESAMPLE, "resample", "Resample", -12.0),
        (stretch_mode::STRETCH, "stretch", "Stretch", 0.0),
        (stretch_mode::STRETCH_PRO, "stretch-pro", "Stretch pro", 0.0),
        (stretch_mode::E3_GENERIC, "e3-generic", "e3 Generic", 0.0),
        (stretch_mode::E3_MONO, "e3-mono", "e3 Mono", 0.0),
        (stretch_mode::SLICE_STRETCH, "slice-stretch", "Slice stretch", 0.0),
        (stretch_mode::AUTO, "auto", "Auto", 0.0),
        (stretch_mode::E2_GENERIC, "e2-generic", "e2 Generic", 0.0),
        (stretch_mode::E2_TRANSIENT, "e2-transient", "e2 Transient", 0.0),
        (stretch_mode::E2_MONO, "e2-mono", "e2 Mono", 0.0),
        (stretch_mode::E2_SPEECH, "e2-speech", "e2 Speech", 0.0),
    ];
    for (mode, id, name, wanted) in methods {
        let what = if wanted == 0.0 { "keeps the pitch" } else { "drops an octave" };
        checks.push(behaves(
            &format!("stretch.{id}"),
            STRETCHING,
            PAGE,
            &format!("{name}: a sound stretched to twice its length lasts twice as long and {what}"),
            move |lab| {
                let audio = lab.render(&stretched(lab.sine(441.0, 1.0)?, mode))?;
                let end = audio.left.iter().rposition(|v| v.abs() > 0.05).unwrap_or(0) as f64 / f64::from(RATE);
                let hz = audio.frequency(0.5, 1.5).ok_or("no steady tone to measure")?;
                let pitch = 12.0 * (hz / 441.0).log2();
                Ok(Outcome {
                    pass: (end - 2.0).abs() < 0.05 && (pitch - wanted).abs() < 0.1,
                    measured: format!("{end:.2} s, {pitch:+.2} semitones"),
                })
            },
        ));
    }
    checks.push(behaves(
        "stretch.transients",
        STRETCHING,
        PAGE,
        "the methods are different algorithms: e2 Transient does not give what e2 Generic does on drums",
        |lab| {
            let hits = lab.sample("hits", RATE as usize, |t| {
                let since = t % 0.25;
                let v = ((since * 180.0 * std::f64::consts::TAU).sin() * (-since * 30.0).exp() * 0.5) as f32;
                (v, v)
            })?;
            let generic = lab.render(&stretched(hits.clone(), stretch_mode::E2_GENERIC))?;
            let transient = lab.render(&stretched(hits, stretch_mode::E2_TRANSIENT))?;
            let d = compare(&generic, &transient)?;
            Ok(Outcome { pass: d.shape_db > -60.0, measured: format!("they null to {:.0} dB", d.shape_db) })
        },
    ));
    checks.push(behaves("stretch.level", STRETCHING, PAGE, "stretching keeps the level", |lab| {
        let source = lab.sine(441.0, 1.0)?;
        let plain = lab.render(&clip_song(source.clone(), 2))?;
        let long = lab.render(&stretched(source, stretch_mode::E3_GENERIC))?;
        let level = |a: &crate::compare::Audio| db(crate::compare::rms(a.left_between(0.3, 0.7)));
        Ok(near(level(&long) - level(&plain), 0.0, 0.5, "dB"))
    }));
    checks
}

fn stretched(sample: String, mode: i32) -> Project {
    let mut project = clip_song(sample, 4);
    let sound = &mut project.channels[0].sound;
    sound.set_stretch_multiplier(2.0);
    sound.stretch[3] = mode as u32;
    project
}
