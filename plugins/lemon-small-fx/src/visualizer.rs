// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Visualizer: pictures that move with the sound, for the place ZGameEditor Visualizer has. The scenes are Lemon
//! Studio's own; the ones of ZGameEditor do not run here.

use std::f32::consts::{PI, TAU};

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_engine::effects::spectrum::{between, levels};
use os_theme::Color;
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, AFTER};
use crate::page::{effect, Part};
use crate::planar::Through;
use crate::Control;

const SCENES: [&str; 9] = ["Bars", "Ring", "Wave", "Scope", "Tunnel", "Stars", "Hills", "Flower", "Pulse"];
/// The background's top and bottom, and the two colors over it.
const COLORS: [(&str, [u32; 4]); 6] = [
    ("Lemon", [0x1c1d14, 0x0c0d09, 0xf6d743, 0x9bd04a]),
    ("Ocean", [0x0d1b2e, 0x050a14, 0x3fd0e8, 0x4a7bf0]),
    ("Ember", [0x2a1210, 0x100605, 0xff8a3c, 0xf0436a]),
    ("Violet", [0x1d1330, 0x0a0614, 0xb58bff, 0xff7ac8]),
    ("Paper", [0xf6f3ea, 0xe4dfd0, 0x2a2a28, 0x8a8678]),
    ("Night", [0x000000, 0x000000, 0xffffff, 0x8892a0]),
];

const KNOBS: [Knob; 7] = [
    choice("scene", "Scene", "SCENE", &SCENES, 0),
    choice("colors", "Colors", "COLORS", &["Lemon", "Ocean", "Ember", "Violet", "Paper", "Night"], 0),
    knob("amount", "Amount", "AMOUNT", (0, 2000), 1000, PERCENT),
    knob("speed", "Speed", "SPEED", (0, 2000), 1000, PERCENT),
    knob("size", "Size", "SIZE", (250, 2000), 1000, PERCENT),
    percent("smooth", "Smoothing", "SMOOTH", 600),
    percent("beat", "Beat", "BEAT", 300),
];
const SCENE: usize = 0;

effect!(LemonVisualizer, VisualizerKind, "lemon-visualizer", b"LemonStudioVisul", [Utility], Analyzer,
    "Lemon Visualizer", "VISUALIZER", "Lemon Studio's visualizer", KNOBS,
    page 676.0 [
        Part::Picture("PICTURE", "picture", 640.0, 360.0, picture), Part::Row,
        Part::Knobs("LOOK", 2), Part::Knobs("MOVEMENT", 5), Part::Row,
        Part::Own("TITLE", 656.0, 60.0, &[Control::Text { id: "title", x0: 8.0, y0: 8.0, x1: 640.0, y1: 28.0, show: |b| (title(b), "The text on the picture; %time is the song's time".into()), edit: with_title }]),
    ],
    sound |_, _| Through,
    with { rings: true },
    ports { const USES_TRANSPORT: bool = true; }
);

/// Where the title starts: after the version and the settings.
const AT: usize = 4 * (1 + KNOBS.len());

fn title(raw: &[u8]) -> String {
    raw.get(AT..).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
}

fn with_title(raw: &[u8], text: &str) -> Vec<u8> {
    let mut b = raw.to_vec();
    b.resize(AT, 0);
    b.extend(text.trim().as_bytes());
    b
}

const BANDS: usize = 64;

/// What a scene is drawn from.
struct Heard {
    /// The level of each band from low to high, 0 to 1.
    bands: Vec<f32>,
    /// The levels of the bass and of everything.
    bass: f32,
    all: f32,
    /// Grows with the time and the speed.
    t: f32,
    size: f32,
    amount: f32,
    ink: [Color; 2],
}

fn color(hex: u32) -> Color {
    Color::rgb(hex)
}

/// `a` to `b` as `t` goes from 0 to 1.
fn mix(a: Color, b: Color, t: f32) -> Color {
    let m = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0)) as u32;
    Color::rgb(m(a.r, b.r) << 16 | m(a.g, b.g) << 8 | m(a.b, b.b))
}

