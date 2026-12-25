// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says each instrument does, played and measured. The instruments are played by themselves
//! ([`crate::player`]), so these hold for a new channel; whether an FL Studio project's settings load is checked in
//! [`super::coverage`].

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, brightness, db, fundamental, partial, peak, rms};
use crate::lab::Lab;
use crate::player::Value::{At, To};
use crate::player::{Player, Press, RATE, Value, press};

/// C5 of the manual: MIDI key 60.
const C5: u8 = 60;

type Settings<'a> = &'a [(&'a str, Value)];

fn hz(key: f64) -> f64 {
    440.0 * 2f64.powf((key - 69.0) / 12.0)
}

/// A second and a half of C5, held for one second.
fn held(name: &str, settings: Settings) -> Result<Audio, String> {
    Ok(Player::instrument(name)?.with(settings)?.play(&[press(C5, 0.0, 1.0)], 1.5))
}

fn middle(a: &Audio) -> &[f32] {
    a.left_between(0.3, 0.8)
}

fn level(a: &Audio, from: f64, to: f64) -> f64 {
    db(rms(a.left_between(from, to)).hypot(rms(a.right_between(from, to))))
}

/// How far a held sound is from C5, in semitones.
fn semitones(a: &Audio) -> Result<f64, String> {
    let f = fundamental(middle(a), a.rate).ok_or("no pitch heard")?;
    Ok(12.0 * (f / hz(60.0)).log2())
}

/// How long the sound takes to fall 20 dB under its loudest 20 ms, in seconds.
fn fall(a: &Audio) -> f64 {
    let step = (a.rate / 50) as usize;
    let levels: Vec<f64> = a.left.chunks(step).map(rms).collect();
    let (top, loudest) = levels.iter().enumerate().fold((0, 0.0), |m, (i, &v)| if v > m.1 { (i, v) } else { m });
    levels.iter().skip(top).position(|v| *v < loudest / 10.0).unwrap_or(levels.len() - top) as f64 / 50.0
}

/// How alike the sides are: 1 for mono, 0 for two unrelated sounds.
fn alike(a: &Audio) -> f64 {
    let both: f64 = a.left.iter().zip(&a.right).map(|(l, r)| f64::from(l * r)).sum::<f64>() / a.left.len() as f64;
    both / (rms(&a.left) * rms(&a.right)).max(1e-12)
}

/// A setting that moves the pitch: each value with the semitones it is documented to give.
fn pitches(name: &'static str, base: Settings<'static>, setting: &'static str, wanted: &'static [(Value, f64)]) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let got = wanted.iter().map(|(v, _)| semitones(&held(name, &[base, &[(setting, *v)]].concat())?)).collect::<Result<Vec<_>, _>>()?;
        Ok(all_near(&got, &wanted.iter().map(|w| w.1).collect::<Vec<_>>(), 0.04, "semitones"))
    }
}

/// `more` has to be over `less` by `by`.
fn over(more: f64, less: f64, by: f64, unit: &str) -> Outcome {
    Outcome { pass: more - less >= by, measured: format!("{less:.2} against {more:.2} {unit}") }
}

/// A setting that makes the sound brighter from the first settings to the second.
fn brighter(name: &'static str, dark: Settings<'static>, bright: Settings<'static>) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let at = |s| held(name, s).map(|a| brightness(a.left_between(0.0, 0.8), a.rate));
        let (d, b) = (at(dark)?, at(bright)?);
        Ok(Outcome { pass: b > d * 1.15, measured: format!("{d:.0} Hz, then {b:.0} Hz") })
    }
}

/// A setting that makes the sound last longer.
fn longer(name: &'static str, short: Settings<'static>, long: Settings<'static>) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let at = |s| Ok::<_, String>(fall(&Player::instrument(name)?.with(s)?.play(&[press(C5, 0.0, 3.5)], 3.5)));
        let (s, l) = (at(short)?, at(long)?);
        Ok(Outcome { pass: l > s * 1.3, measured: format!("{s:.2} s, then {l:.2} s to fall 20 dB") })
    }
}

/// Only one note sounds at a time: with a second key pressed over a held one, the first one's pitch is gone.
fn one_voice(name: &'static str, settings: Settings<'static>) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        // A tritone, so that no strong partials of the two notes meet.
        let a = Player::instrument(name)?.with(settings)?.play(&[press(48, 0.0, 2.0), press(54, 0.5, 2.0)], 2.0);
        let part = |key, from, to| partial(a.left_between(from, to), a.rate, hz(key));
        let (first, after, second) = (part(48.0, 0.1, 0.45), part(48.0, 1.2, 1.9), part(54.0, 1.2, 1.9));
        Ok(Outcome { pass: first > 1e-3 && second > 1e-3 && after < second / 10.0, measured: format!("{:.0} dB of the first note under the second", db(after / second)) })
    }
}

/// How many of `keys` notes held together sound.
fn voices(name: &'static str, settings: Settings<'static>, keys: u8, wanted: usize) -> impl Fn(&Lab) -> Result<Outcome, String> + 'static {
    move |_| {
        let notes: Vec<Press> = (0..keys).map(|i| press(48 + i, f64::from(i) * 0.05, 4.0)).collect();
        let a = Player::instrument(name)?.with(settings)?.play(&notes, 4.0);
        let parts: Vec<f64> = notes.iter().map(|n| partial(a.left_between(2.0, 3.9), a.rate, hz(f64::from(n.key)))).collect();
        let loudest = parts.iter().fold(0.0f64, |m, v| m.max(*v));
        let sounding = parts.iter().filter(|p| **p > loudest / 8.0).count();
        Ok(Outcome { pass: sounding == wanted, measured: format!("{sounding} of {keys}") })
    }
}

/// The pitches of an arpeggio over a held chord, one per step, in semitones from C5.
fn arpeggio(name: &str, settings: Settings, step: f64, steps: usize) -> Result<Vec<f64>, String> {
    let chord = [press(60, 0.0, 9.0), press(64, 0.0, 9.0), press(67, 0.0, 9.0)];
    let a = Player::instrument(name)?.with(settings)?.play(&chord, step * (steps as f64 + 1.0));
    (0..steps)
        .map(|i| {
            let at = i as f64 * step;
            let f = fundamental(a.left_between(at + step * 0.2, at + step * 0.7), a.rate).ok_or("no pitch heard")?;
            Ok((12.0 * (f / hz(60.0)).log2()).round())
        })
        .collect()
}

/// How a filter falls: the level of a high partial against a low one, against the same of the open sound, per octave.
fn slope(name: &str, open: Settings, closed: Settings) -> Result<f64, String> {
    let at = |s, n: f64| {
        let a = Player::instrument(name)?.with(s)?.play(&[press(36, 0.0, 2.0)], 2.0);
        Ok::<_, String>(db(partial(a.left_between(0.5, 1.5), a.rate, hz(36.0) * n)))
    };
    let lost = |n| Ok::<_, String>(at(closed, n)? - at(open, n)?);
    Ok(lost(8.0)? - lost(16.0)?)
}

pub fn checks() -> Vec<Check> {
    let mut checks = Vec::new();
    everyday(&mut checks);
    synths(&mut checks);
    drums(&mut checks);
    samples(&mut checks);
    checks
}

/// Adds a check of `instruments.<id>` on the manual page of the plugin `page`.
fn add(to: &mut Vec<Check>, id: &str, page: &str, expected: &str, measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static) {
    let page = format!("plugins/{}.htm", page.replace(' ', "%20").replace('!', "%21"));
    to.push(behaves(&format!("instruments.{id}"), "Instruments", &page, expected, measure));
}

