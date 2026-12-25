// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Convolver: a convolution reverb and linear-phase equalizer. The sound is `os_engine::effects::convolver`.

use std::path::Path;

use nih_plug::prelude::*;
use os_engine::effects::convolver::{self as dsp, Convolver, FULL, POINTS};
use os_engine::effects::impulse_edit::{PAN, VOLUME, WIDTH};
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Rect};

use crate::params::{leading_number, nearest_rising};
use crate::planar::{drawn_to, fit, kind, knob, middle, name_of, named, own, parse_percent, percent, setting};
use crate::{impulse_editor, view, Card, Control, Mark, Setting, Sound, Spec, Stroke};

pub const NAME: &str = "Lemon Convolver";
const SWITCH: [&str; 2] = ["Off", "On"];

const SETTINGS: [Setting; dsp::PARAMS] = {
    use dsp::{DEFAULTS as D, RANGES as R};
    [
        setting("dry", "Dry", R[0], D[0]),
        drawn_to("in_separation", "Input separation", R[1], D[1], 0),
        setting("wet", "Wet", R[2], D[2]),
        setting("normalize", "Normalize", R[3], D[3]),
        drawn_to("wet_separation", "Wet separation", R[4], D[4], 0),
        setting("delay", "Delay", R[5], D[5]),
        setting("self_convolve", "Self-convolve", R[6], D[6]),
        drawn_to("stretch", "Stretch", R[7], D[7], 0),
        setting("eq", "EQ", R[8], D[8]),
        setting("reverse", "Reverse", R[9], D[9]),
    ]
};

macro_rules! built_in {
    ($id:literal, $x:literal, $caption:literal, $help:literal, $impulse:ident) => {
        Control::Button {
            id: $id,
            rect: Rect::new($x, 178.0, 62.0, 22.0),
            caption: $caption,
            help: $help,
            on: |raw| dsp::impulse_of(raw) == dsp::$impulse,
            act: |raw, _| Some(dsp::with_impulse(raw, dsp::$impulse)),
        }
    };
}

