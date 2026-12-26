// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! 3x Osc, Sytrus, Ogun, FPC, Fruity Slicer and SoundFont Player, whose settings FL Studio's project files hold and
//! Lemon Studio reads. All but 3x Osc are measured in a project, as a file would play them.

use citrus::state::State;
use lemon_drum_sampler::editor::{Logic, MenuReq};
use lemon_drum_sampler::state as fpc;
use lemon_drum_sampler::view::Field;
use lemon_slicer::state as slicer;
use os_dsp::curve_edit;
use lemon_soundfont::state as sf;
use os_model::{ChannelKind, Note};
use smith::state as ogun;

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, brightness, db, fundamental, partial, peak, rms};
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

/// A project with one channel of FL's `plugin` in `state`, playing `notes` (position and length in seconds, key).
fn plays(lab: &Lab, plugin: &str, state: Vec<u8>, notes: &[(f64, f64, u16)]) -> Result<Audio, String> {
    plays_at(lab, plugin, state, &notes.iter().map(|&(at, long, key)| (at, long, key, 100)).collect::<Vec<_>>())
}

/// As [`plays`], with each note's velocity of 128.
fn plays_at(lab: &Lab, plugin: &str, state: Vec<u8>, notes: &[(f64, f64, u16, u8)]) -> Result<Audio, String> {
    let mut c = channel(0, ChannelKind::Plugin, None);
    c.plugin = Some(plugin.into());
    c.plugin_state = Some(state);
    let ticks = |s: f64| (s * 192.0).round() as u32;
    let notes = notes.iter().map(|&(at, long, key, velocity)| Note { velocity, ..note(0, ticks(at), ticks(long), key) }).collect();
    lab.render(&song(vec![c], notes, 4))
}

fn hz(a: &Audio, from: f64, to: f64) -> Result<f64, String> {
    fundamental(a.left_between(from, to), a.rate).ok_or("no pitch heard".into())
}

fn level(a: &Audio, from: f64, to: f64) -> f64 {
    db(rms(a.left_between(from, to)))
}

/// Ogun's starting patch with every harmonic on, changed.
fn ogun(change: impl FnOnce(&mut ogun::State)) -> Vec<u8> {
    let mut s = ogun::State::default();
    s.ints[ogun::SEED1] = 0;
    s.ints[ogun::SEED2] = 0;
    change(&mut s);
    s.to_bytes()
}

/// FPC with a tone on each of its first pads: 300 Hz on C#3, 500 Hz on C3, 700 Hz on F#3.
fn fpc(lab: &Lab, change: impl FnOnce(&mut fpc::State)) -> Result<Vec<u8>, String> {
    let mut s = fpc::State::default();
    for (pad, hz) in [300.0, 500.0, 700.0].into_iter().enumerate() {
        s.load_layer(pad, 0, &lab.sine(hz, 1.0)?);
    }
    change(&mut s);
    Ok(s.to_bytes())
}

/// Fruity Slicer with four half seconds of 400, 600, 800 and 1000 Hz.
fn sliced(lab: &Lab, change: impl FnOnce(&mut slicer::State)) -> Result<Vec<u8>, String> {
    let mut s = slicer::State::default();
    s.set_path(&lab.sample("four-slices", 88200, |t| {
        let v = ((400.0 + 200.0 * (t / 0.5).floor()) * t * std::f64::consts::TAU).sin() as f32 * 0.5;
        (v, v)
    })?);
    s.slices = (0..4).map(|i| slicer::Slice::at(i * 22050)).collect();
    s.set_f32(slicer::H_BEATS, 4.0);
    s.set_f32(slicer::H_BPM, 120.0);
    change(&mut s);
    Ok(s.to_bytes())
}

