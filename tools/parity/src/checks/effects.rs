// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of single effects in numbers.

use os_engine::effects::eq::{self, Band, design::Design};
use os_engine::effects::{soft_clipper, stereo_enhancer};
use os_model::{Id, SlotPlugin};

use super::{Check, Outcome, behaves};
use crate::compare::{db, peak, rms};
use crate::lab::{Lab, TEMPO, clip_song};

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
    checks.extend(everyday());
    checks
}

/// A saved state of ints.
fn ints(v: &[i32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A tone's level behind an effect in dB, against its level before it, in the second half of its second.
fn tone(lab: &Lab, hz: f64, level: f32, name: &str, state: Vec<u8>) -> Result<(f64, f64), String> {
    let sample = lab.sample(&format!("tone-{hz}-{level}"), 48000, move |t| {
        let v = (t * hz * std::f64::consts::TAU).sin() as f32 * level;
        (v, v)
    })?;
    let out = through(lab, sample, name, state)?;
    let gain = |x: &[f32]| db(rms(x) / (f64::from(level) / std::f64::consts::SQRT_2));
    Ok((gain(out.left_between(0.4, 0.8)), gain(out.right_between(0.4, 0.8))))
}

/// The small mix effects, by what the manual says of them in numbers. The states are laid out as DawVert and PyFLP
/// read them.
fn everyday() -> Vec<Check> {
    let mut checks = Vec::new();
    let level = |db: f32| 10f32.powf(db / 20.0);
    const COMPRESSOR: &str = "plugins/Fruity%20Compressor.htm";
    checks.push(behaves("effects.compressor-ratio", EFFECTS, COMPRESSOR, "Fruity Compressor at 4:1 lets a signal 12 dB over the threshold out 3 dB over it", move |lab| {
        let (l, _) = tone(lab, 1000.0, level(-8.0), "Fruity Compressor", ints(&[2, -200, 40, 0, 0, 200, 0]))?;
        Ok(Outcome { pass: (l + 9.0).abs() < 0.3, measured: format!("{:.1} dB over", 12.0 + l) })
    }));
    checks.push(behaves("effects.compressor-soft-knee", EFFECTS, COMPRESSOR, "Fruity Compressor's soft knee, 15 dB wide, already compresses 5 dB below the threshold; the hard one does not", move |lab| {
        let at = |kind| tone(lab, 1000.0, level(-25.0), "Fruity Compressor", ints(&[2, -200, 300, 0, 0, 200, kind])).map(|g| g.0);
        let (hard, soft) = (at(0)?, at(3)?);
        Ok(Outcome { pass: hard.abs() < 0.05 && soft < -0.1, measured: format!("{hard:.2} dB hard, {soft:.2} dB soft") })
    }));
    checks.push(behaves("effects.delay2-steps", EFFECTS, "plugins/Fruity%20Delay%202.htm", "Fruity Delay 2's time is in steps of 48: 4:00 is a quarter note; ping pong puts every echo on the other side", |lab| {
        let click = lab.sample("click-left", 480, |_| (0.5, 0.0))?;
        let project_state = ints(&[0, 128, 0, 64, 192, 0, 2, 128]);
        let out = through(lab, click, "Fruity Delay 2", project_state)?;
        let rate = f64::from(out.rate);
        let first = |x: &[f32]| x.iter().position(|s| s.abs() > 0.05).map_or(f64::NAN, |i| i as f64 / rate);
        let (r, l) = (first(&out.right), first(&out.left));
        let beat = 60.0 / TEMPO;
        Ok(Outcome { pass: (r - beat).abs() < 0.01 && (l - 2.0 * beat).abs() < 0.01, measured: format!("echoes at {:.2} beats on the right, {:.2} on the left", r / beat, l / beat) })
    }));
    checks.push(behaves("effects.multiband-limiter", EFFECTS, "plugins/Fruity%20Multiband%20Compressor.htm", "Fruity Multiband Compressor's gain ends at 17 dB, and with the limiter on the output does not pass 0 dB", |lab| {
        use os_engine::effects::multiband as mb;
        let at = |limiter| {
            let mut v = mb::DEFAULTS;
            (v[mb::GAIN], v[mb::LIMITER]) = (mb::FULL, limiter);
            tone(lab, 1000.0, 0.1, "Fruity Multiband Compressor", ints(&[&[mb::VERSION][..], &v, &[0, 0]].concat())).map(|g| g.0)
        };
        let gain = at(0)?;
        let mut v = mb::DEFAULTS;
        (v[mb::GAIN], v[mb::LIMITER]) = (mb::FULL, 1);
        let out = through(lab, lab.sine(1000.0, 1.0)?, "Fruity Multiband Compressor", ints(&[&[mb::VERSION][..], &v, &[0, 0]].concat()))?;
        let top = db(peak(&out.left));
        Ok(Outcome { pass: (gain - 17.0).abs() < 0.2 && top <= 0.01, measured: format!("{gain:.1} dB, limited to {top:.2} dB") })
    }));
    checks.push(behaves("effects.waveshaper-poles", EFFECTS, "plugins/Fruity%20WaveShaper.htm", "Fruity WaveShaper treats both halves of the wave alike in unipolar mode and apart in bipolar mode", |lab| {
        use os_engine::effects::wave_shaper as ws;
        // The curve is at the top from the middle on.
        let point = |dist, level| os_dsp::curve::Point { dist, level, ..Default::default() };
        let mut state = ws::with_curve(&ws::default_state(), &[point(0.0, 0.0), point(0.5, 1.0), point(0.5, 1.0)]);
        let mean = |state: Vec<u8>| -> Result<f64, String> {
            let out = through(lab, lab.sine(441.0, 1.0)?, "Fruity WaveShaper", state)?;
            let x = out.left_between(0.25, 0.75);
            Ok(x.iter().map(|&v| f64::from(v)).sum::<f64>() / x.len() as f64)
        };
        let uni = mean(state.clone())?;
        state[16] = 1;
        let bi = mean(state)?;
        Ok(Outcome { pass: uni.abs() < 0.01 && bi > 0.2, measured: format!("mean {uni:.3} unipolar, {bi:.3} bipolar") })
    }));
    checks.push(behaves("effects.blood-overdrive-level", EFFECTS, "plugins/Fruity%20Blood%20Overdrive.htm", "Fruity Blood Overdrive's output is up to three times as loud as the input, and clipped at 0 dB", |lab| {
        let quiet = tone(lab, 1000.0, 0.001, "Fruity Blood Overdrive", ints(&[3, 0, 5000, 0, 0, 0, 10000, 0, 0]))?.0;
        let out = through(lab, lab.sine(200.0, 1.0)?, "Fruity Blood Overdrive", ints(&[3, 0, 5000, 10000, 1, 0, 10000, 0, 0]))?;
        let top = peak(&out.left);
        Ok(Outcome { pass: (quiet - db(3.0)).abs() < 1.0 && top <= 1.0 + 1e-4, measured: format!("{quiet:+.1} dB when quiet, peak {:.2} dB when driven", db(top)) })
    }));
    checks.push(behaves("effects.panomatic-volume", EFFECTS, "plugins/Fruity%20PanOMatic.htm", "Fruity PanOMatic turns the sound to one side and its LFO changes the level", |lab| {
        let (l, r) = tone(lab, 1000.0, 0.5, "Fruity PanOMatic", ints(&[0, 256, 0, 0, 0, 20000]))?;
        let sample = lab.constant(1.0)?;
        let out = through(lab, sample, "Fruity PanOMatic", ints(&[128, 256, 2, 2, 128, 1000]))?;
        let x = out.left_between(0.25, 0.75);
        let (hi, lo) = (peak(x), x.iter().fold(f64::MAX, |a, &v| a.min(f64::from(v.abs()))));
        Ok(Outcome { pass: l > -4.0 && r < -60.0 && hi > 0.3 && lo < 0.01, measured: format!("{l:+.1} dB left, {r:+.1} dB right; the square LFO goes from {hi:.2} to {lo:.2}") })
    }));
    checks.push(behaves("effects.soundgoodizer-blend", EFFECTS, "plugins/Soundgoodizer.htm", "Soundgoodizer's knob blends from the untouched sound to the maximized one", |lab| {
        let at = |amount| tone(lab, 1000.0, 0.05, "Soundgoodizer", ints(&[3, 0, amount])).map(|g| g.0);
        let (none, full) = (at(0)?, at(1000)?);
        Ok(Outcome { pass: none.abs() < 0.3 && full > 1.0, measured: format!("{none:+.1} dB at 0%, {full:+.1} dB at 100%") })
    }));
    const MAXIMUS: &str = "plugins/Maximus.htm";
    checks.push(behaves("effects.maximus-bands", EFFECTS, MAXIMUS, "Maximus works on three frequency bands: muting the low one takes the lows and leaves the rest", |lab| {
        use os_engine::effects::maximus::state as mx;
        let mut st = mx::State::new_default();
        st.params[mx::P_LOW_CUT] = -1;
        let whole = st.to_bytes();
        st.params[mx::band(mx::LOW, mx::B_MODE)] = mx::MODE_MUTED;
        let cut = st.to_bytes();
        let at = |hz| Ok::<_, String>(tone(lab, hz, 0.1, "Maximus", cut.clone())?.0 - tone(lab, hz, 0.1, "Maximus", whole.clone())?.0);
        let (low, high) = (at(50.0)?, at(5000.0)?);
        Ok(Outcome { pass: low < -20.0 && high.abs() < 0.3, measured: format!("{low:+.1} dB at 50 Hz, {high:+.1} dB at 5 kHz") })
    }));
    checks.push(behaves("effects.maximus-limits", EFFECTS, MAXIMUS, "Maximus maximizes: with its gain up quiet sounds get louder and loud ones stay under 0 dB", |lab| {
        use os_engine::effects::maximus::state as mx;
        let mut st = mx::State::new_default();
        st.params[mx::band(mx::MASTER, mx::B_PRE)] = 1500;
        let quiet = tone(lab, 1000.0, 0.02, "Maximus", st.to_bytes())?.0;
        let out = through(lab, lab.sine(1000.0, 1.0)?, "Maximus", st.to_bytes())?;
        let top = db(peak(out.left_between(0.3, 0.8)));
        Ok(Outcome { pass: quiet > 3.0 && top <= 0.1, measured: format!("{quiet:+.1} dB of a quiet tone, a loud one peaks at {top:.2} dB") })
    }));
    checks.push(behaves("effects.curve-tools", EFFECTS, "plugins/Fruity%20Love%20Philter.htm", "Love Philter's and Maximus' envelope menus normalize, scale, thin out and smooth the curve", |_| {
        use os_dsp::curve::{Curve, ENVELOPE, Point};
        use os_dsp::curve_edit::{self as edit, Tool};
        let make = |v: &[(f32, f32)]| {
            let mut c = Curve::default_of(ENVELOPE);
            c.points = v.iter().map(|&(dist, level)| Point { dist, level, ..Point::default() }).collect();
            c.prepare();
            c
        };
        let levels = |c: &Curve| c.points.iter().map(|p| p.level).collect::<Vec<_>>();
        let mut c = make(&[(0.0, 0.25), (1.0, 0.75), (1.0, 0.5)]);
        edit::apply(&mut c, Tool::Normalize);
        let normal = levels(&c);
        edit::scale(&mut c, 0.5);
        let half = levels(&c);
        let mut c = make(&[(0.0, 0.0), (1.0, 0.5), (1.0, 1.0), (1.0, 0.5), (1.0, 0.0)]);
        edit::apply(&mut c, Tool::Decimate);
        let thin = levels(&c);
        edit::apply(&mut c, Tool::AllSmooth);
        let smooth = c.points[1..].iter().all(|p| p.mode == 10);
        let pass = normal == [0.0, 1.0, 0.5] && half == [0.25, 0.75, 0.5] && thin == [0.0, 1.0, 0.0] && smooth;
        Ok(Outcome { pass, measured: format!("normalized {normal:?}, scaled to half {half:?}, five points become {}", thin.len()) })
    }));
    checks.push(behaves("effects.love-philter-slopes", EFFECTS, "plugins/Fruity%20Love%20Philter.htm", "Fruity Love Philter's x1, x2 and x3 modes are 12, 24 and 36 dB per octave", |lab| {
        use os_engine::effects::love_philter::state as lp;
        let mut fall = Vec::new();
        for order in 1..=3 {
            let mut st = lp::State::new_default();
            (st.filters[0].kind, st.filters[0].order) = (lp::VANILLA_LP, order);
            st.filters[0].controls[lp::C_CUT] = 60;
            let at = |hz| tone(lab, hz, 0.5, "Fruity Love Philter", st.to_bytes()).map(|g| g.0);
            fall.push(at(1000.0)? - at(2000.0)?);
        }
        Ok(super::all_near(&fall, &[12.0, 24.0, 36.0], 2.0, "dB from 1 to 2 kHz"))
    }));
    checks
}
