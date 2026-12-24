// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's signature effects: the larger ones that stand in for FL Studio's Gross Beat, Pitcher, Vintage Chorus,
//! Hyper Chorus, Distructor, Effector, Transporter, LuxeVerb and Hardcore. Each is a description over the small effects'
//! plugin, parameters and editor (`lemon_small_fx`) with its own sound.
//!
//! What they do comes from Image-Line's public manual. Where the manual gives no number, the number is Lemon Studio's
//! own, so they do not sound the same as the originals. Where the settings are in a project file is known from the open
//! source converter Gridline (GPL-3.0-or-later); see `docs/plugins/signature-effects.md`.
#![allow(clippy::needless_range_loop)]

pub mod bender;
mod bender_slots;
pub mod distortion_rack;
pub mod guitar_rack;
pub mod kit;
pub mod performance;
pub mod relooper;
pub mod reverb;
pub mod shapes;
pub mod state;
pub mod super_chorus;
pub mod tuner;
pub mod vintage_chorus;

use lemon_small_fx::params::leading_number;
use lemon_small_fx::{Control, Setting, Spec};
use os_ui::Rect;

/// An effect of this crate and the FL plugin whose slots it opens.
pub struct Effect {
    pub spec: &'static Spec,
    /// The name project files store for the FL plugin (file-format identifier, kept for interop).
    pub file_name: &'static str,
    pub layout: state::Layout,
    pub linked: &'static os_plugkit::linked::LinkedPlugin,
}

pub static EFFECTS: [Effect; 9] = [
    Effect { spec: bender::SPEC, file_name: "Gross Beat", layout: bender::LAYOUT, linked: &bender::LINKED_PLUGIN },
    Effect { spec: tuner::SPEC, file_name: "Pitcher", layout: tuner::LAYOUT, linked: &tuner::LINKED_PLUGIN },
    Effect { spec: vintage_chorus::SPEC, file_name: "Vintage Chorus", layout: vintage_chorus::LAYOUT, linked: &vintage_chorus::LINKED_PLUGIN },
    Effect { spec: super_chorus::SPEC, file_name: "Hyper Chorus", layout: super_chorus::LAYOUT, linked: &super_chorus::LINKED_PLUGIN },
    Effect { spec: distortion_rack::SPEC, file_name: "Distructor", layout: distortion_rack::LAYOUT, linked: &distortion_rack::LINKED_PLUGIN },
    Effect { spec: performance::SPEC, file_name: "Effector", layout: performance::LAYOUT, linked: &performance::LINKED_PLUGIN },
    Effect { spec: relooper::SPEC, file_name: "Transporter", layout: relooper::LAYOUT, linked: &relooper::LINKED_PLUGIN },
    Effect { spec: reverb::SPEC, file_name: "LuxeVerb", layout: reverb::LAYOUT, linked: &reverb::LINKED_PLUGIN },
    Effect { spec: guitar_rack::SPEC, file_name: "Hardcore", layout: guitar_rack::LAYOUT, linked: &guitar_rack::LINKED_PLUGIN },
];

/// The effect called `name`.
pub fn effect(name: &str) -> Option<&'static Effect> {
    EFFECTS.iter().find(|e| e.spec.name == name)
}

impl Effect {
    /// The plugin's state for a project slot's state.
    pub fn plugin_state(&self, fl: &[u8]) -> Vec<u8> {
        lemon_small_fx::params::plugin_state_from_fl(self.spec, &self.layout.open(self.spec, fl))
    }

    /// The project slot's state for the plugin's; `None` when it is not one.
    pub fn slot_state(&self, blob: &[u8]) -> Option<Vec<u8>> {
        Some(self.layout.save(self.spec, &lemon_small_fx::params::fl_from_plugin_state(self.spec, blob)?))
    }
}

pub(crate) const fn setting(id: &'static str, name: &'static str, lo: i32, hi: i32, start: i32) -> Setting {
    Setting { id, name, range: (lo, hi), start, magnet: None }
}

/// A setting drags stop at the start of.
pub(crate) const fn centred(id: &'static str, name: &'static str, lo: i32, hi: i32, start: i32) -> Setting {
    Setting { id, name, range: (lo, hi), start, magnet: Some(start) }
}

pub(crate) const fn knob(id: &'static str, cx: f32, cy: f32, caption: &'static str) -> Control {
    Control::Knob { id, cx, cy, r: 16.0, caption, bipolar: false }
}

/// A knob whose middle is nothing.
pub(crate) const fn middle(id: &'static str, cx: f32, cy: f32, caption: &'static str) -> Control {
    Control::Knob { id, cx, cy, r: 16.0, caption, bipolar: true }
}