/// A SoundFont of two presets, a saw-like C5 and the same an octave higher, that sound at once and end at once.
fn font(lab: &Lab) -> Result<String, String> {
    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [id, &(body.len() as u32).to_le_bytes()[..], body, &[0][..body.len() % 2]].concat()
    }
    let words = |w: &[u16]| w.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    let label = |s: &str| {
        let mut b = [0u8; 20];
        b[..s.len()].copy_from_slice(s.as_bytes());
        b.to_vec()
    };
    // Ten periods of 100 frames at 26163 Hz, looped.
    let wave = |i: u32| (1..20).map(|n| (f64::from(i * n) / 100.0 * std::f64::consts::TAU).sin() / f64::from(n)).sum::<f64>();
    let mut data: Vec<u8> = (0..1000).flat_map(|i| ((wave(i) * 12000.0) as i16).to_le_bytes()).collect();
    data.extend([0; 92]);
    let mut header = label("Saw");
    for v in [0u32, 1000, 100, 900, 26163] {
        header.extend(v.to_le_bytes());
    }
    header.extend([60, 0, 0, 0, 1, 0]);
    header.extend(label("EOS"));
    header.extend([0; 26]);
    let preset = |name: &str, program: u16, bag: u16| [label(name), words(&[program, 0, bag]), vec![0; 12]].concat();
    let instrument = |name: &str, bag: u16| [label(name), words(&[bag])].concat();
    // Loop (54), semitones (51) and the sample (53).
    let zone = |semitones: u16| words(&[54, 1, 51, semitones, 53, 0]);
    let tables = [
        b"pdta".to_vec(),
        chunk(b"phdr", &[preset("Low", 0, 0), preset("High", 1, 1), preset("EOP", 0, 2)].concat()),
        chunk(b"pbag", &words(&[0, 0, 1, 0, 2, 0])),
        chunk(b"pmod", &[0; 10]),
        chunk(b"pgen", &words(&[41, 0, 41, 1, 0, 0])),
        chunk(b"inst", &[instrument("Low", 0), instrument("High", 1), instrument("EOI", 2)].concat()),
        chunk(b"ibag", &words(&[0, 0, 3, 0, 6, 0])),
        chunk(b"imod", &[0; 10]),
        chunk(b"igen", &[zone(0), zone(12), words(&[0, 0])].concat()),
        chunk(b"shdr", &header),
    ];
    let info = [b"INFO".to_vec(), chunk(b"ifil", &[2, 0, 1, 0]), chunk(b"isng", b"EMU8000\0"), chunk(b"INAM", b"Parity\0\0")].concat();
    let body = [b"sfbk".to_vec(), chunk(b"LIST", &info), chunk(b"LIST", &[b"sdta".to_vec(), chunk(b"smpl", &data)].concat()), chunk(b"LIST", &tables.concat())];
    lab.file("two-presets.sf2", &chunk(b"RIFF", &body.concat()))
}

