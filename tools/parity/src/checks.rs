// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The checks: each states one thing Image-Line's public documentation says FL Studio does, with the page it is on,
//! and measures what Lemon Studio does. A pass means "as documented", not "as FL Studio sounds": only the reference
//! renders ([`crate::references`]) show that.

mod audio_editor;
mod audio_tools;
mod cloud;
mod coverage;
mod effects;
mod instruments;
mod controllers;
mod known_instruments;
mod levels;
mod more_effects;
mod newer_effects;
mod platforms;
mod presets;
mod sampler;
mod timing;
mod windows;

use crate::lab::Lab;

/// The areas of the parity report, in its order.
pub const AREAS: [&str; 17] = [
    "Instruments",
    "Effects",
    "Sounds and presets",
    "MIDI controllers",
    "Cloud and AI services",
    "Mixer",
    "Audio editing",
    "Time stretching",
    "FLP compatibility",
    "Plugin hosting",
    "Patcher and Control Surface",
    "Platforms and delivery",
    "Channel rack and sequencer",
    "Piano roll",
    "Playlist",
    "Automation",
    "Recording and export",
];

/// What kind of statement a pass makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The part exists. Says nothing about how it sounds.
    Exists,
    /// It was run and behaves as the documentation says.
    Behaves,
}

pub struct Outcome {
    pub pass: bool,
    pub measured: String,
}

type Measure = Box<dyn Fn(&Lab) -> Result<Outcome, String>>;

pub struct Check {
    /// `area.subject`, stable: the known gaps name checks by it.
    pub id: String,
    pub area: &'static str,
    pub kind: Kind,
    /// What FL Studio does, as documented.
    pub expected: String,
    /// The page of the online manual (or another public page) that says so.
    pub source: String,
    pub measure: Measure,
}

const MANUAL: &str = "https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/";

/// A check of behaviour. `page` is a page of the online manual.
fn behaves(
    id: &str,
    area: &'static str,
    page: &str,
    expected: &str,
    measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static,
) -> Check {
    Check { id: id.into(), area, kind: Kind::Behaves, expected: expected.into(), source: format!("{MANUAL}{page}"), measure: Box::new(measure) }
}

/// Whether a menu of the window's menu bar has a working entry `label`.
fn in_menu(label: &str) -> bool {
    use os_app::views::menus::{MENUS, MenuCmd};
    MENUS.iter().flat_map(|m| m.cols).flat_map(|(_, items)| items.iter()).any(|i| i.label == label && i.cmd != MenuCmd::None)
}

/// A check that something is there.
fn exists(
    id: &str,
    area: &'static str,
    page: &str,
    expected: &str,
    measure: impl Fn(&Lab) -> Result<Outcome, String> + 'static,
) -> Check {
    Check { kind: Kind::Exists, ..behaves(id, area, page, expected, measure) }
}

/// Passes when `value` is within `tolerance` of `wanted`.
fn near(value: f64, wanted: f64, tolerance: f64, unit: &str) -> Outcome {
    Outcome { pass: (value - wanted).abs() <= tolerance, measured: format!("{value:.3} {unit}") }
}

/// Passes when every value is within `tolerance` of the wanted one, and there are as many.
fn all_near(values: &[f64], wanted: &[f64], tolerance: f64, unit: &str) -> Outcome {
    let pass = values.len() == wanted.len() && values.iter().zip(wanted).all(|(v, w)| (v - w).abs() <= tolerance);
    let list: Vec<String> = values.iter().map(|v| format!("{v:.3}")).collect();
    Outcome { pass, measured: format!("{} {unit}", list.join(", ")) }
}

pub fn all() -> Vec<Check> {
    let mut checks = Vec::new();
    checks.extend(coverage::checks());
    checks.extend(levels::checks());
    checks.extend(timing::checks());
    checks.extend(sampler::checks());
    checks.extend(effects::checks());
    checks.extend(newer_effects::checks());
    checks.extend(more_effects::checks());
    checks.extend(controllers::checks());
    checks.extend(known_instruments::checks());
    checks.extend(instruments::checks());
    checks.extend(audio_tools::checks());
    checks.extend(audio_editor::checks());
    checks.extend(windows::checks());
    checks.extend(cloud::checks());
    checks.extend(platforms::checks());
    checks.extend(presets::checks());
    checks
}
