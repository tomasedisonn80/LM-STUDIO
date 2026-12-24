// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! General ▸ Input ▸ Edit keyboard shortcuts: the window that changes the shortcuts of `crate::keymap`. It lists the
//! actions by category, takes a new shortcut from the keyboard, warns about two actions of a category with the same
//! one, and keeps presets.
//!
//! As in FL Studio, changes are written to the preset as they are made (those to Default go to Auto saved), and the
//! window neither closes nor changes presets while there is a conflict. Closing it other than with Apply puts the
//! preset back as it was. The one way out of a conflict without solving it is Reset all changes.

use crate::app::App;
use crate::dialog::{Answer, Body, Field, Modal, Then};
use crate::keymap::{self, Combo, Map, Shift, ACTIONS, AUTO_SAVED, DEFAULT};
use crate::keys::{Key, NamedKey};
use crate::prefs;
use os_ui::Rect;
use std::cell::Cell;
use std::path::Path;

pub const TITLE: &str = "Edit keyboard shortcuts";
pub const ROW_H: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KHit {
    /// A category: 0 is all of them.
    Cat(usize),
    Search,
    OnlyConflicts,
    Options,
    /// An action's row, and its shortcut.
    Row(usize),
    Shortcut(usize),
    List,
    Preset,
    Item(usize),
    Name,
    NameOk,
    Reset,
    Apply,
}

/// What a menu of the window does.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    Discard(usize),
    Restore(usize),
    Side(usize, Shift),
    Differentiate,
    IgnoreSide,
    Load(String),
    SaveAs,
    Rename,
    Delete,
    ResetAll,
    Browse,
    Import,
    Export,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    /// `None`: a heading.
    pub act: Option<Do>,
    pub on: bool,
    pub ticked: bool,
}

/// Where typing goes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    Search,
    /// The list: arrows, Enter and the action menu's keys.
    List,
    /// The shortcut of the selected action takes the next key.
    Capture,
    Name,
}

pub struct Editor {
    /// Category shown (`Cat::ALL`); `None`: all.
    pub cat: Option<usize>,
    pub search: Field,
    pub only_conflicts: bool,
    pub sel: Option<usize>,
    pub scroll: f32,
    pub focus: Focus,
    pub preset: String,
    pub map: Map,
    /// The preset as it was loaded: what a changed shortcut goes back to.
    start: Map,
    /// The preset in use when the window opened.
    first: String,
    pub menu: Option<(f32, f32, Vec<Item>)>,
    /// Save as (`false`) or Rename (`true`), with the name being typed.
    pub naming: Option<(bool, Field)>,
    pub message: Option<(String, bool)>,
    /// The list's height when last painted.
    pub list_h: Cell<f32>,
}

impl Editor {
    pub fn new() -> Editor {
        let (preset, map) = keymap::now();
        Editor {
            cat: None,
            search: Field::default(),
            only_conflicts: false,
            sel: None,
            scroll: 0.0,
            focus: Focus::Search,
            first: preset.clone(),
            preset,
            map: (*map).clone(),
            start: (*map).clone(),
            menu: None,
            naming: None,
            message: None,
            list_h: Cell::new(400.0),
        }
    }

    /// The actions listed, in order.
    pub fn rows(&self) -> Vec<usize> {
        let find = self.search.text.trim().to_lowercase();
        let conflicts = if self.only_conflicts { self.map.in_conflict() } else { Default::default() };
        let mut v: Vec<usize> = (0..ACTIONS.len())
            .filter(|&i| self.cat.is_none_or(|c| ACTIONS[i].cat == keymap::Cat::ALL[c]))
            .filter(|i| !self.only_conflicts || conflicts.contains(i))
            .filter(|&i| {
                let a = &ACTIONS[i];
                let has = |s: &str| s.to_lowercase().contains(&find);
                find.is_empty()
                    || has(a.name)
                    || has(os_lang::t(a.name))
                    || self.map.get(i).is_some_and(|c| has(&c.to_string()))
                    || self.cat.is_none() && (has(a.cat.name()) || has(os_lang::t(a.cat.name())))
            })
            .collect();
        v.sort_by_key(|&i| ACTIONS[i].cat);
        v
    }

