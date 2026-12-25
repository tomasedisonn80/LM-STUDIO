// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Views of the main window, laid out from the measured default layout.
// spec: ui/main-window.md

pub mod browser;
pub mod cabledebug;
pub mod channel_win;
pub mod container;
pub mod control_surface;
pub mod data_folder;
pub mod factory_folder;
pub mod dialog;
pub mod menus;
pub mod midi_form;
pub mod midi_page;
pub mod mondebug;
pub mod settings;
pub mod keymap;
pub mod sheet;
pub mod mixer;
pub mod piano;
pub mod patterns;
pub mod perf;
pub mod plugin_palette;
pub mod preset_map;
pub mod playlist;
pub mod project_forms;
pub mod rack;
pub(crate) mod script_output;
pub(crate) mod suno_mcp;
pub mod remote_box;
pub mod export_form;
pub mod save_form;
pub mod arpeggiate;
pub mod strum;
pub mod note_props;
pub mod piano_dlg;
pub mod tapper;
pub mod touch;
pub mod events;
pub mod theme_preview;
pub mod toolbar;
pub mod typein;

use std::borrow::Cow;

use os_ui::{kit, Color, Rect};

use crate::app::{Action, Bar, Scroll, Seg, State, Ui, Win};
use crate::icons::{self, Icon};

/// `text`, written in English in the code, in the interface's language, and `font` condensed as far as it takes for
/// it to fit `room` px (`kit::fit_translated`; English as it is): a label in a window laid out for English, translated
/// before it is measured.
pub fn fit_label<'a>(ui: &mut Ui, font: os_ui::Font, text: &'a str, room: f32) -> (os_ui::Font, &'a str) {
    let text = os_lang::t(text);
    (kit::fit_translated(ui.c, font, text, room), text)
}

/// Template `template` (English, as written in the code, with one `{}`) in the interface's language, split where its
/// value goes: the text before it and after it, for a value drawn in a colour of its own where the language puts it.
pub fn template_parts(template: &str) -> (&str, &str) {
    let t = os_lang::t(template);
    t.split_once("{}").or_else(|| t.split_once("{0}")).unwrap_or((t, ""))
}

/// Per-frame values that don't live in `State`.
pub struct FrameInfo {
    pub title: String,
    pub hint: Cow<'static, str>,
    pub playing: bool,
    /// Playing but held by Play (pause).
    pub paused: bool,
    /// Playback position in ticks of the running mode (a pattern wraps at its end), and whether that mode is
    /// the playlist. Every playhead and the time display read these, never the UI's own tempo or mode.
    pub tick: f64,
    pub song: bool,
    /// The tempo the toolbar shows: the one playback plays at (tempo automation moves it), else the project's.
    pub tempo: f64,
    pub peaks: (f32, f32),
    /// Notes playing now, as (channel index, key).
    pub sounding: Vec<(u16, u16)>,
    /// The song position slider's handle is being dragged (it shows the dragged position, not the playhead).
    pub song_pos_drag: bool,
    /// What the toolbar editor's drag carries (spec: ui/toolbar-menu.md §8).
    pub bar_drag: Option<crate::toolbar::BarDrag>,
}

/// UI text at a nominal size (Cuprum; spec §10).
pub fn fnt(size: f32) -> os_ui::Font {
    os_ui::Font::new(size.round() as u16)
}

/// The light display face (song position).
pub fn light(size: f32) -> os_ui::Font {
    os_ui::Font::light(size.round() as u16, 0)
}

/// Display scale of popup menus and combo lists for a window at scale `main`: General ▸ Display ▸ Pop-ups scaling
/// (Main = `main`). Their row heights follow it (`os_ui::kit::menu::metrics`). Spec: ui/ui-scaling.md §1–2.
pub fn popup_scale(main: f32) -> f32 {
    let pct = crate::prefs::choice(&crate::prefs::POPUPS_SCALING).strip_suffix('%').and_then(|p| p.parse::<f32>().ok());
    pct.map_or(main, |p| p / 100.0)
}

/// Top of the workspace (§1) below the toolbar of two rows (the classic layout).
pub const WORK_Y: f32 = 83.0;

/// Top of the workspace and the browser now: the window's top while the toolbar is hidden (spec: ui/toolbar-menu.md
/// §5), else the top band's bottom (`band_h`).
pub fn work_y(s: &State) -> f32 {
    if s.toolbar.hidden { 0.0 } else { band_h(s) }
}

/// Display scale of the main window's top band (the toolbar rows, `WORK_Y` tall in its own px for two rows) for a
/// window at scale `main`: General ▸ Display ▸ Toolbars scaling (Main = `main`). Spec: ui/ui-scaling.md §1.
pub fn toolbar_scale(main: f32) -> f32 {
    let pct = crate::prefs::choice(&crate::prefs::TOOLBARS_SCALING).strip_suffix('%').and_then(|p| p.parse::<f32>().ok());
    pct.map_or(main, |p| p / 100.0)
}

/// The window's px per px of the top band at the last paint's scale: 1 at Toolbars scaling Main.
pub fn band_k(s: &State) -> f32 {
    let main = s.ui_scale.max(0.01);
    toolbar_scale(main) / main
}

/// Height of the top band in the window's px (shown or not): its rows' (`toolbar::Layout::band_h`, `WORK_Y` for two)
/// at its scale.
pub fn band_h(s: &State) -> f32 {
    s.bar.layout.band_h() * band_k(s)
}

/// `r` in px `k` times as big.
pub fn scale_rect(r: Rect, k: f32) -> Rect {
    Rect::new(r.x * k, r.y * k, r.w * k, r.h * k)
}

/// How far toolbar panel `p` is from its home (`toolbar::Panel::home`); `None` when it is not on the toolbar.
pub fn panel_at(s: &State, p: crate::toolbar::Panel) -> Option<crate::toolbar::At> {
    let mut found = None;
    crate::toolbar::place_with(&s.bar.layout, s.screen.0 / band_k(s), s.bar.editing, |q| {
        if found.is_none() && q.panel == p {
            found = Some(q.at());
        }
    });
    found
}

/// Rect `r` of the top band, given in the home px of the panel whose slot holds its top-left (`toolbar::Panel`,
/// `app::HINT_RECT`, `patterns::PLUS_BOX_AT`...), in the window's px where that panel is drawn now. A panel that is not
/// on the toolbar leaves `r` where it is (scaled).
pub fn band_rect(s: &State, r: Rect) -> Rect {
    let a = crate::toolbar::Panel::at_home(r.x, r.y).and_then(|p| panel_at(s, p)).unwrap_or_default();
    scale_rect(a.r(r), band_k(s))
}

