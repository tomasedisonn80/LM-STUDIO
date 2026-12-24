// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Real plugins through this program. `OS_BRIDGE_PROGRAM` names another build of it (a 32-bit one) and
//! `OS_BRIDGE_PLUGIN` a CLAP or VST 3 effect it can load (Lemon Soft Clipper built for 32 bits, say:
//! `cargo build -p lemon-soft-clipper --lib --target i686-unknown-linux-gnu`); without them there is nothing to test.

use std::path::Path;

use os_bridge::{arch, BridgedLibrary, Program};
use os_host::{Format, Library};

#[test]
fn a_foreign_plugin_plays() {
    let (Some(program), Some(plugin)) = (std::env::var_os("OS_BRIDGE_PROGRAM"), std::env::var_os("OS_BRIDGE_PLUGIN")) else {
        eprintln!("OS_BRIDGE_PROGRAM and OS_BRIDGE_PLUGIN not set: skipped");
        return;
    };
    let path = Path::new(&plugin);
    assert_eq!(arch::foreign(path), arch::cpus(Path::new(&program)).first().copied(), "the bridge fits the plugin");
    let program = Program { file: program.into(), args: vec![] };
    // macOS loads VST 3 plugins from bundles only, and this is the bare library.
    let formats: &[Format] = if cfg!(target_os = "macos") { &[Format::Clap] } else { &[Format::Clap, Format::Vst3] };
    for &format in formats {
        let lib = BridgedLibrary::load(program.clone(), path, format).expect("load");
        let d = lib.plugins()[0].clone();
        println!("{} {} {:?} {:?}", d.uid(), d.name, d.kind, d.features);
        let p = lib.create(&d.id).expect("create");
        let mut p = p.lock().unwrap();
        assert!(p.activate(48000));
        let (mut l, mut r) = ([0.9f32; 256], [-0.9f32; 256]);
        for _ in 0..20 {
            (l, r) = ([0.9; 256], [-0.9; 256]);
            p.process_fx(48000, &mut l, &mut r);
        }
        println!("0.9 -> {}, {} parameters", l[255], p.param_count());
        assert!(l[255] > 0.0 && l[255] != 0.9 && r[255] < 0.0, "it worked on the sound");
        let info = p.param_info(0).expect("a parameter");
        assert!(p.set_param(info.id, 0.25));
        let state = p.save_state_now().expect("a state");
        assert!(p.set_param(info.id, 0.75));
        assert!(p.load_state(&state));
        p.process_fx(48000, &mut l, &mut r);
        assert!((p.param_value(info.id).unwrap() - 0.25).abs() < 0.01);
        assert_eq!(p.stopped(), None);
    }
}