    /// Changed since the preset was loaded.
    pub fn edited(&self, i: usize) -> bool {
        self.map.get(i) != self.start.get(i)
    }

    pub fn any_edited(&self) -> bool {
        self.map != self.start
    }

    fn clamp(&mut self) {
        let most = (self.rows().len() as f32 * ROW_H - self.list_h.get()).max(0.0);
        self.scroll = self.scroll.clamp(0.0, most);
    }

    fn reveal(&mut self, i: usize) {
        if let Some(at) = self.rows().iter().position(|&r| r == i) {
            let y = at as f32 * ROW_H;
            self.scroll = self.scroll.min(y).max(y + ROW_H - self.list_h.get());
        }
        self.clamp();
    }

    fn names(ids: &[usize]) -> String {
        ids.iter().map(|&i| format!("{} > {}", os_lang::t(ACTIONS[i].cat.name()), os_lang::t(ACTIONS[i].name))).collect::<Vec<_>>().join(", ")
    }

    /// The message a conflict shows; `None` without one.
    fn conflict(&self) -> Option<String> {
        let mut ids: Vec<usize> = self.map.in_conflict().into_iter().collect();
        ids.sort_unstable();
        (!ids.is_empty()).then(|| os_lang::tr!("Resolve the conflict first: {}", Self::names(&ids)))
    }

    /// Whether the window may close or change presets; it says why not.
    fn free(&mut self) -> bool {
        self.message = self.conflict().map(|m| (m, true));
        self.message.is_none()
    }

    /// Writes the preset. A change to the factory preset makes it Auto saved.
    fn store(&mut self) {
        if self.preset == DEFAULT {
            if !self.any_edited() {
                return;
            }
            self.preset = AUTO_SAVED.into();
        }
        if let Err(e) = keymap::save(&self.preset, &self.map) {
            self.message = Some((e, true));
        }
    }

    fn set(&mut self, i: usize, c: Option<Combo>) {
        self.map.set(i, c);
        let with = self.map.conflicts(i);
        self.message = match self.map.get(i).filter(|_| !with.is_empty()) {
            Some(c) => Some((os_lang::tr!("{} is also used by {}", c, Self::names(&with)), true)),
            None => None,
        };
        self.store();
    }

    /// Preset `name` in the window; the shortcuts in use change when it closes.
    fn load(&mut self, name: &str) {
        match keymap::load(name) {
            Some(m) => {
                (self.preset, self.start, self.map) = (name.into(), m.clone(), m);
                self.clamp();
            }
            None => self.message = Some((os_lang::tr!("Could not read the preset {}", name), true)),
        }
    }

    fn put_back(&mut self) {
        self.map = self.start.clone();
        self.message = None;
        // Auto saved made from Default in this window has nothing of its own to go back to.
        self.store();
    }

    fn row_menu(&self, i: usize) -> Vec<Item> {
        let c = self.map.get(i);
        let shifted = c.as_ref().is_some_and(|c| c.shift != Shift::No);
        let sides = shifted && prefs::check(&prefs::DIFFERENTIATE_SHIFT);
        let side = |label: &str, s: Shift, on: bool| Item { ticked: c.as_ref().is_some_and(|c| c.shift == s), ..item(label, Do::Side(i, s), on) };
        vec![
            item("Discard changed shortcut", Do::Discard(i), self.edited(i)),
            item("Restore default shortcut", Do::Restore(i), self.map.changed(i)),
            side("Accept either Shift key", Shift::Either, shifted),
            side("Accept only left Shift key", Shift::Left, sides),
            side("Accept only right Shift key", Shift::Right, sides),
        ]
    }

    fn preset_menu(&self) -> Vec<Item> {
        let preset = |n: &str| Item { ticked: n == self.preset, ..item(n, Do::Load(n.into()), true) };
        let head = |l: &str| Item { label: l.into(), act: None, on: false, ticked: false };
        let user = keymap::user_presets();
        let mut v = vec![head("Factory presets"), preset(DEFAULT)];
        if !user.is_empty() {
            v.push(head("User presets"));
            v.extend(user.iter().map(|n| preset(n)));
        }
        let own = self.preset != DEFAULT;
        v.push(head("Manage"));
        v.extend([
            item("Save as...", Do::SaveAs, true),
            item("Delete", Do::Delete, own),
            item("Rename...", Do::Rename, own),
            item("Reset all changes", Do::ResetAll, self.any_edited()),
            item("Browse presets", Do::Browse, true),
            item("Import...", Do::Import, true),
            item("Export...", Do::Export, own),
        ]);
        v
    }
}

