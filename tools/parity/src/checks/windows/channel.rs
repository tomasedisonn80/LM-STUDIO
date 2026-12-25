// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A plugin window's own controls: its title bar and strip, the Miscellaneous page, an effect's window, and a layer's
//! settings.

use os_app::app::{Action, Win, channel_info};
use os_app::knobs::KnobId;
use os_app::misc_page::{self, Hit, M};
use os_app::plugin_window::{Part, State, parts, part_at, tab_rect};
use os_app::rack::LayerHit;
use os_model::{Channel, LayerSettings, SlotPlugin};

use super::{same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};

const MAIN: &str = "chansettings_main.htm";
const MISC: &str = "chansettings_misc.htm";
const LAYER: &str = "chansettings_layer.htm";
const WRAPPER: &str = "wrapper.htm";
const AREA: &str = "Channel settings and plugin window";

type Done = Result<Outcome, String>;
type At = (f32, f32);

/// The window of a channel or an effect slot, without the system's part of it: what is done in the frame goes to the
/// app, and the frame shows what the app has.
struct Window<'a> {
    d: &'a mut Desk,
    row: usize,
    st: State,
}

fn screen(x: f32, y: f32) -> (i32, i32) {
    (x as i32, y as i32)
}

impl<'a> Window<'a> {
    fn open(d: &'a mut Desk, row: usize) -> Result<Window<'a>, String> {
        // Menus open over windows of the main window's own; there is none here.
        d.app.state.session.plugins.owner = 1;
        let info = info(d, row)?;
        Ok(Window { d, row, st: State::new(info, (560.0, 390.0), false) })
    }

    fn follow(&mut self) -> Result<(), String> {
        for e in std::mem::take(&mut self.st.events) {
            self.d.app.frame_event(self.row, e);
        }
        self.d.settle();
        self.st.info = info(self.d, self.row)?;
        Ok(())
    }

    fn part(&self, wanted: Part) -> Result<At, String> {
        let r = parts(&self.st).into_iter().find(|(_, p)| *p == wanted).ok_or_else(|| format!("no {wanted:?} in the window"))?.0;
        // The middle, or where nothing lies over it.
        let spots = [0.5, 0.25, 0.75, 0.1].map(|k| (r.x + r.w * k, r.y + r.h / 2.0));
        spots.into_iter().find(|p| part_at(&self.st, p.0, p.1) == Some(wanted)).ok_or_else(|| format!("{wanted:?} is covered"))
    }

    fn click(&mut self, wanted: Part) -> Result<(), String> {
        let (x, y) = self.part(wanted)?;
        self.click_at(x, y)
    }

    fn click_at(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.st.left_down(x, y, false, &screen);
        self.st.left_up(x, y);
        self.follow()
    }

    fn right(&mut self, wanted: Part) -> Result<(), String> {
        let (x, y) = self.part(wanted)?;
        self.right_at(x, y)
    }

    fn right_at(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.st.right_down(x, y, &screen);
        self.follow()
    }

    fn drag(&mut self, from: At, to: At, fine: bool) -> Result<(), String> {
        self.st.left_down(from.0, from.1, false, &screen);
        for i in 1..=8 {
            let t = i as f32 / 8.0;
            self.st.motion(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t, fine);
        }
        self.st.left_up(to.0, to.1);
        self.follow()
    }

    fn wheel(&mut self, wanted: Part, notches: f32) -> Result<(), String> {
        let (x, y) = self.part(wanted)?;
        self.st.wheel(x, y, notches);
        self.follow()
    }

    /// Shows the Miscellaneous page.
    fn misc(&mut self) -> Result<(), String> {
        let r = tab_rect(self.st.pages.len());
        self.click_at(r.cx(), r.cy())
    }

    /// A page point in the window.
    fn page(&self, p: At) -> At {
        (p.0 + os_app::plugin_window::BORDER, p.1 + self.st.area_y())
    }

    /// Where a control of the Miscellaneous page is.
    fn hit(&self, wanted: Hit) -> Result<At, String> {
        let mut found = Vec::new();
        for y in 0..(misc_page::PAGE_H as i32 / 2) {
            for x in 0..(misc_page::PAGE_W as i32 / 2) {
                let p = (x as f32 * 2.0, y as f32 * 2.0);
                if misc_page::hit(&self.st.misc_ui, p.0, p.1) == Some(wanted) {
                    found.push(p);
                }
            }
        }
        let p = found.get(found.len() / 2).copied().ok_or_else(|| format!("no {wanted:?} on the page"))?;
        Ok(self.page(p))
    }

    fn key(&self, k: i32, down: f32) -> At {
        self.page(misc_page::key_point(&self.st.misc_ui, k, down))
    }

    fn channel(&self) -> &Channel {
        &self.d.project().channels[self.row]
    }
}

fn info(d: &Desk, row: usize) -> Result<os_app::plugin_window::ChannelInfo, String> {
    let p = d.project();
    let found = if os_app::plugins::fx_of(row).is_some() { os_app::mixer::fx_info(p, row) } else { channel_info(p, row) };
    found.ok_or_else(|| "the window has nothing behind it".into())
}

/// A check in the window of channel 1.
fn strip(id: &str, page: &str, expected: &str, act: impl Fn(&mut Window) -> Done + 'static) -> Check {
    used(&format!("window.{id}"), AREA, page, expected, move |d| act(&mut Window::open(d, 0)?))
}

/// A check on the Miscellaneous page of channel 1.
fn misc(id: &str, expected: &str, act: impl Fn(&mut Window) -> Done + 'static) -> Check {
    used(&format!("misc.{id}"), AREA, MISC, expected, move |d| {
        let mut w = Window::open(d, 0)?;
        w.misc()?;
        act(&mut w)
    })
}

/// A check in the window of an effect: slot 1 of mixer track 2, with another effect in slot 2.
fn effect(id: &str, expected: &str, act: impl Fn(&mut Window) -> Done + 'static) -> Check {
    used(&format!("window.effect-{id}"), AREA, MAIN, expected, move |d| {
        let t = d.app.state.session.project.get_mut().mixer.iter_mut().find(|t| t.index == 2).ok_or("no mixer track 2")?;
        for (slot, name) in ["Fruity Delay 3", "Fruity Reeverb 2"].into_iter().enumerate() {
            t.slots[slot] = Some(SlotPlugin { id: os_model::Id::NONE, name: name.into(), state: Vec::new() });
        }
        d.settle();
        act(&mut Window::open(d, os_app::plugins::fx_key(2, 0))?)
    })
}

/// A check on a layer channel whose children are channels 1 to 3.
fn layer(id: &str, expected: &str, act: impl Fn(&mut Desk, usize) -> Done + 'static) -> Check {
    used(&format!("layer.{id}"), AREA, LAYER, expected, move |d| {
        d.app.state.rack.sel = [0, 1, 2].into();
        let row = os_app::playlist::add_layer_channel(&mut d.app.state);
        d.app.open_channel_window(row);
        d.settle();
        if d.project().channels[row].layer_children != [0, 1, 2] {
            return Err(format!("the layer starts with children {:?}", d.project().channels[row].layer_children));
        }
        act(d, row)
    })
}

fn press(d: &mut Desk, hit: LayerHit) -> Result<(), String> {
    d.click(Left, "", |a| matches!(a, Action::Layer(_, h) if *h == hit))
}

fn sounding(d: &Desk) -> Vec<bool> {
    d.project().channels.iter().map(|c| c.enabled).collect()
}

fn slots(w: &Window) -> Vec<bool> {
    w.d.project().mixer.iter().find(|t| t.index == 2).map(|t| t.slot_on[..2].to_vec()).unwrap_or_default()
}

/// The number of the note in the live stream's hands: what a click on the page's keyboard says it plays.
fn velocity_of(w: &mut Window, down: f32) -> Option<u8> {
    let p = w.key(60, down);
    w.st.left_down(p.0, p.1, false, &screen);
    let v = w.st.events.iter().find_map(|e| match e {
        os_app::plugin_window::FrameEvent::Note(60, v, true) => Some(*v),
        _ => None,
    });
    w.st.left_up(p.0, p.1);
    w.st.events.clear();
    v
}

fn zone(w: &Window) -> [i32; 2] {
    w.channel().misc.key_range
}

pub fn checks() -> Vec<Check> {
    let mut v = strips();
    v.extend(pages());
    v.extend(effects());
    v.extend(layers());
    v
}

fn strips() -> Vec<Check> {
    vec![
        strip("on", MAIN, "ON mutes the channel, and again turns it on", |w| {
            w.click(Part::On)?;
            let off = w.channel().enabled;
            w.click(Part::On)?;
            Ok(same((off, w.channel().enabled), (false, true)))
        }),
        strip("solo", MAIN, "the ON light's menu solos the channel, and again turns them all on", |w| {
            w.right(Part::On)?;
            w.d.choose("Solo")?;
            let alone = sounding(w.d);
            w.right(Part::On)?;
            w.d.choose("Solo")?;
            Ok(same((alone, sounding(w.d)), (vec![true, false, false, false], vec![true; 4])))
        }),
        strip("pan", MAIN, "PAN is the channel's panning", |w| {
            let p = w.part(Part::Knob(0))?;
            w.drag(p, (p.0, p.1 - 256.0), false)?;
            Ok(same((w.channel().pan * 100.0).round(), 50.0))
        }),
        strip("volume", MAIN, "VOL is the channel's volume", |w| {
            let (p, before) = (w.part(Part::Knob(1))?, w.channel().volume);
            w.drag(p, (p.0, p.1 + 256.0), false)?;
            Ok(same(((before - w.channel().volume) * 100.0).round(), 25.0))
        }),
        strip("fine", "basics_automation.htm", "Ctrl turns a knob finely", |w| {
            let (p, before) = (w.part(Part::Knob(1))?, w.channel().volume);
            w.drag(p, (p.0, p.1 + 256.0), true)?;
            let turned = before - w.channel().volume;
            Ok(Outcome { pass: turned > 0.0 && turned < 0.1, measured: format!("{turned:.3} for 256 pixels") })
        }),
        strip("pitch", MAIN, "PITCH bends by up to the range", |w| {
            let p = w.part(Part::Knob(2))?;
            w.drag(p, (p.0, p.1 - 600.0), false)?;
            Ok(same(w.channel().pitch_cents, 200))
        }),
        strip("range", MAIN, "RANGE sets how many semitones PITCH bends", |w| {
            let p = w.part(Part::Range)?;
            w.drag(p, (p.0, p.1 - 100.0), false)?;
            let p = w.part(Part::Knob(2))?;
            w.drag(p, (p.0, p.1 - 600.0), false)?;
            Ok(same((w.channel().misc.pitch_range, w.channel().pitch_cents), (12, 1200)))
        }),
        strip("knob-menu", MAIN, "a right click on a knob opens its menu, where Create automation clip is", |w| {
            w.right(Part::Knob(1))?;
            w.d.choose("Create automation clip")?;
            Ok(same(w.d.project().automations.len(), 1))
        }),
        strip("track-drag", MAIN, "the track selector is dragged to a mixer track", |w| {
            let p = w.part(Part::Track)?;
            w.drag(p, (p.0, p.1 - 40.0), false)?;
            Ok(same(w.channel().mixer_track, 5))
        }),
        strip("track-double", MAIN, "a double click on it shows the track in the mixer", |w| {
            let p = w.part(Part::Track)?;
            w.d.app.state.selected_mixer = 7;
            w.st.left_down(p.0, p.1, true, &screen);
            w.follow()?;
            Ok(same((w.d.app.state.selected_mixer, w.d.app.state.z.last() == Some(&Win::Mixer)), (1, true)))
        }),
        strip("track-free", MAIN, "a click on the TRACK label takes the next empty mixer track", |w| {
            w.d.app.state.session.project.get_mut().channels[0].mixer_track = 0;
            w.click(Part::TrackLabel)?;
            Ok(same(w.channel().mixer_track, 1))
        }),
        strip("cog", MAIN, "the cog hides and shows the strip", |w| {
            let shown = w.st.strip;
            w.click(Part::Gear)?;
            let hidden = w.st.strip;
            w.click(Part::Gear)?;
            Ok(same((shown, hidden, w.st.strip), (true, false, true)))
        }),
        strip("tabs", WRAPPER, "the first tab goes back to the plugin's own page", |w| {
            w.misc()?;
            let there = w.st.misc;
            w.click(Part::Tab(0))?;
            Ok(same((there, w.st.misc), (true, false)))
        }),
        strip("presets-right", WRAPPER, "a right click on the preset selector opens the preset menu", |w| {
            w.right(Part::Presets)?;
            let menu = w.d.menu();
            Ok(Outcome { pass: menu.iter().any(|l| l == "Browse presets"), measured: format!("{menu:?}") })
        }),
        strip("preset-arrows", WRAPPER, "the arrows step through the presets", |w| {
            use os_app::plugin_window::FrameEvent::PresetStep;
            let mut steps = Vec::new();
            for p in [Part::PresetPrev, Part::PresetNext] {
                let (x, y) = w.part(p)?;
                w.st.left_down(x, y, false, &screen);
                steps.append(&mut w.st.events);
            }
            Ok(same(steps, vec![PresetStep(-1), PresetStep(1)]))
        }),
        strip("rename", "chansettings.htm", "a right click on the title bar renames the channel", |w| {
            w.right(Part::Caption)?;
            w.d.enter("Lead")?;
            Ok(same(w.channel().name.clone(), Some("Lead".into())))
        }),
        strip("menu-piano-roll", WRAPPER, "Piano roll in its menu opens the channel's notes", |w| {
            w.click(Part::Menu)?;
            w.d.choose("Piano roll")?;
            Ok(same((w.d.shown(Win::PianoRoll), w.d.app.state.selected_channel), (true, 0)))
        }),
        strip("menu-delete", WRAPPER, "Delete in its menu removes the plugin", |w| {
            w.d.app.state.session.project.get_mut().channels[0].name = Some("Gone".into());
            w.click(Part::Menu)?;
            w.d.choose("Delete...")?;
            w.d.key("Enter")?;
            Ok(same(w.d.project().channels.iter().any(|c| c.name.as_deref() == Some("Gone")), false))
        }),
        strip("menu-color", WRAPPER, "Random color in its menu gives the channel another color", |w| {
            let before = w.channel().color;
            w.click(Part::Menu)?;
            w.d.choose("Random color")?;
            Ok(Outcome { pass: w.channel().color != before, measured: format!("{:?}, before {before:?}", w.channel().color) })
        }),
        strip("menu-free", WRAPPER, "Route to free mixer track in its menu takes the first empty track", |w| {
            w.d.app.state.session.project.get_mut().channels[0].mixer_track = 0;
            w.click(Part::Menu)?;
            w.d.choose("Route to free mixer track")?;
            Ok(same(w.channel().mixer_track, 1))
        }),
        strip("close", WRAPPER, "the close button closes the window", |w| {
            let (x, y) = w.part(Part::Close)?;
            w.st.left_down(x, y, false, &screen);
            w.st.left_up(x, y);
            Ok(same(std::mem::take(&mut w.st.events), vec![os_app::plugin_window::FrameEvent::Close]))
        }),
    ]
}

fn pages() -> Vec<Check> {
    let knob = |id: &str, m: M, expected: &str, read: fn(&Channel) -> f32| {
        let expected = expected.to_string();
        misc(id, &expected, move |w| {
            let (p, before) = (w.hit(Hit::Value(m))?, read(w.channel()));
            // Downwards from the top half of its travel, upwards from the rest.
            let from = misc_page::default_of(m);
            let dy = if from > 0.6 { 64.0 } else { -64.0 };
            w.drag(p, (p.0, p.1 + dy), false)?;
            let after = read(w.channel());
            Ok(Outcome { pass: (after > before) == (dy < 0.0) && after != before, measured: format!("{before:.3} to {after:.3}") })
        })
    };
    let switch = |id: &str, m: M, expected: &str, read: fn(&Channel) -> bool| {
        let expected = expected.to_string();
        misc(id, &expected, move |w| {
            let (p, before) = (w.hit(Hit::Value(m))?, read(w.channel()));
            w.click_at(p.0, p.1)?;
            let once = read(w.channel());
            w.click_at(p.0, p.1)?;
            Ok(same((once, read(w.channel())), (!before, before)))
        })
    };
    vec![
        knob("pan", M::LevelPan, "PAN in Levels adjustment moves the notes left or right", |c| c.misc.levels[0]),
        knob("volume", M::LevelVol, "VOL in Levels adjustment goes above the channel's volume", |c| c.misc.levels[1]),
        knob("modx", M::LevelModX, "MODX is adjusted", |c| c.misc.levels[2]),
        knob("mody", M::LevelModY, "MODY is adjusted", |c| c.misc.levels[3]),
        knob("slide", M::PolySlide, "SLIDE sets the portamento time", |c| c.misc.slide),
        knob("gate", M::TimeGate, "Gate starts off, fully right, and turns down", |c| c.misc.gate),
        knob("shift", M::TimeShift, "Shift delays the notes", |c| c.misc.shift),
        knob("swing", M::TimeSwing, "the swing mix starts full and turns down", |c| c.misc.swing),
        knob("arp-time", M::ArpTime, "the arpeggiator's time", |c| c.misc.arp.time),
        knob("arp-gate", M::ArpGate, "the arpeggiator's gate", |c| c.misc.arp.gate),
        knob("echo-feed", M::EchoFeed, "FEED starts off, fully left", |c| c.misc.echo.feed),
        knob("echo-pan", M::EchoPan, "the echoes' panning", |c| c.misc.echo.pan),
        knob("echo-modx", M::EchoModX, "the echoes' MODX", |c| c.misc.echo.mod_x),
        knob("echo-mody", M::EchoModY, "the echoes' MODY", |c| c.misc.echo.mod_y),
        knob("echo-pitch", M::EchoPitch, "the echoes' pitch", |c| c.misc.echo.pitch),
        knob("echo-time", M::EchoTime, "the echoes' time", |c| c.misc.echo.time),
        knob("track-pan", M::KeyPan, "keyboard tracking to panning", |c| c.misc.tracking[1].pan),
        knob("track-modx", M::KeyModX, "keyboard tracking to Mod X", |c| c.misc.tracking[1].mod_x),
        knob("track-mody", M::KeyModY, "keyboard tracking to Mod Y", |c| c.misc.tracking[1].mod_y),
        switch("mono", M::Mono, "Mono is switched", |c| c.misc.mono),
        switch("porta", M::Porta, "Porta is switched", |c| c.misc.porta),
        switch("full-porta", M::FullPorta, "Full porta is switched", |c| c.misc.full_porta),
        switch("arp-slide", M::ArpSlide, "the arpeggiator's slide is switched", |c| c.misc.arp.slide),
        switch("ping-pong", M::PingPong, "Ping pong is switched", |c| c.misc.echo.ping_pong),
        switch("fat", M::FatMode, "Fat mode is switched", |c| c.misc.echo.fat),
        switch("main-pitch", M::MainPitch, "Enable main pitch is switched", |c| c.misc.main_pitch),
        switch("add-key", M::AddKey, "Add to key is switched", |c| c.misc.add_key),
        misc("poly", "MAX is dragged; it starts with dashes, without a limit", |w| {
            let (p, before) = (w.hit(Hit::Value(M::PolyMax))?, w.channel().misc.max_poly);
            w.drag(p, (p.0, p.1 - 32.0), false)?;
            Ok(same((before, w.channel().misc.max_poly), (0, 4)))
        }),
        misc("arp-off", "the arpeggiator starts off", |w| Ok(same(w.channel().misc.arp.direction, 0))),
        misc("arp-direction", "the icons set the arpeggiator's direction: off, up, down, up-down, up-down with doubled ends, random", |w| {
            let mut got = Vec::new();
            for i in [1, 2, 3, 4, 5, 0] {
                let p = w.hit(Hit::ArpDir(i))?;
                w.click_at(p.0, p.1)?;
                got.push(w.channel().misc.arp.direction);
            }
            Ok(same(got, vec![1, 2, 3, 4, 5, 0]))
        }),
        misc("arp-range", "the arpeggiator's range is set in octaves", |w| {
            let p = w.hit(Hit::Step(M::ArpRange, 1))?;
            w.click_at(p.0, p.1)?;
            Ok(same(w.channel().misc.arp.range, 2))
        }),
        misc("arp-repeat", "a note of the arpeggio is repeated", |w| {
            let p = w.hit(Hit::Step(M::ArpRepeat, 1))?;
            w.click_at(p.0, p.1)?;
            Ok(same(w.channel().misc.arp.repeat, 2))
        }),
        misc("arp-chord", "a chord is picked for the arpeggiator", |w| {
            let p = w.hit(Hit::Value(M::ArpChord))?;
            w.click_at(p.0, p.1)?;
            w.d.choose("Chords > Major")?;
            Ok(same(w.channel().misc.arp.chord, 1))
        }),
        misc("arp-time-set", "a right click on the arpeggiator's time sets a preset time", |w| {
            let p = w.hit(Hit::Value(M::ArpTime))?;
            w.right_at(p.0, p.1)?;
            w.d.choose("Set > 1 beat")?;
            let stored = 450.0 + w.channel().misc.arp.time * 997.0;
            let ticks = os_engine::channel_notes::law_ticks(stored.round() as i32, 96);
            Ok(same(ticks.abs_diff(96) <= 1, true))
        }),
        misc("echo-count", "the number of echoes is set", |w| {
            let p = w.hit(Hit::Step(M::Echoes, 1))?;
            w.click_at(p.0, p.1)?;
            Ok(same(w.channel().misc.echo.echoes, 5))
        }),
        misc("echo-presets", "the echo delay's arrow has presets", |w| {
            let p = w.hit(Hit::EchoMenu)?;
            w.click_at(p.0, p.1)?;
            w.d.choose("Quarter notes")?;
            let e = w.channel().misc.echo;
            Ok(same((e.feed > 0.0, (e.time * 8.0).round()), (true, 4.0)))
        }),
        misc("cut-itself", "Cut itself sets Cut and Cut by to the same group", |w| {
            let p = w.hit(Hit::CutSelf)?;
            w.click_at(p.0, p.1)?;
            let m = w.channel().misc;
            Ok(same((m.cut > 0, m.cut == m.cut_by), (true, true)))
        }),
        misc("cut", "Cut and Cut by start with no group and are dragged", |w| {
            let m = w.channel().misc;
            let before = (m.cut, m.cut_by);
            for (value, dy) in [(M::Cut, 8.0), (M::CutBy, 16.0)] {
                let p = w.hit(Hit::Value(value))?;
                w.drag(p, (p.0, p.1 - dy), false)?;
            }
            let m = w.channel().misc;
            Ok(same((before, (m.cut, m.cut_by)), ((0, 0), (1, 2))))
        }),
        misc("tracking-tabs", "Vol and Key show their own trackers", |w| {
            let p = w.hit(Hit::TrackTab(false))?;
            w.click_at(p.0, p.1)?;
            let p = w.hit(Hit::Value(M::VolModX))?;
            w.drag(p, (p.0, p.1 - 64.0), false)?;
            let t = w.channel().misc.tracking;
            Ok(same((t[0].mod_x > 0.0, t[1].mod_x), (true, 0.0)))
        }),
        misc("truncate-swing", "a right click on Swing truncates the swung notes", |w| {
            let p = w.hit(Hit::Value(M::TimeSwing))?;
            w.right_at(p.0, p.1)?;
            w.d.choose("Truncate swing notes")?;
            Ok(same(w.channel().misc.truncate_swing, true))
        }),
        misc("reset-knob", "Reset in a knob's menu puts it back", |w| {
            let p = w.hit(Hit::Value(M::KeyModX))?;
            w.drag(p, (p.0, p.1 - 64.0), false)?;
            w.right_at(p.0, p.1)?;
            w.d.choose("Reset")?;
            Ok(same(w.channel().misc.tracking[1].mod_x, 0.0))
        }),
        misc("root", "a right click on a key sets the root note, C5 at first", |w| {
            let before = w.channel().misc.root;
            let p = w.key(64, 0.9);
            w.right_at(p.0, p.1)?;
            Ok(same((before, w.channel().misc.root), (60, 64)))
        }),
        misc("key-velocity", "a click further down a key plays it louder", |w| {
            let (soft, loud) = (velocity_of(w, 0.05), velocity_of(w, 0.95));
            Ok(Outcome { pass: soft.is_some() && soft < loud, measured: format!("{soft:?} at the top, {loud:?} at the bottom") })
        }),
        misc("zone", "dragging on the ruler sets the keys that play", |w| {
            let (a, b) = (w.key(55, -1.0), w.key(67, -1.0));
            let before = zone(w);
            w.drag(a, b, false)?;
            Ok(same((before, zone(w)), ([0, 256], [55, 67])))
        }),
        misc("zone-edge", "an end of the region is dragged on its own", |w| {
            let (a, b, c) = (w.key(55, -1.0), w.key(67, -1.0), w.key(72, -1.0));
            w.drag(a, b, false)?;
            w.drag(b, c, false)?;
            Ok(same(zone(w), [55, 72]))
        }),
        misc("reset", "Reset puts the root note back and removes the region", |w| {
            let (a, b, k) = (w.key(55, -1.0), w.key(67, -1.0), w.key(64, 0.9));
            w.drag(a, b, false)?;
            w.right_at(k.0, k.1)?;
            let p = w.hit(Hit::Reset)?;
            w.click_at(p.0, p.1)?;
            Ok(same((w.channel().misc.root, zone(w)), (60, [0, 256])))
        }),
        misc("fine", "FINE tunes in cents, up to 100", |w| {
            let p = w.hit(Hit::Value(M::Fine))?;
            w.drag(p, (p.0 + 400.0, p.1), false)?;
            Ok(same(w.channel().misc.fine, 100))
        }),
        misc("multi-touch", "the multi-touch button makes the keys larger", |w| {
            let width = |w: &Window| w.key(72, 0.9).0 - w.key(60, 0.9).0;
            let before = width(w);
            let p = w.hit(Hit::Touch)?;
            w.click_at(p.0, p.1)?;
            Ok(same(width(w) / before, 2.0))
        }),
    ]
}

fn effects() -> Vec<Check> {
    vec![
        effect("on", "ON turns the effect off and on", |w| {
            w.click(Part::On)?;
            let off = slots(w);
            w.click(Part::On)?;
            Ok(same((off, slots(w)), (vec![false, true], vec![true, true])))
        }),
        effect("solo", "the ON light's menu solos the effect, and again turns them all on", |w| {
            w.right(Part::On)?;
            w.d.choose("Solo")?;
            let alone = slots(w);
            w.right(Part::On)?;
            w.d.choose("Solo")?;
            Ok(same((alone, slots(w)), (vec![true, false], vec![true, true])))
        }),
        effect("mix", "the level knob is the effect's mix level, as in the mixer's slot", |w| {
            let p = w.part(Part::Knob(1))?;
            w.drag(p, (p.0, p.1 + 512.0), false)?;
            let shown = w.d.app.state.knob(KnobId::SlotMix(2, 0));
            Ok(same((shown * 100.0).round(), 50.0))
        }),
        effect("smart-disable", "the window's menu switches smart disable and threaded processing", |w| {
            let cpu = |w: &Window| w.d.project().mixer.iter().find(|t| t.index == 2).map(|t| t.slot_cpu[0]).unwrap_or_default();
            let before = cpu(w);
            for entry in ["Auto-bypass when silent", "Allow threaded processing"] {
                w.click(Part::Menu)?;
                w.d.choose(entry)?;
            }
            let after = cpu(w);
            Ok(same((after.smart_disable != before.smart_disable, after.threaded != before.threaded), (true, true)))
        }),
        effect("mix-undo", "Ctrl+Z takes the turn back", |w| {
            w.wheel(Part::Knob(1), -8.0)?;
            let turned = w.d.app.state.knob(KnobId::SlotMix(2, 0));
            w.d.key("Ctrl+Z")?;
            Ok(same((turned < 1.0, w.d.app.state.knob(KnobId::SlotMix(2, 0))), (true, 1.0)))
        }),
    ]
}

fn layers() -> Vec<Check> {
    let children = |d: &Desk, row: usize| d.project().channels[row].layer_children.clone();
    let mode = |id: &str, flag: u32, expected: &str| {
        let expected = expected.to_string();
        layer(id, &expected, move |d, row| {
            press(d, LayerHit::Mode(flag))?;
            Ok(same(d.project().channels[row].misc.layer.flags & flag, flag))
        })
    };
    vec![
        layer("set", "Set children takes the selected channels, and the others leave", move |d, row| {
            d.app.state.rack.sel = [2, 3].into();
            press(d, LayerHit::SetChildren)?;
            Ok(same(children(d, row), vec![2, 3]))
        }),
        layer("show", "Show children selects them in the rack and nothing else", |d, _| {
            d.app.state.rack.sel = [3].into();
            press(d, LayerHit::ShowChildren)?;
            Ok(same(d.app.state.rack.sel.iter().copied().collect::<Vec<_>>(), vec![0, 1, 2]))
        }),
        mode("random", LayerSettings::RANDOM, "Random plays one child at a time"),
        mode("sequential", LayerSettings::IN_TURN, "Sequential plays the children in turn"),
        mode("crossfade", LayerSettings::CROSSFADE, "Crossfade blends the children"),
        layer("split", "Split children gives each child one key, from the root key up", |d, _| {
            press(d, LayerHit::SplitChildren)?;
            Ok(same(d.project().channels[..3].iter().map(|c| (c.misc.root, c.misc.key_range)).collect::<Vec<_>>(), vec![(60, [60, 60]), (61, [61, 61]), (62, [62, 62])]))
        }),
        layer("reset", "Reset children undoes the split", |d, _| {
            press(d, LayerHit::SplitChildren)?;
            press(d, LayerHit::ResetChildren)?;
            Ok(same(d.project().channels[..3].iter().all(|c| (c.misc.root, c.misc.key_range) == (60, [0, 256])), true))
        }),
        layer("group", "Group children asks for a name and makes a group of them", |d, _| {
            press(d, LayerHit::GroupChildren)?;
            d.enter("Layered")?;
            let p = d.project();
            let g = p.groups.iter().position(|g| g == "Layered").map(|g| g as u32);
            Ok(same((g.is_some(), p.channels[..3].iter().all(|c| c.rack.group == g)), (true, true)))
        }),
        layer("delete", "Delete children takes the selected ones out of the layer", move |d, row| {
            d.app.state.rack.sel = [1].into();
            press(d, LayerHit::DeleteChildren)?;
            Ok(same(children(d, row), vec![0, 2]))
        }),
        layer("pitch", "PITCH turns the layer's pitch", |d, row| {
            let at = d.find(|a| *a == Action::Knob(os_app::knobs::KnobId::ChanPitch(row)))?;
            d.wheel("", (at.cx(), at.cy()), 1.0);
            Ok(same(d.project().channels[row].pitch_cents > 0, true))
        }),
        layer("keys", "a click on the preview keyboard plays the layer and leaves its root key", |d, row| {
            let at = d.find(|a| *a == Action::LayerKeys(row))?;
            d.app.mouse_move(at.x + 100.0, at.bottom() - 4.0);
            d.app.mouse_down();
            let held = d.app.state.piano.held;
            d.app.mouse_up();
            Ok(same((held.is_some(), d.app.state.piano.held, d.project().channels[row].misc.root), (true, None, 60)))
        }),
        layer("root", "a right click on a key makes it the layer's root key", |d, row| {
            let at = d.find(|a| *a == Action::LayerKeys(row))?;
            d.click_at(Right, "", (at.x + 2.0, at.bottom() - 4.0));
            Ok(same(d.project().channels[row].misc.root, 24))
        }),
        layer("range", "a drag on the ruler above the keys sets the keys it answers", |d, row| {
            let at = d.find(|a| *a == Action::LayerZone(row))?;
            let octave = at.w / 7.0;
            d.drag(Left, "", (at.x + octave + 2.0, at.cy()), (at.x + octave * 2.0 + 2.0, at.cy()));
            Ok(same(d.project().channels[row].misc.key_range, [36, 48]))
        }),
        layer("rack", "a right click on the layer's button opens its menu", |d, row| {
            d.focus(Win::ChannelRack);
            d.click(Right, "", |a| *a == Action::ChannelSelect(row))?;
            Ok(same(d.menu().is_empty(), false))
        }),
    ]
}