/// The parts of rect `r` of the top band, given in its panels' home px (`band_rect`), in the window's px where each of
/// those panels is drawn now: to repaint them (`App::damage_band`). Panels that are not on the toolbar give none.
pub fn band_rects(s: &State, r: Rect) -> Vec<Rect> {
    let k = band_k(s);
    let mut out = Vec::new();
    crate::toolbar::place_with(&s.bar.layout, s.screen.0 / k, s.bar.editing, |p| {
        if p.panel.repeats() {
            return;
        }
        let (row, x0, x1) = p.panel.home();
        let slot = Rect::new(x0, crate::toolbar::ROW_H * row as f32, x1 - x0, crate::toolbar::ROW_H + 1.0);
        let part = slot.intersect(&r);
        if !part.is_empty() {
            out.push(scale_rect(p.at().r(part), k));
        }
    });
    out
}

/// The toolbar editor's palette in the window's px, while it is open (spec: ui/toolbar-menu.md §8).
pub fn palette_rect(s: &State) -> Option<Rect> {
    let k = band_k(s);
    (s.bar.editing && !s.toolbar.hidden).then(|| scale_rect(toolbar::palette(s, s.screen.0 / k).rect, k))
}
/// Width of the docked browser incl. the splitter (§4): the default, and the least its splitter drags it to.
pub const BROWSER_W: f32 = 209.0;

/// Width of the docked browser incl. the splitter, as dragged (`State::browser_w`), at most half the window (spec:
/// ui/browser.md §9).
pub fn browser_w(s: &State) -> f32 {
    s.browser_w.min(s.screen.0 / 2.0).max(BROWSER_W)
}

/// Returns `true` if any popup, menu, dialog, drag ghost, or debug overlay would paint in `paint_overlays`.
pub(crate) fn has_active_overlays(s: &State) -> bool {
    s.toolbar.hint_bar
        || (s.bar.editing && !s.toolbar.hidden)
        || s.menu_open.is_some()
        || s.playlist.popup.is_some()
        || s.playlist.edit.is_some()
        || s.rack.fill.is_some()
        || s.pat_ui.name_box.is_some()
        || s.pat_ui.confirm
        || s.settings.open
        || s.browser_drag.is_some()
        || s.drag_on.is_some()
        || s.monitor.debug
        || s.cables.borrow().debug
        || s.credits.song_box
        || s.link_box.is_some()
        || !s.dialogs.is_empty()
        || crate::timesig::form_open(s)
        || !s.motion.borrow().is_quiescent()
}

/// Returns `Some(split_y)` in device pixels when the base workspace (Browser + maximized Playlist + optional floating
/// Channel Rack + Toolbar) can safely be split horizontally across two cores via `Canvas::paint_two_bands`.
pub(crate) fn can_paint_two_bands(s: &State, pw: u32, ph: u32, scale: f32, bounds: Option<Rect>) -> Option<u32> {
    if !os_ui::has_multi_core() || ph < 256 {
        return None;
    }
    match bounds {
        None => {
            if u64::from(pw) * u64::from(ph) < 1024 * 1024
                && crate::playlist::clips(&s.session).len() < 8
                && s.session.project.channels.len() < 8
            {
                return None;
            }
        }
        Some(r) => {
            if f64::from(r.w) * f64::from(r.h) * f64::from(scale) * f64::from(scale) < 512.0 * 1024.0 {
                return None;
            }
        }
    }
    if s.toolbar.hidden
        || s.toolbar.hint_bar
        || s.bar.editing
        || !s.browser_shown()
        || s.browser_place != browser::Place::Left
        || (s.session.samples.wait && !crate::anim::instant())
    {
        return None;
    }
    if crate::prefs::index(&crate::prefs::TRANSPARENT_WINDOWS) == 1 {
        return None;
    }
    let docked_at = s.z.iter().rposition(|&w| s.is_max(w))?;
    if s.z[docked_at] != Win::Playlist || s.is_detached(Win::Playlist) {
        return None;
    }
    let mut has_rack = false;
    for &win in &s.z[docked_at..] {
        if s.is_detached(win) {
            continue;
        }
        match win {
            Win::Playlist => {}
            Win::ChannelRack => has_rack = true,
            _ => return None,
        }
    }
    // Keep the entire Toolbar strictly inside Band 1 so Band 2 only paints Browser, Playlist, and Channel Rack.
    let min_split = ((band_h(s) * scale).ceil() as u32 + 2) & !1;
    let (y_lo, y_hi) = match bounds {
        None => (0u32, ph),
        Some(r) => (
            (r.y * scale).floor().clamp(0.0, ph as f32) as u32,
            (r.bottom() * scale).ceil().clamp(0.0, ph as f32) as u32,
        ),
    };
    let lo_clamp = min_split.max(y_lo.saturating_add(32)) & !1;
    let hi_clamp = y_hi.saturating_sub(32) & !1;
    if lo_clamp >= hi_clamp {
        return None;
    }

    // 32-bucket vertical workload histogram (stack-only, zero heap allocations) to balance Band 1 vs Band 2.
    const N: usize = 32;
    let mut buckets = [0u32; N];
    let ph_f = ph as f32;
    let add_span = |buckets: &mut [u32; N], y0: f32, y1: f32, weight: u32| {
        let a = y0.max(y_lo as f32);
        let b = y1.min(y_hi as f32);
        if b <= a || weight == 0 {
            return;
        }
        let b0 = ((a / ph_f) * N as f32).floor().clamp(0.0, (N - 1) as f32) as usize;
        let b1 = (((b / ph_f) * N as f32).ceil() as usize).clamp(b0 + 1, N);
        let span = (b1 - b0) as u32;
        let per = (weight / span).max(1);
        for slot in &mut buckets[b0..b1] {
            *slot = slot.saturating_add(per);
        }
    };

    let top_px = work_y(s) * scale;
    let h_px = ph_f;
    // Weights calibrated to measured Wave M sub-widget paint times (us): Toolbar ~220, Browser top ~70 / bottom ~120,
    // Playlist chrome/ruler ~110 + picker items ~65 + grid/heads/margins ~795 + clips, Channel Rack ~290, Loading ~25.
    add_span(&mut buckets, 0.0, top_px, 220);
    add_span(&mut buckets, top_px, (top_px + 200.0 * scale).min(h_px), 70);
    add_span(&mut buckets, (top_px + 200.0 * scale).min(h_px), h_px, 120);
    // Playlist chrome, picker, grid, and visible clips
    if let Some(grid) = playlist::grid_of(s) {
        add_span(&mut buckets, top_px, grid.y * scale, 110);
        add_span(&mut buckets, grid.y * scale, (grid.y + 160.0).min(grid.bottom()) * scale, 65);
        add_span(&mut buckets, grid.y * scale, grid.bottom() * scale, 795);
        let row_h = s.playlist.row_h.clamp(crate::playlist::ROW_MIN, crate::playlist::ROW_MAX);
        let ppq = u32::from(s.session.project.ppq.max(4));
        let ppt = s.playlist_bar_w / (ppq * 4) as f32;
        let (sx, sy) = s.playlist_scroll;
        for c in crate::playlist::clips(&s.session) {
            let cy0 = grid.y - sy + f32::from(c.track) * row_h;
            let cy1 = cy0 + row_h;
            if cy1 <= grid.y || cy0 >= grid.bottom() {
                continue;
            }
            let cx0 = grid.x - sx + c.position as f32 * ppt;
            let cx1 = grid.x - sx + c.end() as f32 * ppt;
            if cx1 <= grid.x || cx0 >= grid.right() {
                continue;
            }
            let w = match c.source {
                os_model::ClipSource::Pattern(_) => 18,
                os_model::ClipSource::Channel(_) => 35,
            };
            add_span(&mut buckets, cy0.max(grid.y) * scale, cy1.min(grid.bottom()) * scale, w);
        }
    } else {
        add_span(&mut buckets, top_px, h_px, 420);
    }
    // Floating Channel Rack
    if has_rack {
        let rr = rack::rect(s);
        add_span(&mut buckets, rr.y * scale, rr.bottom() * scale, 290);
    }
    if s.session.loading.is_some() {
        let pr = crate::loading_ui::panel_rect(s.screen);
        add_span(&mut buckets, pr.y * scale, pr.bottom() * scale, 25);
    }

    let total: u32 = buckets.iter().copied().sum();
    let target = total / 2;
    let mut acc = 0u32;
    let mut split_y = ((y_lo + y_hi) / 2) & !1;
    for (i, &w) in buckets.iter().enumerate() {
        let next = acc.saturating_add(w);
        if next >= target && w > 0 {
            let frac = (target.saturating_sub(acc)) as f32 / w as f32;
            let row = (((i as f32 + frac) / N as f32) * ph_f).round() as u32;
            split_y = row & !1;
            break;
        }
        acc = next;
    }
    let split_y = split_y.clamp(lo_clamp, hi_clamp);

    // For partial damage, ensure ChannelRack (if damaged) intersects Band 1 so Band 1 refreshes its hits.
    if let Some(dmg) = bounds {
        if has_rack {
            let ra = rack::paint_area(s);
            if !ra.intersect(&dmg).is_empty() && (ra.y * scale) >= split_y as f32 {
                return None;
            }
        }
    }
    (split_y >= min_split && split_y + 32 < ph).then_some(split_y)
}

