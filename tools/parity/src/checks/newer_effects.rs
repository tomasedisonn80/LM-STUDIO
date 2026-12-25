// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of the effects whose saved settings have no public layout, measured on the effect by itself
//! ([`crate::player`]).

use std::f64::consts::{SQRT_2, TAU};

use lemon_small_fx::{convolver, morph_eq};
use os_engine::effects::{convolver as impulse, equo};

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, brightness, db, fundamental, partial, peak, rms};
use crate::lab::Lab;
use crate::player::Value::{At, To};
use crate::player::{Player, Value};

pub(super) type Settings<'a> = &'a [(&'a str, Value)];

/// A sine on both sides.
pub(super) fn sine(hz: f64, level: f64) -> impl Fn(f64) -> (f32, f32) {
    move |t| {
        let v = ((t * hz * TAU).sin() * level) as f32;
        (v, v)
    }
}

pub(super) fn run(name: &str, settings: Settings, seconds: f64, f: impl Fn(f64) -> (f32, f32)) -> Result<Audio, String> {
    Ok(Player::effect(name)?.with(settings)?.through(seconds, f))
}

/// How far the effect's sound is from what went in, in dB of it: far below 0 when nothing changed.
pub(super) fn changed(name: &str, settings: Settings) -> Result<f64, String> {
    let sound = |t: f64| ((t * 330.0 * TAU).sin() as f32 * 0.3, (t * 990.0 * TAU).sin() as f32 * 0.2);
    let out = run(name, settings, 1.0, sound)?;
    let same: Vec<f32> = (0..out.left.len()).map(|i| sound(i as f64 / f64::from(out.rate)).0).collect();
    let from = out.rate as usize / 2;
    // An effect that looks ahead gives the same sound later.
    let off = |late: usize| {
        let d: Vec<f32> = (from..out.left.len()).map(|i| out.left[i] - same[i - late]).collect();
        rms(&d)
    };
    let best = (0..out.rate as usize / 8).map(off).fold(f64::MAX, f64::min);
    Ok(db(best / rms(&same[from..])))
}

/// An amount at its lowest that leaves the sound as it is.
pub(super) fn untouched(name: &'static str, settings: Settings<'static>) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let d = changed(name, settings)?;
        Ok(Outcome { pass: d < -40.0, measured: format!("the difference is {d:.0} dB of the sound") })
    }
}

/// The level of a steady tone behind the effect, in dB against its level before it, left and right.
pub(super) fn gain(name: &str, settings: Settings, hz: f64, level: f64) -> Result<(f64, f64), String> {
    let out = run(name, settings, 2.0, sine(hz, level))?;
    let of = |x: &[f32]| db(rms(x) * SQRT_2 / level);
    Ok((of(out.left_between(1.0, 1.9)), of(out.right_between(1.0, 1.9))))
}

pub(super) fn add(to: &mut Vec<Check>, id: &str, page: &str, expected: &str, measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static) {
    to.push(behaves(&format!("effects.{id}"), "Effects", &format!("plugins/{}.htm", page.replace(' ', "%20")), expected, measure));
}

/// EQUO with the curves of its banks changed.
fn equo(draw: impl FnOnce(&mut equo::Curves), settings: Settings) -> Result<Player, String> {
    let mut curves = equo::Curves::default();
    draw(&mut curves);
    Player::effect_with(morph_eq::SPEC, &curves.written(&equo::default_state()))?.with(settings)
}

/// How much louder a tone leaves `player` than it came, in dB, left and right.
fn level(player: &Player, hz: f64) -> Result<(f64, f64), String> {
    let out = player.through(2.0, sine(hz, 0.1));
    let of = |x: &[f32]| db(rms(x) * SQRT_2 / 0.1);
    Ok((of(out.left_between(1.0, 1.9)), of(out.right_between(1.0, 1.9))))
}

