// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The host against the stand-in units (`mock`).

use std::path::Path;
use std::sync::Arc;

use os_engine::{HostedEffect, Instrument};
use os_host::{Library, ParamEvent, Plugin as _};

use crate::sys::{self, GAIN, LIVE, LOG, SHAPE};
use crate::{Component, Plugin};

fn make(i: usize) -> (Arc<Component>, Plugin) {
    let c = Component::load(Path::new("/x/Test.component")).unwrap();
    let id = c.plugins()[i].id.clone();
    let p = Plugin::new(&c, &id).unwrap();
    (c, p)
}

fn logged() -> Vec<String> {
    LOG.with_borrow_mut(std::mem::take)
}

#[test]
fn a_bundle_lists_its_units() {
    let c = Component::load(Path::new("/x/Test.component")).unwrap();
    let d = &c.plugins()[1];
    assert_eq!((d.name.as_str(), d.vendor.as_str(), d.version.as_str()), ("Beep", "Lemon", "1.2.0"));
    assert_eq!(d.uid(), "au:61756D75746573744C656D6E");
    assert!(d.is_instrument() && c.plugins()[0].is_effect());
    assert!(Component::load(Path::new("/x/Other.component")).is_err());
    assert!(c.clone().create("nothing").is_err());
    assert!(c.create("61756D75746573744C656D6E").is_ok());
}

#[test]
fn an_effect_processes_with_its_side_chain_and_automation() {
    let (_c, mut p) = make(0);
    let (mut l, mut r) = (vec![0.5; 5000], vec![-0.5; 5000]);
    // Not set up yet: the sound passes, and the next idle sets it up.
    assert!(!p.process_fx_buses(48000, &mut l, &mut r, &[], &mut []));
    assert_eq!(l[0], 0.5);
    p.idle();
    assert_eq!(p.latency(), 48);
    assert_eq!(p.extra_input_names(), [Some("Input 2".into())]);
    let key = (vec![1.0; 5000], vec![2.0; 5000]);
    // Half the range is a gain of 1; from frame 4500 on it is 2.
    p.param_fx(4500, GAIN, 1.0);
    assert!(p.process_fx_buses(48000, &mut l, &mut r, &[Some((&key.0, &key.1))], &mut []));
    assert!((l[4499] - 0.6).abs() < 1e-6 && (r[4499] + 0.3).abs() < 1e-6, "{} {}", l[4499], r[4499]);
    assert!((l[4500] - 1.1).abs() < 1e-6 && (r[4999] + 0.8).abs() < 1e-6, "{} {}", l[4500], r[4999]);
    assert!(p.take_param_events().is_empty(), "automation is no edit");
}

#[test]
fn notes_sound_on_their_frame_and_stop_silences_them() {
    let (_c, mut p) = make(1);
    assert!(p.activate(44100));
    assert_eq!((p.extra_outputs(), p.extra_output_names()), (1, vec!["Half".into()]));
    logged();
    p.transport(&os_engine::TransportInfo { playing: true, tempo: 90.0, frame: 0, beats: 2.0, bar_start: 0.0, bar: 0, numerator: 4, denominator: 4, looping: None });
    p.note_on(10, 60, 1.0);
    p.note_off(20, 60);
    let (mut l, mut r, mut x) = (vec![9.0; 64], vec![9.0; 64], vec![9.0; 128]);
    p.process_extra(44100, &mut l, &mut r, &mut x);
    assert_eq!((l[9], l[10], r[19], l[20]), (0.0, 1.0, 1.0, 0.0));
    assert_eq!((x[9], x[10], x[64 + 19], x[20]), (0.0, 0.5, 0.5, 0.0));
    assert_eq!(logged(), ["midi 90 60 127 @10", "midi 80 60 64 @20", "render 0 +64 beat 2 tempo 90"]);
    p.process(44100, &mut l, &mut r);
    assert_eq!(p.voices(), 0, "a released note ends with its sound");
    // A held note, then Stop.
    p.note_on(0, 64, 0.5);
    p.process(44100, &mut l, &mut r);
    assert_eq!(l[63], 64.0 / 127.0);
    assert_eq!(p.voices(), 1);
    p.reset();
    p.process(44100, &mut l, &mut r);
    assert!(l.iter().all(|v| *v == 0.0));
    assert_eq!(p.voices(), 0);
}

#[test]
fn parameters_editor_edits_and_state() {
    let (c, mut p) = make(0);
    assert_eq!(p.param_count(), 2);
    let (gain, shape) = (p.param_info(0).unwrap(), p.param_info(1).unwrap());
    assert_eq!((gain.name.as_str(), gain.default, gain.steps, gain.automatable), ("Gain", 0.5, 0, true));
    assert_eq!((shape.steps, shape.enumerated), (2, true));
    assert_eq!(p.param_text(SHAPE, 0.5).as_deref(), Some("Saw"));
    assert_eq!(p.param_text(GAIN, 0.25).as_deref(), Some("0.50"));
    assert!(p.set_param(GAIN, 0.75) && !p.set_param(5, 0.5));
    assert_eq!(p.param_value(GAIN), Some(0.75));
    assert!(p.take_param_events().is_empty());
    sys::edit(p.raw(), GAIN, 0.5);
    assert_eq!(p.take_param_events(), [ParamEvent::Begin(GAIN), ParamEvent::Value(GAIN, 0.25), ParamEvent::End(GAIN)]);
    let state = p.save_state_now().unwrap();
    let mut q = Plugin::new(&c, &p.desc().id.clone()).unwrap();
    assert!(!q.load_state(b"junk"));
    assert!(q.load_state(&state));
    assert_eq!(q.param_value(GAIN), Some(0.25));
}

#[test]
fn everything_is_let_go() {
    let before = LIVE.with_borrow(|n| *n);
    let (_c, mut p) = make(1);
    p.activate(48000);
    p.activate(96000);
    let _ = (p.save_state(), p.param_text(SHAPE, 1.0));
    drop(p);
    assert_eq!(LIVE.with_borrow(|n| *n), before);
    let l = logged();
    assert_eq!(l, ["initialize 48000", "uninitialize", "initialize 96000", "uninitialize"]);
}
