// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! VIEW > Preset map: the instruments' factory presets as dots, those that sound alike near each other. A click plays
//! one; it is dragged into the project or loaded from its menu. The places are in `preset_map.txt`, made by
//! `cargo run -p parity -- --preset-map`; the window is `views/preset_map.rs`.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::app::{App, Drag, State, Win};
use crate::keys::{Key, NamedKey};
use crate::playlist::{Cmd, Mark, PItem, Popup};
use crate::views::preset_map as view;

pub const TITLE: &str = "Preset map";
pub const FAVORITE: &str = "Favorite";
pub const SEND: &str = "Send to selected channel";
pub const NEW_CHANNEL: &str = "Open in new channel";
/// The presets "Proximal to" lists.
pub const NEAREST: usize = 12;
/// The zoom: 1 shows the whole map.
pub const ZOOM: std::ops::RangeInclusive<f32> = 1.0..=16.0;
/// How far the mouse moves before a pressed dot is dragged out.
const DRAG_START: f32 = 5.0;

/// The kinds of sound and their dots' colours.
pub const GENRES: [(&str, u32); 14] = [
    ("Bass", 0x4f8dff),
    ("Leads", 0xffb03a),
    ("Synths", 0xc98bff),
    ("Pads", 0x7b6cff),
    ("Strings", 0xff7fc0),
    ("Keys", 0x37d6b0),
    ("Organs", 0x2fa88c),
    ("Bells", 0xffe45c),
    ("Plucks", 0x9be84a),
    ("Brass and winds", 0xd99a5b),
    ("Voices", 0xf5b8a5),
    ("Sequences", 0x58d2f5),
    ("Drums", 0xff5247),
    ("Effects", 0xa7b0b8),
];

/// The genres, main one first, of a factory preset's folder.
fn genres(category: &str) -> (usize, Option<usize>) {
    let (main, second) = match category {
        "Lead" => ("Leads", None),
        "Drawn" | "Programs" | "" => ("Synths", None),
        "Bowed" => ("Strings", None),
        "Strings and pads" => ("Strings", Some("Pads")),
        "Keys and bells" => ("Keys", Some("Bells")),
        "Mallets" => ("Bells", Some("Plucks")),
        "Short" => ("Plucks", None),
        "Guitars" | "Harps" => ("Plucks", Some("Strings")),
        "Brass" | "Winds" => ("Brass and winds", None),
        "Arps" | "Arpeggios" | "Gated" => ("Sequences", Some("Synths")),
        "Kits" | "Kicks" | "Loops" => ("Drums", None),
        other => (other, None),
    };
    let at = |name: &str| GENRES.iter().position(|g| g.0 == name);
    (at(main).unwrap_or(2), second.and_then(at))
}

/// A preset on the map.
pub struct Dot {
    pub plugin: &'static str,
    pub category: &'static str,
    pub name: String,
    pub path: PathBuf,
    pub genre: (usize, Option<usize>),
    /// Its place, 0 to 1 in both directions.
    pub at: (f32, f32),
}

/// Every preset on the map. One made after the places were lies in the middle of its folder's others.
pub fn dots() -> &'static [Dot] {
    static DOTS: OnceLock<Vec<Dot>> = OnceLock::new();
    DOTS.get_or_init(|| {
        let places: Vec<([&str; 3], (f32, f32))> = include_str!("preset_map.txt")
            .lines()
            .filter_map(|l| {
                let p: Vec<&str> = l.split('\t').collect();
                let [plugin, category, name, x, y] = p[..] else { return None };
                Some(([plugin, category, name], (x.parse::<f32>().ok()? / 1000.0, y.parse::<f32>().ok()? / 1000.0)))
            })
            .collect();
        let middle = |category: &str| {
            let near: Vec<(f32, f32)> = places.iter().filter(|p| p.0[1] == category).map(|p| p.1).collect();
            let n = near.len().max(1) as f32;
            if near.is_empty() { (0.5, 0.5) } else { (near.iter().map(|p| p.0).sum::<f32>() / n, near.iter().map(|p| p.1).sum::<f32>() / n) }
        };
        crate::presets::factory_files()
            .into_iter()
            .filter(|(plugin, ..)| places.iter().any(|p| p.0[0] == *plugin))
            .map(|(plugin, category, path)| {
                let name = crate::presets::shown_name(&path);
                let at = places.iter().find(|p| p.0 == [plugin, category, name.as_str()]).map_or_else(|| middle(category), |p| p.1);
                Dot { plugin, category, name, path, genre: genres(category), at }
            })
            .collect()
    })
}

