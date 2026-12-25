// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Hearing a factory preset before it is in the project: a built-in instrument of its own plays one note with it, off
//! the audio thread, and the preview stream plays the result.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use os_engine::instrument::{Instrument, TransportInfo};
use os_engine::sample::Sample;

use crate::plugins::Plugins;
use crate::presets;
use crate::transport::Transport;

const RATE: u32 = 48000;
const BLOCK: usize = 256;
/// How long the note is held, and how long it is heard at most, in seconds.
const HELD: f64 = 1.2;
const HEARD: f64 = 3.0;

/// The keys a factory preset is meant for: low ones for a bass, the drums of a kit one after another.
pub fn keys(plugin: &str, category: &str) -> Vec<u8> {
    match (plugin, category) {
        ("Lemon Drumhead", "Loops") => vec![84],
        ("Lemon Drumhead", _) => (36..52).collect(),
        // Lemon Trio's basses have their octave in the oscillators.
        (p, "Bass") if p != "Lemon Trio" => vec![36],
        _ => vec![60],
    }
}

/// The preset file at `path` of the built-in instrument `plugin`, played on `keys`, at `volume`.
pub fn render(plugin: &str, path: &Path, keys: &[u8], volume: f32) -> Result<Sample, String> {
    let mut plugins = Plugins::builtins();
    plugins.set_rate(RATE);
    let index = plugins.index_of(plugin).ok_or_else(|| format!("no built-in instrument {plugin}"))?;
    plugins.create_with(0, index, None)?;
    let d = plugins.descriptor(0).ok_or("the instrument did not start")?;
    let taken = match presets::load(path, &d.uid())?.1 {
        presets::Body::State(state) => plugins.set_state(0, &state),
        presets::Body::Params(list) => plugins.apply_params(0, &list).is_some(),
    };
    if !taken {
        return Err(format!("{plugin} does not take the preset"));
    }
    let shared = plugins.hosted.get(&0).ok_or("the instrument did not start")?.plugin.clone();
    let mut p = shared.lock().map_err(|_| "the instrument stopped")?;
    let blocks = (HEARD * f64::from(RATE)) as usize / BLOCK;
    let each = HELD / keys.len().max(1) as f64;
    let at = |t: f64| (t * f64::from(RATE)) as usize / BLOCK;
    let (mut left, mut right) = (vec![0.0f32; blocks * BLOCK], vec![0.0f32; blocks * BLOCK]);
    for (b, (l, r)) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)).enumerate() {
        for (i, &k) in keys.iter().enumerate() {
            if at((i as f64 + 0.95) * each) == b {
                p.note_off(0, k);
            }
            if at(i as f64 * each) == b {
                p.note_on(0, k, 0.78);
            }
        }
        let beats = (b * BLOCK) as f64 * 2.0 / f64::from(RATE);
        let bar = (beats / 4.0).floor();
        p.transport(&TransportInfo { playing: true, tempo: 120.0, frame: (b * BLOCK) as u64, beats, bar_start: bar * 4.0, bar: bar as i32, numerator: 4, denominator: 4, looping: None });
        Instrument::process(&mut *p, RATE, l, r);
    }
    drop(p);
    // Faded out where it is cut.
    let (n, fade) = (left.len(), RATE as usize / 5);
    for (i, v) in left.iter_mut().enumerate().chain(right.iter_mut().enumerate()) {
        *v *= volume * ((n - i) as f32 / fade as f32).min(1.0);
    }
    Ok(Sample::new(RATE, left, right))
}

/// Plays the preset on the preview stream as soon as it is rendered, unless another has been asked for by then.
pub fn play(transport: &Transport, plugin: &'static str, category: &'static str, path: PathBuf, volume: f32) {
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let mine = ASKED.fetch_add(1, Ordering::Relaxed) + 1;
    let send = transport.previewer();
    std::thread::spawn(move || {
        // Dots passed quickly are not rendered.
        std::thread::sleep(std::time::Duration::from_millis(15));
        if ASKED.load(Ordering::Relaxed) != mine {
            return;
        }
        if let Ok(sample) = render(plugin, &path, &keys(plugin, category), volume)
            && ASKED.load(Ordering::Relaxed) == mine
        {
            send(sample);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preset_is_heard_and_fades() {
        let (plugin, category, path) = presets::factory_files().into_iter().find(|f| f.0 == "Lemon Trio").expect("a preset");
        let sample = render(plugin, &path, &keys(plugin, category), 0.5).expect("it plays");
        let (mut l, mut r) = (vec![0.0; sample.frames()], vec![0.0; sample.frames()]);
        sample.copy_range_f32(0, &mut l, &mut r);
        assert!(l.iter().any(|v| v.abs() > 0.01));
        assert!(l.last().is_some_and(|v| v.abs() < 1e-3));
    }
}
