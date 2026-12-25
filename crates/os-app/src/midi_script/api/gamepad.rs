// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `gamepad`: the functions of gamepad scripts (`crate::gamepads`).

use std::sync::Arc;
use std::time::Instant;

use super::{Answer, App, Args, Device, NOTHING, is, unknown};
use crate::midi_in::{Ev, Msg};

/// Plays `msg` as from a MIDI device with the gamepad's name.
fn play(app: &mut App, d: &Device, msg: Msg) -> Answer {
    app.midi_ordinary(vec![Ev { dev: Arc::from(d.input.as_str()), msg, at: Instant::now() }]);
    NOTHING
}

/// MIDI channel 1 to 16, as people count them.
fn channel(a: Args<'_>) -> Result<u8, String> {
    Ok((a.int(0)?.clamp(1, 16) - 1) as u8)
}

fn data(v: i64) -> u8 {
    v.clamp(0, 127) as u8
}

pub(super) fn call(app: &mut App, d: &mut Device, f: &str, a: Args<'_>) -> Answer {
    match f {
        "makeMidiNote" => {
            let (ch, key, vel) = (channel(a)?, data(a.int(1)?), data(a.int(2)?));
            play(app, d, if vel == 0 { Msg::Off { ch, key, vel: 64 } } else { Msg::On { ch, key, vel } })
        }
        "axisValueAsCC" => {
            let x = a.float(2)?;
            let x = if a.on(3) { (x + 1.0) / 2.0 } else { x };
            play(app, d, Msg::Cc { ch: channel(a)?, n: data(a.int(1)?), v: (x.clamp(0.0, 1.0) * 127.0).round() as u8 })
        }
        "setDeadZone" => {
            let axis = usize::try_from(a.int(0)?).map_err(|_| super::out_of_range())?;
            d.held.set_dead_zone(axis, a.float(1)? as f32);
            NOTHING
        }
        "setRumble" => {
            app.state.gamepads.rumble(&d.input, a.float(0)? as f32, a.float(1)? as f32, a.int(2)?.clamp(0, 10_000) as u16);
            NOTHING
        }
        "getControllerType" => is(app.state.gamepads.get(&d.input).map_or(0, |p| crate::gamepads::type_of(p.kind))),
        // No system lets every program set the light bar.
        "setLightBarColor" => {
            for i in 0..3 {
                a.int(i)?;
            }
            NOTHING
        }
        _ => unknown(),
    }
}
