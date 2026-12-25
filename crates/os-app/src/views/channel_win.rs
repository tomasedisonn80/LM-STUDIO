// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Channel plugin window, opened from a channel's name button.
// spec: ui/channel-rack.md §5 (name button). FL shows the generator plugin's own window here; until
// plugins have editors Lemon Studio shows a plain settings window for the channel (Lemon Studio layout).
// An automation clip's window adds its range and its LFO (audio/automation.md "Range", "The LFO"; no page measures
// FL's automation clip window, so the layout is Lemon Studio's own).

use os_model::ChannelKind;
use os_ui::{Font, Rect};

use super::{ball_knob, led, rack, FrameInfo};
use crate::knobs::{KnobId, LfoKnob};
use crate::app::{Action, State, Ui, Win};
use crate::icons::{self, Icon};

pub const SIZE: (f32, f32) = (430.0, 200.0);
/// An automation clip's window: room for the LFO's row.
pub const CLIP_SIZE: (f32, f32) = (430.0, 236.0);
/// The preview keyboard at the bottom of a layer's window: its ruler and its keys, C2 to B8.
const RULER_H: f32 = 12.0;
const KEYS_H: f32 = 46.0;
const LOW_KEY: i32 = 24;
const WHITE_KEYS: i32 = 49;

pub fn rect(s: &State) -> Rect {
    let mo = s.session.project.channels.get(s.plugin_channel).is_some_and(crate::lemon_midi_out::is_midi_out);
    let layer = s.session.project.channels.get(s.plugin_channel).is_some_and(|c| c.kind == ChannelKind::Layer);
    let (w, h) = if s.is_clip_row(s.plugin_channel) || mo || layer { CLIP_SIZE } else { SIZE };
    // An automation clip's window adds its Target links (spec: ui/automation-targets.md §3).
    let auto = s.session.project.channels.get(s.plugin_channel).is_some_and(|c| c.kind == ChannelKind::Automation);
    let h = if layer { h + RULER_H + KEYS_H + 8.0 } else { h };
    let h = if auto { h + crate::auto_targets::LINKS_H + crate::auto_editor::HEIGHT } else { h };
    Rect::new(s.plugin_pos.0, s.plugin_pos.1, w, h)
}

pub fn bounds(s: &State) -> Rect {
    rect(s).outset(1.0)
}