/// Paints the frame; returns the number of hits registered before the overlays (menus, popups, picker...), which cover
/// docked plugin windows.
pub fn paint(ui: &mut Ui, s: &State, f: &FrameInfo) -> usize {
    paint_base(ui, s, f);
    paint_overlays(ui, s, f)
}

/// Paints the workspace, docked browser, child windows, and main toolbar (Band 1 / sequential pass).
pub(crate) fn paint_base(ui: &mut Ui, s: &State, f: &FrameInfo) {
    let (w, h) = ui.c.size();
    // A maximized Playlist, Piano roll or Mixer paints all of its rect; together with an opaque Toolbar and Browser
    // the workspace background is completely covered and needs no clear at all.
    let cover = s.docked().filter(|w| matches!(w, Win::Playlist | Win::PianoRoll | Win::Mixer)).map(|w| s.win_rect(w));
    if !(cover.is_some() && (s.browser_shown() || matches!(s.browser_place, browser::Place::Float(..))) && !s.toolbar.hidden) {
        ui.c.set_cover(cover);
        ui.c.clear(ui.t.workspace);
        ui.c.set_cover(None);
    }

    // Workspace (§9): the theme's picture or the watermark, then docked windows on top.
    let top = work_y(s);
    let work = s.work_rect();
    let docked = s.docked();
    // spec: ui/flstheme.md §3 (BackMode, BackPicFilename); no watermark over a picture (`wallpaper`).
    if docked.is_none() && !crate::wallpaper::paint(ui, s, work) {
        let wm = ui.t.watermark;
        icons::logo(ui.c, work.cx(), work.cy() + 40.0, 170.0, wm);
        let version = format!("Lemon Studio v{}", crate::version::staged());
        let vc = ui.t.version_text;
        let vw = ui.c.text_width(crate::views::fnt(16.0), &version);
        ui.c.text(crate::views::fnt(16.0), work.cx() - vw / 2.0, h - 22.0, vc, &version);
    }

    // One stacking order for all child windows (spec: ui/channel-rack.md §5). A maximized window
    // fills the workspace, so windows below it are covered and not painted.
    let docked_at = s.z.iter().rposition(|&w| s.is_max(w));
    let trans_on = crate::prefs::index(&crate::prefs::TRANSPARENT_WINDOWS) == 1;
    let mut vw_stack = [(Win::Playlist, Rect::default(), Rect::default(), 1.0f32, None::<Rect>); 24];
    let mut vw_len = 0usize;
    let mut vw_heap: Vec<(Win, Rect, Rect, f32, Option<Rect>)> = Vec::new();
    for (i, &win) in s.z.iter().enumerate() {
        if docked_at.is_some_and(|d| i < d) || s.is_detached(win) {
            continue;
        }
        let r = s.win_rect(win);
        let a = paint_area(s, win);
        let inactive = i + 1 != s.z.len() && !s.is_max(win) && trans_on;
        let opacity = s.motion.borrow_mut().window_opacity(win, None, inactive, a);
        let solid = if opacity >= 1.0 && matches!(win, Win::ChannelRack | Win::Mixer | Win::PianoRoll | Win::Playlist | Win::Events) {
            let wr = match win {
                Win::ChannelRack => rack::rect(s),
                Win::Events => events::rect(s),
                _ => {
                    let ok = win.slot().is_some_and(|slot| {
                        let ws = &s.wins[slot];
                        !ws.mini && r.h >= 2.0 * crate::app::TITLE_H
                    });
                    if ok { r } else { Rect::default() }
                }
            };
            let pad = if ui.t.style.lemon() { ui.t.style.radius_panel.max(2.0) } else { 2.0 };
            let inner = wr.inset(pad);
            (!inner.is_empty()).then_some(inner)
        } else {
            None
        };
        let item = (win, r, a, opacity, solid);
        if !vw_heap.is_empty() {
            vw_heap.push(item);
        } else if vw_len < vw_stack.len() {
            vw_stack[vw_len] = item;
            vw_len += 1;
        } else {
            vw_heap.extend_from_slice(&vw_stack);
            vw_heap.push(item);
        }
    }
    let visible_wins: &[(Win, Rect, Rect, f32, Option<Rect>)] = if !vw_heap.is_empty() { &vw_heap } else { &vw_stack[..vw_len] };
    let load_occ = (s.session.loading.is_some() && ui.t.menu_pop.a == 255 && ui.t.menu_pop_border.a == 255)
        .then(|| crate::loading_ui::panel_rect(ui.c.size()).inset(6.0))
        .filter(|r| !r.is_empty());
    // Each part is skipped by a repaint that misses it (`Ui::part`).
    let floating = matches!(s.browser_place, browser::Place::Float(..));
    if s.browser_shown() && !floating {
        let r = browser::rect(s);
        let mut br_occ_stack = [Rect::default(); 8];
        let mut br_occ_len = 0usize;
        let mut br_occ_heap: Vec<Rect> = Vec::new();
        let mut push_br = |o: Rect| {
            if !br_occ_heap.is_empty() {
                br_occ_heap.push(o);
            } else if br_occ_len < br_occ_stack.len() {
                br_occ_stack[br_occ_len] = o;
                br_occ_len += 1;
            } else {
                br_occ_heap.extend_from_slice(&br_occ_stack);
                br_occ_heap.push(o);
            }
        };
        for &(_, _, _, _, solid) in visible_wins {
            if let Some(o) = solid
                && !o.intersect(&r).is_empty()
            {
                push_br(o);
            }
        }
        if let Some(o) = load_occ
            && !o.intersect(&r).is_empty()
        {
            push_br(o);
        }
        let br_occ: &[Rect] = if !br_occ_heap.is_empty() { &br_occ_heap } else { &br_occ_stack[..br_occ_len] };
        ui.part(Seg::Browser, r, |ui| {
            let saved = ui.c.push_occluders(br_occ);
            browser::paint(ui, s, r);
            ui.c.pop_occluders(saved);
        });
    }
    let _ = work;
    let mut occ_stack = [Rect::default(); 8];
    let mut occ_heap: Vec<Rect> = Vec::new();
    for (idx, &(win, r, a, opacity, _)) in visible_wins.iter().enumerate() {
        ui.win = Some(win);
        ui.c.push_clip(a);
        // Transparent windows: one that isn't the active one shows what is behind it (spec: ui/animations.md §4.9). A
        // maximized one has nothing behind it to show.
        let behind = (opacity < 1.0 && ui.c.visible(a)).then(|| ui.c.begin_layer(a, false));
        let mut occ_len = 0usize;
        occ_heap.clear();
        if behind.is_none() {
            let mut push_occ = |o: Rect| {
                if !occ_heap.is_empty() {
                    occ_heap.push(o);
                } else if occ_len < occ_stack.len() {
                    occ_stack[occ_len] = o;
                    occ_len += 1;
                } else {
                    occ_heap.extend_from_slice(&occ_stack);
                    occ_heap.push(o);
                }
            };
            for &(_, _, _, _, solid) in &visible_wins[idx + 1..] {
                if let Some(o) = solid
                    && !o.intersect(&a).is_empty()
                {
                    push_occ(o);
                }
            }
            if let Some(o) = load_occ
                && !o.intersect(&a).is_empty()
            {
                push_occ(o);
            }
        }
        let occ: &[Rect] = if !occ_heap.is_empty() { &occ_heap } else { &occ_stack[..occ_len] };
        match win {
            Win::Playlist => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                playlist::paint(ui, s, r, f);
                ui.c.pop_occluders(saved);
            }),
            Win::Mixer => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                // Timed while the cables swing: a mixer too slow to redraw them hangs them still. Not in tests: they
                // paint while the rest of the suite runs, and on a busy machine the clock would hang the cables (and
                // post their message) at random between two paints a test compares. `cable`'s tests give the costs.
                let swinging = (!cfg!(test) && s.cables.borrow().moving()).then(std::time::Instant::now);
                mixer::paint(ui, s, r, f);
                if let Some(t) = swinging {
                    s.cables.borrow_mut().paint_cost(t.elapsed());
                }
                ui.c.pop_occluders(saved);
            }),
            Win::PianoRoll => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                piano::paint(ui, s, r, f);
                ui.c.pop_occluders(saved);
            }),
            Win::ChannelRack => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                rack::paint(ui, s, f);
                ui.c.pop_occluders(saved);
            }),
            Win::Plugin => ui.part(Seg::Win(win), a, |ui| channel_win::paint(ui, s, f)),
            Win::Perf => ui.part(Seg::Win(win), a, |ui| perf::paint(ui, s, f)),
            Win::Tapper => ui.part(Seg::Win(win), a, |ui| tapper::paint(ui, s, f)),
            Win::Touch => ui.part(Seg::Win(win), a, |ui| touch::paint(ui, s, f)),
            Win::Strum => ui.part(Seg::Win(win), a, |ui| strum::paint(ui, s, f)),
            Win::NoteProps => ui.part(Seg::Win(win), a, |ui| note_props::paint(ui, s, f)),
            Win::Arp => ui.part(Seg::Win(win), a, |ui| arpeggiate::paint(ui, s, f)),
            Win::PianoDlg => ui.part(Seg::Win(win), a, |ui| piano_dlg::paint(ui, s, f)),
            Win::Events => ui.part(Seg::Win(win), a, |ui| events::paint(ui, s, f)),
            Win::ScriptOutput => ui.part(Seg::Win(win), a, |ui| script_output::paint(ui, s)),
            Win::Suno => ui.part(Seg::Win(win), a, |ui| suno_mcp::paint(ui, s)),
            Win::Container => ui.part(Seg::Win(win), a, |ui| container::paint(ui, s, f)),
            Win::ControlSurface => ui.part(Seg::Win(win), a, |ui| control_surface::paint(ui, s)),
            Win::PresetMap => ui.part(Seg::Win(win), a, |ui| preset_map::paint(ui, s)),
            Win::PluginPalette => ui.part(Seg::Win(win), a, |ui| plugin_palette::paint(ui, s, f)),
            _ => {}
        }
        browser::paint_drop_glows(ui, s, win);
        if let Some(l) = behind {
            ui.c.end_layer(l, opacity);
        }
        ui.c.pop_clip();
        ui.win = None;
    }
    // Undocked, the browser lies over the windows.
    if s.browser_shown() && floating {
        let r = browser::rect(s);
        ui.part(Seg::Browser, r, |ui| browser::paint(ui, s, r));
    }
    if !s.toolbar.hidden {
        // At Toolbars scaling (spec: ui/ui-scaling.md §1): the band works in its own px, `k` of the window's each, so
        // it is `w / k` of them wide; what doesn't fit is left out (`toolbar::room`).
        let scale = toolbar_scale(ui.c.scale);
        ui.part(Seg::Toolbar, Rect::new(0.0, 0.0, w, band_h(s)), |ui| ui.scaled(scale, |ui, k| toolbar::paint(ui, s, f, w / k)));
    }
}

