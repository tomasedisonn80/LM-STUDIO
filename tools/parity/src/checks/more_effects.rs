// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of the mixer's older effects, and of the newer ones that [`super::newer_effects`] leaves out,
//! measured on the effect by itself.

use std::f64::consts::TAU;

use os_engine::effects::multiband_delay as bands;

use super::newer_effects::{Settings, add, gain, peak_near, run, sine, untouched};
use super::{Check, Outcome, all_near, near};
use crate::compare::{Audio, brightness, db, partial, peak, rms};
use crate::player::Value::{At, Near, To};
use crate::player::{Player, RATE};

const SILENT: f64 = -60.0;

/// A single full frame at the start, left and right.
fn click(l: f32, r: f32) -> impl Fn(f64) -> (f32, f32) {
    move |t| if t == 0.0 { (l, r) } else { (0.0, 0.0) }
}

/// Noise with no pattern, the same on both sides, until `end` seconds.
fn noise(end: f64) -> impl Fn(f64) -> (f32, f32) {
    move |t| {
        let i = (t * f64::from(RATE)).round() as u32;
        let mut x = i.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
        x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
        x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
        let v = if t < end { ((x ^ (x >> 16)) as i32 as f32 / 2f32.powi(31)) * 0.3 } else { 0.0 };
        (v, v)
    }
}

/// Seconds until the first sound over `level`.
fn first(x: &[f32], level: f32) -> f64 {
    x.iter().position(|v| v.abs() > level).map_or(f64::NAN, |i| i as f64 / f64::from(RATE))
}

fn loud(a: &Audio, from: f64, to: f64) -> f64 {
    db(rms(a.left_between(from, to)))
}

/// Seconds a reverb takes to fall 60 dB, from the slope between two spans after its input ends.
fn decay(a: &Audio, from: f64, to: f64) -> f64 {
    60.0 * (to - from) / (loud(a, from, from + 0.2) - loud(a, to, to + 0.2))
}

fn bright(a: &Audio, from: f64, to: f64) -> f64 {
    brightness(a.left_between(from, to), a.rate)
}

pub fn checks() -> Vec<Check> {
    let mut list = Vec::new();
    let c = &mut list;
    parametric(c);
    limiter(c);
    reverb(c);
    delay(c);
    levels(c);
    moving(c);
    shaping(c);
    newer(c);
    list
}

fn parametric(c: &mut Vec<Check>) {
    const EQ: &str = "Fruity Parametric EQ 2";
    const NAME: &str = "Lemon Parametric EQ";
    add(c, "eq2-flat", EQ, "Fruity Parametric EQ 2 leaves the sound alone with every fader in the middle", untouched(NAME, &[]));
    add(c, "eq2-peaking", EQ, "Fruity Parametric EQ 2's Peaking band affects only frequencies around its own", |_| {
        let at = |hz| gain(NAME, &[("Band 4 level", At(1.0))], hz, 0.05).map(|g| g.0);
        Ok(all_near(&[at(40.0)?, at(632.0)?, at(12000.0)?], &[0.0, 18.0, 0.0], 0.6, "dB"))
    });
    add(c, "eq2-shelves", EQ, "Fruity Parametric EQ 2's shelves work like a bass and a treble control", |_| {
        let at = |band, hz| gain(NAME, &[(band, At(0.0))], hz, 0.1).map(|g| g.0);
        Ok(all_near(&[at("Band 1 level", 21.0)?, at("Band 1 level", 4000.0)?, at("Band 7 level", 19000.0)?, at("Band 7 level", 100.0)?], &[-18.0, 0.0, -18.0, 0.0], 2.0, "dB"))
    });
    add(c, "eq2-main-level", EQ, "Fruity Parametric EQ 2's main level moves every frequency alike", |_| {
        let at = |hz| gain(NAME, &[("Main level", At(1.0))], hz, 0.05).map(|g| g.0);
        Ok(all_near(&[at(50.0)?, at(1000.0)?, at(10000.0)?], &[18.0; 3], 0.1, "dB"))
    });
}

fn limiter(c: &mut Vec<Check>) {
    const PAGE: &str = "Fruity Limiter";
    const NAME: &str = "Lemon Limiter";
    add(c, "limiter-ceiling", PAGE, "Fruity Limiter limits the sound to its ceiling", |_| {
        let a = run(NAME, &[("Limiter ceiling", Near(-9.0))], 2.0, sine(441.0, 0.9))?;
        Ok(near(db(peak(a.left_between(1.0, 1.9))), -9.0, 0.3, "dB peak of a tone at -0.9 dB"))
    });
    add(c, "limiter-ceiling-range", PAGE, "Fruity Limiter's ceiling goes up to +12 dB", |_| {
        let top = Player::effect(NAME)?.shown("Limiter ceiling", 1.0)?;
        Ok(Outcome { pass: top.starts_with("12.0dB"), measured: top })
    });
    add(c, "limiter-gain", PAGE, "Fruity Limiter's gain comes before the limiter, which holds what it raises", |_| {
        let quiet = gain(NAME, &[("Gain", Near(6.0))], 441.0, 0.1)?.0;
        let a = run(NAME, &[("Gain", Near(12.0))], 2.0, sine(441.0, 0.9))?;
        let top = db(peak(a.left_between(1.0, 1.9)));
        Ok(Outcome { pass: (quiet - 6.0).abs() < 0.2 && top.abs() < 0.3, measured: format!("{quiet:+.1} dB of a quiet tone, {top:+.1} dB peak of a loud one") })
    });
    const COMP: Settings = &[("Comp threshold", Near(-30.0)), ("Comp ratio", Near(4.0)), ("Comp RMS window", Near(40.0))];
    add(c, "limiter-ratio", PAGE, "Fruity Limiter's compressor at 4:1 lets an input 8 dB louder out 2 dB louder", |_| {
        let at = |level| gain(NAME, COMP, 441.0, level).map(|g| g.0 + db(level));
        let (low, high) = (at(0.1)?, at(0.1 * 10f64.powf(0.4))?);
        Ok(near(high - low, 2.0, 0.15, "dB"))
    });
    add(c, "limiter-threshold", PAGE, "Fruity Limiter's compressor is off with its threshold at the top", |_| {
        Ok(near(gain(NAME, &[("Comp ratio", Near(20.0))], 441.0, 0.7)?.0, 0.0, 0.05, "dB"))
    });
    add(c, "limiter-lookahead", PAGE, "Fruity Limiter's attack time delays the sound by its look-ahead, and there is none at 0 ms", |_| {
        let late = |ms| Ok::<_, String>(first(&run(NAME, &[("Limiter attack time", Near(ms))], 0.5, click(0.5, 0.5))?.left, 0.1) * 1000.0);
        Ok(all_near(&[late(0.0)?, late(40.0)?], &[0.0, 40.0], 0.5, "ms"))
    });
    add(c, "limiter-gate", PAGE, "Fruity Limiter's noise gate turns down what is under its threshold by the noise gain", |_| {
        let set: Settings = &[("Noise threshold", Near(-20.0)), ("Noise gain", At(0.0))];
        let (under, over) = (gain(NAME, set, 441.0, 0.01)?.0, gain(NAME, set, 441.0, 0.5)?.0);
        Ok(Outcome { pass: under < -30.0 && over.abs() < 0.3, measured: format!("{under:.0} dB under it, {over:+.1} dB over it") })
    });
    add(c, "limiter-saturation", PAGE, "Fruity Limiter's saturation bends what is over its threshold", |_| {
        let harmonics = |set: Settings| {
            let a = run(NAME, set, 2.0, sine(441.0, 0.8))?;
            let x = a.left_between(1.0, 1.9);
            Ok::<_, String>(db(partial(x, a.rate, 1323.0) / partial(x, a.rate, 441.0)))
        };
        let (off, on) = (harmonics(&[])?, harmonics(&[("Soft saturation threshold", Near(-16.0))])?);
        Ok(Outcome { pass: off < -60.0 && on > -30.0, measured: format!("third harmonic {off:.0} dB, then {on:.0} dB") })
    });
}