/// The instruments on the map, by name.
pub fn plugins() -> Vec<&'static str> {
    let mut v: Vec<&str> = dots().iter().map(|d| d.plugin).collect();
    v.sort_unstable();
    v.dedup();
    v
}

/// The window's controls (`Action::PresetMap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapAct {
    /// The map: its dots, the space between them, the wheel.
    Map,
    /// Row of "Proximal to".
    Near(usize),
    Search,
    Clear,
    Plugins,
    Genres,
    Overview,
    Volume,
    Shift,
    Ctrl,
    Alt,
    Pin,
}

/// What its menus do (`Cmd::PresetMap`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MCmd {
    Plugin(Option<&'static str>),
    Genre(Option<usize>),
    Favorite,
    Send,
    NewChannel,
}

/// A drag that began in the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MapDrag {
    /// A dot, pressed here: past `DRAG_START` it is dragged into the project.
    Dot(usize, (f32, f32)),
    /// The map, with the mouse here last.
    Pan((f32, f32)),
    Overview,
    Volume,
}

#[derive(Debug, Clone)]
pub struct MapUi {
    pub pos: (f32, f32),
    pub placed: bool,
    pub plugin: Option<&'static str>,
    pub genre: Option<usize>,
    pub query: String,
    /// The search field has the keyboard.
    pub searching: bool,
    /// The selected presets, the one clicked last at the end.
    pub sel: Vec<usize>,
    /// The preset "Proximal to" is about, and the row of the list that has the arrow keys.
    pub anchor: Option<usize>,
    pub row: Option<usize>,
    pub zoom: f32,
    /// The place in the middle of the view.
    pub centre: (f32, f32),
    pub volume: f32,
    /// The latched keys.
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub pin: bool,
    /// Alt is held.
    pub alt_held: bool,
    /// The dot played last by moving over it.
    heard: Option<usize>,
    /// A preset is on its way from the map into the project.
    pub dragging: bool,
}

impl Default for MapUi {
    fn default() -> Self {
        MapUi {
            pos: (0.0, 0.0),
            placed: false,
            plugin: None,
            genre: None,
            query: String::new(),
            searching: false,
            sel: Vec::new(),
            anchor: None,
            row: None,
            zoom: 1.0,
            centre: (0.5, 0.5),
            volume: 0.8,
            shift: false,
            ctrl: false,
            alt: false,
            pin: false,
            alt_held: false,
            heard: None,
            dragging: false,
        }
    }
}

impl MapUi {
    /// Whether the filters and the search show a preset.
    pub fn shows(&self, d: &Dot) -> bool {
        // A genre is found by its English name and by the one on screen.
        let genre = |g: usize| format!("{} {}", GENRES[g].0, os_lang::t_in("genre", GENRES[g].0));
        let text = || format!("{} {} {} {} {}", d.name, d.plugin, d.category, genre(d.genre.0), d.genre.1.map_or_else(String::new, genre)).to_lowercase();
        self.plugin.is_none_or(|p| p == d.plugin)
            && self.genre.is_none_or(|g| d.genre.0 == g || d.genre.1 == Some(g))
            && (self.query.trim().is_empty() || { let t = text(); self.query.to_lowercase().split_whitespace().all(|w| t.contains(w)) })
    }