pub fn paint(ui: &mut Ui, s: &State, _f: &FrameInfo) {
    let t = ui.t;
    let win = rect(s);
    let Some(ch) = s.session.project.channels.get(s.plugin_channel) else { return };
    ui.c.fill_rect(win, t.window_border);
    ui.c.fill_rect(win.inset(1.0), t.window_body);
    ui.hit(win, Action::Swallow, "");
    ui.c.fill_rect(Rect::new(win.x + 1.0, win.y + 1.0, win.w - 2.0, 1.0), t.window_title_hi);
    let bar = Rect::span(win.x + 1.0, win.right() - 1.0, win.y + 1.0, win.y + 29.0);
    ui.hit(bar, Action::WinDrag(Win::Plugin), "Drag to move");
    let name = ch.name.clone().unwrap_or_else(|| os_lang::tr!("Channel {}", ch.index + 1));
    icons::draw(ui.c, Icon::Plug, Rect::new(win.x + 9.0, win.y + 7.0, 15.0, 15.0), t.glyph);
    ui.c.text_clip(Font::new(17), win.x + 30.0, win.y + 5.0, win.w - 60.0, t.text, &name);
    let close = Rect::new(win.right() - 22.0, win.y + 6.0, 16.0, 16.0);
    let hov = super::close_button(ui, close, close, Action::CloseWin(Win::Plugin), "Close");
    icons::draw(ui.c, Icon::Close, close.inset(1.5), if hov { ui.t.tx(0xffffff) } else { t.glyph });

    let body = Rect::span(win.x + 5.0, win.right() - 6.0, win.y + 30.0, win.bottom() - 6.0);
    ui.c.fill_rect(body.outset(1.0), t.rack_inset_border);
    ui.c.fill_rect(body, t.rack_inset);
    let kind = match ch.kind {
        ChannelKind::Sampler => os_lang::owned("Sampler"),
        ChannelKind::Plugin => crate::project_plugins::plugin_title(ch).unwrap_or_else(|| os_lang::owned("Plugin")),
        ChannelKind::Layer => os_lang::owned("Layer"),
        ChannelKind::AudioClip => os_lang::owned("Audio clip"),
        ChannelKind::Automation => os_lang::owned("Automation clip"),
        ChannelKind::Other(n) => os_lang::tr!("Unknown type {}", n),
    };
    let sample = match (&ch.sample_path, ch.kind) {
        (Some(p), _) => p.rsplit(['/', '\\']).next().unwrap_or(p).to_string(),
        (None, ChannelKind::Sampler) => os_lang::owned("(empty - plays the built-in pluck)"),
        (None, _) => "-".into(),
    };
    if ch.kind == ChannelKind::Layer {
        return paint_layer(ui, s, body, ch);
    }
    if ch.kind == ChannelKind::Automation {
        return paint_clip(ui, s, body, kind);
    }
    if crate::lemon_midi_out::is_midi_out(ch) {
        return paint_midi_out(ui, s, body);
    }
    let lines = [
        ("Generator", kind),
        ("Sample", sample),
        ("Mixer track", rack::insert_name(ch.mixer_track)),
        ("Volume", format!("{:.0}%", ch.volume * 100.0)),
        ("Panning", format!("{:+.0}", ch.pan * 100.0)),
        ("Pitch", os_lang::tr!("{} cents", format!("{:+}", ch.pitch_cents))),
    ];
    let f = Font::new(15);
    let vx = values_x(ui, f, lines.iter().map(|l| l.0));
    for (i, (k, v)) in lines.iter().enumerate() {
        let ly = body.y + 10.0 + 22.0 * i as f32;
        ui.c.text(f, body.x + 12.0, ly, t.text_dim, os_lang::t(k));
        ui.c.text_clip(f, body.x + vx, ly, body.w - vx - 80.0, t.text, v);
    }
    let (vol, pan) = (KnobId::ChanVol(s.plugin_channel), KnobId::ChanPan(s.plugin_channel));
    ui.hit(Rect::new(body.right() - 68.0, body.y + 20.0, 28.0, 28.0), Action::Knob(vol), s.knob_text(vol));
    ball_knob(ui, body.right() - 54.0, body.y + 34.0, 12.0, s.knob_at(vol, body.right() - 54.0, body.y + 34.0, 14.0));
    ui.hit(Rect::new(body.right() - 68.0, body.y + 70.0, 28.0, 28.0), Action::Knob(pan), s.knob_text(pan));
    ball_knob(ui, body.right() - 54.0, body.y + 84.0, 12.0, s.knob_at(pan, body.right() - 54.0, body.y + 84.0, 14.0));
    for (y, caption) in [(48.0, "VOL"), (98.0, "PAN")] {
        let (cf, caption) = super::fit_label(ui, Font::new(13), caption, 58.0);
        ui.c.text_center(cf, Rect::new(body.right() - 84.0, body.y + y, 60.0, 14.0), t.text_dim, caption);
    }
}

/// Where the values start: after the longest of the `names` in the interface's language (100 px in English).
fn values_x<'a>(ui: &mut Ui, f: Font, names: impl Iterator<Item = &'a str>) -> f32 {
    let w = names.map(|n| ui.c.text_width(f, os_lang::t(n))).fold(0.0, f32::max);
    (12.0 + w + 10.0).max(100.0).round()
}