fn reverb(c: &mut Vec<Check>) {
    const PAGE: &str = "Fruity Reeverb 2";
    const NAME: &str = "Lemon Reverb";
    /// The reverberation alone, with nothing taken from its highs.
    const WET: Settings = &[("Dry level", At(0.0)), ("Early reflection level", At(0.0)), ("High cut", At(1.0)), ("Low cut", At(0.0))];
    fn wet(more: Settings, seconds: f64, f: impl Fn(f64) -> (f32, f32)) -> Result<Audio, String> {
        let set: Vec<_> = WET.iter().chain(&[("High damping", At(1.0))]).chain(more).copied().collect();
        run(NAME, &set, seconds, f)
    }
    add(c, "reeverb2-dry", PAGE, "Fruity Reeverb 2 leaves the sound alone with only the dry level up", untouched(NAME, &[("Wet level", At(0.0)), ("Early reflection level", At(0.0))]));
    add(c, "reeverb2-decay", PAGE, "Fruity Reeverb 2's decay is the time to -60 dB", |_| {
        let of = |s, to| wet(&[("Decay time", Near(s))], to + 1.0, noise(0.5)).map(|a| decay(&a, 0.7, to));
        let (one, three) = (of(1.0, 1.3)?, of(3.0, 2.5)?);
        Ok(Outcome { pass: (one - 1.0).abs() < 0.2 && (three - 3.0).abs() < 0.6, measured: format!("{one:.2} s at 1 s, {three:.2} s at 3 s") })
    });
    add(c, "reeverb2-predelay", PAGE, "Fruity Reeverb 2's delay is the time before the first reflection", |_| {
        let of = |ms| Ok::<_, String>(first(&run(NAME, &[("Dry level", At(0.0)), ("Early reflection level", At(0.0)), ("Predelay", Near(ms))], 1.0, click(1.0, 1.0))?.left, 1e-4) * 1000.0);
        Ok(near(of(300.0)? - of(0.0)?, 300.0, 2.0, "ms more"))
    });
    add(c, "reeverb2-cuts", PAGE, "Fruity Reeverb 2's cuts take lows and highs from the reverberation", |_| {
        let at = |set: Settings, hz| Ok::<_, String>(loud(&wet(set, 2.0, sine(hz, 0.3))?, 1.0, 1.9));
        let low = at(&[("Low cut", Near(1500.0))], 100.0)? - at(&[], 100.0)?;
        let high = at(&[("High cut", Near(0.5))], 8000.0)? - at(&[], 8000.0)?;
        Ok(Outcome { pass: low < -12.0 && high < -12.0, measured: format!("{low:.0} dB at 100 Hz, {high:.0} dB at 8 kHz") })
    });
    add(c, "reeverb2-bass", PAGE, "Fruity Reeverb 2's bass multiplier changes how long the lows under the crossover last", |_| {
        let tail = |m| {
            let a = wet(&[("Bass multiplier", Near(m)), ("Decay time", Near(1.5))], 3.0, |t| if t < 1.0 { sine(100.0, 0.3)(t) } else { (0.0, 0.0) })?;
            Ok::<_, String>(decay(&a, 1.1, 1.8))
        };
        let (short, plain, long) = (tail(30.0)?, tail(100.0)?, tail(250.0)?);
        Ok(Outcome { pass: short < plain * 0.7 && long > plain * 1.4, measured: format!("{short:.1}, {plain:.1} and {long:.1} s at 30, 100 and 250 %") })
    });
    add(c, "reeverb2-damp", PAGE, "Fruity Reeverb 2's damping makes the highs die away sooner", |_| {
        let of = |v| {
            let a = wet(&[("High damping", v), ("Decay time", Near(2.0))], 2.0, noise(0.3))?;
            Ok::<_, String>(bright(&a, 1.2, 1.6) / bright(&a, 0.31, 0.4))
        };
        let (off, on) = (of(At(1.0))?, of(Near(1.0))?);
        Ok(Outcome { pass: on < off * 0.6, measured: format!("the tail is {off:.2} times as bright as the start, {on:.2} times with damping") })
    });
    add(c, "reeverb2-side", PAGE, "Fruity Reeverb 2 in Side mode has nothing to work on in a mono sound", |_| {
        let of = |l: f64, r: f64| {
            let a = wet(&[("Mid / side input", To("On"))], 1.0, move |t| (sine(441.0, l)(t).0, sine(441.0, r)(t).0))?;
            Ok::<_, String>(loud(&a, 0.5, 0.9))
        };
        let (mono, sides) = (of(0.3, 0.3)?, of(0.3, -0.3)?);
        Ok(Outcome { pass: mono < SILENT && sides > -40.0, measured: format!("{mono:.0} dB of a mono sound, {sides:.0} dB of one with opposite sides") })
    });
    add(c, "reeverb2-separation", PAGE, "Fruity Reeverb 2's separation merges the wet sound to mono and leaves the dry one", |_| {
        let a = wet(&[("Stereo separation", At(1.0))], 1.0, noise(1.0))?;
        let off: Vec<f32> = a.left.iter().zip(&a.right).map(|(l, r)| l - r).collect();
        let d = db(rms(&off) / rms(&a.left));
        let dry = run(NAME, &[("Stereo separation", At(1.0)), ("Wet level", At(0.0)), ("Early reflection level", At(0.0))], 1.0, |t| (sine(441.0, 0.3)(t).0, 0.0))?;
        let right = db(rms(&dry.right));
        Ok(Outcome { pass: d < -60.0 && right < SILENT, measured: format!("the sides differ by {d:.0} dB; {right:.0} dB of a dry left sound on the right") })
    });
}

