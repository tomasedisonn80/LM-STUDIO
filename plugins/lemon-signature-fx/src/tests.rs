// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What holds for every signature effect.

use super::*;
use std::collections::HashSet;

#[test]
fn settings_have_their_own_ids_and_a_start_in_range() {
    for e in &EFFECTS {
        let s = e.spec;
        assert!(s.settings.len() <= lemon_small_fx::MAX, "{}", s.name);
        let ids: HashSet<_> = s.settings.iter().map(|s| s.id).collect();
        let names: HashSet<_> = s.settings.iter().map(|s| s.name).collect();
        assert_eq!((ids.len(), names.len()), (s.settings.len(), s.settings.len()), "{}", s.name);
        for k in s.settings {
            assert!(!k.id.is_empty() && k.range.0 <= k.start && k.start <= k.range.1, "{} {}", s.name, k.id);
        }
    }
    assert_eq!(EFFECTS.iter().map(|e| e.spec.name).collect::<HashSet<_>>().len(), 9);
}

#[test]
fn every_setting_has_a_control_and_every_control_a_setting() {
    // What the project keeps but nothing uses, and a port that only FL Studio's MIDI Out has.
    let without = |id: &str| id.starts_with("spare") || id == "port";
    for e in &EFFECTS {
        let shown: HashSet<_> = e.spec.controls.iter().flat_map(|c| match c.inner() {
            Control::Pad { x, y, .. } => vec![*x, *y],
            c => vec![c.id()],
        }).collect();
        for s in e.spec.settings {
            assert!(shown.contains(s.id) || without(s.id), "{}: {} has no control", e.spec.name, s.id);
        }
    }
}

#[test]
fn texts_are_read_back() {
    for e in &EFFECTS {
        for (k, s) in e.spec.settings.iter().enumerate() {
            let (lo, hi) = s.range;
            let step = ((hi - lo) / 97).max(1) as usize;
            for v in (lo..=hi).step_by(step).chain([hi, s.start]) {
                let t = (e.spec.text)(k, v);
                let back = (e.spec.parse)(k, &t).unwrap_or_else(|| panic!("{} {}: {t}", e.spec.name, s.id));
                assert_eq!((e.spec.text)(k, back), t, "{} {} {v} {back}", e.spec.name, s.id);
            }
        }
    }
}

#[test]
fn slots_come_back_as_they_were_and_changes_are_kept() {
    for e in &EFFECTS {
        let fl = (e.layout.blank)();
        let name = e.spec.name;
        let read = (e.layout.read)(&fl).unwrap_or_else(|| panic!("{name}: its own slot"));
        assert_eq!(read.len(), e.spec.settings.len(), "{name}");
        for (s, v) in e.spec.settings.iter().zip(&read) {
            assert!(*v >= s.range.0 && *v <= s.range.1, "{name} {}", s.id);
            assert!(*v == s.start || s.id == "notes-from" || s.id == "a-kind", "{name} {}: {v}", s.id);
        }
        let mut more = fl.clone();
        more.extend([7, 1, 2]);
        assert_eq!(e.slot_state(&e.plugin_state(&more)).unwrap(), more, "{name}");
        // Bytes that cannot be read are kept, and nothing breaks.
        assert_eq!(e.slot_state(&e.plugin_state(&[9; 3])).unwrap(), [9; 3], "{name}");
        for n in 0..fl.len().min(400) {
            let _ = e.slot_state(&e.plugin_state(&fl[..n]));
        }
        for (k, s) in e.spec.settings.iter().enumerate().filter(|(_, s)| s.id != "notes-from") {
            let to = if s.start == s.range.1 { s.range.0 } else { s.range.1 };
            let mut raw = e.layout.open(e.spec, &fl);
            // A rack's empty places have no settings to keep.
            for (i, s) in e.spec.settings.iter().enumerate().filter(|(_, s)| s.id.ends_with("-kind")) {
                state::put(&mut raw, 4 * i, s.range.0 + 1);
            }
            state::put(&mut raw, 4 * k, to);
            let saved = e.layout.save(e.spec, &raw);
            assert_eq!((e.layout.read)(&saved).unwrap()[k], to, "{name} {}", s.id);
        }
    }
}

#[test]
fn every_sound_stays_finite_at_the_ends_of_its_settings() {
    for e in &EFFECTS {
        for end in 0..3 {
            let v: Vec<i32> = e.spec.settings.iter().map(|s| [s.range.0, s.start, s.range.1][end]).collect();
            for rate in [44100, 96000] {
                let mut s = (e.spec.sound)(rate, &v);
                let mut n = kit::Noise::new(5);
                for _ in 0..40 {
                    let mut l: Vec<f32> = (0..700).map(|_| n.next() * 0.7).collect();
                    let mut r = l.clone();
                    s.process(&mut l, &mut r);
                    assert!(l.iter().chain(&r).all(|v| v.is_finite() && v.abs() < 1e4), "{} {end}", e.spec.name);
                }
            }
        }
    }
}

