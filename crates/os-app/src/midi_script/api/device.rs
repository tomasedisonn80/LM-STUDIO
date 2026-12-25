// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `device`: the script's own device, its output, the other devices' scripts, and the links of its controls.

use std::time::{Duration, Instant};

use os_model::target;

use super::super::{Job, MAX_DISPATCHED, Repeat, output, send, watch};
use super::{Answer, App, Args, Device, NOTHING, Value, events, is, out_of_range, unknown};
use crate::midi_cfg::{self as cfg, Switch};
use crate::remote::{self, Controller, Link};

/// A control's number (`midi.EncodeRemoteControlID`): the controller, the MIDI channel from bit 16, the port plus one
/// from bit 22.
fn decode(control: i64) -> (Option<u8>, u8, Controller) {
    let port = u8::try_from((control >> 22) - 1).ok();
    (port, (control >> 16 & 15) as u8, Controller::Cc7((control & 127) as u8))
}

/// The event id of what control `control` is linked to.
pub(super) fn linked(app: &App, control: i64) -> Option<u32> {
    let (port, ch, controller) = decode(control);
    let link = app.active_remote_links().into_iter().map(|l| l.1).find(|l| l.hears(port, ch, controller))?;
    id_of(app, link.target)
}

/// A remote control target as an event id.
fn id_of(app: &App, t: crate::typein::Target) -> Option<u32> {
    use crate::knobs::KnobId as K;
    use crate::typein::Target as T;
    let s = &app.state;
    let channel = |r: usize, field| Some(target::channel(s.session.project.channels.get(r)?.index, field));
    match t {
        T::Knob(K::ChanVol(r)) => channel(r, 0),
        T::Knob(K::ChanPan(r)) => channel(r, 1),
        T::RackLed(r) => channel(r, 7),
        T::RackTrack(r) => channel(r, 8),
        T::Fader(m) | T::Knob(K::MixVol(m)) => Some(target::mixer(m, 0xC0)),
        T::Knob(K::MixPan(m)) => Some(target::mixer(m, 0xC1)),
        T::Knob(K::MixSep(m)) => Some(target::mixer(m, 0xC2)),
        T::Knob(K::Eq(m, b, f)) => Some(target::mixer(m, 0xD0 + f * 8 + b)),
        T::Knob(K::Send(m, to)) => Some(target::send(m, to)),
        T::Knob(K::SlotMix(m, k)) => Some(target::slot(m, k, target::SLOT_MIX)),
        T::Knob(K::MasterVol) => Some(target::MAIN_VOLUME),
        T::Knob(K::MasterPitch) => Some(target::MAIN_PITCH),
        T::Knob(K::Swing) => Some(target::MAIN_SWING),
        T::Tempo => Some(target::TEMPO),
        T::Param(key, index) => crate::params::target_of(&s.session, key, index),
        T::MemberParam(m, k, id, index) => {
            let key = crate::edit::container::member_key(&s.session, crate::container::place_key(m, k), id)?;
            crate::params::target_of(&s.session, key, index)
        }
        _ => None,
    }
}

/// A packed message's three bytes.
fn unpack(v: i64) -> [u8; 3] {
    [v as u8, (v >> 8) as u8 & 127, (v >> 16) as u8 & 127]
}

/// A short message as long as its kind is.
fn message(b: [u8; 3]) -> Result<Vec<u8>, String> {
    let len = match b[0] {
        0x80..=0xbf | 0xe0..=0xef | 0xf2 => 3,
        0xc0..=0xdf | 0xf1 | 0xf3 => 2,
        0xf6 | 0xf8..=0xff => 1,
        _ => return Err("Not a MIDI message".into()),
    };
    Ok(b[..len].to_vec())
}

/// The status and data bytes of an event that a script passes (`_fields` of `host.py`).
pub(super) fn event(v: &Value) -> Result<[u8; 3], String> {
    let Value::Tuple(f) = v else { return Err("Expected an eventData".into()) };
    let byte = |i: usize| f.get(i).and_then(Value::int).unwrap_or(0) as u8;
    Ok([byte(0), byte(1) & 127, byte(2) & 127])
}

