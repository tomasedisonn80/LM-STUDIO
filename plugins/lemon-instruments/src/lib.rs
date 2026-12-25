// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's everyday instruments: the kick, bass, keys, synthesizers, drum synthesizer and samplers a project
//! reaches for first. Each is a table of settings ([`def`]) over a sound ([`voices::Sound`]); the plugin, its voices,
//! its saved state ([`state`]) and its editor (`lemon-small-fx`'s) are shared.
//!
//! They stand in for FL Studio's everyday instruments when a project file holds one. What is known about each of those
//! comes from its public manual page and, for the saved state, from open source readers of the format; each module says
//! what it follows and what is Lemon Studio's own choice. See `docs/plugins/everyday-instruments.md`.
#![allow(semicolon_in_expressions_from_non_local_macros)]

pub mod analog;
pub mod bank;
pub mod bass;
pub mod chop;
pub mod control;
pub mod deep;
pub mod def;
pub mod drum_kit;
pub mod drums;
pub mod flow;
pub mod groove;
pub mod harmonics;
pub mod keys;
pub mod kick;
pub mod mini;
pub mod more;
pub mod parts;
pub mod state;
#[cfg(test)]
mod tests;
pub mod voices;
pub mod zones;

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use lemon_small_fx::params::{self, FxParams};
use lemon_small_fx::Spec;
use nih_plug::prelude::*;
use os_plugkit::levels::Levels;
use os_plugkit::linked::LinkedPlugin;

use def::Def;
use voices::{Sound, Voices};

/// One stereo output.
pub const STEREO: &[AudioIOLayout] = &[AudioIOLayout {
    main_input_channels: None,
    main_output_channels: NonZeroU32::new(2),
    ..AudioIOLayout::const_default()
}];

/// What makes a plugin of an instrument.
pub trait Instrument: 'static + Send + Sync + Sized {
    type Sound: Sound;
    const NAME: &'static str;
    const CLAP_ID: &'static str;
    const ABOUT: &'static str;
    const CLASS_ID: [u8; 16];
    const FEATURES: &'static [ClapFeature];
    /// The plugin names a project file has for it.
    const FILE_NAMES: &'static [&'static str];
    /// Whether the layout of the file's state is public: then [`Self::read`] and [`Self::write`] convert it.
    const LAYOUT_KNOWN: bool = false;
    /// Whether samples are loaded out of the file's state ([`Sound::load_from`]).
    const READS_FILE: bool = false;
    /// Whether a channel with this block can be played; one that can't stays listed as missing.
    fn plays(_raw: &[u8]) -> bool {
        true
    }

    /// The outputs; another than [`STEREO`] has stereo ones beside the main one, for [`Sound::outputs`].
    const LAYOUTS: &'static [AudioIOLayout] = STEREO;

    /// How many settings it had before newer ones were added at the end, the latest count first: states saved then are
    /// read too.
    const WAS: &'static [usize] = &[];
    /// The block of now for one of an earlier layout; `None` for one of now.
    fn older(raw: &[u8]) -> Option<Vec<u8>> {
        state::older::<Self>(raw)
    }

    fn defs() -> &'static [Def];
    fn spec() -> &'static Spec;

    /// Reads the settings the file's state holds into `v`, which starts on the defaults.
    fn read(_own: &[u8], _v: &mut [i32]) {}
    /// The file's state of a new instance.
    fn fl_blank() -> Vec<u8> {
        Vec::new()
    }
    /// Writes setting `k` into the file's state.
    fn write(_own: &mut Vec<u8>, _k: usize, _v: i32) {}
    /// The names of its outputs for controller links, in the order of [`Sound::controls`]. One with any makes no sound.
    const CONTROLS: &'static [&'static str] = &[];
    /// The first line of the text the instrument keeps is the path of the sample a project file has for the channel.
    const FILE_SAMPLE: bool = false;
    /// Whether the lines after it stay when the sample changes: they are not about it.
    const KEEPS_LINES: bool = false;
    /// What the editor has above the settings' cards.
    const AREA: Option<&'static def::Area> = None;

    /// A picture of the sound to edit on every page.
    const WAVE: Option<def::Wave> = None;

    /// Settings, and the text, that suit the words found in a state with no public layout.
    fn guess(_words: &[String], _v: &mut [i32], _text: &mut String) {}
    /// What the settings say about the samples to load, beside the text: another value loads again, and
    /// [`Sound::load`] gets it on a line before the text when it is not 0.
    fn choice(_v: &[i32]) -> i32 {
        0
    }
}

