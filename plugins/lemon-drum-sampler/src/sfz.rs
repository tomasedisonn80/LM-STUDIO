// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The kit as an SFZ file, the open text format other samplers read, with its samples copied into a folder beside it.

use std::collections::HashMap;
use std::fmt::Write;
use std::io;
use std::path::{Path, PathBuf};

use crate::dsp;
use crate::params::DrumParams;
use crate::state::{State, SW_MUTE, SW_TAKE_TURNS};
use crate::Shared;

/// The kit's text: a region for each layer with a sample `sample(n)` names (`n` counts all layers in the state's order).
/// Muted pads are left out.
pub fn text(st: &State, sample: &mut dyn FnMut(usize, &str) -> Option<String>) -> String {
    let mut out = String::from("// Saved by Lemon Drum Sampler\n");
    let mut n = 0;
    for p in st.pads() {
        let first = n;
        n += p.layers.len();
        if p.switches & SW_MUTE != 0 || !(0..128).contains(&p.key) {
            continue;
        }
        let regions: Vec<_> = p.sounding().filter_map(|(j, l)| Some((l, sample(first + j, &l.path)?))).collect();
        if regions.is_empty() {
            continue;
        }
        let _ = write!(out, "\n<group> key={} loop_mode=one_shot", p.key);
        if p.cut >= 0 {
            let _ = write!(out, " group={}", p.cut + 1);
        }
        if p.cut_by >= 0 {
            let _ = write!(out, " off_by={}", p.cut_by + 1);
        }
        let _ = writeln!(out, "{}", if p.name.is_empty() { String::new() } else { format!(" group_label={}", p.name.replace(['\n', '\r'], " ")) });
        // Layers in turn: SFZ counts within those that play at the same velocity.
        let same = |a: &crate::state::Layer, b: &crate::state::Layer| (a.vel_lo, a.vel_hi) == (b.vel_lo, b.vel_hi);
        for (i, (l, file)) in regions.iter().enumerate() {
            let (pan, gain) = dsp::pan_pair(dsp::pan_of(p.pan), dsp::pan_of(l.pan));
            let gain = f64::from(dsp::pad_gain(p.volume) * dsp::layer_gain(l.volume) * gain);
            let cents = (dsp::tune_cents(p.tune) + dsp::tune_cents(l.tune)).round() as i32;
            // A high end below 127 is the first velocity that no longer plays.
            let hi = if l.vel_hi >= 127 { 127 } else { l.vel_hi - 1 };
            if hi < l.vel_lo {
                continue;
            }
            let _ = write!(
                out,
                "<region> lovel={} hivel={hi} volume={:.2} pan={:.0} transpose={} tune={}",
                l.vel_lo.max(1),
                (20.0 * gain.max(1e-7).log10()).clamp(-144.0, 6.0),
                pan * 100.0,
                cents / 100,
                cents % 100,
            );
            let mates = regions.iter().filter(|r| same(r.0, l)).count();
            if p.switches & SW_TAKE_TURNS != 0 && mates > 1 {
                let place = regions[..i].iter().filter(|r| same(r.0, l)).count() + 1;
                let _ = write!(out, " seq_length={mates} seq_position={place}");
            }
            let _ = writeln!(out, " sample={file}");
        }
    }
    out
}

/// Saves the kit at `path` and copies its samples into "<name> samples" beside it. Returns how many samples were
/// missing.
pub fn save(params: &DrumParams, path: &Path) -> io::Result<usize> {
    let path = if path.extension().is_some() { path.to_path_buf() } else { path.with_extension("sfz") };
    let folder = format!("{} samples", path.file_stem().unwrap_or_default().to_string_lossy());
    let dir = path.with_file_name(&folder);
    let mut copied: HashMap<PathBuf, String> = HashMap::new();
    let (mut missing, mut failed) = (0, None);
    let text = text(&params.state(), &mut |n, stored| {
        let file = PathBuf::from(Shared::file_for(params, n, stored));
        if let Some(name) = copied.get(&file) {
            return Some(format!("{folder}/{name}"));
        }
        if !file.is_file() {
            missing += 1;
            return None;
        }
        let name = file.file_name()?.to_string_lossy().into_owned();
        let wave = match std::fs::read(&file) {
            Ok(wave) => wave,
            Err(e) => {
                failed.get_or_insert(e);
                return None;
            }
        };
        // Samples of the same name stay apart, and a file already in the folder is never replaced by another: it may
        // be one this kit plays.
        let name = (1..)
            .map(|k| if k == 1 { name.clone() } else { format!("{k} {name}") })
            .find(|name| match std::fs::read(dir.join(name)) {
                Ok(there) => there == wave,
                Err(_) => !copied.values().any(|c| c.eq_ignore_ascii_case(name)),
            })?;
        let to = dir.join(&name);
        if !to.exists() && let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&to, &wave)) {
            failed.get_or_insert(e);
            return None;
        }
        copied.insert(file, name.clone());
        Some(format!("{folder}/{name}"))
    });
    if let Some(e) = failed {
        return Err(e);
    }
    std::fs::write(&path, text)?;
    Ok(missing)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state;

    #[test]
    fn a_kit_is_saved_with_its_samples() {
        let dir = std::env::temp_dir().join(format!("lemon-sfz-{}", std::process::id()));
        for (d, amp) in [("a", 0.2), ("b", 0.6)] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            let w = crate::tests::wav(&format!("sfz-{d}"), amp);
            std::fs::rename(&w, dir.join(d).join("Hit.wav")).unwrap();
        }
        let params = DrumParams::default();
        let mut st = State::default();
        for (j, d) in ["a", "b"].into_iter().enumerate() {
            st.load_layer(0, j, &dir.join(d).join("Hit.wav").to_string_lossy());
        }
        st.spread_even(0);
        st.set_pad(0, state::PAD_CUT, 0);
        st.set_pad(0, state::PAD_TUNE, 16);
        st.set_name(0, "Snare");
        st.set_sample(2, "nowhere.wav");
        params.set_raw(st.to_bytes());
        let to = dir.join("My kit.sfz");
        assert_eq!(save(&params, &to).unwrap(), 1);
        let text = std::fs::read_to_string(&to).unwrap();
        assert!(text.contains("<group> key=37 loop_mode=one_shot group=1 group_label=Snare\n"), "{text}");
        assert!(text.contains("lovel=1 hivel=63 ") && text.contains("lovel=64 hivel=127 "), "{text}");
        assert!(text.contains("transpose=1 tune=50") && text.contains("sample=My kit samples/2 Hit.wav\n"), "{text}");
        let copy = |n: &str| std::fs::read(dir.join("My kit samples").join(n)).unwrap();
        assert_ne!(copy("Hit.wav"), copy("2 Hit.wav"));
        // Another kit saved there leaves the samples of the first alone.
        let first = copy("Hit.wav");
        st.set_sample(0, &dir.join("My kit samples/2 Hit.wav").to_string_lossy());
        st.set_sample(1, &dir.join("b/Hit.wav").to_string_lossy());
        params.set_raw(st.to_bytes());
        save(&params, &to).unwrap();
        assert_eq!(copy("Hit.wav"), first);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