/// A layer's children, play order and crossfade fit alongside its two channel level controls.
fn paint_layer(ui: &mut Ui, s: &State, body: Rect, ch: &os_model::Channel) {
    use crate::rack::LayerHit;
    use os_model::LayerSettings;
    use os_ui::kit;
    let row = s.plugin_channel;
    let t = ui.t;
    let font = Font::new(14);
    let count = ch.layer_children.len();
    ui.c.text(font, body.x + 12.0, body.y + 12.0, t.text, &os_lang::tr!("{} child channels", count));
    let mut button = |r: Rect, label: &str, hint, hit, on| {
        let hover = ui.hit(r, Action::Layer(row, hit), hint);
        kit::button(ui.c, t, r, kit::State::hover(hover).with_on(on));
        ui.c.text_center(font, r, t.text, label);
    };
    button(Rect::new(body.x + 12.0, body.y + 36.0, 96.0, 24.0), "Set children", "Use the selected instrument channels as children", LayerHit::SetChildren, false);
    button(Rect::new(body.x + 116.0, body.y + 36.0, 104.0, 24.0), "Show children", "Select this layer's children in the rack", LayerHit::ShowChildren, false);
    let modes = [(0, "All", "Play every child"), (LayerSettings::RANDOM, "Random", "Play one randomly selected child"),
        (LayerSettings::IN_TURN, "Sequential", "Play one child per note in rack order"), (LayerSettings::CROSSFADE, "Crossfade", "Blend adjacent children")];
    let flags = ch.misc.layer.flags & (LayerSettings::RANDOM | LayerSettings::IN_TURN | LayerSettings::CROSSFADE);
    for (i, (mode, label, hint)) in modes.into_iter().enumerate() {
        let r = Rect::new(body.x + 12.0 + i as f32 * 78.0, body.y + 77.0, 74.0, 24.0);
        button(r, label, hint, LayerHit::Mode(mode), flags == mode);
    }
    button(Rect::new(body.x + 12.0, body.y + 113.0, 96.0, 24.0), "Split children", "Assign each child a successive key from the split start", LayerHit::SplitChildren, false);
    button(Rect::new(body.x + 116.0, body.y + 113.0, 104.0, 24.0), "Reset children", "Give the children full key ranges and default roots", LayerHit::ResetChildren, false);
    button(Rect::new(body.x + 12.0, body.y + 149.0, 96.0, 24.0), "Group children", "Put the children in a filter group of their own", LayerHit::GroupChildren, false);
    button(Rect::new(body.x + 116.0, body.y + 149.0, 104.0, 24.0), "Delete children", "Take the selected channels out of the layer", LayerHit::DeleteChildren, false);
    let start = format!("Start {}", crate::rack::key_name(u16::from(ch.misc.root)));
    button(Rect::new(body.x + 228.0, body.y + 113.0, 96.0, 24.0), &start, "Enter the first MIDI key for Split children", LayerHit::SplitRoot, false);
    if flags & LayerSettings::CROSSFADE != 0 {
        let value = format!("Fade {:.1}%", ch.misc.layer.crossfade as f32 * 100.0 / 256.0);
        button(Rect::new(body.x + 332.0, body.y + 113.0, 80.0, 24.0), &value, "Enter the layer's crossfade position", LayerHit::Fade, false);
    }
    knob(ui, s, KnobId::ChanVol(row), body.right() - 142.0, body.y + 32.0, "VOL");
    knob(ui, s, KnobId::ChanPan(row), body.right() - 90.0, body.y + 32.0, "PAN");
    knob(ui, s, KnobId::ChanPitch(row), body.right() - 38.0, body.y + 32.0, "PITCH");
    layer_keyboard(ui, s, row, ch);
}

/// The preview keyboard's keys in the layer's window.
fn layer_keys(s: &State) -> Rect {
    let win = rect(s);
    Rect::new(win.x + 18.0, win.bottom() - 12.0 - KEYS_H, win.w - 37.0, KEYS_H)
}

fn is_black(key: i32) -> bool {
    matches!(key.rem_euclid(12), 1 | 3 | 6 | 8 | 10)
}

/// Where `key` lies on `keys`: a black key between its neighbours.
fn layer_key_rect(keys: Rect, key: i32) -> Rect {
    let w = keys.w / WHITE_KEYS as f32;
    let whites = (LOW_KEY..key).filter(|&k| !is_black(k)).count() as f32;
    if is_black(key) {
        Rect::new(keys.x + whites * w - w * 0.3, keys.y, w * 0.6, keys.h * 0.6)
    } else {
        Rect::new(keys.x + whites * w, keys.y, w, keys.h)
    }
}

/// The key and velocity at window point (`x`, `y`) of the layer's preview keyboard; lower on a key is louder.
pub fn layer_key(s: &State, x: f32, y: f32) -> (i32, u8) {
    let keys = layer_keys(s);
    let (x, y) = (x.clamp(keys.x, keys.right() - 0.5), y.clamp(keys.y, keys.bottom() - 0.5));
    let mut all: Vec<i32> = (LOW_KEY..LOW_KEY + WHITE_KEYS / 7 * 12).collect();
    all.sort_by_key(|&k| !is_black(k));
    let key = all.into_iter().find(|&k| layer_key_rect(keys, k).contains(x, y)).unwrap_or(LOW_KEY);
    let r = layer_key_rect(keys, key);
    (key, (1.0 + 126.0 * ((y - r.y) / r.h).clamp(0.0, 1.0)).round() as u8)
}

/// The key at `x` on the key range's ruler.
pub fn layer_key_at(s: &State, x: f32) -> i32 {
    layer_key(s, x, layer_keys(s).y).0
}

