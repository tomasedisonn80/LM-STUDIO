// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The keyboard shortcuts as the user has them: every action with a shortcut (`ACTIONS`), the changed ones (`Map`), the
//! presets they are kept in, and the step in front of `App::key` that applies them (`App::remap`).
//!
//! The windows' own key code names each action by its default shortcut. A changed shortcut is therefore turned into the
//! default one of its action before the key goes on, and only the window the action belongs to gets it
//! (`App::key_to`); a default shortcut whose action has been given another does nothing. With nothing changed, keys go
//! on as they are. `crate::keymap_ui` is the editor.

use crate::app::{App, State, Win};
use crate::keys::{Key, KeyCode, NamedKey};
use crate::prefs;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

/// Where an action works. Two actions of one category cannot share a shortcut; a window's come before the global ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cat {
    Global,
    Rack,
    PianoRoll,
    Playlist,
    Mixer,
    Events,
}

impl Cat {
    pub const ALL: [Cat; 6] = [Cat::Global, Cat::Rack, Cat::PianoRoll, Cat::Playlist, Cat::Mixer, Cat::Events];

    pub fn name(self) -> &'static str {
        match self {
            Cat::Global => "Global",
            Cat::Rack => "Instrument rack",
            Cat::PianoRoll => "Piano roll",
            Cat::Playlist => "Arranger",
            Cat::Mixer => "Mixer",
            Cat::Events => "Event editor",
        }
    }
}

/// Which Shift key a shortcut takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shift {
    No,
    Either,
    Left,
    Right,
}

/// A key with its modifiers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: Shift,
    /// As menus write it: "A", "7", "F5", "Del", "Up".
    pub key: String,
}

/// The named keys a shortcut can have, as menus write them.
const NAMED: [(NamedKey, &str); 25] = [
    (NamedKey::Space, "Space"), (NamedKey::Enter, "Enter"), (NamedKey::Backspace, "Backspace"), (NamedKey::Insert, "Ins"),
    (NamedKey::Delete, "Del"), (NamedKey::Home, "Home"), (NamedKey::End, "End"), (NamedKey::PageUp, "PgUp"),
    (NamedKey::PageDown, "PgDn"), (NamedKey::ArrowUp, "Up"), (NamedKey::ArrowDown, "Down"), (NamedKey::ArrowLeft, "Left"),
    (NamedKey::ArrowRight, "Right"), (NamedKey::F1, "F1"), (NamedKey::F2, "F2"), (NamedKey::F3, "F3"), (NamedKey::F4, "F4"),
    (NamedKey::F5, "F5"), (NamedKey::F6, "F6"), (NamedKey::F7, "F7"), (NamedKey::F8, "F8"), (NamedKey::F9, "F9"),
    (NamedKey::F10, "F10"), (NamedKey::F11, "F11"), (NamedKey::F12, "F12"),
];

const DIGITS: [KeyCode; 10] = [
    KeyCode::Digit0, KeyCode::Digit1, KeyCode::Digit2, KeyCode::Digit3, KeyCode::Digit4, KeyCode::Digit5, KeyCode::Digit6,
    KeyCode::Digit7, KeyCode::Digit8, KeyCode::Digit9,
];

impl Combo {
    /// "Shift+Ctrl+S", "Left Shift+A", "Ctrl++", in any order of modifiers.
    pub fn parse(s: &str) -> Option<Combo> {
        let mut c = Combo { ctrl: false, alt: false, shift: Shift::No, key: String::new() };
        let mut rest = s.trim();
        loop {
            let Some((m, r)) = rest.split_once('+').filter(|(m, r)| !m.is_empty() && !r.is_empty()) else { break };
            match m.trim().to_ascii_lowercase().as_str() {
                "ctrl" => c.ctrl = true,
                "alt" => c.alt = true,
                "shift" => c.shift = Shift::Either,
                "left shift" => c.shift = Shift::Left,
                "right shift" => c.shift = Shift::Right,
                _ => return None,
            }
            rest = r.trim();
        }
        c.key = match NAMED.iter().find(|(_, n)| n.eq_ignore_ascii_case(rest)) {
            Some((_, n)) => (*n).to_string(),
            None if rest.chars().count() == 1 && !rest.contains(char::is_whitespace) => rest.to_uppercase(),
            None => return None,
        };
        Some(c)
    }

    /// The combination pressed. A digit goes by its key, since layouts type other characters with Shift. `None` for a
    /// modifier alone and for keys that cannot be in a shortcut.
    pub fn pressed(key: &Key, code: Option<KeyCode>, ctrl: bool, alt: bool, shift: Shift) -> Option<Combo> {
        let digit = code.and_then(|c| DIGITS.iter().position(|&d| d == c));
        let key = match (digit, key) {
            (Some(d), Key::Character(_)) => d.to_string(),
            (_, Key::Named(n)) => NAMED.iter().find(|(k, _)| k == n)?.1.to_string(),
            (_, Key::Character(c)) if c.trim() == c && !c.is_empty() => c.to_uppercase(),
            _ => return None,
        };
        Some(Combo { ctrl, alt, shift, key })
    }

    fn to_key(&self) -> Key {
        match NAMED.iter().find(|(_, n)| *n == self.key) {
            Some((k, _)) => Key::Named(*k),
            None => Key::Character(self.key.to_lowercase()),
        }
    }

    /// Whether pressing `p` (whose Shift is a side, or either when the side is not known) is this shortcut.
    fn takes(&self, p: &Combo) -> bool {
        let shift = match (self.shift, p.shift) {
            (Shift::No, s) => s == Shift::No,
            (_, Shift::No) => false,
            (Shift::Either, _) | (_, Shift::Either) => true,
            (a, b) => a == b,
        };
        shift && (self.ctrl, self.alt, &self.key) == (p.ctrl, p.alt, &p.key)
    }

    /// Whether the two cannot be in one category. `sides`: the left and the right Shift key count as different.
    pub fn clashes(&self, o: &Combo, sides: bool) -> bool {
        if sides {
            return self.takes(o);
        }
        let any = |c: &Combo| Combo { shift: if c.shift == Shift::No { Shift::No } else { Shift::Either }, ..c.clone() };
        any(self) == any(o)
    }
}

