// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `plugins`: the plugin of a channel (`slotIndex` -1), or in a mixer track's slot.

use super::mixer::put;
use super::{Answer, App, Args, Device, NOTHING, color, is, out_of_range, unknown};
use crate::app::State;
use crate::presets::PCmd;

/// Where a function's plugin index is, and its `useGlobalIndex`.
fn places(f: &str) -> (usize, usize) {
    match f {
        "isValid" | "getParamCount" | "getPresetCount" | "nextPreset" | "prevPreset" => (0, 2),
        "getPluginName" => (0, 3),
        "getColor" | "getName" | "getPadInfo" => (0, 4),
        "getParamName" | "getParamValue" | "getParamValueString" => (1, 3),
        "setParamValue" => (2, 5),
        _ => (0, usize::MAX),
    }
}

/// The hosted key of a plugin, by its place.
fn key(s: &State, index: i64, slot: i64, global: bool) -> Result<usize, String> {
    if slot < 0 {
        return super::channels::row(s, index, global);
    }
    let t = u16::try_from(index).ok().filter(|&t| t <= crate::edit::mixer::inserts(&s.session)).ok_or_else(out_of_range)?;
    let slots = crate::edit::mixer::track(&s.session, t).map_or(0, |m| m.slot_on.len());
    let k = u8::try_from(slot).ok().filter(|&k| usize::from(k) < slots).ok_or_else(out_of_range)?;
    Ok(crate::plugins::fx_key(t, k))
}

/// The name of the plugin itself; empty without one.
pub(super) fn plugin_name(s: &State, key: usize) -> String {
    if let Some(d) = s.session.plugins.descriptor(key) {
        return d.name;
    }
    match crate::plugins::fx_of(key) {
        Some((t, k)) => crate::edit::mixer::slot_name(&s.session, t, k).unwrap_or_default(),
        None => s.session.project.channels.get(key).and_then(|c| c.plugin.clone()).unwrap_or_default(),
    }
}

/// The name the user gave it, else its own.
fn shown_name(s: &State, key: usize) -> String {
    match crate::plugins::fx_of(key) {
        Some((t, k)) => crate::edit::mixer::slot_label(&s.session, t, k).unwrap_or_else(|| plugin_name(s, key)),
        None => crate::edit::rack::channel_name(&s.session, key),
    }
}

fn presets(s: &State, key: usize) -> Vec<crate::presets::Preset> {
    s.session.plugins.descriptor(key).map(|d| crate::presets::list(&s.session.settings, &d.name)).unwrap_or_default()
}

/// What `getPadInfo` tells of a drum pad (`midi.PAD_*`).
struct Pad {
    key: i64,
    color: i64,
    empty: bool,
    muted: bool,
}

/// The pads of the plugin with key `key`: those of the Lemon Drum Sampler, the one with pads.
#[cfg(feature = "stock-drum-sampler")]
fn pads(s: &State, key: usize) -> Vec<Pad> {
    use lemon_drum_sampler::state::{SW_MUTE, State as Drums};
    let all = s.session.plugins.drums_file_state(key).and_then(|b| Drums::parse(&b)).map(|d| d.pads()).unwrap_or_default();
    all.into_iter().map(|p| {
        let [r, g, b, _] = p.color.to_le_bytes();
        Pad { key: p.key.into(), color: color(Some(os_model::Rgb { r, g, b })), empty: p.sounding().next().is_none(), muted: p.switches & SW_MUTE != 0 }
    }).collect()
}

#[cfg(not(feature = "stock-drum-sampler"))]
fn pads(_: &State, _: usize) -> Vec<Pad> {
    Vec::new()
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    let (at, global) = places(f);
    let key = key(s, a.int(at)?, a.int(at + 1)?, a.on(global));
    if f == "isValid" {
        return is(key.is_ok_and(|k| !plugin_name(s, k).is_empty()));
    }
    let key = key?;
    let params = s.session.params.lists.get(&key).map_or(0, |l| l.params.len());
    let param = |i: usize| -> Result<usize, String> {
        usize::try_from(a.int(i)?).ok().filter(|&p| p < params).ok_or_else(|| "There is no such parameter".into())
    };
    match f {
        "getPluginName" => is(if a.on(2) { shown_name(s, key) } else { plugin_name(s, key) }),
        "getParamCount" => is(params),
        "getParamName" => is(crate::params_ui::param_name(s, key, param(0)?).unwrap_or_default()),
        "getParamValue" => is(crate::params_ui::param_value(s, key, param(0)?).unwrap_or(0.0)),
        "getParamValueString" => is(value_text(s, key, param(0)?)),
        "setParamValue" => {
            let id = crate::params::target_of(&s.session, key, param(1)?).ok_or_else(out_of_range)?;
            put(app, d, id, a.float(0)?, a.int(4)?)
        }
        "getColor" => match a.int(2)? {
            0 => is(match crate::plugins::fx_of(key) {
                Some((t, k)) => color(crate::edit::mixer::slot_color(&s.session, t, k)),
                None => color(s.session.project.channels.get(key).and_then(|c| c.color)),
            }),
            // The black keys dark, the white ones light.
            _ => is(if matches!(a.int(3)?.rem_euclid(12), 1 | 3 | 6 | 8 | 10) { 0 } else { 0xff_ffff }),
        },
        "getName" => match a.int(2)? {
            0 => is(crate::params_ui::param_name(s, key, param(3)?).unwrap_or_default()),
            1 => is(value_text(s, key, param(3)?)),
            2 => is(crate::rack::key_name(a.int(3)?.clamp(0, 131) as u16)),
            3 => is(shown_name(s, key)),
            6 => {
                let now = s.session.plugins.presets.get(&key);
                is(now.and_then(|p| p.file_stem()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            }
            // The voices' names and outputs are not known.
            _ => is(""),
        },
        "getPadInfo" => {
            let pads = pads(s, key);
            let option = a.int(2)?;
            if option == 0 {
                return is(pads.len());
            }
            let Some(p) = usize::try_from(a.int(3)?).ok().and_then(|i| pads.get(i)) else { return is(-1) };
            is(match option {
                1 => p.key,
                2 => p.color,
                3 => i64::from(p.empty),
                4 => i64::from(p.muted),
                _ => return Err("Unknown pad option".into()),
            })
        }
        "getPresetCount" => is(presets(s, key).len()),
        "nextPreset" | "prevPreset" => {
            let by = if f == "nextPreset" { 1 } else { -1 };
            let message = crate::presets_ui::run(app, PCmd::Step(key, by));
            if message.is_some() {
                app.state.message = message;
            }
            app.invalidate();
            NOTHING
        }
        _ => unknown(),
    }
}

fn value_text(s: &State, key: usize, index: usize) -> String {
    let level = crate::params_ui::param_value(s, key, index).unwrap_or(0.0);
    let t = crate::params::target_of(&s.session, key, index).map(os_model::target::decode);
    t.and_then(|t| crate::params_ui::value_text(s, t, level)).unwrap_or_else(|| format!("{:.0}%", level * 100.0))
}