fn item(label: &str, act: Do, on: bool) -> Item {
    Item { label: label.into(), act: Some(act), on, ticked: false }
}

impl App {
    pub fn open_keymap(&mut self) {
        self.state.settings.open = false;
        self.state.dialogs.push(Modal::new(Body::Keys(Box::new(Editor::new()))));
        self.modal_changed();
    }

    /// The editor, also under a file dialog it opened.
    fn keymap_editor(&mut self) -> Option<&mut Editor> {
        self.state.dialogs.iter_mut().rev().find_map(|m| match &mut m.body {
            Body::Keys(e) => Some(&mut **e),
            _ => None,
        })
    }

    /// Whether the editor may close (`apply`: by Apply).
    pub(crate) fn keymap_close(&mut self, apply: bool) {
        let Some(e) = self.keymap_editor() else { return };
        if !e.free() {
            return;
        }
        self.dialog_reply(if apply { Answer::Ok } else { Answer::Cancel });
    }

    pub fn keymap_closed(&mut self, mut e: Editor, apply: bool) {
        if apply {
            keymap::activate(&e.preset, e.map);
            self.state.message = Some("Shortcuts applied".into());
        } else {
            // Auto saved keeps what went there; another preset is put back as it was.
            if e.any_edited() && e.preset != AUTO_SAVED {
                e.put_back();
            }
            let (name, map) = match keymap::load(&e.first) {
                Some(m) => (e.first.as_str(), m),
                None => (DEFAULT, Map::default()),
            };
            keymap::activate(name, map);
        }
        self.state.settings.open = true;
        self.invalidate();
    }

    pub fn keymap_click(&mut self, h: KHit, right: bool) {
        self.invalidate();
        let (x, y) = self.mouse;
        let Some(e) = self.keymap_editor() else { return };
        if let Some((_, _, items)) = e.menu.take() {
            if let KHit::Item(i) = h
                && let Some(it) = items.into_iter().nth(i).filter(|it| it.on)
                && let Some(act) = it.act
            {
                self.keymap_do(act);
            }
            return;
        }
        if e.naming.is_some() {
            match h {
                KHit::Name => e.focus = Focus::Name,
                KHit::NameOk => self.keymap_named(),
                _ => (e.naming, e.focus, e.message) = (None, Focus::List, None),
            }
            return;
        }
        if e.focus == Focus::Capture {
            e.focus = Focus::List;
        }
        match h {
            KHit::Cat(c) => {
                (e.cat, e.scroll) = (c.checked_sub(1), 0.0);
                e.focus = Focus::List;
            }
            KHit::Search => e.focus = Focus::Search,
            KHit::OnlyConflicts => {
                e.only_conflicts = !e.only_conflicts;
                e.scroll = 0.0;
            }
            KHit::Row(i) | KHit::Shortcut(i) if right => {
                (e.sel, e.focus) = (Some(i), Focus::List);
                e.menu = Some((x, y, e.row_menu(i)));
            }
            KHit::Row(i) => (e.sel, e.focus) = (Some(i), Focus::List),
            KHit::Shortcut(i) => {
                // The first click selects the action, as in FL.
                e.focus = if e.sel == Some(i) { Focus::Capture } else { Focus::List };
                e.sel = Some(i);
            }
            KHit::Options => {
                let ticked = |l: &str, d: Do, c: &prefs::Check| Item { ticked: prefs::check(c), ..item(l, d, true) };
                let items = vec![
                    ticked(prefs::DIFFERENTIATE_SHIFT.label, Do::Differentiate, &prefs::DIFFERENTIATE_SHIFT),
                    ticked(prefs::IGNORE_SHIFT_SIDE.label, Do::IgnoreSide, &prefs::IGNORE_SHIFT_SIDE),
                ];
                e.menu = Some((x, y, items));
            }
            KHit::Preset => e.menu = Some((x, y, e.preset_menu())),
            KHit::Reset => e.put_back(),
            KHit::Apply => self.keymap_close(true),
            KHit::List | KHit::Item(_) | KHit::Name | KHit::NameOk => {}
        }
    }