fn everyday(c: &mut Vec<Check>) {
    // BooBass
    add(c, "boobass-mono", "BooBass", "BooBass plays one note at a time", one_voice("BooBass", &[]));
    for (band, key, from, to) in [("Bass", 28, 30.0, 120.0), ("Treble", 60, 2000.0, 8000.0)] {
        add(c, &format!("boobass-{}", band.to_lowercase()), "BooBass", &format!("BooBass's {band} knob raises and lowers its part of the sound"), move |_| {
            let at = |v| {
                let a = Player::instrument("BooBass")?.with(&[(band, At(v))])?.play(&[press(key, 0.0, 1.0)], 1.0);
                let f = hz(f64::from(key));
                let sum: f64 = (1..60).map(|n| f * f64::from(n)).filter(|h| (from..to).contains(h)).map(|h| partial(&a.left, a.rate, h).powi(2)).sum();
                Ok::<_, String>(db(sum.sqrt()))
            };
            Ok(over(at(1.0)?, at(0.0)?, 6.0, "dB"))
        });
    }

    // FL Keys
    add(c, "fl-keys-tune", "FL Keys", "FL Keys's Tune offsets all notes from -100 to +100 cents", |_| {
        let at = |v| semitones(&held("FL Keys", &[("Tune", At(v)), ("Stereo", At(0.0))])?);
        let centre = at(0.5)?;
        Ok(all_near(&[at(0.0)? - centre, at(1.0)? - centre], &[-1.0, 1.0], 0.05, "semitones"))
    });
    add(c, "fl-keys-stretch", "FL Keys", "FL Keys's Stretch leaves the notes below C#5 alone and raises the higher ones, up to 50 cents", |_| {
        let at = |key, v| {
            let a = Player::instrument("FL Keys")?.with(&[("Stretch", At(v)), ("Stereo", At(0.0))])?.play(&[press(key, 0.0, 1.0)], 1.0);
            fundamental(middle(&a), a.rate).ok_or("no pitch heard".to_string())
        };
        let moved = |key| Ok::<_, String>(1200.0 * (at(key, 1.0)? / at(key, 0.5)?).log2());
        let (low, mid, high) = (moved(48)?, moved(72)?, moved(96)?);
        Ok(Outcome { pass: low.abs() < 1.0 && mid > 1.0 && high > mid && high <= 50.0, measured: format!("{low:.1} cents at C4, {mid:.1} at C6, {high:.1} at C8") })
    });
    add(c, "fl-keys-sensitivity", "FL Keys", "FL Keys ignores velocity with Sensitivity at its minimum", |_| {
        let at = |s, velocity| {
            let p = Player::instrument("FL Keys")?.with(&[("Velocity sensitivity", At(s)), ("Velocity to muffle", At(0.0))])?;
            Ok::<_, String>(level(&p.play(&[Press { velocity, ..press(C5, 0.0, 1.0) }], 1.0), 0.0, 1.0))
        };
        let (flat, usual) = (at(0.0, 1.0)? - at(0.0, 0.3)?, at(0.5, 1.0)? - at(0.5, 0.3)?);
        Ok(Outcome { pass: flat.abs() < 1.0 && usual > 3.0, measured: format!("{flat:.1} dB between soft and hard at the minimum, {usual:.1} dB in the middle") })
    });
    add(c, "fl-keys-stereo", "FL Keys", "FL Keys's Stereo pans the low keys left and the high ones right", |_| {
        let side = |key| {
            let a = Player::instrument("FL Keys")?.with(&[("Stereo", At(0.75))])?.play(&[press(key, 0.0, 1.0)], 1.0);
            Ok::<_, String>(db(rms(&a.left) / rms(&a.right)))
        };
        let (low, high) = (side(30)?, side(90)?);
        Ok(Outcome { pass: low > 1.0 && high < -1.0, measured: format!("left over right: {low:+.1} dB low, {high:+.1} dB high") })
    });
    add(c, "fl-keys-sustain", "FL Keys", "FL Keys's notes do not decay with Decay at its minimum", |_| {
        let a = Player::instrument("FL Keys")?.with(&[("Decay", At(0.0))])?.play(&[press(C5, 0.0, 5.0)], 5.0);
        let lost = level(&a, 0.8, 1.3) - level(&a, 4.3, 4.8);
        Ok(Outcome { pass: lost.abs() < 3.0, measured: format!("{lost:.1} dB lost in 3.5 s") })
    });
    add(c, "fl-keys-tremolo", "FL Keys", "FL Keys's Pan knob gives auto panning to the left of its middle and tremolo to the right", |_| {
        let at = |v| {
            let a = Player::instrument("FL Keys")?.with(&[("Auto pan and tremolo", At(v)), ("Decay", At(0.0)), ("Stereo", At(0.0)), ("Auto pan and tremolo speed", At(0.8))])?.play(&[press(C5, 0.0, 4.0)], 4.0);
            let step = RATE as usize / 40;
            let sides: Vec<(f64, f64)> = a.left.chunks(step).zip(a.right.chunks(step)).skip(20).map(|(l, r)| (rms(l), rms(r))).collect();
            let spread = |f: &dyn Fn(&(f64, f64)) -> f64| {
                let v: Vec<f64> = sides.iter().map(f).collect();
                v.iter().fold(f64::MIN, |m, x| m.max(*x)) - v.iter().fold(f64::MAX, |m, x| m.min(*x))
            };
            Ok::<_, String>((spread(&|s| db(s.0 / s.1)), spread(&|s| db(s.0.hypot(s.1)))))
        };
        let (pan, tremolo) = (at(0.0)?, at(1.0)?);
        Ok(Outcome {
            pass: pan.0 > 6.0 && tremolo.0 < 1.0 && tremolo.1 > pan.1 + 3.0,
            measured: format!("left: the sides move {:.1} dB; right: {:.1} dB, and the level {:.1} dB", pan.0, tremolo.0, tremolo.1),
        })
    });

    // Plucked!
    add(c, "plucked-decay", "Plucked!", "Plucked!'s Decay changes the decay time", longer("Plucked!", &[("Decay", At(0.2))], &[("Decay", At(0.7))]));
    add(c, "plucked-color", "Plucked!", "Plucked!'s Color goes from dark (left) to bright (right)", brighter("Plucked!", &[("Color", At(0.1))], &[("Color", At(0.9))]));
    add(c, "plucked-normalize", "Plucked!", "Plucked!'s higher notes decay sooner, and Normalize makes the decay about the same", |_| {
        let ratio = |on| {
            let at = |key| Ok::<_, String>(fall(&Player::instrument("Plucked!")?.with(&[("Normalize decay", At(on)), ("Decay", At(0.4))])?.play(&[press(key, 0.0, 8.0)], 8.0)));
            Ok::<_, String>(at(48)? / at(72)?)
        };
        let (off, on) = (ratio(0.0)?, ratio(1.0)?);
        Ok(Outcome { pass: off > 1.3 && (0.7..1.4).contains(&on), measured: format!("C4 lasts {off:.2} times as long as C6, {on:.2} times when normalized") })
    });
    add(c, "plucked-gate", "Plucked!", "Plucked!'s Gate stops a voice when its key is let go; without it the decay goes on", |_| {
        let at = |on| Ok::<_, String>(level(&Player::instrument("Plucked!")?.with(&[("Gate", At(on)), ("Decay", At(0.8))])?.play(&[press(C5, 0.0, 0.3)], 1.0), 0.5, 0.8));
        Ok(over(at(0.0)?, at(1.0)?, 40.0, "dB after the key"))
    });
    add(c, "plucked-widen", "Plucked!", "Plucked!'s Widen makes the sound stereo", |_| {
        let at = |on| Ok::<_, String>(alike(&held("Plucked!", &[("Widen", At(on))])?));
        let (off, on) = (at(0.0)?, at(1.0)?);
        Ok(Outcome { pass: off > 0.999 && on < 0.98, measured: format!("sides alike by {off:.3}, then {on:.3}") })
    });

    // Fruity DX10
    add(c, "dx10-octave", "Fruity DX10", "DX10's Coarse shifts the synth by octaves", pitches("Fruity DX10", &[("Modulator 1 start level", At(0.0)), ("Modulator 1 sustain", At(0.0)), ("Modulator 2 start level", At(0.0)), ("Decay", At(1.0))], "Octave", &[(To("-1"), -12.0), (To("0"), 0.0), (To("1"), 12.0)]));
    add(c, "dx10-modulation", "Fruity DX10", "DX10's modulation adds partials to a plain tone", |_| {
        let at = |v| held("Fruity DX10", &[("Modulator 1 start level", At(v)), ("Modulator 1 sustain", At(v)), ("Modulator 2 start level", At(0.0))]).map(|a| brightness(a.left_between(0.0, 0.5), a.rate));
        let (off, on) = (at(0.0)?, at(0.8)?);
        Ok(Outcome { pass: (off / hz(60.0) - 1.0).abs() < 0.1 && on > 2.0 * off, measured: format!("{off:.0} Hz, then {on:.0} Hz") })
    });
    add(c, "dx10-vibrato", "Fruity DX10", "DX10's Vibrato Amount moves the pitch", |_| {
        let at = |v| {
            let a = held("Fruity DX10", &[("Vibrato amount", At(v)), ("Decay", At(1.0)), ("Modulator 1 start level", At(0.0)), ("Modulator 1 sustain", At(0.0)), ("Modulator 2 start level", At(0.0))])?;
            let f: Vec<f64> = (0..20).filter_map(|i| a.frequency(0.1 + 0.04 * f64::from(i), 0.13 + 0.04 * f64::from(i))).collect();
            Ok::<_, String>(1200.0 * (f.iter().fold(0.0f64, |m, v| m.max(*v)) / f.iter().fold(f64::MAX, |m, v| m.min(*v))).log2())
        };
        Ok(over(at(1.0)?, at(0.0)?, 20.0, "cents"))
    });
}

