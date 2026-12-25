// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The channel rack: steps, selection, muting, order, groups, the graph editor and the keys.

use os_app::app::{Action, Win};
use os_app::knobs::KnobId;

use super::{SEQUENCER, SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};
use crate::lab::STEP;

const RACK: &str = "channelrack.htm";

type Done = Result<Outcome, String>;

/// A check with the channel rack in front.
fn rack(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("rack.{id}"), SEQUENCER, page, expected, move |d| {
        d.focus(Win::ChannelRack);
        act(d)
    })
}

/// The steps of a rack row that sound, counted from 1.
fn steps(d: &Desk, row: usize) -> Vec<u32> {
    let channel = d.project().channels[row].index;
    d.notes().iter().filter(|n| n.channel == channel && !n.muted()).map(|n| n.position / STEP + 1).collect()
}

fn selected(d: &Desk) -> Vec<usize> {
    d.app.state.rack.sel.iter().map(|r| r + 1).collect()
}

/// The names of the channels from the top, `1` for `Channel 1`.
fn order(d: &Desk) -> Vec<String> {
    d.project().channels.iter().map(|c| c.name.clone().unwrap_or_default().replace("Channel ", "")).collect()
}

fn sounding(d: &Desk) -> Vec<usize> {
    d.project().channels.iter().enumerate().filter(|(_, c)| c.enabled).map(|(r, _)| r + 1).collect()
}

fn select(d: &mut Desk, rows: &[usize]) -> Result<(), String> {
    for (i, &r) in rows.iter().enumerate() {
        d.click(if i == 0 { Left } else { Right }, "", |a| *a == Action::RackSelect(r - 1))?;
    }
    Ok(())
}

fn menu(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::RackOptions)?;
    d.choose(entry)
}

fn channel_menu(d: &mut Desk, row: usize, entry: &str) -> Result<(), String> {
    d.click(Right, "", |a| *a == Action::ChannelSelect(row - 1))?;
    d.choose(entry)
}

fn step(row: usize, step: u32) -> impl Fn(&Action) -> bool {
    move |a| *a == Action::Step(row - 1, step - 1)
}

fn led(row: usize) -> impl Fn(&Action) -> bool {
    move |a| *a == Action::ChannelEnable(row - 1)
}

/// Where the graph editor shows the value `v` (0 at the bottom, 1 at the top) of a step.
fn graph_point(d: &Desk, at: u32, v: f32) -> Result<(f32, f32), String> {
    let area = d.find(|a| *a == Action::RackGraphArea)?;
    let column = d.find(step(1, at))?;
    Ok((column.cx(), area.bottom() - 1.0 - v * (area.h - 2.0)))
}

fn velocities(d: &Desk) -> Vec<u8> {
    d.notes().iter().filter(|n| n.channel == 0).map(|n| n.velocity).collect()
}

