// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the manual says of Edison's tools, measured on Tesla's document without its window.

use tesla::doc::{Assign, Doc, Paste};
use tesla::rework::{Claw, LoopTune, export_regions};
use tesla::sample::{Format, Sample};
use tesla::spectral::Curve;
use tesla::wav;

use super::{Check, Outcome, behaves};

const RATE: u32 = 8000;
const AREA: &str = "Audio editing";

fn doc(ch: Vec<f32>) -> Doc {
    let mut d = Doc::default();
    d.load(Sample::from_channels(RATE, vec![ch], Format::Float32), "test.wav");
    d.view.clickfree = false;
    d
}

fn tone(hz: f64, frames: usize) -> Vec<f32> {
    (0..frames).map(|i| (0.5 * (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32).collect()
}

/// How much of `hz` is in `x`: its amplitude.
fn level(x: &[f32], hz: f64) -> f64 {
    let (mut re, mut im) = (0.0, 0.0);
    for (i, v) in x.iter().enumerate() {
        let (s, c) = (std::f64::consts::TAU * hz * i as f64 / f64::from(RATE)).sin_cos();
        re += f64::from(*v) * c;
        im += f64::from(*v) * s;
    }
    2.0 * re.hypot(im) / x.len() as f64
}

/// Eight beats at 120 BPM, each a constant of its own.
fn beats() -> Doc {
    let mut d = doc((0..32000).map(|i| (i / 4000 + 1) as f32 / 10.0).collect());
    std::sync::Arc::make_mut(&mut d.sample).tempo = 120.0;
    d
}

pub fn checks() -> Vec<Check> {
    let mut list = Vec::new();
    let mut add = |id: &str, page: &str, expected: &str, measure: fn() -> Result<Outcome, String>| {
        list.push(behaves(&format!("editor.{id}"), AREA, &format!("plugins/{page}.htm"), expected, move |_| measure()));
    };
    add("claw", "editortool_claw", "the claw machine removes a beat of every period, and can stretch the rest over the gap", || {
        let mut d = beats();
        if !d.claw(&Claw::default()) {
            return Err("nothing changed".into());
        }
        let heard: Vec<i32> = d.sample.ch[0].chunks(4000).map(|c| (c[2000] * 10.0).round() as i32).collect();
        let mut full = beats();
        full.claw(&Claw { amount: 1.0, ..Claw::default() });
        Ok(Outcome { pass: heard == [1, 2, 3, 5, 6, 7] && full.frames() == 32000, measured: format!("beats {heard:?} stay; stretched, {} of 32000 frames", full.frames()) })
    });
    add("tune-loop", "editortool_looptuner", "the loop tuner's crossfade joins the loop's end to its start", || {
        let mut d = doc((0..RATE).map(|i| i as f32 / RATE as f32 - 0.5).collect());
        d.select(2000, 5999);
        let jump = |d: &Doc, (a, b): (usize, usize)| f64::from((d.sample.ch[0][b] - d.sample.ch[0][a]).abs());
        let before = jump(&d, (2000, 5999));
        d.tune_loop(&LoopTune::default());
        let looped = d.sample.looped.ok_or("no loop was set")?;
        let after = jump(&d, looped);
        Ok(Outcome { pass: before > 0.4 && after < 0.01, measured: format!("the step at the loop goes from {before:.3} to {after:.4}") })
    });
    add("lossy-normalize", "Edison", "Lossy normalize turns the phase for a few dB more than Normalize", || {
        let x: Vec<f32> = (0..8000).map(|i| (1..8).map(|k| (std::f32::consts::TAU * 100.0 * k as f32 * i as f32 / RATE as f32).cos()).sum::<f32>() * 0.05).collect();
        let loud = |s: &Sample| crate::compare::db(crate::compare::rms(&s.ch[0]));
        let (mut plain, mut lossy) = (doc(x.clone()), doc(x));
        plain.tool("", |s, a, b| {
            tesla::tools::normalize(s, a, b);
        });
        lossy.tool("", |s, a, b| {
            tesla::rework::lossy_normalize(s, a, b);
        });
        let gain = loud(&lossy.sample) - loud(&plain.sample);
        Ok(Outcome { pass: gain > 0.5 && lossy.sample.peak(0, 7999) <= 1.0001, measured: format!("{gain:+.1} dB") })
    });
    add("paste-spectral", "Edison", "Paste mix (spectral) mixes the clipboard in by an EQ curve", || {
        let mut d = doc(tone(200.0, 16000));
        d.sel = None;
        let mut curve = Curve::flat();
        // The clipboard above about 630 Hz, the sample below.
        curve.move_point(0, 0.0, 0.0);
        let last = curve.points().len() - 1;
        curve.move_point(last, 1.0, 1.0);
        curve.insert(0.49, 0.0);
        curve.insert(0.51, 1.0);
        let clip = Sample::from_channels(RATE, vec![tone(200.0, 16000).iter().map(|v| -v).zip(tone(2000.0, 16000)).map(|(a, b)| a + b).collect()], Format::Float32);
        if !d.paste_spectral(&clip, &curve) {
            return Err("nothing was pasted".into());
        }
        let x = &d.sample.ch[0][4000..12000];
        let (low, high) = (level(x, 200.0), level(x, 2000.0));
        Ok(Outcome { pass: (low - 0.5).abs() < 0.03 && (high - 0.5).abs() < 0.03, measured: format!("low tone {low:.2} from the sample, high tone {high:.2} from the clipboard") })
    });
    add("paste-stretch", "Edison", "Paste stretch and Paste replace (drum) fit the clipboard to the selection", || {
        let clip = Sample::from_channels(RATE, vec![tone(400.0, 4000)], Format::Float32);
        let mut out = Vec::new();
        for mode in [Paste::Stretch, Paste::Drum] {
            let mut d = doc(vec![0.0; 16000]);
            d.select(4000, 11999);
            d.paste(&clip, mode);
            let x = &d.sample.ch[0];
            out.push((x.len(), level(&x[5000..11000], 400.0), x[..4000].iter().chain(&x[12000..]).all(|v| *v == 0.0)));
        }
        let pass = out.iter().all(|&(n, _, clean)| n == 16000 && clean) && out[0].1 > 0.4;
        Ok(Outcome { pass, measured: format!("half a second fills one second at the same pitch, level {:.2}", out[0].1) })
    });
    add("trigger-notes", "Edison", "trigger notes can be given to all regions: whole keyboard, white or black notes, none", || {
        let mut d = beats();
        for i in 0..4 {
            d.select(i * 4000, i * 4000 + 3999);
            d.add_cue("Hit", true);
        }
        let mut given = |to| {
            d.assign_notes(to);
            d.sample.cues.iter().map(|c| c.note).collect::<Vec<_>>()
        };
        let (white, black, none) = (given(Assign::White), given(Assign::Black), given(Assign::None));
        let pass = white == [60, 62, 64, 65].map(Some) && black == [61, 63, 66, 68].map(Some) && none == [None; 4];
        Ok(Outcome { pass, measured: format!("white {white:?}, black {black:?}") })
    });
    add("export-regions", "Edison", "Export regions writes a file per region; for a sampler with the root note in the name and the file", || {
        let mut d = beats();
        d.select(4000, 7999);
        d.add_cue("Snare", true);
        let id = d.sample.cues[0].id;
        d.set_cue_note(id, Some(38));
        let dir = std::env::temp_dir().join(format!("lemon-parity-regions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let read = |sampler, name: &str| {
            let (folder, _) = export_regions(&d.sample, &dir.join("Beat.wav"), sampler).map_err(|e| e.to_string())?;
            wav::read(&std::fs::read(folder.join(name)).map_err(|e| format!("{name}: {e}"))?)
        };
        let got = read(true, "Snare D3.wav").and_then(|s| Ok((s, read(false, "Snare.wav")?)));
        let _ = std::fs::remove_dir_all(&dir);
        let (sampler, common) = got?;
        Ok(Outcome { pass: sampler.note == 38 && sampler.frames() == 4000 && common.frames() == 4000, measured: format!("Snare D3.wav with note {}, Snare.wav without", sampler.note) })
    });
    list
}