fn soundfont(lab: &Lab, change: impl FnOnce(&mut sf::State)) -> Result<Vec<u8>, String> {
    let mut s = sf::State::default();
    s.set_path(&font(lab)?);
    change(&mut s);
    Ok(s.to_bytes())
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
    add(c, "sytrus-dx7", SYTRUS, "Sytrus opens Yamaha DX7 sounds and plays them like the DX7", |lab| {
        use citrus::dx7;
        let play = |file: Vec<u8>| {
            let voice = dx7::read(&file).into_iter().next().ok_or("the DX7 sound is not read")?;
            sytrus(lab, |s| *s = voice.patch(), |_| {})
        };
        // Operator 1 at twice the pitch, then a second operator at the same pitch modulating it by 1 radian.
        let a = play(dx7::test_voice(|v| v[5 * 21 + 18] = 2))?;
        let up = semitones(&a, HZ / 2.0)?;
        let a = play(dx7::test_voice(|v| {
            v[134] = 0;
            // Two cycles at level 99 are 12.57 radians; 29 steps of 0.75 dB below are 1.02.
            (v[4 * 21 + 16], v[4 * 21 + 18]) = (70, 2);
        }))?;
        let x = a.left_between(0.3, 0.9);
        // Partials 1 and 5 of a carrier at 1 and a modulator at 2: J0 - J1 and J2 - J3 of the index.
        let ratio = partial(x, a.rate, HZ * 2.5) / partial(x, a.rate, HZ / 2.0);
        let near = |r: f64| (ratio - r).abs() < 0.04;
        let expect = [(0.1185 - 0.0207) / (0.7565 - 0.4459), (0.1185 + 0.0207) / (0.7565 + 0.4459)];
        Ok(Outcome { pass: (up - 12.0).abs() < 0.05 && expect.into_iter().any(near), measured: format!("{up:.2} semitones up; the fifth partial is {ratio:.3} of the first") })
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

    const OGUN: &str = "Ogun_master";
    const NOTE: [(f64, f64, u16); 1] = [(0.0, 1.0, 60)];
    fn ogun_pitch(lab: &Lab, field: usize, v: i32) -> Result<f64, String> {
        // Few harmonics and a low pass, for a clear pitch.
        let of = |v| {
            let state = ogun(|s| {
                s.ints[ogun::RICH] = smith::ctl::range(smith::ctl::Field::Int(ogun::RICH)).0;
                (s.ints[ogun::F_TYPE], s.ints[ogun::F_MODE], s.ints[ogun::CUT]) = (0, 1, 100);
                s.ints[field] = v;
            });
            hz(&plays(lab, "Ogun", state, &NOTE)?, 0.2, 0.6)
        };
        Ok(12.0 * (of(v)? / of(0)?).log2())
    }
    add(c, "ogun-coarse", OGUN, "Ogun's master coarse pitch goes from -24 to +24 semitones", |lab| {
        let (low, high) = smith::ctl::range(smith::ctl::Field::Int(ogun::COARSE));
        Ok(all_near(&[ogun_pitch(lab, ogun::COARSE, low)?, ogun_pitch(lab, ogun::COARSE, high)?], &[-24.0, 24.0], 0.1, "semitones"))
    });
    add(c, "ogun-fine", OGUN, "Ogun's master fine pitch goes from -50 to +50 cents", |lab| {
        let (low, high) = smith::ctl::range(smith::ctl::Field::Int(ogun::FINE));
        Ok(all_near(&[ogun_pitch(lab, ogun::FINE, low)? * 100.0, ogun_pitch(lab, ogun::FINE, high)? * 100.0], &[-50.0, 50.0], 3.0, "cents"))
    });
    add(c, "ogun-level", OGUN, "Ogun's master level goes from silence to 200 %", |lab| {
        let (low, high) = smith::ctl::range(smith::ctl::Field::Int(ogun::LEVEL));
        let of = |v| Ok::<_, String>(level(&plays(lab, "Ogun", ogun(|s| s.ints[ogun::LEVEL] = v), &NOTE)?, 0.1, 0.6));
        let (none, half, full) = (of(low)?, of(high / 2)?, of(high)?);
        Ok(Outcome { pass: none < -90.0 && full > half + 4.0, measured: format!("{none:.0} dB, {half:.1} dB in the middle, {full:.1} dB at the end") })
    });
    add(c, "ogun-filter", "Ogun_synthesis", "Ogun's filter types are a low pass and a high pass, steeper from x1 to x3", |lab| {
        let of = |kind, mode| {
            let a = plays(lab, "Ogun", ogun(|s| (s.ints[ogun::F_TYPE], s.ints[ogun::F_MODE], s.ints[ogun::CUT]) = (kind, mode, 100)), &NOTE)?;
            Ok::<_, String>(brightness(a.left_between(0.1, 0.6), a.rate))
        };
        let plain = {
            let a = plays(lab, "Ogun", ogun(|_| {}), &NOTE)?;
            brightness(a.left_between(0.1, 0.6), a.rate)
        };
        let modes = [of(0, 1)?, of(0, 2)?, of(0, 3)?];
        Ok(Outcome { pass: modes.iter().any(|m| *m < plain * 0.8), measured: format!("as bright as {plain:.0} Hz without; low pass {:.0}, {:.0} and {:.0} Hz", modes[0], modes[1], modes[2]) })
    });

    const FPC: &str = "FPC";
    add(c, "fpc-pads", FPC, "FPC's pads each play on a key of their own", |lab| {
        let a = plays(lab, "FPC", fpc(lab, |_| {})?, &[(0.0, 0.1, 37), (1.0, 0.1, 36)])?;
        Ok(all_near(&[hz(&a, 0.1, 0.6)?, hz(&a, 1.1, 1.6)?], &[300.0, 500.0], 2.0, "Hz"))
    });
    add(c, "fpc-key", FPC, "FPC's pads can be given any key", |lab| {
        let a = plays(lab, "FPC", fpc(lab, |s| s.set_pad(0, fpc::PAD_KEY, 80))?, &[(0.0, 0.1, 80)])?;
        Ok(near(hz(&a, 0.1, 0.6)?, 300.0, 2.0, "Hz"))
    });
    add(c, "fpc-layer-tune", FPC, "FPC's layer tune goes one octave down and up", |lab| {
        let of = |v| Ok::<_, String>(12.0 * (hz(&plays(lab, "FPC", fpc(lab, |s| s.set_layer(0, 0, fpc::L_TUNE, v))?, &[(0.0, 0.1, 37)])?, 0.05, 0.4)? / 300.0).log2());
        Ok(all_near(&[of(-128)?, of(128)?], &[-12.0, 12.0], 0.05, "semitones"))
    });
    add(c, "fpc-velocity-layers", FPC, "FPC plays the layer whose velocity range the note is in", |lab| {
        let other = lab.sine(900.0, 1.0)?;
        let state = fpc(lab, |s| {
            s.load_layer(0, 1, &other);
            s.set_layer(0, 0, fpc::L_VEL_HI, 63);
            s.set_layer(0, 1, fpc::L_VEL_LO, 64);
        })?;
        let a = plays_at(lab, "FPC", state, &[(0.0, 0.1, 37, 40), (1.0, 0.1, 37, 110)])?;
        Ok(all_near(&[hz(&a, 0.1, 0.6)?, hz(&a, 1.1, 1.6)?], &[300.0, 900.0], 3.0, "Hz"))
    });
    add(c, "fpc-pan", FPC, "FPC pans each pad", |lab| {
        let a = plays(lab, "FPC", fpc(lab, |s| s.set_pad(0, fpc::PAD_PAN, -128))?, &[(0.0, 0.1, 37)])?;
        let (l, r) = (level(&a, 0.1, 0.6), db(rms(a.right_between(0.1, 0.6))));
        Ok(Outcome { pass: l > r + 40.0, measured: format!("{l:.1} dB left, {r:.1} dB right") })
    });
    add(c, "fpc-mute-solo", FPC, "FPC's Mute silences a pad and Solo every other pad", |lab| {
        let of = |pad, switch, key| Ok::<_, String>(level(&plays(lab, "FPC", fpc(lab, |s| s.set_pad(pad, fpc::PAD_SWITCHES, switch))?, &[(0.0, 0.1, key)])?, 0.1, 0.6));
        let (muted, other, soloed) = (of(0, fpc::SW_MUTE, 37)?, of(1, fpc::SW_SOLO, 37)?, of(0, fpc::SW_SOLO, 37)?);
        Ok(Outcome { pass: muted < -90.0 && other < -90.0 && soloed > -40.0, measured: format!("{muted:.0} dB muted, {other:.0} dB beside a solo, {soloed:.0} dB soloed") })
    });
    add(c, "fpc-cut", FPC, "FPC's cut groups let a pad stop another", |lab| {
        let of = |by| {
            let state = fpc(lab, |s| {
                s.set_pad(1, fpc::PAD_CUT, 1);
                s.set_pad(0, fpc::PAD_CUT_BY, by);
            })?;
            let a = plays(lab, "FPC", state, &[(0.0, 0.1, 37), (0.3, 0.1, 36)])?;
            Ok::<_, String>(db(partial(a.left_between(0.5, 0.9), a.rate, 300.0)))
        };
        let (free, cut) = (of(-1)?, of(1)?);
        Ok(Outcome { pass: free > -40.0 && cut < free - 40.0, measured: format!("the first pad {free:.0} dB, then {cut:.0} dB once the other one plays") })
    });

    add(c, "fpc-layers-in-turn", FPC, "FPC's overlapping layers can play one after another", |lab| {
        let other = lab.sine(900.0, 1.0)?;
        let state = fpc(lab, |s| {
            s.load_layer(0, 1, &other);
            s.set_pad(0, fpc::PAD_SWITCHES, fpc::SW_TAKE_TURNS);
        })?;
        let a = plays(lab, "FPC", state, &[(0.0, 0.1, 37), (1.0, 0.1, 37)])?;
        Ok(all_near(&[hz(&a, 0.1, 0.6)?, hz(&a, 1.1, 1.6)?], &[300.0, 900.0], 3.0, "Hz"))
    });
    add(c, "fpc-learn", FPC, "FPC's pads learn their keys: one pad, or a bank's pads one after another", |_| {
        let mut l = Logic::new(Default::default(), Default::default());
        let key = MenuReq::Value(Field::Key);
        l.pick(&key, l.menu(&key).find("Learn from the next key").ok_or("no Learn")?, 0.0, 0.0);
        l.shared.played(90);
        l.tick();
        let one = l.value(Field::Key);
        l.pick(&key, l.menu(&key).find("Learn keys for the whole bank").ok_or("no Learn for the bank")?, 0.0, 0.0);
        (60..76).for_each(|k| l.shared.played(k));
        l.tick();
        let bank: Vec<i32> = l.params.state().pads()[..16].iter().map(|p| p.key).collect();
        Ok(Outcome { pass: one == Some(90) && bank == (60..76).collect::<Vec<_>>(), measured: format!("one pad: {one:?}, a bank: {bank:?}") })
    });
    add(c, "fpc-lock-layers", FPC, "FPC's Lock layers moves the ends of neighboring velocity ranges together", |lab| {
        let mut l = Logic::new(Default::default(), Default::default());
        let state = fpc(lab, |s| {
            s.load_layer(0, 1, "other.wav");
            s.spread_even(0);
        })?;
        l.params.set_raw(state);
        l.set(Field::VelHi, 40);
        let free = l.params.state().pads()[0].layers[1].vel_lo;
        l.set(Field::VelHi, free);
        l.pick(&MenuReq::Layers, l.menu(&MenuReq::Layers).find("Lock neighboring velocity ranges").ok_or("no Lock")?, 0.0, 0.0);
        l.set(Field::VelHi, 40);
        let locked = l.params.state().pads()[0].layers[1].vel_lo;
        Ok(Outcome { pass: free == 64 && locked == 40, measured: format!("the next layer begins at {free}, then at {locked} once locked") })
    });
    add(c, "fpc-sfz", FPC, "FPC saves a kit as an SFZ file with its samples", |lab| {
        let mut l = Logic::new(Default::default(), Default::default());
        l.params.set_raw(fpc(lab, |_| {})?);
        let dir = std::env::temp_dir().join(format!("lemon-parity-sfz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        l.save_sfz(&dir.join("Kit.sfz"));
        let text = std::fs::read_to_string(dir.join("Kit.sfz")).unwrap_or_default();
        let regions: Vec<&str> = text.lines().filter_map(|l| l.split_once("sample=")).map(|(_, f)| f).collect();
        let there = regions.iter().filter(|f| dir.join(f).is_file()).count();
        let measured = format!("{} regions, {there} with their sample", regions.len());
        let pass = regions.len() == 3 && there == 3 && text.contains("key=37") && text.contains("key=42");
        std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        Ok(Outcome { pass, measured })
    });

    add(c, "fpc-envelope", FPC, "FPC's volume envelope shapes a pad as drawn, and its time knobs stretch it", |lab| {
        let of = |attack: i32| {
            let mut l = Logic::new(Default::default(), Default::default());
            l.params.set_raw(fpc(lab, |_| {})?);
            // Up over 0.4 s, then held.
            let mut e = l.params.state().pads()[0].envelopes[0].clone().ok_or("no envelope")?;
            curve_edit::reset(&mut e, 1.0);
            e.points[0].level = 0.0;
            (e.points[1].dist, e.sustain, e.enabled) = (0.4, 1, true);
            (e.scales[0], e.scales[1]) = (attack, attack);
            e.prepare();
            let mut s = l.params.state();
            s.set_envelope(0, 0, &e);
            l.params.set_raw(s.to_bytes());
            plays(lab, "FPC", l.params.raw_copy(), &[(0.0, 1.0, 37)])
        };
        let (plain, slow) = (of(128)?, of(256)?);
        let part = |a: &Audio| db(rms(a.left_between(0.18, 0.22))) - db(rms(a.left_between(0.85, 0.95)));
        Ok(all_near(&[part(&plain), part(&slow)], &[-6.0, -12.0], 0.7, "dB halfway up, at 100% and 200% attack time"))
    });

    const SLICER: &str = "Fruity%20Slicer";
    add(c, "slicer-slices", SLICER, "Fruity Slicer plays its slices on keys of their own", |lab| {
        let a = plays(lab, "Fruity Slicer", sliced(lab, |_| {})?, &[(0.0, 0.5, 60), (0.5, 0.5, 62), (1.0, 0.5, 63)])?;
        Ok(all_near(&[hz(&a, 0.1, 0.4)?, hz(&a, 0.6, 0.9)?, hz(&a, 1.1, 1.4)?], &[400.0, 800.0, 1000.0], 4.0, "Hz"))
    });
    add(c, "slicer-pitch", SLICER, "Fruity Slicer's pitch slider shifts by up to 12 semitones either way", |lab| {
        let of = |cents| Ok::<_, String>(12.0 * (hz(&plays(lab, "Fruity Slicer", sliced(lab, |s| s.set_i32(slicer::H_PITCH, cents))?, &[(0.0, 0.5, 60)])?, 0.1, 0.4)? / 400.0).log2());
        Ok(all_near(&[of(-1200)?, of(1200)?], &[-12.0, 12.0], 0.15, "semitones"))
    });
    add(c, "slicer-to-end", SLICER, "Fruity Slicer's Play to End plays a slice on to the end of the loop", |lab| {
        let of = |on| {
            let a = plays(lab, "Fruity Slicer", sliced(lab, |s| s.set_switch(slicer::T_TO_END, on))?, &[(0.0, 1.5, 60)])?;
            Ok::<_, String>(level(&a, 0.6, 0.9))
        };
        let (off, on) = (of(false)?, of(true)?);
        Ok(Outcome { pass: off < -60.0 && on > -40.0, measured: format!("{off:.0} dB after the slice, then {on:.0} dB") })
    });
    add(c, "slicer-attack", SLICER, "Fruity Slicer's attack fades each slice in", |lab| {
        let of = |ms| {
            let a = plays(lab, "Fruity Slicer", sliced(lab, |s| s.set_i32(slicer::H_ATTACK, ms))?, &[(0.0, 0.5, 60)])?;
            Ok::<_, String>(level(&a, 0.02, 0.05) - level(&a, 0.35, 0.45))
        };
        let (none, slow) = (of(0)?, of(300)?);
        Ok(Outcome { pass: none.abs() < 1.0 && slow < -10.0, measured: format!("the start {none:+.1} dB, then {slow:+.1} dB beside the rest") })
    });

    const SF2: &str = "SoundFont%20Player";
    add(c, "soundfont-patch", SF2, "SoundFont Player plays the chosen patch of the bank", |lab| {
        let of = |program| hz(&plays(lab, "Fruity Soundfont Player", soundfont(lab, |s| s.set_program(0, program))?, &NOTE)?, 0.2, 0.8);
        Ok(all_near(&[of(0)?, of(1)?], &[261.6, 523.3], 1.0, "Hz"))
    });
    add(c, "soundfont-attack", SF2, "SoundFont Player's ATT replaces the patch's own attack", |lab| {
        let of = |v| {
            let a = plays(lab, "Fruity Soundfont Player", soundfont(lab, |s| s.set_control(sf::Control::Attack, v))?, &NOTE)?;
            Ok::<_, String>(level(&a, 0.02, 0.08) - level(&a, 0.8, 0.95))
        };
        let (own, slow) = (of(None)?, of(Some(700))?);
        Ok(Outcome { pass: own.abs() < 1.0 && slow < -12.0, measured: format!("the start {own:+.1} dB, then {slow:+.1} dB beside the rest") })
    });
    add(c, "soundfont-release", SF2, "SoundFont Player's REL replaces the patch's own release", |lab| {
        let of = |v| Ok::<_, String>(level(&plays(lab, "Fruity Soundfont Player", soundfont(lab, |s| s.set_control(sf::Control::Release, v))?, &[(0.0, 0.5, 60)])?, 0.7, 0.9));
        let (own, long) = (of(None)?, of(Some(3000))?);
        Ok(Outcome { pass: own < -60.0 && long > -50.0, measured: format!("{own:.0} dB after the note, then {long:.0} dB") })
    });
    add(c, "soundfont-cutoff", SF2, "SoundFont Player's CUT turns down a low pass filter", |lab| {
        let of = |v| {
            let a = plays(lab, "Fruity Soundfont Player", soundfont(lab, |s| s.set_control(sf::Control::Cutoff, v))?, &NOTE)?;
            Ok::<_, String>(brightness(a.left_between(0.2, 0.8), a.rate))
        };
        let (own, low) = (of(None)?, of(Some(10))?);
        Ok(Outcome { pass: low < own * 0.8, measured: format!("as bright as {own:.0} Hz, then {low:.0} Hz") })
    });
    add(c, "soundfont-lfo", SF2, "SoundFont Player's LFO 2 moves the pitch, and is off with its amount fully left", |lab| {
        let of = |amount| {
            let a = plays(lab, "Fruity Soundfont Player", soundfont(lab, |s| {
                s.set_control(sf::Control::LfoAmount, amount);
                s.set_control(sf::Control::LfoSpeed, Some(40));
                s.set_control(sf::Control::LfoDelay, Some(0));
            })?, &NOTE)?;
            let heard: Vec<f64> = (2..18).filter_map(|i| hz(&a, f64::from(i) * 0.05, f64::from(i) * 0.05 + 0.07).ok()).collect();
            Ok::<_, String>(12.0 * (heard.iter().fold(0.0f64, |m, v| m.max(*v)) / heard.iter().fold(f64::MAX, |m, v| m.min(*v))).log2())
        };
        let (off, on) = (of(None)?, of(Some(20))?);
        Ok(Outcome { pass: off < 0.1 && on > 0.3, measured: format!("the pitch moves by {off:.2}, then {on:.2} semitones") })
    });
    list
}