impl std::fmt::Display for Combo {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self.shift {
            Shift::No => "",
            Shift::Either => "Shift+",
            Shift::Left => "Left Shift+",
            Shift::Right => "Right Shift+",
        })?;
        write!(f, "{}{}{}", if self.ctrl { "Ctrl+" } else { "" }, if self.alt { "Alt+" } else { "" }, self.key)
    }
}

pub struct Act {
    pub cat: Cat,
    pub name: &'static str,
    default: &'static str,
}

const fn a(cat: Cat, name: &'static str, default: &'static str) -> Act {
    Act { cat, name, default }
}

/// Every action with a shortcut of its own, and that shortcut. The windows' key code answers these defaults
/// (`App::key`, `rack::key`, `piano_tools::key`, `playlist::key`, `mixer::key`, `App::events_key`).
pub const ACTIONS: &[Act] = &[
    a(Cat::Global, "Play / stop", "Space"),
    a(Cat::Global, "Play / pause", "Ctrl+Space"),
    a(Cat::Global, "Maximize or restore the arranger", "Enter"),
    a(Cat::Global, "Help index", "F1"),
    a(Cat::Global, "Snap on / off", "Backspace"),
    a(Cat::Global, "Record", "R"),
    a(Cat::Global, "Switch pattern / song mode", "L"),
    a(Cat::Global, "Stop sound", "Ctrl+H"),
    a(Cat::Global, "Metronome", "Ctrl+M"),
    a(Cat::Global, "Wait for input to start playing", "Ctrl+I"),
    a(Cat::Global, "Count-in before recording", "Ctrl+P"),
    a(Cat::Global, "Blend notes while recording", "Ctrl+B"),
    a(Cat::Global, "Step editing", "Ctrl+E"),
    a(Cat::Global, "Computer MIDI keyboard", "Ctrl+T"),
    a(Cat::Global, "Multilink to controllers", "Ctrl+J"),
    a(Cat::Global, "Enable groups", "Shift+Alt+G"),
    a(Cat::Global, "Undo", "Ctrl+Z"),
    a(Cat::Global, "Step back in history", "Ctrl+Alt+Z"),
    a(Cat::Global, "Redo", "Shift+Ctrl+Z"),
    a(Cat::Global, "Open...", "Ctrl+O"),
    a(Cat::Global, "Save", "Ctrl+S"),
    a(Cat::Global, "Save as...", "Shift+Ctrl+S"),
    a(Cat::Global, "Save new version", "Ctrl+N"),
    a(Cat::Global, "Export audio...", "Ctrl+R"),
    a(Cat::Global, "Export MP3...", "Shift+Ctrl+R"),
    a(Cat::Global, "Export MIDI...", "Shift+Ctrl+M"),
    a(Cat::Global, "Recent project 1", "Alt+1"),
    a(Cat::Global, "Recent project 2", "Alt+2"),
    a(Cat::Global, "Recent project 3", "Alt+3"),
    a(Cat::Global, "Recent project 4", "Alt+4"),
    a(Cat::Global, "Recent project 5", "Alt+5"),
    a(Cat::Global, "Recent project 6", "Alt+6"),
    a(Cat::Global, "Recent project 7", "Alt+7"),
    a(Cat::Global, "Recent project 8", "Alt+8"),
    a(Cat::Global, "Recent project 9", "Alt+9"),
    a(Cat::Global, "Recent project 10", "Alt+0"),
    a(Cat::Global, "New empty pattern...", "Shift+F4"),
    a(Cat::Global, "Next empty pattern...", "F4"),
    a(Cat::Global, "Next empty pattern (unnamed)", "Ctrl+F4"),
    a(Cat::Global, "Rename and colour pattern...", "F2"),
    a(Cat::Global, "Open pattern in project browser", "Shift+Ctrl+P"),
    a(Cat::Global, "Insert pattern", "Shift+Ctrl+Ins"),
    a(Cat::Global, "Clone pattern", "Shift+Ctrl+C"),
    a(Cat::Global, "Delete pattern", "Shift+Ctrl+Del"),
    a(Cat::Global, "Move pattern up", "Shift+Ctrl+Up"),
    a(Cat::Global, "Move pattern down", "Shift+Ctrl+Down"),
    a(Cat::Global, "Arranger", "F5"),
    a(Cat::Global, "Instrument rack", "F6"),
    a(Cat::Global, "Piano roll", "F7"),
    a(Cat::Global, "Mixer", "F9"),
    a(Cat::Global, "Tap tempo", "Ctrl+F5"),
    a(Cat::Global, "Touch controller", "Alt+F7"),
    a(Cat::Global, "Toggle browser", "Alt+F8"),
    a(Cat::Global, "Toggle plugin picker", "F8"),
    a(Cat::Global, "Toggle project picker", "Ctrl+F8"),
    a(Cat::Global, "Show plugin library", "Shift+F8"),
    a(Cat::Global, "MIDI settings", "F10"),
    a(Cat::Global, "Project info", "F11"),
    a(Cat::Global, "Hide toolbars", "Ctrl+F11"),
    a(Cat::Global, "Close all windows", "F12"),
    a(Cat::Global, "Close all plugin windows", "Alt+F12"),
    a(Cat::Global, "Close all unfocused windows", "Ctrl+F12"),
    a(Cat::Global, "Align all channel editors", "Shift+F12"),
    a(Cat::Global, "Realign windows", "Shift+Ctrl+H"),
    a(Cat::Global, "Browser find...", "Ctrl+F"),
    a(Cat::Rack, "Select previous channel", "Up"),
    a(Cat::Rack, "Select next channel", "Down"),
    a(Cat::Rack, "Move selected up", "Alt+Up"),
    a(Cat::Rack, "Move selected down", "Alt+Down"),
    a(Cat::Rack, "Shift steps left", "Shift+Ctrl+Left"),
    a(Cat::Rack, "Shift steps right", "Shift+Ctrl+Right"),
    a(Cat::Rack, "Previous channel group", "PgUp"),
    a(Cat::Rack, "Next channel group", "PgDn"),
    a(Cat::Rack, "Go to the arranger", "Ctrl+Enter"),
    a(Cat::Rack, "Delete selected...", "Alt+Del"),
    a(Cat::Rack, "Color selected with a gradient", "Shift+Alt+C"),
    a(Cat::Rack, "Color selected at random", "Ctrl+Alt+C"),
    a(Cat::Rack, "Clone selected", "Alt+C"),
    a(Cat::Rack, "Group selected...", "Alt+G"),
    a(Cat::Rack, "Zip selected", "Alt+Z"),
    a(Cat::Rack, "Unzip all", "Alt+U"),
    a(Cat::Rack, "Show in mixer", "Alt+M"),
    a(Cat::Rack, "Route selected to free mixer tracks", "Ctrl+L"),
    a(Cat::Rack, "Restretch to project tempo", "Ctrl+Alt+R"),
    a(Cat::Rack, "Cut", "Ctrl+X"),
    a(Cat::Rack, "Copy", "Ctrl+C"),
    a(Cat::Rack, "Paste", "Ctrl+V"),
    a(Cat::Rack, "Graph editor", "Ctrl+K"),
    a(Cat::Rack, "Mute channel 1", "1"),
    a(Cat::Rack, "Mute channel 2", "2"),
    a(Cat::Rack, "Mute channel 3", "3"),
    a(Cat::Rack, "Mute channel 4", "4"),
    a(Cat::Rack, "Mute channel 5", "5"),
    a(Cat::Rack, "Mute channel 6", "6"),
    a(Cat::Rack, "Mute channel 7", "7"),
    a(Cat::Rack, "Mute channel 8", "8"),
    a(Cat::Rack, "Mute channel 9", "9"),
    a(Cat::Rack, "Mute channel 10", "0"),
    a(Cat::Rack, "Solo channel 1", "Ctrl+1"),
    a(Cat::Rack, "Solo channel 2", "Ctrl+2"),
    a(Cat::Rack, "Solo channel 3", "Ctrl+3"),
    a(Cat::Rack, "Solo channel 4", "Ctrl+4"),
    a(Cat::Rack, "Solo channel 5", "Ctrl+5"),
    a(Cat::Rack, "Solo channel 6", "Ctrl+6"),
    a(Cat::Rack, "Solo channel 7", "Ctrl+7"),
    a(Cat::Rack, "Solo channel 8", "Ctrl+8"),
    a(Cat::Rack, "Solo channel 9", "Ctrl+9"),
    a(Cat::Rack, "Solo channel 10", "Ctrl+0"),
    a(Cat::PianoRoll, "Draw tool", "P"),
    a(Cat::PianoRoll, "Paint tool", "B"),
    a(Cat::PianoRoll, "Delete tool", "D"),
    a(Cat::PianoRoll, "Mute tool", "T"),
    a(Cat::PianoRoll, "Slice tool", "C"),
    a(Cat::PianoRoll, "Select tool", "E"),
    a(Cat::PianoRoll, "Zoom tool", "Z"),
    a(Cat::PianoRoll, "Playback tool", "Y"),
    a(Cat::PianoRoll, "Slide notes", "S"),
    a(Cat::PianoRoll, "Portamento notes", "O"),
    a(Cat::PianoRoll, "Copy", "Ctrl+C"),
    a(Cat::PianoRoll, "Cut", "Ctrl+X"),
    a(Cat::PianoRoll, "Paste", "Ctrl+V"),
    a(Cat::PianoRoll, "Paste from MIDI clipboard", "Shift+Ctrl+V"),
    a(Cat::PianoRoll, "Delete notes", "Del"),
    a(Cat::PianoRoll, "Duplicate", "Ctrl+B"),
    a(Cat::PianoRoll, "Select all", "Ctrl+A"),
    a(Cat::PianoRoll, "Deselect", "Ctrl+D"),
    a(Cat::PianoRoll, "Invert selection", "Shift+I"),
    a(Cat::PianoRoll, "Select one at random", "Shift+R"),
    a(Cat::PianoRoll, "Select half at random", "Shift+M"),
    a(Cat::PianoRoll, "Select by color", "Shift+C"),
    a(Cat::PianoRoll, "Select off-beat notes", "Shift+O"),
    a(Cat::PianoRoll, "Select time around selection", "Ctrl+Enter"),
    a(Cat::PianoRoll, "Quantize", "Ctrl+Q"),
    a(Cat::PianoRoll, "Quantize start times", "Shift+Q"),
    a(Cat::PianoRoll, "Quantize...", "Alt+Q"),
    a(Cat::PianoRoll, "Quick legato", "Ctrl+L"),
    a(Cat::PianoRoll, "Quick chop", "Ctrl+U"),
    a(Cat::PianoRoll, "Chop...", "Alt+U"),
    a(Cat::PianoRoll, "Glue", "Ctrl+G"),
    a(Cat::PianoRoll, "Strum...", "Alt+S"),
    a(Cat::PianoRoll, "Arpeggiate...", "Alt+A"),
    a(Cat::PianoRoll, "Flam...", "Alt+F"),
    a(Cat::PianoRoll, "Claw machine...", "Alt+W"),
    a(Cat::PianoRoll, "Limit...", "Alt+K"),
    a(Cat::PianoRoll, "Flip...", "Alt+Y"),
    a(Cat::PianoRoll, "Scale levels...", "Alt+X"),
    a(Cat::PianoRoll, "LFO...", "Alt+O"),
    a(Cat::PianoRoll, "Randomize...", "Alt+R"),
    a(Cat::PianoRoll, "Riff machine...", "Alt+E"),
    a(Cat::PianoRoll, "Paint drum hits tool", "N"),
    a(Cat::PianoRoll, "Color selected notes", "Alt+C"),
    a(Cat::PianoRoll, "Articulate...", "Alt+L"),
    a(Cat::PianoRoll, "Chord progression...", "Alt+P"),
    a(Cat::PianoRoll, "Import MIDI file...", "Ctrl+M"),
    a(Cat::PianoRoll, "Export as MIDI file...", "Shift+Ctrl+M"),
    a(Cat::PianoRoll, "Run last script again", "Ctrl+Alt+Y"),
    a(Cat::PianoRoll, "Event panel", "Shift+Enter"),
    a(Cat::PianoRoll, "Center on the playhead", "Shift+0"),
    a(Cat::PianoRoll, "Quick zoom 1", "Shift+1"),
    a(Cat::PianoRoll, "Quick zoom 2", "Shift+2"),
    a(Cat::PianoRoll, "Quick zoom 3", "Shift+3"),
    a(Cat::PianoRoll, "Zoom out far", "Shift+4"),
    a(Cat::PianoRoll, "Zoom on time selection", "Shift+5"),
    a(Cat::PianoRoll, "Zoom to fit the notes", "Shift+6"),
    a(Cat::PianoRoll, "Discard lengths", "Shift+D"),
    a(Cat::PianoRoll, "Mute selected", "Alt+M"),
    a(Cat::PianoRoll, "Unmute selected", "Shift+Alt+M"),
    a(Cat::PianoRoll, "Group", "Shift+G"),
    a(Cat::PianoRoll, "Ungroup", "Alt+G"),
    a(Cat::PianoRoll, "Insert space", "Ctrl+Ins"),
    a(Cat::PianoRoll, "Slice and insert space", "Ctrl+Alt+Ins"),
    a(Cat::PianoRoll, "Delete space", "Ctrl+Del"),
    a(Cat::PianoRoll, "Resize from the left", "Ctrl+Alt+Home"),
    a(Cat::PianoRoll, "No chord stamp", "Shift+N"),
    a(Cat::PianoRoll, "Ghost notes", "Alt+V"),
    a(Cat::PianoRoll, "Editable ghost notes", "Ctrl+Alt+V"),
    a(Cat::PianoRoll, "Scale highlighting", "Alt+B"),
    a(Cat::PianoRoll, "Background waveform", "Alt+N"),
    a(Cat::PianoRoll, "Keyboard as a list", "M"),
    a(Cat::PianoRoll, "Add time marker", "Alt+T"),
    a(Cat::PianoRoll, "Add time signature", "Shift+Alt+T"),
    a(Cat::PianoRoll, "Next event lane", "Shift+F"),
    a(Cat::PianoRoll, "Next channel", "Ctrl+K"),
    a(Cat::PianoRoll, "Next channel with notes", "Shift+H"),
    a(Cat::PianoRoll, "Previous channel", "G"),
    a(Cat::PianoRoll, "Previous channel with notes", "H"),
    a(Cat::PianoRoll, "Zoom in", "PgUp"),
    a(Cat::PianoRoll, "Zoom out", "PgDn"),
    a(Cat::PianoRoll, "Snap on / off", "Backspace"),
    a(Cat::PianoRoll, "Scroll left", "Left"),
    a(Cat::PianoRoll, "Scroll right", "Right"),
    a(Cat::PianoRoll, "Move notes left", "Shift+Left"),
    a(Cat::PianoRoll, "Move notes right", "Shift+Right"),
    a(Cat::PianoRoll, "Nudge notes left", "Alt+Left"),
    a(Cat::PianoRoll, "Nudge notes right", "Alt+Right"),
    a(Cat::PianoRoll, "Transpose up", "Shift+Up"),
    a(Cat::PianoRoll, "Transpose down", "Shift+Down"),
    a(Cat::PianoRoll, "Transpose up an octave", "Ctrl+Up"),
    a(Cat::PianoRoll, "Transpose down an octave", "Ctrl+Down"),
    a(Cat::PianoRoll, "Shift selected time left", "Ctrl+Left"),
    a(Cat::PianoRoll, "Shift selected time right", "Ctrl+Right"),
    a(Cat::PianoRoll, "Rotate left", "Shift+Ctrl+Left"),
    a(Cat::PianoRoll, "Rotate right", "Shift+Ctrl+Right"),
    a(Cat::Playlist, "Draw tool", "P"),
    a(Cat::Playlist, "Paint tool", "B"),
    a(Cat::Playlist, "Delete tool", "D"),
    a(Cat::Playlist, "Mute tool", "T"),
    a(Cat::Playlist, "Slip tool", "S"),
    a(Cat::Playlist, "Slice tool", "C"),
    a(Cat::Playlist, "Select tool", "E"),
    a(Cat::Playlist, "Zoom tool", "Z"),
    a(Cat::Playlist, "Playback tool", "Y"),
    a(Cat::Playlist, "Copy", "Ctrl+C"),
    a(Cat::Playlist, "Cut", "Ctrl+X"),
    a(Cat::Playlist, "Paste", "Ctrl+V"),
    a(Cat::Playlist, "Delete clips", "Del"),
    a(Cat::Playlist, "Duplicate", "Ctrl+B"),
    a(Cat::Playlist, "Clone tracks", "Shift+Ctrl+B"),
    a(Cat::Playlist, "Make unique", "Shift+Ctrl+V"),
    a(Cat::Playlist, "Consolidate from song start", "Shift+Ctrl+Alt+C"),
    a(Cat::Playlist, "Select by selected source", "Shift+C"),
    a(Cat::Playlist, "Quick quantize start times", "Shift+Q"),
    a(Cat::Playlist, "Picker panel", "Alt+P"),
    a(Cat::Playlist, "Next kind of clip", "M"),
    a(Cat::Playlist, "Allow resizing from the left", "Ctrl+Alt+Home"),
    a(Cat::Playlist, "Playhead to the start", "Home"),
    a(Cat::Playlist, "Slice clip at the mouse", "Ins"),
    a(Cat::Playlist, "Extend track selection up", "Ctrl+Alt+Up"),
    a(Cat::Playlist, "Extend track selection down", "Ctrl+Alt+Down"),
    a(Cat::Playlist, "Center on the playhead", "Shift+0"),
    a(Cat::Playlist, "Quick zoom 1", "Shift+1"),
    a(Cat::Playlist, "Quick zoom 2", "Shift+2"),
    a(Cat::Playlist, "Quick zoom 3", "Shift+3"),
    a(Cat::Playlist, "Zoom on performance clips", "Shift+6"),
    a(Cat::Playlist, "Zoom on selection", "5"),
    a(Cat::Playlist, "Consolidate", "Ctrl+Alt+C"),
    a(Cat::Playlist, "Merge clips", "Ctrl+G"),
    a(Cat::Playlist, "Merge clips, all tracks", "Shift+Ctrl+G"),
    a(Cat::Playlist, "Merge automation", "Ctrl+Alt+G"),
    a(Cat::Playlist, "Group clips", "Shift+G"),
    a(Cat::Playlist, "Ungroup clips", "Alt+G"),
    a(Cat::Playlist, "Mute clips", "Alt+M"),
    a(Cat::Playlist, "Unmute clips", "Shift+Alt+M"),
    a(Cat::Playlist, "Select all", "Ctrl+A"),
    a(Cat::Playlist, "Deselect", "Ctrl+D"),
    a(Cat::Playlist, "Invert selection", "Shift+I"),
    a(Cat::Playlist, "Select time around selection", "Ctrl+Enter"),
    a(Cat::Playlist, "Play from the start", "Shift+Ctrl+Enter"),
    a(Cat::Playlist, "Performance mode", "Ctrl+P"),
    a(Cat::Playlist, "Add time marker", "Alt+T"),
    a(Cat::Playlist, "Add time signature", "Shift+Alt+T"),
    a(Cat::Playlist, "Place loop", "Shift+T"),
    a(Cat::Playlist, "Stretch mode", "Shift+M"),
    a(Cat::Playlist, "Lower pitch", "7"),
    a(Cat::Playlist, "Raise pitch", "8"),
    a(Cat::Playlist, "Lower pitch by a cent", "Alt+7"),
    a(Cat::Playlist, "Raise pitch by a cent", "Alt+8"),
    a(Cat::Playlist, "Reverse", "9"),
    a(Cat::Playlist, "Zoom to selection", "Shift+5"),
    a(Cat::Playlist, "Zoom to everything", "Shift+4"),
    a(Cat::Playlist, "Zoom in", "PgUp"),
    a(Cat::Playlist, "Zoom out", "PgDn"),
    a(Cat::Playlist, "Snap on / off", "Backspace"),
    a(Cat::Playlist, "Insert space", "Ctrl+Ins"),
    a(Cat::Playlist, "Slice and insert space", "Ctrl+Alt+Ins"),
    a(Cat::Playlist, "Delete space", "Ctrl+Del"),
    a(Cat::Playlist, "Move clips left", "Shift+Left"),
    a(Cat::Playlist, "Move clips right", "Shift+Right"),
    a(Cat::Playlist, "Move clips up", "Shift+Up"),
    a(Cat::Playlist, "Move clips down", "Shift+Down"),
    a(Cat::Playlist, "Shift selected time left", "Ctrl+Left"),
    a(Cat::Playlist, "Shift selected time right", "Ctrl+Right"),
    a(Cat::Playlist, "Select track above", "Ctrl+Up"),
    a(Cat::Playlist, "Select track below", "Ctrl+Down"),
    a(Cat::Mixer, "Select previous track", "Left"),
    a(Cat::Mixer, "Select next track", "Right"),
    a(Cat::Mixer, "Move track left", "Alt+Left"),
    a(Cat::Mixer, "Move track right", "Alt+Right"),
    a(Cat::Mixer, "Rename, color and icon...", "F2"),
    a(Cat::Mixer, "Delete track", "Del"),
    a(Cat::Mixer, "Solo", "S"),
    a(Cat::Mixer, "Alternative solo", "Alt+S"),
    a(Cat::Mixer, "Select all", "Ctrl+A"),
    a(Cat::Mixer, "Select channels of this track", "Alt+L"),
    a(Cat::Mixer, "Select source tracks", "Ctrl+Alt+L"),
    a(Cat::Mixer, "Route selected channels here", "Ctrl+L"),
    a(Cat::Mixer, "Route selected channels from here on", "Shift+Ctrl+L"),
    a(Cat::Mixer, "Show waveforms", "Alt+W"),
    a(Cat::Mixer, "Save mixer track state", "Shift+Ctrl+S"),
    a(Cat::Mixer, "Track inspector", "Ctrl+Enter"),
    a(Cat::Mixer, "Open audio editor", "Ctrl+E"),
    a(Cat::Mixer, "Open audio editor and record", "Shift+E"),
    a(Cat::Mixer, "Render armed tracks", "Alt+R"),
    a(Cat::Mixer, "Render selected tracks", "Shift+Alt+R"),
    a(Cat::Events, "Draw tool", "P"),
    a(Cat::Events, "Paint tool", "B"),
    a(Cat::Events, "Erase tool", "D"),
    a(Cat::Events, "Interpolate tool", "I"),
    a(Cat::Events, "Select tool", "E"),
    a(Cat::Events, "Zoom tool", "Z"),
    a(Cat::Events, "Import MIDI file...", "Ctrl+M"),
    a(Cat::Events, "Paste from MIDI clipboard", "Shift+Ctrl+V"),
    a(Cat::Events, "Add time marker", "Alt+T"),
    a(Cat::Events, "Add auto time marker", "Ctrl+T"),
    a(Cat::Events, "Scale levels...", "Alt+X"),
    a(Cat::Events, "LFO... (second key)", "Alt+O"),
    a(Cat::Events, "Quick zoom 1", "Shift+1"),
    a(Cat::Events, "Quick zoom 2", "Shift+2"),
    a(Cat::Events, "Quick zoom 3", "Shift+3"),
    a(Cat::Events, "Zoom out far", "Shift+4"),
    a(Cat::Events, "Center on playback", "Shift+0"),
    a(Cat::Events, "Copy", "Ctrl+C"),
    a(Cat::Events, "Cut", "Ctrl+X"),
    a(Cat::Events, "Paste", "Ctrl+V"),
    a(Cat::Events, "Delete events", "Del"),
    a(Cat::Events, "Duplicate", "Ctrl+B"),
    a(Cat::Events, "Select all", "Ctrl+A"),
    a(Cat::Events, "Select previous", "Ctrl+Left"),
    a(Cat::Events, "Select next", "Ctrl+Right"),
    a(Cat::Events, "Insert current value", "Ctrl+I"),
    a(Cat::Events, "LFO...", "Ctrl+L"),
    a(Cat::Events, "Insert space", "Ctrl+Ins"),
    a(Cat::Events, "Delete space", "Ctrl+Del"),
    a(Cat::Events, "Center", "0"),
    a(Cat::Events, "Zoom to selection", "Shift+5"),
    a(Cat::Events, "Zoom in", "PgUp"),
    a(Cat::Events, "Zoom out", "PgDn"),
];

