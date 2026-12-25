// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The sampler's own pages: the sample with its waveform and time stretching, and the envelopes, LFOs and filter.

use std::sync::Arc;

use lemon_sampler::Shared;
use lemon_sampler::editor::{Act, Btn, Cmd, Logic, MenuReq, Mods};
use lemon_sampler::params::{SamplerParams, time_steps};
use lemon_sampler::view::{self, Model, SampleView, Target, Wave};
use os_dsp::articulator::knob_ticks;
use os_ui::kit::menu::MenuItem;

use super::same;
use crate::checks::{Check, Outcome, behaves};

const SAMPLE: &str = "chansettings_sampler.htm";
const ENVELOPE: &str = "chansettings_ins.htm";
const AREA: &str = "Sampler and envelope pages";

type Done = Result<Outcome, String>;
type At = (f32, f32);

const PLAIN: Mods = Mods { ctrl: false, shift: false, alt: false };
const SHIFT: Mods = Mods { shift: true, ..PLAIN };

/// A sampler's editor with a two second sample.
struct Page {
    l: Logic,
}

impl Page {
    fn paint(&mut self) -> Result<(), String> {
        let mut c = os_ui::Canvas::new(view::W, view::H, 1.0)?;
        let raw = self.l.shared.raw.lock().map_err(|e| e.to_string())?.clone();
        let sv = SampleView { sample: raw.as_deref().map(Wave::of), path: "", bits: 16, spectrum: None, tones: None };
        self.l.hits = view::paint(&mut c, &os_plugkit::palette(), &self.l.vals, &self.l.view, &sv, "", false);
        Ok(())
    }

    fn at(&mut self, t: &Target) -> Result<At, String> {
        self.paint()?;
        let h = self.l.hits.iter().rev().find(|h| h.t == *t).ok_or_else(|| format!("no {t:?} on the page"))?;
        Ok((h.r.cx(), h.r.cy()))
    }

    fn press(&mut self, b: Btn, t: &Target) -> Result<Vec<Act>, String> {
        let (x, y) = self.at(t)?;
        let acts = self.l.down(x, y, b, PLAIN, false);
        self.l.up(b);
        Ok(acts)
    }

    fn drag(&mut self, from: At, by: At, m: Mods) {
        self.l.down(from.0, from.1, Btn::Left, m, false);
        self.l.moved(from.0 + by.0, from.1 + by.1, m);
        self.l.up(Btn::Left);
    }

    /// The menu a press opens.
    fn menu(&mut self, b: Btn, t: &Target) -> Result<MenuReq, String> {
        self.press(b, t)?.into_iter().find_map(|a| if let Act::Menu(m, ..) = a { Some(m) } else { None }).ok_or_else(|| format!("no menu on {t:?}"))
    }

    fn pick(&mut self, menu: &MenuReq, name: &str) -> Result<Vec<Act>, String> {
        let m = self.l.menu(menu);
        let find = |items: &[MenuItem]| items.iter().position(|i| matches!(i, MenuItem::Item { label, enabled: true, .. } if label == name));
        let cmd = match find(&m.items) {
            Some(i) => m.cmds[i].clone(),
            None => m.subs.iter().find_map(|(_, s)| find(&s.items).map(|i| s.cmds[i].clone())).ok_or_else(|| format!("no {name:?} in the menu"))?,
        };
        Ok(self.l.pick(menu, cmd, 0.0, 0.0))
    }

    fn norm(&self, id: &str) -> f32 {
        self.l.vals.norm(id)
    }
}

/// A check on the sample page (`sub` `None`) or the envelope page of target `sub`.
fn page(id: &str, sub: Option<u8>, expected: &str, act: impl Fn(&mut Page) -> Done + 'static) -> Check {
    let manual = if sub.is_some() { ENVELOPE } else { SAMPLE };
    behaves(&format!("sampler-page.{id}"), AREA, manual, expected, move |lab| {
        let params = Arc::new(SamplerParams::default());
        let shared = Arc::new(Shared::default());
        shared.load(&lab.sine(441.0, 2.0)?, &params)?;
        shared.set_tempo(120.0);
        let mut l = Logic::new(params, shared, None);
        l.view.tab = u8::from(sub.is_some());
        l.view.sub = sub.unwrap_or(1);
        act(&mut Page { l })
    })
}

fn knob(id: &str) -> Target {
    Target::Knob(id.into())
}

/// Pitch: the target with an amount for both its envelope and its LFO.
const PITCH: Option<u8> = Some(4);