/// An impulse of two clicks: 0.8 after 0.1 s, 0.4 after 0.3 s. It starts with a faint one, so that no silence is cut.
fn two_echoes(lab: &Lab) -> Result<String, String> {
    let rate = f64::from(crate::lab::RATE);
    lab.sample("two-echoes", (rate * 0.5) as usize, move |t| {
        let at = |s: f64| (t - s).abs() < 0.4 / rate;
        let v = if at(0.1) { 0.8 } else if at(0.3) { 0.4 } else { 0.0 };
        (v, v)
    })
}

fn with_impulse(path: &str, settings: &[(usize, f64)]) -> Result<Player, String> {
    let mut block = impulse::with_impulse(&impulse::default_state(), path);
    // In the state from the start: a change made later fades in once its impulse is worked out.
    let mut all = vec![(impulse::DRY, 0.0), (impulse::WET, 1.0), (impulse::NORMALIZE, 0.0)];
    all.extend(settings);
    for (k, place) in all {
        let (low, high) = impulse::RANGES[k];
        let v = low + (place * f64::from(high - low)).round() as i32;
        block[4 * (1 + k)..4 * (2 + k)].copy_from_slice(&v.to_le_bytes());
    }
    Player::effect_with(convolver::SPEC, &block)
}

/// A single full click through Fruity Convolver with the impulse at `path`.
fn convolved(path: &str, settings: &[(usize, f64)]) -> Result<Audio, String> {
    Ok(with_impulse(path, settings)?.through(2.0, |t| if t == 0.0 { (1.0, 1.0) } else { (0.0, 0.0) }))
}

/// The sum of the sound within 5 ms of `t` seconds: a click's level whatever a resampler makes of its shape.
pub(super) fn peak_near(x: &[f32], t: f64) -> f32 {
    let at = |s: f64| ((s * f64::from(crate::player::RATE)) as usize).min(x.len());
    x[at(t - 0.005)..at(t + 0.005)].iter().sum()
}

