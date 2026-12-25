// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Windows and macOS: gilrs.

use std::sync::mpsc::Receiver;
use std::time::Duration;

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Replay, Ticks};
use gilrs::{EventType, GamepadId, Gilrs, GilrsBuilder};

use super::{Axis, Button, Event, Kind, Pad, Rumble, Shared};

/// How long to wait for an event before looking at the rumble asked for.
const WAIT: Duration = Duration::from_millis(20);

fn button(b: gilrs::Button) -> Option<Button> {
    use gilrs::Button as G;
    Some(match b {
        G::South => Button::South,
        G::East => Button::East,
        G::West => Button::West,
        G::North => Button::North,
        G::LeftTrigger => Button::L1,
        G::RightTrigger => Button::R1,
        G::LeftTrigger2 => Button::L2,
        G::RightTrigger2 => Button::R2,
        G::Select => Button::Select,
        G::Start => Button::Start,
        G::LeftThumb => Button::LeftStick,
        G::RightThumb => Button::RightStick,
        G::DPadUp => Button::Up,
        G::DPadDown => Button::Down,
        G::DPadLeft => Button::Left,
        G::DPadRight => Button::Right,
        _ => return None,
    })
}

fn axis(a: gilrs::Axis) -> Option<Axis> {
    use gilrs::Axis as G;
    Some(match a {
        G::LeftStickX => Axis::LeftX,
        G::LeftStickY => Axis::LeftY,
        G::RightStickX => Axis::RightX,
        G::RightStickY => Axis::RightY,
        _ => return None,
    })
}

fn list(g: &Gilrs) -> Vec<Pad> {
    g.gamepads()
        .map(|(id, p)| {
            let name = p.os_name().to_string();
            Pad { id: usize::from(id) as u64, kind: Kind::of(p.vendor_id(), &name), name }
        })
        .collect()
}

fn effect(g: &mut Gilrs, id: GamepadId, r: &Rumble) -> Option<Effect> {
    let play_for = Ticks::from_ms(r.ms.into());
    let motor = |kind| BaseEffect { kind, scheduling: Replay { play_for, ..Default::default() }, ..Default::default() };
    let strength = |v: f32| (v * f32::from(u16::MAX)) as u16;
    EffectBuilder::new()
        .add_effect(motor(BaseEffectType::Strong { magnitude: strength(r.left) }))
        .add_effect(motor(BaseEffectType::Weak { magnitude: strength(r.right) }))
        .repeat(gilrs::ff::Repeat::For(play_for))
        .gamepads(&[id])
        .finish(g)
        .ok()
}

pub(super) fn run(shared: &Shared, asked: &Receiver<Rumble>) {
    // The scripts have dead zones of their own.
    let mut g = match GilrsBuilder::new().with_default_filters(false).build() {
        Ok(g) | Err(gilrs::Error::NotImplemented(g)) => g,
        Err(_) => return,
    };
    shared.set_list(list(&g));
    // An effect ends when it is dropped: the last one is kept.
    let mut playing = None;
    while !shared.stopped() {
        for r in asked.try_iter() {
            let id = g.gamepads().map(|(id, _)| id).find(|&id| usize::from(id) as u64 == r.pad);
            playing = id.and_then(|id| effect(&mut g, id, &r));
            if let Some(e) = &playing {
                let _ = e.play();
            }
        }
        let Some(e) = g.next_event_blocking(Some(WAIT)) else { continue };
        let id = usize::from(e.id) as u64;
        match e.event {
            EventType::ButtonPressed(b, _) | EventType::ButtonReleased(b, _) => {
                if let Some(b) = button(b) {
                    shared.send(id, Event::Button(b, matches!(e.event, EventType::ButtonPressed(..))));
                }
            }
            // The triggers are buttons with a value.
            EventType::ButtonChanged(gilrs::Button::LeftTrigger2, v, _) => shared.send(id, Event::Axis(Axis::L2, v)),
            EventType::ButtonChanged(gilrs::Button::RightTrigger2, v, _) => shared.send(id, Event::Axis(Axis::R2, v)),
            EventType::AxisChanged(a, v, _) => {
                if let Some(a) = axis(a) {
                    shared.send(id, Event::Axis(a, v));
                }
            }
            EventType::Connected | EventType::Disconnected => shared.set_list(list(&g)),
            _ => {}
        }
    }
    drop(playing);
}