fn synths(c: &mut Vec<Check>) {
    // SimSynth
    const SIM: &str = "SimSynth";
    const ONE: Settings = &[("Oscillator 1 shape", To("Sine")), ("Oscillator 1 pulse width", At(0.0)), ("Oscillator 2 on", At(0.0)), ("Filter cutoff", At(1.0)), ("Volume sustain", At(1.0))];
    add(c, "simsynth-coarse", SIM, "SimSynth's CRS goes from -12 to +12 semitones", pitches(SIM, ONE, "Oscillator 1 coarse pitch", &[(At(0.0), -12.0), (At(0.5), 0.0), (At(1.0), 12.0)]));
    add(c, "simsynth-fine", SIM, "SimSynth's FINE goes from -100 to +100 cents", pitches(SIM, ONE, "Oscillator 1 fine pitch", &[(At(0.0), -1.0), (At(0.5), 0.0), (At(1.0), 1.0)]));
    add(c, "simsynth-octaves", SIM, "SimSynth's 1 and 2 switches mix in waves one and two octaves higher", |_| {
        let at = |s: Settings, n| Ok::<_, String>(db(partial(middle(&held(SIM, &[ONE, s].concat())?), RATE, hz(60.0) * n)));
        let (one, two) = (at(&[("Oscillator 1 octave up", At(1.0))], 2.0)?, at(&[("Oscillator 1 two octaves up", At(1.0))], 4.0)?);
        let (none, neither) = (at(&[], 2.0)?, at(&[], 4.0)?);
        Ok(Outcome { pass: one > none + 20.0 && two > neither + 20.0, measured: format!("{:.0} dB more an octave up, {:.0} dB two", one - none, two - neither) })
    });
    add(c, "simsynth-level", SIM, "SimSynth's LVL goes from silence to 100 %", |_| {
        let at = |v| held(SIM, &[ONE, &[("Oscillator 1 level", At(v))]].concat()).map(|a| level(&a, 0.3, 0.8));
        Ok(over(at(1.0)?, at(0.0)?, 80.0, "dB"))
    });
    add(c, "simsynth-chorus", SIM, "SimSynth's chorus widens the stereo sound", |_| {
        let at = |v| held(SIM, &[ONE, &[("Chorus", At(v))]].concat()).map(|a| alike(&a));
        let (off, on) = (at(0.0)?, at(1.0)?);
        Ok(Outcome { pass: off > 0.999 && on < 0.99, measured: format!("sides alike by {off:.3}, then {on:.3}") })
    });
    add(c, "simsynth-high-pass", SIM, "SimSynth's HIGH lowers the low pass's sound as it raises the high pass's", |_| {
        let at = |v, n: f64| {
            let s: Settings = &[("Oscillator 2 on", At(0.0)), ("Filter cutoff", At(0.6)), ("Envelope to cutoff", At(0.5)), ("Volume sustain", At(1.0)), ("Filter high pass", At(v))];
            Ok::<_, String>(db(partial(middle(&held(SIM, s)?), RATE, hz(60.0) * n)))
        };
        let (low, high) = (at(1.0, 1.0)? - at(0.0, 1.0)?, at(1.0, 24.0)? - at(0.0, 24.0)?);
        Ok(Outcome { pass: low < -6.0 && high > 6.0, measured: format!("{low:+.1} dB at the fundamental, {high:+.1} dB high up") })
    });

    // MiniSynth
    const MINI: &str = "MiniSynth";
    add(c, "minisynth-transpose", MINI, "MiniSynth transposes by -12 to +12 semitones", pitches(MINI, &[("Filter cutoff", At(1.0))], "Transpose", &[(At(0.0), -12.0), (At(0.5), 0.0), (At(1.0), 12.0)]));
    add(c, "minisynth-second-pitch", MINI, "MiniSynth's Modifier tunes the second saw of Saw + Saw by -24 to +24 semitones", |_| {
        let strong = |v: f64, n: f64| {
            let a = held(MINI, &[("Waveform", To("Saw + Saw")), ("Modifier", At(v)), ("Filter cutoff", At(1.0))])?;
            Ok::<_, String>(db(partial(middle(&a), a.rate, hz(60.0) * n) / partial(middle(&a), a.rate, hz(60.0) * 3.0)))
        };
        // Two octaves down there is a partial at a quarter of the pitch; two octaves up the fourth is stronger.
        let (down, plain, up) = (strong(0.0, 0.25)?, strong(0.5, 4.0)?, strong(1.0, 4.0)?);
        Ok(Outcome { pass: down > 0.0 && up > plain + 6.0, measured: format!("{down:.1} dB two octaves down, {plain:.1} to {up:.1} dB two octaves up") })
    });
    add(c, "minisynth-pulse-cancels", MINI, "MiniSynth's Pulse cancels itself out with the Modifier at 0 or 100 %", |_| {
        let at = |v| held(MINI, &[("Waveform", To("Pulse")), ("Modifier", At(v))]).map(|a| level(&a, 0.3, 0.8));
        let (none, half, full) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: none < half - 30.0 && full < half - 30.0, measured: format!("{none:.0}, {half:.0} and {full:.0} dB at 0, 50 and 100 %") })
    });
    add(c, "minisynth-poly", MINI, "MiniSynth plays up to 8 notes", voices(MINI, &[("Volume sustain", At(1.0)), ("Filter cutoff", At(0.3)), ("Filter envelope amount", At(0.5))], 11, 8));
    add(c, "minisynth-mono", MINI, "MiniSynth's Mono mode plays one note", one_voice(MINI, &[("Voice mode", To("Mono"))]));
    add(c, "minisynth-supersaw", MINI, "MiniSynth's SuperSaw spreads its saws over the stereo field", |_| {
        let at = |w| held(MINI, &[("Waveform", To(w)), ("Modifier", At(0.5))]).map(|a| alike(&a));
        let (saw, wide) = (at("Saw")?, at("Super saw")?);
        Ok(Outcome { pass: saw > 0.999 && wide < 0.95, measured: format!("sides alike by {saw:.3} for Saw, {wide:.3} for SuperSaw") })
    });
    add(c, "minisynth-spread2", MINI, "MiniSynth's Spread 2 plays the root, the fifth and the octave", |_| {
        let a = held(MINI, &[("Waveform", To("Spread 2")), ("Modifier", At(0.5)), ("Filter cutoff", At(1.0))])?;
        let part = |key: f64| db(partial(middle(&a), a.rate, hz(key)));
        let (root, fifth, octave, other) = (part(60.0), part(67.0), part(72.0), part(64.0));
        Ok(Outcome { pass: (fifth - root).abs() < 9.0 && (octave - root).abs() < 9.0 && other < root - 25.0, measured: format!("{root:.0}, {fifth:.0} and {octave:.0} dB, {other:.0} dB between them") })
    });

    // Groove Machine Synth
    const PLAIN: Settings = &[("Oscillator 2 mix", At(0.0)), ("Unison voices", To("1")), ("Filter cutoff", At(1.0)), ("Oscillator 1 shape", To("Sine"))];
    add(c, "gms-pitch", "GMS", "GMS's PITCH is in semitones", pitches("GMS", PLAIN, "Oscillator 1 pitch", &[(To("-12.00 semitones"), -12.0), (To("7.00 semitones"), 7.0)]));
    add(c, "gms-fine", "GMS", "GMS's FINE is in cents", pitches("GMS", PLAIN, "Oscillator 1 fine pitch", &[(To("0.50 semitones"), 0.5)]));
    add(c, "gms-invert", "GMS", "GMS's INV turns oscillator 2's phase over, so that two equal ones cancel out", |_| {
        let at = |v| held("GMS", &[("Oscillator 2 mix", At(0.5)), ("Unison voices", To("1")), ("Oscillator 2 inverted", At(v))]).map(|a| level(&a, 0.3, 0.8));
        Ok(over(at(0.0)?, at(1.0)?, 30.0, "dB"))
    });
    for (kind, low, high) in [("Low pass", 0.0, -15.0), ("High pass", -15.0, 0.0), ("Band pass", -6.0, -6.0)] {
        add(c, &format!("gms-{}", kind.to_lowercase().replace(' ', "-")), "GMS", &format!("GMS's {kind} filter"), move |_| {
            let base: Settings = &[("Unison voices", To("1")), ("Oscillator 2 mix", At(0.0)), ("Envelope 1 amount", At(0.5)), ("Keyboard to cutoff", At(0.0)), ("Filter resonance", At(0.0))];
            let of = |s: Settings, key: u8, n: f64| {
                let a = Player::instrument("GMS")?.with(&[base, s].concat())?.play(&[press(key, 0.0, 1.0)], 1.0);
                Ok::<_, String>(db(partial(middle(&a), a.rate, hz(f64::from(key)) * n)))
            };
            let set: Settings = &[("Filter type", To(kind)), ("Filter cutoff", At(0.6))];
            let open: Settings = &[("Filter cutoff", At(1.0))];
            let lost = |n| Ok::<_, String>(of(set, 36, n)? - of(open, 36, n)?);
            let (l, h) = (lost(1.0)?, lost(100.0)?);
            let fits = |got: f64, wanted: f64| if wanted == 0.0 { got > -4.0 } else { got < wanted };
            Ok(Outcome { pass: fits(l, low) && fits(h, high), measured: format!("{l:+.1} dB low, {h:+.1} dB high") })
        });
    }
    add(c, "gms-mono", "GMS", "GMS's MONO plays one voice", one_voice("GMS", &[("One voice with slides", At(1.0))]));

    // PoiZone
    const DUO: Settings = &[("Balance of A and B", At(1.0)), ("Oscillator B detune", At(0.0)), ("Cutoff", At(1.0)), ("Volume sustain", At(1.0))];
    add(c, "poizone-pitch-b", "PoiZone", "PoiZone's oscillator B goes from -24 to +24 semitones", pitches("PoiZone", DUO, "Oscillator B pitch", &[(At(0.0), -24.0), (At(0.5), 0.0), (At(1.0), 24.0)]));
    add(c, "poizone-detune-b", "PoiZone", "PoiZone's oscillator B detunes by 0 to 50 cents", pitches("PoiZone", DUO, "Oscillator B detune", &[(At(0.0), 0.0), (At(1.0), 0.5)]));
    add(c, "poizone-fine", "PoiZone", "PoiZone's Micro Tune goes from -100 to +100 cents", pitches("PoiZone", DUO, "Fine tune", &[(At(0.0), -1.0), (At(1.0), 1.0)]));
    add(c, "poizone-noise", "PoiZone", "PoiZone's NOISE goes from the oscillators alone to noise alone", |_| {
        let at = |v| held("PoiZone", &[DUO, &[("Noise", At(v))]].concat()).map(|a| db(partial(middle(&a), a.rate, hz(60.0)) / rms(middle(&a))));
        let (none, full) = (at(0.0)?, at(1.0)?);
        Ok(Outcome { pass: none > -6.0 && full < -15.0, measured: format!("the note {none:.0} dB, then {full:.0} dB of the whole") })
    });
    add(c, "poizone-mono", "PoiZone", "PoiZone's MONO plays one note", one_voice("PoiZone", &[("Mono", At(1.0))]));
    add(c, "poizone-poly", "PoiZone", "PoiZone's POLY sets how many notes sound", voices("PoiZone", &[("Polyphony", To("4")), ("Volume sustain", At(1.0)), ("Cutoff", At(0.4)), ("Envelope amount", At(0.5))], 7, 4));
    add(c, "poizone-arpeggio", "PoiZone", "PoiZone's arpeggiator plays the held notes from the lowest up, from the highest down, or up and down", |_| {
        let at = |mode| arpeggio("PoiZone", &[DUO, &[("Volume release", At(0.0)), ("Arpeggiator", To(mode)), ("Arpeggiator step", To("1/8"))]].concat(), 0.25, 7);
        let got = [at("Up")?, at("Down")?, at("Up/Down")?];
        let wanted = [[0., 4., 7., 0., 4., 7., 0.], [7., 4., 0., 7., 4., 0., 7.], [0., 4., 7., 4., 0., 4., 7.]];
        Ok(Outcome { pass: got.iter().zip(&wanted).all(|(g, w)| g == w), measured: format!("semitones: {got:?}") })
    });

    // Sawer
    const SAW: Settings = &[("Cutoff", At(1.0)), ("Volume sustain", At(1.0)), ("Sub level", At(0.0))];
    add(c, "sawer-transpose", "Sawer", "Sawer's TRANSP is in semitones", pitches("Sawer", SAW, "Transpose", &[(To("-12"), -12.0), (To("5"), 5.0)]));
    add(c, "sawer-fine", "Sawer", "Sawer's FINE goes from -100 to +100 cents", pitches("Sawer", SAW, "Fine tune", &[(At(0.0), -1.0), (At(1.0), 1.0)]));
    add(c, "sawer-sub-octaves", "Sawer", "Sawer's sub oscillator plays two octaves down to two octaves up", |_| {
        let at = |octave, n: f64| {
            let set: Settings = &[("Cutoff", At(1.0)), ("Volume sustain", At(1.0)), ("Sub level", At(1.0)), ("Sub octave", To(octave)), ("Sub square", At(1.0))];
            let (with, without) = (held("Sawer", set)?, held("Sawer", SAW)?);
            Ok::<_, String>(db(partial(middle(&with), RATE, hz(60.0) * n) / partial(middle(&without), RATE, hz(60.0) * n).max(1e-6)))
        };
        let (down, up) = (at("-2", 0.25)?, at("2", 4.0)?);
        Ok(Outcome { pass: down > 20.0 && up > 3.0, measured: format!("{down:.0} dB more two octaves down, {up:.0} dB two octaves up") })
    });
    for (mode, wanted) in [("LP 12", 12.0), ("LP 24", 24.0)] {
        add(c, &format!("sawer-{}", mode.to_lowercase().replace(' ', "-")), "Sawer", &format!("Sawer's {mode} filter falls {wanted} dB per octave"), move |_| {
            let base: Settings = &[("Filter mode", To(mode)), ("Resonance", At(0.0)), ("Key to cutoff", At(0.0)), ("Envelope amount", At(0.5)), ("Sub level", At(0.0)), ("Volume sustain", At(1.0))];
            let fall = slope("Sawer", &[base, &[("Cutoff", At(1.0))]].concat(), &[base, &[("Cutoff", At(0.35))]].concat())?;
            Ok(near(fall, wanted, 3.0, "dB per octave"))
        });
    }
    add(c, "sawer-mono", "Sawer", "Sawer's MONO plays one note", one_voice("Sawer", &[("Mono", At(1.0))]));
    add(c, "sawer-poly", "Sawer", "Sawer's POLYPHONY sets how many notes sound", voices("Sawer", &[("Polyphony", To("4")), ("Volume sustain", At(1.0)), ("Cutoff", At(0.4)), ("Envelope amount", At(0.5)), ("Sub level", At(0.0))], 7, 4));
    add(c, "sawer-octaver", "Sawer", "Sawer's OCT moves every second unison voice up an octave", |_| {
        let at = |v| held("Sawer", &[SAW, &[("Unison voices", To("2")), ("Unison detune", At(0.0)), ("Unison panning", At(1.0)), ("Every other unison voice an octave up", At(v))]].concat()).and_then(|a| {
                // Each side holds one of the two voices.
                let of = |x| fundamental(x, a.rate).ok_or("no pitch heard".to_string());
                Ok(12.0 * (of(a.left_between(0.3, 0.8))? / of(a.right_between(0.3, 0.8))?).log2().abs())
            });
        Ok(all_near(&[at(0.0)?, at(1.0)?], &[0.0, 12.0], 0.05, "semitones between two voices"))
    });
    add(c, "sawer-arpeggio", "Sawer", "Sawer's arpeggiator repeats the pattern over 1 to 4 octaves", |_| {
        let got = arpeggio("Sawer", &[SAW, &[("Volume release", At(0.0)), ("Arpeggiator", At(1.0)), ("Arpeggiator step", To("1/8")), ("Arpeggiator octaves", To("2"))]].concat(), 0.25, 7)?;
        Ok(Outcome { pass: got == [0., 4., 7., 12., 16., 19., 0.], measured: format!("semitones: {got:?}") })
    });

    // Transistor Bass
    const ACID: Settings = &[("Resonance", At(0.0)), ("Decay", At(1.0)), ("Cutoff", At(0.8))];
    add(c, "transistor-bass-tuning", "Transistor Bass", "Transistor Bass tunes from an octave down to an octave up", pitches("Transistor Bass", ACID, "Tuning", &[(At(0.0), -12.0), (At(0.5), 0.0), (At(1.0), 12.0)]));
    add(c, "transistor-bass-mono", "Transistor Bass", "Transistor Bass slides to a note that overlaps the last one", |_| {
        let p = Player::instrument("Transistor Bass")?.with(ACID)?;
        let end = |second: f64| {
            let a = p.play(&[press(48, 0.0, 0.5), press(60, second, 1.2)], 1.2);
            // Where the pitch is just after the second key.
            a.frequency(second + 0.004, second + 0.04).map(|f| 12.0 * (f / hz(60.0)).log2()).ok_or("no pitch heard".to_string())
        };
        let (apart, tied) = (end(0.6)?, end(0.4)?);
        Ok(Outcome { pass: apart.abs() < 0.5 && tied < -0.5, measured: format!("{apart:.1} semitones off after a gap, {tied:.1} when tied") })
    });
    add(c, "transistor-bass-accent", "Transistor Bass", "Transistor Bass accents notes of MIDI velocity 100 and over", |_| {
        let p = Player::instrument("Transistor Bass")?.with(&[("Accent", At(1.0)), ("Cutoff", At(0.3))])?;
        let at = |v: f32| level(&p.play(&[Press { velocity: v / 127.0, ..press(48, 0.0, 0.3) }], 0.5), 0.0, 0.3);
        let (soft, below, accent) = (at(40.0), at(98.0), at(101.0));
        Ok(Outcome { pass: accent - below > 1.0, measured: format!("{soft:.1} dB at 40, {below:.1} dB at 98, {accent:.1} dB at 101") })
    });

    // Toxic Biohazard
    add(c, "toxic-fm-voices", "Toxic Biohazard", "Toxic Biohazard plays up to 32 notes", voices("Toxic Biohazard", &[("Polyphony", To("32")), ("Oscillator 2 on", At(0.0)), ("Cutoff", At(1.0))], 34, 32));
    add(c, "toxic-unison", "Toxic Biohazard", "Toxic Biohazard's unison of up to 8 voices spreads over the stereo field", |_| {
        let at = |v| held("Toxic Biohazard", &[("Unison voices", To(v)), ("Unison panning", At(1.0)), ("Unison detune", At(0.5))]).map(|a| alike(&a));
        let (one, eight) = (at("1")?, at("8")?);
        Ok(Outcome { pass: one > 0.999 && eight < 0.95, measured: format!("sides alike by {one:.3}, then {eight:.3}") })
    });

    // Harmless
    add(c, "harmless-pitch", "Harmless", "Harmless's pitch goes from -24 to +24 semitones", pitches("Harmless", &[("Unison order", At(0.0)), ("Filter frequency", At(1.0))], "Pitch", &[(At(0.0), -24.0), (At(0.5), 0.0), (At(1.0), 24.0)]));
    add(c, "harmless-sub", "Harmless", "Harmless's first sub harmonic is an octave below the note, the third and fourth are its harmonics", |_| {
        let at = |name, n: f64| {
            let of = |v| held("Harmless", &[(name, At(v))]).map(|a| partial(middle(&a), a.rate, hz(48.0) * n));
            Ok::<_, String>(db(of(1.0)? / of(0.0)?.max(1e-6)))
        };
        let (one, three) = (at("Sub harmonic 1", 1.0)?, at("Sub harmonic 3", 3.0)?);
        Ok(Outcome { pass: one > 20.0 && three > 20.0, measured: format!("{one:.0} dB more at half the pitch, {three:.0} dB at three halves") })
    });
    add(c, "harmless-mask", "Harmless", "Harmless's harmonic mask cuts the harmonics whose sliders are down, and repeats every 12", |_| {
        // The sliders start with the even harmonics down.
        let of = |v, n: f64| held("Harmless", &[("Harmonic mask mix", At(v)), ("Filter frequency", At(1.0)), ("Low harmonics protection", At(0.0))]).map(|a| db(partial(middle(&a), a.rate, hz(60.0) * n)));
        let cut = |n| Ok::<_, String>(of(1.0, n)? - of(0.0, n)?);
        let (three, four, fourteen, fifteen) = (cut(3.0)?, cut(4.0)?, cut(14.0)?, cut(15.0)?);
        Ok(Outcome { pass: three > -1.0 && fifteen > -1.0 && four < -20.0 && fourteen < -20.0, measured: format!("harmonics 3, 4, 14, 15: {three:+.0}, {four:+.0}, {fourteen:+.0}, {fifteen:+.0} dB") })
    });
    add(c, "harmless-legato", "Harmless", "Harmless's legato plays one note", one_voice("Harmless", &[("Legato", At(1.0))]));

    // Harmor
    add(c, "harmor-sub", "Harmor", "Harmor's first sub harmonic is always an octave below the note", |_| {
        let of = |v| held("Harmor", &[("Part A sub partial an octave down", At(v))]).map(|a| partial(middle(&a), a.rate, hz(48.0)));
        let more = db(of(1.0)? / of(0.0)?.max(1e-6));
        Ok(Outcome { pass: more > 20.0, measured: format!("{more:.0} dB more at half the pitch") })
    });
    add(c, "harmor-saw", "Harmor", "Harmor's default timbre is a saw: each partial's level is 1 over its number", |_| {
        let a = held("Harmor", &[("Part A filter 1 kind", To("Off")), ("Part A unison voices", To("1"))])?;
        let of = |n: f64| db(partial(middle(&a), a.rate, hz(60.0) * n));
        Ok(all_near(&[of(2.0) - of(1.0), of(4.0) - of(1.0), of(8.0) - of(1.0)], &[-6.02, -12.04, -18.06], 0.5, "dB"))
    });
    add(c, "harmor-legato", "Harmor", "Harmor's legato plays one note", one_voice("Harmor", &[("Slides", To("Legato"))]));

    // Sakura
    add(c, "sakura-transpose", "Sakura", "Sakura transposes by up to 3 octaves", |_| {
        let p = |t| {
            let a = held("Sakura", &[("Transpose", To(t)), ("Reverb", At(0.0)), ("Click to noise", At(0.0)), ("String 2 detune", At(0.5))])?;
            semitones(&a)
        };
        Ok(all_near(&[p("-12")?, p("0")?, p("12")?], &[-12.0, 0.0, 12.0], 0.2, "semitones"))
    });
    add(c, "sakura-tune", "Sakura", "Sakura's Tune goes from -50 to +50 cents", |_| {
        let p = |v| semitones(&held("Sakura", &[("Tune", At(v)), ("Reverb", At(0.0)), ("Click to noise", At(0.0)), ("String 2 detune", At(0.5))])?);
        let centre = p(0.5)?;
        Ok(all_near(&[p(0.0)? - centre, p(1.0)? - centre], &[-0.5, 0.5], 0.06, "semitones"))
    });

    // Morphine
    add(c, "morphine-poly", "Morphine", "Morphine's POLY goes down to one note", one_voice("Morphine", &[("Polyphony", To("1")), ("Reverb", At(0.0)), ("Generator A spectrum", To("Sine"))]));

    // Kepler and Kepler Exo
    for (name, page) in [("Kepler", "Kepler"), ("Kepler Exo", "Kepler Exo")] {
        let id = page.to_lowercase().replace(' ', "-");
        let base: Settings = if name == "Kepler" { &[("Chorus", At(0.0)), ("Cutoff", At(1.0))] } else { &[("DCO 2 level", At(0.0)), ("Cutoff", At(1.0))] };
        add(c, &format!("{id}-octave"), page, &format!("{name}'s Octave transposes by -1, 0 or +1 octave"), pitches(name, base, "Octave", &[(To("-1"), -12.0), (To("0"), 0.0), (To("+1"), 12.0)]));
        add(c, &format!("{id}-sub"), page, &format!("{name}'s sub is a square wave an octave below"), move |_| {
            let sub = if name == "Kepler" { "Sub wave" } else { "DCO 1 sub" };
            let of = |v| held(name, &[base, &[(sub, At(v))]].concat()).map(|a| partial(middle(&a), a.rate, hz(48.0)));
            let more = db(of(1.0)? / of(0.0)?.max(1e-6));
            Ok(Outcome { pass: more > 20.0, measured: format!("{more:.0} dB more at half the pitch") })
        });
        add(c, &format!("{id}-square"), page, &format!("{name}'s pulse at 50 % is a square wave"), move |_| {
            let set: Settings = if name == "Kepler" {
                &[("Pulse wave", At(1.0)), ("Saw wave", At(0.0)), ("Pulse width source", To("Man"))]
            } else {
                &[("DCO 1 pulse", At(1.0)), ("DCO 1 saw", At(0.0)), ("DCO 1 pulse width source", To("Man"))]
            };
            let width = if name == "Kepler" { "Pulse width" } else { "DCO 1 pulse width" };
            let of = |v| held(name, &[base, set, &[(width, At(v))]].concat()).map(|a| db(partial(middle(&a), a.rate, hz(72.0)) / partial(middle(&a), a.rate, hz(60.0))));
            let (square, narrow) = (of(0.5)?, of(0.9)?);
            Ok(Outcome { pass: square < -30.0 && narrow > -12.0, measured: format!("second harmonic {square:.0} dB at 50 %, {narrow:.0} dB at 90 %") })
        });
    }
    for (slope_name, wanted) in [("6 dB", 6.0), ("24 dB", 24.0)] {
        add(c, &format!("kepler-exo-{}", slope_name.replace(' ', "-").to_lowercase()), "Kepler Exo", &format!("Kepler Exo's filter falls {wanted} dB per octave at the {slope_name} setting"), move |_| {
            let base: Settings = &[("DCO 2 level", At(0.0)), ("Slope", To(slope_name)), ("Resonance", At(0.0)), ("Envelope 1 to cutoff", At(0.0)), ("Key to cutoff", At(0.0))];
            Ok(near(slope("Kepler Exo", &[base, &[("Cutoff", At(1.0))]].concat(), &[base, &[("Cutoff", At(0.4))]].concat())?, wanted, 3.0, "dB per octave"))
        });
    }
    add(c, "kepler-exo-mono", "Kepler Exo", "Kepler Exo's Mono modes play one note", one_voice("Kepler Exo", &[("Play mode", To("Mono 1"))]));

    // Autogun
    add(c, "autogun-volume", "Autogun", "Autogun's volume goes from 0 to 200 %", |_| {
        let at = |v| Ok::<_, String>(rms(&held("Autogun", &[("Volume", At(v)), ("Magic dust", At(0.0))])?.left));
        let (none, one, two) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: none < 1e-6 && (two / one - 2.0).abs() < 0.05, measured: format!("silent at 0, 200 % is {:.2} times 100 %", two / one) })
    });
}

