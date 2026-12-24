// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of single effects in numbers.

use os_engine::effects::eq::{self, Band, design::Design};
use os_engine::effects::{soft_clipper, stereo_enhancer};
use os_model::{Id, SlotPlugin};

use super::{Check, Outcome, behaves};
use crate::compare::{db, peak, rms};
use crate::lab::{Lab, clip_song};

const EQ: &str = "plugins/Fruity%20Parametric%20EQ%202.htm";
const EFFECTS: &str = "Effects";

fn through(lab: &Lab, sample: String, name: &str, state: Vec<u8>) -> Result<crate::compare::Audio, String> {
    let mut project = clip_song(sample, 4);
    project.mixer[0].slots[0] = Some(SlotPlugin { id: Id::NONE, name: name.into(), state });
    lab.render(&project)
}

pub fn checks() -> Vec<Check> {
    let mut checks = Vec::new();
    // Order, name, slope in dB per octave, level at the cutoff.
    let orders = [
        (0, "2", 12.0, None),
        (-1, "Steep 4", 24.0, Some(-3.0)),
        (-2, "Steep 6", 36.0, Some(-3.0)),
        (-3, "Steep 8", 48.0, Some(-3.0)),
        (1, "Gentle 4", 24.0, Some(-6.0)),
        (2, "Gentle 6", 36.0, None),
        (3, "Gentle 8", 48.0, Some(-12.0)),
    ];
    for (order, name, slope, corner) in orders {
        let corner_text = corner.map_or(String::new(), |c| format!(", about {c} dB at the cutoff"));
        checks.push(behaves(
            &format!("effects.eq2-{}", name.to_lowercase().replace(' ', "-")),
            EFFECTS,
            EQ,
            &format!("Parametric EQ 2 low pass, order {name}: -{slope} dB per octave{corner_text}"),
            move |_| {
                let hz = 200.0;
                let width = eq::default_width(eq::LOW_PASS);
                let band = Band { db: 0.0, freq: eq::freq_pos(hz), width, kind: eq::LOW_PASS, order };
                let at = |f: f64| band.response_db(f, Design::Ordinary(192000.0));
                let (fall, cut) = (at(3200.0) - at(6400.0), at(hz));
                let pass = (fall - slope).abs() < 1.0 && corner.is_none_or(|c| (cut - c).abs() < 1.0);
                Ok(Outcome { pass, measured: format!("-{fall:.1} dB per octave, {cut:.1} dB at the cutoff") })
            },
        ));
    }
    checks.push(behaves("effects.soft-clipper", EFFECTS, "plugins/Fruity%20Soft%20Clipper.htm", "Soft Clipper leaves a signal below its threshold alone and holds one above it under 0 dB", |lab| {
        let state = soft_clipper::Settings { v: soft_clipper::DEFAULTS }.to_state();
        let gain = |level: f32| -> Result<(f64, f64), String> {
            let sample = lab.sample(&format!("level-{level}"), 88200, move |t| {
                let v = (t * 441.0 * std::f64::consts::TAU).sin() as f32 * level;
                (v, v)
            })?;
            let out = through(lab, sample, "Fruity Soft Clipper", state.clone())?;
            let part = out.left_between(0.5, 1.0);
            Ok((db(rms(part) / (f64::from(level) / std::f64::consts::SQRT_2)), peak(part)))
        };
        let (quiet, (loud, top)) = (gain(0.25)?.0, gain(2.0)?);
        Ok(Outcome { pass: quiet.abs() < 0.05 && loud < -3.0 && top <= 1.0, measured: format!("{quiet:+.2} dB below the threshold, peak {:.2} dB above it", db(top)) })
    }));
    checks.push(behaves("effects.stereo-enhancer-mono", EFFECTS, "plugins/Fruity%20Stereo%20Enhancer.htm", "Stereo Enhancer's separation has no stereo effect on a mono sound (the level may change)", |lab| {
        let mut v = stereo_enhancer::DEFAULTS;
        v[stereo_enhancer::SEPARATION] = -96;
        let out = through(lab, lab.constant(2.0)?, "Fruity Stereo Enhancer", stereo_enhancer::Settings { v }.to_state())?;
        let level = |x: &[f32]| db(rms(x) / 0.5);
        let (l, r) = (level(out.left_between(0.5, 1.0)), level(out.right_between(0.5, 1.0)));
        Ok(Outcome { pass: l > -20.0 && (l - r).abs() < 0.05, measured: format!("{l:+.2} dB left, {r:+.2} dB right") })
    }));
    checks.push(behaves("effects.stereo-enhancer-offset", EFFECTS, "plugins/Fruity%20Stereo%20Enhancer.htm", "Stereo Enhancer's phase offset fully right delays the right side by 500 ms", |lab| {
        let mut v = stereo_enhancer::DEFAULTS;
        v[stereo_enhancer::PHASE] = 512;
        let burst = lab.sample("burst", 441, |_| (0.5, 0.5))?;
        let out = through(lab, burst, "Fruity Stereo Enhancer", stereo_enhancer::Settings { v }.to_state())?;
        let first = |x: &[f32]| x.iter().position(|s| s.abs() > 0.1).map_or(f64::NAN, |i| i as f64 * 1000.0 / f64::from(out.rate));
        let late = first(&out.right) - first(&out.left);
        Ok(Outcome { pass: (late - 500.0).abs() < 25.0, measured: format!("{late:.0} ms") })
    }));
    checks
}
