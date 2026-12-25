// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The plugin's own small editor: the button that opens Lemon Studio, the project's name, the time offset, and what the
//! other program's notes play. Its description is one of `lemon_small_fx`'s; the part of its state after the settings
//! ([`Tail`]) carries the button's clicks to the plugin and the project's name back.

use lemon_small_fx::live::Live;
use lemon_small_fx::params::leading_number;
use lemon_small_fx::{Card, Control, Mark, Setting, Sound, Spec};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Font, Rect};

pub const OFFSET: usize = 0;
pub const NOTES: usize = 1;

/// Bars either way.
const FAR: i32 = 64;

const SETTINGS: [Setting; 2] = [
    Setting { id: "offset", name: "Time offset", range: (-FAR, FAR), start: 0, magnet: Some(0) },
    Setting { id: "notes", name: "Notes play", range: (0, 1), start: 0, magnet: None },
];

/// The state after the settings' two ints.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tail {
    /// How often the button was clicked.
    pub opens: u32,
    /// Lemon Studio's window shows.
    pub shown: bool,
    /// The project's name, or what is wrong.
    pub text: String,
}

const AT: usize = 4 * SETTINGS.len();

impl Tail {
    pub fn read(raw: &[u8]) -> Tail {
        let b = raw.get(AT..).unwrap_or(&[]);
        Tail {
            opens: b.get(..4).map_or(0, |n| u32::from_le_bytes([n[0], n[1], n[2], n[3]])),
            shown: b.get(4) == Some(&1),
            text: String::from_utf8_lossy(b.get(5..).unwrap_or(&[])).into_owned(),
        }
    }

    /// Writes itself into `raw`, whose clicks since stay.
    pub fn write(&self, raw: &mut Vec<u8>) {
        let opens = Tail::read(raw).opens.max(self.opens);
        raw.resize(AT, 0);
        raw.extend(opens.to_le_bytes());
        raw.push(u8::from(self.shown));
        raw.extend(self.text.as_bytes());
    }
}

pub const SPEC: &Spec = &Spec {
    name: "Lemon Studio",
    word: "STUDIO",
    about: "Lemon Studio, playing in this program",
    settings: &SETTINGS,
    version: None,
    any_version: false,
    fields: &[],
    tail: &[],
    blank: None,
    older: None,
    locate: None,
    size: (400, 200),
    cards: &[
        Card { x0: 8.0, x1: 392.0, y0: 8.0, y1: 72.0, heading: "" },
        Card { x0: 8.0, x1: 130.0, y0: 94.0, y1: 164.0, heading: "TIME OFFSET" },
        Card { x0: 138.0, x1: 392.0, y0: 94.0, y1: 164.0, heading: "MIDI NOTES PLAY" },
    ],
    controls: &[
        Control::Button {
            id: "open",
            rect: Rect::new(20.0, 22.0, 110.0, 36.0),
            caption: "OPEN",
            help: "Opens Lemon Studio's window. Closing it leaves the project playing",
            on: |raw| Tail::read(raw).shown,
            act: |raw, _| {
                let mut raw = raw.to_vec();
                let tail = Tail::read(&raw);
                Tail { opens: tail.opens.wrapping_add(1), ..tail }.write(&mut raw);
                Some(raw)
            },
        },
        Control::Live { id: "project", rect: Rect::new(142.0, 16.0, 242.0, 48.0), draw: project },
        Control::Knob { id: "offset", cx: 69.0, cy: 126.0, r: 13.0, caption: "", bipolar: true },
        Control::Choice { id: "notes", x: 152.0, top: 118.0, names: &["The channel with the MIDI channel's number", "The selected channel"] },
    ],
    display: None,
    mark: Mark { x: 392.0, y: 182.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 171.0, 384.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound: |_, _| Box::new(Nothing),
    rings: false,
};

/// The description asks for a sound; Lemon Studio makes this one's.
struct Nothing;
impl Sound for Nothing {
    fn set(&mut self, _v: &[i32]) {}
    fn set_sample_rate(&mut self, _rate: u32) {}
    fn reset(&mut self) {}
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

/// The project's name, over two lines where it needs them.
fn project(c: &mut Canvas, r: Rect, _v: &[i32], live: &Live) {
    let r = Rect::new(r.x + 10.0, r.y, r.w - 20.0, r.h);
    let text = Tail::read(&live.raw).text;
    let text = os_ui::lang::made(if text.is_empty() { "Starting Lemon Studio" } else { &text });
    let font = Font::new(12);
    let mut lines = vec![String::new()];
    for word in text.split_whitespace() {
        let line = lines.last().map(|l| format!("{l} {word}")).unwrap_or_default();
        let line = line.trim_start().to_string();
        if lines.len() < 3 && c.text_width(font, &line) > r.w && lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(word.into());
        } else if let Some(l) = lines.last_mut() {
            *l = line;
        }
    }
    let top = r.cy() - 8.0 * lines.len() as f32;
    for (i, l) in lines.iter().enumerate() {
        c.text_clip(font, r.x, top + 16.0 * i as f32, r.w, brand::TEXT, l);
    }
}

fn text(k: usize, v: i32) -> String {
    match (k, v) {
        (OFFSET, 0) => "None".into(),
        (OFFSET, 1 | -1) => format!("{v:+} bar"),
        (OFFSET, _) => format!("{v:+} bars"),
        (_, 0) => "By MIDI channel".into(),
        _ => "Selected channel".into(),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let (min, max) = SETTINGS[k].range;
    match (k, s.trim().to_ascii_lowercase().as_str()) {
        (OFFSET, "none") => Some(0),
        (NOTES, "by midi channel") => Some(0),
        (NOTES, "selected channel") => Some(1),
        (_, s) => leading_number(s).map(|x| (x.round() as i32).clamp(min, max)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tail_keeps_the_settings_and_later_clicks() {
        let mut raw = lemon_small_fx::params::default_state(SPEC);
        raw[0] = 3;
        Tail { opens: 5, shown: true, text: "[Söng]".into() }.write(&mut raw);
        assert_eq!(raw[0], 3);
        Tail { opens: 4, shown: false, text: "x".into() }.write(&mut raw);
        assert_eq!(Tail::read(&raw), Tail { opens: 5, shown: false, text: "x".into() });
        assert_eq!(lemon_small_fx::params::normalized(SPEC, raw.clone()), raw);
    }

    #[test]
    fn values_read_back_from_their_texts() {
        for (k, s) in SETTINGS.iter().enumerate() {
            assert!((s.range.0..=s.range.1).all(|v| parse(k, &text(k, v)) == Some(v)));
        }
    }
}