/// Paints Band 2 (bottom half) of Browser, Playlist, and Channel Rack in parallel with `paint_base` (`ui.paint_only == true`).
/// Never touches `s.motion` or registers hits/bars/live regions.
pub(crate) fn paint_band2(ui: &mut Ui, s: &State, f: &FrameInfo) {
    debug_assert!(ui.paint_only);
    let (_, h) = ui.c.size();
    let top = work_y(s);
    let docked_at = s.z.iter().rposition(|&w| s.is_max(w));
    let mut visible_wins = [(Win::Playlist, Rect::default(), Rect::default(), None::<Rect>); 4];
    let mut vw_len = 0usize;
    for (i, &win) in s.z.iter().enumerate() {
        if docked_at.is_some_and(|d| i < d) || s.is_detached(win) {
            continue;
        }
        let r = s.win_rect(win);
        let a = paint_area(s, win);
        let solid = if matches!(win, Win::ChannelRack | Win::Playlist) {
            let wr = match win {
                Win::ChannelRack => rack::rect(s),
                _ => {
                    let ok = win.slot().is_some_and(|slot| {
                        let ws = &s.wins[slot];
                        !ws.mini && r.h >= 2.0 * crate::app::TITLE_H
                    });
                    if ok { r } else { Rect::default() }
                }
            };
            let pad = if ui.t.style.lemon() { ui.t.style.radius_panel.max(2.0) } else { 2.0 };
            let inner = wr.inset(pad);
            (!inner.is_empty()).then_some(inner)
        } else {
            None
        };
        if vw_len < visible_wins.len() {
            visible_wins[vw_len] = (win, r, a, solid);
            vw_len += 1;
        }
    }
    let vw = &visible_wins[..vw_len];
    let load_occ = (s.session.loading.is_some() && ui.t.menu_pop.a == 255 && ui.t.menu_pop_border.a == 255)
        .then(|| crate::loading_ui::panel_rect(ui.c.size()).inset(6.0))
        .filter(|r| !r.is_empty());
    if s.browser_shown() {
        let r = browser::rect(s);
        let mut br_occ = [Rect::default(); 5];
        let mut br_len = 0usize;
        for &(_, _, _, solid) in vw {
            if let Some(o) = solid
                && !o.intersect(&r).is_empty()
                && br_len < br_occ.len()
            {
                br_occ[br_len] = o;
                br_len += 1;
            }
        }
        if let Some(o) = load_occ
            && !o.intersect(&r).is_empty()
            && br_len < br_occ.len()
        {
            br_occ[br_len] = o;
            br_len += 1;
        }
        ui.part(Seg::Browser, r, |ui| {
            let saved = ui.c.push_occluders(&br_occ[..br_len]);
            browser::paint(ui, s, r);
            ui.c.pop_occluders(saved);
        });
    }
    let mut occ_buf = [Rect::default(); 5];
    for (idx, &(win, r, a, _)) in vw.iter().enumerate() {
        ui.win = Some(win);
        ui.c.push_clip(a);
        let mut occ_len = 0usize;
        for &(_, _, _, solid) in &vw[idx + 1..] {
            if let Some(o) = solid
                && !o.intersect(&a).is_empty()
                && occ_len < occ_buf.len()
            {
                occ_buf[occ_len] = o;
                occ_len += 1;
            }
        }
        if let Some(o) = load_occ
            && !o.intersect(&a).is_empty()
            && occ_len < occ_buf.len()
        {
            occ_buf[occ_len] = o;
            occ_len += 1;
        }
        let occ = &occ_buf[..occ_len];
        match win {
            Win::Playlist => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                playlist::paint(ui, s, r, f);
                ui.c.pop_occluders(saved);
            }),
            Win::ChannelRack => ui.part(Seg::Win(win), a, |ui| {
                let saved = ui.c.push_occluders(occ);
                rack::paint(ui, s, f);
                ui.c.pop_occluders(saved);
            }),
            _ => {}
        }
        ui.c.pop_clip();
        ui.win = None;
    }
}