fn delay(c: &mut Vec<Check>) {
    const PAGE: &str = "Fruity Delay 3";
    const NAME: &str = "Lemon Delay";
    const WET: Settings = &[("Output dry", At(0.0))];
    fn echoes(more: Settings, l: f32, r: f32) -> Result<Audio, String> {
        run(NAME, &[WET, more].concat(), 3.0, click(l, r))
    }
    add(c, "delay3-time", PAGE, "Fruity Delay 3's time counts in steps with Tempo Sync on: echoes of 4 steps are a beat apart", |_| {
        let a = echoes(&[("Time", To("4:0"))], 0.8, 0.8)?;
        let on = a.onsets(0.05, 0.1);
        Ok(all_near(&on[..on.len().min(3)], &[0.5, 1.0, 1.5], 0.005, "s"))
    });
    add(c, "delay3-range", PAGE, "Fruity Delay 3's time goes from 1 to 1000 ms with Tempo Sync off and to 16 steps with it on", |_| {
        let late = |sync, place| Ok::<_, String>(first(&echoes(&[("Tempo sync", To(sync)), ("Time", At(place))], 0.8, 0.8)?.left, 0.1) * 1000.0);
        // A step is 125 ms.
        Ok(all_near(&[late("Off", 0.0)?, late("Off", 1.0)?, late("On", 0.0)?, late("On", 1.0)?], &[1.0, 1000.0, 125.0 / 48.0, 2000.0], 3.0, "ms"))
    });
    add(c, "delay3-feedback", PAGE, "Fruity Delay 3's feedback is the level of each echo beside the one before", |_| {
        let a = run(NAME, &[("Output dry", At(0.0)), ("Feedback level", Near(50.0)), ("Filter mode", To("OFF"))], 3.0, |t| if t < 0.1 { sine(1000.0, 0.1)(t) } else { (0.0, 0.0) })?;
        let at = |t: f64| rms(a.left_between(t + 0.02, t + 0.08));
        Ok(all_near(&[at(1.0) / at(0.5), at(1.5) / at(1.0)], &[0.5, 0.5], 0.05, "of the echo before"))
    });
    add(c, "delay3-ping-pong", PAGE, "Fruity Delay 3's Ping pong swaps the sides on each echo", |_| {
        let a = echoes(&[("Delay type", To("Ping Pong"))], 0.8, 0.0)?;
        let side = |t: f64| if peak_near(&a.left, t).abs() > peak_near(&a.right, t).abs() * 5.0 { "left" } else if peak_near(&a.right, t).abs() > peak_near(&a.left, t).abs() * 5.0 { "right" } else { "both" };
        let on = [side(0.5), side(1.0), side(1.5)];
        Ok(Outcome { pass: on[0] != "both" && on[1] != "both" && on[0] != on[1] && on[0] == on[2], measured: format!("echoes on the {}, {} and {}", on[0], on[1], on[2]) })
    });
    add(c, "delay3-models", PAGE, "Fruity Delay 3's echoes are the sum of the sides in Mono and keep them apart in Stereo", |_| {
        let of = |kind| Ok::<_, String>({
            let a = echoes(&[("Delay type", To(kind))], 0.8, 0.0)?;
            f64::from(peak_near(&a.right, 0.5) / peak_near(&a.left, 0.5))
        });
        Ok(all_near(&[of("Fake Stereo")?, of("True Stereo")?], &[1.0, 0.0], 0.02, "of the left echo on the right"))
    });
    add(c, "delay3-off", PAGE, "Fruity Delay 3 in the Off model applies its filter at once, with no delay", |_| {
        let set: Settings = &[("Delay type", To("OFF")), ("Output dry", At(0.0)), ("Filter mode", To("HP")), ("Feedback cutoff", Near(3000.0))];
        let at = |hz| gain(NAME, set, hz, 0.1).map(|g| g.0);
        let start = first(&run(NAME, set, 0.5, sine(10000.0, 0.5))?.left, 0.05);
        let (low, high) = (at(200.0)?, at(12000.0)?);
        Ok(Outcome { pass: start < 0.002 && low < high - 20.0 && high > -12.0, measured: format!("heard after {:.1} ms, {low:.0} dB at 200 Hz, {high:.0} dB at 12 kHz", start * 1000.0) })
    });
    add(c, "delay3-spread", PAGE, "Fruity Delay 3's spread merges the echoes to mono", |_| {
        let a = echoes(&[("Stereo spread", At(0.0))], 0.8, 0.0)?;
        Ok(near(f64::from(peak_near(&a.right, 0.5) / peak_near(&a.left, 0.5)), 1.0, 0.02, "of the left echo on the right"))
    });
    add(c, "delay3-tone", PAGE, "Fruity Delay 3's tone is a low pass to the left, off in the middle and a high pass to the right", |_| {
        let at = |v, hz| {
            let of = |v| Ok::<_, String>(loud(&run(NAME, &[WET, &[("Output tone", At(v)), ("Feedback level", At(0.0))]].concat(), 2.0, sine(hz, 0.2))?, 1.0, 1.9));
            Ok::<_, String>(of(v)? - of(0.5)?)
        };
        let (left, right) = ([at(0.1, 100.0)?, at(0.1, 10000.0)?], [at(0.9, 100.0)?, at(0.9, 10000.0)?]);
        Ok(Outcome { pass: left[1] < left[0] - 10.0 && right[0] < right[1] - 10.0, measured: format!("{:+.0} and {:+.0} dB at 100 Hz and 10 kHz to the left, {:+.0} and {:+.0} dB to the right", left[0], left[1], right[0], right[1]) })
    });
    add(c, "delay3-input", PAGE, "Fruity Delay 3's input Wet at 0 % sends nothing into the delay", |_| {
        let a = echoes(&[("Input wet", At(0.0))], 0.8, 0.8)?;
        Ok(Outcome { pass: peak(&a.left) < 1e-4, measured: format!("{:.0} dB", db(peak(&a.left))) })
    });
}

