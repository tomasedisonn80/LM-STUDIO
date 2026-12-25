// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Plays one built-in plugin by itself, with its settings changed by name. This measures an instrument or an effect
//! whose FL Studio state has no public layout: no project file could set it up.

use os_engine::instrument::{Instrument, TransportInfo};
use os_host::{Plugin, SharedPlugin};
use os_session::instruments;
use os_session::plugins::Plugins;
use os_session::presets;

use crate::compare::Audio;

pub const RATE: u32 = 48000;
/// Frames between two looks at the notes.
const BLOCK: usize = 256;

pub struct Player {
    plugin: SharedPlugin,
    _plugins: Plugins,
}

/// What to set a setting to.
#[derive(Clone, Copy)]
pub enum Value {
    /// A place in its range, from 0 to 1.
    At(f64),
    /// The value it shows as this text.
    To(&'static str),
    /// The place whose shown number is nearest to this, with "k" for thousands ("1.15 kHz" is 1150).
    Near(f64),
}

/// The number at the start of a shown value.
fn number(text: &str) -> Option<f64> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || "+-.".contains(c))).unwrap_or(text.len());
    let thousands = text[end..].trim_start().starts_with("kHz");
    Some(text[..end].parse::<f64>().ok()? * if thousands { 1000.0 } else { 1.0 })
}

/// A key held from `on` to `off` seconds.
#[derive(Clone, Copy)]
pub struct Press {
    pub key: u8,
    pub velocity: f32,
    pub on: f64,
    pub off: f64,
}

pub fn press(key: u8, on: f64, off: f64) -> Press {
    Press { key, velocity: 0.78, on, off }
}

/// The song at 120 BPM, playing from its start.
fn at_120(frame: usize) -> TransportInfo {
    let beats = frame as f64 * 2.0 / f64::from(RATE);
    let bar = (beats / 4.0).floor();
    TransportInfo { playing: true, tempo: 120.0, frame: frame as u64, beats, bar_start: bar * 4.0, bar: bar as i32, numerator: 4, denominator: 4, looping: None }
}

impl Player {
    /// The instrument that stands in for FL Studio's `name`, or the built-in one of that name.
    pub fn instrument(name: &str) -> Result<Player, String> {
        Player::started(instruments::label(name).unwrap_or(name), None)
    }

    /// As [`Player::instrument`], playing the sample, loop or picture at `path`.
    pub fn with_file(name: &str, path: &str) -> Result<Player, String> {
        let entry = lemon_instruments::for_file(name).ok_or_else(|| format!("no built-in instrument for {name}"))?;
        Player::started(entry.name, Some((entry.with_sample)(&(entry.plugin_state_from_fl)(&[]), path)))
    }

    fn started(own: &str, state: Option<Vec<u8>>) -> Result<Player, String> {
        let mut plugins = Plugins::builtins();
        plugins.set_rate(RATE);
        let index = plugins.index_of(own).ok_or_else(|| format!("no built-in instrument {own}"))?;
        plugins.create_with(0, index, state.as_deref())?;
        Player::hosted(plugins, 0)
    }

    /// The built-in plugin `name` with the preset file at `path` loaded, as its preset menu does. `sample` is what Lemon
    /// Sampler plays: its presets keep the sample that is there.
    pub fn preset(name: &str, path: &std::path::Path, sample: &str) -> Result<Player, String> {
        let mut plugins = Plugins::builtins();
        plugins.set_rate(RATE);
        if let Some(index) = plugins.index_of(name) {
            plugins.create_with(0, index, None)?;
        } else {
            let index = plugins.effect_index(name).ok_or_else(|| format!("no built-in plugin {name}"))?;
            plugins.create_effect(0, 0, index, None)?;
        }
        let key = *plugins.hosted.keys().next().ok_or("the plugin is not hosted")?;
        if name == "Lemon Sampler" && !plugins.load_sample(key, sample) {
            return Err("Lemon Sampler does not take the sample".into());
        }
        let d = plugins.descriptor(key).ok_or("the plugin is not hosted")?;
        let taken = match presets::load(path, &d.uid())?.1 {
            presets::Body::State(state) => plugins.set_state(key, &state),
            presets::Body::Params(list) => plugins.apply_params(key, &list).is_some_and(|missing| missing.is_empty()),
        };
        if !taken {
            return Err(format!("{name} does not take the preset"));
        }
        Player::hosted(plugins, key)
    }

    /// Whether it is played with notes.
    pub fn is_instrument(&self) -> bool {
        self.plugin.lock().unwrap().desc().is_instrument()
    }

    /// The built-in effect `name`.
    pub fn effect(name: &str) -> Result<Player, String> {
        Player::effect_from(name, None)
    }

    /// A built-in effect holding `block`, what it saves beside its settings (curves, the name of a file).
    pub fn effect_with(spec: &lemon_small_fx::Spec, block: &[u8]) -> Result<Player, String> {
        Player::effect_from(spec.name, Some(lemon_small_fx::params::plugin_state_from_fl(spec, block)))
    }

    fn effect_from(name: &str, state: Option<Vec<u8>>) -> Result<Player, String> {
        let mut plugins = Plugins::builtins();
        plugins.set_rate(RATE);
        let index = plugins.effect_index(name).ok_or_else(|| format!("no built-in effect {name}"))?;
        plugins.create_effect(0, 0, index, state.as_deref())?;
        let key = *plugins.hosted.keys().next().ok_or("the effect is not hosted")?;
        Player::hosted(plugins, key)
    }

    fn hosted(plugins: Plugins, key: usize) -> Result<Player, String> {
        let plugin = plugins.hosted.get(&key).ok_or("the plugin is not hosted")?.plugin.clone();
        Ok(Player { plugin, _plugins: plugins })
    }