/// Action `i`'s shortcut before any change. The F8 keys are those of Manage shortcuts (`crate::shortcuts`).
pub fn default_of(i: usize) -> Combo {
    use crate::shortcuts as sc;
    let act = &ACTIONS[i];
    let f8 = [&sc::TOGGLE_BROWSER, &sc::TOGGLE_PLUGIN_PICKER, &sc::TOGGLE_PROJECT_PICKER, &sc::SHOW_PLUGIN_DATABASE];
    let text = f8.iter().find(|c| c.label == act.name && act.cat == Cat::Global).map_or(act.default, |c| prefs::choice(c));
    Combo::parse(text).expect("a default shortcut reads")
}

/// The actions whose shortcut is not the default one; `None`: the action has none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Map(BTreeMap<usize, Option<Combo>>);

impl Map {
    pub fn get(&self, i: usize) -> Option<Combo> {
        self.0.get(&i).cloned().unwrap_or_else(|| Some(default_of(i)))
    }

    pub fn set(&mut self, i: usize, c: Option<Combo>) {
        if c.as_ref() == Some(&default_of(i)) {
            self.0.remove(&i);
        } else {
            self.0.insert(i, c);
        }
    }

    pub fn changed(&self, i: usize) -> bool {
        self.0.contains_key(&i)
    }