fn levels(c: &mut Vec<Check>) {
    add(c, "balance-centre", "Fruity Balance", "Fruity Balance leaves the sound alone in the middle", untouched("Lemon Balance", &[]));
    add(c, "balance-pans", "Fruity Balance", "Fruity Balance pans by mixing the sides: a sound on the left is heard on the right when turned there", |_| {
        let a = run("Lemon Balance", &[("Balance", At(1.0))], 1.0, |t| (sine(441.0, 0.3)(t).0, 0.0))?;
        let (l, r) = (db(rms(a.left_between(0.5, 0.9))), db(rms(a.right_between(0.5, 0.9))));
        Ok(Outcome { pass: l < SILENT && r > -20.0, measured: format!("{l:.0} dB left, {r:.0} dB right") })
    });
    add(c, "balance-volume", "Fruity Balance", "Fruity Balance's volume goes down to silence", |_| {
        let g = gain("Lemon Balance", &[("Volume", At(0.0))], 441.0, 0.3)?.0;
        Ok(Outcome { pass: g < SILENT, measured: format!("{g:.0} dB") })
    });

    const SHAPER: &str = "Fruity Stereo Shaper";
    const NAME: &str = "Lemon Stereo Shaper";
    /// How much of a sound on the left and of another on the right each side gets, with sign.
    fn matrix(set: Settings) -> Result<[f64; 4], String> {
        let a = run(NAME, set, 1.0, |t| ((t * 400.0 * TAU).sin() as f32 * 0.25, (t * 1000.0 * TAU).sin() as f32 * 0.25))?;
        let from = RATE as usize / 2;
        let share = |x: &[f32], hz: f64| {
            let n = RATE as usize / 4;
            (0..n).map(|i| f64::from(x[from + i]) * ((from + i) as f64 / f64::from(RATE) * hz * TAU).sin()).sum::<f64>() * 2.0 / n as f64 / 0.25
        };
        Ok([share(&a.left, 400.0), share(&a.left, 1000.0), share(&a.right, 400.0), share(&a.right, 1000.0)])
    }
    let sliders = |rl, l, r, lr| [("Right into left", Near(rl)), ("Left", Near(l)), ("Right", Near(r)), ("Left into right", Near(lr))];
    for (id, what, set, wanted) in [
        ("swap", "LR to RL swaps the sides", sliders(100.0, 0.0, 0.0, 100.0), [0.0, 1.0, 1.0, 0.0]),
        ("invert", "Invert Left turns the left side's phase over", sliders(0.0, -100.0, 100.0, 0.0), [-1.0, 0.0, 0.0, 1.0]),
        ("mid", "Mid is (L+R)/2 on both sides", sliders(50.0, 50.0, 50.0, 50.0), [0.5; 4]),
        ("side", "Side is (L-R)/2 on both sides", sliders(-50.0, 50.0, -50.0, 50.0), [0.5, -0.5, 0.5, -0.5]),
    ] {
        add(c, &format!("shaper-{id}"), SHAPER, &format!("Fruity Stereo Shaper's sliders: {what}"), move |_| {
            // A slider's place is not its gain: what counts is how the parts compare.
            let got = matrix(&set)?;
            let top = got.iter().fold(0.0f64, |m, v| m.max(v.abs()));
            let most = wanted.iter().fold(0.0f64, |m, v: &f64| m.max(v.abs()));
            Ok(all_near(&got.map(|v| v / top), &wanted.map(|v| v / most), 0.02, "of left and right in the left, then in the right"))
        });
    }
    add(c, "shaper-delay", SHAPER, "Fruity Stereo Shaper's delay holds back the right side by up to 500 ms to the right, the left side to the left", |_| {
        let late = |v| {
            let a = run(NAME, &[("Delay", At(v))], 1.0, click(0.5, 0.5))?;
            Ok::<_, String>((first(&a.right, 0.1) - first(&a.left, 0.1)) * 1000.0)
        };
        Ok(all_near(&[late(1.0)?, late(0.0)?], &[500.0, -500.0], 1.0, "ms"))
    });
    add(c, "shaper-phase", SHAPER, "Fruity Stereo Shaper's phase is an all-pass filter: the level of every frequency stays", |_| {
        let at = |hz| gain(NAME, &[("Phase", At(0.75))], hz, 0.3);
        let g = [at(60.0)?, at(320.0)?, at(5000.0)?];
        Ok(all_near(&g.map(|g| g.1), &[0.0; 3], 0.1, "dB"))
    });

    const TP: &str = "Transient Processor";
    const PROCESSOR: &str = "Lemon Transient Processor";
    /// Bursts of a decaying tone, half a second apart: the level of their starts and of their tails.
    fn bursts(set: Settings) -> Result<(f64, f64), String> {
        let a = run(PROCESSOR, set, 3.0, |t| {
            let at = t % 0.5;
            let v = ((t * 2000.0 * TAU).sin() * 0.3 * (-at * 12.0).exp()) as f32;
            (v, v)
        })?;
        Ok((db(peak(a.left_between(2.0, 2.02))), loud(&a, 2.15, 2.35)))
    }
    add(c, "transient-attack", TP, "Transient Processor's attack boosts or softens the start of sounds", |_| {
        let (plain, up, down) = (bursts(&[])?.0, bursts(&[("Attack", At(1.0))])?.0, bursts(&[("Attack", At(0.0))])?.0);
        Ok(Outcome { pass: up > plain + 1.5 && down < plain - 1.5, measured: format!("{:+.1} dB up, {:+.1} dB down", up - plain, down - plain) })
    });
    add(c, "transient-release", TP, "Transient Processor's release boosts or cuts the decay of sounds", |_| {
        let (plain, up, down) = (bursts(&[])?.1, bursts(&[("Release", At(1.0))])?.1, bursts(&[("Release", At(0.0))])?.1);
        Ok(Outcome { pass: up > plain + 1.5 && down < plain - 1.5, measured: format!("{:+.1} dB up, {:+.1} dB down", up - plain, down - plain) })
    });
    add(c, "transient-steady", TP, "Transient Processor does nothing to a steady sound, which has no transients", |_| {
        Ok(near(gain(PROCESSOR, &[("Attack", At(1.0))], 2000.0, 0.2)?.0, 0.0, 0.5, "dB"))
    });
    add(c, "transient-split", TP, "Transient Processor's split goes from 5 to 1000 Hz, and its balance from the lows alone to the highs alone", |_| {
        let p = Player::effect(PROCESSOR)?;
        let range = (p.shown("Split frequency", 0.0)?, p.shown("Split frequency", 1.0)?);
        let at = |v, hz| gain(PROCESSOR, &[("Split balance", At(v)), ("Split frequency", Near(260.0))], hz, 0.2).map(|g| g.0);
        let (low, high) = (at(0.0, 30.0)? - at(0.0, 8000.0)?, at(1.0, 8000.0)? - at(1.0, 30.0)?);
        Ok(Outcome { pass: range == ("5.0Hz".into(), "1000.0Hz".into()) && low > 15.0 && high > 15.0, measured: format!("{} to {}; the lows {low:.0} dB over the highs, then {high:.0} dB under", range.0, range.1) })
    });
}