    fn keymap_do(&mut self, act: Do) {
        let Some(e) = self.keymap_editor() else { return };
        if matches!(act, Do::Load(_) | Do::SaveAs | Do::Rename | Do::Delete | Do::Import | Do::Export) && !e.free() {
            return;
        }
        match act {
            Do::Discard(i) => {
                let c = e.start.get(i);
                e.set(i, c);
            }
            Do::Restore(i) => e.set(i, Some(keymap::default_of(i))),
            Do::Side(i, s) => {
                if let Some(c) = e.map.get(i) {
                    e.set(i, Some(Combo { shift: s, ..c }));
                }
            }
            Do::Differentiate => {
                prefs::toggle(&prefs::DIFFERENTIATE_SHIFT);
            }
            Do::IgnoreSide => {
                prefs::toggle(&prefs::IGNORE_SHIFT_SIDE);
                e.message = e.conflict().map(|m| (m, true));
            }
            Do::Load(n) => e.load(&n),
            Do::SaveAs | Do::Rename => {
                let mut f = Field::default();
                f.set(if act == Do::Rename { &e.preset } else { "" });
                f.select_all();
                (e.naming, e.focus) = (Some((act == Do::Rename, f)), Focus::Name);
            }
            Do::Delete => {
                let gone = keymap::file_of(&e.preset).map_or(Ok(()), std::fs::remove_file);
                match gone {
                    Ok(()) => {
                        let was = std::mem::take(&mut e.preset);
                        e.load(DEFAULT);
                        e.message = Some((os_lang::tr!("Deleted the preset {}", was), false));
                    }
                    Err(x) => e.message = Some((os_lang::tr!("Could not delete the preset: {}", x), true)),
                }
            }
            Do::ResetAll => e.put_back(),
            Do::Browse => {
                if let Some(d) = keymap::folder() {
                    let _ = std::fs::create_dir_all(&d);
                    crate::browser::open_folder(&d);
                }
            }
            Do::Import => {
                let dlg = crate::filedlg::FileDlg::new(crate::filedlg::Mode::Open, "Import shortcuts", "shortcuts", Then::KeysImport);
                self.file_dialog(dlg.filter("Shortcuts", &[keymap::EXT]).start(None));
            }
            Do::Export => {
                let name = format!("{}.{}", e.preset, keymap::EXT);
                let dlg = crate::filedlg::FileDlg::new(crate::filedlg::Mode::Save, "Export shortcuts", "shortcuts", Then::KeysExport);
                self.file_dialog(dlg.filter("Shortcuts", &[keymap::EXT]).name(&name).start(None));
            }
        }
    }

    /// Save as and Rename: the name typed is taken, unless it cannot be a preset's.
    fn keymap_named(&mut self) {
        let Some(e) = self.keymap_editor() else { return };
        let Some((rename, f)) = &e.naming else { return };
        let (rename, name) = (*rename, f.text.trim().to_string());
        if let Some(why) = refused(&name) {
            e.message = Some((why, true));
            return;
        }
        let old = e.preset.clone();
        match keymap::save(&name, &e.map) {
            Ok(()) => {
                e.preset = name;
                if rename {
                    if let Some(f) = keymap::file_of(&old) {
                        let _ = std::fs::remove_file(f);
                    }
                    if e.first == old {
                        e.first = e.preset.clone();
                    }
                } else {
                    e.start = e.map.clone();
                }
                (e.naming, e.focus, e.message) = (None, Focus::List, None);
            }
            Err(why) => e.message = Some((why, true)),
        }
    }