/// Drags envelope point `i` and says whether setting `id` followed.
fn point(name: &str, i: u8, id: &'static str, by: At, expected: &str) -> Check {
    page(name, PITCH, expected, move |p| {
        p.l.edit("envpitch_on", 1.0);
        p.l.edit("envpitch_amt", 1.0);
        let from = p.at(&Target::EnvPoint(i))?;
        let before = p.norm(id);
        p.drag(from, by, PLAIN);
        Ok(same(p.norm(id) != before, true))
    })
}

/// "Set > 4 steps" on a time knob gives one beat at any tempo and turns Tempo on.
fn steps(name: &str, id: &'static str, tempo: &'static str) -> Check {
    page(&format!("steps-{name}"), PITCH, "Set > 4 steps makes it a beat long and turns Tempo on", move |p| {
        let menu = p.menu(Btn::Right, &knob(id))?;
        p.pick(&menu, "4 steps")?;
        Ok(same((knob_ticks((p.norm(id) * 65536.0).round() as i32, 96, 90.0, true), p.norm(tempo)), (96, 1.0)))
    })
}

fn has_act(name: &str, item: &'static str, act: Act, expected: &str) -> Check {
    page(name, None, expected, move |p| {
        let menu = MenuReq::Wave;
        Ok(same(p.pick(&menu, item)?.contains(&act), true))
    })
}

fn time(name: &str, item: &'static str, want: f64, expected: &str) -> Check {
    page(name, None, expected, move |p| {
        p.l.edit("ts_time", 0.3);
        let menu = p.menu(Btn::Right, &knob("ts_time"))?;
        p.pick(&menu, item)?;
        let got = time_steps(p.norm("ts_time"));
        Ok(Outcome { pass: (got - want).abs() < 0.03, measured: format!("{got:.3} steps") })
    })
}

