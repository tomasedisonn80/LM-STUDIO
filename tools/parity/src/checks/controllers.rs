// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of the controllers that notes play, Fruity Envelope Controller and Fruity Keyboard Controller,
//! and of two small mixer effects, Fruity Free Filter and Fruity Mute 2.

use os_model::{ChannelKind, ControllerLink, target};

use super::newer_effects::{Settings, add, gain};
use super::{Check, Outcome, all_near, behaves};
use crate::compare::{db, rms};
use crate::lab::{Lab, channel, note, sampler, song};
use crate::player::Value::{At, Near, To};
use crate::player::{Player, Press, Value, press};

const ENVELOPES: &str = "Fruity Envelope Controller";
const KEYS: &str = "Fruity Keyboard Controller";

fn instrument(to: &mut Vec<Check>, id: &str, page: &str, expected: &str, measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static) {
    to.push(behaves(&format!("instruments.{id}"), "Instruments", &format!("plugins/{}.htm", page.replace(' ', "%20")), expected, measure));
}

/// The first articulator's value at these times.
fn first(settings: &[(&str, Value)], notes: &[Press], times: &[f64]) -> Result<Vec<f64>, String> {
    Player::instrument(ENVELOPES)?.with(settings)?.output(0, notes, times)
}

/// The keyboard controller's output `k` at these times.
fn keys(k: usize, settings: &[(&str, Value)], notes: &[Press], times: &[f64]) -> Result<Vec<f64>, String> {
    Player::instrument(KEYS)?.with(settings)?.output(k, notes, times)
}

/// Sources that follow the key or the velocity alone.
const BY_KEY: [(&str, Value); 2] = [("Articulator 1 uses Envelope", At(0.0)), ("Articulator 1 uses Key", At(1.0))];
const BY_VELOCITY: [(&str, Value); 2] = [("Articulator 1 uses Envelope", At(0.0)), ("Articulator 1 uses Velocity", At(1.0))];

/// A constant sound whose channel volume follows a controller on another channel that plays `key`: its level in dB.
fn linked(lab: &Lab, key: u16) -> Result<f64, String> {
    let mut controller = channel(0, ChannelKind::Plugin, None);
    controller.plugin = Some(KEYS.into());
    controller.plugin_state = Some(Vec::new());
    let mut p = song(vec![controller, sampler(1, lab.constant(3.0)?)], vec![note(0, 0, 384, key), note(1, 0, 384, 60)], 4);
    p.controller_links.push(ControllerLink::new(0, 0, target::channel(1, target::CHANNEL_VOLUME)));
    let out = lab.render(&p)?;
    if out.left.len() > 10 * out.rate as usize {
        return Err("the song does not end while a controller is in it".into());
    }
    Ok(db(rms(out.left_between(1.0, 1.5))))
}

fn filter(kind: &'static str, more: Settings) -> Result<Vec<f64>, String> {
    let settings = [&[("Filter type", To(kind)), ("Frequency", Near(1000.0))], more].concat();
    [100.0, 1000.0, 10000.0].into_iter().map(|hz| Ok(gain("Lemon Tone Filter", &settings, hz, 0.1)?.0)).collect()
}

pub fn checks() -> Vec<Check> {
    let mut list = Vec::new();
    let c = &mut list;
    envelopes(c);
    keyboard(c);
    effects(c);
    list
}

