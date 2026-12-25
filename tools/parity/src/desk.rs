// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Uses the app the way a person does, without a window: keys, clicks, drags and the wheel on what the frame shows. A
//! check of a window's behaviour does the documented action here and looks at the project afterwards.

use os_app::app::{Action, App, Hit, Win};
use os_app::keys::{Key, KeyCode, NamedKey};
use os_model::{Clip, Note, Project};
use os_ui::Rect;

use crate::lab::{Lab, project_file};

const FRAME: (u32, u32) = (1920, 1080);

pub struct Desk {
    pub app: App,
    canvas: os_ui::Canvas,
}

/// The mouse buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

impl Desk {
    /// Opens `project` from a file, as File > Open does, with the built-in plugins alone. The typing keyboard is off, so
    /// that letters are shortcuts.
    pub fn open(lab: &Lab, project: &Project) -> Result<Desk, String> {
        os_app::transport::headless();
        // The choices the last check made go. Never a user's own: only the folder `own_settings` gave this program.
        let settings = std::env::var_os("OPENSTUDIO_USER_DIR").ok_or("no settings folder of its own (own_settings)")?;
        let _ = std::fs::remove_dir_all(settings);
        os_app::settings_file::store().clear();
        let path = lab.file("desk.flp", &project_file(project)?)?;
        let mut app = App::new(None);
        app.state.session.plugins = os_app::plugins::Plugins::default();
        app.state.session.plugins.available = os_app::plugins::builtin();
        app.state.session.plugins.effects = os_app::plugins::builtin_effects();
        app.state.plugdb.rebuild(&app.state.session.plugins);
        app.open(path.into());
        if app.typing_on() {
            app.toggle_typing();
        }
        let canvas = os_ui::Canvas::new(FRAME.0, FRAME.1, 1.0)?;
        let mut desk = Desk { app, canvas };
        let start = std::time::Instant::now();
        while desk.app.loading() {
            if start.elapsed().as_secs() > 60 {
                return Err("the project does not finish loading".into());
            }
            desk.app.tick();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        desk.settle();
        Ok(desk)
    }

    /// A few turns of the app's loop, then a whole frame, so that what is clicked next is where it is shown.
    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.app.tick();
        }
        self.app.invalidate();
        self.app.paint(&mut self.canvas, None);
    }

    pub fn project(&self) -> &Project {
        &self.app.state.session.project
    }

    /// The notes of the pattern in front, by time, channel and key.
    pub fn notes(&self) -> Vec<Note> {
        let shown = self.app.state.pattern();
        let mut notes = self.project().patterns.iter().find(|p| p.number == shown).map(|p| p.notes.to_vec()).unwrap_or_default();
        notes.sort_by_key(|n| (n.position, n.channel, n.key));
        notes
    }

    /// The playlist's clips, by time and track.
    pub fn clips(&self) -> Vec<Clip> {
        let mut clips = self.project().arrangement().map(|a| a.clips.to_vec()).unwrap_or_default();
        clips.sort_by_key(|c| (c.position, c.track));
        clips
    }

    /// Shows a window and puts it in front.
    pub fn focus(&mut self, win: Win) {
        if self.app.state.z.last() != Some(&win) {
            if self.app.state.shown(win) {
                self.app.act(Action::ToggleWin(win));
            }
            if !self.app.state.shown(win) {
                self.app.act(Action::ToggleWin(win));
            }
        }
        self.settle();
    }

    /// Whether a window is open.
    pub fn shown(&self, win: Win) -> bool {
        self.app.state.shown(win)
    }

    /// Presses and releases a key, written as the manual's list of shortcuts does: `Ctrl+Shift+Left`, `Num +`, `F4`.
    pub fn key(&mut self, name: &str) -> Result<(), String> {
        let mut rest = name;
        let (mut ctrl, mut alt, mut shift) = (false, false, false);
        while let Some((modifier, r)) = rest.split_once('+').filter(|(m, r)| !r.is_empty() && !m.ends_with(' ')) {
            match modifier {
                "Ctrl" => ctrl = true,
                "Alt" => alt = true,
                "Shift" => shift = true,
                m => return Err(format!("no modifier key {m}")),
            }
            rest = r;
        }
        let (code, key) = key_of(rest).ok_or_else(|| format!("no key {rest}"))?;
        let key = match key {
            Key::Character(c) if shift && c.chars().all(char::is_alphabetic) => Key::Character(c.to_uppercase()),
            k => k,
        };
        let app = &mut self.app;
        (app.ctrl, app.alt, app.shift) = (ctrl, alt, shift);
        if !app.typing_key(code, true, ctrl, alt) {
            app.code = Some(code);
            app.key(&key, ctrl, alt);
            app.code = None;
        }
        app.typing_key(code, false, ctrl, alt);
        (app.ctrl, app.alt, app.shift) = (false, false, false);
        self.settle();
        Ok(())
    }

    pub fn keys(&mut self, names: &[&str]) -> Result<(), String> {
        names.iter().try_for_each(|k| self.key(k))
    }

    /// Where the frame shows a control, the topmost first.
    pub fn find(&self, wanted: impl Fn(&Action) -> bool) -> Result<Rect, String> {
        let hit: Option<&Hit> = self.app.hits.iter().rev().find(|h| wanted(&h.action));
        hit.map(|h| h.rect).ok_or_else(|| "the control is not shown".into())
    }

    /// Clicks a control in its middle, with modifier keys (`"Ctrl+Shift"`, `""`).
    pub fn click(&mut self, button: Button, held: &str, wanted: impl Fn(&Action) -> bool) -> Result<(), String> {
        let r = self.find(&wanted)?;
        let at = (r.cx(), r.cy());
        match self.app.hits.iter().rev().find(|h| h.rect.contains(at.0, at.1)) {
            Some(top) if !wanted(&top.action) => return Err(format!("the control is under {:?}", top.action)),
            _ => {}
        }
        self.click_at(button, held, at);
        Ok(())
    }

    pub fn click_at(&mut self, button: Button, held: &str, at: (f32, f32)) {
        self.drag(button, held, at, at);
    }

    /// Presses at one point, moves to another in steps and lets go.
    pub fn drag(&mut self, button: Button, held: &str, from: (f32, f32), to: (f32, f32)) {
        let has = |m: &str| held.split('+').any(|h| h == m);
        let app = &mut self.app;
        (app.ctrl, app.alt, app.shift, app.rshift) = (has("Ctrl"), has("Alt"), has("Shift") || has("RShift"), has("RShift"));
        (app.ralt, app.v_held) = (has("RAlt"), has("V"));
        app.alt |= app.ralt;
        app.mouse_move(from.0, from.1);
        match button {
            Button::Left => app.mouse_down(),
            Button::Right => app.mouse_down_right(),
        }
        if from != to {
            for i in 1..=8 {
                let t = i as f32 / 8.0;
                app.mouse_move(from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            }
        }
        app.right_down = false;
        app.mouse_up();
        (app.ctrl, app.alt, app.shift, app.rshift) = (false, false, false, false);
        (app.ralt, app.v_held) = (false, false);
        self.settle();
    }

    /// Turns the wheel over a point; `notches` up is positive.
    pub fn wheel(&mut self, held: &str, at: (f32, f32), notches: f32) {
        let has = |m: &str| held.split('+').any(|h| h == m);
        let app = &mut self.app;
        app.mouse_move(at.0, at.1);
        (app.ctrl, app.alt, app.shift) = (has("Ctrl"), has("Alt"), has("Shift"));
        app.wheel(0.0, notches, has("Shift"), has("Ctrl"));
        (app.ctrl, app.alt, app.shift) = (false, false, false);
        self.settle();
    }

    /// Picks an entry of the open context menu by its label, and the submenus on the way (`"Sort by > Name"`).
    pub fn choose(&mut self, path: &str) -> Result<(), String> {
        let popup = self.app.state.playlist.popup.take().ok_or("no menu is open")?;
        let mut items = &popup.items;
        let mut labels = path.split(" > ").peekable();
        while let Some(label) = labels.next() {
            let item = items.iter().find(|i| i.label == label && !i.head).ok_or_else(|| {
                let there: Vec<&str> = items.iter().map(|i| &*i.label).filter(|l| !l.is_empty()).collect();
                format!("no menu entry \"{label}\" among {}", there.join(", "))
            })?;
            if !item.enabled {
                return Err(format!("the menu entry \"{label}\" is greyed out"));
            }
            if labels.peek().is_some() {
                items = &item.children;
                continue;
            }
            if let Some(m) = os_app::playlist::run(&mut self.app, item.cmd.clone()) {
                self.app.state.message = Some(m);
            }
        }
        self.settle();
        Ok(())
    }

    /// Types a text into the box that is open, in place of what is in it, and accepts it.
    pub fn enter(&mut self, text: &str) -> Result<(), String> {
        if let Some(edit) = &mut self.app.state.playlist.edit {
            edit.text.clear();
        }
        for c in text.chars() {
            let key = if c == ' ' { Key::Named(NamedKey::Space) } else { Key::Character(c.to_string()) };
            self.app.key(&key, false, false);
        }
        self.key("Enter")
    }

    /// The labels of the open context menu, its submenus after their entry.
    pub fn menu(&self) -> Vec<String> {
        fn add(items: &[os_app::playlist::PItem], out: &mut Vec<String>) {
            for i in items {
                out.push(i.label.to_string());
                add(&i.children, out);
            }
        }
        let mut out = Vec::new();
        if let Some(p) = &self.app.state.playlist.popup {
            add(&p.items, &mut out);
        }
        out
    }
}

