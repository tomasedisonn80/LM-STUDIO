// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Linux: the event devices in /dev/input, which the system lets the person at the screen read for gamepads (only for
//! them, not for keyboards and mice). Codes: the kernel's `input-event-codes.h` and its gamepad document.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use super::{Axis, Button, Event, Kind, Pad, Rumble, Shared};

/// How often to look for gamepads that came.
const LOOK: Duration = Duration::from_secs(2);
/// How long to wait for an event before looking at the rumble asked for.
const WAIT_MS: i32 = 20;

const EV_KEY: u16 = 1;
const EV_ABS: u16 = 3;
const EV_FF: u16 = 0x15;
const BTN_GAMEPAD: u16 = 0x130;

const ABS_Z: u16 = 2;
const ABS_RX: u16 = 3;
const ABS_RY: u16 = 4;
const ABS_RZ: u16 = 5;
const ABS_GAS: u16 = 9;
const ABS_BRAKE: u16 = 10;
const HAT_X: u16 = 0x10;
const HAT_Y: u16 = 0x11;

/// An `ioctl` number of the input devices (`_IOC` with type 'E').
const fn request(write: bool, nr: u32, size: usize) -> libc::c_ulong {
    ((if write { 1u32 } else { 2 }) << 30 | (size as u32) << 16 | 0x45 << 8 | nr) as libc::c_ulong
}

fn ask<T>(f: &File, nr: u32, to: &mut T) -> bool {
    // SAFETY: the kernel writes at most the size the request names, which is `to`'s own.
    unsafe { libc::ioctl(f.as_raw_fd(), request(false, nr, size_of::<T>()) as _, std::ptr::from_mut(to)) >= 0 }
}

fn has(bits: &[u8], code: u16) -> bool {
    bits.get(usize::from(code / 8)).is_some_and(|b| b & (1 << (code % 8)) != 0)
}

/// An axis and the range the device gives it.
#[derive(Debug, Clone, Copy)]
struct Range {
    axis: Axis,
    min: i32,
    max: i32,
}

impl Range {
    fn value(&self, v: i32) -> f32 {
        let span = (f64::from(self.max) - f64::from(self.min)).max(1.0);
        let x = ((f64::from(v) - f64::from(self.min)) / span).clamp(0.0, 1.0) as f32;
        match self.axis {
            Axis::L2 | Axis::R2 => x,
            Axis::LeftX | Axis::RightX => x * 2.0 - 1.0,
            // The kernel's go down.
            Axis::LeftY | Axis::RightY => 1.0 - x * 2.0,
        }
    }
}

struct Open {
    file: File,
    pad: Pad,
    axes: BTreeMap<u16, Range>,
    hat: [i32; 2],
    /// The rumble effect the device keeps for it, -1 before the first.
    effect: i16,
}

fn button(code: u16, kind: Kind) -> Option<Button> {
    Some(match code {
        0x130 => Button::South,
        0x131 => Button::East,
        // The kernel names these by place, but its Xbox driver by letter: X, on the left, is the "north" one.
        0x133 if kind == Kind::Xbox => Button::West,
        0x134 if kind == Kind::Xbox => Button::North,
        0x133 => Button::North,
        0x134 => Button::West,
        0x136 => Button::L1,
        0x137 => Button::R1,
        0x138 => Button::L2,
        0x139 => Button::R2,
        0x13a => Button::Select,
        0x13b => Button::Start,
        0x13d => Button::LeftStick,
        0x13e => Button::RightStick,
        0x220 => Button::Up,
        0x221 => Button::Down,
        0x222 => Button::Left,
        0x223 => Button::Right,
        _ => return None,
    })
}

/// What the axes a device has are: triggers on Z and RZ beside a right stick on RX and RY; without those the right
/// stick is on Z and RZ. Gas and brake are triggers.
fn axes(has: impl Fn(u16) -> bool) -> Vec<(u16, Axis)> {
    let mut v = vec![(0, Axis::LeftX), (1, Axis::LeftY)];
    if has(ABS_RX) && has(ABS_RY) {
        v.extend([(ABS_RX, Axis::RightX), (ABS_RY, Axis::RightY), (ABS_Z, Axis::L2), (ABS_RZ, Axis::R2)]);
    } else {
        v.extend([(ABS_Z, Axis::RightX), (ABS_RZ, Axis::RightY)]);
    }
    v.extend([(ABS_BRAKE, Axis::L2), (ABS_GAS, Axis::R2)]);
    v.retain(|a| has(a.0));
    v
}

