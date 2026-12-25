// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Tools that change the notes on their way to an instrument, for a Lemon Container: a note goes in, others come out,
//! up to 16 outputs of them, each with its colour, velocity, fine pitch, pan and modulation. A [`Tool`] works on a
//! block's [`Event`]s; [`NoteTool`] is the plugin around one, with the settings and editor of the small effects.

pub mod color_mapper;
pub mod envelope;
pub mod key_mapper;
pub mod keyboard_splitter;
pub mod level_scaler;
pub mod script;
pub mod sequencer;

use std::marker::PhantomData;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use nih_plug::prelude::*;
use os_plugkit::linked::LinkedPlugin;
use os_ui::Rect;

use crate::params::{self, FxParams};
use crate::{live, Shared, Sound, Spec};

/// Events kept of a block, each way.
const EVENTS: usize = 2048;

/// The keys' names, C5 the middle one, as in the Piano roll.
#[rustfmt::skip]
pub const KEYS: [&str; 128] = [
    "C0", "C#0", "D0", "D#0", "E0", "F0", "F#0", "G0", "G#0", "A0", "A#0", "B0",
    "C1", "C#1", "D1", "D#1", "E1", "F1", "F#1", "G1", "G#1", "A1", "A#1", "B1",
    "C2", "C#2", "D2", "D#2", "E2", "F2", "F#2", "G2", "G#2", "A2", "A#2", "B2",
    "C3", "C#3", "D3", "D#3", "E3", "F3", "F#3", "G3", "G#3", "A3", "A#3", "B3",
    "C4", "C#4", "D4", "D#4", "E4", "F4", "F#4", "G4", "G#4", "A4", "A#4", "B4",
    "C5", "C#5", "D5", "D#5", "E5", "F5", "F#5", "G5", "G#5", "A5", "A#5", "B5",
    "C6", "C#6", "D6", "D#6", "E6", "F6", "F#6", "G6", "G#6", "A6", "A#6", "B6",
    "C7", "C#7", "D7", "D#7", "E7", "F7", "F#7", "G7", "G#7", "A7", "A#7", "B7",
    "C8", "C#8", "D8", "D#8", "E8", "F8", "F#8", "G8", "G#8", "A8", "A#8", "B8",
    "C9", "C#9", "D9", "D#9", "E9", "F9", "F#9", "G9", "G#9", "A9", "A#9", "B9",
    "C10", "C#10", "D10", "D#10", "E10", "F10", "F#10", "G10",
];
/// The names within an octave.
pub const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];

/// What a saved state holds after a version and `settings` ints.
pub(crate) fn kept(raw: &[u8], settings: usize) -> &[u8] {
    raw.get(4 + 4 * settings..).unwrap_or_default()
}

/// The saved state with what follows its settings changed; `size` is how long that is.
pub(crate) fn changed(raw: &[u8], settings: usize, size: usize, f: impl FnOnce(&mut [u8])) -> Vec<u8> {
    let mut raw = raw.to_vec();
    let from = 4 + 4 * settings;
    raw.resize(raw.len().max(from + size), 0);
    f(&mut raw[from..from + size]);
    raw
}

/// The part of a graph its positions from 0 to 1 cover.
pub(crate) fn inside(r: Rect) -> Rect {
    let m = crate::view::GRAPH_MARGIN;
    Rect::new(r.x + m, r.y + m, r.w - 2.0 * m, r.h - 2.0 * m)
}

/// A line between two places of a graph over `values`, as bytes from 0 to 255.
pub(crate) fn draw_bytes(values: &mut [u8], s: &crate::Stroke, reset: u8) {
    let at = |x: f32| (x * (values.len() - 1) as f32).round() as usize;
    let (a, b) = (at(s.from.0), at(s.to.0));
    for k in a.min(b)..=a.max(b) {
        let t = if a == b { 1.0 } else { (k as f32 - a as f32) / (b as f32 - a as f32) };
        values[k] = if s.right { reset } else { ((s.from.1 + (s.to.1 - s.from.1) * t) * 255.0).round() as u8 };
    }
}

/// The MIDI controller a tool's first controller output goes out as, the next ones after it.
pub const CONTROLLERS: u8 = 20;