    pub fn keymap_import(&mut self, file: &Path) {
        let Some(e) = self.keymap_editor() else { return };
        let name = file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(why) = refused(&name) {
            e.message = Some((why, true));
            return;
        }
        let done = std::fs::read_to_string(file).map_err(|x| x.to_string()).and_then(|t| keymap::save(&name, &Map::parse(&t)));
        match done {
            Ok(()) => e.load(&name),
            Err(x) => e.message = Some((os_lang::tr!("Could not import the shortcuts: {}", x), true)),
        }
        self.invalidate();
    }

    pub fn keymap_export(&mut self, file: &Path) {
        let Some(e) = self.keymap_editor() else { return };
        e.message = Some(match std::fs::write(file, e.map.text()) {
            Ok(()) => (os_lang::tr!("Exported to {}", file.display()), false),
            Err(x) => (os_lang::tr!("Could not write {}: {}", file.display(), x), true),
        });
        self.invalidate();
    }

    pub fn keymap_wheel(&mut self, up: f32) {
        if let Some(e) = self.keymap_editor() {
            e.scroll -= up * 3.0 * ROW_H;
            e.clamp();
        }
        self.invalidate();
    }

    pub fn keymap_key(&mut self, key: &Key, ctrl: bool, alt: bool) {
        let (side, code) = (self.shift_side(), self.code);
        let Some(e) = self.keymap_editor() else { return };
        let esc = matches!(key, Key::Named(NamedKey::Escape));
        if e.menu.is_some() {
            if esc {
                e.menu = None;
            }
            return;
        }
        match e.focus {
            Focus::Capture => {
                let Some(i) = e.sel else { return };
                if esc {
                    e.focus = Focus::List;
                    return self.keymap_do(Do::Discard(i));
                }
                if matches!(key, Key::Named(NamedKey::Backspace)) && !ctrl && !alt && side == Shift::No {
                    return e.set(i, None);
                }
                // The side is kept only where it makes a difference.
                let sides = prefs::check(&prefs::DIFFERENTIATE_SHIFT) && !prefs::check(&prefs::IGNORE_SHIFT_SIDE);
                let side = if side == Shift::No || sides { side } else { Shift::Either };
                let Some(c) = Combo::pressed(key, code, ctrl, alt, side) else {
                    if matches!(key, Key::Named(NamedKey::Tab)) {
                        e.message = Some((os_lang::tr!("{} cannot be a shortcut", "Tab"), true));
                    }
                    return;
                };
                if matches!(c.to_string().as_str(), "F1" | "Alt+F4") {
                    e.message = Some((os_lang::tr!("{} cannot be a shortcut", c), true));
                    return;
                }
                e.set(i, Some(c));
            }
            Focus::Name => match key {
                Key::Named(NamedKey::Enter) => self.keymap_named(),
                _ if esc => (e.naming, e.focus, e.message) = (None, Focus::List, None),
                _ => typed(e.naming.as_mut().map(|n| &mut n.1), key, ctrl, alt),
            },
            Focus::Search | Focus::List => {
                let shifted = side != Shift::No;
                let own = match (key, e.sel) {
                    (Key::Character(c), Some(i)) if ctrl && shifted && !alt => {
                        let it = |n: usize| e.row_menu(i).into_iter().nth(n).filter(|it| it.on).and_then(|it| it.act);
                        match c.to_ascii_lowercase().as_str() {
                            "d" => it(1),
                            "a" => it(2),
                            "l" => it(3),
                            "r" => it(4),
                            _ => None,
                        }
                    }
                    (_, Some(i)) if esc && e.focus == Focus::List && e.edited(i) => Some(Do::Discard(i)),
                    _ => None,
                };
                if let Some(act) = own {
                    return self.keymap_do(act);
                }
                match key {
                    _ if esc => self.keymap_close(false),
                    Key::Named(k @ (NamedKey::ArrowUp | NamedKey::ArrowDown | NamedKey::PageUp | NamedKey::PageDown)) => {
                        let rows = e.rows();
                        let page = (e.list_h.get() / ROW_H).max(1.0) as usize;
                        let last = rows.len().saturating_sub(1);
                        let at = e.sel.and_then(|i| rows.iter().position(|&r| r == i));
                        let to = match (at, k) {
                            (None, _) => 0,
                            (Some(a), NamedKey::ArrowUp) => a.saturating_sub(1),
                            (Some(a), NamedKey::ArrowDown) => (a + 1).min(last),
                            (Some(a), NamedKey::PageUp) => a.saturating_sub(page),
                            (Some(a), _) => (a + page).min(last),
                        };
                        if let Some(&i) = rows.get(to) {
                            (e.sel, e.focus) = (Some(i), Focus::List);
                            e.reveal(i);
                        }
                    }
                    Key::Named(NamedKey::Enter) if e.focus == Focus::List && e.sel.is_some() => e.focus = Focus::Capture,
                    _ => {
                        // Typing anywhere searches.
                        if e.focus == Focus::List && !matches!(key, Key::Character(_)) {
                            return;
                        }
                        e.focus = Focus::Search;
                        typed(Some(&mut e.search), key, ctrl, alt);
                        e.scroll = 0.0;
                    }
                }
            }
        }
    }
}

