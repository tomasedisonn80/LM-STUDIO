// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The preset map's window (`crate::preset_map`): the filters and "Proximal to" at the left, the map with the search
//! over it, the overview at its top right, the latches and the volume at the lower left.

use os_ui::{kit, Color, Font, Rect};

use super::plugin_palette::{close_x, field, frame};
use crate::app::{Action, State, Ui, Win};
use crate::icons::{self, Icon};
use crate::preset_map::{self as pm, Dot, GENRES, MapAct, dots};

const W: f32 = 900.0;
const H: f32 = 680.0;
const TITLE_H: f32 = 32.0;
const SIDE_W: f32 = 190.0;
const PAD: f32 = 10.0;
const ROW_H: f32 = 20.0;
/// A dot's radius, and how near the mouse picks one.
const DOT: f32 = 4.0;
const REACH: f32 = 9.0;
/// The magnifier's radius and how much it enlarges.
const LENS: f32 = 90.0;
const LENS_ZOOM: f32 = 2.5;
const OVERVIEW: f32 = 110.0;

pub fn size(s: &State) -> (f32, f32) {
    let work = s.work_rect();
    (W.min(work.w - 16.0), H.min(work.h - 16.0))
}

pub fn rect(s: &State) -> Rect {
    let (w, h) = size(s);
    Rect::new(s.preset_map.pos.0, s.preset_map.pos.1, w, h)
}

pub fn bounds(s: &State) -> Rect {
    rect(s).outset(1.0)
}

fn area(s: &State) -> Rect {
    let r = rect(s);
    Rect::new(r.x + SIDE_W, r.y + TITLE_H, r.w - SIDE_W - PAD, r.h - TITLE_H - PAD)
}

/// The square the whole map lies in at zoom 1.
pub fn map_rect(s: &State) -> Rect {
    area(s).inset(1.0)
}

pub fn overview(s: &State) -> Rect {
    let a = area(s);
    Rect::new(a.right() - OVERVIEW - 8.0, a.y + 8.0, OVERVIEW, OVERVIEW * a.h / a.w)
}

/// The overview shows once part of the map is out of view: before that it would only cover dots.
fn zoomed(s: &State) -> bool {
    s.preset_map.zoom > 1.0
}

pub fn volume(s: &State) -> Rect {
    let r = rect(s);
    Rect::new(r.x + PAD + 4.0, r.bottom() - 62.0, SIDE_W - 2.0 * PAD - 8.0, 14.0)
}

/// Where a place of the map is on screen, the magnifier aside.
fn plain(s: &State, at: (f32, f32)) -> (f32, f32) {
    let (r, m) = (map_rect(s).inset(12.0), &s.preset_map);
    (r.cx() + (at.0 - m.centre.0) * r.w * m.zoom, r.cy() + (at.1 - m.centre.1) * r.h * m.zoom)
}

fn lens(s: &State, x: f32, y: f32) -> bool {
    (s.preset_map.alt || s.preset_map.alt_held) && map_rect(s).contains(x, y)
}

/// Where a dot is drawn with the mouse at `mouse`, and whether the magnifier shows it.
fn shown_at(s: &State, d: &Dot, mouse: (f32, f32)) -> ((f32, f32), bool) {
    let p = plain(s, d.at);
    if !lens(s, mouse.0, mouse.1) {
        return (p, false);
    }
    let (dx, dy) = ((p.0 - mouse.0) * LENS_ZOOM, (p.1 - mouse.1) * LENS_ZOOM);
    if dx.hypot(dy) < LENS { ((mouse.0 + dx, mouse.1 + dy), true) } else { (p, false) }
}