/// A note and what it carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    pub key: u8,
    /// The note's colour, 0 to 15.
    pub color: u8,
    /// The output it goes out of, 0 to 15.
    pub port: u8,
    pub velocity: f32,
    /// Its own number, when whoever plays it gave one.
    pub id: Option<i32>,
    /// Semitones from the key.
    pub pitch: f32,
    /// Its loudness over the velocity's.
    pub gain: f32,
    /// -1 to 1, as the two after it.
    pub pan: f32,
    pub mod_x: f32,
    pub mod_y: f32,
}

impl Note {
    pub fn new(key: u8, velocity: f32) -> Note {
        Note { key, color: 0, port: 0, velocity, id: None, pitch: 0.0, gain: 1.0, pan: 0.0, mod_x: 0.0, mod_y: 0.0 }
    }

    /// Whether an event for `other` means this note.
    pub fn is(&self, other: &Note) -> bool {
        self.port == other.port
            && match (self.id, other.id) {
                (Some(a), Some(b)) => a == b,
                _ => (self.key, self.color) == (other.key, other.color),
            }
    }

    pub fn shape(&self, shape: Shape) -> f32 {
        match shape {
            Shape::Pitch => self.pitch,
            Shape::Gain => self.gain,
            Shape::Pan => self.pan,
            Shape::ModX => self.mod_x,
            Shape::ModY => self.mod_y,
        }
    }

    pub fn set_shape(&mut self, shape: Shape, value: f32) {
        *match shape {
            Shape::Pitch => &mut self.pitch,
            Shape::Gain => &mut self.gain,
            Shape::Pan => &mut self.pan,
            Shape::ModX => &mut self.mod_x,
            Shape::ModY => &mut self.mod_y,
        } = value;
    }
}

/// What a sounding note can be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Pitch,
    Gain,
    Pan,
    ModX,
    ModY,
}

pub const SHAPES: [Shape; 5] = [Shape::Gain, Shape::Pitch, Shape::Pan, Shape::ModX, Shape::ModY];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A note starts, with everything it has from its start.
    On(Note),
    /// It ends, its release velocity from 0 to 1.
    Off(Note, f32),
    /// It changes while it sounds.
    Shape(Note, Shape, f32),
}

/// The time a block covers.
#[derive(Clone, Copy, Debug)]
pub struct Block {
    pub frames: usize,
    pub rate: f32,
    pub tempo: f64,
    /// The song's position at the block's start while it plays.
    pub beats: Option<f64>,
    /// Beats in a bar.
    pub bar: f64,
    /// Whether a file is being made, so nobody waits for the sound.
    pub offline: bool,
}

/// Events at their frames.
pub type Events = Vec<(u32, Event)>;

pub trait Tool: Send + 'static {
    /// New settings: they act from this block on.
    fn set(&mut self, v: &[i32]);
    /// A new saved state, for a tool that keeps more in it than the settings.
    fn set_state(&mut self, _raw: &[u8]) {}
    fn reset(&mut self);
    /// Puts the block's notes out into `out`, in any order. `events` are in the order of their frames.
    fn process(&mut self, block: &Block, events: &[(u32, Event)], out: &mut Events);
    /// The values of its controller outputs from 0 to 1, when they changed.
    fn controllers(&mut self) -> &[f32] {
        &[]
    }
    /// Whether it has more to do with nothing coming in.
    fn busy(&self) -> bool {
        false
    }
    /// The numbers the editor's live pictures show.
    fn show(&self, _values: &mut [f32; live::VALUES]) {}
}

/// Which notes a tool put out for each one that is held.
pub struct Held {
    pairs: Vec<(Note, Note)>,
    next: i32,
}

impl Default for Held {
    fn default() -> Self {
        Held { pairs: Vec::with_capacity(EVENTS), next: 0 }
    }
}

impl Held {
    /// Remembers `new` as put out for `from` and numbers it. `None` when too many are held.
    pub fn start(&mut self, from: &Note, new: Note) -> Option<Note> {
        if self.pairs.len() == EVENTS {
            return None;
        }
        self.next = (self.next + 1) & 0x3fff_ffff;
        let new = Note { id: Some(self.next), ..new };
        self.pairs.push((*from, new));
        Some(new)
    }

    pub fn of<'a>(&'a mut self, from: &'a Note) -> impl Iterator<Item = &'a mut Note> {
        self.pairs.iter_mut().filter(|p| p.0.is(from)).map(|p| &mut p.1)
    }