fn drums(c: &mut Vec<Check>) {
    // Fruit Kick
    add(c, "kick-sweep", "Fruit Kick", "Fruit Kick's sine starts at MAX and falls to MIN within DEC", |_| {
        let p = Player::instrument("Fruity Kick")?.with(&[("Start frequency", To("24.00 semitones")), ("End frequency", To("0.00 semitones")), ("Volume decay", At(1.0)), ("Click", At(0.0)), ("Sweep time", At(0.4))])?;
        let a = p.play(&[press(C5, 0.0, 2.0)], 1.0);
        let end = a.frequency(0.7, 0.95).ok_or("no pitch heard")?;
        let start = a.frequency(0.0, 0.03).ok_or("no pitch heard")?;
        Ok(Outcome { pass: start > end * 1.5, measured: format!("{start:.0} Hz at first, {end:.0} Hz at the end") })
    });
    add(c, "kick-decay", "Fruit Kick", "Fruit Kick's A. DEC sets how long it sounds", longer("Fruity Kick", &[("Volume decay", At(0.2))], &[("Volume decay", At(0.6))]));
    add(c, "kick-distort", "Fruit Kick", "Fruit Kick's DIST clips the sine", brighter("Fruity Kick", &[("Distortion", At(0.0)), ("Click", At(0.0))], &[("Distortion", At(1.0)), ("Click", At(0.0))]));

    // BassDrum
    add(c, "bassdrum-duration", "BassDrum", "BassDrum sounds for its duration, also when the note is let go before", |_| {
        let p = Player::instrument("BassDrum")?.with(&[("Duration", At(0.6))])?;
        let long = p.play(&[press(C5, 0.0, 2.0)], 2.0);
        let short = p.play(&[press(C5, 0.0, 0.03)], 2.0);
        let (l, s) = (level(&long, 0.1, 0.3), level(&short, 0.1, 0.3));
        Ok(Outcome { pass: l > -60.0 && (l - s).abs() < 1.0, measured: format!("{l:.1} dB held, {s:.1} dB let go") })
    });
    add(c, "bassdrum-level", "BassDrum", "BassDrum's output level trims by -20 to +20 dB", |_| {
        let at = |v| Ok::<_, String>(db(peak(&Player::instrument("BassDrum")?.with(&[("Output level (20 dB)", At(v))])?.play(&[press(C5, 0.0, 1.0)], 1.0).left)));
        let (down, mid, up) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(all_near(&[down - mid, up - mid], &[-20.0, 20.0], 0.5, "dB"))
    });
    add(c, "bassdrum-base", "BassDrum", "BassDrum's main oscillator slides from PEAK to BASE", |_| {
        let a = Player::instrument("BassDrum")?
            .with(&[("Duration", At(1.0)), ("Slave base", At(0.5)), ("Slave peak", At(0.5)), ("Slave slide", At(0.5)), ("Click level", At(0.0)), ("Sub-bass", At(0.0)), ("Drive", At(0.0)), ("Sample mix", At(0.0))])?
            .play(&[press(C5, 0.0, 2.0)], 1.0);
        let (first, last) = (a.frequency(0.0, 0.02).unwrap_or(f64::NAN), a.frequency(0.4, 0.9).ok_or("no pitch heard")?);
        Ok(Outcome { pass: !(first <= last * 1.5) && (35.0..75.0).contains(&last), measured: format!("{first:.0} Hz at first, {last:.0} Hz at the end") })
    });

    // Drumpad and Drumaxx
    add(c, "drumpad-retrigger", "Drumpad", "Drumpad's mid Retrig strikes up to three more times, as a clap does", |_| {
        let at = |v| Ok::<_, String>(level(&Player::instrument("Drumpad")?.with(&[("Mid strokes after the first", At(v)), ("Mid level's move after the stroke", At(1.0)), ("Mallet noise", At(1.0)), ("Membrane decay", At(0.3))])?.play(&[press(C5, 0.0, 0.5)], 0.5), 0.02, 0.2));
        Ok(over(at(1.0)?, at(0.0)?, 1.0, "dB after the first stroke"))
    });
    add(c, "drumpad-pitch", "Drumpad", "Drumpad's Pitch tunes the drum", |_| {
        let at = |v| {
            let a = Player::instrument("Drumpad")?.with(&[("Pitch", At(v)), ("Mallet noise", At(0.0)), ("Sweep level", At(0.0))])?.play(&[press(C5, 0.0, 1.0)], 1.0);
            Ok::<_, String>(brightness(a.left_between(0.05, 0.5), a.rate))
        };
        let (low, high) = (at(0.25)?, at(0.75)?);
        Ok(Outcome { pass: high > low * 1.4, measured: format!("{low:.0} Hz, then {high:.0} Hz") })
    });
    add(c, "drumpad-velocity", "Drumpad", "Drumpad's velocity moves a chosen setting from its own value to the target's", |_| {
        let p = Player::instrument("Drumpad")?.with(&[("Velocity target 1", To("Mallet amplitude")), ("Velocity target 1 at full velocity", At(1.0)), ("Mallet amplitude", At(0.1))])?;
        let at = |velocity| level(&p.play(&[Press { velocity, ..press(C5, 0.0, 0.5) }], 0.5), 0.0, 0.3);
        Ok(over(at(1.0), at(0.2), 6.0, "dB"))
    });
    add(c, "drumaxx-pads", "Drumaxx", "Drumaxx has 16 pads, each on a key of its own", |_| {
        let p = Player::instrument("Drumaxx")?;
        let sounding = (36..52).filter(|&key| level(&p.play(&[press(key, 0.0, 0.3)], 0.4), 0.0, 0.3) > -50.0).count();
        Ok(Outcome { pass: sounding == 16, measured: format!("{sounding} of the 16 keys sound") })
    });
    add(c, "drumaxx-cut", "Drumaxx", "Drumaxx's pads of one cut group cut each other", |_| {
        let at = |group| {
            let p = Player::instrument("Drumaxx")?.with(&[("Pad 1 cut group (0: none)", To(group)), ("Pad 2 cut group (0: none)", To(group)), ("Pad 1 membrane decay", At(1.0)), ("Pad 2 volume", At(0.0))])?;
            Ok::<_, String>(level(&p.play(&[press(36, 0.0, 1.0), press(37, 0.1, 1.0)], 0.6), 0.15, 0.4))
        };
        Ok(over(at("0")?, at("1")?, 20.0, "dB of the first pad"))
    });

    // DrumSynth Live
    const SYNTH: &str = "Fruity DrumSynth Live";
    add(c, "drumsynth-patches", SYNTH, "DrumSynth Live has 120 patches, each on a key from C0 to B9", |_| {
        let p = Player::instrument(SYNTH)?;
        // Keys alike in their stroke, their ring and their brightness play the same patch; noise makes no two strokes
        // quite equal.
        let mut patches: Vec<[f64; 3]> = Vec::new();
        let mut again = Vec::new();
        for key in 0..120 {
            let a = p.play(&[press(key, 0.0, 0.5)], 0.6);
            let heard = [level(&a, 0.0, 0.1), level(&a, 0.1, 0.6), 12.0 * brightness(&a.left, a.rate).log2()];
            if heard[0] > -60.0 && !patches.iter().any(|p| p.iter().zip(&heard).all(|(a, b)| (a - b).abs() < 1.0)) {
                patches.push(heard);
            } else {
                again.push(key);
            }
        }
        Ok(Outcome { pass: patches.len() == 120, measured: format!("{} different sounds on 120 keys (no new one on keys {again:?})", patches.len()) })
    });
    add(c, "drumsynth-mono", SYNTH, "DrumSynth Live's Mono patch cuts itself, a Poly one does not", |_| {
        let at = |mode| {
            let p = Player::instrument(SYNTH)?.with(&[("Kick voices", To(mode)), ("Kick decay", At(0.8)), ("Kick sweep", At(0.5)), ("Kick click", At(0.0))])?;
            let twice = p.play(&[press(36, 0.0, 0.1), press(36, 0.2, 0.3)], 0.6);
            let once = p.play(&[press(36, 0.2, 0.3)], 0.6);
            // What the first stroke still adds after the second.
            let rest: Vec<f32> = twice.left_between(0.3, 0.6).iter().zip(once.left_between(0.3, 0.6)).map(|(a, b)| a - b).collect();
            Ok::<_, String>(db(rms(&rest)))
        };
        Ok(over(at("Poly")?, at("Mono")?, 20.0, "dB of the first stroke"))
    });
    add(c, "drumsynth-count", SYNTH, "DrumSynth Live's COUNT strikes again, RATE apart", |_| {
        let at = |n| {
            let p = Player::instrument(SYNTH)?.with(&[("Kick triggers", To(n)), ("Kick trigger spacing", At(1.0)), ("Kick trigger decay", At(0.05)), ("Kick decay", At(0.1)), ("Kick release", At(1.0))])?;
            let a = p.play(&[press(36, 0.0, 2.0)], 2.0);
            Ok::<_, String>(a.onsets(peak(&a.left) as f32 / 4.0, 0.02).len())
        };
        let (one, four) = (at("1")?, at("4")?);
        Ok(Outcome { pass: one == 1 && four == 4, measured: format!("{one} and {four} strokes at 1 and 4") })
    });
    add(c, "drumsynth-tone", SYNTH, "DrumSynth Live's TONE is a low pass to the left and a high pass to the right", |_| {
        let at = |v| Ok::<_, String>(brightness(&Player::instrument(SYNTH)?.with(&[("Snare tone filter", At(v))])?.play(&[press(38, 0.0, 0.3)], 0.3).left, RATE));
        let (low, mid, high) = (at(0.0)?, at(0.5)?, at(1.0)?);
        Ok(Outcome { pass: low < mid * 0.8 && high > mid * 1.05, measured: format!("{low:.0}, {mid:.0} and {high:.0} Hz") })
    });
}

