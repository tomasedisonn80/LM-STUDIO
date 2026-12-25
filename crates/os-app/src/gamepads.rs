// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Gamepads as controllers. While Enable gamepads is on (Settings > MIDI) the ones plugged in are listed with the MIDI
//! input devices, and one with a gamepad script chosen runs it (`crate::midi_script`); without a script it does
//! nothing. The scripts are documented in docs/midi-controller-scripting.md.

use std::collections::HashMap;

use os_gamepad::{Axis, Button, Event, Kind, Pad, Pads};
use os_script::Value;

use crate::app::App;
use crate::midi_cfg as cfg;
use crate::midi_in::InPort;
use crate::prefs;

pub use os_gamepad as pad;
pub use os_session::prefs::GAMEPADS;

/// A stick's rest is rarely exactly 0.
const DEAD: f32 = 0.05;

/// The gamepads, by the names they are listed with.
#[derive(Default)]
pub struct Gamepads {
    watch: Option<Pads>,
    pub list: Vec<(String, Pad)>,
}

/// What is kept for a gamepad's script.
#[derive(Debug, Default)]
pub(crate) struct Held {
    dead: HashMap<usize, f32>,
    /// The axes' values last sent.
    sent: HashMap<usize, f32>,
    /// The direction pad's buttons down, the newest last, and the direction last sent.
    down: Vec<Button>,
    hat: i64,
}

/// `gamepad`'s constants are the places in the lists of `host.py`.
fn button(kind: Kind, b: Button) -> Option<i64> {
    use Button::*;
    let xbox = [South, East, West, North, L1, R1, Select, Start, LeftStick, RightStick, Up, Down, Left, Right];
    let play = [West, South, East, North, L1, R1, L2, R2, Select, Start, LeftStick, RightStick];
    let all: &[Button] = if kind == Kind::PlayStation { &play } else { &xbox };
    all.iter().position(|&x| x == b).map(|i| i as i64)
}

fn axis(a: Axis) -> usize {
    [Axis::LeftX, Axis::LeftY, Axis::RightX, Axis::RightY, Axis::L2, Axis::R2].iter().position(|&x| x == a).unwrap_or(0)
}

/// `PS_POV_...`.
fn hat(b: Option<&Button>) -> i64 {
    match b {
        Some(Button::Up) => 1,
        Some(Button::Right) => 2,
        Some(Button::Down) => 3,
        Some(Button::Left) => 4,
        _ => 0,
    }
}

/// `gamepad.getControllerType`.
pub(crate) fn type_of(kind: Kind) -> i64 {
    match kind {
        Kind::Unknown => 0,
        Kind::Xbox => 1,
        Kind::PlayStation => 2,
    }
}

impl Held {
    pub(crate) fn set_dead_zone(&mut self, axis: usize, value: f32) {
        self.dead.insert(axis, value.clamp(0.0, 1.0));
    }

    /// The script's callbacks for event `e`.
    pub(crate) fn calls(&mut self, kind: Kind, e: Event) -> Vec<(&'static str, Vec<Value>)> {
        let mut v = Vec::new();
        match e {
            Event::Button(b, on) => {
                if let Some(i) = button(kind, b) {
                    v.push((if on { "OnButtonDown" } else { "OnButtonUp" }, vec![Value::Int(i)]));
                }
                if matches!(b, Button::Up | Button::Down | Button::Left | Button::Right) {
                    self.down.retain(|&x| x != b);
                    if on {
                        self.down.push(b);
                    }
                    let now = hat(self.down.last());
                    let before = std::mem::replace(&mut self.hat, now);
                    if now != before {
                        v.push(("OnHatChange", vec![Value::Int(now), Value::Int(before)]));
                    }
                }
            }
            Event::Axis(a, x) => {
                let i = axis(a);
                let dead = self.dead.get(&i).copied().unwrap_or(DEAD);
                // Inside the dead zone it is at rest, which is sent once.
                let x = if x.abs() <= dead { 0.0 } else { x };
                if self.sent.insert(i, x).unwrap_or(0.0) != x {
                    v.push(("OnAxisChange", vec![Value::Int(i as i64), Value::Float(x.into())]));
                }
            }
        }
        v
    }
}