    /// The presets "Proximal to" lists: the nearest shown ones on the map.
    pub fn near(&self) -> Vec<usize> {
        let Some(from) = self.anchor.and_then(|a| dots().get(a)) else { return Vec::new() };
        let far = |d: &Dot| (d.at.0 - from.at.0).hypot(d.at.1 - from.at.1);
        let mut v: Vec<usize> = dots().iter().enumerate().filter(|(i, d)| Some(*i) != self.anchor && self.shows(d)).map(|(i, _)| i).collect();
        v.sort_by(|&a, &b| far(&dots()[a]).total_cmp(&far(&dots()[b])));
        v.truncate(NEAREST);
        v
    }

    /// The nearest shown preset in a direction, those straight ahead first.
    fn towards(&self, from: usize, dir: (f32, f32)) -> Option<usize> {
        let a = dots().get(from)?.at;
        dots()
            .iter()
            .enumerate()
            .filter(|(i, d)| *i != from && self.shows(d))
            .filter_map(|(i, d)| {
                let (dx, dy) = (d.at.0 - a.0, d.at.1 - a.1);
                let ahead = dx * dir.0 + dy * dir.1;
                let aside = (dx * dir.1 - dy * dir.0).abs();
                (ahead > 0.0 && aside <= ahead * 1.5).then_some((ahead + 2.0 * aside, i))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|v| v.1)
    }

    /// Keeps the view on the map.
    fn hold(&mut self) {
        self.zoom = self.zoom.clamp(*ZOOM.start(), *ZOOM.end());
        let half = 0.5 / self.zoom;
        let hold = |v: f32| v.clamp(half, 1.0 - half);
        self.centre = (hold(self.centre.0), hold(self.centre.1));
    }
}

/// Whether the map takes the keys: it is the window in front.
pub fn has_keys(s: &State) -> bool {
    s.z.last() == Some(&Win::PresetMap) && !s.no_focus && s.menu_open.is_none() && s.playlist.popup.is_none() && !s.settings.open
}

pub fn is_favorite(s: &State, i: usize) -> bool {
    dots().get(i).is_some_and(|d| s.browser_favs.iter().any(|f| f.path == d.path.to_string_lossy()))
}

impl App {
    /// VIEW > Preset map: opens it, or closes it when it is in front.
    pub(crate) fn toggle_preset_map(&mut self) {
        let s = &mut self.state;
        if s.shown(Win::PresetMap) && s.in_front(Win::PresetMap) {
            s.hide(Win::PresetMap);
        } else {
            if !s.preset_map.placed {
                let (w, h) = view::size(s);
                let work = s.work_rect();
                s.preset_map.pos = ((work.x + (work.w - w) / 2.0).round(), (work.y + (work.h - h) / 2.0).max(work.y).round());
                s.preset_map.placed = true;
            }
            s.raise(Win::PresetMap);
        }
        self.invalidate();
    }

    fn map_play(&mut self, i: usize) {
        let Some(d) = dots().get(i) else { return };
        self.state.preset_map.heard = Some(i);
        os_session::audition::play(&self.state.session.transport, d.plugin, d.category, d.path.clone(), self.state.preset_map.volume);
    }

    /// Selects a preset and plays it; `add` to the ones selected.
    fn map_select(&mut self, i: usize, add: bool) {
        let m = &mut self.state.preset_map;
        if !add {
            m.sel.clear();
        }
        let was = m.sel.len();
        m.sel.retain(|&s| s != i);
        if m.sel.len() == was {
            m.sel.push(i);
        }
        self.map_play(i);
    }