pub(crate) const fn list(id: &'static str, x: f32, y: f32, w: f32, names: &'static [&'static str]) -> Control {
    Control::List { id, rect: Rect::new(x, y, w, 18.0), names }
}

pub(crate) const fn switch(id: &'static str, x: f32, y: f32, name: &'static str) -> Control {
    Control::Switch { id, x, y, name }
}

pub(crate) fn name_of(names: &[&str], v: i32) -> String {
    names[(v.max(0) as usize).min(names.len() - 1)].into()
}

pub(crate) fn named(names: &[&str], s: &str) -> Option<i32> {
    let s = s.trim();
    let i = names.iter().position(|n| n.eq_ignore_ascii_case(s));
    i.or_else(|| s.parse().ok().filter(|&i: &usize| i < names.len())).map(|i| i as i32)
}

pub(crate) const OFF_ON: [&str; 2] = ["Off", "On"];

/// How a setting's value reads, and the number it stands for in that unit.
#[derive(Clone, Copy)]
pub enum Unit {
    Names(&'static [&'static str]),
    /// `number` with its decimals and what follows it. It may not fall as the value rises.
    Is(fn(i32) -> f32, usize, &'static str),
    /// Hertz, in k from 1000 on.
    Hz(fn(i32) -> f32),
}

impl Unit {
    pub fn text(self, v: i32) -> String {
        match self {
            Unit::Names(n) => name_of(n, v),
            Unit::Is(f, places, unit) => {
                let x = f(v);
                if x <= -200.0 && unit == " dB" {
                    return "-INF dB".into();
                }
                let s = format!("{x:.places$}");
                // No negative nothing.
                let zero = s.starts_with('-') && s.bytes().all(|b| matches!(b, b'-' | b'0' | b'.'));
                format!("{}{unit}", if zero { &s[1..] } else { &s })
            }
            Unit::Hz(f) => {
                let x = f(v);
                if x < 99.95 { format!("{x:.1} Hz") } else if x < 999.5 { format!("{x:.0} Hz") } else { format!("{:.2} kHz", x / 1000.0) }
            }
        }
    }

    pub fn parse(self, range: (i32, i32), s: &str) -> Option<i32> {
        let near = |x: f64, f: fn(i32) -> f32| lemon_small_fx::params::nearest_rising(range, x, |v| f64::from(f(v)));
        match self {
            Unit::Names(n) => named(n, s),
            Unit::Is(_, _, " dB") if s.to_ascii_lowercase().contains("inf") => Some(range.0),
            Unit::Is(f, ..) => Some(near(leading_number(s)?, f)),
            Unit::Hz(f) => {
                let x = leading_number(s)?;
                Some(near(if s.to_ascii_lowercase().contains('k') { x * 1000.0 } else { x }, f))
            }
        }
    }
}

/// The texts of an effect whose settings have the units `$units`.
macro_rules! units {
    ($units:expr) => {
        fn text(k: usize, v: i32) -> String {
            $units(k).text(v)
        }
        fn parse(k: usize, s: &str) -> Option<i32> {
            $units(k).parse(SPEC.settings[k].range, s)
        }
    };
}
pub(crate) use units;

/// A level in dB, silence as -200 or less.
pub(crate) fn db(gain: f32) -> f32 {
    if gain <= 0.0 { -200.0 } else { 20.0 * gain.log10() }
}

/// What a plugin of one of these effects is, and its place among the built-in ones.
macro_rules! kind {
    ($plugin:ident, $kind:ident, $id:literal, $class:literal, $feature:ident, $vst:ident $(, $item:item)*) => {
        pub struct $kind;

        impl lemon_small_fx::Kind for $kind {
            const SPEC: &'static lemon_small_fx::Spec = SPEC;
            const CLAP_ID: &'static str = concat!("org.lemonstudio.", $id);
            const CLAP_DESCRIPTION: &'static str = SPEC.about;
            const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::AudioEffect, ClapFeature::$feature, ClapFeature::Stereo];
            const VST3_CLASS_ID: [u8; 16] = *$class;
            const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Fx, Vst3SubCategory::$vst];
            const USES_TRANSPORT: bool = true;
            $($item)*
        }

        pub type $plugin = lemon_small_fx::SmallFx<$kind>;

        os_plugkit::linked_clap_entry!($plugin);
    };
}
pub(crate) use kind;

/// A stereo effect with a stereo sidechain input.
pub(crate) const KEYED: &[nih_plug::prelude::AudioIOLayout] = &[nih_plug::prelude::AudioIOLayout {
    main_input_channels: std::num::NonZeroU32::new(2),
    main_output_channels: std::num::NonZeroU32::new(2),
    aux_input_ports: &[nih_plug::prelude::new_nonzero_u32(2)],
    ..nih_plug::prelude::AudioIOLayout::const_default()
}];

#[cfg(test)]
mod tests;