fn envelopes(c: &mut Vec<Check>) {
    instrument(c, "envelope-controller-envelope", ENVELOPES, "In Envelope Controller a key starts an envelope: up, down to a level it holds, and to nothing after the key", |_| {
        let v = first(&[], &[press(60, 0.0, 2.0)], &[0.1, 1.0, 1.9, 4.0])?;
        let pass = v[0] > v[1] && (v[1] - v[2]).abs() < 0.01 && v[1] > 0.1 && v[3] < 0.01;
        Ok(Outcome { pass, measured: format!("{v:.2?}") })
    });
    instrument(c, "envelope-controller-key", ENVELOPES, "Envelope Controller's keyboard mapping gives a value by the key's position", |_| {
        let notes = [press(0, 0.0, 0.4), press(64, 0.5, 0.9), press(127, 1.0, 1.4)];
        Ok(all_near(&first(&BY_KEY, &notes, &[0.2, 0.7, 1.2])?, &[0.0, 0.5, 1.0], 0.01, "of full"))
    });
    instrument(c, "envelope-controller-velocity", ENVELOPES, "Envelope Controller's velocity mapping gives a value by how hard the key is played", |_| {
        let notes = [Press { velocity: 0.25, ..press(60, 0.0, 0.4) }, Press { velocity: 0.75, ..press(60, 0.5, 0.9) }];
        Ok(all_near(&first(&BY_VELOCITY, &notes, &[0.2, 0.7])?, &[0.25, 0.75], 0.01, "of full"))
    });
    instrument(c, "envelope-controller-modes", ENVELOPES, "Envelope Controller multiplies its sources in unipolar mode and adds them in bipolar mode", |_| {
        let both = |mode| {
            let on = [("Articulator 1 mode", To(mode)), ("Articulator 1 uses Envelope", At(0.0)), ("Articulator 1 uses Key", At(1.0)), ("Articulator 1 uses Velocity", At(1.0))];
            Ok::<_, String>(first(&on, &[Press { velocity: 0.75, ..press(64, 0.0, 1.0) }], &[0.5])?[0])
        };
        // Half and three quarters: multiplied, and as the distances 0 and a half from the middle, added.
        Ok(all_near(&[both("Unipolar")?, both("Bipolar")?], &[0.378, 0.754], 0.01, "of full"))
    });
    instrument(c, "envelope-controller-range", ENVELOPES, "Each of Envelope Controller's articulators answers only to its own keys", |_| {
        let set = [&BY_KEY[..], &[("Articulator 1 lowest key", At(60.0 / 127.0))]].concat();
        let v = first(&set, &[press(100, 0.0, 0.4), press(20, 0.5, 0.9)], &[0.2, 0.7])?;
        Ok(all_near(&v, &[100.0 / 127.0; 2], 0.01, "of full"))
    });
    instrument(c, "envelope-controller-mod-x", ENVELOPES, "Envelope Controller's X knob is one of its sources", |_| {
        let at = |x| first(&[("Articulator 1 uses Envelope", At(0.0)), ("Articulator 1 uses Mod X", At(1.0)), ("Modulation X", At(x))], &[press(60, 0.0, 1.0)], &[0.5]);
        Ok(all_near(&[at(0.2)?[0], at(0.9)?[0]], &[0.2, 0.9], 0.01, "of full"))
    });
}