/// Settings for the editor to show.
struct Shown(&'static Spec, Vec<i32>);

impl lemon_small_fx::view::Model for Shown {
    fn norm(&self, id: &str) -> f32 {
        let (lo, hi) = self.0.settings[self.0.index(id).unwrap()].range;
        (self.plain(id) - lo as f32) / (hi - lo).max(1) as f32
    }
    fn plain(&self, id: &str) -> f32 {
        self.1[self.0.index(id).unwrap()] as f32
    }
    fn text(&self, id: &str) -> String {
        let k = self.0.index(id).unwrap();
        (self.0.text)(k, self.1[k])
    }
}

/// The settings that bring out each set of controls that depends on another setting.
fn scenes(e: &Effect) -> Vec<Vec<i32>> {
    let s = e.spec;
    let mut all = vec![s.start()];
    let on: HashSet<usize> = s.controls.iter().filter_map(|c| match c {
        Control::When { setting, .. } => Some(*setting),
        _ => None,
    }).collect();
    for k in on {
        for v in s.settings[k].range.0..=s.settings[k].range.1 {
            let mut to = s.start();
            to[k] = v;
            all.push(to);
        }
    }
    // The distortion module's own models.
    if let Some(k) = s.index("a-model") {
        for v in 0..=s.settings[k].range.1 {
            let mut to = s.start();
            to[k] = v;
            all.push(to);
        }
    }
    all
}

fn painted(e: &Effect, v: &[i32], scale: f32) -> (os_ui::Canvas, Vec<lemon_small_fx::view::Hit>) {
    let (w, h) = e.spec.size;
    let mut c = os_ui::Canvas::new((w as f32 * scale) as u32, (h as f32 * scale) as u32, scale).unwrap();
    let raw = e.layout.open(e.spec, &(e.layout.blank)());
    let state = lemon_small_fx::view::ViewState { raw, settings: v.to_vec(), ..Default::default() };
    let hits = lemon_small_fx::view::paint(e.spec, &mut c, &os_plugkit::palette(), &Shown(e.spec, v.to_vec()), &state, "A hint");
    (c, hits)
}

#[test]
fn no_control_lies_over_another_or_outside_the_editor() {
    let mut bad = std::collections::BTreeSet::new();
    for e in &EFFECTS {
        let (w, h) = (e.spec.size.0 as f32, e.spec.size.1 as f32);
        for v in scenes(e) {
            let (_, hits) = painted(e, &v, 1.0);
            for (i, a) in hits.iter().enumerate() {
                if a.r.x < 0.0 || a.r.y < 0.0 || a.r.right() > w || a.r.bottom() > h {
                    bad.insert(format!("{}: {:?} is outside", e.spec.name, a));
                }
                for b in &hits[..i] {
                    let wide = a.r.right().min(b.r.right()) - a.r.x.max(b.r.x);
                    let high = a.r.bottom().min(b.r.bottom()) - a.r.y.max(b.r.y);
                    if wide > 1.0 && high > 1.0 {
                        bad.insert(format!("{}: {:?} {:?} by {wide} x {high}", e.spec.name, a.t, b.t));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

/// `SIGNATURE_PNG=<dir> cargo test -p lemon-signature-fx -- --ignored`: the editors as PNGs.
#[test]
#[ignore]
fn render_editors() {
    let Some(dir) = std::env::var_os("SIGNATURE_PNG") else { return };
    for e in &EFFECTS {
        let mut v = e.spec.start();
        // One of each kind in the racks.
        for (i, (k, _)) in e.spec.settings.iter().enumerate().filter(|(_, s)| s.id.ends_with("-kind") || s.id.starts_with("type")).enumerate() {
            v[k] = i as i32 + 1;
        }
        let (c, _) = painted(e, &v, 2.0);
        let (w, h) = (e.spec.size.0 * 2, e.spec.size.1 * 2);
        let mut px = vec![0u32; (w * h) as usize];
        c.copy_to_xrgb(&mut px);
        let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
        for (o, p) in pm.data_mut().chunks_mut(4).zip(&px) {
            o.copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
        }
        pm.save_png(std::path::Path::new(&dir).join(format!("{}.png", e.spec.word))).unwrap();
    }
}