fn moving(c: &mut Vec<Check>) {
    const CHORUS: &str = "Fruity Chorus";
    add(c, "chorus-delay", CHORUS, "Fruity Chorus's delay is the least time the voices are late, with no change at a depth of 0", |_| {
        let set: Settings = &[("Wet only", At(1.0)), ("Depth", At(0.0)), ("Delay", Near(20.0)), ("Cross cutoff", At(0.0))];
        let a = run("Lemon Chorus", set, 0.5, click(1.0, 1.0))?;
        let last = a.left.iter().rposition(|v| v.abs() > 0.05).map_or(f64::NAN, |i| i as f64 * 1000.0 / f64::from(RATE));
        Ok(all_near(&[first(&a.left, 0.05) * 1000.0, last], &[20.0, 20.0], 0.2, "ms, the first and the last voice"))
    });
    add(c, "chorus-stereo", CHORUS, "Fruity Chorus moves both sides alike with Stereo at 0 and apart at 180 degrees", |_| {
        let of = |v| {
            let a = run("Lemon Chorus", &[("Stereo", v), ("Depth", At(1.0))], 2.0, sine(2000.0, 0.2))?;
            let off: Vec<f32> = a.left.iter().zip(&a.right).map(|(l, r)| l - r).collect();
            Ok::<_, String>(db(rms(&off) / rms(&a.left)))
        };
        let (none, full) = (of(Near(0.0))?, of(At(1.0))?);
        Ok(Outcome { pass: none < -30.0 && full > -15.0, measured: format!("the sides differ by {none:.0} dB, then {full:.0} dB") })
    });
    add(c, "chorus-cross", CHORUS, "Fruity Chorus works on the highs or the lows alone", |_| {
        let of = |kind, hz| {
            let a = run("Lemon Chorus", &[("Cross type", At(kind)), ("Wet only", At(1.0)), ("Cross cutoff", Near(700.0))], 2.0, sine(hz, 0.3))?;
            Ok::<_, String>(loud(&a, 0.5, 1.9))
        };
        let (highs, lows) = (of(0.0, 12000.0)? - of(0.0, 50.0)?, of(1.0, 50.0)? - of(1.0, 12000.0)?);
        Ok(Outcome { pass: highs > 12.0 && lows > 12.0, measured: format!("the highs {highs:.0} dB over the lows, then {lows:.0} dB under") })
    });

    const FLANGER: &str = "Fruity Flanger";
    const NAME: &str = "Lemon Flanger";
    const STILL: Settings = &[("Depth", At(0.0)), ("Feedback", At(0.0)), ("Cross", At(0.0)), ("Damp", At(0.0)), ("Invert wet", At(0.0)), ("Dry", At(0.0)), ("Wet", At(1.0))];
    fn flanger(more: Settings, seconds: f64, f: impl Fn(f64) -> (f32, f32)) -> Result<Audio, String> {
        run(NAME, &[STILL, more].concat(), seconds, f)
    }
    add(c, "flanger-delay", FLANGER, "Fruity Flanger's delay goes from 0 to 20 ms and stays still at a depth of 0", |_| {
        let of = |v| Ok::<_, String>(first(&flanger(&[("Delay", At(v))], 0.5, click(1.0, 1.0))?.left, 0.1) * 1000.0);
        Ok(all_near(&[of(0.0)?, of(1.0)?], &[0.0, 20.0], 0.1, "ms"))
    });
    add(c, "flanger-invert", FLANGER, "Fruity Flanger's Invert Wet turns the wet sound over, which cancels the dry one at no delay", |_| {
        let of = |v| Ok::<_, String>(loud(&flanger(&[("Delay", At(0.0)), ("Dry", At(1.0)), ("Invert wet", At(v))], 1.0, sine(441.0, 0.2))?, 0.5, 0.9));
        let (same, turned) = (of(0.0)?, of(1.0)?);
        Ok(Outcome { pass: turned < same - 30.0, measured: format!("{same:.0} dB, then {turned:.0} dB") })
    });
    add(c, "flanger-damp", FLANGER, "Fruity Flanger's damp takes highs from the wet sound, all of it at the top", |_| {
        let of = |v, hz| Ok::<_, String>(loud(&flanger(&[("Damp", At(v))], 1.0, sine(hz, 0.3))?, 0.5, 0.9));
        let (some, full) = (of(0.8, 10000.0)? - of(0.8, 100.0)?, of(1.0, 441.0)?);
        Ok(Outcome { pass: some < -10.0 && full < SILENT, measured: format!("{some:.0} dB from 100 Hz to 10 kHz, {full:.0} dB left at the top") })
    });
    add(c, "flanger-cross", FLANGER, "Fruity Flanger's Cross is the wet sound with the sides swapped", |_| {
        let a = flanger(&[("Wet", At(0.0)), ("Cross", At(1.0))], 1.0, |t| (sine(441.0, 0.3)(t).0, 0.0))?;
        let (l, r) = (loud(&a, 0.5, 0.9), db(rms(a.right_between(0.5, 0.9))));
        Ok(Outcome { pass: l < SILENT && r > -20.0, measured: format!("{l:.0} dB left, {r:.0} dB right of a sound on the left") })
    });
    add(c, "flanger-rate", FLANGER, "Fruity Flanger's rate goes from 0 to 5 Hz", |_| {
        // The peaks of the level as the comb passes over a tone: a sweep up and down in each cycle.
        let of = |hz| {
            let a = flanger(&[("Dry", At(1.0)), ("Depth", Near(0.4)), ("Rate", Near(hz))], 4.0, sine(1000.0, 0.2))?;
            let level: Vec<f64> = a.left.chunks(RATE as usize / 200).map(rms).collect();
            // The strongest rate of change between 0.3 and 12 Hz.
            let mean = level.iter().sum::<f64>() / level.len() as f64;
            let x: Vec<f32> = level.iter().map(|v| (v - mean) as f32).collect();
            let best = (3..120).map(|k| f64::from(k) * 0.1).max_by(|a, b| partial(&x, 200, *a).total_cmp(&partial(&x, 200, *b)));
            best.ok_or("no movement".to_string())
        };
        Ok(all_near(&[of(2.0)?, of(5.0)?], &[2.0, 5.0], 0.15, "Hz"))
    });

    const PHASER: &str = "Fruity Phaser";
    add(c, "phaser-dry", PHASER, "Fruity Phaser's Dry-Wet leaves the sound alone when all dry", untouched("Lemon Phaser", &[("Dry - wet", At(1.0)), ("Output gain", Near(0.0)), ("Feedback", At(0.0))]));
    add(c, "phaser-gain", PHASER, "Fruity Phaser's Out-Gain changes the level of the output", |_| {
        Ok(near(gain("Lemon Phaser", &[("Dry - wet", At(1.0)), ("Output gain", Near(6.0)), ("Feedback", At(0.0))], 441.0, 0.2)?.0, 6.0, 0.1, "dB"))
    });
    add(c, "phaser-stereo", PHASER, "Fruity Phaser moves both sides alike with Stereo at 0 and apart at 180 degrees", |_| {
        let of = |v| {
            let a = run("Lemon Phaser", &[("Stereo", At(v)), ("Feedback", At(0.0))], 3.0, noise(9.0))?;
            let off: Vec<f32> = a.left.iter().zip(&a.right).map(|(l, r)| l - r).collect();
            Ok::<_, String>(db(rms(&off) / rms(&a.left)))
        };
        let (none, full) = (of(0.0)?, of(1.0)?);
        Ok(Outcome { pass: none < -60.0 && full > -20.0, measured: format!("the sides differ by {none:.0} dB, then {full:.0} dB") })
    });
    add(c, "phaser-notches", PHASER, "Fruity Phaser makes notches in the spectrum, more of them with more stages", |_| {
        let of = |stages| {
            // Standing still: both ends of the sweep at one place.
            let a = run("Lemon Phaser", &[("Stages", Near(stages)), ("Feedback", At(0.0)), ("Minimum depth", At(0.3)), ("Maximum depth", At(0.3)), ("Dry - wet", At(0.5))], 1.0, click(1.0, 1.0))?;
            let levels: Vec<f64> = (0..300).map(|k| db(partial_from_start(&a.left, 50.0 * 400f64.powf(f64::from(k) / 300.0)))).collect();
            Ok::<_, String>((1..299).filter(|&k| levels[k] < levels[k - 1] && levels[k] <= levels[k + 1] && levels[k] < levels[150].max(levels[10]) - 6.0).count())
        };
        let (few, many) = (of(4.0)?, of(12.0)?);
        Ok(Outcome { pass: few >= 1 && many > few, measured: format!("{few} at 4 stages, {many} at 12") })
    });
}