    /// The other actions of `i`'s category with its shortcut.
    pub fn conflicts(&self, i: usize) -> Vec<usize> {
        let Some(c) = self.get(i) else { return Vec::new() };
        let sides = !prefs::check(&prefs::IGNORE_SHIFT_SIDE);
        (0..ACTIONS.len()).filter(|&o| o != i && ACTIONS[o].cat == ACTIONS[i].cat && self.get(o).is_some_and(|x| x.clashes(&c, sides))).collect()
    }

    /// Every action in a conflict.
    pub fn in_conflict(&self) -> HashSet<usize> {
        // Only a changed shortcut can be in one: the defaults have none.
        self.0.keys().flat_map(|&i| self.conflicts(i).into_iter().flat_map(move |o| [i, o])).collect()
    }

    /// As a preset file holds it: a line per changed action.
    pub fn text(&self) -> String {
        let mut out = String::from("# Lemon Studio shortcuts. An action that is not listed has its default shortcut.\n");
        for (&i, c) in &self.0 {
            let c = c.as_ref().map(Combo::to_string).unwrap_or_default();
            out += &format!("{} > {} = {c}\n", ACTIONS[i].cat.name(), ACTIONS[i].name);
        }
        out
    }

    /// Reads a preset file. Lines of actions this version does not have, or with keys it does not know, are skipped.
    pub fn parse(text: &str) -> Map {
        let mut m = Map::default();
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let Some((name, c)) = line.split_once(" = ").or_else(|| line.trim_end().strip_suffix(" =").map(|n| (n, ""))) else { continue };
            let Some((cat, name)) = name.split_once(" > ") else { continue };
            let Some(i) = ACTIONS.iter().position(|x| x.cat.name() == cat.trim() && x.name == name.trim()) else { continue };
            match Combo::parse(c) {
                Some(c) => m.set(i, Some(c)),
                None if c.trim().is_empty() => m.set(i, None),
                None => {}
            }
        }
        m
    }
}