    /// A press on a control.
    pub(crate) fn map_act(&mut self, a: MapAct) {
        let (x, y) = self.mouse;
        let held = self.ctrl;
        let m = &mut self.state.preset_map;
        if a != MapAct::Search {
            m.searching = false;
        }
        match a {
            MapAct::Map => match view::dot_at(&self.state, x, y) {
                Some(i) => {
                    let m = &mut self.state.preset_map;
                    (m.anchor, m.row) = (Some(i), None);
                    let add = held || m.ctrl;
                    self.map_select(i, add);
                    self.drag = Some(Drag::PresetMap(MapDrag::Dot(i, (x, y))));
                }
                None => self.drag = Some(Drag::PresetMap(MapDrag::Pan((x, y)))),
            },
            MapAct::Near(row) => {
                if let Some(&i) = m.near().get(row) {
                    m.row = Some(row);
                    self.map_select(i, false);
                    self.drag = Some(Drag::PresetMap(MapDrag::Dot(i, (x, y))));
                }
            }
            MapAct::Search => m.searching = true,
            MapAct::Clear => m.query.clear(),
            MapAct::Plugins => {
                let now = m.plugin;
                let row = |label: &str, p: Option<&'static str>| PItem::new(label.to_string(), Cmd::PresetMap(MCmd::Plugin(p))).mark(Mark::Radio(now == p));
                let items = std::iter::once(row("All plugins", None)).chain(plugins().into_iter().map(|p| row(p, Some(p)))).collect();
                self.state.playlist.popup = Some(Popup { x, y, items, sub: None, scroll: [0; 2] });
            }
            MapAct::Genres => {
                let now = m.genre;
                let row = |label: &str, g: Option<usize>| PItem::new(label.to_string(), Cmd::PresetMap(MCmd::Genre(g))).mark(Mark::Radio(now == g));
                let items = std::iter::once(row("All genres", None)).chain(GENRES.iter().enumerate().map(|(i, g)| row(os_lang::t_in("genre", g.0), Some(i)))).collect();
                self.state.playlist.popup = Some(Popup { x, y, items, sub: None, scroll: [0; 2] });
            }
            MapAct::Overview | MapAct::Volume => {
                let d = if a == MapAct::Volume { MapDrag::Volume } else { MapDrag::Overview };
                self.drag = Some(Drag::PresetMap(d));
                self.map_drag(d);
            }
            MapAct::Shift => m.shift = !m.shift,
            MapAct::Ctrl => m.ctrl = !m.ctrl,
            MapAct::Alt => m.alt = !m.alt,
            MapAct::Pin => m.pin = !m.pin,
        }
        self.invalidate();
    }

    /// The right button on the map or its list: the menu of the preset there.
    pub(crate) fn map_menu(&mut self, a: MapAct) {
        let (x, y) = self.mouse;
        let hit = match a {
            MapAct::Map => view::dot_at(&self.state, x, y),
            MapAct::Near(row) => self.state.preset_map.near().get(row).copied(),
            _ => None,
        };
        let Some(i) = hit else { return };
        let m = &mut self.state.preset_map;
        if !m.sel.contains(&i) {
            m.sel = vec![i];
            if a == MapAct::Map {
                (m.anchor, m.row) = (Some(i), None);
            }
        }
        let items = vec![
            PItem::new(FAVORITE, Cmd::PresetMap(MCmd::Favorite)).mark(Mark::Check(is_favorite(&self.state, i))),
            PItem::new(SEND, Cmd::PresetMap(MCmd::Send)),
            PItem::new(NEW_CHANNEL, Cmd::PresetMap(MCmd::NewChannel)),
        ];
        self.state.playlist.popup = Some(Popup { x, y, items, sub: None, scroll: [0; 2] });
        self.invalidate();
    }

