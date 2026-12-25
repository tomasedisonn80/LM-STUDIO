// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The functions of `os_script::API`, acting on the live project. Each module's `call` has every function of that
//! module; the interpreter has already filled in the parameters left out. An `Err` raises an exception in the script.
//! Those that stand for something Lemon Studio does not have take their arguments and return a neutral value
//! (docs/midi-controller-scripting.md lists them).

use os_script::Value;

use super::Device;
use crate::app::App;
use crate::control::Command;

mod channels;
mod device;
mod events;
mod gamepad;
mod general;
pub(super) mod launch_map;
mod mixer;
mod patterns;
mod playlist;
mod plugins;
pub(super) mod transport;
mod ui;

type Answer = Result<Value, String>;

/// A call's arguments.
#[derive(Clone, Copy)]
struct Args<'a>(&'a [Value]);

impl Args<'_> {
    fn get(&self, i: usize) -> Result<&Value, String> {
        self.0.get(i).ok_or_else(|| "Missing argument".into())
    }

    fn int(&self, i: usize) -> Result<i64, String> {
        self.get(i)?.int().ok_or_else(|| format!("Argument {} must be a number", i + 1))
    }

    fn float(&self, i: usize) -> Result<f64, String> {
        self.get(i)?.float().filter(|v| v.is_finite()).ok_or_else(|| format!("Argument {} must be a finite number", i + 1))
    }

    /// Whether argument `i` is there and true.
    fn on(&self, i: usize) -> bool {
        self.0.get(i).and_then(Value::int).unwrap_or(0) != 0
    }

    fn str(&self, i: usize) -> Result<&str, String> {
        self.get(i)?.str().ok_or_else(|| format!("Argument {} must be a string", i + 1))
    }

    /// A switch's new state: -1 the other one than `now`, else argument `i`.
    fn switch(&self, i: usize, now: bool) -> Result<bool, String> {
        Ok(match self.int(i)? {
            v if v < 0 => !now,
            v => v != 0,
        })
    }
}

/// `Ok` of a value scripts get.
fn is(v: impl Into<Value>) -> Answer {
    Ok(v.into())
}

const NOTHING: Answer = Ok(Value::None);

fn unknown() -> Answer {
    Err("Lemon Studio does not have this function".into())
}

fn out_of_range() -> String {
    "Index out of range".into()
}

/// The colour of things without one of their own.
const NO_COLOR: i64 = 0x48_51_56;

fn color(c: Option<os_model::Rgb>) -> i64 {
    c.map_or(NO_COLOR, |c| i64::from(c.r) << 16 | i64::from(c.g) << 8 | i64::from(c.b))
}

/// A script's colour (any bits above the 24 left out) as the commands take it.
fn hex(c: i64) -> String {
    format!("#{:06x}", c & 0xff_ffff)
}

/// One undo step named `name`.
fn edit(app: &mut App, name: &'static str, commands: Vec<Command>) -> Answer {
    crate::control_ui::command(&mut app.state, name, None, commands)?;
    app.invalidate();
    NOTHING
}

/// The `pmeFlags` of the events a script gets now.
pub(super) fn pme_flags(app: &App) -> i64 {
    const SYSTEM: i64 = 2;
    const SYSTEM_SAFE: i64 = 4;
    const FROM_MIDI: i64 = 32;
    SYSTEM | FROM_MIDI | if app.modal_open() { 0 } else { SYSTEM_SAFE }
}

/// Whether a hardware control that sent `to` (0..1) takes over control `id`, which is at `now`: at once without
/// pickup, else once it reaches or passes the value.
fn picks_up(d: &mut Device, id: u32, now: f64, to: f64, mode: i64) -> bool {
    let wanted = match mode {
        0 => false,
        1 => true,
        _ => crate::prefs::check(&crate::prefs::PICKUP),
    };
    const NEAR: f64 = 0.02;
    let (last, set) = d.pickup.get(&id).copied().map_or((None, None), |(l, s)| (Some(l), s));
    // Still where this control left it: it keeps hold.
    let holds = set.is_some_and(|v| (v - now).abs() < 0.004);
    let passes = last.is_some_and(|l: f64| (l.min(to)..=l.max(to)).contains(&now));
    let takes = !wanted || holds || passes || (to - now).abs() <= NEAR;
    d.pickup.insert(id, (to, takes.then_some(to)));
    takes
}

pub(super) fn call(app: &mut App, d: &mut Device, name: &str, args: &[Value]) -> Answer {
    let a = Args(args);
    let (module, function) = name.split_once('.').unwrap_or((name, ""));
    match module {
        "transport" => transport::call(app, d, function, a),
        "mixer" => mixer::call(app, d, function, a),
        "channels" => channels::call(app, d, function, a),
        "patterns" => patterns::call(app, function, a),
        "playlist" => playlist::call(app, function, a),
        "arrangement" => playlist::arrangement(app, function, a),
        "ui" => ui::call(app, function, a),
        "device" => device::call(app, d, function, a),
        "plugins" => plugins::call(app, d, function, a),
        "general" => general::call(app, function, a),
        "gamepad" => gamepad::call(app, d, function, a),
        "launchMapPages" => launch_map::call(app, d, function, a),
        _ => unknown(),
    }
}
