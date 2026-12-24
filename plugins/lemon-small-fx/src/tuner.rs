// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Tuner: the note a voice or an instrument plays and how far off it is, in the manner of Tuner. The pitch is read
//! by `os_engine::effects::pitch`.

use std::f32::consts::{PI, TAU};

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_engine::effects::pitch::pitch;
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, AFTER};
use crate::page::{effect, Part};
use crate::planar::Through;

const KNOBS: [Knob; 4] = [
    knob("reference", "Reference", "A", (0, 6000), 3000, Unit::Curve(|x| 400.0 + 80.0 * x, "Hz")),
    knob("reactivity", "Reactivity", "REACT", (0, 6000), 3000, Unit::Linear(100.0 / 6000.0, 0, "%")),
    switch("bass", "Bass", "BASS", 0),
    choice("visual", "Visual", "VISUAL", &["Basic", "Dial"], 1),
];

effect!(LemonTuner, TunerKind, "lemon-tuner", b"LemonStudioTuner", [Utility], Analyzer,
    "Lemon Tuner", "TUNER", "Lemon Studio's tuner", KNOBS,
    page 420.0 [Part::Picture("PITCH", "pitch", 388.0, 230.0, note), Part::Row, Part::Knobs("DETECTION", 3), Part::Knobs("DISPLAY", 1)],
    sound |_, _| Through,
    with { rings: true }
);

const NOTES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// The key nearest a pitch (60 is C5) and the cents from it.
fn nearest(hz: f32, a: f32) -> (i32, f32) {
    let k = 69.0 + 12.0 * (hz / a).log2();
    (k.round() as i32, 100.0 * (k - k.round()))
}

fn name(key: i32) -> String {
    format!("{}{}", NOTES[key.rem_euclid(12) as usize], key.div_euclid(12))
}

/// The pitch now, smoothed over the last paintings, slower with less reactivity.
fn listen(v: &[i32], live: &Live) -> Option<f32> {
    let quick = v[1].clamp(0, 6000) as f32 / 6000.0;
    let base = if quick < 1.0 / 3.0 { 8192 } else if quick < 2.0 / 3.0 { 4096 } else { 2048 };
    let (window, least) = if v[2] != 0 { (2 * base, 20.0) } else { (base, 42.0) };
    let x: Vec<f32> = live.last(AFTER, window).map(|f| 0.5 * (f[0] + f[1])).collect();
    let heard = if x.len() == window && live.rate > 0.0 { pitch(&x, live.rate, least, if quick < 0.5 { 2700.0 } else { 17000.0 }) } else { None };
    // Kept: the pitch as a logarithm, and how many paintings it has been gone.
    live.remember(|m| {
        if m.len() != 2 {
            *m = vec![0.0, 99.0];
        }
        match heard {
            Some(hz) => {
                let l = hz.log2();
                // Another note is shown at once.
                m[0] = if m[1] > 8.0 || (l - m[0]).abs() > 0.05 { l } else { m[0] + (l - m[0]) * (0.1 + 0.9 * quick) };
                m[1] = 0.0;
            }
            None => m[1] += 1.0,
        }
        (m[1] <= 8.0).then(|| m[0].exp2())
    })
}

fn note(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let a = KNOBS[0].value(v[0]) as f32;
    let heard = listen(v, live);
    let (key, off) = heard.map_or((0, 0.0), |hz| nearest(hz, a));
    let ink = if heard.is_some() && off.abs() < 5.0 { brand::MAIN } else { brand::TEXT };
    let (big, below) = match heard {
        Some(hz) => (name(key), format!("{hz:.1} Hz   {off:+.0} cents")),
        None => ("-".into(), "No pitch".into()),
    };
    if v[3] == 0 {
        c.text_center(Font::new(72), Rect::new(r.x, r.y + 34.0, r.w, 80.0), ink, &big);
        let line = Rect::new(r.x + 30.0, r.y + 150.0, r.w - 60.0, 2.0);
        c.fill_rect(line, plug::TRACK);
        for k in -5..=5 {
            let x = line.cx() + line.w / 10.0 * k as f32;
            c.fill_rect(Rect::new(x.round(), line.y - if k == 0 { 12.0 } else { 6.0 }, 1.0, if k == 0 { 26.0 } else { 14.0 }), plug::TICK);
        }
        if heard.is_some() {
            c.fill_circle(line.cx() + line.w * off / 100.0, line.y + 1.0, 7.0, ink);
        }
    } else {
        // The twelve notes round a clock face, C at the top; the hand stands between them by the cents.
        let (cx, cy, size) = (r.cx(), r.y + 104.0, 88.0);
        let at = |semis: f32, d: f32| {
            let t = TAU * semis / 12.0 - PI / 2.0;
            (cx + d * t.cos(), cy + d * t.sin())
        };
        for k in 0..120 {
            let (p, q) = (at(k as f32 / 10.0, size), at(k as f32 / 10.0, if k % 10 == 0 { size - 9.0 } else { size - 4.0 }));
            c.line(p.0, p.1, q.0, q.1, 1.0, if k % 10 == 0 { plug::DIM } else { plug::TICK });
        }
        for (k, n) in NOTES.iter().enumerate() {
            let (x, y) = at(k as f32, size - 20.0);
            let on = heard.is_some() && key.rem_euclid(12) == k as i32;
            c.text_center(Font::new(12), Rect::new(x - 14.0, y - 8.0, 28.0, 16.0), if on { ink } else { plug::DIM }, n);
        }
        if heard.is_some() {
            let hand = key.rem_euclid(12) as f32 + off / 100.0;
            let (p, q) = (at(hand, 34.0), at(hand, size));
            c.line(p.0, p.1, q.0, q.1, 2.5, ink);
        }
        c.text_center(Font::new(30), Rect::new(cx - 40.0, cy - 20.0, 80.0, 40.0), ink, &big);
    }
    c.text_center(Font::new(12), Rect::new(r.x, r.bottom() - 26.0, r.w, 16.0), plug::DIM, &below);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_have_their_names_and_cents() {
        let (k, off) = nearest(440.0, 440.0);
        assert_eq!((name(k), off), ("A5".to_string(), 0.0));
        let (k, off) = nearest(440.0, 430.0);
        assert!(k == 69 && (off - 39.8).abs() < 0.1);
        assert_eq!(name(60), "C5");
        assert_eq!((KNOBS[0].text(0), KNOBS[0].text(3000), KNOBS[0].text(6000)), ("400 Hz".into(), "440 Hz".into(), "480 Hz".into()));
    }

    #[test]
    fn it_follows_a_string() {
        let mut live = Live::default();
        live.open(48000);
        let x: Vec<f32> = (0..16384).map(|i| (TAU * 110.0 * i as f32 / 48000.0).sin() * 0.3).collect();
        live.hear(AFTER, &x, &x);
        for v in [[3000, 0, 0, 0], [3000, 6000, 1, 1]] {
            assert!((listen(&v, &live).unwrap() - 110.0).abs() < 0.1);
        }
    }
}