fn keyboard(c: &mut Vec<Check>) {
    instrument(c, "keyboard-controller-note", KEYS, "Keyboard Controller's Note output gives each key its own value, rising with the keys at first", |_| {
        let notes = [press(0, 0.0, 0.4), press(64, 0.5, 0.9), press(127, 1.0, 1.4)];
        Ok(all_near(&keys(0, &[], &notes, &[0.2, 0.7, 1.2])?, &[0.0, 64.0 / 127.0, 1.0], 0.001, "of full"))
    });
    instrument(c, "keyboard-controller-velocity", KEYS, "Keyboard Controller's Velocity output follows how hard keys are played", |_| {
        let notes = [Press { velocity: 0.25, ..press(60, 0.0, 0.4) }, Press { velocity: 0.75, ..press(60, 0.5, 0.9) }];
        Ok(all_near(&keys(1, &[], &notes, &[0.2, 0.7])?, &[0.25, 0.75], 0.01, "of full"))
    });
    instrument(c, "keyboard-controller-attack", KEYS, "Keyboard Controller's Attack is the time the Note output takes to a new value", |_| {
        let notes = [press(0, 0.0, 0.4), press(127, 0.5, 9.0)];
        let v = keys(0, &[("Time to a key's value", At(0.5))], &notes, &[0.4, 0.55, 8.9])?;
        let pass = v[0] == 0.0 && v[1] > 0.0 && v[1] < 0.9 && v[2] == 1.0;
        Ok(Outcome { pass, measured: format!("{v:.2?}") })
    });
    instrument(c, "keyboard-controller-note-off", KEYS, "Keyboard Controller goes to another value when the key is let go only with Note off on", |_| {
        let after = |on| keys(0, &[("A value after a key", At(on))], &[press(127, 0.0, 0.5)], &[0.4, 0.9]);
        Ok(all_near(&[after(0.0)?, after(1.0)?].concat(), &[1.0, 1.0, 1.0, 0.0], 0.001, "of full"))
    });
    instrument(c, "keyboard-controller-link", KEYS, "A controller in the Channel Rack drives a control linked to it", |lab| {
        let (low, high) = (linked(lab, 32)?, linked(lab, 127)?);
        Ok(Outcome { pass: high > low + 6.0 && low > -60.0, measured: format!("the linked volume gives {low:.1} dB with a low key and {high:.1} dB with the highest") })
    });
}

fn effects(c: &mut Vec<Check>) {
    const FILTER: &str = "Fruity Free Filter";
    add(c, "free-filter-passes", FILTER, "Free Filter's low, band and high pass keep their part of the sound", |_| {
        let mut v = filter("Low pass", &[])?;
        v.extend(filter("Band pass", &[])?);
        v.extend(filter("High pass", &[])?);
        let kept = [v[0], v[4], v[8]].iter().all(|x| x.abs() < 1.0);
        let cut = [v[2], v[3], v[5], v[6]].iter().all(|x| *x < -12.0);
        Ok(Outcome { pass: kept && cut, measured: format!("{v:.1?} dB at 100 Hz, 1 and 10 kHz of each") })
    });
    add(c, "free-filter-notch", FILTER, "Free Filter's notch takes out its frequency and leaves the rest", |_| {
        let v = filter("Notch", &[])?;
        Ok(Outcome { pass: v[0].abs() < 1.0 && v[1] < -25.0 && v[2].abs() < 1.0, measured: format!("{v:.1?} dB at 100 Hz, 1 and 10 kHz") })
    });
    add(c, "free-filter-gain", FILTER, "Free Filter's gain raises the lows, the frequency or the highs with its shelves and peaking type", |_| {
        let up: Settings = &[("Gain (shelves and peaking)", Near(12.0))];
        let v = [filter("Low shelf", up)?, filter("Peaking", up)?, filter("High shelf", up)?].concat();
        Ok(all_near(&v, &[12.0, 6.0, 0.0, 0.0, 12.0, 0.0, 0.0, 6.0, 12.0], 1.0, "dB"))
    });
    add(c, "free-filter-gain-only-there", FILTER, "Free Filter's gain does nothing to its other types", |_| {
        let off = |g| filter("Low pass", &[("Gain (shelves and peaking)", Near(g))]);
        let (a, b) = (off(0.0)?, off(15.0)?);
        Ok(all_near(&b, &a, 0.01, "dB"))
    });
    add(c, "mute-2-sides", "Fruity Mute 2", "Mute 2 silences the left side, the right side or both", |_| {
        let of = |side| gain("Lemon Mute", &[("Mute", To("On")), ("Sides to mute", To(side))], 440.0, 0.3);
        let (l, r, both) = (of("Left")?, of("Right")?, of("Both")?);
        let pass = l.0 < -90.0 && l.1.abs() < 0.1 && r.0.abs() < 0.1 && r.1 < -90.0 && both.0.max(both.1) < -90.0;
        Ok(Outcome { pass, measured: format!("left {l:.0?}, right {r:.0?}, both {both:.0?} dB") })
    });
}