    /// Ends what was put out for `from`.
    pub fn end(&mut self, at: u32, from: &Note, velocity: f32, out: &mut Events) {
        self.pairs.retain(|(f, n)| {
            let ends = f.is(from);
            if ends {
                out.push((at, Event::Off(*n, velocity)));
            }
            !ends
        });
    }

    pub fn clear(&mut self) {
        self.pairs.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }
}

/// Passes a change of a held note on to what was put out for it.
pub(crate) fn pass_shape(held: &mut Held, at: u32, from: &Note, shape: Shape, value: f32, out: &mut Events) {
    for n in held.of(from) {
        n.set_shape(shape, value);
        out.push((at, Event::Shape(*n, shape, value)));
    }
}

/// Numbers from 0 to 1 that look random.
pub(crate) struct Chance(u32);

impl Chance {
    pub fn new() -> Chance {
        Chance(0x2545_f491)
    }

    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    /// One of `n`.
    pub fn of(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n.saturating_sub(1))
    }
}

pub trait Kind: 'static + Send + Sync {
    const SPEC: &'static Spec;
    const CLAP_ID: &'static str;
    const VST3_CLASS_ID: [u8; 16];
    /// How many outputs its notes go to.
    const PORTS: u8 = 1;
    fn tool() -> Box<dyn Tool>;
}

pub struct NoteTool<K: Kind> {
    params: Arc<FxParams>,
    shared: Arc<Shared>,
    tool: Box<dyn Tool>,
    raw: Vec<u8>,
    raw_seen: u64,
    /// The settings now, in a list that keeps its size.
    now: Vec<i32>,
    rate: f32,
    offline: bool,
    input: Events,
    output: Events,
    kind: PhantomData<K>,
}

impl<K: Kind> Default for NoteTool<K> {
    fn default() -> Self {
        NoteTool {
            params: Arc::new(FxParams::strict(K::SPEC)),
            shared: Arc::default(),
            tool: K::tool(),
            raw: params::default_state(K::SPEC),
            raw_seen: u64::MAX,
            now: vec![0; K::SPEC.settings.len()],
            rate: 44100.0,
            offline: false,
            input: Vec::with_capacity(EVENTS),
            output: Vec::with_capacity(EVENTS),
            kind: PhantomData,
        }
    }
}

impl<K: Kind> NoteTool<K> {
    /// Gives the tool the settings, and the saved state when it is a new one.
    fn update(&mut self) {
        let v = self.params.raw_version.load(Ordering::Acquire);
        if v != self.raw_seen && let Ok(b) = self.params.raw.try_read() {
            self.raw.clone_from(&b);
            self.raw_seen = v;
            self.tool.set_state(&self.raw);
        }
        self.params.settings_into(&self.raw, &mut self.now);
        self.tool.set(&self.now);
    }

    /// Takes a note's levels into its start when they come with it.
    fn shape(&mut self, at: u32, note: Note, shape: Shape, value: f32) {
        let start = self.input.iter_mut().rev().take_while(|e| e.0 == at).find_map(|e| match &mut e.1 {
            Event::On(n) if n.is(&note) => Some(n),
            _ => None,
        });
        match start {
            Some(n) => n.set_shape(shape, value),
            None => push(&mut self.input, at, Event::Shape(note, shape, value)),
        }
    }
}

fn push(events: &mut Events, at: u32, event: Event) {
    if events.len() < EVENTS {
        events.push((at, event));
    }
}

fn half(x: f32) -> f32 {
    ((x + 1.0) * 0.5).clamp(0.0, 1.0)
}

/// The host's events for one of the tool's.
fn send<S>(at: u32, event: Event, mut put: impl FnMut(NoteEvent<S>)) {
    let shaped = |n: &Note, shape: Shape, x: f32| {
        let (timing, voice_id, channel, note) = (at, n.id, n.port << 4 | n.color & 15, n.key);
        match shape {
            Shape::Pitch => NoteEvent::PolyTuning { timing, voice_id, channel, note, tuning: x },
            Shape::Gain => NoteEvent::PolyVolume { timing, voice_id, channel, note, gain: x },
            Shape::Pan => NoteEvent::PolyPan { timing, voice_id, channel, note, pan: x },
            Shape::ModX => NoteEvent::PolyExpression { timing, voice_id, channel, note, expression: half(x) },
            Shape::ModY => NoteEvent::PolyBrightness { timing, voice_id, channel, note, brightness: half(x) },
        }
    };
    match event {
        Event::On(n) => {
            put(NoteEvent::NoteOn { timing: at, voice_id: n.id, channel: n.port << 4 | n.color & 15, note: n.key, velocity: n.velocity });
            for shape in SHAPES {
                let x = n.shape(shape);
                if x != if shape == Shape::Gain { 1.0 } else { 0.0 } {
                    put(shaped(&n, shape, x));
                }
            }
        }
        Event::Off(n, velocity) => {
            put(NoteEvent::NoteOff { timing: at, voice_id: n.id, channel: n.port << 4 | n.color & 15, note: n.key, velocity });
        }
        Event::Shape(n, shape, x) => put(shaped(&n, shape, x)),
    }
}