impl Open {
    fn new(path: &PathBuf) -> Option<Open> {
        let open = |write| OpenOptions::new().read(true).write(write).custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC).open(path);
        let file = open(true).or_else(|_| open(false)).ok()?;
        let mut keys = [0u8; 96];
        if !ask(&file, 0x20 + u32::from(EV_KEY), &mut keys) || !has(&keys, BTN_GAMEPAD) {
            return None;
        }
        let mut abs = [0u8; 8];
        ask(&file, 0x20 + u32::from(EV_ABS), &mut abs);
        let mut name = [0u8; 256];
        ask(&file, 0x06, &mut name);
        let name = String::from_utf8_lossy(&name).trim_end_matches('\0').trim().to_string();
        // Bus, vendor, product, version.
        let mut id = [0u16; 4];
        let vendor = ask(&file, 0x02, &mut id).then_some(id[1]);
        let axes = axes(|c| has(&abs, c))
            .into_iter()
            .filter_map(|(code, axis)| {
                // Value, minimum, maximum, fuzz, flat, resolution.
                let mut info = [0i32; 6];
                ask(&file, 0x40 + u32::from(code), &mut info).then_some((code, Range { axis, min: info[1], max: info[2] }))
            })
            .collect();
        let name = if name.is_empty() { "Gamepad".to_string() } else { name };
        let pad = Pad { id: file.metadata().ok()?.rdev(), kind: Kind::of(vendor, &name), name };
        Some(Open { file, pad, axes, hat: [0; 2], effect: -1 })
    }

    /// What one of the kernel's events means.
    fn event(&mut self, kind: u16, code: u16, value: i32, mut to: impl FnMut(Event)) {
        match kind {
            // 2 is the key repeating.
            EV_KEY if value < 2 => {
                if let Some(b) = button(code, self.pad.kind) {
                    to(Event::Button(b, value != 0));
                }
            }
            EV_ABS if code == HAT_X || code == HAT_Y => {
                let i = usize::from(code - HAT_X);
                let [less, more] = [[Button::Left, Button::Right], [Button::Up, Button::Down]][i];
                let old = std::mem::replace(&mut self.hat[i], value.signum());
                for (b, side) in [(less, -1), (more, 1)] {
                    let (was, is) = (old == side, self.hat[i] == side);
                    if was != is {
                        to(Event::Button(b, is));
                    }
                }
            }
            EV_ABS => {
                if let Some(r) = self.axes.get(&code) {
                    to(Event::Axis(r.axis, r.value(value)));
                }
            }
            _ => {}
        }
    }

    /// Sends what the device has to say; `false` when it is gone.
    fn read(&mut self, shared: &Shared) -> bool {
        const SIZE: usize = size_of::<libc::input_event>();
        let mut buf = [0u8; SIZE * 64];
        loop {
            match self.file.read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => {
                    let id = self.pad.id;
                    // The last eight bytes of an event: type, code, value.
                    for e in buf[..n].chunks_exact(SIZE) {
                        let e = &e[SIZE - 8..];
                        let half = |i: usize| u16::from_ne_bytes([e[i], e[i + 1]]);
                        self.event(half(0), half(2), i32::from_ne_bytes([e[4], e[5], e[6], e[7]]), |v| shared.send(id, v));
                    }
                }
                Err(e) => return e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::Interrupted,
            }
        }
    }

    fn rumble(&mut self, r: &Rumble) {
        // SAFETY: a plain structure of the kernel's, for which zero is a valid value.
        let mut e: libc::ff_effect = unsafe { std::mem::zeroed() };
        e.type_ = 0x50;
        e.id = self.effect;
        e.replay.length = r.ms;
        // `ff_rumble_effect`: the strong motor, the weak one.
        let strength = |v: f32| (v * f32::from(u16::MAX)) as u32;
        e.u[0] = (strength(r.left) | strength(r.right) << 16) as _;
        // SAFETY: the request names the structure's own size; the kernel reads it and writes its `id`.
        if unsafe { libc::ioctl(self.file.as_raw_fd(), request(true, 0x80, size_of::<libc::ff_effect>()) as _, &raw mut e) } < 0 {
            return;
        }
        self.effect = e.id;
        let mut play = [0u8; size_of::<libc::input_event>()];
        let at = play.len() - 8;
        play[at..at + 2].copy_from_slice(&EV_FF.to_ne_bytes());
        play[at + 2..at + 4].copy_from_slice(&e.id.to_ne_bytes());
        play[at + 4..].copy_from_slice(&1i32.to_ne_bytes());
        let _ = self.file.write_all(&play);
    }
}