/// The factory preset, and the one changes to it go to.
pub const DEFAULT: &str = "Default";
pub const AUTO_SAVED: &str = "Auto saved";
pub const EXT: &str = "lemonkeys";
const PRESET_KEY: &str = "shortcut_preset";

pub fn folder() -> Option<PathBuf> {
    Some(crate::user_dir::theme_dir()?.join("Shortcuts"))
}

pub fn file_of(preset: &str) -> Option<PathBuf> {
    Some(folder()?.join(format!("{preset}.{EXT}")))
}

/// The user's presets, by name.
pub fn user_presets() -> Vec<String> {
    let Some(entries) = folder().and_then(|d| std::fs::read_dir(d).ok()) else { return Vec::new() };
    let mut v: Vec<String> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(EXT)))
        .filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned()))
        .filter(|n| n != DEFAULT)
        .collect();
    v.sort_by_key(|n| n.to_lowercase());
    v
}

/// Preset `name`'s shortcuts; `None` when it cannot be read.
pub fn load(name: &str) -> Option<Map> {
    if name == DEFAULT {
        return Some(Map::default());
    }
    Some(Map::parse(&std::fs::read_to_string(file_of(name)?).ok()?))
}

pub fn save(name: &str, m: &Map) -> Result<(), String> {
    let (Some(dir), Some(file)) = (folder(), file_of(name)) else { return Ok(()) };
    std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&file, m.text())).map_err(|e| os_lang::tr!("Could not write {}: {}", file.display(), e))
}