fn layer_keyboard(ui: &mut Ui, s: &State, row: usize, ch: &os_model::Channel) {
    let t = ui.t;
    let keys = layer_keys(s);
    let ruler = Rect::new(keys.x, keys.y - RULER_H, keys.w, RULER_H);
    ui.hit(ruler, Action::LayerZone(row), "Key range: drag to set the keys the layer answers, right-click for all");
    ui.hit(keys, Action::LayerKeys(row), "Click to play the layer, right-click to set its root key");
    let last = LOW_KEY + WHITE_KEYS / 7 * 12 - 1;
    let [lo, hi] = ch.misc.key_range;
    ui.c.fill_rect(ruler, t.window_body);
    if lo <= last && hi >= LOW_KEY {
        let (a, b) = (layer_key_rect(keys, lo.max(LOW_KEY)), layer_key_rect(keys, hi.min(last)));
        ui.c.fill_rect(Rect::span(a.x, b.right(), ruler.y + 3.0, ruler.bottom() - 2.0), t.key_lit);
    }
    ui.c.fill_rect(keys, t.key_white);
    let root = i32::from(ch.misc.root);
    for black in [false, true] {
        for key in (LOW_KEY..=last).filter(|&k| is_black(k) == black) {
            let r = layer_key_rect(keys, key);
            if s.piano.held == Some(key) {
                ui.c.fill_rect(r, t.key_lit);
            } else if black {
                ui.c.fill_rect(r, t.key_black);
            } else if key % 12 == 0 {
                ui.c.fill_rect(r, t.key_c);
            }
            if !black {
                ui.c.fill_rect(Rect::new(r.right() - 1.0, r.y, 1.0, r.h), t.key_white_left.shade(-0.12));
            }
            if key == root {
                ui.c.fill_rect(Rect::new(r.cx() - 1.5, r.bottom() - 7.0, 3.0, 5.0), t.key_label);
            }
        }
    }
}

/// A knob with its hit area, hint and caption below it.
fn knob(ui: &mut Ui, s: &State, id: KnobId, cx: f32, cy: f32, caption: &str) {
    let t = ui.t;
    ui.hit(Rect::new(cx - 14.0, cy - 14.0, 28.0, 28.0), Action::Knob(id), s.knob_text(id));
    ball_knob(ui, cx, cy, 12.0, s.knob_at(id, cx, cy, 14.0));
    let (cf, caption) = super::fit_label(ui, Font::new(13), caption, 58.0);
    ui.c.text_center(cf, Rect::new(cx - 30.0, cy + 14.0, 60.0, 14.0), t.text_dim, caption);
}

/// A switch drawn as an LED with its label; a click flips it (`Action::Knob` on a two-position LFO or MIDI Out control).
fn switch(ui: &mut Ui, s: &State, id: KnobId, x: f32, cy: f32, label: &str) {
    let t = ui.t;
    let label = os_lang::t(label);
    let w = 20.0 + ui.c.text_width(Font::new(13), label);
    ui.hit(Rect::new(x, cy - 9.0, w, 18.0), Action::Knob(id), s.knob_text(id));
    led(ui, x + 6.0, cy, s.knob(id) >= 0.5);
    ui.c.text(Font::new(13), x + 16.0, cy - 8.0, t.text, label);
}

