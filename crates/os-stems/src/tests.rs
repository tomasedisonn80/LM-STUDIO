// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

use super::*;

/// The four-stem model from the folder `OPENSTUDIO_STEM_MODEL`; the tests that need it pass without it.
fn model() -> Option<Model> {
    let dir = std::env::var_os("OPENSTUDIO_STEM_MODEL")?;
    Some(Model::load(Kind::Four, Path::new(&dir)).expect("the model loads"))
}

/// The six-stem model, from the folder `OPENSTUDIO_STEM_MODEL_6`.
fn six() -> Option<Model> {
    let dir = std::env::var_os("OPENSTUDIO_STEM_MODEL_6")?;
    Some(Model::load(Kind::Six, Path::new(&dir)).expect("the model loads"))
}

#[test]
fn the_filter_gives_each_place_to_the_stem_that_is_there_and_adds_up_to_the_mix() {
    let frames = 40;
    let mut mix = vec![[0.0f32; 2]; frames * 2 * BINS];
    let mut est: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; mix.len()]);
    for (i, m) in mix.iter_mut().enumerate() {
        *m = [(i as f32 * 0.7).sin() * 30.0, (i as f32 * 1.3).cos() * 30.0];
        // Every bin belongs to one stem.
        est[i % BINS % 4][i] = m[0].hypot(m[1]);
    }
    let out = wiener(&mix, std::array::from_fn(|j| &est[j][..]));
    for (i, m) in mix.iter().enumerate() {
        let own = out[i % BINS % 4][i];
        let sum = out.iter().fold([0.0f32; 2], |s, o| [s[0] + o[i][0], s[1] + o[i][1]]);
        assert!((own[0] - m[0]).hypot(own[1] - m[1]) < 0.3, "{own:?} {m:?}");
        assert!((sum[0] - m[0]).hypot(sum[1] - m[1]) < 0.3);
    }
}

#[test]
fn work_is_shared_out_in_order() {
    assert_eq!(parallel(9, 4, |i| i * i), (0..9).map(|i| i * i).collect::<Vec<_>>());
    assert!(parallel(0, 4, |i| i).is_empty());
}

#[test]
fn a_file_that_is_not_the_published_one_is_refused() {
    let dir = std::env::temp_dir().join(format!("os-stems-{}", std::process::id()));
    for (kind, files) in [(Kind::Four, 4), (Kind::Six, 5)] {
        assert!(weights::install(&dir, &kind.files()[0], b"something else").is_err());
        assert_eq!(weights::missing(kind, &dir).len(), files);
        assert!(Model::load(kind, &dir).is_err());
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Against the original implementation: `folder` has `mix.f32` and one file per stem in `names`, stereo interleaved at
/// 44.1 kHz, the stems made by the original from the mix.
fn compare(model: &Model, folder: &std::ffi::OsStr, names: &[&str]) {
    let read = |name: &str| -> [Vec<f32>; 2] {
        let bytes = std::fs::read(Path::new(folder).join(format!("{name}.f32"))).expect("the reference is there");
        let v: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        [0, 1].map(|c| v.iter().skip(c).step_by(2).copied().collect())
    };
    let [l, r] = read("mix");
    let start = std::time::Instant::now();
    let stems = model.estimate(&l, &r, RATE, 4, &Cancel::default(), &|_| ()).expect("not cancelled");
    println!("{:.1} s of sound in {:.1} s", l.len() as f64 / f64::from(RATE), start.elapsed().as_secs_f64());
    let power = |x: &mut dyn Iterator<Item = f32>| x.map(|v| f64::from(v).powi(2)).sum::<f64>() + 1e-12;
    let mix = power(&mut l.iter().chain(&r).copied());
    for (stem, name) in stems.iter().zip(names) {
        let want = read(name);
        let off: f64 = (0..2).map(|c| power(&mut stem[c].iter().zip(&want[c]).map(|(a, b)| a - b))).sum();
        let db = |of: f64| 10.0 * (off / of).log10();
        println!("{name}: difference {:.1} dB, {:.1} dB below the mix", db((0..2).map(|c| power(&mut want[c].iter().copied())).sum()), -db(mix));
        assert!(db(mix) < -60.0, "{name}");
    }
}

/// `OPENSTUDIO_STEM_REFERENCE`: a folder for [`compare`], made by Open-Unmix.
#[test]
fn stems_match_the_original_implementation() {
    let (Some(model), Some(dir)) = (model(), std::env::var_os("OPENSTUDIO_STEM_REFERENCE")) else { return };
    compare(&model, &dir, &["vocals", "drums", "bass", "other"]);
}

/// `OPENSTUDIO_STEM_REFERENCE_6`: a folder for [`compare`] with 10 s of sound, made by the model's own code.
#[test]
fn six_stems_match_the_original_implementation() {
    let (Some(model), Some(dir)) = (six(), std::env::var_os("OPENSTUDIO_STEM_REFERENCE_6")) else { return };
    compare(&model, &dir, &["vocals", "drums", "bass", "guitar", "piano"]);
}

#[test]
fn six_stems_of_any_length_come_back_whole() {
    let Some(model) = six() else { return };
    for n in [1usize, 900, 470_000] {
        let l: Vec<f32> = (0..n).map(|i| ((i as f32 * 0.03).sin() + (i as f32 * 0.11).sin()) * 0.2).collect();
        let stems = model.separate(&l, &l, RATE, 4, &Cancel::default(), &|_| ()).expect("not cancelled");
        assert_eq!(stems.len(), Kind::Six.stems().len());
        assert!(stems.iter().flatten().all(|s| s.len() == n && s.iter().all(|v| v.is_finite())));
        let off = (0..n).map(|i| (stems.iter().map(|s| s[0][i]).sum::<f32>() - l[i]).abs()).fold(0.0f32, f32::max);
        assert!(off < 1e-5, "{off}");
    }
}

#[test]
fn a_long_sound_at_another_rate_comes_back_at_its_length_and_adds_up() {
    let Some(model) = model() else { return };
    let rate = 48_000;
    let n = (PIECE * HOP + 90_000) * 48 / 44;
    let l: Vec<f32> = (0..n).map(|i| ((i as f32 * 0.03).sin() + (i as f32 * 0.11).sin()) * 0.2).collect();
    let r: Vec<f32> = l.iter().map(|v| v * 0.6).collect();
    let stems = model.separate(&l, &r, rate, 4, &Cancel::default(), &|_| ()).expect("not cancelled");
    assert!(stems.iter().all(|s| s[0].len() == n && s[1].len() == n));
    let off = (0..n).map(|i| (stems.iter().map(|s| s[0][i]).sum::<f32>() - l[i]).abs()).fold(0.0f32, f32::max);
    assert!(off < 1e-5, "{off}");
}

#[test]
fn a_cancelled_separation_gives_nothing() {
    let Some(model) = model() else { return };
    let cancel = Cancel::default();
    cancel.set();
    assert!(model.separate(&[0.1; 50_000], &[0.1; 50_000], RATE, 2, &cancel, &|_| ()).is_none());
}
