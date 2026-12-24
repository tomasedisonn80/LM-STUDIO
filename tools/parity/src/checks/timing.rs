// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! When things play: tempo, meter, steps, swing, cut groups, echoes, slides, muting, automation.

use os_model::{AutoPoint, ChannelKind, Clip, ClipSource, Note, target};

use super::{Check, Outcome, all_near, behaves, near};
use crate::compare::{Audio, db, rms};
use crate::lab::{BEAT, Lab, STEP, channel, clip_song, note, sampler, song};

const RACK: &str = "channelrack.htm";
const MISC: &str = "chansettings_misc.htm";
const SETTINGS: &str = "songsettings_settings.htm";
const SEQUENCER: &str = "Channel rack and sequencer";

/// Two milliseconds of a constant, to see where it starts.
fn tick(lab: &Lab) -> Result<String, String> {
    lab.sample("tick", 88, |_| (0.5, 0.5))
}

/// When steps at these ticks sound, in seconds.
fn played(lab: &Lab, at: &[u32], beats: u32, change: impl FnOnce(&mut os_model::Project)) -> Result<Vec<f64>, String> {
    let mut project = song(vec![sampler(0, tick(lab)?)], at.iter().map(|&t| note(0, t, 0, 60)).collect(), beats);
    change(&mut project);
    Ok(lab.render(&project)?.onsets(0.02, 0.01))
}

/// A held note on a two-second tone at 441 Hz.
fn tone(lab: &Lab, notes: Vec<Note>, change: impl FnOnce(&mut os_model::Channel)) -> Result<Audio, String> {
    let mut c = sampler(0, lab.sine(441.0, 4.0)?);
    change(&mut c);
    lab.render(&song(vec![c], notes, 8))
}

fn semitones(audio: &Audio, from: f64, to: f64) -> Result<f64, String> {
    let hz = audio.frequency(from, to).ok_or("no steady tone to measure")?;
    Ok(12.0 * (hz / 441.0).log2())
}

