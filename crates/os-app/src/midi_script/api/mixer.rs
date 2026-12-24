// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `mixer`. Tracks are numbered as in the mixer: 0 the master, then the inserts, then the current track's.

use os_model::target;

use super::{Answer, App, Args, Command, Device, NOTHING, Value, color, edit, events, hex, is, out_of_range, picks_up, unknown};
use crate::app::{State, Win};
use crate::edit::mixer as model;

/// `Command::SetTrack` for track `$t` with the settings given.
macro_rules! track {
    ($app:expr, $t:expr, $name:literal, $($f:ident: $v:expr),+) => {{
        let values = ($(Some($v),)+);
        crate::mixer::track_ids(&mut $app.state);
        let id = model::track(&$app.state.session, $t).ok_or_else(out_of_range)?.id.0;
        let mut c = Command::set_track(id);
        if let Command::SetTrack { $($f,)+ .. } = &mut c {
            ($(*$f,)+) = values;
        }
        edit($app, $name, vec![c])
    }};
}

const EQ_GAIN: u8 = 0xD0;
const EQ_FREQUENCY: u8 = 0xD8;
const EQ_WIDTH: u8 = 0xE0;
const VOLUME: u8 = 0xC0;
const PAN: u8 = 0xC1;
const SEPARATION: u8 = 0xC2;

/// The number of tracks, with the master and the current one.
fn count(s: &State) -> u16 {
    model::inserts(&s.session) + 2
}

fn index(s: &State, v: i64) -> Result<u16, String> {
    u16::try_from(v).ok().filter(|&t| t < count(s)).ok_or_else(out_of_range)
}

fn slot(s: &State, t: u16, v: i64) -> Result<u8, String> {
    let slots = model::track(&s.session, t).map_or(10, |m| m.slot_on.len());
    u8::try_from(v).ok().filter(|&k| usize::from(k) < slots).ok_or_else(out_of_range)
}

fn band(v: i64) -> Result<u8, String> {
    u8::try_from(v).ok().filter(|&b| b < 3).ok_or_else(out_of_range)
}

