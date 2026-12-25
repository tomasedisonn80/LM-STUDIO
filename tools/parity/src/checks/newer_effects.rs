// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of the effects whose saved settings have no public layout, measured on the effect by itself
//! ([`crate::player`]).

use std::f64::consts::{SQRT_2, TAU};

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, brightness, db, fundamental, partial, peak, rms};
use crate::lab::Lab;
use crate::player::Value::{At, To};
use crate::player::{Player, Value};

type Settings<'a> = &'a [(&'a str, Value)];

/// A sine on both sides.
fn sine(hz: f64, level: f64) -> impl Fn(f64) -> (f32, f32) {
    move |t| {
        let v = ((t * hz * TAU).sin() * level) as f32;
        (v, v)
    }
}

fn run(name: &str, settings: Settings, seconds: f64, f: impl Fn(f64) -> (f32, f32)) -> Result<Audio, String> {
    Ok(Player::effect(name)?.with(settings)?.through(seconds, f))
}

/// How far the effect's sound is from what went in, in dB of it: far below 0 when nothing changed.
fn changed(name: &str, settings: Settings) -> Result<f64, String> {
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
fn untouched(name: &'static str, settings: Settings<'static>) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let d = changed(name, settings)?;
        Ok(Outcome { pass: d < -40.0, measured: format!("the difference is {d:.0} dB of the sound") })
    }
}

/// The level of a steady tone behind the effect, in dB against its level before it, left and right.
fn gain(name: &str, settings: Settings, hz: f64, level: f64) -> Result<(f64, f64), String> {
    let out = run(name, settings, 2.0, sine(hz, level))?;
    let of = |x: &[f32]| db(rms(x) * SQRT_2 / level);
    Ok((of(out.left_between(1.0, 1.9)), of(out.right_between(1.0, 1.9))))
}

fn add(to: &mut Vec<Check>, id: &str, page: &str, expected: &str, measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static) {
    to.push(behaves(&format!("effects.{id}"), "Effects", &format!("plugins/{}.htm", page.replace(' ', "%20")), expected, measure));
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

    // Hardcore
    add(c, "hardcore-overdrive", "Hardcore", "Hardcore's pedals change the sound, and with none it passes through", |_| {
        let plain = changed("Lemon Guitar Rack", &[])?;
        let of = |pedal| run("Lemon Guitar Rack", &[("Pedal 1", At(pedal))], 1.0, sine(220.0, 0.4)).map(|a| brightness(a.left_between(0.4, 0.9), a.rate));
        let loudest = (1..=11).map(|p| of(f64::from(p) / 11.0)).collect::<Result<Vec<_>, _>>()?.into_iter().fold(0.0, f64::max);
        Ok(Outcome { pass: plain < -40.0 && loudest > 330.0, measured: format!("{plain:.0} dB of difference with no pedal; a 220 Hz tone as bright as {loudest:.0} Hz with one") })
    });
    list
}