/// The voice id of the keys the editor plays: the host knows nothing of them.
const PREVIEW: i32 = i32::MIN;

/// The live number that is 1 + [`Sound::place`] while something plays, else 0.
pub(crate) const PLACE: usize = 0;

/// What the audio thread, the loader and the editor share.
struct Shared<I: Instrument> {
    /// A bank loaded for the audio thread; after it is taken, the one it replaced (dropped by the next loader).
    bank: Mutex<Option<Arc<<I::Sound as Sound>::Bank>>>,
    fresh: AtomicBool,
}

pub struct Player<I: Instrument> {
    params: Arc<FxParams>,
    shared: Arc<Shared<I>>,
    editor: Arc<lemon_small_fx::Shared>,
    voices: Option<Voices<I>>,
    raw: Vec<u8>,
    raw_seen: u64,
    /// The settings now, in a list that keeps its size.
    now: Vec<i32>,
    /// The text the bank was asked for.
    text: String,
    /// The choice it was asked for ([`Instrument::choice`]).
    choice: i32,
    /// Frames of the effects' ringing left.
    ringing: u64,
    /// What each controller output sent last.
    sent: Vec<Option<(u16, u8)>>,
    kind: PhantomData<I>,
}

/// Loads the bank a text names, off the audio thread.
pub struct Load(String);

/// The samples `text` names; `raw` is the saved state.
fn load<I: Instrument>(text: &str, raw: &[u8]) -> Option<<I::Sound as Sound>::Bank> {
    if I::READS_FILE {
        return I::Sound::load_from(text, state::original(raw, I::defs().len()));
    }
    I::Sound::load(text)
}

impl<I: Instrument> Default for Player<I> {
    fn default() -> Self {
        Player {
            params: Arc::new(FxParams::strict(I::spec())),
            shared: Arc::new(Shared { bank: Mutex::new(None), fresh: AtomicBool::new(false) }),
            editor: Arc::default(),
            voices: None,
            raw: state::blank::<I>(),
            raw_seen: u64::MAX,
            now: vec![0; I::spec().settings.len()],
            text: String::new(),
            choice: 0,
            ringing: 0,
            sent: vec![None; I::CONTROLS.len()],
            kind: PhantomData,
        }
    }
}

impl<I: Instrument> Player<I> {
    /// The saved state's copy (never waits: keeps the last one while the editor writes); whether it is a new one.
    fn read_raw(&mut self) -> bool {
        let v = self.params.raw_version.load(Ordering::Acquire);
        if v == self.raw_seen {
            return false;
        }
        let Ok(b) = self.params.raw.try_read() else { return false };
        self.raw.clone_from(&b);
        self.raw_seen = v;
        true
    }

    /// The name of the samples to load.
    fn wanted(&self) -> String {
        if self.choice == 0 { self.text.clone() } else { format!("{}\n{}", self.choice, self.text) }
    }

    fn take_bank(&mut self) {
        if !self.shared.fresh.load(Ordering::Acquire) {
            return;
        }
        if let (Some(voices), Ok(mut bank)) = (&mut self.voices, self.shared.bank.try_lock()) {
            // Voices of the old samples stop with them.
            if !I::Sound::PLAYS_ON {
                voices.all_off();
            }
            let new = bank.take();
            *bank = voices.sound.take(new);
            self.shared.fresh.store(false, Ordering::Release);
        }
    }
}

