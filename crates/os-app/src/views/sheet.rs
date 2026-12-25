// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Paints a tool's settings sheet (`crate::sheet`): its pages' tabs, the preview, the rows, Reset, Random and Accept.

use os_ui::kit;
use os_ui::{Color, Font, Rect};

use super::dialog::{button, field, frame, hit, panel, place, BTN_H, BTN_W};
use crate::app::{Action, State, Ui};
use crate::dialog::{DHit, Modal};
use crate::sheet::{Kind, Preview, SHit, Sheet};

const W: f32 = 520.0;
const LABEL_W: f32 = 150.0;
const VALUE_W: f32 = 82.0;
const TAB_H: f32 = 26.0;
const PREVIEW_H: f32 = 130.0;
const ITEM_H: f32 = 20.0;

pub fn paint(ui: &mut Ui, s: &State, m: &Modal, f: &Sheet) {
    let font = Font::new(13);
    let lh = ui.c.line_height(font);
    let tabs = f.pages.len() > 1;
    let tab_rows = if tabs { f.pages.len().div_ceil(4) } else { 0 };
    let head = tab_rows as f32 * TAB_H + if f.preview.is_some() { PREVIEW_H + 8.0 } else { 0.0 };
    let r = place(s, m, W, 28.0 + 8.0 + head + f.rows_h() + 14.0 + BTN_H + 14.0);
    frame(ui, r, f.title);
    let mut y = r.y + 32.0;
    if tabs {
        let w = (r.w - 16.0) / 4.0;
        for (i, p) in f.pages.iter().enumerate() {
            let b = Rect::new(r.x + 8.0 + (i % 4) as f32 * w, y + (i / 4) as f32 * TAB_H, w - 4.0, TAB_H - 4.0);
            let hov = hit(ui, b, DHit::Sheet(SHit::Page(i)), p.name);
            kit::flat_button(ui.c, ui.t, b, kit::State::new(hov, false, i == f.page));
            let mut x = b.x + 8.0;
            if let Some(on) = p.on {
                let led = Rect::new(b.x + 2.0, b.y, 18.0, b.h);
                let hov = hit(ui, led, DHit::Sheet(SHit::PageOn(i)), "Use this step");
                kit::led(ui.c, ui.t, led.cx(), led.cy(), 6.0, kit::State::new(hov, false, on));
                x += 14.0;
            }
            let col = if p.on == Some(false) { ui.t.text_faint } else { ui.t.text };
            ui.c.text_clip(font, x, (b.cy() - lh / 2.0).round(), b.right() - x - 2.0, col, p.name);
        }
        y += tab_rows as f32 * TAB_H;
    }
    if let Some(p) = &f.preview {
        curve(ui, Rect::new(r.x + 8.0, y, r.w - 16.0, PREVIEW_H), p);
        y += PREVIEW_H + 8.0;
    }
    panel(ui, Rect::new(r.x + 5.0, y, r.w - 10.0, f.rows_h() + 8.0));
    y += 4.0;
    let mut open = None;
    for (i, (row, top)) in f.rows().iter().zip(f.tops()).enumerate() {
        let t = ui.t;
        let at = y + top;
        let cy = at + 13.0;
        ui.c.text_clip(font, r.x + 14.0, (cy - lh / 2.0).round(), LABEL_W - 8.0, t.text, os_lang::t(row.label));
        let b = Rect::new(r.x + 14.0 + LABEL_W, at + 3.0, r.w - 28.0 - LABEL_W, 21.0);
        let h = DHit::Sheet(SHit::Row(i));
        match &row.kind {
            Kind::Slider { .. } => {
                let bar = Rect::new(b.x, b.y, b.w - VALUE_W, b.h);
                let hov = hit(ui, bar, h, row.hint);
                let track = Rect::new(bar.x, bar.cy() - 3.0, bar.w, 6.0);
                kit::sunken(ui.c, t, track, t.s(0x1a1d1e));
                let x = bar.x + bar.w * row.place();
                ui.c.fill_rrect(Rect::new(track.x + 1.0, track.y + 1.0, (x - track.x - 1.0).max(0.0), 4.0), 2.0, t.accent);
                ui.c.fill_circle(x.clamp(bar.x + 6.0, bar.right() - 6.0), bar.cy(), if hov { 7.0 } else { 6.0 }, t.glyph);
                ui.c.text_clip(font, bar.right() + 10.0, (cy - lh / 2.0).round(), VALUE_W - 10.0, t.text, &row.text_of());
            }
            Kind::Choice { .. } => {
                let hov = hit(ui, b, h, row.hint);
                kit::combo(ui.c, t, b, &row.text_of(), font, kit::State::new(hov, f.open == Some(i), false));
                if f.open == Some(i) {
                    open = Some((row, b));
                }
            }
            Kind::Check(on) => {
                let hov = hit(ui, b, h, row.hint);
                kit::led(ui.c, t, b.x + 9.0, b.cy(), 7.0, kit::State::new(hov, false, *on));
            }
            Kind::Text(text) => field(ui, b, text, f.focus == Some(i), h, row.hint),
            Kind::Bars(v) => {
                let b = Rect::new(b.x, b.y, b.w, 66.0);
                hit(ui, b, h, row.hint);
                kit::sunken(ui.c, t, b, t.s(0x1a1d1e));
                let w = b.w / v.len().max(1) as f32;
                for (k, level) in v.iter().enumerate() {
                    let bh = (b.h - 4.0) * level.clamp(0.0, 1.0);
                    ui.c.fill_rect(Rect::new(b.x + k as f32 * w + 2.0, b.bottom() - 2.0 - bh, (w - 3.0).max(1.0), bh.max(1.0)), t.accent);
                }
            }
            Kind::Note(lines) => {
                for (k, line) in lines.iter().enumerate() {
                    ui.c.text_clip(font, r.x + 14.0, at + 4.0 + k as f32 * crate::sheet::NOTE_H, r.w - 28.0, t.text, line);
                }
            }
            Kind::Cells { v, marks } => {
                let w = b.w / v.len().max(1) as f32;
                for (k, &state) in v.iter().enumerate() {
                    let c = Rect::new(b.x + k as f32 * w + 1.0, b.y, (w - 2.0).max(1.0), b.h);
                    let hov = hit(ui, c, DHit::Sheet(SHit::Cell(i, k)), row.hint);
                    kit::flat_button(ui.c, t, c, kit::State::new(hov, false, state > 0));
                    let mark = marks.get(usize::from(state)).copied().unwrap_or("");
                    let x = (c.cx() - ui.c.text_width(font, mark) / 2.0).round();
                    ui.c.text(font, x, (c.cy() - lh / 2.0).round(), t.text, mark);
                }
            }
        }
    }
    let by = r.bottom() - 8.0 - BTN_H;
    let mut x = r.x + 12.0;
    let mut foot = vec![("Reset", DHit::Sheet(SHit::Reset), false, "Put this page back as it opened")];
    if f.random {
        foot.push(("Random", DHit::Sheet(SHit::Random), false, "Draw every value of this page anew"));
    }
    foot.extend(f.extras.iter().enumerate().map(|(i, &(label, hint))| (label, DHit::Sheet(SHit::Extra(i)), false, hint)));
    foot.push((f.accept, DHit::Accept, true, "Enter"));
    for (label, h, main, hint) in foot {
        let bw = (ui.c.text_width(font, label) + 28.0).max(BTN_W).round();
        let b = Rect::new(if main { r.right() - 12.0 - bw } else { x }, by, bw, BTN_H);
        x += bw + 8.0;
        let act = Action::Dlg(h);
        let down = ui.down(b, &act);
        let hov = ui.hit(b, act, hint);
        button(ui, b, label, main, hov, down, false);
    }
    if let Some((row, b)) = open {
        list(ui, row, b, s.screen.1);
    }
}

