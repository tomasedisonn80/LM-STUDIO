// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! What the effects over an [`os_engine::effects::planar::Planar`] sound share: the sound as a [`Sound`], and pieces
//! of their descriptions.

use nih_plug::prelude::Transport;
use os_engine::effects::planar::Planar;

use crate::{Control, Setting, Sound};

pub(crate) struct Own<P> {
    sound: P,
    rate: u32,
    /// Frames since anything was heard in or out.
    silent: u64,
}

pub(crate) fn own<P: Planar + 'static>(rate: u32, sound: P) -> Box<dyn Sound> {
    Box::new(Own { sound, rate, silent: 0 })
}

/// The sound goes by: for the tools that only show something. They keep running in silence, as a clock has to.
pub(crate) struct Through;

impl Planar for Through {
    fn set(&mut self, _: &[i32]) {}
    fn set_sample_rate(&mut self, _: u32) {}
    fn reset(&mut self) {}
    fn hold(&self) -> f32 {
        f32::INFINITY
    }
    fn process(&mut self, _: &mut [f32], _: &mut [f32]) {}
}

impl<P: Planar> Own<P> {
    fn note_silence(&mut self, before: bool, left: &[f32], right: &[f32]) {
        self.silent = if before && silent(left, right) { self.silent + left.len() as u64 } else { 0 };
    }
}

pub(crate) fn silent(left: &[f32], right: &[f32]) -> bool {
    left.iter().chain(right).all(|v| v.abs() < 1e-6)
}

impl<P: Planar> Sound for Own<P> {
    fn set(&mut self, v: &[i32]) {
        self.sound.set(v);
    }
    fn set_state(&mut self, raw: &[u8]) {
        self.sound.set_state(raw);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate;
        self.sound.set_sample_rate(rate);
    }
    fn reset(&mut self) {
        self.sound.reset();
        self.silent = 0;
    }
    fn latency(&self) -> u32 {
        self.sound.latency() as u32
    }
    fn is_quiet(&self) -> bool {
        self.silent as f32 > self.sound.hold() * self.rate as f32
    }
    fn follow_transport(&mut self, transport: &Transport) {
        if let Some(bpm) = transport.tempo {
            self.sound.set_tempo(bpm);
        }
        self.sound.set_beats(if transport.playing { transport.pos_beats() } else { None });
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let before = silent(left, right);
        self.sound.process(left, right);
        self.note_silence(before, left, right);
    }
    fn process_aux(&mut self, left: &mut [f32], right: &mut [f32], aux_l: &mut [f32], aux_r: &mut [f32]) {
        let before = silent(left, right);
        let n = left.len().min(aux_l.len()).min(aux_r.len());
        self.sound.process_send(&mut left[..n], &mut right[..n], &mut aux_l[..n], &mut aux_r[..n]);
        aux_l[n..].fill(0.0);
        aux_r[n..].fill(0.0);
        self.note_silence(before, left, right);
    }
    fn process_ports(&mut self, left: &mut [f32], right: &mut [f32], key: (&[f32], &[f32]), sends: &mut [(&mut [f32], &mut [f32])]) {
        let before = silent(left, right);
        self.sound.process_ports(left, right, key, sends);
        self.note_silence(before, left, right);
    }
    fn key(&mut self, key: u8, velocity: Option<f32>) {
        self.sound.note(key, velocity);
    }
    fn outputs(&self, out: &mut [f64; crate::OUTPUTS]) -> usize {
        self.sound.outputs(out)
    }
    fn show(&self, values: &mut [f32; crate::live::VALUES]) {
        self.sound.show(values);
    }
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        let before = silent(left, right);
        self.sound.process_key(left, right, key_l, key_r);
        self.note_silence(before, left, right);
    }
}

pub(crate) const fn setting(id: &'static str, name: &'static str, range: (i32, i32), start: i32) -> Setting {
    Setting { id, name, range, start, magnet: None }
}

/// A setting a drag stops on `magnet` of.
pub(crate) const fn drawn_to(id: &'static str, name: &'static str, range: (i32, i32), start: i32, magnet: i32) -> Setting {
    Setting { id, name, range, start, magnet: Some(magnet) }
}

/// A knob of the usual size.
pub(crate) const fn knob(id: &'static str, cx: f32, cy: f32, caption: &'static str) -> Control {
    Control::Knob { id, cx, cy, r: 18.0, caption, bipolar: false }
}

/// The same, its middle being nothing.
pub(crate) const fn middle(id: &'static str, cx: f32, cy: f32, caption: &'static str) -> Control {
    Control::Knob { id, cx, cy, r: 18.0, caption, bipolar: true }
}

/// The place in `names` of a typed name, or of the typed number.
pub(crate) fn named(names: &[&str], s: &str) -> Option<i32> {
    let s = s.trim();
    names.iter().position(|n| n.eq_ignore_ascii_case(s)).map(|i| i as i32)
}

pub(crate) fn name_of(names: &[&str], v: i32) -> String {
    names[(v.max(0) as usize).min(names.len() - 1)].into()
}

/// `x` rounded into `range`.
pub(crate) fn fit((lo, hi): (i32, i32), x: f64) -> i32 {
    x.round().clamp(f64::from(lo), f64::from(hi)) as i32
}

/// A share of `full` as a percentage, and back.
pub(crate) fn percent(v: i32, full: i32) -> String {
    format!("{:.1}%", f64::from(v) / f64::from(full) * 100.0)
}

pub(crate) fn parse_percent(range: (i32, i32), full: i32, s: &str) -> Option<i32> {
    Some(fit(range, crate::params::leading_number(s)? / 100.0 * f64::from(full)))
}

/// A frequency, with k from 1000 Hz on, and back for a `hz` that never falls as the value rises.
pub(crate) fn hz_text(hz: f64) -> String {
    if hz < 999.5 { format!("{hz:.0} Hz") } else { format!("{:.2} kHz", hz / 1000.0) }
}

pub(crate) fn parse_hz(s: &str) -> Option<f64> {
    let x = crate::params::leading_number(s)?;
    Some(if s.to_ascii_lowercase().contains('k') { x * 1000.0 } else { x })
}

/// Draws the line between two places of a graph over evenly spread values: every value from the one nearest the first
/// place to the one nearest the second gets `of` its height.
pub(crate) fn draw_line(values: &mut [i16], from: (f32, f32), to: (f32, f32), of: impl Fn(f32) -> i16) {
    let at = |x: f32| (x * (values.len() - 1) as f32).round() as usize;
    let (a, b) = (at(from.0), at(to.0));
    for k in a.min(b)..=a.max(b) {
        let t = if a == b { 1.0 } else { (k as f32 - a as f32) / (b as f32 - a as f32) };
        values[k] = of(from.1 + (to.1 - from.1) * t);
    }
}

/// What a plugin of one of these effects is, and its place among the built-in ones.
macro_rules! kind {
    ($plugin:ident, $kind:ident, $id:literal, $class:literal, [$($feature:ident),*], $vst:ident $(, $item:item)*) => {
        pub struct $kind;

        impl crate::Kind for $kind {
            const SPEC: &'static crate::Spec = SPEC;
            const CLAP_ID: &'static str = concat!("org.lemonstudio.", $id);
            const CLAP_DESCRIPTION: &'static str = SPEC.about;
            const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, $(ClapFeature::$feature,)* ClapFeature::Stereo];
            const VST3_CLASS_ID: [u8; 16] = *$class;
            const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::$vst];
            $($item)*
        }

        pub type $plugin = crate::SmallFx<$kind>;

        os_plugkit::linked_clap_entry!($plugin);
    };
}
pub(crate) use kind;
