// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The preset map, FL Studio's Nebula picker: finding presets by how they sound, and loading them.

use os_app::app::{Action, Win};
use os_app::preset_map::{self as pm, GENRES, MapAct, dots};
use os_app::views::preset_map as view;

use super::{both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};

type Done = Result<Outcome, String>;

fn map(id: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("preset-map.{id}"), "Browser, content and cloud", "menu_view.htm", expected, move |d| {
        d.app.act(Action::ToggleWin(Win::PresetMap));
        d.settle();
        act(d)
    })
}

/// A preset whose dot nothing lies over.
fn free(d: &Desk) -> Result<usize, String> {
    let s = &d.app.state;
    (0..dots().len())
        .find(|&i| view::place(s, i).is_some_and(|p| view::dot_at(s, p.0, p.1) == Some(i)))
        .ok_or_else(|| "no dot can be clicked".into())
}

fn press(d: &mut Desk, button: Button, held: &str, i: usize) -> Result<(), String> {
    let p = view::place(&d.app.state, i).ok_or("no such dot")?;
    d.click_at(button, held, p);
    Ok(())
}

fn shown(d: &Desk) -> Vec<&'static pm::Dot> {
    dots().iter().filter(|p| d.app.state.preset_map.shows(p)).collect()
}

fn channels(d: &Desk) -> usize {
    d.project().channels.len()
}