/// Pads with the same name are told apart by a number.
fn named(pads: Vec<Pad>) -> Vec<(String, Pad)> {
    let mut v: Vec<(String, Pad)> = Vec::new();
    for p in pads {
        let taken = |n: &str| v.iter().any(|x| x.0 == n);
        let base = format!("{} (gamepad)", p.name);
        let name = if taken(&base) { (2..).map(|k| format!("{base} {k}")).find(|n| !taken(n)).unwrap_or(base) } else { base };
        v.push((name, p));
    }
    v
}

impl Gamepads {
    pub fn get(&self, name: &str) -> Option<&Pad> {
        self.list.iter().find(|p| p.0 == name).map(|p| &p.1)
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub(crate) fn rumble(&self, name: &str, left: f32, right: f32, ms: u16) {
        if let (Some(w), Some(p)) = (&self.watch, self.get(name)) {
            w.rumble(p.id, left, right, ms);
        }
    }

    /// Their rows in the list of input devices.
    pub fn inputs(&self, st: &crate::settings_file::SettingsStore) -> Vec<InPort> {
        self.list.iter().map(|(n, _)| InPort { name: n.clone(), open: cfg::input(st, n).enabled, failed: false }).collect()
    }
}

impl App {
    /// On every tick: starts or stops watching, and passes on what the gamepads did.
    pub(crate) fn gamepad_tick(&mut self) {
        let on = prefs::check(&GAMEPADS) && !cfg!(test);
        if on != self.state.gamepads.watch.is_some() {
            self.state.gamepads.watch = on.then(|| Pads::watch(crate::wake_ui));
            if !on {
                self.set_gamepads(Vec::new());
            }
        }
        let Some(w) = &self.state.gamepads.watch else { return };
        let (changed, events) = (w.take_changed(), w.poll());
        if changed {
            let list = self.state.gamepads.watch.as_ref().map(Pads::list).unwrap_or_default();
            self.set_gamepads(list);
        }
        for (id, e) in events {
            self.gamepad_event(id, e);
        }
    }

    /// Gamepad `id` did this.
    pub fn gamepad_event(&mut self, id: u64, e: Event) {
        let Some(name) = self.state.gamepads.list.iter().find(|p| p.1.id == id).map(|p| p.0.clone()) else { return };
        crate::midi_script::gamepad(self, &name, e);
    }

    /// These gamepads are the ones there now.
    pub fn set_gamepads(&mut self, pads: Vec<Pad>) {
        self.state.gamepads.list = named(pads);
        self.midi_refresh(false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_axes_and_the_direction_pad() {
        let mut h = Held::default();
        let call = |h: &mut Held, k, e| h.calls(k, e).into_iter().map(|(n, a)| (n, a.iter().filter_map(Value::float).collect::<Vec<_>>())).collect::<Vec<_>>();
        assert_eq!(call(&mut h, Kind::PlayStation, Event::Button(Button::South, true)), [("OnButtonDown", vec![1.0])]);
        assert_eq!(call(&mut h, Kind::Xbox, Event::Button(Button::South, false)), [("OnButtonUp", vec![0.0])]);
        // On a PlayStation controller the direction pad is a hat only.
        assert_eq!(call(&mut h, Kind::PlayStation, Event::Button(Button::Up, true)), [("OnHatChange", vec![1.0, 0.0])]);
        assert_eq!(call(&mut h, Kind::PlayStation, Event::Button(Button::Right, true)), [("OnHatChange", vec![2.0, 1.0])]);
        assert_eq!(call(&mut h, Kind::PlayStation, Event::Button(Button::Right, false)), [("OnHatChange", vec![1.0, 2.0])]);
        // The dead zone.
        h.set_dead_zone(0, 0.2);
        assert_eq!(call(&mut h, Kind::Xbox, Event::Axis(Axis::LeftX, 0.1)), []);
        assert_eq!(call(&mut h, Kind::Xbox, Event::Axis(Axis::LeftX, 0.5)), [("OnAxisChange", vec![0.0, 0.5])]);
        assert_eq!(call(&mut h, Kind::Xbox, Event::Axis(Axis::LeftX, 0.15)), [("OnAxisChange", vec![0.0, 0.0])]);
    }

    #[test]
    fn two_alike_have_two_names() {
        let p = |id| Pad { id, name: "Pad".into(), kind: Kind::Unknown };
        let names: Vec<String> = named(vec![p(1), p(2)]).into_iter().map(|x| x.0).collect();
        assert_eq!(names, ["Pad (gamepad)", "Pad (gamepad) 2"]);
    }
}
