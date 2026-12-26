// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes the factory presets of `effect_presets.txt` into `factory-presets/` (see its README):
//!
//! ```text
//! cargo run --release -p os-session --example effect_presets            # every preset
//! cargo run --release -p os-session --example effect_presets -- --list  # the plugins' settings
//! ```
//!
//! `[Plugin]` starts a plugin's list, and a line is `path | setting = value ; ...`: a setting's id and its value as the
//! editor shows it. What a line leaves out is a new instance's. `path` is the preset's name, with its category.

use std::path::Path;

use lemon_small_fx::{
    chorus, fast_distortion, filter, flanger, phaser, soft_clipper, stereo_enhancer, stereo_shaper,
    transient_processor, Spec,
};

const SPECS: &str = include_str!("effect_presets.txt");

fn specs() -> [&'static Spec; 9] {
    [
        flanger::SPEC,
        phaser::SPEC,
        stereo_shaper::SPEC,
        transient_processor::SPEC,
        fast_distortion::SPEC,
        chorus::SPEC,
        filter::SPEC,
        stereo_enhancer::SPEC,
        soft_clipper::SPEC,
    ]
}

fn main() {
    if std::env::args().any(|a| a == "--list") {
        for spec in specs() {
            println!("[{}]", spec.name);
            for (k, s) in spec.settings.iter().enumerate() {
                let (a, b) = s.range;
                let show = |v| (spec.text)(k, v);
                println!(
                    "  {} ({}..{}): {} | {} | {} start {}",
                    s.id,
                    a,
                    b,
                    show(a),
                    show(a + (b - a) / 2),
                    show(b),
                    show(s.start)
                );
            }
        }
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("factory-presets");
    let mut spec: Option<&Spec> = None;
    for line in SPECS.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            spec = Some(specs().into_iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no plugin {name}")));
            let _ = std::fs::remove_dir_all(root.join(name));
            continue;
        }
        let spec = spec.expect("a plugin first");
        let (path, set) = line.split_once('|').unwrap_or((line, ""));
        let mut v = spec.start();
        for w in set.split(';').map(str::trim).filter(|w| !w.is_empty()) {
            let (id, text) = w.split_once('=').unwrap_or_else(|| panic!("{path}: {w}"));
            let k = spec
                .settings
                .iter()
                .position(|s| s.id == id.trim())
                .unwrap_or_else(|| panic!("{}: no setting {id}", spec.name));
            v[k] = (spec.parse)(k, text.trim()).unwrap_or_else(|| panic!("{}/{path}: {w}", spec.name));
        }
        let mut out = format!(
            "OSPRESET 1\nplugin={0}\tid=clap:org.lemonstudio.{1}\tformat=clap\tbody=params\n# Lemon Studio's own (CC0 1.0); from examples/effect_presets.txt.\n",
            spec.name,
            spec.name.to_lowercase().replace(' ', "-")
        );
        for (s, v) in spec.settings.iter().zip(&v) {
            out.push_str(&format!("{} = {}\n", s.name, v - s.range.0));
        }
        let file = root.join(spec.name).join(format!("{}.ospreset", path.trim()));
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, out).unwrap();
    }
}