    pub(crate) fn map_cmd(&mut self, c: MCmd) -> Option<String> {
        self.invalidate();
        let m = &mut self.state.preset_map;
        let sel = m.sel.clone();
        match c {
            MCmd::Plugin(p) => m.plugin = p,
            MCmd::Genre(g) => m.genre = g,
            MCmd::Favorite => {
                let on = !sel.last().is_some_and(|&i| is_favorite(&self.state, i));
                for d in sel.iter().filter_map(|&i| dots().get(i)) {
                    self.set_favorite_file(&d.path.to_string_lossy(), &d.name, on);
                }
            }
            MCmd::Send => {
                let path = dots().get(*sel.last()?)?.path.clone();
                let said = crate::presets_ui::into_channel(self, self.state.selected_channel, &path);
                self.map_loaded();
                return said;
            }
            MCmd::NewChannel => {
                let mut said = None;
                for d in sel.iter().filter_map(|&i| dots().get(i)) {
                    said = crate::presets_ui::in_new_channel(self, &d.path);
                }
                self.map_loaded();
                return said;
            }
        }
        None
    }

    /// A preset went into the project: the map closes unless it is pinned.
    fn map_loaded(&mut self) {
        if !self.state.preset_map.pin {
            self.state.hide(Win::PresetMap);
        }
    }

    pub(crate) fn map_drag(&mut self, d: MapDrag) {
        let (x, y) = self.mouse;
        match d {
            MapDrag::Dot(i, from) => {
                if (x - from.0).hypot(y - from.1) >= DRAG_START
                    && let Some(dot) = dots().get(i)
                {
                    self.state.preset_map.dragging = true;
                    self.browser_drag_move(dot.name.clone(), from, false, crate::views::browser::Item::Preset(dot.path.to_string_lossy().into_owned()));
                }
            }
            MapDrag::Pan(last) => {
                let side = view::map_rect(&self.state);
                let m = &mut self.state.preset_map;
                m.centre = (m.centre.0 - (x - last.0) / (side.w * m.zoom), m.centre.1 - (y - last.1) / (side.h * m.zoom));
                m.hold();
                self.drag = Some(Drag::PresetMap(MapDrag::Pan((x, y))));
            }
            MapDrag::Overview => {
                let r = view::overview(&self.state);
                let m = &mut self.state.preset_map;
                m.centre = ((x - r.x) / r.w, (y - r.y) / r.h);
                m.hold();
            }
            MapDrag::Volume => {
                let r = view::volume(&self.state);
                self.state.preset_map.volume = ((x - r.x) / r.w).clamp(0.0, 1.0);
            }
        }
        self.damage_win(Win::PresetMap);
    }

    /// The drag of a preset from the map ended.
    pub(crate) fn map_dropped(&mut self) {
        if std::mem::take(&mut self.state.preset_map.dragging) {
            let inside = view::rect(&self.state).contains(self.mouse.0, self.mouse.1);
            if !inside {
                self.map_loaded();
            }
        }
    }

    /// The mouse moved over the map: the magnifier follows it, and with Shift the dots play as it passes them.
    pub(crate) fn map_hover(&mut self) {
        let (x, y) = self.mouse;
        if !self.state.shown(Win::PresetMap) || !view::rect(&self.state).contains(x, y) {
            return;
        }
        let over = view::map_rect(&self.state).contains(x, y).then(|| view::dot_at(&self.state, x, y)).flatten();
        let m = &self.state.preset_map;
        if (self.shift || m.shift) && over.is_some() && over != m.heard {
            self.map_play(over.unwrap_or(0));
        } else if over.is_none() {
            self.state.preset_map.heard = None;
        }
        self.state.preset_map.alt_held = self.alt;
        self.damage_win(Win::PresetMap);
    }

    /// The wheel zooms at the mouse.
    pub(crate) fn map_wheel(&mut self, notches: f32) {
        let r = view::map_rect(&self.state);
        let at = ((self.mouse.0 - r.cx()) / r.w, (self.mouse.1 - r.cy()) / r.h);
        let m = &mut self.state.preset_map;
        let was = m.zoom;
        m.zoom = (m.zoom * 1.25f32.powf(notches)).clamp(*ZOOM.start(), *ZOOM.end());
        m.centre = (m.centre.0 + at.0 / was - at.0 / m.zoom, m.centre.1 + at.1 / was - at.1 / m.zoom);
        m.hold();
        self.damage_win(Win::PresetMap);
    }