/// The size of the spectrum of a click's answer, which begins at once, at `hz`.
fn partial_from_start(x: &[f32], hz: f64) -> f64 {
    let step = TAU * hz / f64::from(RATE);
    let (c, s) = x.iter().take(8192).enumerate().fold((0.0, 0.0), |(c, s), (i, v)| {
        let (sin, cos) = (step * i as f64).sin_cos();
        (c + f64::from(*v) * cos, s + f64::from(*v) * sin)
    });
    c.hypot(s)
}

fn shaping(c: &mut Vec<Check>) {
    const FILTER: &str = "Fruity Filter";
    /// The filter's gain at three frequencies around its cutoff of 1 kHz with one output up.
    fn filter(output: &'static str, more: Settings) -> Result<[f64; 3], String> {
        let mut set: Vec<_> = ["Low pass", "Band pass", "High pass"].iter().map(|n| (*n, At(f64::from(*n == output)))).collect();
        set.extend([("Cutoff frequency", Near(1000.0)), ("Resonance", At(0.0))]);
        set.extend(more);
        let at = |hz| gain("Lemon Filter", &set, hz, 0.1).map(|g| g.0);
        Ok([at(60.0)?, at(1000.0)?, at(10000.0)?])
    }
    add(c, "filter-outputs", FILTER, "Fruity Filter's Low Pass keeps the lows, Band Pass a band and High Pass the highs", |_| {
        let (l, b, h) = (filter("Low pass", &[])?, filter("Band pass", &[])?, filter("High pass", &[])?);
        let pass = l[0] > l[2] + 20.0 && h[2] > h[0] + 20.0 && b[1] > b[0] + 10.0 && b[1] > b[2] + 10.0;
        let text = |x: [f64; 3]| format!("{:.0}, {:.0}, {:.0}", x[0], x[1], x[2]);
        Ok(Outcome { pass, measured: format!("at 60 Hz, 1 kHz and 10 kHz: low {}; band {}; high {} dB", text(l), text(b), text(h)) })
    });
    add(c, "filter-resonance", FILTER, "Fruity Filter's resonance boosts the frequencies near the cutoff", |_| {
        let (none, some) = (filter("Low pass", &[])?, filter("Low pass", &[("Resonance", At(0.8))])?);
        Ok(Outcome { pass: some[1] > none[1] + 6.0, measured: format!("{:+.1} dB at the cutoff, then {:+.1} dB", none[1], some[1]) })
    });

    const DIST: &str = "Fruity Fast Dist";
    const NAME: &str = "Lemon Fast Distortion";
    add(c, "fast-dist-dry", DIST, "Fruity Fast Dist's Mix is the dry sound on the left", untouched(NAME, &[("Mix", At(0.0)), ("Threshold", To("1"))]));
    add(c, "fast-dist-pre", DIST, "Fruity Fast Dist's Pre is 100 % in the middle, and Post 100 % at the right", |_| {
        let p = Player::effect(NAME)?;
        let shown = (p.shown("Pre amp", 0.5)?, p.shown("Post gain", 1.0)?);
        Ok(Outcome { pass: shown.0 == "0.0dB" && shown.1 == "0.0dB", measured: format!("{} and {}", shown.0, shown.1) })
    });
    add(c, "fast-dist-threshold", DIST, "Fruity Fast Dist's threshold sets how much the sound is distorted, in two types", |_| {
        let harmonics = |set: Settings| {
            let a = run(NAME, set, 1.0, sine(300.0, 0.7))?;
            let x = a.left_between(0.5, 0.9);
            let all: f64 = (2..12).map(|n| partial(x, a.rate, 300.0 * f64::from(n)).powi(2)).sum::<f64>().sqrt();
            Ok::<_, String>(100.0 * all / partial(x, a.rate, 300.0))
        };
        let of = |kind, t| harmonics(&[("Type", To(kind)), ("Threshold", To(t))]);
        let (a, b) = ([of("A", "10")?, of("A", "3")?], [of("B", "10")?, of("B", "3")?]);
        Ok(Outcome { pass: (a[1] - a[0]).abs() > 5.0 && (b[1] - b[0]).abs() > 5.0 && (a[0] - b[0]).abs() > 5.0, measured: format!("overtones {:.0} %, then {:.0} % in A; {:.0} %, then {:.0} % in B", a[0], a[1], b[0], b[1]) })
    });

    const SQUEEZE: &str = "Fruity Squeeze";
    const PRESS: &str = "Lemon Squeeze";
    add(c, "squeeze-dry", SQUEEZE, "Fruity Squeeze's Mix leaves the sound alone when all dry", untouched(PRESS, &[("Mix", At(0.0)), ("Squarize", At(1.0))]));
    add(c, "squeeze-squarize", SQUEEZE, "Fruity Squeeze's Squarize lowers the bit depth, so the wave has few steps", |_| {
        let steps = |v| {
            let a = run(PRESS, &[("Squarize", At(v))], 0.5, sine(100.0, 0.9))?;
            let mut x: Vec<i32> = a.left_between(0.2, 0.4).iter().map(|v| (v * 1e5).round() as i32).collect();
            x.sort_unstable();
            x.dedup();
            Ok::<_, String>(x.len())
        };
        let (off, on) = (steps(0.0)?, steps(1.0)?);
        Ok(Outcome { pass: off > 200 && on <= 4, measured: format!("{off} levels, then {on}") })
    });
    add(c, "squeeze-puncher", SQUEEZE, "Fruity Squeeze's puncher leaves some samples alone and sets others to its amount in turn", |_| {
        let set: Settings = &[("Puncher preserve", Near(100.0)), ("Impact relation", To("Equal")), ("Puncher amount", At(0.0))];
        let a = run(PRESS, set, 1.0, |_| (0.5, 0.5))?;
        let held = a.left.iter().filter(|v| (**v - 0.5).abs() < 0.01).count() as f64 / a.left.len() as f64;
        let zero = a.left.iter().filter(|v| v.abs() < 0.01).count() as f64 / a.left.len() as f64;
        Ok(all_near(&[held, zero], &[0.5, 0.5], 0.06, "of the samples, left alone and forced"))
    });
    add(c, "squeeze-filter", SQUEEZE, "Fruity Squeeze's filter is a low pass", |_| {
        let at = |hz| gain(PRESS, &[("Filter frequency", Near(500.0))], hz, 0.3).map(|g| g.0);
        let (low, high) = (at(60.0)?, at(8000.0)?);
        Ok(Outcome { pass: low.abs() < 1.0 && high < -20.0, measured: format!("{low:+.1} dB at 60 Hz, {high:.0} dB at 8 kHz") })
    });

    const VOCODER: &str = "Fruity Vocoder";
    add(c, "vocoder-channels", VOCODER, "Fruity Vocoder's left side is the modulator and its right side the carrier: neither sounds alone", |_| {
        let of = |l: f32, r: f32| {
            let a = run("Lemon Classic Vocoder", &[], 1.0, move |t| {
                let x = noise(9.0);
                (x(t).0 * l, x(t + 3.0).0 * r)
            })?;
            Ok::<_, String>(loud(&a, 0.5, 0.9))
        };
        let (left, right, both) = (of(1.0, 0.0)?, of(0.0, 1.0)?, of(1.0, 1.0)?);
        Ok(Outcome { pass: left < SILENT && right < SILENT && both > -50.0, measured: format!("{left:.0} dB, {right:.0} dB, and {both:.0} dB with both") })
    });
    add(c, "vocoder-bands", VOCODER, "Fruity Vocoder gives the carrier the modulator's spectrum, moved by the formant slider", |_| {
        let of = |st, hz| {
            let a = run("Lemon Classic Vocoder", &[("Formant", Near(st))], 1.5, move |t| (sine(1000.0, 0.5)(t).0, noise(9.0)(t).0))?;
            let x = a.left_between(0.7, 1.4);
            Ok::<_, String>(db((0..40).map(|k| partial(x, a.rate, hz * (0.95 + 0.0025 * f64::from(k))).powi(2)).sum::<f64>().sqrt()))
        };
        let (plain, up) = (of(0.0, 1000.0)? - of(0.0, 2000.0)?, of(12.0, 2000.0)? - of(12.0, 1000.0)?);
        Ok(Outcome { pass: plain > 12.0 && up > 12.0, measured: format!("1 kHz is {plain:.0} dB over 2 kHz, an octave up {up:.0} dB under") })
    });
}