thread_local! {
    /// The preset in use and its shortcuts; read when first asked for.
    static NOW: RefCell<Option<(String, Rc<Map>)>> = const { RefCell::new(None) };
    /// Texts of changed shortcuts handed to menus, which keep them for good (one each).
    static TEXTS: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
}

pub fn now() -> (String, Rc<Map>) {
    NOW.with(|n| {
        n.borrow_mut()
            .get_or_insert_with(|| {
                let name = prefs::text(PRESET_KEY).filter(|n| !n.is_empty()).unwrap_or_else(|| DEFAULT.into());
                match load(&name) {
                    Some(m) => (name, Rc::new(m)),
                    None => (DEFAULT.into(), Rc::default()),
                }
            })
            .clone()
    })
}

/// Preset `name`, whose shortcuts are `m`, is in use from now on.
pub fn activate(name: &str, m: Map) {
    prefs::set_text(PRESET_KEY, name);
    NOW.with(|n| *n.borrow_mut() = Some((name.to_string(), Rc::new(m))));
}

fn kept(s: String) -> &'static str {
    TEXTS.with(|t| {
        let mut t = t.borrow_mut();
        if let Some(k) = t.get(s.as_str()) {
            return *k;
        }
        let k: &'static str = Box::leak(s.into_boxed_str());
        t.insert(k);
        k
    })
}