fn typed(f: Option<&mut Field>, key: &Key, ctrl: bool, alt: bool) {
    let Some(f) = f else { return };
    if !f.key(key, ctrl, alt)
        && let Key::Character(c) = key
        && !ctrl
        && !alt
    {
        f.insert(c);
    }
}

/// Why `name` cannot be a new preset's.
fn refused(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some(os_lang::owned("Type a name for the preset"));
    }
    if crate::theme_library::clean_name(name).as_deref() != Some(name) {
        return Some(os_lang::owned("The name has characters a file name cannot have"));
    }
    let same = |o: &str| o.to_lowercase() == name.to_lowercase();
    if same(DEFAULT) || same(AUTO_SAVED) {
        return Some(os_lang::tr!("The name {} is reserved", name));
    }
    keymap::user_presets().iter().any(|p| same(p)).then(|| os_lang::tr!("There is a preset named {} already", name))
}

/// Where the window's parts sit.
pub struct Layout {
    pub cats: Rect,
    pub search: Rect,
    pub only: Rect,
    pub options: Rect,
    pub list: Rect,
    pub message: Rect,
    pub preset: Rect,
    pub buttons_y: f32,
}

pub fn layout(r: Rect) -> Layout {
    let (top, bottom) = (r.y + 34.0, r.bottom() - 76.0);
    let cats = Rect::span(r.x + 10.0, r.x + 160.0, top, bottom);
    let x = cats.right() + 8.0;
    let options = Rect::new(r.right() - 10.0 - 90.0, top, 90.0, 24.0);
    let only = Rect::new(options.x - 8.0 - 156.0, top, 156.0, 24.0);
    Layout {
        cats,
        search: Rect::span(x, only.x - 8.0, top, top + 24.0),
        only,
        options,
        list: Rect::span(x, r.right() - 10.0, top + 30.0, bottom),
        message: Rect::new(r.x + 12.0, bottom + 6.0, r.w - 24.0, 24.0),
        preset: Rect::new(r.x + 10.0, r.bottom() - 38.0, 220.0, 28.0),
        buttons_y: r.bottom() - 39.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::Cat;

    fn act(cat: Cat, name: &str) -> usize {
        ACTIONS.iter().position(|a| a.cat == cat && a.name == name).unwrap()
    }

    fn ed(app: &mut App) -> &mut Editor {
        app.keymap_editor().expect("the window is open")
    }

    fn press(app: &mut App, c: &str, ctrl: bool) {
        app.key(&Key::Character(c.into()), ctrl, false);
    }

    /// A shortcut is taken from the keyboard; a conflict is told and keeps the window open until it is resolved; the
    /// change goes to Auto saved, and Apply puts it in use.
    #[test]
    fn a_conflict_keeps_the_window_open() {
        let dir = std::env::temp_dir().join(format!("lemon-keys-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::user_dir::THEME_DIR.with(|d| *d.borrow_mut() = Some(dir.clone()));
        let mut app = App::new(None);
        app.open_keymap();
        let metronome = act(Cat::Global, "Metronome");
        app.keymap_click(KHit::Shortcut(metronome), false);
        assert_eq!(ed(&mut app).focus, Focus::List, "selected first");
        app.keymap_click(KHit::Shortcut(metronome), false);
        press(&mut app, "s", true);
        assert!(ed(&mut app).message.as_ref().unwrap().0.contains("Save"));
        app.keymap_click(KHit::Apply, false);
        app.key(&Key::Named(NamedKey::Escape), false, false);
        assert!(app.keymap_editor().is_some(), "neither Apply nor Esc closes it");
        assert_eq!(ed(&mut app).map, Map::default(), "Esc on the action took its change back");
        // Again, solved by giving Save another shortcut.
        let save = act(Cat::Global, "Save");
        app.keymap_click(KHit::Shortcut(metronome), false);
        press(&mut app, "s", true);
        ed(&mut app).only_conflicts = true;
        assert_eq!(ed(&mut app).rows(), [metronome, save]);
        app.keymap_click(KHit::Shortcut(save), false);
        app.keymap_click(KHit::Shortcut(save), false);
        app.key(&Key::Named(NamedKey::Backspace), false, false);
        let e = ed(&mut app);
        assert_eq!((e.map.get(save), e.rows().len()), (None, 0));
        assert_eq!(ed(&mut app).preset, AUTO_SAVED);
        assert_eq!(*keymap::now().1, Map::default(), "not in use yet");
        app.keymap_click(KHit::Apply, false);
        assert!(app.keymap_editor().is_none() && app.state.settings.open);
        assert_eq!((keymap::now().0.as_str(), keymap::now().1.get(metronome).unwrap().to_string()), (AUTO_SAVED, "Ctrl+S".into()));

        // A preset of its own; a change to it is taken back when the window is closed by Esc.
        app.open_keymap();
        app.keymap_do(Do::SaveAs);
        for (name, ok) in [("auto SAVED", false), ("a/b", false), ("Mine", true)] {
            ed(&mut app).naming.as_mut().unwrap().1.set(name);
            app.key(&Key::Named(NamedKey::Enter), false, false);
            assert_eq!(ed(&mut app).naming.is_none(), ok, "{name}");
        }
        app.keymap_click(KHit::Apply, false);
        app.open_keymap();
        assert_eq!(ed(&mut app).preset, "Mine");
        app.keymap_do(Do::Restore(save));
        assert!(ed(&mut app).message.is_some(), "Ctrl+S is the metronome's");
        app.keymap_do(Do::Restore(metronome));
        assert_eq!(keymap::load("Mine"), Some(Map::default()), "written at once");
        ed(&mut app).sel = None;
        app.key(&Key::Named(NamedKey::Escape), false, false);
        assert!(app.keymap_editor().is_none());
        assert_eq!(keymap::now().1.get(save), None);
        assert_eq!(keymap::load("Mine").unwrap().get(save), None);

        // Exported, imported under another name, deleted.
        let file = dir.join("Other.lemonkeys");
        app.open_keymap();
        app.keymap_export(&file);
        app.keymap_import(&file);
        let e = ed(&mut app);
        assert_eq!((e.preset.as_str(), e.map.get(save)), ("Other", None));
        app.keymap_import(&file);
        assert!(ed(&mut app).message.as_ref().unwrap().1, "never over an existing one");
        app.keymap_do(Do::Delete);
        assert_eq!((ed(&mut app).preset.as_str(), keymap::user_presets()), (DEFAULT, vec![AUTO_SAVED.to_string(), "Mine".into()]));
        if let Ok(mut c) = os_ui::Canvas::new(1280, 720, 1.0) {
            let mut shot = |app: &mut App, name: &str| {
                app.paint(&mut c, None);
                if let Ok(dir) = std::env::var("KEYS_SHOTS") {
                    let mut px = vec![0u32; 1280 * 720];
                    c.copy_to_xrgb(&mut px);
                    std::fs::write(Path::new(&dir).join(name), px.iter().flat_map(|p| p.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
                }
            };
            app.keymap_do(Do::Load("Mine".into()));
            app.keymap_do(Do::Restore(save));
            shot(&mut app, "conflict.raw");
            app.keymap_do(Do::Restore(metronome));
            app.mouse = (300.0, 400.0);
            app.keymap_click(KHit::Preset, false);
            shot(&mut app, "presets.raw");
        }
        keymap::activate(DEFAULT, Map::default());
        crate::user_dir::THEME_DIR.with(|d| *d.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