fn newer(c: &mut Vec<Check>) {
    const TRANSMITTER: &str = "Transmitter";
    const SPLITTER: &str = "Lemon Transient Splitter";
    add(c, "transmitter-sum", TRANSMITTER, "Transmitter's transient and sustained parts together are the input", untouched(SPLITTER, &[]));
    fn parts(set: Settings) -> Result<(f64, f64), String> {
        let a = run(SPLITTER, set, 3.0, |t| {
            let at = t % 0.5;
            let v = ((t * 1500.0 * TAU).sin() * 0.4 * (-at * 8.0).exp()) as f32;
            (v, v)
        })?;
        Ok((loud(&a, 2.002, 2.01), loud(&a, 2.2, 2.3)))
    }
    add(c, "transmitter-parts", TRANSMITTER, "Transmitter's switches mute the attacks or the rest of the sound", |_| {
        let (all, attacks, rest) = (parts(&[])?, parts(&[("Sustain part", To("Off"))])?, parts(&[("Transient part", To("Off"))])?);
        let pass = attacks.0 > all.0 - 6.0 && attacks.1 < all.1 - 20.0 && rest.1 > all.1 - 1.0 && rest.0 < all.0 - 6.0;
        Ok(Outcome { pass, measured: format!("start and tail: {:.0}, {:.0} dB whole; {:.0}, {:.0} dB of the attacks; {:.0}, {:.0} dB of the rest", all.0, all.1, attacks.0, attacks.1, rest.0, rest.1) })
    });

    const HIKER: &str = "PitchHiker";
    const VOICE: &str = "Lemon Voice Tuner";
    /// A voice-like tone of `hz`.
    fn voice(hz: f64) -> impl Fn(f64) -> (f32, f32) {
        move |t| {
            let v = (1..12).map(|n| (t * hz * f64::from(n) * TAU).sin() / f64::from(n * n)).sum::<f64>() as f32 * 0.3;
            (v, v)
        }
    }
    fn tuned(set: Settings, hz: f64) -> Result<f64, String> {
        run(VOICE, set, 3.0, voice(hz))?.frequency(2.0, 2.9).ok_or("no pitch heard".into())
    }
    add(c, "pitchhiker-corrects", HIKER, "PitchHiker's Amount places the pitch on the note at 100 % and leaves it as sung at 0 %", |_| {
        // 30 cents over A3.
        let sung = 220.0 * 2f64.powf(0.3 / 12.0);
        let cents = |amount| Ok::<_, String>(1200.0 * (tuned(&[("Amount", At(amount)), ("Correction speed", At(1.0))], sung)? / 220.0).log2());
        Ok(all_near(&[cents(1.0)?, cents(0.0)?], &[0.0, 30.0], 5.0, "cents over the note"))
    });
    add(c, "pitchhiker-detuning", HIKER, "PitchHiker's Detuning in Mono transposes the voice by up to an octave either way", |_| {
        // The lowest partial heard, in semitones from 220 Hz: the formants stay, so the lower note's own partial is weak.
        let of = |v| {
            let a = run(VOICE, &[("Detuning", At(v))], 3.0, voice(220.0))?;
            let x = a.left_between(2.0, 2.9);
            let sizes: Vec<f64> = (0..=60).map(|k| partial(x, a.rate, 55.0 * 2f64.powf(f64::from(k) / 12.0))).collect();
            let top = sizes.iter().fold(0.0f64, |m, v| m.max(*v));
            sizes.iter().position(|v| *v > top * 0.3).map(|k| k as f64 - 24.0).ok_or("nothing heard".to_string())
        };
        Ok(all_near(&[of(0.0)?, of(1.0)?], &[-12.0, 12.0], 0.1, "semitones"))
    });
    add(c, "pitchhiker-vibrato", HIKER, "PitchHiker's vibrato rate goes from 2 to 20 Hz", |_| {
        let p = Player::effect(VOICE)?;
        let (low, high) = (p.shown("Vibrato rate", 0.0)?, p.shown("Vibrato rate", 1.0)?);
        Ok(Outcome { pass: low == "2.00 Hz" && high == "20.0 Hz", measured: format!("{low} to {high}") })
    });

    const MULTIBAND: &str = "Multiband Delay";
    const BANDS: &str = "Lemon Multiband Delay";
    add(c, "multiband-delay-dry", MULTIBAND, "Multiband Delay's dry sound is the input", untouched(BANDS, &[("Wet", At(0.0)), ("Dry", At(1.0))]));
    add(c, "multiband-delay-scale", MULTIBAND, "Multiband Delay's scale multiplies the bands' times: none in the middle, a tenth of the 1000 ms with x0.1", |_| {
        let of = |scale, tenth| {
            let set: Settings = &[("Scale", Near(scale)), ("A tenth of the times", To(tenth)), ("Smoothing time", At(0.0))];
            // Every band at the top: 1000 ms.
            let mut curves = bands::Curves::default();
            curves.banks[0][bands::DELAY] = [1000; bands::BANDS];
            let player = Player::effect_with(lemon_small_fx::multiband_delay::SPEC, &curves.written(&bands::default_state()))?;
            let a = player.with(set)?.through(2.0, |t| if t < 0.005 { (sine(5000.0, 0.8)(t).0, 0.0) } else { (0.0, 0.0) });
            let level: Vec<f64> = a.left.chunks(48).zip(a.right.chunks(48)).map(|(l, r)| rms(l).max(rms(r))).collect();
            Ok::<_, String>(level.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map_or(f64::NAN, |x| x.0 as f64))
        };
        let (none, full, half, tenth) = (of(0.0, "Off")?, of(100.0, "Off")?, of(50.0, "Off")?, of(100.0, "On")?);
        let pass = none < 12.0 && (full - 1000.0).abs() < 15.0 && (half / full - 0.5).abs() < 0.05 && (tenth / full - 0.1).abs() < 0.05;
        Ok(Outcome { pass, measured: format!("{none:.0} ms at 0 %, {half:.0} ms at 50 %, {full:.0} ms at 100 %, {tenth:.0} ms with x0.1") })
    });

    add(c, "vocodex-inputs", "Vocodex", "Vocodex gives the carrier the frequency spectrum of the modulator", |_| {
        let of = |l: f64, hz| {
            let set: Settings = &[("L/R interlaced input", To("On")), ("Modulator pass-through level", At(0.0))];
            let a = run("Lemon Vocoder", set, 2.0, move |t| (sine(1000.0, l)(t).0, noise(9.0)(t).0))?;
            let x = a.left_between(1.0, 1.9);
            Ok::<_, String>(db((0..40).map(|k| partial(x, a.rate, hz * (0.95 + 0.0025 * f64::from(k))).powi(2)).sum::<f64>().sqrt()))
        };
        let (band, other, silent) = (of(0.5, 1000.0)?, of(0.5, 300.0)?, of(0.0, 1000.0)?);
        Ok(Outcome { pass: band > other + 20.0 && band > silent + 40.0, measured: format!("{band:.0} dB in the modulator's band, {other:.0} dB in another, {silent:.0} dB with no modulator") })
    });

    const TRANSPORTER: &str = "Transporter";
    const LOOPER: &str = "Lemon Relooper";
    add(c, "transporter-bypass", TRANSPORTER, "Transporter's bypass gives the input", untouched(LOOPER, &[("Bypass", To("On"))]));
    add(c, "transporter-dry", TRANSPORTER, "Transporter's Dry alone is the input without effects", untouched(LOOPER, &[("Loop A", At(0.0)), ("Loop B", At(0.0))]));
    add(c, "transporter-loops", TRANSPORTER, "Transporter's loops repeat what they caught, each as long as its minimum length", |_| {
        let a = run(LOOPER, &[("Dry", At(0.0)), ("Loop B", At(0.0)), ("Min length A", Near(500.0))], 4.0, |t| if t % 5.0 < 0.05 { sine(1000.0, 0.8)(t) } else { (0.0, 0.0) })?;
        let on = a.onsets(0.05, 0.1);
        let apart: Vec<f64> = on.windows(2).map(|w| w[1] - w[0]).collect();
        let pass = apart.len() >= 3 && apart.iter().all(|d| (d - 0.5).abs() < 0.02);
        Ok(Outcome { pass, measured: format!("heard at {on:.2?} s") })
    });

    const DISTRUCTOR: &str = "Distructor";
    add(c, "distructor-dry", DISTRUCTOR, "Distructor's module Mix is dry at 0 %", |_| {
        let mut set = vec![("1 Rate crush", At(0.8)), ("1 Overdrive drive", At(1.0)), ("1 Cutoff", Near(300.0))];
        set.extend(["1 Mix", "2 Mix", "3 Mix", "4 Mix"].map(|n| (n, At(0.0))));
        let d = super::newer_effects::changed("Lemon Distortion Rack", &set)?;
        Ok(Outcome { pass: d < -40.0, measured: format!("the difference is {d:.0} dB of the sound") })
    });
    add(c, "effector-bypass", "Effector", "Effector's bypass gives the input", untouched("Lemon Performance FX", &[("Bypass", To("On"))]));
}