/// Paints overlays, popups, dialogs, drag ghosts, and closing-menu ghosts on top of the base windows; returns the
/// hit count before overlays.
pub(crate) fn paint_overlays(ui: &mut Ui, s: &State, f: &FrameInfo) -> usize {
    let (w, _) = ui.c.size();
    // The floating hint bar, over every window (spec: ui/toolbar-menu.md §4).
    if s.toolbar.hint_bar {
        toolbar::paint_hint_bar(ui, s, f);
    }
    let overlays = ui.hit_count();
    // The toolbar editor's palette goes over the windows, which docked plugin windows leave free like any overlay (spec:
    // ui/toolbar-menu.md §8).
    if s.bar.editing && !s.toolbar.hidden {
        let scale = toolbar_scale(ui.c.scale);
        ui.scaled(scale, |ui, k| toolbar::paint_palette(ui, s, f, w / k));
    }
    if let Some(m) = s.menu_open {
        ui.scaled(popup_scale(ui.c.scale), |ui, k| menus::paint_dropdown(ui, s, m, k));
    }
    // A menu opened from the settings window (Audio page combos) goes over it; a dropdown's submenu over the dropdown;
    // the time signature dialog's value lists over the dialog.
    let over_dialog = crate::timesig::form_open(s);
    // The popups and boxes opened from a detached window are in that window (`paint_detached`).
    let here = !s.overlay_on.is_some_and(|w| s.is_detached(w) && s.shown(w));
    if !s.settings.open && !over_dialog && here && s.link_box.is_none() {
        playlist::paint_overlays(ui, s);
    }
    rack::paint_fill(ui, s);
    patterns::paint(ui, s);
    if s.settings.open {
        settings::paint(ui, s);
        if !over_dialog && here && s.link_box.is_none() {
            playlist::paint_overlays(ui, s);
        }
    }
    // A browser drag over a detached window draws its ghost there (`paint_detached`).
    if s.drag_on.is_none_or(|w| !s.is_detached(w)) {
        browser::paint_ghost(ui, s);
    }
    browser::paint_fall(ui, s, None);
    if s.monitor.debug {
        mondebug::paint(ui, s);
    }
    if s.cables.borrow().debug {
        cabledebug::paint(ui, s);
    }
    // The Song info box of a project opened with "Show info on opening" (spec: flp/events/project-info.md).
    crate::project_info_ui::paint_song_info(ui, s);
    // The Remote control settings box (spec: ui/remote-control.md §2).
    if let Some(b) = &s.link_box {
        remote_box::paint(ui, s, b);
        // Its mapping formula menu goes over it.
        if here {
            playlist::paint_overlays(ui, s);
        }
    }
    // Message boxes and file dialogs go over everything (spec: ui/dialogs.md).
    dialog::paint(ui, s);
    if over_dialog && here {
        playlist::paint_overlays(ui, s);
    }
    s.motion.borrow_mut().paint_ghosts(ui.c);
    overlays
}

