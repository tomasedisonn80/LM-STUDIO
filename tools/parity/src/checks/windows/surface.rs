// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Control Surface: the kinds of controls it has and what their menu sets.

use os_app::app::Action;
use os_app::control_surface_ui::{self as ui, Act};
use os_engine::effects::control_surface::{Control, ControlKind};

use super::{same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::Right, Desk};

type Done = Result<Outcome, String>;

/// A check with a new Control Surface open, given its owner.
fn surface(id: &str, expected: &str, act: impl Fn(&mut Desk, u32) -> Done + 'static) -> Check {
    used(&format!("surface.{id}"), "Control Surface", "plugins/Control%20Surface.htm", expected, move |d| {
        d.app.state.selected_mixer = 1;
        if let Some(problem) = ui::add(&mut d.app.state) {
            return Err(problem);
        }
        d.settle();
        let owner = d.app.state.control_surface.owner;
        act(d, owner)
    })
}

/// Picks from the menu of the first control.
fn pick(d: &mut Desk, owner: u32, path: &str) -> Result<(), String> {
    d.click(Right, "", |a| *a == Action::ControlSurface(Act::Menu(owner, 0)))?;
    d.choose(path)
}

fn set(d: &mut Desk, owner: u32, path: &str, text: &str) -> Result<(), String> {
    pick(d, owner, path)?;
    d.enter(text)
}

fn first(d: &Desk, owner: u32) -> Result<Control, String> {
    ui::read(&d.app.state, owner).and_then(|s| s.get(0).cloned()).ok_or("the control is gone".into())
}

pub fn checks() -> Vec<Check> {
    vec![
        surface("range", "A control has a minimum and a maximum value, which may be negative", |d, owner| {
            set(d, owner, "Properties > Set range...", "-24 to 24")?;
            set(d, owner, "Set value...", "12")?;
            let c = first(d, owner)?;
            Ok(same(&(c.properties.shown(c.level), c.level), &(1200, 7500)))
        }),
        surface("default", "A control goes back to the default value set for it", |d, owner| {
            set(d, owner, "Set value...", "30%")?;
            pick(d, owner, "Properties > Use current value as default")?;
            set(d, owner, "Set value...", "80%")?;
            let before = first(d, owner)?.level;
            pick(d, owner, "Properties > Reset to default value")?;
            Ok(same(&(before, first(d, owner)?.level), &(8000, 3000)))
        }),
        surface("speed", "Move speed sets how fast the value changes when a control is dragged", |d, owner| {
            pick(d, owner, "Control type > Knob")?;
            let mut moved = Vec::new();
            for speed in ["100", "25"] {
                set(d, owner, "Properties > Set speed...", speed)?;
                set(d, owner, "Set value...", "0%")?;
                let r = d.find(|a| *a == Action::ControlSurface(Act::Level(owner, 0)))?;
                d.drag(crate::desk::Button::Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() - 40.0));
                moved.push(first(d, owner)?.level);
            }
            Ok(same(&moved, &vec![4000, 1000]))
        }),
        surface("hint", "A control's hint is shown while the pointer is over it", |d, owner| {
            set(d, owner, "Properties > Set hint...", "Opens the filter")?;
            let r = d.find(|a| *a == Action::ControlSurface(Act::Level(owner, 0)))?;
            d.app.mouse_move(r.cx(), r.cy());
            d.settle();
            Ok(same(&d.app.hint.to_string(), &"Opens the filter".to_string()))
        }),
        surface("types", "Digits shows a number and Label only text, with no output of its own", |d, owner| {
            pick(d, owner, "Control type > Number")?;
            let digits = first(d, owner)?.kind;
            pick(d, owner, "Control type > Label")?;
            let slot = d.project().mixer.iter().flat_map(|t| t.slots.iter().flatten()).find(|p| p.id.0 == owner).ok_or("no slot")?;
            let outputs = os_session::edit::automation::slot_outputs(slot).len();
            Ok(same(&(digits, outputs), &(ControlKind::Digits, 3)))
        }),
        surface("duplicate", "Duplicate makes a copy of a control with an output of its own", |d, owner| {
            set(d, owner, "Properties > Set range...", "0 to 11")?;
            pick(d, owner, "Duplicate")?;
            let s = ui::read(&d.app.state, owner).ok_or("no surface")?;
            let (a, b) = (&s.controls()[0], &s.controls()[1]);
            Ok(same(&(b.properties == a.properties, b.id != a.id, s.controls().len()), &(true, true, 5)))
        }),
    ]
}