/// Lemon MIDI Out's settings (spec: plugins/midi-out.md §6.3; Lemon Studio's layout): Channel, Port, Patch and the two
/// Bank boxes as value boxes a drag or the wheel changes, the two checks, and the channel's volume and pan, which its
/// reset messages send.
fn paint_midi_out(ui: &mut Ui, s: &State, body: Rect) {
    use crate::lemon_midi_out::{row_settings, MoKnob};
    let t = ui.t;
    let row = s.plugin_channel;
    if let Some((_, page)) = s.midi_controller_page.filter(|(owner, _)| {
        s.session.project.channels.get(row).is_some_and(|channel| channel.id.0 == *owner)
    }) {
        return paint_midi_controllers(ui, s, body, row, page);
    }
    let st = row_settings(&s.session.project, row).unwrap_or_default();
    let f = Font::new(15);
    let lines: [(&str, &[MoKnob]); 5] = [("Generator", &[]), ("Channel", &[MoKnob::Channel]), ("Port", &[MoKnob::Port]), ("Patch", &[MoKnob::Patch]), ("Bank", &[MoKnob::Bank, MoKnob::Bank2])];
    for (i, (k, knobs)) in lines.iter().enumerate() {
        let ly = body.y + 10.0 + 24.0 * i as f32;
        let (kf, k) = super::fit_label(ui, f, k, 84.0);
        ui.c.text(kf, body.x + 12.0, ly, t.text_dim, k);
        if knobs.is_empty() {
            ui.c.text(f, body.x + 100.0, ly, t.text, "Lemon MIDI Out");
            continue;
        }
        for (j, &m) in knobs.iter().enumerate() {
            let b = Rect::new(body.x + 100.0 + 56.0 * j as f32, ly - 2.0, 48.0, 20.0);
            let id = KnobId::MidiOut(row, m);
            ui.hit(b, Action::Knob(id), s.knob_text(id));
            let v = match m {
                MoKnob::Patch if st.patch == 0 => "---".to_string(),
                MoKnob::Patch => st.patch.to_string(),
                _ => m.value(&st),
            };
            super::settings::value_red(ui, b, &v);
        }
        if knobs[0] == MoKnob::Patch && st.patch > 0 {
            let name = crate::lemon_midi_out::GM_NAMES[usize::from(st.patch - 1)];
            ui.c.text_clip(Font::new(13), body.x + 156.0, ly + 1.0, body.w - 260.0, t.text, name);
        }
    }
    let ly = body.y + 10.0 + 24.0 * 5.0 + 8.0;
    switch(ui, s, KnobId::MidiOut(row, MoKnob::SendLevels), body.x + 12.0, ly + 8.0, MoKnob::SendLevels.caption());
    switch(ui, s, KnobId::MidiOut(row, MoKnob::MapColor), body.x + 12.0, ly + 32.0, MoKnob::MapColor.caption());
    let reset = Rect::new(body.right() - 118.0, ly + 20.0, 106.0, 24.0);
    let look = if reset.contains(ui.mouse.0, ui.mouse.1) { super::Look::Hover } else { super::Look::Off };
    super::button_face(ui, reset, look);
    ui.c.text_center(f, reset, t.text, os_lang::t("On reset"));
    ui.hit(reset, Action::MidiOutResetMenu(row), "Choose what MIDI Out sends on transport reset");
    midi_button(ui, Rect::new(reset.x, reset.y - 32.0, reset.w, reset.h), "Controllers", Action::MidiControllers(row),
        "Open the MIDI Out controller pages");
    knob(ui, s, KnobId::ChanVol(row), body.right() - 104.0, body.y + 34.0, "VOL");
    knob(ui, s, KnobId::ChanPan(row), body.right() - 44.0, body.y + 34.0, "PAN");
}

fn midi_button(ui: &mut Ui, r: Rect, label: &str, action: Action, hint: &str) {
    let look = if r.contains(ui.mouse.0, ui.mouse.1) { super::Look::Hover } else { super::Look::Off };
    super::button_face(ui, r, look);
    ui.c.push_clip(r.inset(4.0));
    let (f, label) = super::fit_label(ui, Font::new(13), label, r.w - 10.0);
    ui.c.text_center(f, r, ui.t.text, label);
    ui.c.pop_clip();
    ui.hit(r, action, hint.to_owned());
}

fn paint_midi_controllers(ui: &mut Ui, s: &State, body: Rect, row: usize, page: u8) {
    let Some(pages) = crate::lemon_midi_out::row_controller_pages(&s.session.project, row) else { return };
    let Some(label) = pages.page_names.get(usize::from(page)) else { return };
    let back = Rect::new(body.x + 12.0, body.y + 8.0, 72.0, 24.0);
    midi_button(ui, back, "MIDI Out", Action::MidiControllers(row), "Return to MIDI Out settings");
    let page_box = Rect::new(back.right() + 8.0, back.y, 180.0, back.h);
    let page_name = if label.is_empty() { format!("Page {}", page + 1) } else { label.clone() };
    midi_button(ui, page_box, &page_name, Action::MidiControllerPages(row), "Choose or rename a controller page");
    let first = crate::midi_controller_ui::first_slot(page);
    let cell = (body.w - 24.0) / 3.0;
    for offset in 0..9 {
        let slot = first + offset;
        let cx = body.x + 12.0 + (f32::from(offset % 3) + 0.5) * cell;
        let cy = body.y + 56.0 + f32::from(offset / 3) * 50.0;
        let button = Rect::new(cx - 46.0, cy + 14.0, 92.0, 18.0);
        let action = Action::MidiControllerOptions(row, slot);
        if let Some(control) = pages.knobs.get(&slot) {
            knob(ui, s, KnobId::MidiController(row, slot), cx, cy, "");
            let name = if control.label.is_empty() { format!("Controller {}", slot + 1) } else { control.label.clone() };
            let hint = if control.name.is_empty() { "Configure this controller" } else { &control.name };
            midi_button(ui, button, &name, action, hint);
            led(ui, button.x + 4.0, button.cy(), control.enabled);
        } else {
            midi_button(ui, button, "Assign…", action, "Assign a MIDI controller to this slot");
        }
    }
}