/// Detached window `w` (Options ▸ Detached, Lemon Studio's design: spec ui/mixer.md §6.2), painted whole into its own
/// native window's canvas: the window, then the popups and boxes opened from it (`State::overlay_on`). Returns where
/// the overlays' hits start, as `paint` does.
pub fn paint_detached(ui: &mut Ui, s: &State, f: &FrameInfo, w: Win) -> usize {
    ui.c.clear(ui.t.workspace);
    let r = s.win_rect(w);
    let a = paint_area(s, w);
    ui.win = Some(w);
    ui.c.push_clip(a);
    match w {
        Win::Mixer => mixer::paint(ui, s, r, f),
        Win::ChannelRack => rack::paint(ui, s, f),
        Win::Events => events::paint(ui, s, f),
        _ => {}
    }
    browser::paint_drop_glows(ui, s, w);
    ui.c.pop_clip();
    ui.win = None;
    let overlays = ui.hit_count();
    if s.overlay_on == Some(w) {
        if w == Win::ChannelRack {
            rack::paint_fill(ui, s);
        }
        playlist::paint_overlays(ui, s);
    }
    if s.drag_on == Some(w) {
        browser::paint_ghost(ui, s);
    }
    browser::paint_fall(ui, s, Some(w));
    s.motion.borrow_mut().paint_ghosts(ui.c);
    overlays
}

/// Where window `w` paints: its rect (and the channel rack's graph editor hanging below it). The resize zones past
/// its edges are hits only. A repaint that misses this skips the window; a playlist scroll paints around it.
pub fn paint_area(s: &State, w: Win) -> Rect {
    crate::floating::placed(w).map_or_else(|| s.win_rect(w), |p| (p.paint)(s))
}

/// Start of a Playlist / Mixer / Piano roll window: blocks clicks through it, and (once the
/// content is painted, so the zones sit on top) `resize_zones` adds its resize edges.
pub fn window_body(ui: &mut Ui, r: Rect) {
    ui.hit(r, Action::Swallow, "");
}

/// Resize edges of a floating window: thin strips along the sides and small corner squares,
/// reaching 3 px outside the window. Not for maximized or collapsed windows.
pub fn resize_zones(ui: &mut Ui, s: &State, win: Win, r: Rect) {
    let Some(i) = win.slot() else { return };
    if s.wins[i].maxed || s.wins[i].mini {
        return;
    }
    use crate::app::{EDGE_B, EDGE_L, EDGE_R, EDGE_T};
    let (o, n, c) = (3.0, 2.0, 8.0);
    let hint = "Drag to resize";
    let (x0, x1, y0, y1) = (r.x, r.right(), r.y, r.bottom());
    for (z, e) in [
        (Rect::span(x0 - o, x0 + n, y0 + c, y1 - c), EDGE_L),
        (Rect::span(x1 - n, x1 + o, y0 + c, y1 - c), EDGE_R),
        (Rect::span(x0 + c, x1 - c, y0 - o, y0 + n), EDGE_T),
        (Rect::span(x0 + c, x1 - c, y1 - n, y1 + o), EDGE_B),
        (Rect::span(x0 - o, x0 + c, y0 - o, y0 + c), EDGE_L | EDGE_T),
        (Rect::span(x1 - c, x1 + o, y0 - o, y0 + c), EDGE_R | EDGE_T),
        (Rect::span(x0 - o, x0 + c, y1 - c, y1 + o), EDGE_L | EDGE_B),
        (Rect::span(x1 - c, x1 + o, y1 - c, y1 + o), EDGE_R | EDGE_B),
    ] {
        ui.hit(z, Action::WinResize(win, e), hint);
    }
}

/// Minimize / maximize / close buttons from `x0` at the title bar of a window at top `y`.
pub fn window_buttons(ui: &mut Ui, win: Win, x0: f32, y: f32, _normal: Color, _hover: Color) {
    let (mut hovered, mut down) = (None, None);
    for (i, (hint, action)) in [
        ("Minimize window", Action::MinWin(win)),
        ("Maximize / restore window", Action::MaxWin(win)),
        ("Close window", Action::CloseWin(win)),
    ]
    .into_iter()
    .enumerate()
    {
        let b = Rect::new(x0 + i as f32 * 19.5, y + 3.0, 17.0, 17.0);
        if ui.down(b, &action) {
            down = Some(i);
        }
        if ui.hit(b, action, hint) {
            hovered = Some(i);
        }
    }
    kit::window_buttons(ui.c, ui.t, x0, y, hovered, down);
}

/// A window's own close ✕ in its title bar: the hit on `hit`, then the hover / pressed back of every title bar button
/// on `back` (`kit::title_button_back`), under the glyph the caller draws. Whether the mouse is over it.
pub fn close_button(ui: &mut Ui, hit: Rect, back: Rect, action: Action, hint: &'static str) -> bool {
    let down = ui.down(hit, &action);
    let hov = ui.hit(hit, action, hint);
    kit::title_button_back(ui.c, ui.t, back, true, hov, down);
    hov || down
}

/// Window frame with a title bar (§5); the bar drags the window. `buttons` = draw the window
/// buttons at the right (the Mixer draws its own over the slot panel). Returns the client rect.
pub fn window_frame(ui: &mut Ui, win: Win, r: Rect, title: &str, title_x: f32, buttons: bool) -> Rect {
    window_frame_ex(ui, win, r, title, title_x, buttons, false)
}

/// `window_frame` with `flat`: a flat title bar without the separator (inside a floating frame).
pub fn window_frame_ex(ui: &mut Ui, win: Win, r: Rect, title: &str, title_x: f32, buttons: bool, flat: bool) -> Rect {
    let t = ui.t;
    ui.c.fill_rect(r, t.window_title);
    let bar = Rect::new(r.x, r.y, r.w, 23.0);
    let bar_vis = ui.c.visible(bar);
    if bar_vis {
        if kit::lemon::on(t) {
            // Lemon (spec: ui/lemon-design.md §3): a flat bar, a hairline under it.
            if !flat {
                ui.c.fill_rect(Rect::new(r.x, r.y + 22.0, r.w, 1.0), t.splitter_dark);
            }
        } else if !flat {
            ui.c.fill_rect_gradient(bar, t.window_title.shade(0.04), t.window_title.shade(-0.03), 0.0);
            ui.c.fill_rect(Rect::new(r.x, r.y + 22.0, r.w, 1.0), t.splitter_dark);
        }
        // The title stops short of the window buttons (a narrow window cuts it).
        if !title.is_empty() {
            ui.c.text_clip(os_ui::Font::new(17), r.x + title_x, r.y + 1.0, (title_room(r, buttons) - title_x).max(0.0), t.text, &os_lang::made(title));
        }
    }
    ui.hit(bar, Action::WinDrag(win), "Drag to move");
    // Minimize / maximize / close glyphs at the right (1862, 1881, 1901 at full width).
    if buttons {
        let x0 = r.right() - 64.0;
        if bar_vis {
            window_buttons(ui, win, x0, r.y, t.text_dim.mix(t.glyph, 0.6), t.glyph);
        } else {
            for (i, (hint, action)) in [
                ("Minimize window", Action::MinWin(win)),
                ("Maximize / restore window", Action::MaxWin(win)),
                ("Close window", Action::CloseWin(win)),
            ]
            .into_iter()
            .enumerate()
            {
                let b = Rect::new(x0 + i as f32 * 19.5, r.y + 3.0, 17.0, 17.0);
                ui.hit(b, action, hint);
            }
        }
    }
    Rect::new(r.x, r.y + 23.0, r.w, r.h - 23.0)
}

