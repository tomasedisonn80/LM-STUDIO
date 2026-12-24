// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Controls by their event id, as scripts name them: the number that automation and events use for the same control
//! (`os_model::target`). The mixer's come as an offset (`midi.REC_Mixer_Vol`) on `mixer.getTrackPluginId`.

use os_model::target::{self, Target};

use super::{Answer, Args, App, Command, Value, edit, is};
use crate::app::State;
use crate::knobs::KnobId;
use crate::typein::Target as Control;

/// `midi.REC_MainVol` and the like are ids of their own; the mixer's offsets carry this.
const MIXER_BASE: u32 = 0x2000_0000;
/// Values with `midi.REC_FromMIDI` run from 0 to this.
pub(super) const MIDI_MAX: f64 = 1_073_741_824.0;
const FROM_MIDI: i64 = 64;
const UPDATE: i64 = 1;
const GET: i64 = 2;
const SHOW_HINT: i64 = 4;
/// `midi.REC_None`: no control.
pub(super) const NONE: i64 = 0x7fff_ffff;

/// The control that a script's event id names.
pub(super) fn id(v: i64) -> Option<u32> {
    let v = u32::try_from(v).ok().filter(|&v| i64::from(v) != NONE)?;
    // A plugin's parameters have no offset constant: they are counted from `getTrackPluginId` itself.
    Some(if (0x5000_0000..0x6000_0000).contains(&v) && v & 0x8000 != 0 { v + MIXER_BASE } else { v })
}

/// The first event id of mixer track `track`'s slot `slot`, for the offsets.
pub(super) fn plugin_id(track: u16, slot: u8) -> i64 {
    i64::from(u32::from(0x7000 + track * 64 + u16::from(slot)) << 16) - i64::from(MIXER_BASE)
}

/// The control as remote control sets it. A slot's switch and a channel's pitch have none (`set`).
pub(super) fn control(s: &State, t: Target) -> Option<Control> {
    let row = |ch: u16| s.session.project.channels.iter().position(|c| c.index == ch);
    Some(match t {
        Target::ChannelVolume(ch) => Control::Knob(KnobId::ChanVol(row(ch)?)),
        Target::ChannelPan(ch) => Control::Knob(KnobId::ChanPan(row(ch)?)),
        Target::ChannelOn(ch) => Control::RackLed(row(ch)?),
        Target::ChannelMixerTrack(ch) => Control::RackTrack(row(ch)?),
        Target::MixerVolume(m) => Control::Fader(m),
        Target::MixerPan(m) => Control::Knob(KnobId::MixPan(m)),
        Target::MixerSeparation(m) => Control::Knob(KnobId::MixSep(m)),
        Target::MixerEq(m, b, f) => Control::Knob(KnobId::Eq(m, b, f)),
        Target::MixerSend(m, to) => Control::Knob(KnobId::Send(m, to)),
        Target::SlotMix(m, k) => Control::Knob(KnobId::SlotMix(m, k)),
        Target::MainVolume => Control::Knob(KnobId::MasterVol),
        Target::MainPitch => Control::Knob(KnobId::MasterPitch),
        Target::MainSwing => Control::Knob(KnobId::Swing),
        Target::Tempo => Control::Tempo,
        _ => {
            let (key, index) = crate::params::key_of(&s.session, t)?;
            crate::params::link_target(&s.session, key, index)
        }
    })
}

/// The control's level, 0 to 1.
pub(super) fn level(s: &State, id: u32) -> Option<f64> {
    match target::decode(id) {
        Target::Tempo => crate::typein_ui::position(s, Control::Tempo),
        Target::ChannelPitch(ch) => {
            let cents = f64::from(s.session.project.channel(ch)?.pitch_cents);
            let (lo, hi) = target::point_range(Target::ChannelPitch(ch))?;
            Some((cents - lo) / (hi - lo))
        }
        t => crate::events::current_level(s, t),
    }
}

/// The stored values of the control's levels 0 and 1: what `mixer.getEventValue` counts in.
pub(super) fn range(s: &State, id: u32) -> (f64, f64) {
    let t = target::decode(id);
    target::point_range(t)
        .or_else(|| {
            let (key, index) = crate::params::key_of(&s.session, t)?;
            crate::params_ui::surface_point_range(s, key, index)
        })
        .unwrap_or((0.0, 65536.0))
}