/// An automation clip's settings: its curve, its range (the channel's pan knob is the minimum, its volume knob the
/// maximum) and its LFO.
fn paint_clip(ui: &mut Ui, s: &State, body: Rect, kind: String) {
    let t = ui.t;
    let row = s.plugin_channel;
    let Some(ch) = s.session.project.channels.get(row) else { return };
    let (points, targets) = s.session.project.automation(ch.index).map_or((0, 0), |a| (a.points.len(), a.targets.len()));
    let (min, max) = (s.knob(KnobId::ChanPan(row)), s.knob(KnobId::ChanVol(row)));
    let range = os_lang::tr!("{}% to {}%", format!("{:.0}", min * 100.0), format!("{:.0}", max * 100.0));
    let lines = [("Generator", kind), ("Points", points.to_string()), ("Range", range)];
    let f = Font::new(15);
    let vx = values_x(ui, f, lines.iter().map(|l| l.0));
    for (i, (k, v)) in lines.iter().enumerate() {
        let ly = body.y + 10.0 + 22.0 * i as f32;
        ui.c.text(f, body.x + 12.0, ly, t.text_dim, os_lang::t(k));
        ui.c.text_clip(f, body.x + vx, ly, body.w - vx - 100.0, t.text, v);
    }
    knob(ui, s, KnobId::ChanPan(row), body.right() - 104.0, body.y + 34.0, "MIN");
    knob(ui, s, KnobId::ChanVol(row), body.right() - 44.0, body.y + 34.0, "MAX");
    let button = Rect::new(body.x + 11.0, body.y + 71.0, 110.0, 20.0);
    let look = if button.contains(ui.mouse.0, ui.mouse.1) { super::Look::Hover } else { super::Look::Off };
    super::button_face(ui, button, look);
    ui.c.text_center(f, button, t.text, &os_lang::tr!("Targets ({})", targets));
    ui.hit(button, Action::AutomationTargets(ch.index), "Manage automation targets");

    let options = Rect::new(button.right() + 8.0, button.y, 88.0, button.h);
    let look = if options.contains(ui.mouse.0, ui.mouse.1) { super::Look::Hover } else { super::Look::Off };
    super::button_face(ui, options, look);
    ui.c.text_center(f, options, t.text, os_lang::t("Options"));
    ui.hit(options, Action::AutomationClipOptions(ch.index), "Copy or paste the automation curve and LFO");

    // The LFO's row.
    let ly = body.y + 96.0;
    ui.c.fill_rect(Rect::new(body.x + 8.0, ly, body.w - 16.0, 1.0), t.rack_inset_border);
    ui.c.text(Font::new(15), body.x + 12.0, ly + 10.0, t.text_dim, os_lang::t("LFO"));
    switch(ui, s, KnobId::AutoLfo(row, LfoKnob::On), body.x + 12.0, ly + 50.0, "On");
    switch(ui, s, KnobId::AutoLfo(row, LfoKnob::Mode), body.x + 12.0, ly + 74.0, "Add");
    let knobs = [(LfoKnob::Amount, "AMOUNT"), (LfoKnob::Speed, "SPEED"), (LfoKnob::Tension, "TENSION"), (LfoKnob::Skew, "SKEW"), (LfoKnob::Pulse, "PULSE")];
    for (i, (k, caption)) in knobs.into_iter().enumerate() {
        knob(ui, s, KnobId::AutoLfo(row, k), body.x + 110.0 + 60.0 * i as f32, ly + 50.0, caption);
    }
    let links = Rect::new(body.x + 8.0, body.bottom() - crate::auto_targets::LINKS_H, body.w - 16.0, crate::auto_targets::LINKS_H - 4.0);
    crate::auto_editor::paint(ui, s, ch.index);
    crate::auto_targets::paint_links(ui, s, ch.index, links);
}