/// How far from a title bar's left (at `r`) its text may reach: short of the window buttons when there are any.
pub fn title_room(r: Rect, buttons: bool) -> f32 {
    if buttons { r.w - 68.0 } else { r.w }
}

/// Floating window frame (spec ui/piano-roll.md §1a, same for Playlist / Mixer / Piano roll):
/// 1 px dark border, 5 px frame, 1 px inner line around the client, flat 28 px title bar.
/// Returns the inner rect (laid out like the docked window) when `win` floats, else `None`.
pub fn float_frame(ui: &mut Ui, s: &State, win: Win, r: Rect) -> Option<Rect> {
    let ws = &s.wins[win.slot()?];
    if ws.maxed || ws.mini || r.h < 2.0 * crate::app::TITLE_H {
        return None;
    }
    let t = ui.t;
    let inner = Rect::new(r.x + 7.0, r.y + 5.0, r.w - 14.0, r.h - 12.0);
    if kit::lemon::on(t) {
        kit::float_frame(ui.c, t, r);
    } else {
        ui.c.fill_rect(r, ui.t.s(0x191d1f));
        ui.c.fill_rect(r.inset(1.0), t.window_title);
        ui.c.fill_rect(Rect::new(r.x + 1.0, r.y + 1.0, r.w - 2.0, 1.0), ui.t.s(0x303436));
        ui.c.fill_rect(Rect::new(inner.x - 1.0, inner.y + 22.0, inner.w + 2.0, inner.h - 21.0), ui.t.s(0x131718));
    }
    ui.hit(Rect::new(r.x, r.y, r.w, 28.0), Action::WinDrag(win), "Drag to move");
    Some(inner)
}

/// The (layout rect, client rect) that `framed` returns for `win` at `r`, without painting.
pub fn frame_rects(s: &State, win: Win, r: Rect) -> (Rect, Rect) {
    let floats = win.slot().is_some_and(|i| !s.wins[i].maxed && !s.wins[i].mini) && r.h >= 2.0 * crate::app::TITLE_H;
    let r = if floats { Rect::new(r.x + 7.0, r.y + 5.0, r.w - 14.0, r.h - 12.0) } else { r };
    (r, Rect::new(r.x, r.y + 23.0, r.w, r.h - 23.0))
}

/// Window frame for `win`: the floating frame when it floats, else the docked title bar.
/// Returns (layout rect, client rect).
pub fn framed(ui: &mut Ui, s: &State, win: Win, r: Rect, title: &str, title_x: f32, buttons: bool) -> (Rect, Rect) {
    match float_frame(ui, s, win, r) {
        Some(inner) => (inner, window_frame_ex(ui, win, inner, title, title_x, buttons, true)),
        None => (r, window_frame(ui, win, r, title, title_x, buttons)),
    }
}

/// "Small scrollbars in editors" is on (General ▸ Miscellaneous; spec: ui/settings-choices.md "Miscellaneous"): the
/// piano roll's and the playlist's scroll bars are about half as thick, without arrow buttons; the room goes to the
/// time ruler and the grid.
pub fn small_scrollbars() -> bool {
    crate::prefs::check(&crate::prefs::SMALL_SCROLLBARS)
}

/// The Playlist picker's scroll bar hint (its right-drag resizes the previews, spec: ui/scroll-bars.md §3).
pub const PICK_BAR_HINT: &str = "Drag to scroll - right-drag resizes the previews";

/// A scroll bar over `track`: thumb sized `view / total`, positioned by `pos` (content pixels).
/// Registers the bar for dragging (see `App::scrollbar_press`).
pub fn scrollbar(ui: &mut Ui, track: Rect, vertical: bool, pos: f32, view: f32, total: f32, target: Scroll) {
    let len = if vertical { track.h } else { track.w };
    let total = total.max(view).max(1.0);
    let max = (total - view).max(0.0);
    let (_, thumb) = os_ui::kit::thumb(len, pos, view, total);
    let hint = match target {
        Scroll::PianoX | Scroll::PlaylistX => "Drag to scroll - right-drag: left/right scrolls, up/down zooms",
        Scroll::PlPick => PICK_BAR_HINT,
        _ => "Drag to scroll",
    };
    let act = Action::Scrollbar(target);
    let hov = ui.hit(track, act.clone(), hint);
    let st = kit::State::new(hov, ui.down(track, &act), false);
    kit::scrollbar(ui.c, ui.t, track, vertical, pos, view, total, st);
    if !ui.paint_only {
        ui.bars.push(Bar { target, track, vertical, max, view, thumb });
    }
}

/// Raised surface: soft vertical gradient (lighter at the top) so panels don't look flat.
pub fn raised(ui: &mut Ui, r: Rect, base: Color, radius: f32) {
    kit::raised_in(ui.c, ui.t, r, base, radius);
}

/// Whether the Lemon design draws (spec: ui/lemon-design.md); views keep their Classic drawing otherwise.
pub fn lemon(ui: &Ui) -> bool {
    kit::lemon::on(ui.t)
}

/// Button face states.
#[derive(Clone, Copy, PartialEq)]
pub enum Look {
    Off,
    Hover,
    On,
    /// Hovered or held window-toggle buttons light up orange (spec: ui/main-window.md §1a).
    Hot,
}

impl Look {
    /// The kit state for this look.
    pub fn state(self) -> kit::State {
        match self {
            Look::Off => kit::State::NORMAL,
            Look::Hover => kit::State::hover(true),
            Look::On => kit::State::new(false, false, true),
            Look::Hot => kit::State::new(true, true, false),
        }
    }
}

/// FL-style raised button face (spec §1): 1 px border with softened corners, an elliptical radial
/// face (light centre, darker edges) and a darker 1 px inner rim.
pub fn button_face(ui: &mut Ui, r: Rect, look: Look) {
    kit::button(ui.c, ui.t, r, look.state());
}

/// A square toolbar button's face for `look` and the colour of its icon. With the Toolbars menu's Flat buttons on
/// (spec: ui/toolbar-menu.md §3) there is no face: a lit button is a slightly darker flat square with a blue icon
/// (Lemon: its button shade, the icon in the brand colour), the others just their icon.
pub fn tool_face(ui: &mut Ui, r: Rect, look: Look) -> Color {
    let lit = matches!(look, Look::On | Look::Hot);
    if !ui.flat {
        button_face(ui, r, look);
    } else if lit && lemon(ui) {
        ui.c.fill_rrect(r.inset(1.0), ui.t.style.radius, ui.t.button);
        return ui.t.brand_lit(os_theme::design::lemon::MAIN);
    } else if lit {
        ui.c.fill_rect(Rect::new(r.x, r.y + 1.0, r.w, r.h - 2.0), ui.t.s(0x282c2e));
        return ui.t.a(0x4589c7);
    }
    match look {
        Look::On | Look::Hot => ui.t.on_glyph,
        Look::Hover => ui.t.tx(0xffffff),
        Look::Off => ui.t.glyph,
    }
}

