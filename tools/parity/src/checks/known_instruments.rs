// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! 3x Osc and Sytrus, whose settings FL Studio's project files hold and Lemon Studio reads. Sytrus is measured in a
//! project, as a file would play it.

use citrus::state::State;
use os_model::ChannelKind;

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, db, fundamental, partial, peak, rms};
use crate::lab::{Lab, channel, note, song};
use crate::player::Value::{At, To};
use crate::player::{Player, Value, press};

/// What 3x Osc's oscillators play at C5 with their tuning at 0: an octave over the note's name.
const HZ: f64 = 523.2511;

/// The built-in 3x Osc, its oscillators as `settings` say, playing C5 for a second.
fn osc(settings: &[(&str, Value)]) -> Result<Audio, String> {
    Ok(Player::instrument("Lemon Trio")?.with(settings)?.play(&[press(60, 0.0, 1.0)], 1.1))
}

/// Oscillator 1 alone.
const ALONE: [(&str, Value); 2] = [("Osc 2 mix level", At(0.0)), ("Osc 3 mix level", At(0.0))];

fn alone(settings: &[(&str, Value)]) -> Result<Audio, String> {
    osc(&[&ALONE, settings].concat())
}

/// How far the sound is from `from` Hz.
fn semitones(a: &Audio, from: f64) -> Result<f64, String> {
    let hz = fundamental(a.left_between(0.4, 0.95), a.rate).ok_or("no pitch heard")?;
    Ok(12.0 * (hz / from).log2())
}

/// A second of C5 on a Sytrus channel in a project.
fn sytrus(lab: &Lab, patch: impl FnOnce(&mut State), project: impl FnOnce(&mut os_model::Project)) -> Result<Audio, String> {
    let mut state = citrus::preset::default_patch();
    patch(&mut state);
    let mut c = channel(0, ChannelKind::Plugin, None);
    c.plugin = Some("Sytrus".into());
    c.plugin_state = Some(state.to_bytes(None));
    let mut p = song(vec![c], vec![note(0, 0, 192, 60)], 4);
    project(&mut p);
    lab.render(&p)
}

fn add(to: &mut Vec<Check>, id: &str, page: &str, expected: &str, measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static) {
    to.push(behaves(&format!("instruments.{id}"), "Instruments", &format!("plugins/{page}.htm"), expected, measure));
}