fn picture(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let [top, bottom, one, two] = COLORS[v[1].clamp(0, 5) as usize].1;
    c.push_clip(r);
    c.fill_rect_gradient(r, color(top), color(bottom), 6.0);
    let share = |k: usize| v[k] as f32 / 1000.0;
    let x: Vec<f32> = live.last(AFTER, 4096).map(|f| 0.5 * (f[0] + f[1])).collect();
    let mut now = vec![0.0; BANDS];
    if x.len() == 4096 && live.rate > 0.0 {
        let l = levels(&x);
        for (i, b) in now.iter_mut().enumerate() {
            let hz = |i: usize| 30.0 * 550f32.powf(i as f32 / BANDS as f32);
            // Rising 3 dB an octave, as music falls by about that much.
            let db = 20.0 * between(&l, live.rate, hz(i), hz(i + 1)).max(1e-7).log10() + 9.0 * i as f32 / BANDS as f32 * 3.0 - 9.0;
            *b = ((db + 60.0) / 60.0).clamp(0.0, 1.0);
        }
    }
    // Kept: the frames heard, the time, the bands.
    let (t, bands) = live.remember(|m| {
        if m.len() != 2 + BANDS {
            *m = vec![0.0; 2 + BANDS];
        }
        let heard = (live.heard[AFTER] % (1 << 22)) as f32;
        let dt = (heard - m[0]).rem_euclid((1 << 22) as f32) / live.rate.max(1.0);
        m[0] = heard;
        m[1] = (m[1] + dt.min(0.2) * share(3)) % 3600.0;
        let fall = 0.2 + 0.78 * share(5);
        for (k, n) in m[2..].iter_mut().zip(&now) {
            *k = if n > k { n + (*k - n) * 0.5 * share(5) } else { n + (*k - n) * fall };
        }
        (m[1], m[2..].to_vec())
    });
    // A push on each beat of the song, gone before the next.
    let push = if live.playing { share(6) * (1.0 - live.beats.fract() as f32).powi(3) } else { 0.0 };
    let mean = |b: &[f32]| b.iter().sum::<f32>() / b.len() as f32;
    let h = Heard { bass: mean(&bands[..12]) + push, all: mean(&bands) + 0.5 * push, bands, t, size: share(4) * (1.0 + 0.15 * push), amount: share(2), ink: [color(one), color(two)] };
    match v[SCENE] {
        0 => bars(c, r, &h),
        1 => ring(c, r, &h),
        2 => wave(c, r, &h, live),
        3 => scope(c, r, &h, live),
        4 => tunnel(c, r, &h),
        5 => stars(c, r, &h),
        6 => hills(c, r, &h),
        7 => flower(c, r, &h),
        _ => pulse(c, r, &h),
    }
    let (m, s) = ((live.seconds.max(0.0) / 60.0) as u32, live.seconds.max(0.0) % 60.0);
    let text = title(&live.raw).replace("%time", &format!("{m}:{:02}", s as u32));
    if !text.is_empty() {
        c.text(Font::new(22), r.x + 20.0, r.bottom() - 42.0, h.ink[0], &text);
    }
    c.pop_clip();
}

fn bars(c: &mut Canvas, r: Rect, h: &Heard) {
    let w = r.w / BANDS as f32;
    let foot = r.y + 0.72 * r.h;
    for (i, b) in h.bands.iter().enumerate() {
        let high = (b * h.amount * h.size * 0.6 * r.h).max(1.5);
        let col = mix(h.ink[0], h.ink[1], i as f32 / BANDS as f32);
        c.fill_rect(Rect::new(r.x + w * i as f32 + 1.0, foot - high, w - 2.0, high), col);
        c.fill_rect(Rect::new(r.x + w * i as f32 + 1.0, foot + 2.0, w - 2.0, 0.35 * high), col.with_alpha(60));
    }
}

/// `n` points round the picture's middle, `f` giving the distance for a turn from 0 to 1.
fn round(r: Rect, n: usize, turn: f32, f: impl Fn(f32) -> f32) -> Vec<(f32, f32)> {
    (0..=n)
        .map(|i| {
            let x = i as f32 / n as f32;
            let (s, c) = (TAU * (x + turn)).sin_cos();
            (r.cx() + f(x) * c, r.cy() + f(x) * s)
        })
        .collect()
}