pub fn checks() -> Vec<Check> {
    vec![
        map("alike", "similar presets lie close together: most dots have one of their own genre next to them", |_| {
            let near = |a: &pm::Dot| {
                let far = |b: &pm::Dot| (a.at.0 - b.at.0).hypot(a.at.1 - b.at.1);
                dots().iter().filter(|b| b.path != a.path).min_by(|x, y| far(x).total_cmp(&far(y))).map(|b| b.genre.0)
            };
            let own = dots().iter().filter(|d| near(d) == Some(d.genre.0)).count();
            Ok(Outcome { pass: dots().len() > 300 && own * 10 > dots().len() * 7, measured: format!("{own} of {}", dots().len()) })
        }),
        map("select", "a click on a dot selects the preset and lists the ones proximal to it", |d| {
            let i = free(d)?;
            press(d, Left, "", i)?;
            Ok(same((d.app.state.preset_map.sel.clone(), d.app.state.preset_map.near().len()), (vec![i], pm::NEAREST)))
        }),
        map("ctrl", "Ctrl adds the presets clicked to the selection", |d| {
            let i = free(d)?;
            press(d, Left, "", i)?;
            let other = d.app.state.preset_map.near().into_iter().rev().find(|&o| {
                view::place(&d.app.state, o).is_some_and(|p| view::dot_at(&d.app.state, p.0, p.1) == Some(o))
            });
            let other = other.ok_or("no second dot")?;
            press(d, Left, "Ctrl", other)?;
            Ok(same(d.app.state.preset_map.sel.clone(), vec![i, other]))
        }),
        map("new-channel", "Open in new channel in a dot's menu loads the preset into a new channel and closes the map", |d| {
            let (i, before) = (free(d)?, channels(d));
            press(d, Right, "", i)?;
            d.choose(pm::NEW_CHANNEL)?;
            Ok(same((channels(d) - before, d.shown(Win::PresetMap)), (1, false)))
        }),
        map("pin", "Pin keeps the map open after a preset is loaded", |d| {
            let i = free(d)?;
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Pin))?;
            press(d, Right, "", i)?;
            d.choose(pm::NEW_CHANNEL)?;
            Ok(same(d.shown(Win::PresetMap), true))
        }),
        map("send", "Send to selected channel loads the preset into the channel selected", |d| {
            let (i, before) = (free(d)?, channels(d));
            d.app.state.selected_channel = 1;
            press(d, Right, "", i)?;
            d.choose(pm::SEND)?;
            let plays = d.app.state.session.plugins.descriptor(1).map(|p| p.name.clone());
            Ok(same((channels(d), plays.as_deref()), (before, Some(dots()[i].plugin))))
        }),
        map("favorite", "Favorite marks the preset, and again takes it off", |d| {
            let i = free(d)?;
            let mut marks = Vec::new();
            for _ in 0..2 {
                press(d, Right, "", i)?;
                d.choose(pm::FAVORITE)?;
                marks.push(pm::is_favorite(&d.app.state, i));
            }
            Ok(same(marks, vec![true, false]))
        }),
        map("drag", "a dot dragged onto the channel rack adds a channel with the preset", |d| {
            let (i, before) = (free(d)?, channels(d));
            d.app.state.preset_map.pos = (0.0, 200.0);
            d.settle();
            d.app.state.raise(Win::ChannelRack);
            d.app.state.rack_pos = (1200.0, 300.0);
            d.settle();
            let (from, rack) = (view::place(&d.app.state, i).ok_or("no dot")?, os_app::views::rack::rect(&d.app.state));
            d.drag(Left, "", from, (rack.cx(), rack.bottom() - 8.0));
            Ok(same(channels(d), before + 1))
        }),
        map("filter", "the plugin and genre lists limit the map", |d| {
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Plugins))?;
            d.choose("Kumquat")?;
            let one = shown(d).iter().all(|p| p.plugin == "Kumquat") && !shown(d).is_empty();
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Plugins))?;
            d.choose("All plugins")?;
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Genres))?;
            d.choose("Bass")?;
            let bass = shown(d).iter().all(|p| GENRES[p.genre.0].0 == "Bass") && !shown(d).is_empty();
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Genres))?;
            d.choose("All genres")?;
            Ok(same((one, bass, shown(d).len()), (true, true, dots().len())))
        }),
        map("search", "the search finds presets by plugin, name or tag", |d| {
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Search))?;
            for k in ["B", "E", "L", "L"] {
                d.key(k)?;
            }
            let found = shown(d);
            let there = found.iter().any(|p| p.name.to_lowercase().contains("bell")) && found.iter().any(|p| GENRES[p.genre.0].0 == "Bells");
            Ok(Outcome { pass: there && found.len() < dots().len() / 2, measured: format!("{} of {}", found.len(), dots().len()) })
        }),
        map("overview", "a click in the overview goes to that part of the map", |d| {
            let r = view::map_rect(&d.app.state);
            d.wheel("", (r.cx(), r.cy()), 6.0);
            let o = view::overview(&d.app.state);
            d.click_at(Left, "", (o.x + o.w * 0.25, o.y + o.h * 0.75));
            let c = d.app.state.preset_map.centre;
            Ok(same(((c.0 * 100.0).round(), (c.1 * 100.0).round()), (25.0, 75.0)))
        }),
        map("wheel", "the wheel zooms in and out, a drag between the dots moves the map", |d| {
            let r = view::map_rect(&d.app.state);
            d.wheel("", (r.cx(), r.cy()), 4.0);
            let (zoom, centre) = (d.app.state.preset_map.zoom, d.app.state.preset_map.centre);
            let from = (0..400).map(|k| (r.x + 20.0 + k as f32 * 2.0, r.cy())).find(|p| view::dot_at(&d.app.state, p.0, p.1).is_none()).ok_or("no space")?;
            d.drag(Left, "", from, (from.0, from.1 + 60.0));
            let moved = d.app.state.preset_map.centre.1 < centre.1;
            d.wheel("", (r.cx(), r.cy()), -8.0);
            Ok(same((zoom > 2.0, moved, d.app.state.preset_map.zoom), (true, true, 1.0)))
        }),
        map("alt", "Alt magnifies the map around the cursor", |d| {
            let i = free(d)?;
            let at = view::place(&d.app.state, i).ok_or("no dot")?;
            let near = (at.0 + 14.0, at.1);
            let before = view::dot_at(&d.app.state, near.0, near.1) == Some(i);
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Alt))?;
            let after = view::dot_at(&d.app.state, near.0, near.1) == Some(i);
            let magnified = view::dot_at(&d.app.state, at.0, at.1) == Some(i);
            Ok(both(same((before, after), (false, false)), same(magnified, true)))
        }),
        map("arrows", "the arrow keys go to the nearest preset in their direction, in the list up and down", |d| {
            let i = free(d)?;
            press(d, Left, "", i)?;
            d.key("Down")?;
            let down = d.app.state.preset_map.sel.clone();
            let below = down.first().is_some_and(|&n| dots()[n].at.1 > dots()[i].at.1) || down == vec![i];
            let near = d.app.state.preset_map.near();
            d.click(Left, "", |a| *a == Action::PresetMap(MapAct::Near(0)))?;
            d.key("Down")?;
            Ok(both(same(below, true), same(d.app.state.preset_map.sel.clone(), vec![near[1]])))
        }),
        map("latches", "the Shift, Ctrl and Alt switches latch", |d| {
            for a in [MapAct::Shift, MapAct::Ctrl, MapAct::Alt] {
                d.click(Left, "", |h| *h == Action::PresetMap(a))?;
            }
            let m = &d.app.state.preset_map;
            Ok(same((m.shift, m.ctrl, m.alt), (true, true, true)))
        }),
    ]
}