pub const SPEC: &Spec = &Spec {
    name: NAME,
    word: "CONVOLVER",
    about: "Lemon Studio's convolution reverb",
    settings: &SETTINGS,
    version: Some(dsp::VERSION),
    any_version: false,
    fields: &[],
    tail: &[],
    blank: Some(dsp::default_state),
    older: None,
    locate: None,
    size: (612, 472),
    cards: &[
        Card { x0: 8.0, x1: 280.0, y0: 28.0, y1: 106.0, heading: "LEVELS" },
        Card { x0: 288.0, x1: 604.0, y0: 28.0, y1: 106.0, heading: "IMPULSE" },
        Card { x0: 8.0, x1: 604.0, y0: 130.0, y1: 208.0, heading: "SOURCE" },
    ],
    controls: &[
        knob("dry", 42.0, 58.0, "DRY"),
        knob("wet", 108.0, 58.0, "WET"),
        middle("in_separation", 176.0, 58.0, "IN SEP"),
        middle("wet_separation", 244.0, 58.0, "WET SEP"),
        knob("delay", 322.0, 58.0, "DELAY"),
        middle("stretch", 386.0, 58.0, "STRETCH"),
        Control::Choice { id: "normalize", x: 430.0, top: 56.0, names: &["As it is", "Level"] },
        Control::Choice { id: "self_convolve", x: 502.0, top: 56.0, names: &["Once", "Twice"] },
        Control::Choice { id: "reverse", x: 556.0, top: 56.0, names: &["Fwd", "Rev"] },
        Control::File { id: "impulse", x0: 16.0, y0: 140.0, x1: 596.0, y1: 160.0, show, edit: typed },
        built_in!("room", 328.0, "ROOM", "A small room", ROOM),
        built_in!("hall", 396.0, "HALL", "A concert hall", HALL),
        built_in!("plate", 464.0, "PLATE", "A plate reverb", PLATE),
        built_in!("equalizer", 532.0, "EQ ONLY", "The equalizer alone, linear in phase: turn Dry down", EQUALIZER),
        Control::Record { id: "record", rect: Rect::new(16.0, 182.0, 72.0, 20.0), save: typed },
        Control::Click { id: "trigger", rect: Rect::new(94.0, 182.0, 72.0, 20.0) },
        Control::Tabs { rect: Rect::new(8.0, 216.0, 596.0, 22.0), names: &["IMPULSE EDITOR", "EQUALIZER"] },
        Control::Tab(0),
        Control::Card(Card { x0: 8.0, x1: 604.0, y0: 262.0, y1: 426.0, heading: "IMPULSE EDITOR" }),
        Control::Wave {
            id: "waveform",
            rect: Rect::new(16.0, 270.0, 500.0, 148.0),
            help: "Drag the flags, points and bends; right-click adds or removes a point; the wheel zooms",
            draw: impulse_editor::draw,
            edit: impulse_editor::edit,
        },
        Control::Button {
            id: "volume",
            rect: Rect::new(524.0, 270.0, 72.0, 19.0),
            caption: "VOLUME",
            help: "Show the volume's envelope: the middle changes nothing, the top is twice as loud",
            on: |raw| impulse_editor::shows(raw, VOLUME),
            act: |raw, _| impulse_editor::show(raw, VOLUME),
        },
        Control::Button {
            id: "pan",
            rect: Rect::new(524.0, 291.5, 72.0, 19.0),
            caption: "PAN",
            help: "Show the envelope between the sides: right at the top, left at the bottom",
            on: |raw| impulse_editor::shows(raw, PAN),
            act: |raw, _| impulse_editor::show(raw, PAN),
        },
        Control::Button {
            id: "separation",
            rect: Rect::new(524.0, 313.0, 72.0, 19.0),
            caption: "SEPARATION",
            help: "Show the envelope of the stereo separation: one channel at the bottom, only what differs at the top",
            on: |raw| impulse_editor::shows(raw, WIDTH),
            act: |raw, _| impulse_editor::show(raw, WIDTH),
        },
        Control::Button {
            id: "fade_in",
            rect: Rect::new(524.0, 334.5, 72.0, 19.0),
            caption: "FADE IN",
            help: "Fade in over the first quarter of the part played",
            on: |_| false,
            act: |raw, _| impulse_editor::fade(raw, true),
        },
        Control::Button {
            id: "fade_out",
            rect: Rect::new(524.0, 356.0, 72.0, 19.0),
            caption: "FADE OUT",
            help: "Fade out over the last quarter of the part played",
            on: |_| false,
            act: |raw, _| impulse_editor::fade(raw, false),
        },
        Control::Button {
            id: "trim",
            rect: Rect::new(524.0, 377.5, 72.0, 19.0),
            caption: "TRIM",
            help: "Leave out the silence at both ends",
            on: |_| false,
            act: |raw, _| impulse_editor::trim(raw),
        },
        Control::Button {
            id: "reset",
            rect: Rect::new(524.0, 399.0, 72.0, 19.0),
            caption: "RESET",
            help: "Clear the envelope shown; again, all edits",
            on: |_| false,
            act: |raw, _| impulse_editor::reset(raw),
        },
        Control::Tab(1),
        Control::Card(Card { x0: 8.0, x1: 604.0, y0: 262.0, y1: 426.0, heading: "EQUALIZER" }),
        Control::Graph {
            id: "curve",
            rect: Rect::new(16.0, 270.0, 500.0, 148.0),
            help: "Draw the impulse's equalizer: +12 dB at the top, silence at the bottom; right-click levels it",
            draw,
            edit,
        },
        knob("eq", 560.0, 298.0, "EQ"),
        Control::Button {
            id: "smooth",
            rect: Rect::new(524.0, 366.0, 72.0, 22.0),
            caption: "SMOOTH",
            help: "Smooth the curve",
            on: |_| false,
            act: |raw, _| Some(dsp::with_curve(raw, &smoothed(&dsp::curve_of(raw)))),
        },
        Control::Button {
            id: "flat",
            rect: Rect::new(524.0, 394.0, 72.0, 22.0),
            caption: "FLAT",
            help: "Level the curve",
            on: |_| false,
            act: |raw, _| Some(dsp::with_curve(raw, &[500; POINTS])),
        },
    ],
    display: None,
    mark: Mark { x: 604.0, y: 451.0, anchor: 1.0, stacked: false },
    hint: Some(Rect::new(8.0, 440.0, 596.0, 22.0)),
    labels: &[],
    text,
    parse,
    sound,
    rings: true,
};