/// The inputs whose scripts take messages from the script named `sender` (`# receiveFrom=`).
fn receivers(app: &App, d: &Device) -> Vec<String> {
    let takes = |k: &super::super::Kind| k.receive_from.as_ref().is_some_and(|f| f.trim_matches('"') == d.kind.name);
    app.midi_script.devices.iter().filter(|s| s.device.as_ref().is_some_and(|x| takes(&x.kind))).map(|s| s.input.clone()).collect()
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    let settings = &app.state.session.settings;
    match f {
        "dispatch" => {
            let i = usize::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            let to = receivers(app, d).into_iter().nth(i).ok_or_else(out_of_range)?;
            let (bytes, sysex) = (unpack(a.int(1)?), a.get(2)?.bytes());
            if let Some(to) = app.midi_script.each().find(|x| x.input == to)
                && to.queue.len() < MAX_DISPATCHED
            {
                let at = Instant::now();
                to.queue.push_back(match sysex {
                    Some(data) => Job::SysEx(data, at),
                    None => Job::Midi { bytes, at, play: None },
                });
            }
            NOTHING
        }
        "dispatchReceiverCount" => is(receivers(app, d).len()),
        "dispatchGetReceiverPortNumber" => {
            let i = usize::try_from(a.int(0)?).map_err(|_| out_of_range())?;
            let to = receivers(app, d).into_iter().nth(i).ok_or_else(out_of_range)?;
            is(cfg::input(settings, &to).port.map_or(-1, i64::from))
        }
        "isAssigned" | "isMidiOutAssigned" => is(output(app, &d.input).is_some()),
        "getPortNumber" => is(i32::from(d.port)),
        "getName" => is(d.input.clone()),
        "midiOutMsg" => {
            // One packed number, or the kind, the channel and the data bytes.
            let bytes = match a.int(1)? {
                -1 => unpack(a.int(0)?),
                ch => {
                    let byte = |v: i64| u8::try_from(v).ok().filter(|&v| v < 128).ok_or("MIDI data is from 0 to 127");
                    let ch = u8::try_from(ch).ok().filter(|&c| c < 16).ok_or("A MIDI channel is from 0 to 15")?;
                    [a.int(0)? as u8 & 0xf0 | ch, byte(a.int(2)?)?, byte(a.int(3)?)?]
                }
            };
            send(app, d, message(bytes)?);
            NOTHING
        }
        "midiOutNewMsg" => {
            let (slot, v) = (a.int(0)?, a.int(1)?);
            let bytes = message(unpack(v))?;
            if d.slots.get(&slot) != Some(&v) && send(app, d, bytes) {
                d.slots.insert(slot, v);
            }
            NOTHING
        }
        "midiOutSysex" => {
            let data = a.get(0)?.bytes().ok_or("Expected bytes")?;
            send(app, d, sysex(data)?);
            NOTHING
        }
        "sendMsgGeneric" => {
            // The text goes out when it differs from the last one, from the first character that does.
            let (text, last) = (a.str(1)?.to_string(), a.str(2)?);
            if text != last {
                let mut data = a.get(0)?.bytes().ok_or("Expected bytes")?;
                let same = text.chars().zip(last.chars()).take_while(|(x, y)| x == y).count();
                let same = if text.chars().count() == last.chars().count() { same } else { 0 };
                data.push((a.int(3)? + same as i64) as u8 & 127);
                data.extend(text.chars().skip(same).map(|c| if c.is_ascii() { c as u8 } else { b'?' }));
                data.push(0xf7);
                send(app, d, sysex(data)?);
            }
            is(text)
        }
        "directFeedback" => {
            let bytes = message(event(a.get(0)?)?)?;
            send(app, d, bytes);
            NOTHING
        }
        "repeatMidiEvent" => {
            let bytes = event(a.get(0)?)?;
            let ms = |v: i64| Duration::from_millis(v.clamp(10, 60_000) as u64);
            d.repeat = Some(Repeat { bytes, next: Instant::now() + ms(a.int(1)?), every: ms(a.int(2)?) });
            NOTHING
        }
        "stopRepeatMidiEvent" => {
            d.repeat = None;
            NOTHING
        }
        "getMasterSync" | "setMasterSync" => {
            let Some(out) = output(app, &d.input) else { return if f == "getMasterSync" { is(false) } else { NOTHING } };
            let mut c = cfg::output(settings, &out);
            if f == "getMasterSync" {
                return is(c.sync && Switch::MasterSync.on(settings));
            }
            c.sync = a.on(0);
            cfg::set_output(settings, &out, c);
            NOTHING
        }
        "getDeviceID" => is(d.id.clone()),
        "processMIDICC" => {
            let [status, cc, v] = event(a.get(0)?)?;
            is(status & 0xf0 == 0xb0 && app.remote_cc(&d.input, status & 15, cc, v))
        }
        "forwardMIDICC" => {
            // To the plugin in front (1) or the selected channel's.
            let [status, d1, d2] = unpack(a.int(0)?);
            let row = match super::transport::focused(&app.state) {
                Some(crate::app::Win::Hosted(key)) if a.on(1) && crate::plugins::fx_of(key).is_none() => key,
                _ => app.state.selected_channel,
            };
            if row < app.state.session.project.channels.len() && (0x80..0xf0).contains(&status) {
                app.state.session.sync_live();
                app.state.session.live(crate::session::Live::Midi { row, bytes: [status, d1, d2], bend_cents: 200.0 });
            }
            NOTHING
        }
        "findEventID" => is(linked(app, a.int(0)?).map_or(events::NONE, i64::from)),
        "getLinkedValue" => {
            let id = events::id(a.int(0)?);
            is(id.and_then(|id| events::level(&app.state, id)).unwrap_or(-1.0))
        }
        "getLinkedValueString" => {
            let s = &app.state;
            is(events::id(a.int(0)?).and_then(|id| Some(events::text(s, id, events::level(s, id)?))).unwrap_or_default())
        }
        "getLinkedParamName" => is(events::id(a.int(0)?).map_or(String::new(), |id| events::name(&app.state, id))),
        "getLinkedInfo" => {
            use os_model::target::Target as T;
            const CENTERED: i64 = 4;
            let id = events::id(a.int(0)?).filter(|&id| events::level(&app.state, id).is_some());
            is(id.map_or(-1, |id| match target::decode(id) {
                T::ChannelPan(_) | T::MixerPan(_) | T::MixerSeparation(_) | T::ChannelPitch(_) | T::MainPitch | T::MixerEq(_, _, 0) => CENTERED,
                _ => 0,
            }))
        }
        "linkToLastTweaked" => {
            let (cc, ch) = (a.int(0)?, a.int(1)?);
            let id = events::id(a.int(3)?);
            let target = match id {
                Some(id) => events::control(&app.state, target::decode(id)),
                None => app.state.tweaks.first().cloned().and_then(|t| app.tweak_automation(&t)).and_then(|t| events::control(&app.state, target::decode(t.0))),
            };
            let Some(target) = target else { return is(1) };
            let mut link = Link::new((ch & 15) as u8, (cc & 127) as u8, target);
            link.port = u8::try_from(d.port).ok();
            if app.active_remote_links().iter().any(|l| l.1.hears(link.port, link.ch, link.controller)) {
                return is(2);
            }
            remote::add(&app.state.session.settings, link, false);
            app.sync_remote_links();
            is(0)
        }
        "getLinkedChannel" => is(events::id(a.int(0)?).and_then(|id| match id {
            0..0x1000_0000 => app.state.session.project.channels.iter().position(|c| u32::from(c.index) == id >> 16),
            _ => None,
        }).map_or(-1, |r| r as i64)),
        "getIdleElapsed" => is(d.idle_at.elapsed().as_secs_f64()),
        // A refresh of everything that the script does not wait for, and its end.
        "createRefreshThread" => {
            d.refresh = watch::ALL;
            NOTHING
        }
        "destroyRefreshThread" => {
            d.refresh = 0;
            NOTHING
        }
        "fullRefresh" => {
            d.slots.clear();
            d.refresh = watch::ALL;
            NOTHING
        }
        "isDoubleClick" => {
            const APART: Duration = Duration::from_millis(500);
            let i = a.int(0)?;
            let twice = d.clicked.is_some_and(|(x, t)| x == i && t.elapsed() < APART);
            d.clicked = (!twice).then(|| (i, Instant::now()));
            is(twice)
        }
        "setHasMeters" => {
            d.meters = true;
            NOTHING
        }
        // A surface's bank belongs to its script.
        "baseTrackSelect" => NOTHING,
        "hardwareRefreshMixerTrack" => {
            let i = a.int(0)?;
            d.call("OnDirtyMixerTrack", vec![Value::Int(i)]);
            for x in app.midi_script.each() {
                x.call("OnDirtyMixerTrack", vec![Value::Int(i)]);
            }
            NOTHING
        }
        _ => unknown(),
    }
}

/// A System Exclusive message, whole and with its end.
fn sysex(mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    if data.first() != Some(&0xf0) {
        return Err("A System Exclusive message starts with F0".into());
    }
    if data.last() != Some(&0xf7) {
        data.push(0xf7);
    }
    let inner = &data[1..data.len() - 1];
    if inner.iter().any(|&b| b > 127) || data.len() > 64 * 1024 {
        return Err("Not a System Exclusive message".into());
    }
    Ok(data)
}
