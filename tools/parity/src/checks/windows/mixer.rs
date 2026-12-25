// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The mixer: selection, switches, faders, routing, order, docks, effect slots, the equalizer and the keys.

use os_app::app::{Action, Win};
use os_app::knobs::KnobId;
use os_app::mixer::MHit;
use os_model::{Id, MixerTrack, SlotPlugin};

use super::{SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};

const MIXER: &str = "mixer.htm";
const MENU: &str = "mixer_mixermenu.htm";
const PROPERTIES: &str = "mixer_trackprops.htm";
const AREA: &str = "Mixer and routing";

type Done = Result<Outcome, String>;

/// A check with the mixer in front and track 1 selected.
fn mixer(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("mixer.{id}"), AREA, page, expected, move |d| {
        d.focus(Win::Mixer);
        select(d, &[1])?;
        act(d)
    })
}

fn hit(h: MHit) -> impl Fn(&Action) -> bool {
    move |a| *a == Action::Mix(h)
}

fn track(d: &Desk, n: u16) -> &MixerTrack {
    d.project().mixer.iter().find(|m| m.index == n).expect("a mixer track of the project")
}

/// A point on the name of a track.
fn label(d: &Desk, n: u16) -> Result<(f32, f32), String> {
    let r = d.find(hit(MHit::Strip(n)))?;
    Ok((r.cx(), r.y + 10.0))
}

fn click(d: &mut Desk, button: crate::desk::Button, held: &str, n: u16) -> Result<(), String> {
    let at = label(d, n)?;
    d.click_at(button, held, at);
    Ok(())
}

fn select(d: &mut Desk, tracks: &[u16]) -> Result<(), String> {
    for (i, &n) in tracks.iter().enumerate() {
        click(d, Left, if i == 0 { "" } else { "Ctrl+Shift" }, n)?;
    }
    Ok(())
}

fn selected(d: &Desk) -> Vec<u16> {
    let mut sel = os_app::mixer::selected(&d.app.state);
    sel.sort_unstable();
    sel
}

/// The tracks 1 to 6 that are not muted.
fn sounding(d: &Desk) -> Vec<u16> {
    (1..=6).filter(|&n| track(d, n).enabled).collect()
}

fn routes(d: &Desk, n: u16) -> Vec<u16> {
    let mut to = track(d, n).routes.clone();
    to.sort_unstable();
    to
}

fn track_menu(d: &mut Desk, n: u16, entry: &str) -> Result<(), String> {
    click(d, Right, "", n)?;
    d.choose(entry)
}

fn menu(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Left, "", hit(MHit::Options))?;
    d.choose(entry)
}

/// Changes a track of the open project before the check begins.
fn set(d: &mut Desk, n: u16, change: impl Fn(&mut MixerTrack)) {
    d.app.state.session.project.get_mut().mixer.iter_mut().filter(|m| m.index == n).for_each(change);
    d.settle();
}

/// Names tracks 1 to 4 `A` to `D`.
fn name_tracks(d: &mut Desk) {
    for (n, name) in (1..).zip(["A", "B", "C", "D"]) {
        set(d, n, |m| m.name = Some(name.into()));
    }
}

/// The names of tracks 1 to 6, `-` for one without.
fn names(d: &Desk) -> String {
    (1..=6).map(|n| track(d, n).name.clone().unwrap_or_else(|| "-".into())).collect()
}

/// Puts effects into the first slots of a track.
fn effects(d: &mut Desk, n: u16, names: &[&str]) {
    set(d, n, |m| {
        for (slot, name) in m.slots.iter_mut().zip(names) {
            *slot = Some(SlotPlugin { id: Id::NONE, name: (*name).into(), state: Vec::new() });
        }
    });
}

fn slot_names(d: &Desk, n: u16) -> Vec<String> {
    track(d, n).slots.iter().flatten().map(|p| p.name.clone()).collect()
}

const TWO: [&str; 2] = ["Fruity Balance", "Fruity Filter"];

fn channel_tracks(d: &Desk) -> Vec<u16> {
    d.project().channels.iter().map(|c| c.mixer_track).collect()
}

fn level(d: &Desk, n: u16) -> f64 {
    track(d, n).volume.unwrap_or(0.8)
}