impl<K: Kind> Plugin for NoteTool<K> {
    const NAME: &'static str = K::SPEC.name;
    const VENDOR: &'static str = "Lemon Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout::const_default()];
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::MidiCCs;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    #[cfg(feature = "editor")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(crate::editor::FxEditor::new(K::SPEC, self.params.clone(), self.shared.clone())))
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, _ctx: &mut impl InitContext<Self>) -> bool {
        self.rate = config.sample_rate;
        self.offline = config.process_mode == ProcessMode::Offline;
        self.shared.rate.store(config.sample_rate.round() as u32, Ordering::Relaxed);
        self.raw_seen = u64::MAX;
        self.update();
        true
    }

    fn reset(&mut self) {
        self.tool.reset();
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, ctx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        self.update();
        self.input.clear();
        self.output.clear();
        while let Some(event) = ctx.next_event() {
            let note = |key, channel, id| Note { color: channel & 15, id, ..Note::new(key, 0.0) };
            match event {
                NoteEvent::NoteOn { timing, voice_id, channel, note: key, velocity } => {
                    push(&mut self.input, timing, Event::On(Note { velocity, ..note(key, channel, voice_id) }));
                }
                NoteEvent::NoteOff { timing, voice_id, channel, note: key, velocity } => {
                    push(&mut self.input, timing, Event::Off(note(key, channel, voice_id), velocity));
                }
                NoteEvent::Choke { timing, voice_id, channel, note: key } => {
                    push(&mut self.input, timing, Event::Off(note(key, channel, voice_id), 0.0));
                }
                NoteEvent::PolyTuning { timing, voice_id, channel, note: key, tuning } => {
                    self.shape(timing, note(key, channel, voice_id), Shape::Pitch, tuning);
                }
                NoteEvent::PolyVolume { timing, voice_id, channel, note: key, gain } => {
                    self.shape(timing, note(key, channel, voice_id), Shape::Gain, gain);
                }
                NoteEvent::PolyPan { timing, voice_id, channel, note: key, pan } => {
                    self.shape(timing, note(key, channel, voice_id), Shape::Pan, pan);
                }
                NoteEvent::PolyExpression { timing, voice_id, channel, note: key, expression } => {
                    self.shape(timing, note(key, channel, voice_id), Shape::ModX, expression * 2.0 - 1.0);
                }
                NoteEvent::PolyBrightness { timing, voice_id, channel, note: key, brightness } => {
                    self.shape(timing, note(key, channel, voice_id), Shape::ModY, brightness * 2.0 - 1.0);
                }
                // The wheels and controllers go past the tool.
                e @ (NoteEvent::MidiPitchBend { .. } | NoteEvent::MidiCC { .. } | NoteEvent::MidiChannelPressure { .. }) => ctx.send_event(e),
                _ => {}
            }
        }
        let t = ctx.transport();
        let block = Block {
            frames: buffer.samples(),
            rate: self.rate,
            tempo: t.tempo.unwrap_or(140.0).max(1.0),
            beats: if t.playing { t.pos_beats() } else { None },
            bar: match (t.time_sig_numerator, t.time_sig_denominator) {
                (Some(n), Some(d)) if n > 0 && d > 0 => f64::from(n) * 4.0 / f64::from(d),
                _ => 4.0,
            },
            offline: self.offline,
        };
        self.tool.process(&block, &self.input, &mut self.output);
        self.output.sort_by_key(|e| e.0);
        for &(at, event) in &self.output {
            send(at, event, |e| ctx.send_event(e));
        }
        for (k, value) in self.tool.controllers().iter().enumerate().take(12) {
            ctx.send_event(NoteEvent::MidiCC { timing: 0, channel: 0, cc: CONTROLLERS + k as u8, value: value.clamp(0.0, 1.0) });
        }
        if self.shared.editor_open.load(Ordering::Relaxed) && let Ok(mut live) = self.shared.live.try_lock() {
            live.follow(ctx.transport());
            self.tool.show(&mut live.values);
        }
        if self.tool.busy() { ProcessStatus::KeepAlive } else { ProcessStatus::Normal }
    }
}