impl<I: Instrument> Plugin for Player<I> {
    const NAME: &'static str = I::NAME;
    const VENDOR: &'static str = "Lemon Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = I::LAYOUTS;
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = if I::CONTROLS.is_empty() { MidiConfig::None } else { MidiConfig::MidiCCs };
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;

    type SysExMessage = Levels;
    type BackgroundTask = Load;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let shared = self.shared.clone();
        let params = self.params.clone();
        Box::new(move |Load(text)| {
            let bank = load::<I>(&text, &params.raw_copy()).map(Arc::new);
            if let Ok(mut b) = shared.bank.lock() {
                *b = bank;
                shared.fresh.store(true, Ordering::Release);
            }
        })
    }

    #[cfg(feature = "editor")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(lemon_small_fx::editor::FxEditor::new(I::spec(), self.params.clone(), self.editor.clone())))
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _ctx: &mut impl InitContext<Self>) -> bool {
        self.editor.rate.store(config.sample_rate.round() as u32, Ordering::Relaxed);
        self.raw_seen = u64::MAX;
        self.read_raw();
        let mut voices = Voices::<I>::new(config.sample_rate);
        self.text = state::text(&self.raw, I::defs().len()).to_string();
        // A restored state's samples are loaded here, where waiting is allowed.
        self.choice = I::choice(&self.params.settings(&self.raw)[..I::defs().len()]);
        voices.sound.take(load::<I>(&self.wanted(), &self.raw).map(Arc::new));
        self.voices = Some(voices);
        self.sent.fill(None);
        true
    }

    fn reset(&mut self) {
        if let Some(v) = &mut self.voices {
            v.reset();
        }
        self.ringing = 0;
    }

    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, ctx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let named = self.read_raw() && state::text(&self.raw, I::defs().len()) != self.text;
        self.params.settings_into(&self.raw, &mut self.now);
        let choice = I::choice(&self.now[..I::defs().len()]);
        if named || choice != self.choice {
            self.text = state::text(&self.raw, I::defs().len()).to_string();
            self.choice = choice;
            ctx.execute_background(Load(self.wanted()));
        }
        self.take_bank();
        let v = &self.now[..I::defs().len()];
        let Some(voices) = &mut self.voices else { return ProcessStatus::Normal };
        voices.tempo = ctx.transport().tempo.unwrap_or(140.0).max(1.0) as f32;
        self.editor.tempo.store((voices.tempo * 100.0).round() as u32, Ordering::Relaxed);
        if let Some(b) = ctx.transport().pos_beats() {
            voices.beat = b;
        }
        if let Ok(mut previews) = self.editor.previews.try_lock() {
            for (key, velocity) in previews.drain(..) {
                match velocity {
                    Some(x) => voices.note_on(key, x, Some(PREVIEW), v),
                    None => voices.note_off(key, Some(PREVIEW), v),
                }
            }
        }
        let len = buffer.samples();
        let out = buffer.as_slice();
        for ch in out.iter_mut() {
            ch.fill(0.0);
        }
        for ch in aux.outputs.iter_mut().flat_map(|port| port.as_slice()) {
            ch.fill(0.0);
        }
        if out.len() < 2 {
            return ProcessStatus::Normal;
        }
        let (left, right) = out.split_at_mut(1);
        let ports = &mut *aux.outputs;
        let mut port = |from: usize, k: usize, at: usize, x: &[f32], y: &[f32]| {
            let Some([left, right, ..]) = ports.get_mut(k).map(|p| p.as_slice()) else { return false };
            let at = from + at;
            left[at..at + x.len()].copy_from_slice(x);
            right[at..at + y.len()].copy_from_slice(y);
            true
        };
        let mut at = 0;
        while let Some(ev) = ctx.next_event() {
            let t = (ev.timing() as usize).min(len);
            if t > at {
                voices.render_ports(&mut left[0][at..t], &mut right[0][at..t], v, &mut |k, i, x, y| port(at, k, i, x, y));
                at = t;
            }
            match ev {
                NoteEvent::NoteOn { note, velocity, voice_id, channel, .. } => voices.note_from(channel, note, velocity, voice_id, v),
                NoteEvent::NoteOff { note, voice_id, velocity, .. } => voices.note_up(note, voice_id, velocity, v),
                NoteEvent::PolyPressure { note, voice_id, pressure, .. } => voices.press(note, voice_id, pressure),
                NoteEvent::MidiChannelPressure { pressure, .. } => voices.pressure = pressure,
                NoteEvent::PolyExpression { note, voice_id, expression, .. } => voices.modulate(note, voice_id, 0, expression * 2.0 - 1.0),
                NoteEvent::PolyBrightness { note, voice_id, brightness, .. } => voices.modulate(note, voice_id, 1, brightness * 2.0 - 1.0),
                NoteEvent::Choke { note, .. } => voices.choke(note),
                NoteEvent::PolyTuning { note, voice_id, tuning, .. } => voices.tune(note, voice_id, tuning),
                NoteEvent::PolyPan { note, voice_id, pan, .. } => voices.pan(note, voice_id, pan),
                NoteEvent::MidiPitchBend { value, .. } => voices.bend = value * 2.0 - 1.0,
                NoteEvent::MidiCC { cc: 1, value, .. } => voices.wheel = value,
                NoteEvent::MidiCC { cc: 120 | 123, .. } => voices.all_off(),
                _ => {}
            }
        }
        if at < len {
            voices.render_ports(&mut left[0][at..len], &mut right[0][at..len], v, &mut |k, i, x, y| port(at, k, i, x, y));
        }
        if self.editor.editor_open.load(Ordering::Relaxed) && let Ok(mut live) = self.editor.live.try_lock() {
            live.values[PLACE] = if voices.has_voices() { 1.0 + voices.sound.place() } else { 0.0 };
        }
        let last = (len as u32).saturating_sub(1);
        for (note, voice_id) in voices.take_ended().filter(|e| e.1 != Some(PREVIEW)) {
            ctx.send_event(NoteEvent::VoiceTerminated { timing: last, voice_id, channel: 0, note });
        }
        if !I::CONTROLS.is_empty() {
            for (k, (value, sent)) in voices.sound.controls().iter().zip(&mut self.sent).enumerate() {
                if let Some(value) = value {
                    lemon_small_fx::ticks::send_output(ctx, sent, k as u8, f64::from(*value), last);
                }
            }
            // It goes on between notes: its values can move then.
            return ProcessStatus::KeepAlive;
        }
        if voices.has_voices() {
            self.ringing = (voices.tail(v) * ctx.transport().sample_rate) as u64;
            return ProcessStatus::KeepAlive;
        }
        self.ringing = self.ringing.saturating_sub(len as u64);
        if self.ringing > 0 { ProcessStatus::KeepAlive } else { ProcessStatus::Normal }
    }
}

