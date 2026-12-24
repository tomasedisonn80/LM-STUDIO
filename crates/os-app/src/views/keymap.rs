// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Paints the shortcut editor (`crate::keymap_ui`): the categories, the search, the actions, the preset and its menus.

use os_ui::kit;
use os_ui::{Font, Rect};

use super::dialog::{button, field, frame, hit, panel, place, BTN_H, BTN_W};
use crate::app::{Action, State, Ui};
use crate::dialog::{DHit, Modal};
use crate::keymap::{Cat, ACTIONS};
use crate::keymap_ui::{layout, Editor, Focus, KHit, ROW_H, TITLE};

const W: f32 = 780.0;
const H: f32 = 540.0;
/// The shortcut column.
const KEY_W: f32 = 170.0;
const ITEM_H: f32 = 22.0;

fn k(h: KHit) -> DHit {
    DHit::Keys(h)
}

pub fn paint(ui: &mut Ui, s: &State, m: &Modal, e: &Editor) {
    let t = ui.t;
    let r = place(s, m, W.min(s.screen.0), H.min(s.screen.1));
    frame(ui, r, TITLE);
    let l = layout(r);
    let font = Font::new(13);
    let lh = ui.c.line_height(font);
    let warn = t.h(0xff9e00);
    let conflicts = e.map.in_conflict();
    // The categories.
    panel(ui, l.cats);
    for i in 0..=Cat::ALL.len() {
        let row = Rect::new(l.cats.x + 1.0, l.cats.y + 4.0 + i as f32 * ROW_H, l.cats.w - 2.0, ROW_H);
        let on = e.cat == i.checked_sub(1);
        let hov = hit(ui, row, k(KHit::Cat(i)), "");
        if on || hov {
            ui.c.fill_rect(row, if on { t.menu_pop_hi } else { t.menu_pop_hi.with_alpha(70) });
        }
        let name = i.checked_sub(1).map_or("<All>", |c| Cat::ALL[c].name());
        ui.c.text_clip(font, row.x + 10.0, (row.cy() - lh / 2.0).round(), row.w - 14.0, if on { t.glyph } else { t.text }, os_lang::t(name));
    }
    // The search and its switches.
    field(ui, l.search, &e.search, e.focus == Focus::Search, k(KHit::Search), "Search for shortcuts: an action's name or a key");
    if e.search.text.is_empty() && e.focus != Focus::Search {
        ui.c.text(font, l.search.x + 7.0, (l.search.cy() - lh / 2.0).round(), t.text_dim, os_lang::t("Search for shortcuts"));
    }
    let hov = hit(ui, l.only, k(KHit::OnlyConflicts), "List only the actions with conflicting shortcuts");
    kit::led(ui.c, t, l.only.x + 9.0, l.only.cy(), 7.0, kit::State::new(hov, false, e.only_conflicts));
    ui.c.text_clip(font, l.only.x + 22.0, (l.only.cy() - lh / 2.0).round(), l.only.w - 24.0, t.text, os_lang::t("Show only conflicts"));
    let hov = hit(ui, l.options, k(KHit::Options), "Shift key options");
    kit::combo(ui.c, t, l.options, os_lang::t("Options"), font, kit::State::new(hov, false, false));
    // The actions.
    let rows = e.rows();
    let list = l.list;
    e.list_h.set(list.h - 2.0);
    panel(ui, list);
    hit(ui, list, k(KHit::List), "");
    let total = rows.len() as f32 * ROW_H;
    let bar = if total > list.h - 2.0 { 11.0 } else { 0.0 };
    let body = Rect::new(list.x + 1.0, list.y + 1.0, list.w - 2.0 - bar, list.h - 2.0);
    let scroll = e.scroll.clamp(0.0, (total - body.h).max(0.0));
    ui.c.push_clip(body);
    for (n, &i) in rows.iter().enumerate().skip((scroll / ROW_H) as usize) {
        let row = Rect::new(body.x, body.y + n as f32 * ROW_H - scroll, body.w, ROW_H);
        if row.y >= body.bottom() {
            break;
        }
        let seen = row.intersect(&body);
        let sel = e.sel == Some(i);
        let mut hov = hit(ui, seen, k(KHit::Row(i)), "Right-click for more");
        let key = Rect::new(row.x + 4.0, row.y + 1.0, KEY_W - 8.0, ROW_H - 2.0);
        hov |= hit(ui, key.intersect(&body), k(KHit::Shortcut(i)), "Click the selected action's shortcut, then press the new keys. Backspace clears it");
        if sel || hov {
            ui.c.fill_rect(row, if sel { t.menu_pop_hi } else { t.menu_pop_hi.with_alpha(70) });
        }
        let ty = (row.cy() - lh / 2.0).round();
        let combo = e.map.get(i);
        let taking = sel && e.focus == Focus::Capture;
        if taking {
            kit::sunken(ui.c, t, key, t.s(0x1a1d1e));
        }
        let text = match &combo {
            Some(c) => c.to_string(),
            None if taking => os_lang::owned("Press the new keys"),
            None => String::new(),
        };
        let ink = if conflicts.contains(&i) {
            warn
        } else if taking {
            t.accent
        } else {
            t.text
        };
        let f = if e.edited(i) { font.bold() } else { font };
        ui.c.text_clip(f, key.x + 6.0, ty, key.w - 10.0, ink, &text);
        let ink = if combo.is_none() { t.text_dim } else if sel { t.glyph } else { t.text };
        let name = format!("{} > {}", os_lang::t(ACTIONS[i].cat.name()), os_lang::t(ACTIONS[i].name));
        ui.c.text_clip(font, row.x + KEY_W + 6.0, ty, row.w - KEY_W - 12.0, ink, &name);
    }
    if rows.is_empty() {
        let none = if e.only_conflicts { "No conflicts" } else { "No action matches" };
        ui.c.text(font, body.x + 12.0, body.y + 10.0, t.text_dim, os_lang::t(none));
    }
    ui.c.pop_clip();
    if bar > 0.0 {
        let track = Rect::new(body.right() + 1.0, body.y + 1.0, 9.0, body.h - 2.0);
        kit::scrollbar(ui.c, t, track, true, scroll, body.h, total, kit::State::new(false, false, false));
    }
    // The message, or the name being typed.
    let my = (l.message.cy() - lh / 2.0).round();
    let mut x = l.message.x;
    if let Some((rename, name)) = &e.naming {
        let label = os_lang::t(if *rename { "Rename preset:" } else { "Save preset as:" });
        x += ui.c.text(font, x, my, t.text, label) + 8.0;
        let b = Rect::new(x, l.message.y, 220.0, 24.0);
        field(ui, b, name, true, k(KHit::Name), "");
        let ok = Rect::new(b.right() + 6.0, b.y - 1.0, 50.0, 26.0);
        let act = Action::Dlg(k(KHit::NameOk));
        let down = ui.down(ok, &act);
        let hov = ui.hit(ok, act, "Enter");
        button(ui, ok, "OK", true, hov, down, false);
        x = ok.right() + 10.0;
    }
    if let Some((text, bad)) = &e.message {
        ui.c.text_clip(font, x, my, l.message.right() - x, if *bad { warn } else { t.text }, text);
    }
    // The band: the preset, Reset all changes and Apply.
    let hov = hit(ui, l.preset, k(KHit::Preset), "Shortcut presets");
    kit::combo(ui.c, t, l.preset, &e.preset, font, kit::State::new(hov, false, false));
    let bw = |ui: &mut Ui, s: &str| (ui.c.text_width(font, os_lang::t(s)) + 28.0).max(BTN_W).round();
    let (aw, rw) = (bw(ui, "Apply"), bw(ui, "Reset all changes"));
    let apply = Rect::new(r.right() - 10.0 - aw, l.buttons_y, aw, BTN_H);
    let reset = Rect::new(apply.x - 6.0 - rw, l.buttons_y, rw, BTN_H);
    for (b, label, h, main, hint) in [
        (reset, "Reset all changes", KHit::Reset, false, "Discard the changes since the preset was loaded"),
        (apply, "Apply", KHit::Apply, true, "Use these shortcuts and close"),
    ] {
        let act = Action::Dlg(k(h));
        let down = ui.down(b, &act);
        let hov = ui.hit(b, act, hint);
        button(ui, b, label, main, hov, down, false);
    }
    if let Some((x, y, items)) = &e.menu {
        // A click anywhere else closes it.
        hit(ui, Rect::new(0.0, 0.0, s.screen.0, s.screen.1), k(KHit::List), "");
        let w = items.iter().fold(120.0f32, |w, it| w.max(ui.c.text_width(font, os_lang::t(&it.label)))) + 40.0;
        let h = items.len() as f32 * ITEM_H + 6.0;
        let p = Rect::new(x.min(s.screen.0 - w - 4.0).max(0.0), y.min(s.screen.1 - h - 4.0).max(0.0), w, h);
        ui.c.fill_rect(p, t.menu_pop_border);
        ui.c.fill_rect(p.inset(1.0), t.menu_pop);
        for (i, it) in items.iter().enumerate() {
            let row = Rect::new(p.x + 1.0, p.y + 3.0 + i as f32 * ITEM_H, p.w - 2.0, ITEM_H);
            let ty = (row.cy() - lh / 2.0).round();
            if it.act.is_none() {
                ui.c.text(font.bold(), row.x + 8.0, ty, t.menu_pop_dim, os_lang::t(&it.label));
                continue;
            }
            let hov = hit(ui, row, k(KHit::Item(i)), "") && it.on;
            if hov {
                ui.c.fill_rect(row, t.menu_pop_hi);
            }
            if it.ticked {
                ui.c.fill_circle(row.x + 12.0, row.cy(), 3.0, t.menu_pop_text);
            }
            ui.c.text(font, row.x + 22.0, ty, if it.on { t.menu_pop_text } else { t.menu_pop_dim }, os_lang::t(&it.label));
        }
    }
}
