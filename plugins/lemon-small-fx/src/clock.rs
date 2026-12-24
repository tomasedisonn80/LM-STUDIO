// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Clock: the song's time in large figures, in the manner of Fruity Big Clock.

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_theme::design::lemon as brand;
use os_theme::Color;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::Live;
use crate::page::{effect, Part};
use crate::params::whole_byte;
use crate::planar::Through;

const KNOBS: [Knob; 2] = [
    choice("beats", "Show", "SHOW", &["Bar:Step:Tick", "Bar:Beat:Tick"], 1),
    choice("color", "Color", "COLOR", &["White", "Lemon"], 1),
];

effect!(LemonClock, ClockKind, "lemon-clock", b"LemonStudioClock", [Utility], Tools,
    "Lemon Clock", "CLOCK", "Lemon Studio's large clock", KNOBS,
    page 560.0 [Part::Picture("TIME", "time", 528.0, 190.0, time), Part::Row, Part::Knobs("DISPLAY", 2)],
    sound |_, _| Through,
    // The version, then a byte for each setting.
    with { rings: true, version: None, fields: &[whole_byte(1), whole_byte(2)], blank: Some(|| vec![0, 1, 1]) },
    ports { const USES_TRANSPORT: bool = true; }
);

/// The song's place as bar, beat (or step) and tick, counted from 1, 1 and 0. A beat has 96 ticks.
fn place(beats: f64, bar: f64, by_beats: bool) -> (i64, i64, i64) {
    let ticks = (beats.max(0.0) * 96.0 + 1e-6).floor() as i64;
    let bar = ((bar * 96.0).round() as i64).max(1);
    let part = if by_beats { 96 } else { 24 };
    (ticks / bar + 1, ticks % bar / part + 1, ticks % bar % part)
}

/// Minutes, seconds and hundredths.
fn passed(seconds: f64) -> (i64, i64, i64) {
    let c = (seconds.max(0.0) * 100.0 + 1e-6).floor() as i64;
    (c / 6000, c / 100 % 60, c % 100)
}

fn time(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let col = if v[1] == 0 { Color::rgb(0xffffff) } else { brand::MAIN };
    let (bar, beat, tick) = place(live.beats, if live.bar > 0.0 { live.bar } else { 4.0 }, v[0] != 0);
    let (m, s, h) = passed(live.seconds);
    for (k, (text, name)) in [(format!("{bar:03}:{beat:02}:{tick:02}"), if v[0] != 0 { "BAR : BEAT : TICK" } else { "BAR : STEP : TICK" }), (format!("{m:02}:{s:02}:{h:02}"), "MIN : SEC : 1/100")].into_iter().enumerate() {
        let y = r.y + 4.0 + 92.0 * k as f32;
        c.text_center(Font::new(66), Rect::new(r.x, y, r.w, 74.0), col, &text);
        c.text_center(Font::new(9), Rect::new(r.x, y + 76.0, r.w, 12.0), plug::DIM, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_bars_beats_steps_and_time() {
        assert_eq!(place(0.0, 4.0, true), (1, 1, 0));
        assert_eq!(place(37.4, 4.0, true), (10, 2, 38));
        assert_eq!(place(37.4, 4.0, false), (10, 6, 14));
        assert_eq!(place(3.0, 3.0, true), (2, 1, 0));
        assert_eq!(passed(83.456), (1, 23, 45));
    }
}