fn key_of(name: &str) -> Option<(KeyCode, Key)> {
    use KeyCode as C;
    const LETTERS: [KeyCode; 26] = [
        C::KeyA, C::KeyB, C::KeyC, C::KeyD, C::KeyE, C::KeyF, C::KeyG, C::KeyH, C::KeyI, C::KeyJ, C::KeyK, C::KeyL, C::KeyM, C::KeyN,
        C::KeyO, C::KeyP, C::KeyQ, C::KeyR, C::KeyS, C::KeyT, C::KeyU, C::KeyV, C::KeyW, C::KeyX, C::KeyY, C::KeyZ,
    ];
    const DIGITS: [KeyCode; 10] =
        [C::Digit0, C::Digit1, C::Digit2, C::Digit3, C::Digit4, C::Digit5, C::Digit6, C::Digit7, C::Digit8, C::Digit9];
    const PAD: [KeyCode; 10] =
        [C::Numpad0, C::Numpad1, C::Numpad2, C::Numpad3, C::Numpad4, C::Numpad5, C::Numpad6, C::Numpad7, C::Numpad8, C::Numpad9];
    const NAMED: [(&str, KeyCode, NamedKey); 28] = [
        ("Space", C::Space, NamedKey::Space), ("Enter", C::Enter, NamedKey::Enter), ("Tab", C::Tab, NamedKey::Tab),
        ("Esc", C::Escape, NamedKey::Escape), ("Backspace", C::Backspace, NamedKey::Backspace), ("Ins", C::Insert, NamedKey::Insert),
        ("Del", C::Delete, NamedKey::Delete), ("Home", C::Home, NamedKey::Home), ("End", C::End, NamedKey::End),
        ("PgUp", C::PageUp, NamedKey::PageUp), ("PgDn", C::PageDown, NamedKey::PageDown), ("Up", C::ArrowUp, NamedKey::ArrowUp),
        ("Down", C::ArrowDown, NamedKey::ArrowDown), ("Left", C::ArrowLeft, NamedKey::ArrowLeft),
        ("Right", C::ArrowRight, NamedKey::ArrowRight), ("F1", C::F1, NamedKey::F1), ("F2", C::F2, NamedKey::F2),
        ("F3", C::F3, NamedKey::F3), ("F4", C::F4, NamedKey::F4), ("F5", C::F5, NamedKey::F5), ("F6", C::F6, NamedKey::F6),
        ("F7", C::F7, NamedKey::F7), ("F8", C::F8, NamedKey::F8), ("F9", C::F9, NamedKey::F9), ("F10", C::F10, NamedKey::F10),
        ("F11", C::F11, NamedKey::F11), ("F12", C::F12, NamedKey::F12), ("Num Enter", C::NumpadEnter, NamedKey::Enter),
    ];
    if let Some(&(_, code, key)) = NAMED.iter().find(|(n, ..)| *n == name) {
        return Some((code, Key::Named(key)));
    }
    let typed = |c: &str| Key::Character(c.to_string());
    if let Some(pad) = name.strip_prefix("Num ") {
        let code = match pad {
            "+" => C::NumpadAdd,
            "-" => C::NumpadSubtract,
            "*" => C::NumpadMultiply,
            "/" => C::NumpadDivide,
            d => *PAD.get(d.parse::<usize>().ok()?)?,
        };
        return Some((code, typed(pad)));
    }
    let c = name.chars().next().filter(|_| name.chars().count() == 1)?;
    if let Some(d) = c.to_digit(10) {
        return Some((DIGITS[d as usize], typed(name)));
    }
    let i = (c.to_ascii_lowercase() as usize).checked_sub('a' as usize)?;
    Some((*LETTERS.get(i)?, typed(&name.to_lowercase())))
}