impl<K: Kind> ClapPlugin for NoteTool<K> {
    const CLAP_ID: &'static str = K::CLAP_ID;
    const CLAP_DESCRIPTION: Option<&'static str> = Some(K::SPEC.about);
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::NoteEffect, ClapFeature::Utility];
    const CLAP_NOTE_OUTPUT_PORTS: u8 = K::PORTS;
}

impl<K: Kind> Vst3Plugin for NoteTool<K> {
    const VST3_CLASS_ID: [u8; 16] = K::VST3_CLASS_ID;
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = &[Vst3SubCategory::Instrument, Vst3SubCategory::Tools];
}

/// The sound of a note tool's description: it has none.
pub struct Silent;

impl Sound for Silent {
    fn set(&mut self, _: &[i32]) {}
    fn set_sample_rate(&mut self, _: u32) {}
    fn reset(&mut self) {}
    fn process(&mut self, _: &mut [f32], _: &mut [f32]) {}
}

/// A note tool's description and plugin, its editor laid out as an effect's.
macro_rules! tool {
    (
        $plugin:ident, $kind:ident, $id:literal, $class:literal, $ports:literal,
        $name:literal, $word:literal, $about:literal, $knobs:expr,
        page $wide:literal [$($part:expr),* $(,)?],
        tool $tool:expr
        $(, with { $($field:ident : $value:expr),* $(,)? })?
    ) => {
        crate::page::described!(
            $name, $word, $about, $knobs,
            page $wide [$($part),*],
            sound |_, _| Box::new(crate::notes::Silent)
            $(, with { $($field : $value),* })?
        );

        pub struct $kind;

        impl crate::notes::Kind for $kind {
            const SPEC: &'static crate::Spec = SPEC;
            const CLAP_ID: &'static str = concat!("org.lemonstudio.", $id);
            const VST3_CLASS_ID: [u8; 16] = *$class;
            const PORTS: u8 = $ports;
            fn tool() -> Box<dyn crate::notes::Tool> {
                Box::new($tool)
            }
        }

        pub type $plugin = crate::notes::NoteTool<$kind>;

        os_plugkit::linked_clap_entry!($plugin);
    };
}
pub(crate) use tool;

/// The tools, in the picker's order.
pub static ALL: [(&str, &LinkedPlugin); 7] = [
    (color_mapper::NAME, &color_mapper::LINKED_PLUGIN),
    (envelope::NAME, &envelope::LINKED_PLUGIN),
    (key_mapper::NAME, &key_mapper::LINKED_PLUGIN),
    (keyboard_splitter::NAME, &keyboard_splitter::LINKED_PLUGIN),
    (level_scaler::NAME, &level_scaler::LINKED_PLUGIN),
    (script::NAME, &script::LINKED_PLUGIN),
    (sequencer::NAME, &sequencer::LINKED_PLUGIN),
];

#[cfg(test)]
pub(crate) mod testing {
    use super::*;

    pub const BLOCK: Block = Block { frames: 480, rate: 48000.0, tempo: 120.0, beats: None, bar: 4.0, offline: true };

    pub fn note(key: u8, color: u8) -> Note {
        Note { color, id: Some(i32::from(key) + 1000), ..Note::new(key, 0.5) }
    }

    /// One block's output, sorted.
    pub fn play(tool: &mut dyn Tool, events: &[(u32, Event)]) -> Events {
        let mut out = Vec::new();
        tool.process(&BLOCK, events, &mut out);
        out.sort_by_key(|e| e.0);
        out
    }

    pub fn starts(events: &Events) -> Vec<Note> {
        events.iter().filter_map(|e| if let Event::On(n) = e.1 { Some(n) } else { None }).collect()
    }

    pub fn ends(events: &Events) -> usize {
        events.iter().filter(|e| matches!(e.1, Event::Off(..))).count()
    }
}