/// The preset whose dot is under a point of the map.
pub fn dot_at(s: &State, x: f32, y: f32) -> Option<usize> {
    if !map_rect(s).contains(x, y) || (zoomed(s) && overview(s).contains(x, y)) {
        return None;
    }
    let magnified = lens(s, x, y);
    dots()
        .iter()
        .enumerate()
        .filter(|(_, d)| s.preset_map.shows(d))
        .filter_map(|(i, d)| {
            let (p, lensed) = shown_at(s, d, (x, y));
            let far = (p.0 - x).hypot(p.1 - y);
            (far <= REACH && (lensed || !magnified)).then_some((far, i))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|v| v.1)
}

/// The place on the screen of a preset's dot, for the mouse.
pub fn place(s: &State, i: usize) -> Option<(f32, f32)> {
    dots().get(i).map(|d| plain(s, d.at))
}

fn colour(d: &Dot) -> Color {
    Color::rgb(GENRES[d.genre.0].1)
}

pub fn paint(ui: &mut Ui, s: &State) {
    let t = ui.t;
    let win = rect(s);
    let m = &s.preset_map;
    frame(ui, win, TITLE_H);
    ui.hit(Rect::new(win.x + 1.0, win.y + 1.0, win.w - 58.0, TITLE_H - 2.0), Action::WinDrag(Win::PresetMap), "Drag to move");
    super::strum::label(ui, Font::new(17), win.x + 12.0, win.y + TITLE_H / 2.0, -1, t.text, os_lang::t(pm::TITLE));
    close_x(ui, win, Win::PresetMap);
    let pin = Rect::new(win.right() - 82.0, win.y + 6.0, 48.0, 20.0);
    pill(ui, pin, "Pin", m.pin, MapAct::Pin, "Keep the map open after a preset is loaded");
    side(ui, s, win);
    map(ui, s);
}

fn pill(ui: &mut Ui, r: Rect, label: &str, on: bool, a: MapAct, hint: &'static str) {
    let hov = ui.hit(r, Action::PresetMap(a), hint);
    kit::pill(ui.c, ui.t, r, label, Font::new(13), kit::State::new(hov, false, on));
}

fn side(ui: &mut Ui, s: &State, win: Rect) {
    let t = ui.t;
    let m = &s.preset_map;
    let f = Font::new(13);
    let lh = ui.c.line_height(f);
    let (x, w) = (win.x + PAD, SIDE_W - 2.0 * PAD);
    let mut y = win.y + TITLE_H + 2.0;
    pill(ui, Rect::new(x, y, w, 22.0), m.plugin.unwrap_or("All plugins"), m.plugin.is_some(), MapAct::Plugins, "Show the presets of one plugin");
    y += 26.0;
    pill(ui, Rect::new(x, y, w, 22.0), m.genre.map_or("All genres", |g| os_lang::t_in("genre", GENRES[g].0)), m.genre.is_some(), MapAct::Genres, "Show the presets of one genre");
    y += 34.0;
    if let Some(d) = m.anchor.and_then(|a| dots().get(a)) {
        ui.c.text_clip(f, x, y, w, t.text_dim, &os_lang::tr!("Proximal to {}", d.name));
        y += ROW_H;
        for (k, i) in m.near().into_iter().enumerate() {
            let d = &dots()[i];
            let r = Rect::new(x, y, w, ROW_H);
            let hov = ui.hit(r, Action::PresetMap(MapAct::Near(k)), "Click to hear it, drag it into the project, right click for its menu");
            if hov || m.row == Some(k) {
                ui.c.fill_rect(r, t.accent.with_alpha(if m.row == Some(k) { 90 } else { 40 }));
            }
            ui.c.fill_circle(x + 7.0, r.cy(), DOT, colour(d));
            ui.c.text_clip(f, x + 17.0, (r.cy() - lh / 2.0).round(), w - 18.0, t.text, &d.name);
            y += ROW_H;
        }
    } else {
        for line in ["Click a dot to hear a preset.", "Drag it into the project,", "or right click to load it."] {
            ui.c.text_clip(f, x, y, w, t.text_dim, os_lang::t(line));
            y += ROW_H - 2.0;
        }
    }
    // The genres' colours, while there is room.
    y += 10.0;
    for (name, c) in GENRES {
        if y + 16.0 > win.bottom() - 90.0 {
            break;
        }
        ui.c.fill_circle(x + 7.0, y + 8.0, DOT, Color::rgb(c));
        ui.c.text_clip(Font::new(12), x + 17.0, y, w - 18.0, t.text_dim, os_lang::t_in("genre", name));
        y += 16.0;
    }
    let v = volume(s);
    ui.c.text_clip(Font::new(12), v.x, v.y - 17.0, v.w, t.text_dim, &os_lang::tr!("Volume: {}%", (m.volume * 100.0).round()));
    ui.hit(v.outset(3.0), Action::PresetMap(MapAct::Volume), "How loud the presets are heard here");
    ui.c.fill_rrect(Rect::new(v.x, v.cy() - 2.0, v.w, 4.0), 2.0, t.sunken);
    ui.c.fill_rrect(Rect::new(v.x, v.cy() - 2.0, v.w * m.volume, 4.0), 2.0, t.accent);
    ui.c.fill_circle(v.x + v.w * m.volume, v.cy(), 6.0, t.text);
    let bw = (w - 8.0) / 3.0;
    let latches = [
        (os_lang::t_in("key", "Shift"), m.shift, MapAct::Shift, "Hear the presets by moving over them (as holding Shift)"),
        ("Ctrl", m.ctrl, MapAct::Ctrl, "Add the presets clicked to the selection (as holding Ctrl)"),
        ("Alt", m.alt, MapAct::Alt, "Magnify the map around the mouse (as holding Alt)"),
    ];
    for (k, (label, on, a, hint)) in latches.into_iter().enumerate() {
        pill(ui, Rect::new(x + k as f32 * (bw + 4.0), win.bottom() - 34.0, bw, 22.0), label, on, a, hint);
    }
}

fn map(ui: &mut Ui, s: &State) {
    let t = ui.t;
    let m = &s.preset_map;
    let a = area(s);
    let back = t.window_body.shade(-0.45);
    ui.c.fill_rrect(a, 4.0, back);
    ui.hit(a, Action::PresetMap(MapAct::Map), "Click a dot to hear its preset, drag it into the project, right click to load it; the wheel zooms");
    let mouse = ui.mouse;
    let over = dot_at(s, mouse.0, mouse.1);
    ui.c.push_clip(map_rect(s));
    for lensed in [false, true] {
        if lensed && lens(s, mouse.0, mouse.1) {
            ui.c.fill_circle(mouse.0, mouse.1, LENS, back.shade(0.06));
            ui.c.stroke_circle(mouse.0, mouse.1, LENS, 1.0, t.text_faint);
        }
        for (i, d) in dots().iter().enumerate().filter(|(_, d)| m.shows(d)) {
            let ((x, y), in_lens) = shown_at(s, d, mouse);
            if in_lens != lensed {
                continue;
            }
            let k = if lensed { 1.6 } else { 1.0 + (m.zoom.ln() * 0.25) };
            ui.c.fill_circle(x, y, DOT * k, colour(d));
            if m.sel.contains(&i) {
                ui.c.stroke_circle(x, y, DOT * k + 3.0, 1.5, t.text);
            }
        }
    }
    let f = Font::new(13);
    let lh = ui.c.line_height(f);
    for i in m.sel.iter().copied().chain(over.filter(|o| !m.sel.contains(o))) {
        let Some(d) = dots().get(i).filter(|d| m.shows(d)) else { continue };
        let ((x, y), _) = shown_at(s, d, mouse);
        let w = ui.c.text_width(f, &d.name);
        let left = if x + 12.0 + w > a.right() - 4.0 { x - 14.0 - w } else { x + 12.0 };
        ui.c.fill_rrect(Rect::new(left - 4.0, y - lh / 2.0 - 1.0, w + 8.0, lh + 2.0), 3.0, back.with_alpha(215));
        ui.c.text(f, left, (y - lh / 2.0).round(), t.text, &d.name);
    }
    ui.c.pop_clip();
    if zoomed(s) {
        whole(ui, s, back);
    }
    // The search.
    let r = Rect::new(a.x + 8.0, a.y + 8.0, 250.0, 26.0);
    ui.hit(r, Action::PresetMap(MapAct::Search), "Search by preset, plugin or genre (Esc clears)");
    let keys = m.searching && pm::has_keys(s);
    field(ui, r, &m.query, "Search presets", keys, false);
    if !m.query.is_empty() {
        let x = Rect::new(r.right() - 22.0, r.cy() - 8.0, 16.0, 16.0);
        let hov = ui.hit(x, Action::PresetMap(MapAct::Clear), "Clear the search");
        icons::draw(ui.c, Icon::Close, x.inset(3.0), if hov { t.text } else { t.text_dim });
    }
}

/// The overview: every dot shown, and a frame round what is in view.
fn whole(ui: &mut Ui, s: &State, back: Color) {
    let m = &s.preset_map;
    let o = overview(s);
    ui.c.fill_rect(o, back.shade(0.08));
    ui.hit(o, Action::PresetMap(MapAct::Overview), "The whole map: click to go there");
    for d in dots().iter().filter(|d| m.shows(d)) {
        ui.c.fill_rect(Rect::new(o.x + 2.0 + d.at.0 * (o.w - 5.0), o.y + 2.0 + d.at.1 * (o.h - 5.0), 1.5, 1.5), colour(d));
    }
    let (vw, vh) = (o.w / m.zoom, o.h / m.zoom);
    ui.c.stroke_rrect(Rect::new(o.x + m.centre.0 * o.w - vw / 2.0, o.y + m.centre.1 * o.h - vh / 2.0, vw, vh), 0.0, 1.0, Color::rgb(0xffffff));
}