impl<I: Instrument> ClapPlugin for Player<I> {
    const CLAP_ID: &'static str = I::CLAP_ID;
    const CLAP_DESCRIPTION: Option<&'static str> = Some(I::ABOUT);
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = I::FEATURES;
}

impl<I: Instrument> Vst3Plugin for Player<I> {
    const VST3_CLASS_ID: [u8; 16] = I::CLASS_ID;
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Synth];
}

/// The parts of an [`Instrument`] every one writes the same way, and its place among the built-in plugins.
macro_rules! instrument {
    ($kind:ident, $sound:ty, $page:ident, $defs:expr, $id:literal, $class:literal, [$($feature:ident),*], $files:expr $(, $item:item)*) => {
        pub struct $kind;

        impl crate::Instrument for $kind {
            type Sound = $sound;
            const NAME: &'static str = $page.name;
            const CLAP_ID: &'static str = concat!("org.lemonstudio.", $id);
            const ABOUT: &'static str = $page.about;
            const CLASS_ID: [u8; 16] = *$class;
            const FEATURES: &'static [nih_plug::prelude::ClapFeature] =
                &[nih_plug::prelude::ClapFeature::Instrument, $(nih_plug::prelude::ClapFeature::$feature,)* nih_plug::prelude::ClapFeature::Stereo];
            const FILE_NAMES: &'static [&'static str] = $files;
            fn defs() -> &'static [crate::def::Def] {
                static TABLE_OF: std::sync::LazyLock<Vec<crate::def::Def>> = std::sync::LazyLock::new(|| Vec::from($defs));
                &TABLE_OF
            }
            fn spec() -> &'static lemon_small_fx::Spec {
                static SPEC_OF: std::sync::LazyLock<lemon_small_fx::Spec> = std::sync::LazyLock::new(|| {
                    crate::def::spec(
                        &$page,
                        <$kind as crate::Instrument>::AREA,
                        <$kind as crate::Instrument>::defs(),
                        |k, v| crate::def::text(&<$kind as crate::Instrument>::defs()[k], v),
                        |k, s| crate::def::parse(&<$kind as crate::Instrument>::defs()[k], s),
                        crate::state::blank::<$kind>,
                        <$kind as crate::Instrument>::older,
                        <$kind as crate::Instrument>::WAVE,
                    )
                });
                &SPEC_OF
            }
            $($item)*
        }

        os_plugkit::linked_clap_entry!(crate::Player<$kind>);
    };
}
pub(crate) use instrument;