pub fn checks() -> Vec<Check> {
    vec![
        // Selection.
        mixer("select", MIXER, "a click on a track selects it alone", |d| {
            select(d, &[2, 4])?;
            select(d, &[3])?;
            Ok(same(selected(d), vec![3]))
        }),
        mixer("select-more", SHORTCUTS, "Ctrl+Shift+left click selects several tracks", |d| {
            select(d, &[2, 4])?;
            Ok(same(selected(d), vec![2, 4]))
        }),
        mixer("select-drag", MIXER, "Ctrl+Shift and dragging selects the tracks passed", |d| {
            select(d, &[2])?;
            let (from, to) = (label(d, 2)?, label(d, 5)?);
            d.drag(Left, "Ctrl+Shift", from, to);
            Ok(same(selected(d), vec![2, 3, 4, 5]))
        }),
        mixer("select-all", SHORTCUTS, "Ctrl+A selects all insert tracks", |d| {
            d.key("Ctrl+A")?;
            Ok(Outcome { pass: (1..20).all(|n| selected(d).contains(&n)), measured: format!("{} tracks", selected(d).len()) })
        }),
        mixer("select-channels", SHORTCUTS, "Alt+L selects the channels linked to the track", |d| {
            select(d, &[3])?;
            d.key("Alt+L")?;
            Ok(same(d.app.state.rack.sel.iter().copied().collect::<Vec<usize>>(), vec![2]))
        }),
        mixer("select-sources", SHORTCUTS, "Ctrl+Alt+L selects the tracks routed to the track", |d| {
            set(d, 2, |m| m.routes = vec![0, 5]);
            set(d, 3, |m| m.routes = vec![0, 5]);
            select(d, &[5])?;
            d.key("Ctrl+Alt+L")?;
            let got = selected(d);
            Ok(Outcome { pass: got.contains(&2) && got.contains(&3) && !got.contains(&4), measured: format!("{got:?}") })
        }),
        // Mute and solo.
        mixer("mute", MIXER, "a click on the mute switch mutes, another one unmutes", |d| {
            d.click(Left, "", hit(MHit::Led(2)))?;
            let off = same(sounding(d), vec![1, 3, 4, 5, 6]);
            d.click(Left, "", hit(MHit::Led(2)))?;
            Ok(both(off, same(sounding(d), vec![1, 2, 3, 4, 5, 6])))
        }),
        mixer("solo-right", MIXER, "a right click on the mute switch solos, another one ends it", |d| {
            d.click(Right, "", hit(MHit::Led(2)))?;
            let on = same(sounding(d), vec![2]);
            d.click(Right, "", hit(MHit::Led(2)))?;
            Ok(both(on, same(sounding(d), vec![1, 2, 3, 4, 5, 6])))
        }),
        mixer("solo-ctrl", MIXER, "Ctrl+click on the mute switch solos", |d| {
            d.click(Left, "Ctrl", hit(MHit::Led(2)))?;
            Ok(same(sounding(d), vec![2]))
        }),
        mixer("solo-alt", MIXER, "Alt+click on the mute switch solos with the tracks routed to and from it", |d| {
            set(d, 2, |m| m.routes = vec![5]);
            set(d, 5, |m| m.routes = vec![6]);
            d.click(Left, "Alt", hit(MHit::Led(5)))?;
            Ok(same(sounding(d), vec![2, 5, 6]))
        }),
        mixer("unmute-all", MIXER, "Ctrl+right click on the mute switch unmutes all", |d| {
            d.click(Left, "", hit(MHit::Led(2)))?;
            d.click(Left, "", hit(MHit::Led(4)))?;
            d.click(Right, "Ctrl", hit(MHit::Led(1)))?;
            Ok(same(sounding(d), vec![1, 2, 3, 4, 5, 6]))
        }),
        mixer("mute-lock", MIXER, "Shift+click on the mute switch keeps the track on through a solo", |d| {
            d.click(Left, "Shift", hit(MHit::Led(3)))?;
            d.click(Right, "", hit(MHit::Led(2)))?;
            Ok(same(sounding(d), vec![2, 3]))
        }),
        mixer("solo-key", SHORTCUTS, "S solos the selected track", |d| {
            select(d, &[4])?;
            d.key("S")?;
            Ok(same(sounding(d), vec![4]))
        }),
        mixer("alt-solo-key", SHORTCUTS, "Alt+S solos the track with those routed to and from it", |d| {
            set(d, 2, |m| m.routes = vec![5]);
            select(d, &[5])?;
            d.key("Alt+S")?;
            Ok(same(sounding(d), vec![2, 5]))
        }),
        // Faders and switches.
        mixer("fader", MIXER, "dragging a fader up makes the track louder", |d| {
            let r = d.find(|a| *a == Action::Fader(2))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() - 20.0));
            Ok(Outcome { pass: level(d, 2) > 0.8 && level(d, 3) == 0.8, measured: format!("{:.2}", level(d, 2)) })
        }),
        mixer("fader-group", MIXER, "dragging the fader of a selected track moves all selected ones", |d| {
            select(d, &[2, 3, 4])?;
            let r = d.find(|a| *a == Action::Fader(3))?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() + 20.0));
            Ok(Outcome { pass: (2..=4).all(|n| level(d, n) < 0.8) && level(d, 5) == 0.8, measured: format!("{:.2}, {:.2}, {:.2}", level(d, 2), level(d, 3), level(d, 4)) })
        }),
        mixer("polarity", MIXER, "the phase switch turns the wave upside down", |d| {
            d.click(Left, "", hit(MHit::Polarity(2)))?;
            Ok(same(track(d, 2).polarity, true))
        }),
        mixer("swap", MIXER, "the swap switch exchanges left and right", |d| {
            d.click(Left, "", hit(MHit::Swap(2)))?;
            Ok(same(track(d, 2).swap, true))
        }),
        mixer("arm", MIXER, "a click on the record switch arms the track", |d| {
            d.click(Left, "", hit(MHit::Arm(2)))?;
            Ok(same(track(d, 2).armed, true))
        }),
        mixer("delay", PROPERTIES, "a click on the delay icon opens the track's delay settings", |d| {
            d.click(Left, "", hit(MHit::Latency(2)))?;
            Ok(Outcome { pass: d.menu().iter().any(|l| l.contains("ms")), measured: d.menu().join(", ") })
        }),
        // Names, order, adding and deleting.
        mixer("rename-key", SHORTCUTS, "F2 renames the selected track", |d| {
            select(d, &[2])?;
            d.key("F2")?;
            d.enter("Drums")?;
            Ok(same(track(d, 2).name.clone(), Some("Drums".into())))
        }),
        mixer("move-keys", SHORTCUTS, "Alt+Left and Alt+Right move the selected track", |d| {
            name_tracks(d);
            select(d, &[2])?;
            d.key("Alt+Right")?;
            let right = same(names(d), "ACBD--".into());
            d.keys(&["Alt+Left", "Alt+Left"])?;
            Ok(both(right, same(names(d), "BACD--".into())))
        }),
        mixer("move-channels", MIXER, "the channels linked to a track move with it", |d| {
            select(d, &[2])?;
            d.key("Alt+Right")?;
            Ok(same(channel_tracks(d), vec![1, 3, 2, 4]))
        }),
        mixer("move-wheel", SHORTCUTS, "Shift+mouse wheel over a track moves it", |d| {
            name_tracks(d);
            let at = label(d, 2)?;
            d.wheel("Shift", at, 1.0);
            let got = names(d);
            Ok(Outcome { pass: ["BACD--", "ACBD--"].contains(&got.as_str()), measured: got })
        }),
        mixer("add", MIXER, "the add button puts a track after the selected one and selects it", |d| {
            name_tracks(d);
            select(d, &[2])?;
            d.click(Left, "", hit(MHit::AddAfter))?;
            Ok(both(same(names(d), "AB-CD-".into()), same(selected(d), vec![3])))
        }),
        mixer("add-many", MIXER, "a right click on the add button adds as many tracks as entered", |d| {
            name_tracks(d);
            select(d, &[2])?;
            d.click(Right, "", hit(MHit::AddAfter))?;
            d.choose("Add multiple...")?;
            d.enter("2")?;
            Ok(same(names(d), "AB--CD".into()))
        }),
        mixer("insert", MENU, "Insert puts a track in front of the clicked one", |d| {
            name_tracks(d);
            track_menu(d, 2, "Insert one")?;
            Ok(same(names(d), "A-BCD-".into()))
        }),
        mixer("delete", MENU, "Delete removes the track", |d| {
            name_tracks(d);
            track_menu(d, 2, "Delete")?;
            Ok(same(names(d), "ACD---".into()))
        }),
        mixer("reset", MENU, "Reset to default takes the effects and the name", |d| {
            name_tracks(d);
            effects(d, 2, &TWO);
            track_menu(d, 2, "Reset selected track(s) to default")?;
            Ok(both(same(slot_names(d, 2), vec![]), same(track(d, 2).name.clone(), None)))
        }),
        mixer("trim", MENU, "Trim unused tracks deletes the tracks nothing uses", |d| {
            menu(d, "Trim unused tracks > Unlinked tracks only (15)")?;
            let left = d.project().mixer.iter().filter(|m| (1..=4).contains(&m.index)).count();
            Ok(Outcome { pass: left == 4 && d.project().mixer.len() < 21, measured: format!("{} tracks", d.project().mixer.len()) })
        }),
        mixer("dock", MENU, "Dock to puts the track in another dock", |d| {
            track_menu(d, 2, "Dock to > Left")?;
            Ok(same(track(d, 2).dock, os_model::DOCK_LEFT))
        }),
        mixer("separator", MENU, "Separator adds and removes one in front of the track", |d| {
            track_menu(d, 3, "Separator")?;
            let on = same(track(d, 3).separator, true);
            track_menu(d, 3, "Separator")?;
            Ok(both(on, same(track(d, 3).separator, false)))
        }),
        mixer("group", MENU, "Create group puts separators left and right of the selected tracks", |d| {
            select(d, &[3, 4])?;
            track_menu(d, 3, "Create group...")?;
            d.enter("Drums")?;
            Ok(same((2..=6).filter(|&n| track(d, n).separator).collect::<Vec<u16>>(), vec![3, 5]))
        }),
        // Routing.
        mixer("route-key", SHORTCUTS, "Ctrl+L links the selected channels to the track", |d| {
            d.app.state.rack.sel = [0, 1].into_iter().collect();
            select(d, &[6])?;
            d.key("Ctrl+L")?;
            Ok(same(channel_tracks(d), vec![6, 6, 3, 4]))
        }),
        mixer("route-from-key", SHORTCUTS, "Shift+Ctrl+L links the selected channels from the track on", |d| {
            d.app.state.rack.sel = [0, 1].into_iter().collect();
            select(d, &[6])?;
            d.key("Ctrl+Shift+L")?;
            Ok(same(channel_tracks(d), vec![6, 7, 3, 4]))
        }),
        mixer("send", MIXER, "a click on a send switch sends the selected track there too", |d| {
            d.click(Left, "", hit(MHit::Route(3)))?;
            Ok(same(routes(d, 1), vec![0, 3]))
        }),
        mixer("send-off", MIXER, "the switch over the send knob removes the send", |d| {
            d.click(Left, "", hit(MHit::Route(3)))?;
            d.click(Left, "", hit(MHit::Unroute(3)))?;
            Ok(same(routes(d, 1), vec![0]))
        }),
        mixer("send-only", MIXER, "a right click can route to the track only, without the master", |d| {
            d.click(Right, "", hit(MHit::Route(3)))?;
            d.choose("Route to this track only")?;
            Ok(same(routes(d, 1), vec![3]))
        }),
        mixer("sidechain", MIXER, "a sidechain is a send at level 0", |d| {
            d.click(Right, "", hit(MHit::Route(3)))?;
            d.choose("Sidechain to this track")?;
            let level = track(d, 1).send_levels.iter().find(|l| l.0 == 3).map(|l| l.1);
            Ok(both(same(routes(d, 1), vec![0, 3]), same(level, Some(0.0))))
        }),
        mixer("route-many", MENU, "Route selected to this track only sends the selected tracks there alone", |d| {
            select(d, &[1, 2, 5])?;
            click(d, Right, "", 5)?;
            let path = submenu_path(d, "Route selected to this track only")?;
            d.choose(&path)?;
            Ok(both(same(routes(d, 1), vec![5]), both(same(routes(d, 2), vec![5]), same(routes(d, 5), vec![0]))))
        }),
        mixer("reset-routing", MENU, "Reset routing sends the track to the master alone", |d| {
            set(d, 1, |m| m.routes = vec![3, 4]);
            track_menu(d, 1, "Reset selected track(s) routing")?;
            Ok(same(routes(d, 1), vec![0]))
        }),
        mixer("output-reset-click", MIXER, "Alt+click on the output menu removes the chosen outputs", |d| {
            set(d, 1, |m| m.audio_out = 0);
            set(d, 2, |m| m.audio_out = 1);
            d.click(Left, "Alt", hit(MHit::Output))?;
            Ok(same((track(d, 1).audio_out, track(d, 2).audio_out), (-1, -1)))
        }),
        mixer("output-reset", MIXER, "Reset mapping removes the outputs, not the master's", |d| {
            set(d, 0, |m| m.audio_out = 0);
            set(d, 1, |m| m.audio_out = 1);
            d.click(Right, "", hit(MHit::Output))?;
            d.choose("Reset mapping")?;
            Ok(same((track(d, 0).audio_out, track(d, 1).audio_out), (0, -1)))
        }),
        // Effect slots.
        mixer("slot-mute", MIXER, "a click on a slot's switch bypasses the effect", |d| {
            effects(d, 1, &TWO);
            d.click(Left, "", hit(MHit::SlotLed(0)))?;
            Ok(same(track(d, 1).slot_on[..3].to_vec(), vec![false, true, true]))
        }),
        mixer("slot-solo", MIXER, "Ctrl+click, Alt+click and right click on a slot's switch solo the effect", |d| {
            effects(d, 1, &TWO);
            let mut got = Vec::new();
            for (button, held) in [(Left, "Ctrl"), (Left, "Alt"), (Right, "")] {
                d.click(button, held, hit(MHit::SlotLed(1)))?;
                got.push(track(d, 1).slot_on[..3].to_vec());
                d.click(button, held, hit(MHit::SlotLed(1)))?;
            }
            Ok(same(got, vec![vec![false, true, false]; 3]))
        }),
        mixer("slot-wheel", MIXER, "Shift+mouse wheel over an effect moves it in the stack", |d| {
            effects(d, 1, &TWO);
            let r = d.find(hit(MHit::SlotName(1)))?;
            d.wheel("Shift", (r.cx(), r.cy()), 1.0);
            Ok(same(slot_names(d, 1), vec![TWO[1].into(), TWO[0].into()]))
        }),
        mixer("slot-drag", MIXER, "dragging an effect moves it in the stack", |d| {
            effects(d, 1, &TWO);
            let (a, b) = (d.find(hit(MHit::SlotName(0)))?, d.find(hit(MHit::SlotName(1)))?);
            d.drag(Left, "", (a.cx(), a.cy()), (b.cx(), b.cy() + 2.0));
            Ok(same(slot_names(d, 1), vec![TWO[1].into(), TWO[0].into()]))
        }),
        mixer("slot-delete", MIXER, "Delete in the slot's menu empties the slot", |d| {
            effects(d, 1, &TWO);
            d.click(Left, "", hit(MHit::SlotArrow(0)))?;
            d.choose("Delete...")?;
            Ok(Outcome { pass: slot_names(d, 1) == [TWO[1]] || !d.app.state.dialogs.is_empty(), measured: format!("{:?}", slot_names(d, 1)) })
        }),
        mixer("slot-count", MIXER, "a track holds 25 effects", |_| Ok(same(os_model::MAX_FX_SLOTS, 25))),
        mixer("effects-switch", MIXER, "the effects master switch bypasses all effects of the track", |d| {
            effects(d, 2, &TWO);
            d.click(Left, "", hit(MHit::Effects(2)))?;
            let off = same(track(d, 2).slots_enabled, false);
            d.click(Left, "", hit(MHit::Effects(2)))?;
            Ok(both(off, same(track(d, 2).slots_enabled, true)))
        }),
        mixer("effects-switch-all", MIXER, "after Ctrl+A the effects master switch works on every track", |d| {
            effects(d, 2, &TWO);
            effects(d, 4, &TWO);
            d.key("Ctrl+A")?;
            d.click(Left, "", hit(MHit::Effects(2)))?;
            Ok(same((track(d, 2).slots_enabled, track(d, 4).slots_enabled), (false, false)))
        }),
        mixer("effects-switch-empty", MIXER, "the effects master switch of a track without effects does nothing", |d| {
            d.click(Left, "", hit(MHit::Effects(2)))?;
            Ok(same(track(d, 2).slots_enabled, true))
        }),
        // The equalizer.
        mixer("eq-drag", MIXER, "dragging in the equalizer sets the band's frequency and level", |d| {
            let r = d.find(hit(MHit::EqGraph))?;
            let before = d.app.state.knob(KnobId::Eq(1, 1, 1));
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx() + r.w * 0.1, r.y + r.h * 0.25));
            let k = |f| d.app.state.knob(KnobId::Eq(1, 1, f));
            Ok(Outcome { pass: k(1) > before && k(0) > 0.6, measured: format!("frequency {:.2}, level {:.2}", k(1), k(0)) })
        }),
        mixer("eq-width", MIXER, "dragging with the right button sets the bandwidth and the level", |d| {
            let r = d.find(hit(MHit::EqGraph))?;
            let k = |d: &Desk, f| d.app.state.knob(KnobId::Eq(1, 1, f));
            let (frequency, width) = (k(d, 1), k(d, 2));
            d.drag(Right, "", (r.cx(), r.cy()), (r.cx() + r.w * 0.2, r.y + r.h * 0.25));
            Ok(Outcome { pass: k(d, 1) == frequency && k(d, 2) > width && k(d, 0) > 0.6, measured: format!("width {width:.2} to {:.2}, level {:.2}", k(d, 2), k(d, 0)) })
        }),
        // Views, windows and files.
        mixer("wave-view", SHORTCUTS, "Alt+W shows waves in place of the meters", |d| {
            d.key("Alt+W")?;
            Ok(same(d.app.state.mixer.waveforms, true))
        }),
        mixer("properties-key", SHORTCUTS, "Ctrl+Enter hides and shows the track properties", |d| {
            let shown = |d: &Desk| d.find(hit(MHit::EqGraph)).is_ok();
            let mut seen = vec![shown(d)];
            for _ in 0..2 {
                d.key("Ctrl+Enter")?;
                seen.push(shown(d));
            }
            Ok(same(seen, vec![true, false, true]))
        }),
        mixer("extra", MIXER, "the extra properties button hides and shows the phase and swap switches", |d| {
            d.click(Left, "", hit(MHit::Extra))?;
            let off = same(d.find(hit(MHit::Polarity(2))).is_ok(), false);
            d.click(Left, "", hit(MHit::Extra))?;
            Ok(both(off, same(d.find(hit(MHit::Polarity(2))).is_ok(), true)))
        }),
        mixer("layouts", MIXER, "the layout menu has 8 views", |d| {
            d.click(Left, "", hit(MHit::Layout))?;
            Ok(same(d.menu().iter().filter(|l| !l.is_empty()).count(), 8))
        }),
        mixer("save-state", SHORTCUTS, "Ctrl+Shift+S saves the track's state, which another track can open", |d| {
            name_tracks(d);
            set(d, 2, |m| m.volume = Some(0.5));
            select(d, &[2])?;
            d.key("Ctrl+Shift+S")?;
            track_menu(d, 5, "File > Open mixer track state > B")?;
            Ok(same(level(d, 5), 0.5))
        }),
        mixer("editor-key", SHORTCUTS, "Shift+E puts the audio editor into the first empty slot", |d| {
            effects(d, 1, &TWO[..1]);
            d.key("Shift+E")?;
            let got = slot_names(d, 1);
            Ok(Outcome { pass: got.len() == 2 && got[1].contains("Tesla"), measured: format!("{got:?}") })
        }),
    ]
}

/// The way to an entry of the open menu, which may be in a submenu.
fn submenu_path(d: &Desk, label: &str) -> Result<String, String> {
    fn find(items: &[os_app::playlist::PItem], label: &str) -> Option<String> {
        items.iter().find_map(|i| if i.label == label && !i.head { Some(label.to_string()) } else { find(&i.children, label).map(|p| format!("{} > {p}", i.label)) })
    }
    let popup = d.app.state.playlist.popup.as_ref().ok_or("no menu is open")?;
    find(&popup.items, label).ok_or_else(|| format!("no entry {label}"))
}
