// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The host against real Audio Units: the ones every Mac has.

use std::path::Path;
use std::sync::Arc;

use os_host::{Library, SharedPlugin};

use crate::id::fourcc;
use crate::{Code, Component};

fn apple(kind: &[u8; 4], subtype: &[u8; 4]) -> SharedPlugin {
    let c: Arc<Component> = Component::load(Path::new("/System/Library/Components/CoreAudio.component")).expect("the system's units");
    let id = Code { kind: fourcc(kind), subtype: fourcc(subtype), manufacturer: fourcc(b"appl") }.id();
    let d = c.plugins().iter().find(|d| d.id == id).unwrap_or_else(|| panic!("{id} is not in {:?}", c.plugins().iter().map(|d| &d.name).collect::<Vec<_>>())).clone();
    assert!(!d.name.is_empty() && d.vendor == "Apple", "{d:?}");
    c.create(&id).unwrap()
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0, |m, x| m.max(x.abs()))
}

#[test]
fn the_systems_low_pass_filters() {
    let p = apple(b"aufx", b"lpas");
    let mut p = p.lock().unwrap();
    assert!(p.activate(48000));
    let cutoff = (0..p.param_count()).filter_map(|i| p.param_info(i)).find(|i| i.unit == "Hz").expect("a cutoff");
    // 6 kHz, at the lowest cutoff and at the highest. (Not half the sample rate, which such a filter never lets through.)
    let mut level = |v: f64| {
        assert!(p.set_param(cutoff.id, v));
        let mut out = 0.0;
        for _ in 0..20 {
            let mut l: Vec<f32> = (0..512).map(|i| 0.5 * (i as f32 * std::f32::consts::FRAC_PI_4).sin()).collect();
            let mut r = l.clone();
            p.process_fx(48000, &mut l, &mut r);
            out = peak(&l).max(peak(&r));
        }
        out
    };
    let (low, high) = (level(0.0), level(1.0));
    assert!(low < 0.01 && high > 0.05, "{low} {high}");
    assert!(p.param_text(cutoff.id, 0.5).is_some_and(|t| !t.is_empty()));
    // The state brings the parameter back.
    let state = p.save_state().unwrap();
    assert!(p.set_param(cutoff.id, 0.25));
    assert!(p.load_state(&state));
    assert!(p.param_value(cutoff.id).unwrap() > 0.99);
}

#[test]
fn the_systems_synthesizer_plays() {
    let p = apple(b"aumu", b"dls ");
    let mut p = p.lock().unwrap();
    assert!(p.activate(44100));
    let play = |p: &mut dyn os_host::Plugin| {
        let mut out = 0.0f32;
        for _ in 0..40 {
            let (mut l, mut r) = (vec![0.0; 512], vec![0.0; 512]);
            p.process(44100, &mut l, &mut r);
            out = out.max(peak(&l)).max(peak(&r));
        }
        out
    };
    assert!(play(&mut *p) < 1e-3, "silent before a note");
    p.note_on(100, 60, 0.8);
    assert!(play(&mut *p) > 0.01, "a note sounds");
    p.reset();
    play(&mut *p);
    assert!(play(&mut *p) < 1e-3, "silent after Stop");
}