pub fn checks() -> Vec<Check> {
    vec![
        behaves("sequencer.beat", SEQUENCER, SETTINGS, "at 120 BPM in 4/4 a beat lasts 0.5 s", |lab| {
            Ok(all_near(&played(lab, &[0, BEAT, 2 * BEAT, 3 * BEAT], 4, |_| {})?, &[0.0, 0.5, 1.0, 1.5], 0.001, "s"))
        }),
        behaves("sequencer.eighth-meter", SEQUENCER, SETTINGS, "at 120 BPM in 6/8 a beat (an eighth) lasts 0.25 s: the meter does not change the speed", |lab| {
            let at = played(lab, &[0, BEAT / 2, BEAT], 3, |p| {
                p.bar = Some((6, 2));
                p.bar_as_signature = Some(true);
            })?;
            Ok(all_near(&at, &[0.0, 0.25, 0.5], 0.001, "s"))
        }),
        behaves("sequencer.512-steps", SEQUENCER, RACK, "a pattern can be 512 steps long", |lab| {
            Ok(all_near(&played(lab, &[0, 511 * STEP], 128, |_| {})?, &[0.0, 511.0 * 0.125], 0.001, "s"))
        }),
        behaves("sequencer.swing", SEQUENCER, RACK, "swing moves every second step only", |lab| {
            let at = played(lab, &[0, STEP, 2 * STEP, 3 * STEP], 4, |p| {
                p.swing = Some(128);
                p.channels[0].misc.swing = 1.0;
            })?;
            let pass = at.len() == 4 && at[0] < 0.001 && at[1] > 0.13 && (at[2] - 0.25).abs() < 0.001 && at[3] > 0.38;
            Ok(Outcome { pass, measured: all_near(&at, &[], 0.0, "s").measured })
        }),
        behaves("sequencer.swing-channel-off", SEQUENCER, RACK, "full global swing with the channel's swing at 0 % moves nothing", |lab| {
            let at = played(lab, &[0, STEP, 2 * STEP], 4, |p| {
                p.swing = Some(128);
                p.channels[0].misc.swing = 0.0;
            })?;
            Ok(all_near(&at, &[0.0, 0.125, 0.25], 0.001, "s"))
        }),
        behaves("sequencer.swing-global-off", SEQUENCER, RACK, "no global swing with the channel's swing at 100 % moves nothing", |lab| {
            let at = played(lab, &[0, STEP, 2 * STEP], 4, |p| {
                p.swing = Some(0);
                p.channels[0].misc.swing = 1.0;
            })?;
            Ok(all_near(&at, &[0.0, 0.125, 0.25], 0.001, "s"))
        }),
        behaves("sequencer.cut-group", SEQUENCER, MISC, "a channel is silenced when one plays that cuts its group, not the other way round", |lab| {
            let (long, short) = (lab.constant(4.0)?, tick(lab)?);
            let render = |swap: bool| {
                let mut channels = vec![sampler(0, long.clone()), sampler(1, short.clone())];
                let (cutter, cut) = if swap { (0, 1) } else { (1, 0) };
                channels[cutter].misc.cut = 1;
                channels[cut].misc.cut_by = 1;
                lab.render(&song(channels, vec![note(0, 0, 0, 60), note(1, 2 * BEAT, 0, 60)], 8))
            };
            let after = |a: &Audio| db(rms(a.left_between(1.3, 1.8)));
            let (cut, kept) = (after(&render(false)?), after(&render(true)?));
            Ok(Outcome { pass: cut < -90.0 && kept > -30.0, measured: format!("{cut:.1} dB after the cut, {kept:.1} dB with the groups swapped") })
        }),
        behaves("sequencer.echo-pitch", SEQUENCER, MISC, "each echo adds the echo pitch again (+2, +4 semitones here)", |lab| {
            let audio = tone(lab, vec![note(0, 0, STEP, 60)], |c| {
                // The tone lasts a step, the echoes come a beat apart.
                c.envelopes[os_model::Envelope::VOLUME] = short_envelope();
                c.misc.echo = os_model::Echo { feed: 0.5, time: 0.5, pitch: 200.0 / 1200.0, echoes: 2, ..Default::default() };
            })?;
            let at = |beat: f64| semitones(&audio, beat * 0.5 + 0.02, beat * 0.5 + 0.1);
            Ok(all_near(&[at(0.0)?, at(1.0)?, at(2.0)?], &[0.0, 2.0, 4.0], 0.05, "semitones"))
        }),
        behaves("sequencer.echo-level", SEQUENCER, MISC, "with the feedback knob centred, echoes are as loud as the note", |lab| {
            let audio = tone(lab, vec![note(0, 0, STEP, 60)], |c| {
                c.envelopes[os_model::Envelope::VOLUME] = short_envelope();
                c.misc.echo = os_model::Echo { feed: 0.5, time: 0.5, echoes: 2, ..Default::default() };
            })?;
            let level = |beat: f64| db(rms(audio.left_between(beat * 0.5 + 0.02, beat * 0.5 + 0.1)));
            Ok(all_near(&[level(1.0) - level(0.0), level(2.0) - level(0.0)], &[0.0, 0.0], 0.1, "dB"))
        }),
        behaves("piano-roll.octave", "Piano roll", "pianoroll.htm", "a note 12 keys up plays an octave higher", |lab| {
            let audio = tone(lab, vec![note(0, 0, BEAT, 60), note(0, 4 * BEAT, BEAT, 72)], |c| c.misc.mono = true)?;
            Ok(all_near(&[semitones(&audio, 0.1, 0.4)?, semitones(&audio, 2.1, 2.4)?], &[0.0, 12.0], 0.02, "semitones"))
        }),
        behaves("piano-roll.slide-silent", "Piano roll", "pianoroll.htm", "a slide note makes no sound of its own", |lab| {
            let slide = Note { flags: 0x4000 | Note::SLIDE, ..note(0, 0, BEAT, 72) };
            let audio = tone(lab, vec![slide], |_| {})?;
            let level = db(rms(&audio.left));
            Ok(Outcome { pass: level < -90.0, measured: format!("{level:.1} dB") })
        }),
        behaves("piano-roll.slide-target", "Piano roll", "pianoroll.htm", "a slide moves the note it overlaps to the slide's pitch by the slide's end", |lab| {
            let slide = Note { flags: 0x4000 | Note::SLIDE, ..note(0, BEAT, BEAT, 67) };
            let audio = tone(lab, vec![note(0, 0, 6 * BEAT, 60), slide], |_| {})?;
            Ok(all_near(&[semitones(&audio, 0.1, 0.4)?, semitones(&audio, 1.1, 1.6)?], &[0.0, 7.0], 0.05, "semitones"))
        }),
        behaves("playlist.position", "Playlist", "playlist.htm", "clips play where they are placed, and muted ones do not", |lab| {
            let mut project = clip_song(tick(lab)?, 4);
            let clips = &mut project.arrangements[0].clips;
            clips.clear();
            for (k, muted) in [(0, false), (1, true), (2, false)] {
                let mut c = Clip::new(k * BEAT, BEAT / 4, 1, ClipSource::Channel(0));
                c.set_id(k + 1);
                c.muted = muted;
                clips.push(c);
            }
            Ok(all_near(&lab.render(&project)?.onsets(0.02, 0.01), &[0.0, 1.0], 0.001, "s"))
        }),
        behaves("automation.level", "Automation", "playlist_automationclip.htm", "an automation clip drives its target: a straight line reaches the middle halfway", |lab| {
            // The master's fader from 0.2 to 0.6 over four beats, against the fader standing at 0.4.
            let mut automation = os_flp::project::new_automation(1, target::mixer(0, target::MIXER_VOLUME), 0.2, 4.0);
            let point = |beat, value, flag| AutoPoint { flag, ..AutoPoint::new(beat, value) };
            automation.points = vec![point(0.0, 0.2, 0), point(4.0, 0.6, 2)];
            let sample = lab.constant(2.0)?;
            let mut project = song(vec![channel(0, ChannelKind::AudioClip, Some(sample.clone())), channel(1, ChannelKind::Automation, None)], vec![], 4);
            // An automation clip's range is its channel's: from the pan knob's place to the volume knob's.
            (project.channels[1].pan, project.channels[1].volume) = (-1.0, 1.0);
            let mut clip = Clip::new(0, 4 * BEAT, 3, ClipSource::Channel(1));
            clip.set_id(9);
            project.arrangements[0].clips.push(clip);
            project.automations = vec![automation];
            let moving = lab.render(&project)?;
            let mut still = clip_song(sample, 4);
            still.mixer[0].volume = Some(0.4);
            let still = lab.render(&still)?;
            let level = |a: &Audio| db(rms(a.left_between(0.99, 1.01)));
            Ok(near(level(&moving) - level(&still), 0.0, 0.2, "dB from the fader's level"))
        }),
    ]
}

/// A volume envelope that ends the note quickly once it is released.
fn short_envelope() -> os_model::Envelope {
    os_model::Envelope { enabled: true, delay: 100, attack: 100, hold: 100, decay: 100, sustain: 128, release: 100, ..Default::default() }
}