/// What a menu shows beside an entry of category `cats` (the first that has it) whose default shortcut is `text`: the
/// action's shortcut as it is now, "" when it has none.
pub fn shown(text: &'static str, cats: &[Cat]) -> &'static str {
    let map = now().1;
    if map.0.is_empty() || text.is_empty() {
        return text;
    }
    let Some(c) = Combo::parse(text) else { return text };
    let found = cats.iter().find_map(|&cat| (0..ACTIONS.len()).find(|&i| ACTIONS[i].cat == cat && default_of(i) == c));
    match found.filter(|&i| map.changed(i)) {
        Some(i) => map.get(i).map_or("", |c| kept(c.to_string())),
        None => text,
    }
}

/// The categories a key goes to now, first to last: the window in front, the piano roll while it shows, the global ones.
pub fn cats(s: &State, playlist: bool) -> Vec<Cat> {
    let front = match s.surface {
        Some(w) => Some(w),
        None => s.z.iter().rev().find(|&&w| !s.is_detached(w)).copied(),
    };
    let mut v = Vec::with_capacity(4);
    if front == Some(Win::Events) {
        v.push(Cat::Events);
    }
    match s.z.last() {
        Some(Win::ChannelRack) => v.push(Cat::Rack),
        Some(Win::Mixer) => v.push(Cat::Mixer),
        _ => {}
    }
    if playlist {
        v.push(Cat::Playlist);
    }
    if s.shown(Win::PianoRoll) {
        v.push(Cat::PianoRoll);
    }
    v.push(Cat::Global);
    v
}

/// What becomes of a key.
#[derive(Debug, PartialEq)]
enum Fate {
    /// It goes on as it is, to this category alone when a window before it gave the shortcut up.
    Pass(Option<Cat>),
    /// It is this action's.
    Act(usize),
    /// Its action has another shortcut now.
    Nothing,
}

fn fate(map: &Map, cats: &[Cat], p: &Combo) -> Fate {
    let mut freed = false;
    for &cat in cats {
        for i in (0..ACTIONS.len()).filter(|&i| ACTIONS[i].cat == cat) {
            if map.get(i).is_some_and(|c| c.takes(p)) {
                return if map.changed(i) { Fate::Act(i) } else { Fate::Pass(freed.then_some(cat)) };
            }
            freed |= map.changed(i) && default_of(i).takes(p);
        }
    }
    if freed { Fate::Nothing } else { Fate::Pass(None) }
}

impl App {
    /// The Shift key held.
    pub fn shift_side(&self) -> Shift {
        match (self.shift, self.rshift) {
            (false, _) => Shift::No,
            (true, true) => Shift::Right,
            (true, false) => Shift::Left,
        }
    }

    /// Text is being typed somewhere outside the dialogs: keys are not shortcuts.
    fn types_text(&self) -> bool {
        let s = &self.state;
        s.playlist.edit.is_some() || s.plugdb.finding || s.pat_ui.name_box.is_some() || s.pat_ui.confirm || s.perf.finding || self.browser_takes_typing()
    }

    /// The key as the changed shortcuts have it, carried out by `App::key` once more. False: nothing to change, it goes
    /// on as it is.
    pub(crate) fn remap(&mut self, key: &Key, ctrl: bool, alt: bool) -> bool {
        let map = now().1;
        if map.0.is_empty() || self.key_to.is_some() || self.types_text() {
            return false;
        }
        let Some(p) = Combo::pressed(key, self.code, ctrl, alt, self.shift_side()) else { return false };
        match fate(&map, &cats(&self.state, self.pl_focus()), &p) {
            Fate::Pass(None) => return false,
            Fate::Nothing => {}
            Fate::Pass(Some(cat)) => {
                self.key_to = Some(cat);
                self.key(key, ctrl, alt);
            }
            Fate::Act(i) => {
                let d = default_of(i);
                let held = (self.shift, self.code);
                (self.shift, self.code) = (d.shift != Shift::No, None);
                self.key_to = Some(ACTIONS[i].cat);
                self.key(&d.to_key(), d.ctrl, d.alt);
                (self.shift, self.code) = held;
            }
        }
        self.key_to = None;
        true
    }

    /// Whether the key now handled may go to category `cat`.
    pub(crate) fn key_for(&self, cat: Cat) -> bool {
        self.key_to.is_none_or(|c| c == cat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(s: &str) -> Combo {
        Combo::parse(s).unwrap()
    }

    pub(crate) fn act(cat: Cat, name: &str) -> usize {
        ACTIONS.iter().position(|a| a.cat == cat && a.name == name).unwrap_or_else(|| panic!("{name}"))
    }

    #[test]
    fn shortcuts_read_as_they_are_written() {
        for a in ACTIONS {
            assert_eq!(Combo::parse(a.default).unwrap().to_string(), a.default, "{}", a.name);
        }
        assert_eq!(combo("alt+ctrl+shift+a").to_string(), "Shift+Ctrl+Alt+A");
        assert_eq!((combo("Ctrl++").key, combo("Left Shift+-").to_string()), ("+".into(), "Left Shift+-".into()));
        for s in ["", "Ctrl+", "Ctrl", "Tab", "Hyper+A", "Ctrl+Esc"] {
            assert_eq!(Combo::parse(s), None, "{s}");
        }
        let two = Combo::pressed(&Key::Character("@".into()), Some(KeyCode::Digit2), true, false, Shift::Left).unwrap();
        assert_eq!(two.to_string(), "Left Shift+Ctrl+2");
        assert_eq!(Combo::pressed(&Key::Named(NamedKey::Shift), None, false, false, Shift::Left), None);
    }

    #[test]
    fn the_defaults_are_told_apart() {
        let m = Map::default();
        for i in 0..ACTIONS.len() {
            assert!(m.conflicts(i).is_empty(), "{}", ACTIONS[i].name);
            assert_eq!(ACTIONS.iter().filter(|a| (a.cat, a.name) == (ACTIONS[i].cat, ACTIONS[i].name)).count(), 1);
        }
    }

    /// Every window's action is one its key code answers, so that a changed shortcut does something.
    #[test]
    fn the_windows_answer_the_defaults() {
        let mut unanswered = Vec::new();
        for a in ACTIONS.iter().filter(|a| a.cat != Cat::Global) {
            let mut app = App::new(None);
            if app.typing_on() {
                app.toggle_typing();
            }
            let c = Combo::parse(a.default).unwrap();
            app.shift = c.shift != Shift::No;
            let k = c.to_key();
            let taken = match a.cat {
                Cat::Rack => crate::rack::key(&mut app, &k, c.ctrl, c.alt),
                Cat::Mixer => crate::mixer::key(&mut app, &k, c.ctrl, c.alt),
                Cat::Playlist => crate::playlist::key(&mut app, &k, c.ctrl, c.alt),
                Cat::Events => app.events_key(&k, c.ctrl, c.alt),
                // The tools, the arrows, the clipboard and the lanes are in `App::key`; zooming needs a painted grid.
                Cat::PianoRoll => crate::piano_tools::key(&mut app, &k, c.ctrl, c.alt)
                    || matches!(a.default, "P" | "B" | "D" | "T" | "C" | "E" | "Z" | "Y" | "Ctrl+A" | "Ctrl+C" | "Ctrl+V" | "Shift+Ctrl+V" | "Del" | "Shift+F" | "PgUp" | "PgDn")
                    || ["Left", "Right", "Up", "Down"].contains(&c.key.as_str()),
                Cat::Global => unreachable!(),
            };
            if !taken {
                unanswered.push(format!("{} > {} ({})", a.cat.name(), a.name, a.default));
            }
        }
        assert!(unanswered.is_empty(), "{unanswered:#?}");
    }

    #[test]
    fn a_changed_shortcut_takes_the_place_of_the_old_one() {
        let mut m = Map::default();
        let all = [Cat::Playlist, Cat::Global];
        assert_eq!(fate(&m, &all, &combo("Ctrl+P")), Fate::Pass(None));
        // The arranger gives Ctrl+P up: the global count-in gets it there.
        m.set(act(Cat::Playlist, "Performance mode"), Some(combo("Ctrl+Alt+P")));
        assert_eq!(fate(&m, &all, &combo("Ctrl+Alt+P")), Fate::Act(act(Cat::Playlist, "Performance mode")));
        assert_eq!(fate(&m, &all, &combo("Ctrl+P")), Fate::Pass(Some(Cat::Global)));
        assert_eq!(fate(&m, &[Cat::Global], &combo("Ctrl+Alt+P")), Fate::Pass(None), "not the arranger's elsewhere");
        m.set(act(Cat::Global, "Save"), None);
        assert_eq!(fate(&m, &all, &combo("Ctrl+S")), Fate::Nothing);
        // One Shift key only.
        m.set(act(Cat::Global, "Metronome"), Some(combo("Left Shift+A")));
        let left = Combo::pressed(&Key::Character("A".into()), None, false, false, Shift::Left).unwrap();
        assert_eq!(fate(&m, &[Cat::Global], &left), Fate::Act(act(Cat::Global, "Metronome")));
        assert_eq!(fate(&m, &[Cat::Global], &Combo { shift: Shift::Right, ..left }), Fate::Pass(None));
        let back = Map::parse(&m.text());
        assert_eq!(back, m);
        assert_eq!(Map::parse("Global > No such thing = Ctrl+A\nGlobal > Save = Nonsense\nx"), Map::default());
    }

    #[test]
    fn keys_do_what_the_preset_says() {
        let k = |c: &str| Key::Character(c.into());
        let mut app = App::new(None);
        let on = |app: &App| app.typing_on();
        let was = on(&app);
        let mut m = Map::default();
        m.set(act(Cat::Global, "Computer MIDI keyboard"), Some(combo("Shift+Ctrl+Y")));
        activate("Mine", m.clone());
        app.key(&k("t"), true, false);
        assert_eq!(on(&app), was, "Ctrl+T is free");
        app.shift = true;
        app.key(&k("Y"), true, false);
        assert_eq!(on(&app), !was);
        assert!(app.shift && app.key_to.is_none(), "as it was held");
        assert_eq!((shown("Ctrl+T", &[Cat::Global]), shown("Ctrl+S", &[Cat::Global])), ("Shift+Ctrl+Y", "Ctrl+S"));
        // Space given to nothing, and a digit's shortcut on another key.
        app.shift = false;
        app.state.z.clear();
        app.state.z.push(Win::ChannelRack);
        let muted = |app: &App| app.state.session.project.channels[0].enabled;
        let before = muted(&app);
        m.set(act(Cat::Rack, "Mute channel 1"), Some(combo("Ctrl+Alt+1")));
        activate("Mine", m);
        app.key(&k("1"), true, true);
        assert_eq!(muted(&app), !before);
        activate(DEFAULT, Map::default());
        app.key(&k("t"), true, false);
        assert_eq!(on(&app), was);
    }
}