/// The band at a place that goes up and down again, so that a circle closes.
fn mirrored(h: &Heard, x: f32) -> f32 {
    let p = (1.0 - (2.0 * x.fract() - 1.0).abs()) * (BANDS - 1) as f32;
    let k = p as usize;
    h.bands[k] + (h.bands[(k + 1).min(BANDS - 1)] - h.bands[k]) * p.fract()
}

fn ring(c: &mut Canvas, r: Rect, h: &Heard) {
    let base = 0.2 * r.h * h.size * (1.0 + 0.3 * h.bass);
    for i in 0..96 {
        let x = i as f32 / 96.0;
        let (s, k) = (TAU * (x + 0.02 * h.t) + PI / 2.0).sin_cos();
        let long = base + 3.0 + 0.32 * r.h * h.amount * mirrored(h, x);
        c.line(r.cx() + base * k, r.cy() + base * s, r.cx() + long * k, r.cy() + long * s, 3.0, mix(h.ink[0], h.ink[1], mirrored(h, x)));
    }
    c.stroke_circle(r.cx(), r.cy(), base - 4.0, 2.0, h.ink[0]);
}

fn wave(c: &mut Canvas, r: Rect, h: &Heard, live: &Live) {
    let x: Vec<f32> = live.last(AFTER, 2048).map(|f| 0.5 * (f[0] + f[1])).collect();
    if x.len() < 2048 {
        return;
    }
    // From a rising zero on, so that a steady tone stands still.
    let from = (1..1024).find(|&i| x[i - 1] < 0.0 && x[i] >= 0.0).unwrap_or(0);
    for (k, a) in [(2.0f32, 50u8), (1.0, 255)] {
        let pts: Vec<(f32, f32)> = (0..1024).map(|i| (r.x + r.w * i as f32 / 1023.0, r.cy() - 0.42 * r.h * (h.amount * h.size * k * x[from + i]).clamp(-1.0, 1.0))).collect();
        c.polyline(&pts, 2.5, h.ink[if a == 255 { 0 } else { 1 }].with_alpha(a));
    }
}

fn scope(c: &mut Canvas, r: Rect, h: &Heard, live: &Live) {
    let k = 0.4 * r.h * h.amount * h.size;
    let pts: Vec<(f32, f32)> = live.last(AFTER, 1536).map(|f| (r.cx() + k * (f[1] - f[0]), r.cy() - k * 0.7 * (f[0] + f[1]))).collect();
    if pts.len() > 1 {
        c.polyline(&pts, 1.5, h.ink[0].with_alpha(170));
    }
}

fn tunnel(c: &mut Canvas, r: Rect, h: &Heard) {
    for k in 0..16 {
        // Rings come from far away, each with its own band.
        let near = (k as f32 / 16.0 + 0.25 * h.t).fract();
        let size = 0.75 * r.w * near * near * h.size;
        let band = h.bands[(k * 3) % BANDS];
        let pts = round(r, 6, 0.03 * h.t + 0.15 * near, |_| size * (1.0 + 0.25 * h.amount * band));
        c.polyline(&pts, 1.0 + 5.0 * near, mix(h.ink[1], h.ink[0], band).with_alpha((255.0 * near.min(4.0 * (1.0 - near)).min(1.0)) as u8));
    }
}

/// An even number from 0 to 1 for `k`, always the same.
fn scattered(k: u32) -> f32 {
    let x = k.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
    let x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    (x ^ (x >> 13)) as f32 / u32::MAX as f32
}

fn stars(c: &mut Canvas, r: Rect, h: &Heard) {
    for k in 0..180u32 {
        let near = (scattered(3 * k) + 0.12 * h.t).fract();
        let (s, x) = (TAU * scattered(3 * k + 1)).sin_cos();
        let d = 0.04 + (0.3 + 0.7 * scattered(3 * k + 2)) * near * near;
        let band = h.bands[k as usize % BANDS];
        let size = h.size * (0.7 + 3.0 * near) * (1.0 + 2.0 * h.amount * band);
        c.fill_circle(r.cx() + r.w * d * x, r.cy() + r.w * d * s, size, mix(h.ink[1], h.ink[0], band).with_alpha((255.0 * (near * 3.0).min(1.0)) as u8));
    }
    c.fill_radial(Rect::new(r.cx() - 60.0, r.cy() - 60.0, 120.0, 120.0), h.ink[0].with_alpha((120.0 * h.bass.min(1.0)) as u8), h.ink[0].with_alpha(0));
}