pub fn checks() -> Vec<Check> {
    let mut list = Vec::new();
    let c = &mut list;

    // The dry end of the mix controls.
    add(c, "hyper-chorus-dry", "Hyper Chorus", "Hyper Chorus's Mix is all dry on the left", untouched("Lemon Super Chorus", &[("Mix", At(0.0))]));
    add(c, "vintage-chorus-dry", "Vintage Chorus", "Vintage Chorus's Mix is all dry on the left", untouched("Lemon Vintage Chorus", &[("Mix", At(0.0))]));
    add(c, "effector-dry", "Effector", "Effector's DRY/WET is all dry on the left", untouched("Lemon Performance FX", &[("Dry/wet", At(0.0))]));
    add(c, "pressure-dry", "Pressure", "Pressure's Dry/Wet is all dry at 0 %", untouched("Lemon Master Compressor", &[("Dry/wet", At(0.0)), ("Threshold", At(0.2))]));
    add(c, "pitch-shifter-dry", "Pitch Shifter", "Pitch Shifter's Mix is the input at 0 %", untouched("Lemon Pitch Shifter", &[("Mix", At(0.0)), ("Pitch", At(1.0))]));
    add(c, "gross-beat-time-mix", "Gross Beat", "Gross Beat's Time and Volume mixes leave the sound alone at 0 %", untouched("Lemon Time Bender", &[("Time mix", At(0.0)), ("Volume mix", At(0.0)), ("Volume slot", At(0.3)), ("Time slot", At(0.3))]));
    add(c, "vintage-phaser-dry", "Vintage Phaser", "Vintage Phaser's Mix is all dry on the left", untouched("Lemon Analog Phaser", &[("Mix", At(0.0))]));
    add(c, "spreader-none", "Spreader", "Spreader changes nothing at 0 % spread", untouched("Lemon Stereo Spread", &[("Spread", At(0.0))]));

    // Pressure
    add(c, "pressure-ratio", "Pressure", "Pressure in Neutral, Feedforward at 4:1: a settled input 4 dB louder above the knee comes out about 1 dB louder", |_| {
        let effect = Player::effect("Lemon Master Compressor")?;
        let mut place = (0.0, f64::MAX);
        for i in 0..=1000 {
            let shown = effect.shown("Ratio", f64::from(i) / 1000.0)?;
            let ratio: f64 = shown.split(':').next().unwrap_or_default().trim().parse().map_err(|e| format!("{shown}: {e}"))?;
            if (ratio - 4.0).abs() < place.1 {
                place = (f64::from(i) / 1000.0, (ratio - 4.0).abs());
            }
        }
        let set: Settings = &[("Threshold", To("-30.0 dB")), ("Ratio", At(place.0))];
        let out = |level_db: f64| gain("Lemon Master Compressor", set, 1000.0, 10f64.powf(level_db / 20.0)).map(|g| g.0 + level_db);
        Ok(near(out(-12.0)? - out(-16.0)?, 1.0, 0.25, "dB louder"))
    });
    add(c, "pressure-below-knee", "Pressure", "Pressure's knee begins 3 dB below the threshold: quieter sound is left alone", |_| {
        let set: Settings = &[("Threshold", To("-18.0 dB")), ("Ratio", At(1.0))];
        Ok(near(gain("Lemon Master Compressor", set, 1000.0, 10f64.powf(-26.0 / 20.0))?.0, 0.0, 0.2, "dB"))
    });
    add(c, "pressure-upward", "Pressure", "Pressure's Upward algorithm raises quiet passages, by 12 dB at most", |_| {
        let set: Settings = &[("Algorithm", To("Upward")), ("Threshold", To("-12.0 dB")), ("Ratio", At(1.0))];
        let g = gain("Lemon Master Compressor", set, 1000.0, 0.01)?.0;
        Ok(Outcome { pass: g > 6.0 && g <= 12.2, measured: format!("{g:+.1} dB at -40 dB") })
    });

    // Emphasis, Emphasizer
    add(c, "emphasis-ceiling", "Emphasis", "Emphasis holds the output under its ceiling", |_| {
        let out = run("Lemon Loudness", &[("Input gain", At(0.9))], 2.0, sine(220.0, 0.8))?;
        let top = db(peak(out.left_between(0.5, 1.9)));
        Ok(Outcome { pass: top <= 0.05 && top > -6.0, measured: format!("peak {top:+.2} dB") })
    });
    add(c, "emphasizer-output", "Emphasizer", "Emphasizer's Output Gain only turns down, to silence", |_| {
        let at = |v| gain("Lemon Quick Loudness", &[("Output gain", At(v)), ("Emphasis", At(0.0))], 440.0, 0.1).map(|g| g.0);
        let (none, half, full) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: none < -80.0 && half < full && full.abs() < 0.5, measured: format!("{none:.0}, {half:.1} and {full:.1} dB from left to right") })
    });

    // Low Lifter
    add(c, "low-lifter-harmonics", "Low Lifter", "Low Lifter adds harmonics to the lows", |_| {
        let at = |mix| {
            let out = run("Lemon Bass Harmonics", &[("Dry/wet", At(mix))], 2.0, sine(50.0, 0.5))?;
            let part = |n: f64| partial(out.left_between(0.8, 1.8), out.rate, 50.0 * n);
            Ok::<_, String>(db((2..8).map(|n| part(f64::from(n)).powi(2)).sum::<f64>().sqrt() / part(1.0)))
        };
        let (dry, wet) = (at(0.0)?, at(1.0)?);
        Ok(Outcome { pass: wet > dry + 20.0 && wet > -40.0, measured: format!("harmonics {dry:.0} dB of the tone dry, {wet:.0} dB wet") })
    });

    // Pitch Shifter
    for engine in ["Voice", "Music"] {
        add(c, &format!("pitch-shifter-{}", engine.to_lowercase()), "Pitch Shifter", &format!("Pitch Shifter's {engine} engine shifts by -12 to +12 semitones"), move |_| {
            let at = |v| {
                // A saw, as a voice has overtones.
                let out = run("Lemon Pitch Shifter", &[("Engine", To(engine)), ("Pitch", At(v))], 2.0, |t| {
                    let x = (1..12).map(|n| (t * 220.0 * f64::from(n) * TAU).sin() / f64::from(n)).sum::<f64>() * 0.25;
                    (x as f32, x as f32)
                })?;
                fundamental(out.left_between(1.0, 1.9), out.rate).ok_or("no pitch heard".to_string())
            };
            let semitones = |hz: f64| 12.0 * (hz / 220.0).log2();
            Ok(all_near(&[semitones(at(0.0)?), semitones(at(1.0)?)], &[-12.0, 12.0], 0.2, "semitones"))
        });
    }

    // Frequency Shifter
    add(c, "frequency-shifter", "Frequency Shifter", "Frequency Shifter moves every frequency by the same number of Hz, up to 200 Hz in its low range", |_| {
        let out = run("Lemon Frequency Shifter", &[("Frequency range", To("200 Hz")), ("Frequency", At(1.0))], 2.0, sine(1000.0, 0.5))?;
        let f = fundamental(out.left_between(1.0, 1.9), out.rate).ok_or("no pitch heard")?;
        Ok(Outcome { pass: ((f - 1000.0).abs() - 200.0).abs() < 3.0, measured: format!("1000 Hz to {f:.1} Hz") })
    });

    // Delay Bank
    add(c, "delay-bank-time", "Fruity Delay Bank", "Fruity Delay Bank's echoes come at its time in steps and fall by the feedback volume", |_| {
        let click = |t: f64| if t < 0.002 { (0.5, 0.5) } else { (0.0, 0.0) };
        let out = run("Lemon Delay Bank", &[("Dry", At(0.0))], 2.0, click)?;
        let on = out.onsets(0.02, 0.05);
        // Three steps are 0.375 s at 120 BPM.
        let wanted: Vec<f64> = (1..=on.len().min(4)).map(|n| n as f64 * 0.375).collect();
        let mut o = all_near(&on[..wanted.len()], &wanted, 0.01, "s");
        o.pass &= wanted.len() >= 3;
        Ok(o)
    });
    add(c, "delay-bank-inverted", "Fruity Delay Bank", "Fruity Delay Bank's output volume turned left gives inverted echoes", |_| {
        let click = |t: f64| if t < 0.002 { (0.5, 0.5) } else { (0.0, 0.0) };
        let of = |v| {
            let out = run("Lemon Delay Bank", &[("Dry", At(0.0)), ("Bank 1 output volume", At(v))], 0.5, click)?;
            Ok::<_, String>(out.left.iter().fold(0.0f32, |m, x| if x.abs() > m.abs() { *x } else { m }))
        };
        let (left, right) = (of(0.0)?, of(1.0)?);
        Ok(Outcome { pass: left < -0.05 && right > 0.05, measured: format!("{left:+.2} on the left, {right:+.2} on the right") })
    });

    // Fruity Flangus
    add(c, "flangus-inverts", "Fruity Flangus", "Fruity Flangus's Dry goes from inverted to plain sound", |_| {
        let of = |v| {
            let out = run("Lemon Unison Flanger", &[("Dry", At(v)), ("Wet", At(0.5))], 0.5, sine(500.0, 0.5))?;
            // Against the tone itself.
            Ok::<_, String>(out.left.iter().enumerate().map(|(i, x)| f64::from(*x) * (i as f64 / f64::from(out.rate) * 500.0 * TAU).sin()).sum::<f64>() / out.left.len() as f64 * 4.0)
        };
        Ok(all_near(&[of(0.0)?, of(0.5)?, of(1.0)?], &[-1.0, 0.0, 1.0], 0.03, "times the sound"))
    });

    // Spreader
    add(c, "spreader-spread", "Spreader", "Spreader makes a mono sound stereo above its low bypass and leaves the lows alone", |_| {
        let of = |hz| {
            let out = run("Lemon Stereo Spread", &[("Spread", At(1.0))], 2.0, sine(hz, 0.5))?;
            let side: Vec<f32> = out.left_between(1.0, 1.9).iter().zip(out.right_between(1.0, 1.9)).map(|(l, r)| (l - r) / 2.0).collect();
            Ok::<_, String>(db(rms(&side) / rms(out.left_between(1.0, 1.9))))
        };
        let high = [700.0, 1100.0, 1900.0, 3100.0].into_iter().map(of).collect::<Result<Vec<_>, _>>()?.into_iter().fold(f64::MIN, f64::max);
        let low = of(30.0)?;
        Ok(Outcome { pass: high > -15.0 && low < high - 12.0, measured: format!("side signal {high:.0} dB above, {low:.0} dB below the bypass") })
    });
    add(c, "spreader-merge", "Spreader", "Spreader's Separation fully left merges both sides to mono", |_| {
        let out = run("Lemon Stereo Spread", &[("Spread", At(0.0)), ("Separation", At(0.0))], 1.0, |t| (((t * 700.0 * TAU).sin() * 0.5) as f32, 0.0))?;
        let (l, r) = (rms(out.left_between(0.5, 0.9)), rms(out.right_between(0.5, 0.9)));
        Ok(Outcome { pass: l > 0.05 && db(l / r).abs() < 0.5, measured: format!("{:+.1} dB between the sides", db(l / r)) })
    });

    // Frequency Splitter
    add(c, "splitter-sum", "Frequency Splitter", "Frequency Splitter's bands add up to the sound that went in", |_| {
        let g = [60.0, 200.0, 800.0, 3190.0, 9000.0].into_iter().map(|hz| gain("Lemon Band Splitter", &[], hz, 0.3).map(|g| g.0)).collect::<Result<Vec<_>, _>>()?;
        Ok(all_near(&g, &[0.0; 5], 0.5, "dB"))
    });
    for (slope, wanted) in [("6 dB", 6.0), ("24 dB", 24.0), ("48 dB", 48.0)] {
        add(c, &format!("splitter-{}", slope.replace(' ', "-").to_lowercase()), "Frequency Splitter", &format!("Frequency Splitter's low band falls {wanted} dB per octave at that slope"), move |_| {
            let set: Settings = &[("Low slope", To(slope)), ("Mid mute", At(1.0)), ("High mute", At(1.0))];
            let of = |hz| gain("Lemon Band Splitter", set, hz, 0.9).map(|g| g.0);
            let (a, b) = if wanted < 12.0 { (1600.0, 3200.0) } else { (400.0, 800.0) };
            Ok(near(of(a)? - of(b)?, wanted, wanted * 0.12 + 1.0, "dB per octave"))
        });
    }

    // LuxeVerb
    add(c, "luxeverb-decay", "LuxeVerb", "LuxeVerb's Decay is about the seconds its tail takes to fall 60 dB", |_| {
        let set: Settings = &[("Dry", At(0.0)), ("Decay", To("3.00 s"))];
        let out = run("Lemon Grand Reverb", set, 3.5, |t| if t < 0.2 { sine(700.0, 0.5)(t) } else { (0.0, 0.0) })?;
        let of = |t: f64| db(rms(out.left_between(t, t + 0.3)));
        let time = 60.0 * 1.8 / (of(0.7) - of(2.5));
        Ok(Outcome { pass: (2.0..4.2).contains(&time), measured: format!("{time:.2} s for 60 dB at 3 s") })
    });
    add(c, "luxeverb-width", "LuxeVerb", "LuxeVerb's wet sound is mono at Width 0", |_| {
        let of = |w| {
            let out = run("Lemon Grand Reverb", &[("Dry", At(0.0)), ("Width", At(w))], 1.5, |t| if t < 0.5 { sine(700.0, 0.4)(t) } else { (0.0, 0.0) })?;
            let side: Vec<f32> = out.left.iter().zip(&out.right).map(|(l, r)| l - r).collect();
            Ok::<_, String>(db(rms(&side) / rms(&out.left)))
        };
        let (mono, wide) = (of(0.0)?, of(1.0)?);
        Ok(Outcome { pass: mono < -60.0 && wide > -12.0, measured: format!("sides differ by {mono:.0} dB, then {wide:.0} dB") })
    });

    // Pitcher
    add(c, "pitcher-corrects", "Pitcher", "Pitcher moves a note to the nearest one of its key", |_| {
        let of = |hz: f64| {
            let out = run("Lemon Vocal Tuner", &[("Correction speed", At(1.0))], 3.0, |t| {
                let x = (1..10).map(|n| (t * hz * f64::from(n) * TAU).sin() / f64::from(n)).sum::<f64>() * 0.25;
                (x as f32, x as f32)
            })?;
            fundamental(out.left_between(2.0, 2.9), out.rate).ok_or("no pitch heard".to_string())
        };
        // 212 Hz is 65 cents under A, 226 Hz 47 cents over it.
        Ok(all_near(&[of(214.0)?, of(225.0)?], &[220.0, 220.0], 1.5, "Hz"))
    });

    // Parametric EQ (the first)
    add(c, "eq-band-level", "Fruity Parametric EQ", "Fruity Parametric EQ's seven bands raise and lower their part of the sound by up to 18 dB", |_| {
        let of = |v| gain("Lemon Seven-Band EQ", &[("Band 4 level", At(v))], 632.0, 0.05).map(|g| g.0);
        Ok(all_near(&[of(0.0)?, of(0.5)?, of(1.0)?], &[-18.0, 0.0, 18.0], 0.5, "dB"))
    });

    // Fruity Send
    add(c, "send-dry", "Fruity Send", "Fruity Send lets nothing pass on its own track until Dry is turned up", |_| {
        let (none, full) = (gain("Lemon Send", &[], 440.0, 0.5)?.0, gain("Lemon Send", &[("Dry", At(1.0))], 440.0, 0.5)?.0);
        Ok(Outcome { pass: none < -90.0 && full.abs() < 0.1, measured: format!("{none:.0} dB, then {full:+.1} dB") })
    });

    // EQUO
    const EQUO: &str = "EQUO";
    add(c, "equo-flat", EQUO, "EQUO changes the sound no more than subtly while its bands are flat", |_| {
        let g = [50.0, 500.0, 5000.0].into_iter().map(|hz| Ok(level(&equo(|_| {}, &[])?, hz)?.0)).collect::<Result<Vec<_>, String>>()?;
        Ok(all_near(&g, &[0.0; 3], 0.5, "dB"))
    });
    add(c, "equo-add", EQUO, "EQUO's Add mode adds its sound to the original, which a band at the minimum lets through", |_| {
        let silent = |c: &mut equo::Curves| c.0[1][equo::LEVEL] = [-1000; equo::BANDS];
        let of = |mode| Ok::<_, String>(level(&equo(silent, &[("Mode", To(mode))])?, 632.5)?.0);
        let (normal, add) = (of("Replace")?, of("Add")?);
        Ok(Outcome { pass: normal < -30.0 && add.abs() < 0.5, measured: format!("{normal:.1} dB with every band down, {add:+.1} dB in Add mode") })
    });
    // Band 15 is at 632 Hz.
    let hump = |bank: usize, to: i16| move |c: &mut equo::Curves| (13..18).for_each(|k| c.0[bank][equo::LEVEL][k] = to);
    add(c, "equo-mix", EQUO, "EQUO's Mix goes from the whole curve through none of it to the curve inverted", move |_| {
        let at = |mix| Ok::<_, String>(level(&equo(hump(1, 500), &[("Band mix", At(mix))])?, 632.5)?.0);
        // The curve is turned over as drawn. It reaches further down than up, so the two differ in dB.
        let (inverted, none, whole) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: whole > 4.0 && none.abs() < 0.2 && inverted < -4.0, measured: format!("{inverted:+.1}, {none:+.1} and {whole:+.1} dB from left to right") })
    });
    add(c, "equo-morph", EQUO, "EQUO's Morph blends from bank 1 to bank 8", move |_| {
        let at = |morph| Ok::<_, String>(level(&equo(hump(8, 1000), &[("Morph", At(morph))])?, 632.5)?.0);
        let (first, last) = (at(0.0)?, at(1.0)?);
        Ok(Outcome { pass: first.abs() < 0.2 && last > 8.0, measured: format!("{first:+.1} dB in bank 1, {last:+.1} dB in bank 8") })
    });
    add(c, "equo-shift", EQUO, "EQUO's Shift moves the curve to higher frequencies to the right and lower ones to the left", move |_| {
        // A fifth of the way is six bands, two octaves.
        let at = |shift, hz| Ok::<_, String>(level(&equo(hump(1, 1000), &[("Band shift", At(shift))])?, hz)?.0);
        let (up, down) = (at(0.6, 2517.0)? - at(0.6, 632.5)?, at(0.4, 158.9)? - at(0.4, 632.5)?);
        Ok(Outcome { pass: up > 8.0 && down > 8.0, measured: format!("the hump is {up:.1} dB over its old place moved up, {down:.1} dB moved down") })
    });
    add(c, "equo-pan", EQUO, "EQUO pans each band by itself", |_| {
        let p = equo(|c| (20..26).for_each(|k| c.0[1][equo::PAN][k] = 1000), &[])?;
        let (panned, other) = (level(&p, equo::band_hz(22.5).into())?, level(&p, 100.0)?);
        Ok(Outcome { pass: panned.1 - panned.0 > 10.0 && (other.1 - other.0).abs() < 0.3, measured: format!("right over left {:.1} dB in the panned bands, {:.1} dB in another", panned.1 - panned.0, other.1 - other.0) })
    });
    add(c, "equo-master", EQUO, "EQUO's master bank acts on the output whatever the morph", move |_| {
        let at = |morph| Ok::<_, String>(level(&equo(hump(0, 1000), &[("Morph", At(morph))])?, 632.5)?.0);
        let (a, b) = (at(0.0)?, at(0.77)?);
        Ok(Outcome { pass: a > 8.0 && (a - b).abs() < 0.1, measured: format!("{a:+.1} and {b:+.1} dB") })
    });

    // Fruity Convolver
    const CONVOLVER: &str = "Fruity Convolver";
    add(c, "convolver-click", CONVOLVER, "Fruity Convolver answers a single full click with the impulse itself", |lab| {
        let x = convolved(&two_echoes(lab)?, &[])?;
        let at = |t: f64| f64::from(peak_near(&x.left, t));
        Ok(all_near(&[at(0.1), at(0.3)], &[0.8, 0.4], 0.02, "of the click"))
    });
    add(c, "convolver-delay", CONVOLVER, "Fruity Convolver's Delay puts off the first reflection", |lab| {
        let echoes = two_echoes(lab)?;
        let first = |delay| Ok::<_, String>(convolved(&echoes, &[(impulse::DELAY, delay)])?.onsets(0.05, 0.05).first().copied().unwrap_or(f64::NAN));
        let (none, some) = (first(0.0)?, first(0.3)?);
        Ok(Outcome { pass: some > none + 0.02, measured: format!("first echo after {none:.3} s, then {some:.3} s") })
    });
    add(c, "convolver-stretch", CONVOLVER, "Fruity Convolver's Stretch makes the impulse longer or shorter", |lab| {
        let echoes = two_echoes(lab)?;
        let apart = |stretch| {
            let on = convolved(&echoes, &[(impulse::STRETCH, stretch)])?.onsets(0.05, 0.02);
            if on.len() < 2 { Err(format!("echoes at {on:?}")) } else { Ok(on[1] - on[0]) }
        };
        let (short, plain, long) = (apart(0.25)?, apart(0.5)?, apart(0.75)?);
        Ok(Outcome { pass: short < plain * 0.8 && long > plain * 1.2 && (plain - 0.2).abs() < 0.005, measured: format!("echoes {short:.3}, {plain:.3} and {long:.3} s apart from left to right") })
    });
    add(c, "convolver-self", CONVOLVER, "Fruity Convolver's Self-conv convolves the impulse with itself first", |lab| {
        // 0.8 at 0.1 s and 0.4 at 0.3 s give 0.64 at 0.2 s, 0.64 at 0.4 s and 0.16 at 0.6 s.
        let x = convolved(&two_echoes(lab)?, &[(impulse::SELF_CONVOLVE, 1.0)])?;
        let at = |t: f64| f64::from(peak_near(&x.left, t));
        let (a, b, c) = (at(0.2), at(0.4), at(0.6));
        Ok(all_near(&[b / a, c / a], &[1.0, 0.25], 0.03, "of the first echo"))
    });
    add(c, "convolver-mono", CONVOLVER, "Fruity Convolver's input separation fully right makes the input mono", |lab| {
        let p = with_impulse(&two_echoes(lab)?, &[(impulse::IN_SEPARATION, 1.0)])?;
        let x = p.through(1.0, |t| if t == 0.0 { (1.0, 0.0) } else { (0.0, 0.0) });
        let (l, r) = (peak(&x.left), peak(&x.right));
        Ok(Outcome { pass: l > 0.05 && (l - r).abs() < 0.01, measured: format!("{l:.2} left, {r:.2} right of a click on the left") })
    });
    add(c, "convolver-eq", CONVOLVER, "Fruity Convolver's equalizer goes from +12 dB at the top through no change to silence", |_| {
        let at = |v: i16| {
            let block = impulse::with_curve(&impulse::with_impulse(&impulse::default_state(), impulse::EQUALIZER), &[v; impulse::POINTS]);
            level(&Player::effect_with(convolver::SPEC, &block)?.with(&[("Dry", At(0.0)), ("Wet", At(1.0)), ("Normalize", At(0.0))])?, 1000.0).map(|g| g.0)
        };
        let (none, middle, top) = (at(0)?, at(500)?, at(1000)?);
        Ok(Outcome { pass: none < -60.0 && middle.abs() < 0.3 && (top - 12.0).abs() < 0.3, measured: format!("{none:.0}, {middle:+.1} and {top:+.1} dB from bottom to top") })
    });

    // Hardcore
    add(c, "hardcore-overdrive", "Hardcore", "Hardcore's pedals change the sound, and with none it passes through", |_| {
        let plain = changed("Lemon Guitar Rack", &[])?;
        let of = |pedal| run("Lemon Guitar Rack", &[("Pedal 1", At(pedal))], 1.0, sine(220.0, 0.4)).map(|a| brightness(a.left_between(0.4, 0.9), a.rate));
        let loudest = (1..=11).map(|p| of(f64::from(p) / 11.0)).collect::<Result<Vec<_>, _>>()?.into_iter().fold(0.0, f64::max);
        Ok(Outcome { pass: plain < -40.0 && loudest > 330.0, measured: format!("{plain:.0} dB of difference with no pedal; a 220 Hz tone as bright as {loudest:.0} Hz with one") })
    });
    list
}