    /// Changes settings by name. An error when there is none of that name or it has no such value: a check must not
    /// measure something else in its place.
    pub fn with(self, settings: &[(&str, Value)]) -> Result<Player, String> {
        {
            let mut p = self.plugin.lock().unwrap();
            let infos: Vec<_> = (0..p.param_count()).filter_map(|i| p.param_info(i)).collect();
            for (name, value) in settings {
                let info = infos.iter().find(|i| i.name == *name).ok_or_else(|| format!("no setting {name:?}"))?;
                let place = match value {
                    Value::At(place) => *place,
                    Value::Near(wanted) => {
                        // The settings change with each other's ranges ("Tempo sync"), so what is shown is asked for here.
                        let off = |i: u32| {
                            let text = p.param_text(info.id, f64::from(i) / 2000.0)?;
                            Some((number(&text)? - wanted).abs())
                        };
                        let best = (0..=2000).filter_map(|i| Some((off(i)?, i))).min_by(|a, b| a.0.total_cmp(&b.0));
                        f64::from(best.ok_or_else(|| format!("{name:?} shows no numbers"))?.1) / 2000.0
                    }
                    Value::To(text) => {
                        let steps = (info.max - info.min).round().max(1.0) as u32;
                        (0..=steps)
                            .map(|i| f64::from(i) / f64::from(steps))
                            .find(|v| p.param_text(info.id, *v).as_deref() == Some(*text))
                            .ok_or_else(|| format!("{name:?} cannot be {text:?}"))?
                    }
                };
                p.set_param(info.id, place);
            }
        }
        Ok(self)
    }

    /// The text setting `name` shows at a place in its range.
    pub fn shown(&self, name: &str, place: f64) -> Result<String, String> {
        let p = self.plugin.lock().unwrap();
        let info = (0..p.param_count()).filter_map(|i| p.param_info(i)).find(|i| i.name == name).ok_or_else(|| format!("no setting {name:?}"))?;
        p.param_text(info.id, place).ok_or_else(|| format!("{name:?} shows no text"))
    }

    /// `seconds` of these notes.
    pub fn play(&self, notes: &[Press], seconds: f64) -> Audio {
        let mut p = self.plugin.lock().unwrap();
        self.settle(&mut *p);
        let at = |t: f64| (t * f64::from(RATE)) as usize / BLOCK;
        let blocks = at(seconds);
        let (mut left, mut right) = (vec![0.0; blocks * BLOCK], vec![0.0; blocks * BLOCK]);
        for (b, (l, r)) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)).enumerate() {
            for n in notes.iter().filter(|n| at(n.off) == b) {
                p.note_off(0, n.key);
            }
            for n in notes.iter().filter(|n| at(n.on) == b) {
                p.note_on(0, n.key, n.velocity);
            }
            p.transport(&at_120(b * BLOCK));
            Instrument::process(&mut *p, RATE, l, r);
        }
        // The next notes start in silence.
        for n in notes {
            p.note_off(0, n.key);
        }
        for _ in 0..20 * RATE as usize / BLOCK {
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            Instrument::process(&mut *p, RATE, &mut l, &mut r);
            if l.iter().chain(&r).all(|x| x.abs() < 1e-5) {
                break;
            }
        }
        Audio { rate: RATE, left, right }
    }

    /// What a controller's output `k` is at each of the times (in seconds, rising) while these notes play.
    pub fn output(&self, k: usize, notes: &[Press], times: &[f64]) -> Result<Vec<f64>, String> {
        let mut p = self.plugin.lock().unwrap();
        self.settle(&mut *p);
        let at = |t: f64| (t * f64::from(RATE)) as usize / BLOCK;
        let mut seen = Vec::new();
        for b in 0..=at(times.last().copied().unwrap_or(0.0)) {
            for n in notes.iter().filter(|n| at(n.off) == b) {
                p.note_off(0, n.key);
            }
            for n in notes.iter().filter(|n| at(n.on) == b) {
                p.note_on(0, n.key, n.velocity);
            }
            p.transport(&at_120(b * BLOCK));
            Instrument::process(&mut *p, RATE, &mut [0.0; BLOCK], &mut [0.0; BLOCK]);
            for _ in times.iter().filter(|t| at(**t) == b) {
                seen.push(f64::from(Instrument::control(&*p, k).ok_or_else(|| format!("output {k} has no value"))?));
            }
        }
        Ok(seen)
    }

    /// `seconds` of a sound (left and right by time) through the effect.
    pub fn through(&self, seconds: f64, f: impl Fn(f64) -> (f32, f32)) -> Audio {
        let mut p = self.plugin.lock().unwrap();
        self.settle(&mut *p);
        let frames = (seconds * f64::from(RATE)) as usize / BLOCK * BLOCK;
        let (mut left, mut right): (Vec<f32>, Vec<f32>) = (0..frames).map(|i| f(i as f64 / f64::from(RATE))).unzip();
        for (b, (l, r)) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)).enumerate() {
            p.transport_fx(&at_120(b * BLOCK));
            p.process_fx(RATE, l, r);
        }
        Audio { rate: RATE, left, right }
    }

    /// The settings take hold, and the plugin has loaded what it plays.
    fn settle(&self, p: &mut dyn Plugin) {
        p.set_offline(true);
        // An effect's levels glide from their first values to these.
        for _ in 0..if p.desc().is_instrument() { 4 } else { RATE as usize / BLOCK } {
            p.idle();
            let (mut l, mut r) = ([0.0; BLOCK], [0.0; BLOCK]);
            if p.desc().is_instrument() { Instrument::process(p, RATE, &mut l, &mut r) } else { p.process_fx(RATE, &mut l, &mut r) }
        }
    }
}