/// Sets the control to `level` as moving it with a hardware controller does: undoable, and recorded.
pub(super) fn set(app: &mut App, id: u32, level: f64) -> Result<(), String> {
    let level = level.clamp(0.0, 1.0);
    let t = target::decode(id);
    let project = &app.state.session.project;
    match t {
        Target::ChannelPitch(ch) => {
            let (lo, hi) = target::point_range(t).unwrap_or((-4800.0, 4800.0));
            crate::mixer::track_ids(&mut app.state);
            let channel = app.state.session.project.channel(ch).ok_or_else(super::out_of_range)?.id.0;
            let mut c = Command::set_channel(channel);
            if let Command::SetChannel { pitch, .. } = &mut c {
                *pitch = Some((lo + level * (hi - lo)).round() as i32);
            }
            edit(app, "Channel pitch", vec![c]).map(drop)
        }
        Target::SlotOn(m, slot) => {
            if project.mixer.iter().all(|t| t.index != m) {
                return Err(super::out_of_range());
            }
            super::mixer::set_slot(app, m, slot, "Mixer slot on", |c| {
                if let Command::SetSlot { enabled, .. } = c {
                    *enabled = Some(level >= 0.5);
                }
            })
        }
        _ => {
            // Checked first: a knob of a track or channel that isn't there has no level.
            self::level(&app.state, id).ok_or("There is no control with this event id")?;
            let control = control(&app.state, t).ok_or("There is no control with this event id")?;
            app.remote_set(control, level as f32);
            Ok(())
        }
    }
}

/// The control's name.
pub(super) fn name(s: &State, id: u32) -> String {
    match control(s, target::decode(id)) {
        Some(Control::Param(key, index)) => crate::params_ui::param_name(s, key, index).unwrap_or_default(),
        Some(c) => crate::typein_ui::target_name(s, c),
        None => String::new(),
    }
}

/// `level` of the control as its hint shows it.
pub(super) fn text(s: &State, id: u32, level: f64) -> String {
    let Some(c) = control(s, target::decode(id)) else { return String::new() };
    if let Some(t) = crate::params_ui::value_text(s, target::decode(id), level) {
        return t;
    }
    match c {
        Control::Knob(k) => s.knob_text_at(k, level as f32),
        Control::Fader(m) => s.knob_text_at(KnobId::MixVol(m), level as f32),
        _ => None,
    }
    .unwrap_or_else(|| format!("{:.0}%", level * 100.0))
}

pub(super) fn hint(app: &mut App, id: u32) {
    if let Some(l) = level(&app.state, id) {
        app.state.message = Some(format!("{}: {}", name(&app.state, id), text(&app.state, id, l)));
        app.invalidate();
    }
}

/// `general.processRECEvent(eventId, value, flags)`: sets the control, or answers its value.
pub(super) fn process(app: &mut App, a: Args<'_>) -> Answer {
    let (value, flags) = (a.int(1)?, a.int(2)?);
    let Some(id) = id(a.int(0)?) else { return is(NONE) };
    let (lo, hi) = range(&app.state, id);
    if flags & UPDATE != 0 {
        let to = if flags & FROM_MIDI != 0 { value as f64 / MIDI_MAX } else { (value as f64 - lo) / (hi - lo) };
        set(app, id, to)?;
    }
    if flags & SHOW_HINT != 0 {
        hint(app, id);
    }
    if flags & (UPDATE | GET) == 0 {
        return is(value);
    }
    is(value_of(&app.state, id))
}

/// The control's value in its own unit; `NONE` for no such control.
pub(super) fn value_of(s: &State, id: u32) -> i64 {
    let (lo, hi) = range(s, id);
    level(s, id).map_or(NONE, |l| (lo + l * (hi - lo)).round() as i64)
}

/// The level that `value`, in the control's own unit, stands for.
pub(super) fn level_of(s: &State, id: u32, value: f64) -> f64 {
    let (lo, hi) = range(s, id);
    ((value - lo) / (hi - lo)).clamp(0.0, 1.0)
}

/// `channels.incEventValue(eventId, step, res)`: the value after `step` steps of `res` of the range, not set.
pub(super) fn incremented(s: &State, a: Args<'_>) -> Answer {
    let Some(id) = id(a.int(0)?) else { return is(NONE) };
    let Some(l) = level(s, id) else { return is(NONE) };
    let (lo, hi) = range(s, id);
    let to = (l + a.int(1)? as f64 * a.float(2)?).clamp(0.0, 1.0);
    is((lo + to * (hi - lo)).round() as i64)
}

/// `mixer.automateEvent(index, value, flags, speed, isIncrement, res)`: `value` runs over `midi.FromMIDI_Max`, or
/// with `isIncrement` counts steps of `res`.
pub(super) fn automate(app: &mut App, a: Args<'_>) -> Answer {
    let flags = a.int(2)?;
    let Some(id) = id(a.int(0)?) else { return is(NONE) };
    let now = level(&app.state, id).ok_or("There is no control with this event id")?;
    let to = if a.on(4) { now + a.int(1)? as f64 * a.float(5)? }
    else if flags & FROM_MIDI != 0 { a.int(1)? as f64 / MIDI_MAX }
    else { level_of(&app.state, id, a.int(1)? as f64) };
    if flags & UPDATE != 0 {
        set(app, id, to)?;
    }
    if flags & SHOW_HINT != 0 {
        hint(app, id);
    }
    Ok(Value::Int(value_of(&app.state, id)))
}