/// A built-in instrument as the host sees it.
pub struct Entry {
    pub name: &'static str,
    /// The plugin names a project file has for it; the first is what a new channel stores.
    pub file_names: &'static [&'static str],
    /// Whether settings can be written as the file's own plugin.
    pub layout_known: bool,
    pub linked: &'static LinkedPlugin,
    /// Its outputs for controller links ([`Instrument::CONTROLS`]).
    pub controls: &'static [&'static str],
    /// The plugin's saved state for the file's state of its plugin, and back (`None`: nothing the file's plugin
    /// could be given).
    pub plugin_state_from_fl: fn(&[u8]) -> Vec<u8>,
    pub fl_from_plugin_state: fn(&[u8]) -> Option<Vec<u8>>,
    /// Whether a file's state holds what the instrument needs to play the channel ([`Instrument::plays`]).
    pub plays: fn(&[u8]) -> bool,
    pub spec: fn() -> &'static Spec,
    /// The first line of the instrument's text is the sample a project file keeps for the channel ([`Instrument::FILE_SAMPLE`]): these
    /// read it from the plugin's saved state and put another there.
    pub file_sample: bool,
    pub sample: fn(&[u8]) -> String,
    pub with_sample: fn(&[u8], &str) -> Vec<u8>,
    /// The plugin's saved state with other paths for the files its text names; `None` when none of them changes.
    pub map_files: fn(&[u8], &mut dyn FnMut(&str) -> Option<String>) -> Option<Vec<u8>>,
}

fn map_files<I: Instrument>(blob: &[u8], map: &mut dyn FnMut(&str) -> Option<String>) -> Option<Vec<u8>> {
    let raw = params::fl_from_plugin_state(I::spec(), blob)?;
    let raw = I::older(&raw).unwrap_or(raw);
    let mut block = state::Block::read(&raw, I::defs().len())?;
    block.text = state::map_files(&block.text, map)?;
    Some(params::plugin_state_from_fl(I::spec(), &block.to_bytes()))
}

fn sample<I: Instrument>(blob: &[u8]) -> String {
    params::fl_from_plugin_state(I::spec(), blob).map(|b| state::first_line(&b, I::defs().len()).to_string()).unwrap_or_default()
}

fn with_sample<I: Instrument>(blob: &[u8], path: &str) -> Vec<u8> {
    match params::fl_from_plugin_state(I::spec(), blob) {
        Some(b) => {
            let with = if I::KEEPS_LINES { state::with_first_line } else { state::with_text };
            params::plugin_state_from_fl(I::spec(), &with(&b, I::defs().len(), path))
        }
        None => blob.to_vec(),
    }
}