/// The impulse's name, and what is to be said about it.
fn show(raw: &[u8]) -> (String, String) {
    let impulse = dsp::impulse_of(raw);
    let built_in = match impulse.as_str() {
        dsp::ROOM => "Room",
        dsp::HALL => "Hall",
        dsp::PLATE => "Plate",
        dsp::EQUALIZER => "Equalizer only",
        "" => return ("No impulse".into(), OPEN.into()),
        path => {
            let name = Path::new(path).file_name().map_or(path.into(), |n| n.to_string_lossy().into_owned());
            return (name, if Path::new(path).is_file() { path.into() } else { format!("Not found: {path}") });
        }
    };
    (built_in.into(), OPEN.into())
}

const OPEN: &str = "Click to open an audio file, or drop one here";

/// A chosen file, or a path typed in.
fn typed(raw: &[u8], path: &str) -> Vec<u8> {
    dsp::with_impulse(raw, path.trim())
}

fn stretch(v: i32) -> f64 {
    dsp::stretch(v) * 100.0
}

fn text(k: usize, v: i32) -> String {
    match k {
        dsp::IN_SEPARATION | dsp::WET_SEPARATION => match v {
            0 => "As it is".into(),
            v if v < 0 => format!("{} apart", percent(-v, FULL)),
            v => format!("{} together", percent(v, FULL)),
        },
        dsp::NORMALIZE | dsp::SELF_CONVOLVE | dsp::REVERSE => name_of(&SWITCH, v),
        dsp::DELAY => format!("{v} ms"),
        dsp::STRETCH => format!("{:.2}%", stretch(v)),
        _ => percent(v, FULL),
    }
}

fn parse(k: usize, s: &str) -> Option<i32> {
    let range = SETTINGS[k].range;
    match k {
        dsp::IN_SEPARATION | dsp::WET_SEPARATION => {
            let Some(x) = leading_number(s) else { return s.trim().to_ascii_lowercase().starts_with("as").then_some(0) };
            let x = x / 100.0 * f64::from(FULL);
            Some(fit(range, if s.to_ascii_lowercase().contains("apart") { -x } else { x }))
        }
        dsp::NORMALIZE | dsp::SELF_CONVOLVE | dsp::REVERSE => named(&SWITCH, s).or_else(|| Some(fit(range, leading_number(s)?))),
        dsp::DELAY => Some(fit(range, leading_number(s)?)),
        dsp::STRETCH => Some(nearest_rising(range, leading_number(s)?, stretch)),
        _ => parse_percent(range, FULL, s),
    }
}

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], mouse: Option<(f32, f32)>) {
    // Hairlines at 100 Hz, 1 kHz and 10 kHz.
    let decade = 1.0 / 3.0;
    let first = 5f32.log10() / 3.0;
    view::graph_grid(c, r, &[0.0, first, first + decade, first + 2.0 * decade, 1.0], &[0.0, 0.5, 1.0]);
    let curve = dsp::curve_of(raw);
    let at = |x: f32| {
        let p = x * (POINTS - 1) as f32;
        let k = (p as usize).min(POINTS - 2);
        (f32::from(curve[k]) + f32::from(curve[k + 1] - curve[k]) * (p - k as f32)) / FULL as f32
    };
    let col = if v[dsp::EQ] > 0 { os_theme::design::lemon::MAIN } else { plug::FAINT };
    view::graph_line(c, r, col, at);
    if let Some((x, _)) = mouse {
        let (px, py) = view::graph_xy(r, (x, at(x)));
        c.fill_rrect(Rect::new(px - 3.5, py - 3.5, 7.0, 7.0), 3.5, col);
    }
}