pub fn checks() -> Vec<Check> {
    let mut list = Vec::new();
    let c = &mut list;

    const OSC: &str = "3x%20Osc";
    add(c, "3x-osc-coarse", OSC, "3x Osc's coarse tuning goes from -24 to +24 semitones", |_| {
        let at = |v| semitones(&alone(&[("Osc 1 coarse pitch", At(v))])?, HZ);
        Ok(all_near(&[at(0.0)?, at(0.5)?, at(1.0)?], &[-24.0, 0.0, 24.0], 0.05, "semitones"))
    });
    add(c, "3x-osc-fine", OSC, "3x Osc's fine tuning goes from -1 to +1 semitone", |_| {
        let at = |v| semitones(&alone(&[("Osc 1 fine pitch", At(v))])?, HZ);
        Ok(all_near(&[at(0.0)?, at(1.0)?], &[-1.0, 1.0], 0.03, "semitones"))
    });
    add(c, "3x-osc-shapes", OSC, "3x Osc has a sine, a triangle, a square and a saw", |_| {
        // The third and second partials, which tell the shapes apart.
        let of = |shape| {
            let a = alone(&[("Osc 1 shape", At(f64::from(shape) / 6.0))])?;
            let part = |n: f64| partial(a.left_between(0.4, 0.9), a.rate, HZ * n);
            Ok::<_, String>([part(2.0) / part(1.0), part(3.0) / part(1.0)])
        };
        let got = [of(0)?, of(1)?, of(2)?, of(3)?].concat();
        Ok(all_near(&got, &[0.0, 0.0, 0.0, 1.0 / 9.0, 0.0, 1.0 / 3.0, 0.5, 1.0 / 3.0], 0.03, "of the first partial"))
    });
    add(c, "3x-osc-pan", OSC, "3x Osc pans each oscillator by itself", |_| {
        let set = [("Osc 1 panning", At(0.0)), ("Osc 2 panning", At(1.0)), ("Osc 1 shape", To("Sine")), ("Osc 2 shape", To("Sine"))];
        let a = osc(&[&[("Osc 2 mix level", At(0.5)), ("Osc 3 mix level", At(0.0)), ("Osc 1 coarse pitch", At(0.5)), ("Osc 2 coarse pitch", At(0.75))][..], &set].concat())?;
        let part = |x: &[f32], hz: f64| partial(x, a.rate, hz);
        let (l, r) = (a.left_between(0.4, 0.9), a.right_between(0.4, 0.9));
        let (low, high) = (HZ, HZ * 2.0);
        let (left, right) = (db(part(l, low) / part(l, high)), db(part(r, high) / part(r, low)));
        Ok(Outcome { pass: left > 40.0 && right > 40.0, measured: format!("left is oscillator 1 by {left:.0} dB, right oscillator 2 by {right:.0} dB") })
    });
    add(c, "3x-osc-mix", OSC, "3x Osc's mix level replaces the oscillators before it: at 100 % only oscillator 2 is left", |_| {
        let a = osc(&[("Osc 2 mix level", At(1.0)), ("Osc 3 mix level", At(0.0)), ("Osc 1 shape", To("Sine")), ("Osc 2 shape", To("Sine")), ("Osc 1 coarse pitch", At(0.5)), ("Osc 2 coarse pitch", At(0.75))])?;
        let x = a.left_between(0.4, 0.9);
        let d = db(partial(x, a.rate, HZ * 2.0) / partial(x, a.rate, HZ));
        Ok(Outcome { pass: d > 40.0, measured: format!("oscillator 2 is {d:.0} dB over oscillator 1") })
    });
    add(c, "3x-osc-detune", OSC, "3x Osc's detune sets the left and right side apart, and does nothing in the middle", |_| {
        let at = |v| {
            let a = alone(&[("Osc 1 stereo detune", At(v))])?;
            let hz = |x: &[f32]| fundamental(x, a.rate).ok_or("no pitch heard");
            Ok::<_, String>(1200.0 * (hz(a.right_between(0.4, 0.95))? / hz(a.left_between(0.4, 0.95))?).log2())
        };
        let (none, full) = (at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: none.abs() < 0.2 && full.abs() > 10.0, measured: format!("{none:.1} and {full:.1} cents apart") })
    });

    const SYTRUS: &str = "Sytrus";
    add(c, "sytrus-pitch", SYTRUS, "Sytrus' master pitch goes from -2 to +2 octaves", |lab| {
        let at = |n| semitones(&sytrus(lab, |s| s.main_pitch = n, |_| {})?, HZ / 2.0);
        Ok(all_near(&[at(-24)?, at(0)?, at(24)?], &[-24.0, 0.0, 24.0], 0.05, "semitones"))
    });
    add(c, "sytrus-volume", SYTRUS, "Sytrus' master level sets the volume of the patch, to silence", |lab| {
        let at = |v| Ok::<_, String>(db(peak(sytrus(lab, |s| s.main_volume = v, |_| {})?.left_between(0.0, 0.9))));
        let (none, half, full) = (at(0)?, at(64)?, at(128)?);
        Ok(Outcome { pass: none < -90.0 && half < full - 3.0 && full > -40.0, measured: format!("{none:.0}, {half:.1} and {full:.1} dB from none to full") })
    });
    add(c, "sytrus-sub", SYTRUS, "Sytrus' unison sub level adds each unison voice an octave lower", |lab| {
        let at = |sub| {
            let a = sytrus(lab, |s| (s.s[8], s.s[12]) = (3, sub), |_| {})?;
            let x = a.left_between(0.3, 0.9);
            Ok::<_, String>(db(partial(x, a.rate, 130.8128) / rms(x)))
        };
        let (none, full) = (at(0)?, at(96)?);
        Ok(Outcome { pass: full > none + 20.0, measured: format!("the lower octave is {none:.0} dB, then {full:.0} dB of the sound") })
    });
    for (law, expected, wanted) in [(None, "circular panning raises a hard-panned Sytrus channel by 3 dB", 3.0), (Some(2), "triangular panning keeps a hard-panned Sytrus channel at its centre level", 0.0)] {
        let id = if law.is_some() { "sytrus-triangular" } else { "sytrus-circular" };
        c.push(behaves(&format!("instruments.{id}"), "Instruments", "songsettings_settings.htm", expected, move |lab| {
            let at = |pan| {
                let a = sytrus(lab, |_| {}, |p| {
                    p.panning_law = law;
                    p.channels[0].pan = pan;
                })?;
                Ok::<_, String>(db(rms(a.right_between(0.2, 0.9))))
            };
            Ok(near(at(1.0)? - at(0.0)?, wanted, 0.1, "dB"))
        }));
    }
    list
}