/// The open list of a choice, in columns when it is longer than the window.
fn list(ui: &mut Ui, row: &crate::sheet::Row, b: Rect, screen: f32) {
    let Kind::Choice { v, items } = &row.kind else { return };
    let t = ui.t;
    let font = Font::new(13);
    let lh = ui.c.line_height(font);
    let per = (((screen - 40.0) / ITEM_H) as usize).clamp(1, items.len().max(1));
    let cols = items.len().div_ceil(per).max(1);
    let h = per as f32 * ITEM_H + 6.0;
    let below = b.bottom() + 2.0;
    let y = if below + h > screen { (screen - h - 4.0).max(0.0) } else { below };
    let w = if cols > 1 { 150.0 } else { b.w };
    let p = Rect::new((b.right() - w * cols as f32).max(0.0), y, w * cols as f32, h);
    kit::popup(ui.c, t, p);
    hit(ui, p, DHit::Body, "");
    for (i, item) in items.iter().enumerate() {
        let c = Rect::new(p.x + (i / per) as f32 * w + 1.0, p.y + 3.0 + (i % per) as f32 * ITEM_H, w - 2.0, ITEM_H);
        if hit(ui, c, DHit::Sheet(SHit::Item(i)), "") {
            kit::row_highlight(ui.c, t, c);
        }
        ui.c.text_clip(font, c.x + 10.0, (c.cy() - lh / 2.0).round(), c.w - 14.0, if i == *v { t.accent } else { t.text }, item);
    }
}

fn curve(ui: &mut Ui, r: Rect, p: &Preview) {
    let t = ui.t;
    kit::sunken(ui.c, t, r, t.s(0x1a1d1e));
    let b = r.inset(4.0);
    ui.c.push_clip(r);
    let mut line = |v: &[(f32, f32)], w: f32, col: Color| {
        for q in v.windows(2) {
            let at = |(x, y): (f32, f32)| (b.x + b.w * x, b.bottom() - b.h * y);
            let ((x0, y0), (x1, y1)) = (at(q[0]), at(q[1]));
            ui.c.line(x0, y0, x1, y1, w, col);
        }
    };
    line(&p.before, 1.0, t.text_faint);
    line(&p.after, 1.8, t.accent);
    ui.c.pop_clip();
}