const fn entry<I: Instrument>(linked: &'static LinkedPlugin) -> Entry {
    Entry {
        name: I::NAME,
        file_names: I::FILE_NAMES,
        layout_known: I::LAYOUT_KNOWN,
        linked,
        controls: I::CONTROLS,
        plugin_state_from_fl: |fl| params::plugin_state_from_fl(I::spec(), &state::from_fl::<I>(fl)),
        fl_from_plugin_state: |blob| state::to_fl::<I>(&params::fl_from_plugin_state(I::spec(), blob)?),
        plays: |fl| I::plays(&state::from_fl::<I>(fl)),
        spec: I::spec,
        file_sample: I::FILE_SAMPLE,
        sample: sample::<I>,
        with_sample: with_sample::<I>,
        map_files: map_files::<I>,
    }
}

/// Every instrument here, in the picker's order.
pub static ALL: [Entry; 33] = [
    entry::<kick::Kick>(&kick::LINKED_PLUGIN),
    entry::<bass::Bass>(&bass::LINKED_PLUGIN),
    entry::<keys::Keys>(&keys::LINKED_PLUGIN),
    entry::<analog::Analog>(&analog::LINKED_PLUGIN),
    entry::<mini::Mini>(&mini::LINKED_PLUGIN),
    entry::<groove::Groove>(&groove::LINKED_PLUGIN),
    entry::<harmonics::Harmonics>(&harmonics::LINKED_PLUGIN),
    entry::<drums::Drums>(&drums::LINKED_PLUGIN),
    entry::<zones::Zones>(&zones::LINKED_PLUGIN),
    entry::<flow::Flow>(&flow::LINKED_PLUGIN),
    entry::<chop::Chop>(&chop::LINKED_PLUGIN),
    entry::<deep::prism::Prism>(&deep::prism::LINKED_PLUGIN),
    entry::<deep::strings::Strings>(&deep::strings::LINKED_PLUGIN),
    entry::<deep::saw::Saw>(&deep::saw::LINKED_PLUGIN),
    entry::<deep::matrix::Matrix>(&deep::matrix::LINKED_PLUGIN),
    entry::<deep::morph::Morph>(&deep::morph::LINKED_PLUGIN),
    entry::<deep::duo::Duo>(&deep::duo::LINKED_PLUGIN),
    entry::<deep::drumhead::Drumhead>(&deep::drumhead::LINKED_PLUGIN),
    entry::<deep::acid::Acid>(&deep::acid::LINKED_PLUGIN),
    entry::<deep::six::Six>(&deep::six::LINKED_PLUGIN),
    entry::<more::fm::Fm10>(&more::fm::LINKED_PLUGIN),
    entry::<more::pluck::Pluck>(&more::pluck::LINKED_PLUGIN),
    entry::<more::bassdrum::BassDrum>(&more::bassdrum::LINKED_PLUGIN),
    entry::<more::drumpad::Drumpad>(&more::drumpad::LINKED_PLUGIN),
    entry::<more::grains::Grains>(&more::grains::LINKED_PLUGIN),
    entry::<more::cutter::LoopCutter>(&more::cutter::LINKED_PLUGIN),
    entry::<more::traveler::Traveler>(&more::traveler::LINKED_PLUGIN),
    entry::<more::image::ImageSynth>(&more::image::LINKED_PLUGIN),
    entry::<more::speech::Speaker>(&more::speech::LINKED_PLUGIN),
    entry::<more::roulette::Roulette>(&more::roulette::LINKED_PLUGIN),
    entry::<more::twelve::Twelve>(&more::twelve::LINKED_PLUGIN),
    entry::<control::envelopes::Envelopes>(&control::envelopes::LINKED_PLUGIN),
    entry::<control::keyboard::Keyboard>(&control::keyboard::LINKED_PLUGIN),
];

/// The instrument that plays the channels of a project file's plugin `name`.
pub fn for_file(name: &str) -> Option<&'static Entry> {
    ALL.iter().find(|e| e.file_names.iter().any(|n| n.eq_ignore_ascii_case(name)))
}

pub fn named(name: &str) -> Option<&'static Entry> {
    ALL.iter().find(|e| e.name == name)
}