/// Decibels of a fader's level (0.8 is 0 dB).
fn volume_db(level: f64) -> f64 {
    if level <= 0.0 { -700.0 } else { os_engine::laws::fader_gain(level).log10() * 20.0 }
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    // Those that don't name a track first.
    match f {
        "getTrackPluginId" => {
            let t = index(s, a.int(0)?)?;
            return is(events::plugin_id(t, slot(s, t, a.int(1)?)?));
        }
        "getEventValue" => {
            let Some(id) = events::id(a.int(0)?) else { return is(events::NONE) };
            return is(events::value_of(s, id));
        }
        "remoteFindEventValue" => {
            let id = super::device::linked(app, a.int(0)?);
            return is(id.and_then(|id| events::level(&app.state, id)).unwrap_or(-1.0));
        }
        "getEventIDName" => return is(events::id(a.int(0)?).map_or(String::new(), |id| events::name(s, id))),
        "getEventIDValueString" => {
            let value = a.int(1)? as f64;
            return is(events::id(a.int(0)?).map_or(String::new(), |id| events::text(s, id, events::level_of(s, id, value))));
        }
        // Smoothing happens in the engine: the control's value is the one it goes to.
        "getAutoSmoothEventValue" => return is(events::id(a.int(0)?).map_or(events::NONE, |id| events::value_of(s, id))),
        "automateEvent" => return events::automate(app, a),
        "getTrackInfo" => {
            return is(match a.int(0)? {
                0 => 0,
                1 => 1,
                2 => count(s) - 2,
                3 => count(s) - 1,
                _ => return Err("Unknown track type".into()),
            });
        }
        "trackCount" | "getTrackCount" => return is(count(s)),
        "getSongStepPos" => return is((f64::from(super::transport::position(s)) / super::transport::step_ticks(s)) as i64),
        "getCurrentTempo" => {
            let bpm = s.session.transport.tempo().filter(|_| s.session.transport.playing()).unwrap_or_else(|| s.tempo());
            // Whole numbers carry three decimals, as the tempo's events do.
            return if a.on(0) { is((bpm * 1000.0).round() as i64) } else { is(bpm) };
        }
        "setCurrentTempo" => {
            let bpm = if a.on(1) { a.float(0)? / 1000.0 } else { a.float(0)? };
            crate::typein_ui::set_tempo_in(&mut app.state, bpm, None);
            app.invalidate();
            return NOTHING;
        }
        "getRecPPS" => return is(super::transport::step_ticks(s) as i64),
        "getSongTickPos" => {
            let at = super::transport::position(s);
            return match a.int(0)? {
                1 => is(f64::from(at) / f64::from(s.session.project.ppq.max(1))),
                _ => is(at),
            };
        }
        "getLastPeakVol" => {
            let (l, r) = s.session.transport.peaks();
            return is(if a.on(0) { r } else { l });
        }
        "focusEditor" => {
            let t = index(s, a.int(0)?)?;
            let k = slot(s, t, a.int(1)?)?;
            app.open_fx(t, k);
            return NOTHING;
        }
        "getActiveEffectIndex" => {
            return Ok(match super::transport::focused(s) {
                Some(Win::Hosted(key)) => match crate::plugins::fx_of(key) {
                    Some((t, k)) => Value::Tuple(vec![t.into(), i32::from(k).into()]),
                    None => Value::None,
                },
                _ => Value::None,
            });
        }
        "trackNumber" => return is(s.selected_mixer),
        "selectAll" | "deselectAll" => {
            let last = count(s) - 2;
            if f == "selectAll" {
                select_only(app, 1);
                for t in 2..=last {
                    if !crate::mixer::is_selected(&app.state, t) {
                        crate::mixer::select(&mut app.state, t, true);
                    }
                }
            } else {
                let t = app.state.selected_mixer;
                select_only(app, t);
            }
            return NOTHING;
        }
        "afterRoutingChanged" => return NOTHING,
        "linkTrackToChannel" => {
            let to = s.selected_mixer;
            let spread = a.int(0)? == 1;
            crate::mixer::route_channels(&mut app.state, to, spread);
            app.invalidate();
            return NOTHING;
        }
        "linkChannelToTrack" => {
            let row = super::channels::row(s, a.int(0)?, false)?;
            let t = index(s, a.int(1)?)?;
            crate::rack::set_mixer_track(&mut app.state, row, t, None);
            if a.on(2) {
                select_only(app, t);
            }
            app.invalidate();
            return NOTHING;
        }
        "getEqBandCount" => return is(3),
        "getInputCount" => return is(inputs().len()),
        "getInputName" => {
            let i = usize::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            return is(inputs().get(i).ok_or_else(out_of_range)?.1.clone());
        }
        _ => {}
    }

    let t = index(s, a.int(0)?)?;
    let m = model::track(&s.session, t).ok_or_else(out_of_range)?;
    let id = |field: u8| target::mixer(t, field);
    match f {
        "isTrackPluginValid" => {
            let k = slot(s, t, a.int(1)?)?;
            is(model::slot_name(&s.session, t, k).is_some())
        }
        "isTrackSelected" => is(crate::mixer::is_selected(s, t)),
        "setTrackNumber" | "setActiveTrack" => {
            select_only(app, t);
            NOTHING
        }
        "selectTrack" => {
            crate::mixer::select(&mut app.state, t, true);
            app.invalidate();
            NOTHING
        }
        "getTrackName" => {
            let name = model::name(&s.session, t);
            is(match usize::try_from(a.int(1)?) {
                Ok(n) => name.chars().take(n).collect(),
                Err(_) => name,
            })
        }
        "setTrackName" => {
            let name = a.str(1)?.to_string();
            track!(app, t, "Mixer track name", name: name)
        }
        "getTrackColor" => is(color(m.color)),
        "setTrackColor" => {
            let c = hex(a.int(1)?);
            track!(app, t, "Mixer track color", color: c)
        }
        "getSlotColor" => {
            let k = slot(s, t, a.int(1)?)?;
            is(color(model::slot_color(&s.session, t, k)))
        }
        "setSlotColor" => {
            let (k, c) = (slot(s, t, a.int(1)?)?, hex(a.int(2)?));
            set_slot(app, t, k, "Mixer slot color", |cmd| {
                if let Command::SetSlot { color, .. } = cmd {
                    *color = Some(c);
                }
            })
            .map(Value::from)
        }
        "isTrackArmed" => is(m.armed),
        "armTrack" => {
            let on = !m.armed;
            track!(app, t, "Arm mixer track", armed: on)
        }
        "isTrackSolo" => is(solo(s, t)),
        "soloTrack" => {
            let on = a.switch(1, solo(s, t))?;
            // Modes 1 and 2 keep the tracks it is routed from or to on, which `alt` does.
            let mode = a.int(2)?;
            if on != solo(s, t) {
                crate::mixer::solo_set(&mut app.state, &[t], mode > 0, true);
                app.invalidate();
            }
            NOTHING
        }
        "isTrackEnabled" => is(m.enabled),
        "isTrackMuted" => is(!m.enabled),
        "isTrackAutomationEnabled" => {
            slot(s, t, a.int(1)?.max(0))?;
            is(true)
        }
        "enableTrack" => mute(app, t, None),
        "muteTrack" => {
            let muted = a.switch(1, !m.enabled)?;
            mute(app, t, Some(muted))
        }
        "isTrackMuteLock" => is(m.mute_lock),
        "getTrackVolume" => {
            let v = model::volume(&s.session, t);
            is(if a.on(1) { volume_db(v) } else { v })
        }
        "setTrackVolume" => put(app, d, id(VOLUME), a.float(1)?, a.int(2)?),
        "getTrackPan" => is(m.pan.unwrap_or(0.0)),
        "setTrackPan" => put(app, d, id(PAN), 0.5 + a.float(1)? / 2.0, a.int(2)?),
        "getTrackStereoSep" => is(events::level(s, id(SEPARATION)).unwrap_or(0.5) * 2.0 - 1.0),
        "setTrackStereoSep" => put(app, d, id(SEPARATION), 0.5 + a.float(1)? / 2.0, a.int(2)?),
        "setRouteTo" => {
            let to = index(s, a.int(1)?)?;
            let on = a.on(2);
            if on == model::send(&s.session, t, to).is_some() {
                return NOTHING;
            }
            if on && model::makes_loop(&s.session, t, to) {
                return Err("This route would make a loop".into());
            }
            send(app, t, to, on.then_some(0.8))
        }
        "setRouteToLevel" => {
            let to = index(s, a.int(1)?)?;
            let level = a.float(2)?.clamp(0.0, 1.0);
            if model::send(&s.session, t, to).is_none() {
                return Err("The track is not routed there".into());
            }
            send(app, t, to, Some(level))
        }
        "getRouteToLevel" => is(model::send(&s.session, t, index(s, a.int(1)?)?).unwrap_or(0.0)),
        "getRouteSendActive" => is(model::send(&s.session, t, index(s, a.int(1)?)?).is_some()),
        "getTrackPeaks" => {
            // Left, right, the louder of both; the inverted forms show silence as 1.
            let db = s.mixer.meters.get(usize::from(t)).map_or([f32::NEG_INFINITY; 2], |m| m.db);
            let level = |db: f32| if db <= -90.0 { 0.0 } else { 10f64.powf(f64::from(db) / 20.0) };
            let (l, r) = (level(db[0]), level(db[1]));
            is(match a.int(1)? {
                0 => l,
                1 => r,
                2 => l.max(r),
                3 => 1.0 - l.min(1.0),
                4 => 1.0 - r.min(1.0),
                _ => 1.0 - l.max(r).min(1.0),
            })
        }
        "getTrackRecordingFileName" => {
            is(s.session.rec_files.get(&t).and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
        }
        "getTrackDockSide" => is(i32::from(m.dock)),
        "isTrackSlotsEnabled" => is(m.slots_enabled),
        "enableTrackSlots" => {
            let on = a.switch(1, m.slots_enabled)?;
            track!(app, t, "Enable effect slots", effects_enabled: on)?;
            is(i32::from(on))
        }
        "isTrackRevPolarity" => is(m.polarity),
        "revTrackPolarity" => {
            let on = a.switch(1, m.polarity)?;
            track!(app, t, "Reverse polarity", polarity: on)?;
            is(i32::from(on))
        }
        "isTrackSwapChannels" => is(m.swap),
        "swapTrackChannels" => {
            let on = a.switch(1, m.swap)?;
            track!(app, t, "Swap left and right channels", swap: on)?;
            is(i32::from(on))
        }
        "getEqGain" => {
            let b = band(a.int(1)?)?;
            // Hundredths of a decibel.
            if a.on(2) { is(f64::from(m.eq[usize::from(b)][0]) / 100.0) } else { is(events::level(s, id(EQ_GAIN + b)).unwrap_or(0.5)) }
        }
        "getEqFrequency" => {
            let b = band(a.int(1)?)?;
            let level = events::level(s, id(EQ_FREQUENCY + b)).unwrap_or(0.0);
            if a.on(2) { is(os_dsp::mixer::eq_frequency(m.eq[usize::from(b)][1])) } else { is(level) }
        }
        "getEqBandwidth" => is(events::level(s, id(EQ_WIDTH + band(a.int(1)?)?)).unwrap_or(0.0)),
        "setEqGain" => put(app, d, id(EQ_GAIN + band(a.int(1)?)?), a.float(2)?, 0),
        "setEqFrequency" => put(app, d, id(EQ_FREQUENCY + band(a.int(1)?)?), a.float(2)?, 0),
        "setEqBandwidth" => put(app, d, id(EQ_WIDTH + band(a.int(1)?)?), a.float(2)?, 0),
        "getSlotCount" => is(m.slot_on.len()),
        "getPluginMixLevel" => is(m.slot_mix[usize::from(slot(s, t, a.int(1)?)?)]),
        "setPluginMixLevel" => {
            let k = slot(s, t, a.int(1)?)?;
            put(app, d, target::slot(t, k, target::SLOT_MIX), a.float(2)?, a.int(3)?)
        }
        "getPluginMuteState" => is(i32::from(m.slot_on[usize::from(slot(s, t, a.int(1)?)?)])),
        "setPluginMuteState" => {
            let k = slot(s, t, a.int(1)?)?;
            let on = a.switch(2, m.slot_on[usize::from(k)])?;
            events::set(app, target::slot(t, k, target::SLOT_ON), f64::from(u8::from(on)))?;
            NOTHING
        }
        "getTrackInput" => {
            let now = m.audio_in;
            is(inputs().iter().position(|i| i.0 == now).map_or(-1, |i| i as i64))
        }
        "setTrackInput" => {
            let to = match usize::try_from(a.int(1)?) {
                Ok(i) => inputs().get(i).ok_or_else(out_of_range)?.0,
                Err(_) => -1,
            };
            track!(app, t, "Track input", audio_in: to)
        }
        _ => unknown(),
    }
}

/// The audio inputs, as the track's input menu lists them.
fn inputs() -> Vec<(i32, String)> {
    let (pairs, single) = model::input_choices(crate::device::input_source().as_ref());
    pairs.into_iter().chain(single).collect()
}

fn solo(s: &State, t: u16) -> bool {
    model::track(&s.session, t).is_some_and(|m| m.enabled) && s.session.project.mixer.iter().all(|m| m.index == 0 || m.index == t || !m.enabled || m.mute_lock || m.index > model::inserts(&s.session))
}

/// Selects track `t` alone, and shows it.
pub(super) fn select_only(app: &mut App, t: u16) {
    crate::mixer::select(&mut app.state, t, false);
    app.scroll_mixer_track_into_view(t);
    app.invalidate();
}

/// Mutes track `t` or not; `None`: the other way than now.
pub(super) fn mute(app: &mut App, t: u16, muted: Option<bool>) -> Answer {
    let on = model::track(&app.state.session, t).ok_or_else(out_of_range)?.enabled;
    let to = muted.map_or(!on, |m| !m);
    if to == on {
        return NOTHING;
    }
    track!(app, t, "Mute mixer track", enabled: to)
}

/// Sets control `id` to `level`, once the hardware control has picked it up.
pub(super) fn put(app: &mut App, d: &mut Device, id: u32, level: f64, pickup: i64) -> Answer {
    let level = level.clamp(0.0, 1.0);
    let now = events::level(&app.state, id).ok_or_else(out_of_range)?;
    if picks_up(d, id, now, level, pickup) {
        events::set(app, id, level)?;
    }
    NOTHING
}

fn send(app: &mut App, from: u16, to: u16, level: Option<f64>) -> Answer {
    crate::mixer::track_ids(&mut app.state);
    let id = |t: u16| model::track(&app.state.session, t).map(|m| m.id.0).ok_or_else(out_of_range);
    let c = Command::SetSend { from: id(from)?, to: id(to)?, level };
    edit(app, "Mixer track routing", vec![c])
}

/// One undo step on slot `k` of track `t`: `change` fills in the command's settings.
pub(super) fn set_slot(app: &mut App, t: u16, k: u8, name: &'static str, change: impl FnOnce(&mut Command)) -> Result<(), String> {
    crate::mixer::track_ids(&mut app.state);
    let track = model::track(&app.state.session, t).ok_or_else(out_of_range)?.id.0;
    let mut c = Command::SetSlot {
        track, slot: k, enabled: None, mix: None, name: None, color: None, sidechain: None, auto_bypass: None, threaded: None,
    };
    change(&mut c);
    edit(app, name, vec![c]).map(drop)
}