    /// The map's keys while it is in front; whether the key was one.
    pub(crate) fn map_key(&mut self, key: &Key, ctrl: bool, alt: bool) -> bool {
        if !has_keys(&self.state) || ctrl || alt {
            return false;
        }
        let m = &mut self.state.preset_map;
        let dir = match key {
            Key::Named(NamedKey::ArrowLeft) => Some((-1.0, 0.0)),
            Key::Named(NamedKey::ArrowRight) => Some((1.0, 0.0)),
            Key::Named(NamedKey::ArrowUp) => Some((0.0, -1.0)),
            Key::Named(NamedKey::ArrowDown) => Some((0.0, 1.0)),
            _ => None,
        };
        match (key, dir) {
            (Key::Named(NamedKey::Escape), _) if m.searching || !m.query.is_empty() => {
                m.query.clear();
                m.searching = false;
            }
            (Key::Named(NamedKey::Escape), _) => self.state.hide(Win::PresetMap),
            (_, Some((0.0, dy))) if m.row.is_some() => {
                let near = m.near();
                let row = m.row.unwrap_or(0).saturating_add_signed(dy as isize).min(near.len().saturating_sub(1));
                m.row = Some(row);
                if let Some(&i) = near.get(row) {
                    self.map_select(i, false);
                }
            }
            (_, Some(dir)) => {
                let next = match m.sel.last() {
                    Some(&i) => m.towards(i, dir),
                    None => dots().iter().position(|d| m.shows(d)),
                };
                if let Some(i) = next {
                    (m.anchor, m.row) = (Some(i), None);
                    // The view goes along.
                    let (at, half) = (dots()[i].at, 0.45 / m.zoom);
                    m.centre = (m.centre.0.clamp(at.0 - half, at.0 + half), m.centre.1.clamp(at.1 - half, at.1 + half));
                    m.hold();
                    self.map_select(i, false);
                }
            }
            (Key::Named(NamedKey::Enter), _) if m.searching => m.searching = false,
            (Key::Named(NamedKey::Backspace), _) if m.searching => {
                m.query.pop();
            }
            (Key::Named(NamedKey::Space), _) if m.searching => m.query.push(' '),
            (Key::Character(c), _) if m.searching => m.query.push_str(c),
            _ => return false,
        }
        self.invalidate();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_instrument_preset_has_its_place_on_the_map() {
        let placed: Vec<&str> = include_str!("preset_map.txt").lines().collect();
        let missing: Vec<String> = dots()
            .iter()
            .map(|d| format!("{}\t{}\t{}\t", d.plugin, d.category, d.name))
            .filter(|d| !placed.iter().any(|p| p.starts_with(d.as_str())))
            .collect();
        assert!(missing.is_empty(), "run `cargo run -p parity -- --preset-map`: {missing:?}");
        assert_eq!(dots().len(), placed.len(), "the map has presets that are gone");
    }

    #[test]
    fn every_folder_has_a_genre() {
        for d in dots() {
            let known = genres(d.category) != genres("") || matches!(d.category, "Drawn" | "Programs" | "" | "Synths");
            assert!(known, "{} / {}", d.plugin, d.category);
        }
    }

    /// The search knows a genre by its English name and by the interface's.
    #[test]
    fn genres_are_found_in_the_language() {
        let found = |query: &str| {
            let m = MapUi { query: query.into(), ..Default::default() };
            dots().iter().filter(|d| m.shows(d)).count()
        };
        os_lang::set_for_this_thread(os_lang::find("de"));
        let (german, english) = (found("Streicher"), found("strings"));
        os_lang::set_for_this_thread(None);
        assert!(german > 0 && english > 0, "{german} {english}");
        assert_eq!(found("Streicher"), 0);
    }
}