pub fn checks() -> Vec<Check> {
    let mut v = vec![
        page("wheel-zoom", None, "the wheel over the waveform zooms in", |p| {
            let a = view::wave_area();
            p.paint()?;
            p.l.wheel(a.cx(), a.cy(), 3.0, PLAIN);
            Ok(same(p.l.view.wave_len < 0.9, true))
        }),
        page("scroll", None, "the strip under the zoomed waveform scrolls it", |p| {
            let a = view::wave_area();
            p.paint()?;
            p.l.wheel(a.x + 2.0, a.cy(), 8.0, PLAIN);
            let before = p.l.view.wave_start;
            let r = view::overview_track();
            p.drag((r.x + 4.0, r.cy()), (60.0, 0.0), PLAIN);
            Ok(same(p.l.view.wave_start > before, true))
        }),
        page("wave-menu", None, "a right click on the waveform opens its menu", |p| {
            p.paint()?;
            let a = view::wave_area();
            let acts = p.l.down(a.cx(), a.cy(), Btn::Right, PLAIN, false);
            Ok(same(acts.iter().any(|a| matches!(a, Act::Menu(MenuReq::Wave, ..))), true))
        }),
        has_act("reload", "Reload", Act::Reload, "Reload loads the file again"),
        has_act("save", "Save as...", Act::SaveAs, "Save as... saves the sample with its effects"),
        has_act("locate", "Locate file", Act::Locate, "Locate file shows it in the system's file browser"),
        page("copy-key", None, "Ctrl+C copies the audio", |p| {
            Ok(same(p.l.key(0x43, Mods { ctrl: true, ..PLAIN }), vec![Act::CopyAudio]))
        }),
        page("paste-key", None, "Ctrl+V pastes audio", |p| {
            Ok(same(p.l.key(0x56, Mods { ctrl: true, ..PLAIN }), vec![Act::PasteAudio]))
        }),
        page("spectrum", None, "Spectrum view turns the waveform into a spectrum", |p| {
            p.pick(&MenuReq::Wave, "Spectrum view")?;
            Ok(same(p.l.view.spectrum, true))
        }),
        page("multichannel", None, "Multichannel waveform view shows left and right", |p| {
            p.pick(&MenuReq::Wave, "Multichannel waveform view")?;
            Ok(same(p.l.view.multichannel, true))
        }),
        page("history", None, "a right click on the folder opens the samples loaded before", |p| {
            Ok(same(p.menu(Btn::Right, &Target::FileOpen)?, MenuReq::History))
        }),
        page("open", None, "a click on the folder opens a file window", |p| Ok(same(p.press(Btn::Left, &Target::FileOpen)?.contains(&Act::OpenDialog), true))),
        page("loop-both", None, "Shift moves the loop's start and end together", |p| {
            p.l.edit("loop_use", 1.0);
            p.l.edit("loop_start", 0.25);
            p.l.edit("loop_end", 0.5);
            let from = p.at(&Target::LoopHandle(0))?;
            p.drag(from, (30.0, 0.0), SHIFT);
            let (s, e) = (p.norm("loop_start"), p.norm("loop_end"));
            Ok(Outcome { pass: s > 0.26 && (e - s - 0.25).abs() < 1e-3, measured: format!("{s:.3} to {e:.3}") })
        }),
        time("time-none", "(none)", 0.0, "(none) turns stretching off"),
        time("time-bar", "1 bar", 16.0, "1 bar makes the sample a bar long"),
        time("time-project", "Project tempo", 16.0, "Project tempo keeps the sample's length at the current tempo"),
        page("time-project-odd", None, "Project tempo keeps the length at a tempo the sample does not fit", |p| {
            p.l.shared.set_tempo(100.0);
            let menu = p.menu(Btn::Right, &knob("ts_time"))?;
            p.pick(&menu, "Project tempo")?;
            let got = time_steps(p.norm("ts_time"));
            Ok(Outcome { pass: (got - 13.333).abs() < 0.03, measured: format!("{got:.3} steps") })
        }),
        point("point-attack", 1, "envpitch_att", (25.0, 0.0), "dragging the attack point changes the attack"),
        point("point-hold", 2, "envpitch_hold", (25.0, 0.0), "dragging the hold point changes the hold"),
        point("point-sustain", 3, "envpitch_sus", (0.0, 12.0), "dragging the sustain point changes the sustain"),
        point("point-decay", 3, "envpitch_dec", (25.0, 0.0), "dragging the decay point changes the decay"),
        point("point-release", 4, "envpitch_rel", (25.0, 0.0), "dragging the release point changes the release"),
        steps("delay", "envpitch_delay", "envpitch_tempo"),
        steps("attack", "envpitch_att", "envpitch_tempo"),
        steps("hold", "envpitch_hold", "envpitch_tempo"),
        steps("decay", "envpitch_dec", "envpitch_tempo"),
        steps("release", "envpitch_rel", "envpitch_tempo"),
        steps("lfo-delay", "envpitch_lfo_delay", "envpitch_lfo_tempo"),
        steps("lfo-attack", "envpitch_lfo_att", "envpitch_lfo_tempo"),
        steps("lfo-speed", "envpitch_lfo_speed", "envpitch_lfo_tempo"),
        page("no-steps", PITCH, "Amount and Sustain have no tempo lengths", |p| {
            let mut got = Vec::new();
            for id in ["envpitch_amt", "envpitch_sus", "envpitch_lfo_amt"] {
                let menu = p.menu(Btn::Right, &knob(id))?;
                got.push(p.pick(&menu, "4 steps").is_ok());
            }
            Ok(same(got, vec![false; 3]))
        }),
        page("pan-only-lfo", Some(0), "Panning has an LFO and no envelope", |p| {
            Ok(same((p.at(&knob("envpan_att")).is_ok(), p.at(&knob("envpan_lfo_amt")).is_ok()), (false, true)))
        }),
        page("amounts", PITCH, "the amounts start at the middle, which applies nothing", |p| {
            Ok(same((p.norm("envpitch_amt"), p.norm("envpitch_lfo_amt")), (0.5, 0.5)))
        }),
        page("presets", PITCH, "the Presets menu loads an envelope", |p| {
            let menu = p.menu(Btn::Left, &Target::EnvMenu)?;
            p.pick(&menu, "Pluck")?;
            Ok(same((p.norm("envpitch_on"), p.norm("envpitch_sus")), (1.0, 0.0)))
        }),
        page("preset-save", PITCH, "a saved envelope comes back from the menu, on another target too", |p| {
            p.l.edit("envpitch_dec", 0.625);
            let menu = p.menu(Btn::Left, &Target::EnvMenu)?;
            let ask = p.pick(&menu, "Save as...")?;
            let Some(Act::TypeIn(id, ..)) = ask.first() else { return Err("no name asked for".into()) };
            p.l.typed(id, "Parity check envelope");
            let saved = p.l.menu(&menu).cmds.into_iter().find_map(|c| if let Cmd::EnvFile(f) = c { f.ends_with("Parity check envelope.txt").then_some(f) } else { None });
            let file = saved.ok_or("not in the menu")?;
            p.l.view.sub = 1;
            p.pick(&menu, "Parity check envelope")?;
            std::fs::remove_file(file).map_err(|e| e.to_string())?;
            Ok(same(p.norm("envvol_dec"), 0.625))
        }),
    ];
    for (name, id, page_of) in [("filter", "f_type", PITCH), ("stretch", "ts_mode", None)] {
        v.push(page(&format!("{name}-list"), page_of, "a click opens the list", move |p| {
            Ok(same(p.menu(Btn::Left, &Target::List(id.into()))?, MenuReq::List(id.into())))
        }));
    }
    v
}
