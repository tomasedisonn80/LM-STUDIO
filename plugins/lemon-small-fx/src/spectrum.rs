// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Spectrum: the sound's frequencies as bars or as a rolling picture, in the manner of Fruity Spectroman.

use nih_plug::prelude::*;
use os_engine::effects::knob::*;
use os_engine::effects::spectrum::{between, levels_of};
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::live::{Live, AFTER};
use crate::page::{effect, Part};
use crate::params::whole_byte;
use crate::planar::Through;

const KNOBS: [Knob; 6] = [
    choice("mode", "Mode", "MODE", &["Bars", "Rolling"], 0),
    knob("amp", "Amp", "AMP", (0, 128), 64, PLACE),
    knob("scale", "Scale", "SCALE", (0, 128), 128, PLACE),
    switch("windowing", "Windowing", "WINDOW", 1),
    switch("peaks", "Show peaks", "PEAKS", 1),
    switch("stereo", "Stereo", "STEREO", 0),
];
const PLACE: Unit = Unit::Linear(100.0 / 128.0, 0, "%");

effect!(LemonSpectrum, SpectrumKind, "lemon-spectrum", b"LemonStudioSpctr", [Utility], Analyzer,
    "Lemon Spectrum", "SPECTRUM", "Lemon Studio's spectrum analyzer", KNOBS,
    page 592.0 [Part::Picture("FREQUENCIES", "frequencies", 560.0, 220.0, frequencies), Part::Row, Part::Knobs("DISPLAY", 3), Part::Knobs("OPTIONS", 3)],
    sound |_, _| Through,
    // The version and three ints, then a byte for each switch.
    with { rings: true, fields: &[0, 1, 2, whole_byte(12), whole_byte(13), whole_byte(14)], blank: Some(blank) }
);

fn blank() -> Vec<u8> {
    let mut b: Vec<u8> = [1, 0, 64, 128].iter().flat_map(|v: &i32| v.to_le_bytes()).collect();
    b.extend([1, 1, 0]);
    b
}

const COLS: usize = 137;
/// Lines of the rolling picture.
const ROWS: usize = 66;
const WINDOW: usize = 4096;

/// The frequency at a place across: all of the way logarithmic at the full scale, linear at none.
fn hz(x: f32, scale: f32) -> f32 {
    scale * 20.0 * 1000f32.powf(x) + (1.0 - scale) * (20.0 + 19980.0 * x)
}

/// How high each column is, 0 to 1.
fn columns(x: &[f32], rate: f32, v: &[i32]) -> Vec<f32> {
    let l = levels_of(x, v[3] != 0);
    let scale = v[2].clamp(0, 128) as f32 / 128.0;
    // The middle shows 72 dB; a step either way is 0.75 dB of gain.
    let gain = (v[1].clamp(0, 128) - 64) as f32 * 0.75;
    (0..COLS)
        .map(|i| {
            let (a, b) = (i as f32 / COLS as f32, (i + 1) as f32 / COLS as f32);
            let db = 20.0 * between(&l, rate, hz(a, scale), hz(b, scale)).max(1e-7).log10();
            ((db + gain + 72.0) / 72.0).clamp(0.0, 1.0)
        })
        .collect()
}

fn frequencies(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let frames: Vec<[f32; 2]> = live.last(AFTER, WINDOW).collect();
    if frames.len() < WINDOW || live.rate <= 0.0 {
        return;
    }
    let part = |f: fn(&[f32; 2]) -> f32| columns(&frames.iter().map(f).collect::<Vec<_>>(), live.rate, v);
    let rows = if v[5] != 0 { vec![part(|f| f[0]), part(|f| f[1])] } else { vec![part(|f| 0.5 * (f[0] + f[1]))] };
    let area = Rect::new(r.x + 6.0, r.y + 6.0, 4.0 * COLS as f32, r.h - 24.0);
    let high = area.h / rows.len() as f32;
    // Each painting takes a step: held peaks sink a little, or the picture rolls on by a line.
    let size = if v[0] == 0 { COLS * rows.len() } else { COLS * rows.len() * ROWS };
    let kept = live.remember(|m| {
        if m.len() != size + 1 {
            *m = vec![0.0; size + 1];
        }
        let now = (live.heard[AFTER] % (1 << 22)) as f32;
        let moved = now != m[0];
        m[0] = now;
        let m = &mut m[1..];
        let new = rows.concat();
        if v[0] == 0 {
            m.iter_mut().zip(&new).for_each(|(k, n)| *k = n.max(*k - if moved { 0.004 } else { 0.0 }));
        } else if moved {
            m.copy_within(new.len().., 0);
            let at = m.len() - new.len();
            m[at..].copy_from_slice(&new);
        }
        m.to_vec()
    });
    for (k, row) in rows.iter().enumerate() {
        let foot = area.y + high * (k + 1) as f32;
        for (i, level) in row.iter().enumerate() {
            let x = area.x + 4.0 * i as f32;
            if v[0] == 0 {
                let h = level * (high - 4.0);
                c.fill_rect(Rect::new(x, foot - h, 3.0, h), brand::MAIN);
                if v[4] != 0 {
                    c.fill_rect(Rect::new(x, foot - kept[k * COLS + i] * (high - 4.0) - 1.0, 3.0, 1.0), brand::TEXT);
                }
                continue;
            }
            let h = (high - 3.0) / ROWS as f32;
            for t in 0..ROWS {
                let a = kept[(t * rows.len() + k) * COLS + i];
                if a > 0.03 {
                    c.fill_rect(Rect::new(x, foot - h * (ROWS - t) as f32, 4.0, h), brand::MAIN.with_alpha((255.0 * a * a) as u8));
                }
            }
        }
    }
    let scale = v[2].clamp(0, 128) as f32 / 128.0;
    let mut free = r.x;
    for (f, name) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10000.0, "10k"), (15000.0, "15k")] {
        let (mut a, mut b) = (0.0f32, 1.0f32);
        for _ in 0..20 {
            let mid = 0.5 * (a + b);
            if hz(mid, scale) < f { a = mid } else { b = mid }
        }
        let x = (area.x + a * area.w).round();
        if x < free {
            continue;
        }
        free = x + 28.0;
        c.fill_rect(Rect::new(x, area.y, 1.0, area.h), plug::GRID);
        c.text_center(Font::new(9), Rect::new(x - 16.0, r.bottom() - 15.0, 32.0, 12.0), plug::DIM, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sine_stands_in_its_column() {
        let x: Vec<f32> = (0..WINDOW).map(|i| (std::f32::consts::TAU * 1000.0 * i as f32 / 48000.0).sin()).collect();
        for scale in [0, 128] {
            let c = columns(&x, 48000.0, &[0, 64, scale, 1, 0, 0]);
            let top = c.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
            let s = scale as f32 / 128.0;
            let (a, b) = (hz(top as f32 / COLS as f32, s), hz((top + 1) as f32 / COLS as f32, s));
            assert!(a <= 1020.0 && b >= 980.0, "{scale}: {a} to {b}");
            assert!(c[top] > 0.97 && c[COLS - 1] < 0.1);
        }
    }

    /// The switches are the three bytes after the ints.
    #[test]
    fn the_saved_state_is_the_originals() {
        let mut b = blank();
        assert_eq!(b.len(), 19);
        assert_eq!(crate::params::values_of(SPEC, &b), [0, 64, 128, 1, 1, 0]);
        b[18] = 1;
        assert_eq!(crate::params::values_of(SPEC, &b)[5], 1);
    }
}