/// The event devices there are.
fn paths() -> Vec<PathBuf> {
    let dir = std::fs::read_dir("/dev/input").into_iter().flatten().flatten();
    let mut v: Vec<PathBuf> = dir.map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("event"))).collect();
    v.sort();
    v
}

pub(super) fn run(shared: &Shared, asked: &Receiver<Rumble>) {
    let mut open: BTreeMap<PathBuf, Open> = BTreeMap::new();
    let mut looked: Option<Instant> = None;
    while !shared.stopped() {
        if looked.is_none_or(|t| t.elapsed() >= LOOK) {
            looked = Some(Instant::now());
            let there = paths();
            open.retain(|p, _| there.contains(p));
            for p in there {
                if !open.contains_key(&p)
                    && let Some(o) = Open::new(&p)
                {
                    open.insert(p, o);
                }
            }
            shared.set_list(open.values().map(|o| o.pad.clone()).collect());
        }
        for r in asked.try_iter() {
            if let Some(o) = open.values_mut().find(|o| o.pad.id == r.pad) {
                o.rumble(&r);
            }
        }
        if open.is_empty() {
            std::thread::sleep(Duration::from_millis(200));
            continue;
        }
        let mut fds: Vec<libc::pollfd> = open.values().map(|o| libc::pollfd { fd: o.file.as_raw_fd(), events: libc::POLLIN, revents: 0 }).collect();
        // SAFETY: `fds` is as long as said, and its files stay open meanwhile.
        if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, WAIT_MS) } <= 0 {
            continue;
        }
        let mut ready = fds.iter().map(|f| f.revents != 0);
        let before = open.len();
        open.retain(|_, o| !ready.next().unwrap_or(false) || o.read(shared));
        if open.len() != before {
            shared.set_list(open.values().map(|o| o.pad.clone()).collect());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(kind: Kind, codes: &[u16]) -> Open {
        let range = |axis| Range { axis, min: 0, max: 255 };
        let axes = axes(|c| codes.contains(&c)).into_iter().map(|(c, a)| (c, range(a))).collect();
        Open { file: File::open("/dev/null").unwrap(), pad: Pad { id: 1, name: "Pad".into(), kind }, axes, hat: [0; 2], effect: -1 }
    }

    fn events(p: &mut Open, raw: &[(u16, u16, i32)]) -> Vec<Event> {
        let mut v = Vec::new();
        for &(k, c, x) in raw {
            p.event(k, c, x, |e| v.push(e));
        }
        v
    }

    #[test]
    fn buttons_hats_and_axes() {
        let mut p = pad(Kind::Xbox, &[0, 1, 2, 3, 4, 5]);
        assert_eq!(events(&mut p, &[(1, 0x133, 1), (1, 0x133, 2), (1, 0x133, 0)]), [Event::Button(Button::West, true), Event::Button(Button::West, false)]);
        assert_eq!(
            events(&mut p, &[(3, HAT_X, -1), (3, HAT_X, 1), (3, HAT_X, 0)]),
            [Event::Button(Button::Left, true), Event::Button(Button::Left, false), Event::Button(Button::Right, true), Event::Button(Button::Right, false)]
        );
        assert_eq!(events(&mut p, &[(3, 1, 0), (3, 2, 255), (3, 3, 255)]), [Event::Axis(Axis::LeftY, 1.0), Event::Axis(Axis::L2, 1.0), Event::Axis(Axis::RightX, 1.0)]);
        // Without RX and RY the right stick is on Z and RZ.
        let mut p = pad(Kind::PlayStation, &[0, 1, 2, 5]);
        assert_eq!(events(&mut p, &[(1, 0x133, 1), (3, 5, 255)]), [Event::Button(Button::North, true), Event::Axis(Axis::RightY, -1.0)]);
    }

    #[test]
    fn the_kernels_request_numbers() {
        assert_eq!(request(false, 0x02, 8), 0x8008_4502);
        assert_eq!(request(true, 0x80, 48), 0x4030_4580);
    }
}