pub fn checks() -> Vec<Check> {
    vec![
        rack("step-on", RACK, "a left click on a step turns it on", |d| {
            d.click(Left, "", step(1, 3))?;
            Ok(same(steps(d, 0), vec![1, 3, 5, 9, 13]))
        }),
        rack("step-off", RACK, "a right click on a step turns it off", |d| {
            d.click(Right, "", step(1, 5))?;
            Ok(same(steps(d, 0), vec![1, 9, 13]))
        }),
        rack("sixteen-steps", RACK, "a new pattern shows 4 beats of 4 steps", |d| {
            let shown = d.app.hits.iter().filter(|h| matches!(h.action, Action::Step(0, _)) && h.rect.w > 1.0).count();
            Ok(same(shown, 16))
        }),
        rack("select-one", RACK, "a left click on a channel selector selects that channel alone", |d| {
            select(d, &[2, 3])?;
            d.click(Left, "", |a| *a == Action::RackSelect(3))?;
            Ok(same(selected(d), vec![4]))
        }),
        rack("select-more", RACK, "a right click on a channel selector selects or deselects that channel independently", |d| {
            select(d, &[2, 3, 4])?;
            let first = same(selected(d), vec![2, 3, 4]);
            d.click(Right, "", |a| *a == Action::RackSelect(2))?;
            Ok(both(first, same(selected(d), vec![2, 4])))
        }),
        rack("select-drag", RACK, "a right drag down the channel selectors selects several channels", |d| {
            select(d, &[1])?;
            let (from, to) = (d.find(|a| *a == Action::RackSelect(1))?, d.find(|a| *a == Action::RackSelect(3))?);
            d.drag(Right, "", (from.cx(), from.cy()), (to.cx(), to.cy()));
            Ok(same(selected(d), vec![1, 2, 3, 4]))
        }),
        rack("select-all", RACK, "a double click on a channel selector selects all channels", |d| {
            d.click(Left, "", |a| *a == Action::RackSelect(1))?;
            d.click(Left, "", |a| *a == Action::RackSelect(1))?;
            Ok(same(selected(d), vec![1, 2, 3, 4]))
        }),
        rack("select-arrows", SHORTCUTS, "Down selects the channel below and Up the one above", |d| {
            select(d, &[1])?;
            d.keys(&["Down", "Down"])?;
            let down = same(selected(d), vec![3]);
            d.key("Up")?;
            Ok(both(down, same(selected(d), vec![2])))
        }),
        rack("select-unused", RACK, "Select unused channels selects the channels without notes in any pattern", |d| {
            menu(d, "Select unused instruments")?;
            Ok(same(selected(d), vec![4]))
        }),
        rack("move-keys", RACK, "Alt+Down and Alt+Up move the selected channels", |d| {
            select(d, &[1])?;
            d.keys(&["Alt+Down", "Alt+Down"])?;
            let down = same(order(d).concat(), "2314".into());
            d.key("Alt+Up")?;
            Ok(both(down, same(order(d).concat(), "2134".into())))
        }),
        rack("move-wheel", RACK, "Shift with the wheel over a channel button moves the channel", |d| {
            let r = d.find(|a| *a == Action::ChannelSelect(0))?;
            d.wheel("Shift", (r.cx(), r.cy()), -1.0);
            Ok(same(order(d).concat(), "2134".into()))
        }),
        rack("clone", RACK, "Alt+C inserts a clone right after each selected channel, with its settings and without its notes", |d| {
            select(d, &[1])?;
            d.key("Alt+C")?;
            let c = &d.project().channels;
            let twin = c.len() == 5 && c[1].sample_path == c[0].sample_path && c[1].mixer_track == c[0].mixer_track;
            Ok(both(same((c.len(), twin), (5, true)), same((steps(d, 0), steps(d, 1)), (vec![1, 5, 9, 13], vec![]))))
        }),
        rack("delete", RACK, "Alt+Del removes the selected channels", |d| {
            select(d, &[2, 3])?;
            d.key("Alt+Del")?;
            // It asks first.
            d.key("Enter")?;
            Ok(same(order(d).concat(), "14".into()))
        }),
        rack("sort-name", RACK, "Sort by > Name puts the channels in alphabetical order", |d| {
            select(d, &[4])?;
            d.keys(&["Alt+Up", "Alt+Up", "Alt+Up"])?;
            let moved = same(order(d).concat(), "4123".into());
            menu(d, "Sort by > Name")?;
            Ok(both(moved, same(order(d).concat(), "1234".into())))
        }),
        rack("mute-keys", SHORTCUTS, "1 to 9 and 0 mute and unmute the first ten channels", |d| {
            d.keys(&["1", "3"])?;
            let off = same(sounding(d), vec![2, 4]);
            d.key("3")?;
            Ok(both(off, same(sounding(d), vec![2, 3, 4])))
        }),
        rack("solo-keys", SHORTCUTS, "Ctrl+1 to Ctrl+0 solo and unsolo the first ten channels", |d| {
            d.key("Ctrl+2")?;
            let on = same(sounding(d), vec![2]);
            d.key("Ctrl+2")?;
            Ok(both(on, same(sounding(d), vec![1, 2, 3, 4])))
        }),
        rack("mute-click", RACK, "a click on the mute light mutes the channel, another unmutes it", |d| {
            d.click(Left, "", led(2))?;
            let off = same(sounding(d), vec![1, 3, 4]);
            d.click(Left, "", led(2))?;
            Ok(both(off, same(sounding(d), vec![1, 2, 3, 4])))
        }),
        rack("solo-click", RACK, "Ctrl+click on the mute light solos the channel, again unsolos it", |d| {
            d.click(Left, "Ctrl", led(3))?;
            let on = same(sounding(d), vec![3]);
            d.click(Left, "Ctrl", led(3))?;
            Ok(both(on, same(sounding(d), vec![1, 2, 3, 4])))
        }),
        rack("solo-menu", RACK, "a right click on the mute light offers Solo", |d| {
            d.click(Right, "", led(3))?;
            d.choose("Solo")?;
            Ok(same(sounding(d), vec![3]))
        }),
        rack("solo-lock", RACK, "Shift+click on the mute light locks its state, so a solo leaves it", |d| {
            d.click(Left, "Shift", led(1))?;
            d.click(Left, "Ctrl", led(3))?;
            Ok(same(sounding(d), vec![1, 3]))
        }),
        rack("group", RACK, "Alt+G puts the selected channels in a named group, which the display filter then shows alone", |d| {
            select(d, &[2, 4])?;
            d.key("Alt+G")?;
            d.enter("Drums")?;
            let shown: Vec<usize> = os_app::rack::shown(&d.app.state.session).iter().map(|r| r + 1).collect();
            let names: Vec<String> = os_app::rack::groups(d.project()).iter().map(|g| g.name.to_string()).collect();
            Ok(both(same(names, vec!["Drums".to_string()]), same(shown, vec![2, 4])))
        }),
        rack("group-keys", RACK, "Page Down shows the next channel group and Page Up the previous one", |d| {
            select(d, &[2, 4])?;
            d.key("Alt+G")?;
            d.enter("Drums")?;
            let shown = |d: &Desk| os_app::rack::shown(&d.app.state.session).len();
            d.click(Left, "", |a| *a == Action::RackFilter)?;
            d.choose("All")?;
            let all = same(shown(d), 4);
            d.focus(Win::ChannelRack);
            d.key("PgDn")?;
            let next = same(shown(d), 2);
            d.key("PgUp")?;
            Ok(both(both(all, next), same(shown(d), 4)))
        }),
        rack("zip", RACK, "Alt+Z shows the selected channels compact and Alt+U shows all in full again", |d| {
            let height = |d: &Desk| d.find(|a| *a == Action::ChannelSelect(1)).map(|r| r.h);
            let full = height(d)?;
            select(d, &[2])?;
            d.key("Alt+Z")?;
            let zipped = height(d).unwrap_or(0.0);
            d.key("Alt+U")?;
            Ok(Outcome { pass: zipped < full * 0.7 && height(d)? == full, measured: format!("{full} px, {zipped} px, {} px", height(d)?) })
        }),
        rack("free-tracks", RACK, "Ctrl+L gives the selected channels the first free mixer tracks", |d| {
            for row in [2, 1] {
                channel_menu(d, row, "Clone")?;
            }
            select(d, &[1, 3])?;
            d.key("Ctrl+L")?;
            let c = &d.project().channels;
            Ok(same((c[0].mixer_track, c[1].mixer_track, c[2].mixer_track, c[3].mixer_track), (5, 1, 6, 2)))
        }),
        rack("rotate", SHORTCUTS, "Shift+Ctrl+Right moves the steps one to the right and Shift+Ctrl+Left back", |d| {
            select(d, &[1])?;
            d.key("Shift+Ctrl+Right")?;
            let right = same(steps(d, 0), vec![2, 6, 10, 14]);
            d.key("Shift+Ctrl+Left")?;
            Ok(both(right, same(steps(d, 0), vec![1, 5, 9, 13])))
        }),
        rack("copy-channel", RACK, "Ctrl+C on one channel and Ctrl+V on another copies the steps", |d| {
            select(d, &[1])?;
            d.key("Ctrl+C")?;
            select(d, &[4])?;
            d.key("Ctrl+V")?;
            Ok(same((steps(d, 0), steps(d, 3)), (vec![1, 5, 9, 13], vec![1, 5, 9, 13])))
        }),
        rack("cut-pattern", RACK, "Ctrl+X in one pattern and Ctrl+V in another moves the steps", |d| {
            select(d, &[1])?;
            d.key("Ctrl+X")?;
            let cut = same(steps(d, 0), vec![]);
            d.key("Num 2")?;
            d.focus(Win::ChannelRack);
            d.key("Ctrl+V")?;
            Ok(both(cut, same((d.app.state.pattern(), steps(d, 0)), (2, vec![1, 5, 9, 13]))))
        }),
        rack("fill", RACK, "Fill each 4 steps turns on steps 1, 5, 9 and 13", |d| {
            channel_menu(d, 4, "Fill each 4 steps")?;
            Ok(same(steps(d, 3), vec![1, 5, 9, 13]))
        }),
        rack("fill-2", RACK, "Fill each 2 steps turns on every other step", |d| {
            channel_menu(d, 4, "Fill each 2 steps")?;
            Ok(same(steps(d, 3), vec![1, 3, 5, 7, 9, 11, 13, 15]))
        }),
        rack("graph-keys", RACK, "Ctrl+K opens and closes the graph editor", |d| {
            d.key("Ctrl+K")?;
            let open = same(d.app.state.rack.graph_open, true);
            d.key("Ctrl+K")?;
            Ok(both(open, same(d.app.state.rack.graph_open, false)))
        }),
        rack("graph-edit", RACK, "in the graph editor a click on a column sets that step's velocity", |d| {
            select(d, &[1])?;
            d.key("Ctrl+K")?;
            let at = graph_point(d, 5, 0.5)?;
            let before = velocities(d);
            d.click_at(Left, "", at);
            let v = velocities(d);
            Ok(Outcome { pass: v[1].abs_diff(64) <= 3 && v[0] == before[0] && v[2..] == before[2..], measured: format!("{before:?}, then {v:?}") })
        }),
        rack("graph-ramp", RACK, "a right drag in the graph editor makes a ramp between the first and the last step", |d| {
            select(d, &[1])?;
            d.key("Ctrl+K")?;
            let (a, b) = (graph_point(d, 1, 0.25)?, graph_point(d, 13, 1.0)?);
            d.drag(Right, "", a, b);
            let v = velocities(d);
            let pass = v.len() == 4 && v.iter().zip([32, 64, 96, 127]).all(|(a, b)| a.abs_diff(b) <= 5);
            Ok(Outcome { pass, measured: format!("{v:?}") })
        }),
        rack("graph-scale", RACK, "a Ctrl drag of one column in the graph editor scales the others with it", |d| {
            select(d, &[1])?;
            d.key("Ctrl+K")?;
            let (a, b) = (graph_point(d, 1, 0.8)?, graph_point(d, 1, 0.4)?);
            let before = velocities(d);
            d.drag(Left, "Ctrl", a, b);
            let v = velocities(d);
            let pass = v.iter().zip(&before).all(|(v, b)| v < b) && v.iter().all(|x| x.abs_diff(v[0]) <= 1);
            Ok(Outcome { pass, measured: format!("{before:?}, then {v:?}") })
        }),
        rack("graph-reset", RACK, "Alt+click in the graph editor resets a step", |d| {
            select(d, &[1])?;
            d.key("Ctrl+K")?;
            let before = velocities(d);
            let at = graph_point(d, 5, 0.2)?;
            d.click_at(Left, "", at);
            let low = velocities(d);
            d.click_at(Left, "Alt", at);
            Ok(both(same(low[1] < before[1], true), same(velocities(d), before)))
        }),
        rack("mute-removed", RACK, "with Mute removed steps on, a step turned off keeps its settings and comes back with them", |d| {
            if !d.app.state.rack.opts.contains("Mute removed steps") {
                menu(d, "Mute removed steps")?;
            }
            select(d, &[1])?;
            d.key("Ctrl+K")?;
            let at = graph_point(d, 5, 0.25)?;
            d.click_at(Left, "", at);
            let set = velocities(d)[1];
            d.click(Right, "", step(1, 5))?;
            let off = same(steps(d, 0), vec![1, 9, 13]);
            d.click(Left, "", step(1, 5))?;
            Ok(both(off, same((steps(d, 0), velocities(d)[1]), (vec![1, 5, 9, 13], set))))
        }),
        rack("mixer-selectors", RACK, "Alt+M shows and hides the mixer track selectors", |d| {
            let shown = |d: &Desk| d.find(|a| *a == Action::RackMixer(0)).is_ok();
            let before = shown(d);
            d.key("Alt+M")?;
            let after = shown(d);
            d.key("Alt+M")?;
            Ok(both(same(after, !before), same(shown(d), before)))
        }),
        rack("mixer-drag", RACK, "a vertical drag on a mixer track selector changes the channel's mixer track", |d| {
            if d.find(|a| *a == Action::RackMixer(0)).is_err() {
                d.key("Alt+M")?;
            }
            let r = d.find(|a| *a == Action::RackMixer(0))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() - 40.0));
            let t = d.project().channels[0].mixer_track;
            Ok(Outcome { pass: t > 1, measured: format!("track 1, then {t}") })
        }),
        rack("preview-channel", RACK, "Ctrl+click on a channel button does not open its settings", |d| {
            d.click(Left, "Ctrl", |a| *a == Action::ChannelSelect(1))?;
            Ok(same(d.shown(Win::Plugin), false))
        }),
        rack("channel-menu", RACK, "a right click on a channel button offers the channel operations", |d| {
            d.click(Right, "", |a| *a == Action::ChannelSelect(1))?;
            let m = d.menu();
            let wanted = [
                "Piano roll", "Step parameters", "Rename, color and icon...", "Load sample...", "Insert", "Replace", "Clone", "Cut", "Copy",
                "Paste", "Fill each 2 steps", "Fill each 4 steps", "Fill each 8 steps", "Advanced fill...", "Rotate left", "Rotate right",
                "Receive notes from", "MIDI channel through", "Show waveform preview",
            ];
            let missing: Vec<&str> = wanted.into_iter().filter(|w| !m.iter().any(|l| l.eq_ignore_ascii_case(w))).collect();
            Ok(Outcome { pass: missing.is_empty(), measured: format!("missing {missing:?}") })
        }),
        rack("piano-roll", RACK, "Piano roll on the channel menu opens the piano roll on that channel", |d| {
            channel_menu(d, 3, "Piano roll")?;
            Ok(same((d.shown(Win::PianoRoll), d.app.state.selected_channel + 1), (true, 3)))
        }),
        rack("roll-preview", RACK, "a left click on a channel's piano roll preview opens the piano roll, another closes it", |d| {
            d.key("Num 2")?;
            d.settle();
            d.click(Left, "", |a| *a == Action::RackRoll(2))?;
            let open = same((d.shown(Win::PianoRoll), d.app.state.selected_channel + 1), (true, 3));
            d.app.state.raise(Win::ChannelRack);
            d.settle();
            d.click(Left, "", |a| *a == Action::RackRoll(2))?;
            Ok(both(open, same(d.shown(Win::PianoRoll), false)))
        }),
        rack("volume-default", RACK, "a new sampler channel plays at 78 % volume and goes to the master", |d| {
            menu(d, "Add one > Lemon Sampler")?;
            let c = d.project().channels.last().ok_or("no channel")?;
            Ok(same((d.project().channels.len(), (c.volume * 100.0).round(), c.mixer_track), (5, 78.0, 0)))
        }),
        rack("volume-reset", RACK, "a channel's volume knob goes back to its default with Reset on its menu", |d| {
            let r = d.find(|a| *a == Action::Knob(KnobId::ChanVol(0)))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() + 40.0));
            let turned = d.project().channels[0].volume;
            d.click(Right, "", |a| *a == Action::Knob(KnobId::ChanVol(0)))?;
            d.choose("Reset")?;
            let v = d.project().channels[0].volume;
            Ok(Outcome { pass: turned < 0.7 && (v - 0.78125).abs() < 0.01, measured: format!("{turned:.2}, then {v:.2}") })
        }),
        rack("pattern-wheel", RACK, "Shift with the wheel on the rack's title bar goes through the patterns", |d| {
            let r = d.find(|a| *a == Action::WinDrag(Win::ChannelRack))?;
            d.wheel("Shift", (r.cx(), r.cy()), 1.0);
            let on = same(d.app.state.pattern(), 2);
            d.wheel("Shift", (r.cx(), r.cy()), -1.0);
            Ok(both(on, same(d.app.state.pattern(), 1)))
        }),
        rack("focus-playlist", SHORTCUTS, "Ctrl+Enter goes to the playlist", |d| {
            d.key("Ctrl+Enter")?;
            Ok(same(d.app.state.z.last().copied(), Some(Win::Playlist)))
        }),
        rack("transpose", RACK, "Transpose selected moves the selected channels' notes by semitones", |d| {
            select(d, &[1])?;
            menu(d, "Transpose selected...")?;
            d.enter("3")?;
            let keys: Vec<u16> = d.notes().iter().map(|n| n.key).collect();
            Ok(same(keys, vec![63, 63, 60, 63, 63]))
        }),
        rack("swing-mix", RACK, "Set swing mix for selected > 0 % takes the selected channels out of the swing", |d| {
            select(d, &[1, 2])?;
            menu(d, "Set swing mix for selected > 0%")?;
            let mixes: Vec<f32> = d.project().channels.iter().map(|c| c.misc.swing).collect();
            Ok(same(mixes, vec![0.0, 0.0, 1.0, 1.0]))
        }),
        rack("gradient", RACK, "Color selected > Gradient colors the selected channels in steps", |d| {
            select(d, &[1, 2, 3, 4])?;
            d.key("Shift+Alt+C")?;
            let colors: Vec<_> = d.project().channels.iter().map(|c| c.color).collect();
            let distinct = colors.iter().enumerate().all(|(i, c)| c.is_some() && !colors[..i].contains(c));
            Ok(Outcome { pass: distinct, measured: format!("{colors:?}") })
        }),
    ]
}