fn edit(raw: &[u8], _: &[i32], s: &mut Stroke) -> Option<Vec<u8>> {
    let mut curve = dsp::curve_of(raw);
    crate::planar::draw_line(&mut curve, s.from, s.to, |y| if s.right { 500 } else { (y * FULL as f32).round() as i16 });
    Some(dsp::with_curve(raw, &curve))
}

fn smoothed(curve: &[i16; POINTS]) -> [i16; POINTS] {
    std::array::from_fn(|k| {
        let of = |by: isize| i32::from(curve[(k as isize + by).clamp(0, POINTS as isize - 1) as usize]);
        ((of(-2) + 4 * of(-1) + 6 * of(0) + 4 * of(1) + of(2)) as f32 / 16.0).round() as i16
    })
}

fn sound(rate: u32, v: &[i32]) -> Box<dyn Sound> {
    own(rate, Convolver::new(rate, v))
}

kind!(LemonConvolver, ConvolverKind, "lemon-convolver", b"LemonStudioConvl", [Reverb, Equalizer], Reverb);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_curve_is_drawn_levelled_and_smoothed() {
        let raw = dsp::default_state();
        let mut s = Stroke { from: (0.0, 1.0), to: (1.0, 0.0), first: false, right: false, held: 0, ..Default::default() };
        let drawn = dsp::curve_of(&edit(&raw, &[], &mut s).unwrap());
        assert!(drawn[0] == 1000 && drawn[63] == 0 && drawn.windows(2).all(|w| w[0] > w[1]));
        s.right = true;
        assert_eq!(edit(&raw, &[], &mut s).unwrap(), raw);
        let mut one = [500; POINTS];
        one[10] = 900;
        assert_eq!(smoothed(&one)[8..13], [525, 600, 650, 600, 525]);
    }

    #[test]
    fn the_impulse_is_named() {
        let raw = dsp::default_state();
        assert_eq!(show(&raw).0, "Hall");
        assert_eq!(show(&typed(&raw, " /nowhere/Big church.wav ")), ("Big church.wav".into(), "Not found: /nowhere/Big church.wav".into()));
    }

    #[cfg(feature = "editor")]
    #[test]
    fn a_recording_becomes_the_impulse() {
        use crate::capture::Stage;
        use crate::editor::{Btn, Logic, Mods};
        use crate::view::Target;

        let shared = std::sync::Arc::new(crate::Shared::default());
        let mut l = Logic::new(SPEC, std::sync::Arc::new(crate::params::FxParams::new(SPEC)), shared.clone(), None);
        let mut c = Canvas::new(SPEC.size.0, SPEC.size.1, 1.0).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
        let mut press = |l: &mut Logic, id: &str| {
            let r = l.hits.iter().find(|h| h.t.id() == id).unwrap().r;
            l.down(r.cx(), r.cy(), Btn::Left, Mods::default(), false);
            l.up(Btn::Left);
        };
        press(&mut l, "trigger");
        let (mut left, mut right) = ([0.0; 8], [0.0; 8]);
        shared.capture.add_click(&mut left, &mut right);
        assert_eq!((left[0], right[0], left[1]), (1.0, 1.0, 0.0));
        press(&mut l, "record");
        assert_eq!(shared.capture.stage(), Stage::Waiting);
        // Nothing came: the impulse stays.
        press(&mut l, "record");
        l.tick();
        assert_eq!((dsp::impulse_of(&l.params.raw_copy()).as_str(), l.hint.as_str()), (dsp::HALL, "Nothing was recorded"));
        press(&mut l, "record");
        shared.capture.hear(&left, &right);
        press(&mut l, "record");
        let dir = std::env::temp_dir().join(format!("lemon-convolver-{}", std::process::id()));
        let sound = shared.capture.finished().unwrap();
        l.recorded(&sound, Some(&dir));
        let path = dsp::impulse_of(&l.params.raw_copy());
        assert!(Path::new(&path).is_file() && path.starts_with(dir.to_str().unwrap()), "{path}");
        assert!(l.take_edit());
        std::fs::remove_dir_all(dir).unwrap();
        assert!(l.hits.iter().any(|h| h.t == Target::Record("record".into())));
    }
}