fn samples(c: &mut Vec<Check>) {
    /// A tone that rises from 400 Hz to 1200 Hz in two seconds: its pitch tells the place in the sample.
    fn rise(lab: &Lab) -> Result<String, String> {
        lab.sample("rise", 88200, |t| {
            let v = ((400.0 * t + 200.0 * t * t) * std::f64::consts::TAU).sin() as f32 * 0.5;
            (v, v)
        })
    }
    /// The place in the sample at `at` seconds of the sound, in seconds, by its pitch when played at its own speed.
    fn place(a: &Audio, at: f64) -> Result<f64, String> {
        Ok((a.frequency(at - 0.02, at + 0.02).ok_or("no pitch heard")? - 400.0) / 400.0)
    }

    // Fruity Granulizer
    const GRAIN: &str = "Fruity Granulizer";
    add(c, "granulizer-normal", GRAIN, "Fruity Granulizer plays at normal speed with grain and wave spacing at 100 %", |lab| {
        let a = Player::with_file(GRAIN, &rise(lab)?)?.with(&[("Loop", At(0.0))])?.play(&[press(C5, 0.0, 2.0)], 2.0);
        Ok(all_near(&[place(&a, 0.5)?, place(&a, 1.0)?, place(&a, 1.5)?], &[0.5, 1.0, 1.5], 0.08, "s into the sample"))
    });
    add(c, "granulizer-half", GRAIN, "Fruity Granulizer at 50 % wave spacing takes twice as long and keeps the pitch", |lab| {
        let tone = lab.sine(600.0, 2.0)?;
        let half: Settings = &[("Wave spacing", At(0.5 + 0.5 * 1.5 / 9.0)), ("Loop", At(0.0))];
        let a = Player::with_file(GRAIN, &rise(lab)?)?.with(half)?.play(&[press(C5, 0.0, 3.0)], 3.0);
        let b = Player::with_file(GRAIN, &tone)?.with(half)?.play(&[press(C5, 0.0, 3.0)], 3.0);
        let (at, part) = (place(&a, 2.0)?, b.left_between(0.5, 1.5));
        // The grains' seams spread the tone a little.
        let pitch = (480..=750).map(|f| partial(part, b.rate, f64::from(f)).powi(2)).sum::<f64>().sqrt() / rms(part);
        Ok(Outcome { pass: (at - 1.0).abs() < 0.12 && pitch > 0.7, measured: format!("{at:.2} s into the sample after 2 s, {:.0} dB of a 600 Hz tone kept", db(pitch)) })
    });
    add(c, "granulizer-start-key", GRAIN, "Fruity Granulizer's Key to percent starts at the middle of the sample on C6", |lab| {
        let a = Player::with_file(GRAIN, &rise(lab)?)?.with(&[("Key to", To("Percent"))])?.play(&[press(72, 0.0, 0.5)], 0.5);
        Ok(near(place(&a, 0.05)?, 1.05, 0.1, "s into the sample"))
    });

    // BeepMap
    /// A picture of one colour as a bitmap file.
    fn picture(lab: &Lab, name: &str, colour: [u8; 3]) -> Result<String, String> {
        let (w, h) = (32i32, 32i32);
        let mut b = b"BM".to_vec();
        for v in [54 + w * h * 3, 0, 54, 40, w, h] {
            b.extend(v.to_le_bytes());
        }
        b.extend([1, 0, 24, 0]);
        b.extend([0; 24]);
        for _ in 0..w * h {
            b.extend([colour[2], colour[1], colour[0]]);
        }
        lab.file(&format!("{name}.bmp"), &b)
    }
    add(c, "beepmap-colours", "BeepMap", "BeepMap plays red on the left, green on the right and yellow on both", |lab| {
        let at = |name, colour| {
            let a = Player::with_file("BeepMap", &picture(lab, name, colour)?)?.play(&[press(C5, 0.0, 1.0)], 1.0);
            Ok::<_, String>(db(rms(&a.left).max(1e-6) / rms(&a.right).max(1e-6)))
        };
        let (red, green, yellow) = (at("red", [255, 0, 0])?, at("green", [0, 255, 0])?, at("yellow", [255, 255, 0])?);
        Ok(Outcome { pass: red > 40.0 && green < -40.0 && yellow.abs() < 1.0, measured: format!("left over right: {red:+.0}, {green:+.0} and {yellow:+.1} dB") })
    });
    add(c, "beepmap-loop", "BeepMap", "BeepMap plays the picture once unless Loop is on", |lab| {
        let at = |v| {
            let a = Player::with_file("BeepMap", &picture(lab, "yellow", [255, 255, 0])?)?.with(&[("Loop", At(v)), ("Length of a pixel", At(0.3))])?.play(&[press(C5, 0.0, 6.0)], 6.0);
            Ok::<_, String>(level(&a, 5.0, 5.9))
        };
        Ok(over(at(1.0)?, at(0.0)?, 40.0, "dB at the end"))
    });

    // DirectWave
    add(c, "directwave-tune", "DirectWave", "DirectWave plays a sample at its own pitch on its root key and follows the keys", |lab| {
        let tone = lab.sine(500.0, 3.0)?;
        let p = Player::with_file("DirectWave", &tone)?;
        let of = |key| {
            let a = p.play(&[press(key, 0.0, 1.0)], 1.0);
            fundamental(middle(&a), a.rate).ok_or("no pitch heard".to_string())
        };
        Ok(all_near(&[of(60)?, of(72)?, of(48)?], &[500.0, 1000.0, 250.0], 1.0, "Hz"))
    });
    add(c, "directwave-reverse", "DirectWave", "DirectWave's Reverse plays the sample from its end", |lab| {
        let a = Player::with_file("DirectWave", &rise(lab)?)?.with(&[("Reverse", At(1.0))])?.play(&[press(C5, 0.0, 1.5)], 1.5);
        Ok(all_near(&[place(&a, 0.5)?, place(&a, 1.0)?], &[1.5, 1.0], 0.05, "s into the sample"))
    });

    // Wave Traveller
    add(c, "wave-traveller-path", "Wave Traveller", "Wave Traveller's keys each play a path of their own through the sample", |lab| {
        let p = Player::with_file("Wave Traveller", &rise(lab)?)?;
        let (one, two) = (p.play(&[press(60, 0.0, 1.0)], 1.0), p.play(&[press(61, 0.0, 1.0)], 1.0));
        let differs = one.left.iter().zip(&two.left).map(|(a, b)| a - b).collect::<Vec<f32>>();
        let (sound, apart) = (db(rms(&one.left)), db(rms(&differs) / rms(&one.left)));
        Ok(Outcome { pass: sound > -40.0 && apart > -6.0, measured: format!("{sound:.0} dB, the next key's differs by {apart:+.0} dB") })
    });

    // Slicex
    add(c, "slicex-slices", "Slicex", "Slicex plays the slices of a loop on keys next to each other", |lab| {
        // Four strokes of a rising pitch, half a second apart.
        let beat = lab.sample("four-strokes", 88200, |t| {
            let v = ((400.0 + 200.0 * (t / 0.5).floor()) * t * std::f64::consts::TAU).sin() * (-(t % 0.5) * 6.0).exp() * 0.8;
            (v as f32, v as f32)
        })?;
        let p = Player::with_file("Slicex", &beat)?.with(&[("Slices", At(1.0)), ("Equal parts", To("4"))])?;
        let got = (0..4).map(|i| p.play(&[press(60 + i, 0.0, 0.4)], 0.5).frequency(0.05, 0.3).ok_or("no pitch heard".to_string())).collect::<Result<Vec<_>, _>>()?;
        Ok(all_near(&got, &[400.0, 600.0, 800.0, 1000.0], 5.0, "Hz"))
    });

    // Fruity Slicer 2
    const SLICER: &str = "Fruity Slicer 2";
    fn cut(lab: &Lab, settings: Settings) -> Result<Player, String> {
        // Four tones of half a second, a beat each at 120 BPM.
        let beat = lab.sample("four-tones", 88200, |t| {
            let v = ((400.0 + 200.0 * (t / 0.5).floor()) * t * std::f64::consts::TAU).sin() * 0.5;
            (v as f32, v as f32)
        })?;
        Player::with_file(SLICER, &beat)?.with(&[("Slicing", To("Beat")), ("The loop's tempo (0: found)", To("120.0")), ("Time stretch", To("None"))])?.with(settings)
    }
    fn hz(a: &Audio, from: f64, to: f64) -> Result<f64, String> {
        a.frequency(from, to).ok_or("no pitch heard".into())
    }
    add(c, "slicer2-slices", SLICER, "Fruity Slicer 2 maps the slices from first to last to keys from low to high", |lab| {
        let p = cut(lab, &[])?;
        let got = (0..4).map(|i| hz(&p.play(&[press(60 + i, 0.0, 0.45)], 0.5), 0.05, 0.4)).collect::<Result<Vec<_>, _>>()?;
        Ok(all_near(&got, &[400.0, 600.0, 800.0, 1000.0], 5.0, "Hz"))
    });
    add(c, "slicer2-to-end", SLICER, "Fruity Slicer 2 plays the selected slice alone, or on to the end of the sample with Play to end", |lab| {
        let of = |on| Ok::<_, String>(cut(lab, &[("Slice 1 play to end", At(on))])?.play(&[press(60, 0.0, 1.9)], 2.0));
        let (alone, all) = (of(0.0)?, of(1.0)?);
        let (after, next) = (level(&alone, 0.6, 0.9), hz(&all, 0.6, 0.9)?);
        Ok(Outcome { pass: after < -60.0 && (next - 600.0).abs() < 5.0, measured: format!("{after:.0} dB after the slice; then the next slice, {next:.0} Hz") })
    });
    add(c, "slicer2-hold", SLICER, "Fruity Slicer 2's Hold plays the slice to its end after the note", |lab| {
        let of = |on| Ok::<_, String>(level(&cut(lab, &[("Slice 1 hold", At(on)), ("Slice 1 release", At(0.0))])?.play(&[press(60, 0.0, 0.1)], 0.5), 0.2, 0.4));
        Ok(over(of(1.0)?, of(0.0)?, 40.0, "dB after the note"))
    });
    add(c, "slicer2-reverse", SLICER, "Fruity Slicer 2's Reverse plays a slice from its end to its start", |lab| {
        let of = |on| {
            let a = cut(lab, &[("Slicing", To("None")), ("Slice 1 reverse", At(on))])?.play(&[press(60, 0.0, 1.9)], 2.0);
            Ok::<_, String>([hz(&a, 0.1, 0.4)?, hz(&a, 1.6, 1.85)?])
        };
        Ok(all_near(&[of(0.0)?, of(1.0)?].concat(), &[400.0, 1000.0, 1000.0, 400.0], 5.0, "Hz"))
    });
    add(c, "slicer2-chromatic", SLICER, "Fruity Slicer 2's Chromatic plays the selected slice up the keys", |lab| {
        let p = cut(lab, &[("One slice on all keys", At(1.0)), ("Time stretch", To("Resample"))])?;
        let at = |key| hz(&p.play(&[press(key, 0.0, 0.2)], 0.25), 0.03, 0.18);
        Ok(near(12.0 * (at(72)? / at(60)?).log2(), 12.0, 0.1, "semitones up an octave of keys"))
    });
    add(c, "slicer2-stretch", SLICER, "Fruity Slicer 2 transposes with Resample by changing the length, with Stretch by keeping it", |lab| {
        let of = |how| {
            let a = cut(lab, &[("Time stretch", To(how)), ("Slice 1 transpose", At(1.0)), ("Slice 1 release", At(0.0))])?.play(&[press(60, 0.0, 0.9)], 1.0);
            let end = (0..100).rev().map(|i| f64::from(i) / 100.0).find(|&t| level(&a, t, t + 0.01) > -40.0).unwrap_or(0.0);
            Ok::<_, String>((hz(&a, 0.02, 0.1)?, end))
        };
        let (resample, stretch) = (of("Resample")?, of("Stretch")?);
        let pass = (resample.0 / 1600.0 - 1.0).abs() < 0.02 && (stretch.0 / 1600.0 - 1.0).abs() < 0.03 && resample.1 < 0.2 && (0.4..0.6).contains(&stretch.1);
        Ok(Outcome { pass, measured: format!("400 Hz two octaves up: {:.0} Hz for {:.2} s, {:.0} Hz for {:.2} s", resample.0, resample.1, stretch.0, stretch.1) })
    });
    add(c, "slicer2-filter", SLICER, "Fruity Slicer 2's LP12 and HP12 filters fall 12 dB per octave", |lab| {
        // Slices 1 and 3 are an octave apart. The cutoff is far from both.
        let of = |kind, place| {
            let set = |n: u32| [(format!("Slice {n} filter"), To(kind)), (format!("Slice {n} cutoff"), At(place)), (format!("Slice {n} resonance"), At(0.0))];
            let all: Vec<_> = [set(1), set(3)].concat();
            let p = cut(lab, &all.iter().map(|(n, v)| (n.as_str(), *v)).collect::<Vec<_>>())?;
            let at = |key| level(&p.play(&[press(key, 0.0, 0.45)], 0.5), 0.2, 0.4);
            Ok::<_, String>(at(62) - at(60))
        };
        Ok(all_near(&[of("LP12", 0.15)?, of("HP12", 0.85)?], &[-12.0, 12.0], 1.5, "dB from 400 to 800 Hz"))
    });
    add(c, "slicer2-mono", SLICER, "Fruity Slicer 2's Monophonic plays one note at a time", |lab| {
        let of = |on| {
            let a = cut(lab, &[("Monophonic", At(on))])?.play(&[press(60, 0.0, 0.45), press(61, 0.1, 0.45)], 0.5);
            Ok::<_, String>(db(partial(a.left_between(0.2, 0.4), a.rate, 400.0) / partial(a.left_between(0.2, 0.4), a.rate, 600.0)))
        };
        Ok(over(of(0.0)?, of(1.0)?, 30.0, "dB of the first note beside the second"))
    });

    // Speech Synthesizer
    const SPEECH: &str = "Speech Synth";
    fn said(text: &str, settings: Settings) -> Result<Audio, String> {
        Ok(Player::with_file("Speech Synthesizer", text)?.with(&[("Style", To("Sing"))])?.with(settings)?.play(&[press(48, 0.0, 2.9)], 3.0))
    }
    fn sung(text: &str, settings: Settings) -> Result<f64, String> {
        let a = said(text, settings)?;
        let start = a.onsets(0.02, 0.05).first().copied().ok_or("nothing said")?;
        fundamental(a.left_between(start + 0.08, start + 0.25), a.rate).ok_or("no pitch heard".into())
    }
    add(c, "speech-word-pitch", SPEECH, "the Speech Synthesizer says a word higher or lower by the semitones after it", |_| {
        let of = |text| sung(text, &[]);
        let plain = of("la")?;
        Ok(all_near(&[of("la(5)")?, of("la(-4)")?].map(|x| 12.0 * (x / plain).log2()), &[5.0, -4.0], 0.3, "semitones"))
    });
    add(c, "speech-sing", SPEECH, "the Speech Synthesizer's Monotone/Sing style keeps one pitch for all words, Natural does not", |_| {
        let spread = |style| {
            let a = said("la la la la", &[("Style", To(style))])?;
            let heard: Vec<f64> = (0..90).map(|i| f64::from(i) * 0.03).filter(|&t| level(&a, t, t + 0.06) > -40.0).filter_map(|t| fundamental(a.left_between(t, t + 0.06), a.rate)).map(|x| 12.0 * x.log2()).collect();
            if heard.len() < 4 {
                return Err(format!("only {} pitches heard", heard.len()));
            }
            // Without the odd misheard octave.
            let mut sorted = heard;
            sorted.sort_by(f64::total_cmp);
            Ok(sorted[sorted.len() * 4 / 5] - sorted[sorted.len() / 5])
        };
        let (sing, natural) = (spread("Sing")?, spread("Natural")?);
        Ok(Outcome { pass: sing < 0.5 && natural > sing + 0.5, measured: format!("pitch within {sing:.2} semitones, then {natural:.2}") })
    });
    add(c, "speech-words", SPEECH, "the Speech Synthesizer's sentence is sliced into words, each on a key of its own", |_| {
        let p = Player::with_file("Speech Synthesizer", "la la(7)")?.with(&[("Style", To("Sing")), ("Keys", To("A word each"))])?;
        let of = |key| {
            let a = p.play(&[press(key, 0.0, 0.9)], 1.0);
            let start = a.onsets(0.02, 0.05).first().copied().ok_or("nothing said")?;
            fundamental(a.left_between(start + 0.08, start + 0.25), a.rate).ok_or("no pitch heard".to_string())
        };
        Ok(near(12.0 * (of(61)? / of(60)?).log2(), 7.0, 0.3, "semitones between the words"))
    });

    // FLEX
    add(c, "flex-pitch", "FLEX", "FLEX's pitch goes 24 semitones down and up", |_| {
        let at = |v| semitones(&held("FLEX", &[("Sound", At(0.0)), ("Pitch", At(v))])?);
        let centre = at(0.5)?;
        Ok(all_near(&[at(0.0)? - centre, at(1.0)? - centre], &[-24.0, 24.0], 0.2, "semitones"))
    });
}
