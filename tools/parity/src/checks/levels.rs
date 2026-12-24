// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Levels, panning, routing and the track equaliser.

use os_engine::effects::{balance, soft_clipper};
use os_model::{ChannelKind, Id, MixerTrack, SlotPlugin};

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{db, peak, rms};
use crate::lab::{Lab, channel, clip_song, note, sampler, song};

const LEVELS: &str = "mixer_levelsandmixing.htm";
const SETTINGS: &str = "songsettings_settings.htm";

/// The level of each side over half a second from 0.5 s on, in dB of the half-scale signal the checks play.
fn sides(audio: &crate::compare::Audio, reference: f64) -> (f64, f64) {
    (db(rms(audio.left_between(0.5, 1.0)) / reference), db(rms(audio.right_between(0.5, 1.0)) / reference))
}

/// The gain of a constant through a project, per side, in dB.
fn constant_gain(lab: &Lab, change: impl FnOnce(&mut os_model::Project)) -> Result<(f64, f64), String> {
    let mut project = clip_song(lab.constant(2.0)?, 4);
    change(&mut project);
    Ok(sides(&lab.render(&project)?, 0.5))
}

fn slot(name: &str, state: Vec<u8>) -> Option<SlotPlugin> {
    Some(SlotPlugin { id: Id::NONE, name: name.into(), state })
}