/// A 30×33 toolbar button (§1). `on` draws the orange "on" state.
/// An `Action::Placeholder` button is not available yet: drawn greyed out, never lit (`Ui::off`).
pub fn tool_button(ui: &mut Ui, r: Rect, icon: Icon, on: bool, action: Action, hint: &'static str) {
    if matches!(action, Action::Placeholder(_)) {
        ui.off(r, hint);
        let st = kit::State::NORMAL.with_disabled(true);
        if !ui.flat {
            kit::button(ui.c, ui.t, r, st);
        }
        icons::draw(ui.c, icon, Rect::new(r.x + 5.0, r.y + 6.5, 20.0, 20.0), kit::ink(ui.t, st));
        return;
    }
    let hov = ui.hit(r, action.clone(), hint);
    let down = ui.down(r, &action);
    let look = if on { Look::On } else if down { Look::Hot } else { Look::Off };
    lit_button(ui, r, icon, look, Look::Hover, hov && !on && !down);
}

/// A toolbar button in `look`; from rest, the look `hover` comes and goes over that as `lit` says.
pub fn lit_button(ui: &mut Ui, r: Rect, icon: Icon, look: Look, hover: Look, lit: bool) {
    let place = Rect::new(r.x + 5.0, r.y + 6.5, 20.0, 20.0);
    let c = tool_face(ui, r, look);
    icons::draw(ui.c, icon, place, c);
    let glow = button_glow(ui, r, lit);
    if glow > 0.0 && matches!(look, Look::Off) {
        let l = ui.c.begin_layer(r.outset(1.0), false);
        let c = tool_face(ui, r, hover);
        icons::draw(ui.c, icon, place, c);
        ui.c.end_layer(l, glow);
    }
}

/// How lit a toolbar button in `r` shows: its times and its curve are FL's, measured (spec: ui/animations.md §2.2, §4.6).
pub fn button_glow(ui: &mut Ui, r: Rect, lit: bool) -> f32 {
    let key = crate::motion::key((r.x.to_bits(), r.y.to_bits()));
    ui.hover_linear(key, lit, r, crate::motion::BUTTON_HOVER).powf(1.5)
}

/// A sunken panel (hint bar, monitors): flat fill inside a 1 px dark border.
pub fn sunken(ui: &mut Ui, r: Rect, fill: Color) {
    kit::sunken(ui.c, ui.t, r, fill);
}

/// A ring knob (toolbar style): arc from the minimum; bipolar knobs pass `center = true`.
pub fn knob(ui: &mut Ui, cx: f32, cy: f32, r: f32, value: f32, center: bool, _c: Color, _track: Color) {
    hover_look(ui, Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), |c, t, st| kit::knob(c, t, cx, cy, r, value, center, kit::KnobLook::Ring, st));
}

/// A control in `area` drawn as `draw` says, its hover look coming and going over its look at rest (spec:
/// ui/animations.md §4.6).
pub fn hover_look(ui: &mut Ui, area: Rect, draw: impl Fn(&mut os_ui::Canvas, &os_theme::Palette, kit::State)) {
    let hov = ui.hovering(area);
    let k = ui.k;
    let up = Rect::new(area.x * k, area.y * k, area.w * k, area.h * k);
    let lit = if ui.paint_only {
        if hov { 1.0 } else { 0.0 }
    } else {
        ui.motion.borrow_mut().hover_knob(crate::motion::key((area.x.to_bits(), area.y.to_bits())), hov, up)
    };
    if lit >= 1.0 {
        return draw(ui.c, ui.t, kit::State::hover(true));
    }
    draw(ui.c, ui.t, kit::State::hover(false));
    if lit > 0.0 {
        let l = ui.c.begin_layer(area.outset(2.0), false);
        draw(ui.c, ui.t, kit::State::hover(true));
        ui.c.end_layer(l, lit);
    }
}

/// A dark glossy ball knob (mixer, rack, slots) with a pointer.
pub fn ball_knob(ui: &mut Ui, cx: f32, cy: f32, r: f32, value: f32) {
    hover_look(ui, Rect::new(cx - r, cy - r, 2.0 * r, 2.0 * r), |c, t, st| kit::knob(c, t, cx, cy, r, value, false, kit::KnobLook::Ball, st));
}

/// A round LED (spec §7: grey ring, green ball with a bright core when lit).
pub fn led(ui: &mut Ui, cx: f32, cy: f32, on: bool) {
    let hov = ui.hovering(Rect::new(cx - 6.0, cy - 6.0, 12.0, 12.0));
    kit::led(ui.c, ui.t, cx, cy, 6.0, kit::State::hover(hov).with_on(on));
}

/// The label of a question's check that turns its Manage messages entry off when Ok is pressed.
const REMEMBER: &str = "Remember my choice";

/// How wide `remember_check` draws.
pub fn remember_width(ui: &mut Ui) -> f32 {
    20.0 + ui.c.text_width(os_ui::Font::new(13), os_lang::t(REMEMBER))
}

/// A question's "Remember my choice" check at the bottom left of its box, left edge `x`, centred on `cy`: a small box,
/// ticked when `on`, and its label; a click on either is `action`. Spec: ui/settings-choices.md "Hints and warnings:
/// Manage messages and Project data size warning (2026-10-16)".
pub fn remember_check(ui: &mut Ui, x: f32, cy: f32, on: bool, action: Action) {
    let t = ui.t;
    let f = os_ui::Font::new(13);
    let w = remember_width(ui);
    let hov = ui.hit(Rect::new(x, cy - 10.0, w, 20.0), action, "Ok with this ticked turns this message off (Manage messages)");
    let b = Rect::new(x, (cy - 6.5).round(), 13.0, 13.0);
    ui.c.fill_rrect(b, 2.0, t.s(0x141516));
    ui.c.stroke_rrect(b, 2.0, 1.0, if hov { t.glyph_dim } else { t.text_dim });
    if on {
        kit::tick(ui.c, b, t.glyph);
    }
    let lh = ui.c.line_height(f);
    ui.c.text(f, x + 20.0, (cy - lh / 2.0).round(), if hov { t.glyph } else { t.text }, os_lang::t(REMEMBER));
}

/// Channel / clip colors from the model.
pub fn rgb(c: os_model::Rgb) -> Color {
    Color { r: c.r, g: c.g, b: c.b, a: 255 }
}
