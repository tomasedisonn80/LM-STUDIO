// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The gamepads plugged in. A thread of its own watches them while a [`Pads`] lives, and wakes the program when one
//! comes, goes or is used. Linux: the kernel's event devices. Windows and macOS: the gilrs crate.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(any(windows, target_os = "macos"))]
mod other;
#[cfg(any(windows, target_os = "macos"))]
use other as system;

/// Whose layout a gamepad has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Unknown,
    Xbox,
    PlayStation,
}

impl Kind {
    /// By the USB vendor, else by the name.
    pub fn of(vendor: Option<u16>, name: &str) -> Kind {
        let n = name.to_lowercase();
        match vendor {
            Some(0x045e) => Kind::Xbox,
            Some(0x054c) => Kind::PlayStation,
            _ if n.contains("xbox") || n.contains("x-box") || n.contains("xinput") => Kind::Xbox,
            _ if n.contains("playstation") || n.contains("dualsense") || n.contains("dualshock") => Kind::PlayStation,
            _ => Kind::Unknown,
        }
    }
}

/// A button, by its place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Button {
    South,
    East,
    West,
    North,
    L1,
    R1,
    L2,
    R2,
    Select,
    Start,
    LeftStick,
    RightStick,
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Axis {
    LeftX,
    LeftY,
    RightX,
    RightY,
    L2,
    R2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    Button(Button, bool),
    /// A stick's axis from -1 (left, down) to 1, or a trigger from 0 to 1.
    Axis(Axis, f32),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pad {
    pub id: u64,
    pub name: String,
    pub kind: Kind,
}

/// What `rumble` asks of the thread.
#[cfg_attr(not(any(target_os = "linux", windows, target_os = "macos")), allow(dead_code))]
struct Rumble {
    pad: u64,
    left: f32,
    right: f32,
    ms: u16,
}

/// What the thread shares with [`Pads`].
struct Shared {
    list: Mutex<Vec<Pad>>,
    changed: AtomicBool,
    stop: AtomicBool,
    wake: fn(),
    events: Sender<(u64, Event)>,
}

#[cfg_attr(not(any(target_os = "linux", windows, target_os = "macos")), allow(dead_code))]
impl Shared {
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn set_list(&self, list: Vec<Pad>) {
        let mut now = self.list.lock().unwrap_or_else(|e| e.into_inner());
        if *now != list {
            *now = list;
            self.changed.store(true, Ordering::Relaxed);
            (self.wake)();
        }
    }

    fn send(&self, pad: u64, event: Event) {
        let _ = self.events.send((pad, event));
        (self.wake)();
    }
}

/// The gamepads, watched until this is dropped.
pub struct Pads {
    shared: Arc<Shared>,
    events: Receiver<(u64, Event)>,
    rumble: Sender<Rumble>,
}

impl Pads {
    /// `wake` is called from the thread when there is something to look at.
    pub fn watch(wake: fn()) -> Pads {
        let (tx, events) = channel();
        let (rumble, asked) = channel();
        let shared = Arc::new(Shared { list: Mutex::default(), changed: AtomicBool::new(false), stop: AtomicBool::new(false), wake, events: tx });
        #[cfg(any(target_os = "linux", windows, target_os = "macos"))]
        {
            let s = shared.clone();
            let _ = std::thread::Builder::new().name("gamepads".into()).spawn(move || system::run(&s, &asked));
        }
        #[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
        drop(asked);
        Pads { shared, events, rumble }
    }

    pub fn list(&self) -> Vec<Pad> {
        self.shared.list.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether one came or went since this was last asked.
    pub fn take_changed(&self) -> bool {
        self.shared.changed.swap(false, Ordering::Relaxed)
    }

    /// What happened since the last call: the gamepad's id and the event.
    pub fn poll(&self) -> Vec<(u64, Event)> {
        self.events.try_iter().collect()
    }

    /// Both motors' strengths, 0 to 1.
    pub fn rumble(&self, pad: u64, left: f32, right: f32, ms: u16) {
        let _ = self.rumble.send(Rumble { pad, left: left.clamp(0.0, 1.0), right: right.clamp(0.0, 1.0), ms });
    }
}

impl Drop for Pads {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(Kind::of(Some(0x045e), "Controller"), Kind::Xbox);
        assert_eq!(Kind::of(Some(0x054c), "Wireless Controller"), Kind::PlayStation);
        assert_eq!(Kind::of(None, "Generic X-Box pad"), Kind::Xbox);
        assert_eq!(Kind::of(Some(0x1234), "USB Gamepad"), Kind::Unknown);
    }
}