pub fn checks() -> Vec<Check> {
    let mut checks = vec![
        behaves("levels.audio-clip", "Playlist", LEVELS, "an audio clip plays at its recorded level (0 dB)", |lab| {
            let (l, r) = constant_gain(lab, |_| {})?;
            Ok(all_near(&[l, r], &[0.0, 0.0], 0.05, "dB"))
        }),
        behaves(
            "levels.sampler-default",
            "Channel rack and sequencer",
            LEVELS,
            "a new sampler channel plays 8.2 dB below the recorded level (5.2 dB volume, 3 dB centre pan)",
            |lab| {
                let project = song(vec![sampler(0, lab.constant(2.0)?)], vec![note(0, 0, 384, 60)], 4);
                Ok(near(sides(&lab.render(&project)?, 0.5).0, -8.2, 0.1, "dB"))
            },
        ),
        behaves("levels.pan-circular", "Mixer", SETTINGS, "circular panning: a hard-panned clip is 3 dB louder on its side, silent on the other", |lab| {
            let (l, r) = constant_gain(lab, |p| p.channels[0].pan = 1.0)?;
            Ok(Outcome { pass: (r - 3.0).abs() < 0.05 && l < -90.0, measured: format!("{l:.2} dB left, {r:.2} dB right") })
        }),
        behaves("levels.pan-triangular", "Mixer", SETTINGS, "triangular panning: a hard-panned clip keeps its centre level on its side", |lab| {
            let (l, r) = constant_gain(lab, |p| {
                p.panning_law = Some(2);
                p.channels[0].pan = 1.0;
            })?;
            Ok(Outcome { pass: r.abs() < 0.05 && l < -90.0, measured: format!("{l:.2} dB left, {r:.2} dB right") })
        }),
        behaves("mixer.separation-mono", "Mixer", "mixer.htm", "separation fully right merges both sides to mono (about 98 %)", |lab| {
            let left_only = lab.sample("left-only", 88200, |_| (0.5, 0.0))?;
            let mut project = clip_song(left_only, 4);
            project.mixer[0].stereo_separation = Some(1.0);
            let (l, r) = sides(&lab.render(&project)?, 0.5);
            Ok(Outcome { pass: (l - r).abs() < 0.5 && r > -12.0, measured: format!("{l:.2} dB left, {r:.2} dB right") })
        }),
        behaves("mixer.separation-on-mono", "Mixer", "mixer.htm", "separation leaves a mono sound as it is", |lab| {
            let (l, r) = constant_gain(lab, |p| p.mixer[0].stereo_separation = Some(-1.0))?;
            Ok(all_near(&[l, r], &[0.0, 0.0], 0.05, "dB"))
        }),
        behaves("mixer.no-insert-clipping", "Mixer", LEVELS, "an insert over 0 dB does not clip: lowering the master restores the sound", |lab| {
            let sine = lab.sample("full-sine", 88200, |t| {
                let v = (t * 441.0 * std::f64::consts::TAU).sin() as f32;
                (v, v)
            })?;
            let mut project = clip_song(sine, 4);
            project.channels[0].mixer_track = 1;
            project.mixer[1].volume = Some(1.0);
            let hot = lab.render(&project)?;
            project.mixer[0].volume = Some(0.4);
            let low = lab.render(&project)?;
            // A sine's peak is the square root of two over its mean level, a clipped one's is less.
            let crest = |a: &crate::compare::Audio| db(peak(a.left_between(0.5, 1.0)) / rms(a.left_between(0.5, 1.0)));
            Ok(Outcome {
                pass: peak(&hot.left) > 1.5 && (crest(&low) - 3.01).abs() < 0.05,
                measured: format!("insert peak {:+.2} dB, crest {:.2} dB after the master", db(peak(&hot.left)), crest(&low)),
            })
        }),
        behaves("mixer.fader-after-effects", "Mixer", "mixer.htm", "the level fader works after the effects", |lab| {
            let mut project = clip_song(lab.sine(441.0, 2.0)?, 4);
            let clipper = soft_clipper::Settings { v: [20, 128] };
            project.mixer[0].slots[0] = slot("Fruity Soft Clipper", clipper.to_state());
            let full = lab.render(&project)?;
            project.mixer[0].volume = Some(0.4);
            let low = lab.render(&project)?;
            // The same clipped shape, only quieter.
            let d = crate::compare::compare(&full, &low)?;
            Ok(Outcome { pass: d.shape_db < -80.0 && d.gain_db < -3.0, measured: format!("{:.2} dB quieter, shape kept to {:.0} dB", d.gain_db, d.shape_db) })
        }),
        behaves("mixer.sends-post-fader", "Mixer", "mixer.htm", "a send is taken after the track's fader", |lab| {
            let send = |lab: &Lab, fader: f64| {
                constant_gain(lab, |p| {
                    p.channels[0].mixer_track = 1;
                    p.mixer[1].routes = vec![2];
                    p.mixer[1].volume = Some(fader);
                })
            };
            let (open, closed) = (send(lab, 0.8)?.0, send(lab, 0.0)?.0);
            Ok(Outcome { pass: open.abs() < 0.05 && closed < -90.0, measured: format!("{open:.2} dB with the fader up, {closed:.2} dB with it down") })
        }),
        behaves("effects.balance-mixes", "Effects", "plugins/Fruity%20Balance.htm", "Balance mixes one side into the other", |lab| {
            let left_only = lab.sample("left-only", 88200, |_| (0.5, 0.0))?;
            let mut project = clip_song(left_only, 4);
            project.mixer[0].slots[0] = slot("Fruity Balance", balance::Settings { v: [128, 256] }.to_state());
            let (l, r) = sides(&lab.render(&project)?, 0.5);
            Ok(Outcome { pass: l < -60.0 && r > -12.0, measured: format!("{l:.2} dB left, {r:.2} dB right") })
        }),
    ];
    // The track equaliser's bands: which of 50 Hz, the middle and 14 kHz a boost of 12 dB raises.
    for (band, name, wanted) in [(0usize, "low shelf", [true, false, false]), (1, "peaking band", [false, true, false]), (2, "high shelf", [false, false, true])] {
        checks.push(behaves(
            &format!("mixer.eq-band-{}", band + 1),
            "Mixer",
            "mixer_trackprops.htm",
            &format!("band {} of the track equaliser is a {name}", band + 1),
            move |lab| {
                let middle = f64::from(band_frequency(1));
                let mut gains = [0.0; 3];
                for (g, hz) in gains.iter_mut().zip([20.0, middle.round(), 18000.0]) {
                    let mut project = clip_song(lab.sine(hz, 2.0)?, 4);
                    let mut track = MixerTrack::new(0);
                    track.eq[band][0] = 1200;
                    project.mixer[0] = track;
                    let audio = lab.render(&project)?;
                    *g = sides(&audio, 0.5 / std::f64::consts::SQRT_2).0;
                }
                let pass = gains.iter().zip(wanted).all(|(&g, up)| if up { g > 9.0 } else { g.abs() < 1.5 });
                Ok(Outcome { pass, measured: format!("{:+.1} dB at 20 Hz, {:+.1} dB at {middle:.0} Hz, {:+.1} dB at 18 kHz", gains[0], gains[1], gains[2]) })
            },
        ));
    }
    checks.push(behaves("mixer.sum", "Mixer", "mixer.htm", "tracks sent to the master add up", |lab| {
        let sample = lab.constant(2.0)?;
        let mut project = song(vec![channel(0, ChannelKind::AudioClip, Some(sample.clone())), channel(1, ChannelKind::AudioClip, Some(sample))], vec![], 4);
        project.channels[0].mixer_track = 1;
        project.channels[1].mixer_track = 2;
        Ok(near(sides(&lab.render(&project)?, 0.5).0, 6.02, 0.05, "dB"))
    }));
    checks
}

/// The centre of a track equaliser band at its default, in Hz.
fn band_frequency(band: usize) -> f32 {
    os_dsp::mixer::eq_frequency(os_model::EQ_DEFAULT[band][1])
}