fn hills(c: &mut Canvas, r: Rect, h: &Heard) {
    for row in 0..12 {
        let near = (row as f32 + (0.5 * h.t).fract()) / 12.0;
        let y = r.y + r.h * (0.38 + 0.6 * near * near);
        let wide = r.w * (0.5 + 0.7 * near) * h.size;
        let pts: Vec<(f32, f32)> = (0..=BANDS)
            .map(|i| {
                let x = i as f32 / BANDS as f32;
                let up = mirrored(h, x) * (0.6 + 0.4 * (7.0 * x + row as f32 + 0.5 * h.t).sin());
                (r.cx() + wide * (x - 0.5), y - 0.3 * r.h * h.amount * near * up)
            })
            .collect();
        c.polyline(&pts, 1.0 + 1.5 * near, mix(h.ink[1], h.ink[0], near).with_alpha((40.0 + 215.0 * near) as u8));
    }
}

fn flower(c: &mut Canvas, r: Rect, h: &Heard) {
    for k in 0..5 {
        let z = k as f32 / 5.0;
        let petals = 3.0 + k as f32;
        let size = 0.36 * r.h * h.size * (0.4 + 0.6 * z) * (1.0 + 0.4 * h.bass);
        let pts = round(r, 180, if k % 2 == 0 { 0.03 } else { -0.03 } * h.t, |x| {
            size * (1.0 + 0.6 * h.amount * (0.25 + h.bands[8 * k + 4]) * (TAU * petals * x + h.t).sin())
        });
        c.polyline(&pts, 2.0, mix(h.ink[0], h.ink[1], z));
    }
}

fn pulse(c: &mut Canvas, r: Rect, h: &Heard) {
    for k in (0..6).rev() {
        let size = 0.12 * r.h * h.size * (1.0 + k as f32 * (0.4 + 1.6 * h.amount * h.bands[4 + 9 * k]));
        c.fill_circle(r.cx(), r.cy(), size, mix(h.ink[0], h.ink[1], k as f32 / 5.0).with_alpha(if k == 0 { 255 } else { 45 }));
    }
    let far = 0.45 * r.h * h.size;
    for i in 0..24 {
        let (s, x) = (TAU * (i as f32 / 24.0 + 0.04 * h.t)).sin_cos();
        c.fill_circle(r.cx() + far * x, r.cy() + far * s, 2.0 + 8.0 * h.all * h.amount, h.ink[1]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_kept_after_the_settings() {
        let b = crate::params::default_state(SPEC);
        assert_eq!(title(&b), "");
        let b = with_title(&b, " Sömmer %time ");
        assert_eq!(title(&b), "Sömmer %time");
        assert_eq!(title(&with_title(&b, "")), "");
        let kept = crate::params::fl_from_plugin_state(SPEC, &crate::params::plugin_state_from_fl(SPEC, &b)).unwrap();
        assert_eq!(kept, b);
    }

    #[test]
    fn every_scene_draws() {
        let mut live = Live::default();
        live.open(48000);
        let x: Vec<f32> = (0..16384).map(|i| (i as f32 * 0.05).sin() * 0.5).collect();
        live.hear(AFTER, &x, &x);
        for scene in 0..SCENES.len() as i32 {
            let mut c = Canvas::new(640, 360, 1.0).unwrap();
            let mut draw = |v: &[i32]| {
                picture(&mut c, Rect::new(0.0, 0.0, 640.0, 360.0), v, &live);
                let mut out = vec![0; 640 * 360];
                c.copy_to_xrgb(&mut out);
                out
            };
            let with = draw(&[scene, 0, 1000, 1000, 1000, 600, 300]);
            let other = draw(&[(scene + 1) % 9, 0, 1000, 1000, 1000, 600, 300]);
            assert!(with.iter().zip(&other).filter(|(a, b)| a != b).count() > 500, "{scene}");
        }
    }
}
