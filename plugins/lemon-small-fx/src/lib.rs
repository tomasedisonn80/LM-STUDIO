// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's small effects as VST3 / CLAP plugins (nih-plug): Lemon Soft Clipper, Lemon Fast Distortion, Lemon
//! Balance, Lemon Stereo Enhancer, Lemon Transient Processor, Lemon Chorus, Lemon Stereo Shaper, Lemon Filter, Lemon
//! Flanger and Lemon Phaser (and the settings and editors of the controllers, Lemon Peak Controller's
//! [`peak_controller`] and Lemon Formula Controller's [`formula_controller`], with the ticks they share, [`ticks`], and
//! Lemon Vocoder's, [`vocoder`]).
//! Each is a handful of settings over a sound of `os_engine::effects`, so they share everything but their
//! description: the plugin, its parameters and saved state ([`params`]), the Pith editor ([`editor`], [`view`]). A
//! description ([`Spec`]) gives the settings, their value texts, the editor's cards and controls, and the sound. The
//! plugin modules (`plugins/lemon-soft-clipper` and the others) export one each.
//!
// spec: plugins/lemon-small-effects.md (§1 how they are built, §5 parameters and state), the plugin pages
// (plugins/lemon-soft-clipper.md, lemon-fast-distortion.md, lemon-balance.md, lemon-stereo-enhancer.md,
// lemon-transient-processor.md, lemon-chorus.md, lemon-stereo-shaper.md, lemon-filter.md, lemon-flanger.md,
// lemon-phaser.md), plugins/plugin-formats.md
#![allow(semicolon_in_expressions_from_non_local_macros)]

pub mod analog_phaser;
pub mod auto_pan;
pub mod capture;
pub mod balance;
pub mod band_splitter;
pub mod bass_harmonics;
pub mod chorus;
pub mod classic_vocoder;
pub mod clock;
pub mod compressor;
pub mod convolver;
pub mod delay_bank;
#[cfg(feature = "editor")]
pub mod editor;
pub mod fast_distortion;
pub mod filter;
pub mod flanger;
pub mod formula_controller;
pub mod freq_shifter;
mod impulse_editor;
pub mod keyboard_lights;
pub mod level_meter;
pub mod live;
pub mod loudness;
pub mod midi_synth;
pub mod multiband_delay;
pub mod notebook;
pub mod page;
pub use page::moved;
pub mod morph_eq;
pub mod notes;
pub mod multiband;
pub mod overdrive;
pub mod params;
pub mod peak_controller;
pub(crate) mod pages;
pub mod phaser;
pub mod master_compressor;
pub mod pitch_shifter;
mod planar;
pub mod quick_loudness;
pub mod rich_notebook;
pub mod send;
pub mod seven_band;
pub mod soft_clipper;
pub mod spectrum;
pub mod squeeze;
pub mod stereo_enhancer;
pub mod stereo_shaper;
pub mod step_gate;
mod step_gate_dsp;
pub mod step_repeat;
mod step_repeat_dsp;
pub mod stereo_spread;
pub mod sweetener;
pub mod tempo_delay;
pub mod ticks;
pub mod transient_processor;
pub mod tuner;
pub mod turntable;
pub mod unison_flanger;
mod video;
pub mod video_player;
pub mod mute;
pub mod tone_filter;
pub mod view;
pub mod transient_splitter;
pub mod visualizer;
pub mod vocoder;
pub mod waves;
pub mod vocal_harmony;
mod vocal_harmony_dsp;
pub mod voice_tuner;
pub mod wave_shaper;
pub mod web_notebook;
pub mod xy_controller;
pub mod xyz_controller;

use std::marker::PhantomData;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use nih_plug::prelude::*;
use os_ui::{Canvas, Color, Rect};

use live::Live;
use params::FxParams;

/// The most settings an effect here, or an instrument described the same way (`lemon-instruments`), has.
pub const MAX: usize = 4200;

/// The id of a [`Control::File`] that takes a sampled instrument: its dialog also lists SoundFonts and the like.
pub const PROGRAM_FILE: &str = "sounds";
/// The [`Control::File`] of this name is a picture's.
pub const PICTURE: &str = "picture";

/// One setting: the original's saved state holds it as int `k` (its place in [`Spec::settings`], unless
/// [`Spec::fields`] maps it).
pub struct Setting {
    /// The parameter's id (host automation and saved sessions).
    pub id: &'static str,
    /// The name hosts and the hint show.
    pub name: &'static str,
    /// The stored range, also the knob's.
    pub range: (i32, i32),
    /// A new instance's value.
    pub start: i32,
    /// Where a drag lands when it comes near and a wheel step stops (the centre of a bipolar knob, unity gain).
    pub magnet: Option<i32>,
}

/// A control of the editor.
#[derive(Clone, Copy)]
pub enum Control {
    /// A Pith dial of radius `r` centred at (`cx`, `cy`), its caption under it (the value text, in lemon, when the
    /// caption is empty).
    Knob { id: &'static str, cx: f32, cy: f32, r: f32, caption: &'static str, bipolar: bool },
    /// A radio list: one row per value from the range's minimum, 16 px apart from `top`, a toggle at `x` and the name
    /// beside it.
    Choice { id: &'static str, x: f32, top: f32, names: &'static [&'static str] },
    /// A list of names to pick from, filled down its `cols` columns over `rect`: one per value from the range's minimum.
    Names { id: &'static str, rect: Rect, cols: usize, names: &'static [&'static str] },
    /// A vertical fader over `top..bot` at `x`, its fill in `col` from the bottom (from the middle when `bipolar`),
    /// `label` over it and ticks at `marks` (normalised).
    Fader { id: &'static str, x: f32, top: f32, bot: f32, label: &'static str, col: Color, bipolar: bool, marks: &'static [f32] },
    /// A button centred at (`cx`, `cy`) that shows the value's envelope shape; a click steps to the next value.
    Shape { id: &'static str, cx: f32, cy: f32 },
    /// A tile (Lemon Chorus's grid): its own card over `x0..x1`, `y0..y1`, a small dial at the left, the caption in a
    /// field at the top right and the value text under it.
    Tile { id: &'static str, x0: f32, y0: f32, x1: f32, y1: f32, caption: &'static str },
    /// A line of text kept in the saved state, not a parameter (Lemon Formula Controller's formula): a field over
    /// `x0..x1`, `y0..y1` showing the text, a status line under it. `show` reads the text and the status from the saved
    /// state, `edit` gives the saved state with a typed text. A click opens the type-in box on it.
    Text { id: &'static str, x0: f32, y0: f32, x1: f32, y1: f32, show: fn(&[u8]) -> (String, String), edit: fn(&[u8], &str) -> Vec<u8> },
    /// A scrollable field for stored text with line editing. Its reader returns newline-separated plain text.
    TextLines { id: &'static str, rect: Rect, show: fn(&[u8]) -> String, edit: fn(&[u8], &str) -> Vec<u8> },
    /// The names of the editor's pages, one of which shows at a time.
    Tabs { rect: Rect, names: &'static [&'static str] },
    /// The controls from here to the next one are on this page only.
    Tab(usize),
    /// A caption centred at `x`, its top at `y`, as [`Spec::labels`].
    Label { x: f32, y: f32, text: &'static str },
    /// A card of one page ([`Spec::cards`] are on every page).
    Card(Card),
    /// A picture of the settings on a page, as [`Spec::display`].
    Picture { rect: Rect, draw: fn(&mut Canvas, Rect, &[i32]) },
    /// A graph kept in the saved state, drawn on with the mouse. `draw` gets the saved state, the settings and the
    /// pointer (as in [`Stroke`]) while it is over the graph; `edit` gives the saved state after a stroke, `None` when
    /// it changes nothing. `help` is the hint.
    Graph { id: &'static str, rect: Rect, help: &'static str, draw: GraphDraw, edit: GraphEdit },
    /// A graph along a sound, as [`Control::Graph`], which the wheel zooms and the middle button or the bar at its bottom
    /// moves along. Positions across it run over the whole sound; `draw` also gets the part in view.
    Wave { id: &'static str, rect: Rect, help: &'static str, draw: WaveDraw, edit: GraphEdit },
    /// A button to hold while the sound plays: let go, `act` gives the saved state for what was heard before the effect.
    Listen { id: &'static str, rect: Rect, caption: &'static str, help: &'static str, act: fn(&[u8], &[i32], &live::Heard) -> Option<Vec<u8>> },
    /// A button that changes the saved state, and the settings with those in it: `act` gives the new one, `on` says whether it is lit. `help` is the hint.
    Button { id: &'static str, rect: Rect, caption: &'static str, help: &'static str, on: fn(&[u8]) -> bool, act: fn(&[u8], &[i32]) -> Option<Vec<u8>> },
    /// A button that opens a menu. `items` reads its lines from the saved state (`Some`: a line that is ticked or not) and
    /// `pick` says what a line does, at the song's tempo. `auto`, if any, is asked after a file is chosen, until it does
    /// not say [`Picked::Wait`].
    Menu { id: &'static str, rect: Rect, caption: &'static str, help: &'static str, items: MenuItems, pick: MenuPick, auto: Option<fn(&[u8], &[i32]) -> Picked> },
    /// A button that records what comes into the effect ([`capture`]): `save` gives the saved state with its file.
    Record { id: &'static str, rect: Rect, save: fn(&[u8], &str) -> Vec<u8> },
    /// A button that puts one click into the effect's sound.
    Click { id: &'static str, rect: Rect },
    /// A picture of the sound while it plays (a meter, a spectrum, a clock), from what the audio thread leaves in
    /// [`Live`].
    Live { id: &'static str, rect: Rect, draw: LiveDraw },
    /// As [`Control::Text`], for the path of an audio file: a click opens the desktop's file dialog, and a file dropped
    /// on the editor goes here.
    File { id: &'static str, x0: f32, y0: f32, x1: f32, y1: f32, show: fn(&[u8]) -> (String, String), edit: fn(&[u8], &str) -> Vec<u8> },
    /// A field that shows the chosen one of `names` (from the range's minimum); a click opens them as a menu.
    List { id: &'static str, rect: Rect, names: &'static [&'static str] },
    /// A toggle with its name beside it: a click turns a setting of 0 and 1 over.
    Switch { id: &'static str, x: f32, y: f32, name: &'static str },
    /// A grid of buttons, one for each value, `cols` in a row. `name` reads a value's name from the saved state.
    Cells { id: &'static str, rect: Rect, cols: usize, name: fn(&[u8], i32) -> String },
    /// A pad that moves two other settings at once. While it is held, the setting `off` (if any) is 0.
    Pad { id: &'static str, x: &'static str, y: &'static str, rect: Rect, off: Option<&'static str> },
    /// A dial whose name and value text `show` reads from the saved state and the value; not there without them.
    Slot { id: &'static str, cx: f32, cy: f32, show: SlotShow },
    /// `control`, there only while setting number `setting` has a value whose bit is set in `values`.
    When { setting: usize, values: u64, control: &'static Control },
}

pub type MenuItems = fn(&[u8]) -> Vec<(&'static str, Option<bool>)>;
pub type MenuPick = fn(&[u8], &[i32], usize, f64) -> Picked;

/// What a line of a [`Control::Menu`] does.
#[derive(Clone, Debug, PartialEq)]
pub enum Picked {
    /// Something else was done: the editor's hint line says so.
    Said(String),
    /// These notes go to the channel's piano roll.
    Notes(Vec<os_hostlink::NoteOut>),
    /// The new saved state.
    State(Vec<u8>),
    Nothing,
    /// The file is still loading.
    Wait,
}

pub type SlotShow = fn(&[u8], i32) -> Option<(String, String)>;
pub type LiveDraw = fn(&mut Canvas, Rect, &[i32], &Live);
pub type GraphDraw = fn(&mut Canvas, Rect, &[u8], &[i32], Option<(f32, f32)>);
/// As [`GraphDraw`], with the part of the sound in view before the pointer.
pub type WaveDraw = fn(&mut Canvas, Rect, &[u8], &[i32], (f32, f32), Option<(f32, f32)>);
pub type GraphEdit = fn(&[u8], &[i32], &mut Stroke) -> Option<Vec<u8>>;

/// The mouse over a [`Control::Graph`], button down: positions run from (0, 0) at the bottom left to (1, 1).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stroke {
    /// Where the last event was, and where this one is.
    pub from: (f32, f32),
    pub to: (f32, f32),
    /// The press that starts the stroke.
    pub first: bool,
    pub right: bool,
    /// What the stroke holds: the graph's own number, kept from event to event.
    pub held: usize,
    /// The press adds something: Ctrl was down, or it was the second of a double click.
    pub add: bool,
    /// Five pixels across and up: how near to a thing the pointer takes hold of it.
    pub near: (f32, f32),
    /// A key to hear until the button is let go, for an instrument.
    pub play: Option<u8>,
}

impl Control {
    pub fn id(&self) -> &'static str {
        match self {
            Control::Knob { id, .. }
            | Control::Choice { id, .. }
            | Control::Fader { id, .. }
            | Control::Shape { id, .. }
            | Control::Tile { id, .. }
            | Control::Text { id, .. }
            | Control::TextLines { id, .. }
            | Control::Graph { id, .. }
            | Control::Wave { id, .. }
            | Control::Listen { id, .. }
            | Control::Button { id, .. }
            | Control::Menu { id, .. }
            | Control::Record { id, .. }
            | Control::Click { id, .. }
            | Control::Live { id, .. }
            | Control::File { id, .. }
            | Control::List { id, .. }
            | Control::Names { id, .. }
            | Control::Switch { id, .. }
            | Control::Slot { id, .. }
            | Control::Cells { id, .. }
            | Control::Pad { id, .. } => id,
            Control::When { control, .. } => control.id(),
            Control::Tabs { .. } | Control::Tab(_) | Control::Label { .. } | Control::Card(_) | Control::Picture { .. } => "",
        }
    }

    /// The control itself, whatever it depends on.
    pub fn inner(&self) -> &Control {
        match self {
            Control::When { control, .. } => control.inner(),
            c => c,
        }
    }
}

/// Where the wordmark goes: the lemon mark and LEMON beside the name on one line centred at `y`, or (`stacked`) LEMON
/// over the name, its top at `y`. `anchor` is the share of its width left of `x` (1 = right edge on `x`).
pub struct Mark {
    pub x: f32,
    pub y: f32,
    pub anchor: f32,
    pub stacked: bool,
}

/// An outlined card under a ruled heading (no heading when it is empty).
#[derive(Clone, Copy)]
pub struct Card {
    pub x0: f32,
    pub x1: f32,
    pub y0: f32,
    pub y1: f32,
    pub heading: &'static str,
}

/// A well that pictures the settings (a transfer curve, the output balance).
pub struct Display {
    pub r: Rect,
    pub draw: fn(&mut Canvas, Rect, &[i32]),
}

/// The sound of an effect, made for a sample rate from the settings in the original's order.
pub trait Sound: Send {
    /// New settings: they act from this block on (gains glide where the original's do).
    fn set(&mut self, v: &[i32]);
    /// A new saved state, for a sound that plays more of it than the settings (a drawn curve).
    fn set_state(&mut self, _raw: &[u8]) {}
    fn set_sample_rate(&mut self, rate: u32);
    /// Forgets what the sound holds (a delay line), as at the start of a song.
    fn reset(&mut self);
    /// Fixed processing latency, in frames at the initialized sample rate.
    fn latency(&self) -> u32 { 0 }
    /// True when a ringing effect has drained to silence and has no free-running modulation needing wakeups.
    fn is_quiet(&self) -> bool { false }
    /// The transport for effects that derive their phase from the project.
    fn follow_transport(&mut self, _transport: &Transport) {}
    /// A key pressed (its velocity from 0 to 1) or let go (`None`), for a [`Kind::MIDI_INPUT`].
    fn key(&mut self, _note: u8, _velocity: Option<f32>) {}
    /// Any event of a [`Kind::MIDI_INPUT`].
    fn event(&mut self, event: &NoteEvent<()>) {
        match *event {
            NoteEvent::NoteOn { note, velocity, .. } => self.key(note, Some(velocity)),
            NoteEvent::NoteOff { note, .. } | NoteEvent::Choke { note, .. } => self.key(note, None),
            _ => {}
        }
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    fn process_aux(&mut self, left: &mut [f32], right: &mut [f32], aux_l: &mut [f32], aux_r: &mut [f32]) {
        self.process(left, right);
        aux_l.fill(0.0);
        aux_r.fill(0.0);
    }
    /// Processes with a sidechain (empty without one) and several outputs beside the main one.
    fn process_ports(&mut self, left: &mut [f32], right: &mut [f32], _key: (&[f32], &[f32]), sends: &mut [(&mut [f32], &mut [f32])]) {
        self.process(left, right);
        for (l, r) in sends {
            l.fill(0.0);
            r.fill(0.0);
        }
    }
    /// Fills in what a controller puts out for links ([`Kind::MIDI_OUTPUT`]) and returns how many there are.
    fn outputs(&self, _out: &mut [f64; OUTPUTS]) -> usize {
        0
    }
    /// The numbers the editor's live pictures show.
    fn show(&self, _values: &mut [f32; live::VALUES]) {}
    /// Processes with the signal of the plugin's sidechain input.
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], _key_l: &[f32], _key_r: &[f32]) {
        self.process(left, right);
    }
}

/// Everything that makes one of the effects.
pub struct Spec {
    /// "Lemon Soft Clipper": the plugin's name.
    pub name: &'static str,
    /// The wordmark's word: "SOFT CLIPPER".
    pub word: &'static str,
    /// The About menu's line: "Lemon Studio's soft clipper".
    pub about: &'static str,
    /// The settings in the original's saved order.
    pub settings: &'static [Setting],
    /// The version the original's saved state starts with (an int before the settings), if it has one. A stored
    /// state with a higher version is not read (spec §5), unless `any_version`.
    pub version: Option<i32>,
    /// Every version of the saved state is read the same way (Fruity Stereo Shaper's).
    pub any_version: bool,
    /// The int (after the version) each setting is, when that is not its place: an int left out is kept as stored
    /// (Lemon Stereo Shaper leaves out the difference output); [`params::BYTE`] for a switch stored in the byte after
    /// the ints (Lemon Filter's Center). Empty: setting k is int k.
    pub fields: &'static [usize],
    /// The bytes a new instance's saved state has after the settings (kept as stored otherwise).
    pub tail: &'static [u8],
    /// A new instance's whole saved state, when the description makes it (Vocodex's, with its curves and the ints no
    /// setting covers); `None`: the version, the settings' starts and the tail.
    pub blank: Option<fn() -> Vec<u8>>,
    /// Gives a state saved before the plugin gained settings the form it has now; `None` for one that has it.
    pub older: Option<fn(&[u8]) -> Option<Vec<u8>>>,
    /// Where the settings' ints start in a stored state, for a state whose part before them varies in length
    /// (Vocodex's curves): `None` from it when the state cannot be read. `None` here: right after the version.
    pub locate: Option<fn(&[u8]) -> Option<usize>>,
    /// Editor size in logical pixels.
    pub size: (u32, u32),
    pub cards: &'static [Card],
    pub controls: &'static [Control],
    pub display: Option<Display>,
    pub mark: Mark,
    /// The hint well (`None`: the hint goes in the display's top-left corner); on the wordmark's line it stops 16 px
    /// short of it.
    pub hint: Option<Rect>,
    /// Captions that belong to no control: (centre x, top, text).
    pub labels: &'static [(f32, f32, &'static str)],
    /// A setting's value text.
    pub text: fn(usize, i32) -> String,
    /// A typed value for a setting.
    pub parse: fn(usize, &str) -> Option<i32>,
    pub sound: fn(u32, &[i32]) -> Box<dyn Sound>,
    /// The sound rings on after the input stops (a delay line).
    pub rings: bool,
}

impl Spec {
    /// Setting index of an id.
    pub fn index(&self, id: &str) -> Option<usize> {
        self.settings.iter().position(|s| s.id == id)
    }

    /// The settings a new instance starts on.
    pub fn start(&self) -> Vec<i32> {
        self.settings.iter().map(|s| s.start).collect()
    }
}

const STEREO_LAYOUT: AudioIOLayout = AudioIOLayout {
    main_input_channels: NonZeroU32::new(2),
    main_output_channels: NonZeroU32::new(2),
    ..AudioIOLayout::const_default()
};

/// The most outputs a controller here has.
pub const OUTPUTS: usize = 4;
/// The most outputs beside the main one.
const SENDS: usize = 3;

/// What makes a plugin type of one of the effects: its description, ports and identifiers.
pub trait Kind: 'static + Send + Sync {
    const SPEC: &'static Spec;
    const CLAP_ID: &'static str;
    const CLAP_DESCRIPTION: &'static str;
    const CLAP_FEATURES: &'static [ClapFeature];
    const VST3_CLASS_ID: [u8; 16];
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory];
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[STEREO_LAYOUT];
    const USES_TRANSPORT: bool = false;
    const SAMPLE_ACCURATE_AUTOMATION: bool = false;
    const MIDI_INPUT: MidiConfig = MidiConfig::None;
    const MIDI_OUTPUT: MidiConfig = MidiConfig::None;
}

/// What the audio thread and the editor share.
pub struct Shared {
    pub rate: AtomicU32,
    /// Set while an editor is open.
    pub editor_open: AtomicBool,
    /// What the open editor pictures of the sound. The audio thread only tries this lock.
    pub live: Mutex<Live>,
    /// Keys the editor plays and lets go of (`None`), for an instrument. The audio thread only tries this lock.
    pub previews: Mutex<Vec<(u8, Option<f32>)>>,
    pub capture: capture::Capture,
    /// The song's tempo in hundredths, where the plugin leaves it.
    pub tempo: AtomicU32,
}

impl Default for Shared {
    fn default() -> Self {
        Shared { rate: AtomicU32::new(44100), editor_open: AtomicBool::new(false), live: Mutex::default(), previews: Mutex::default(), capture: Default::default(), tempo: AtomicU32::new(14000) }
    }
}

/// One of the effects as a plugin.
pub struct SmallFx<K: Kind> {
    params: Arc<FxParams>,
    shared: Arc<Shared>,
    /// Made in `initialize` (for the sample rate).
    dsp: Option<Box<dyn Sound>>,
    raw: Vec<u8>,
    raw_seen: u64,
    /// The `raw_seen` whose state the sound has.
    raw_set: u64,
    /// The settings now, in a list that keeps its size.
    now: Vec<i32>,
    /// The latency the host was told.
    latency: u32,
    /// The controller outputs last sent.
    sent: [Option<(u16, u8)>; OUTPUTS],
    kind: PhantomData<K>,
}

impl<K: Kind> Default for SmallFx<K> {
    fn default() -> Self {
        SmallFx {
            params: Arc::new(FxParams::new(K::SPEC)),
            shared: Arc::new(Shared::default()),
            dsp: None,
            raw: params::default_state(K::SPEC),
            raw_seen: u64::MAX,
            raw_set: u64::MAX,
            now: vec![0; K::SPEC.settings.len()],
            latency: 0,
            sent: [None; OUTPUTS],
            kind: PhantomData,
        }
    }
}

impl<K: Kind> SmallFx<K> {
    /// The saved state's copy (never blocks: keeps the last one while the editor writes).
    fn read_raw(&mut self) {
        let v = self.params.raw_version.load(Ordering::Acquire);
        if v == self.raw_seen {
            return;
        }
        if let Ok(b) = self.params.raw.try_read() {
            self.raw.clone_from(&b);
            self.raw_seen = v;
        }
    }

    /// Gives the sound the saved state when it is a new one.
    fn send_raw(&mut self) {
        if let Some(d) = self.dsp.as_mut().filter(|_| self.raw_set != self.raw_seen) {
            d.set_state(&self.raw);
            self.raw_set = self.raw_seen;
        }
    }

    /// The settings the sound plays, which stay in `now` (no allocation).
    fn settings(&mut self) -> &[i32] {
        self.read_raw();
        self.params.settings_into(&self.raw, &mut self.now);
        &self.now
    }
}

impl<K: Kind> Plugin for SmallFx<K> {
    const NAME: &'static str = K::SPEC.name;
    const VENDOR: &'static str = "Lemon Studio";
    const URL: &'static str = "";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");

    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = K::AUDIO_IO_LAYOUTS;
    const SAMPLE_ACCURATE_AUTOMATION: bool = K::SAMPLE_ACCURATE_AUTOMATION;
    const MIDI_INPUT: MidiConfig = K::MIDI_INPUT;
    const MIDI_OUTPUT: MidiConfig = K::MIDI_OUTPUT;

    type SysExMessage = ();
    type BackgroundTask = ();

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    #[cfg(feature = "editor")]
    fn editor(&mut self, _async_executor: AsyncExecutor<Self>) -> Option<Box<dyn Editor>> {
        Some(Box::new(editor::FxEditor::new(K::SPEC, self.params.clone(), self.shared.clone())))
    }

    fn initialize(&mut self, _layout: &AudioIOLayout, config: &BufferConfig, ctx: &mut impl InitContext<Self>) -> bool {
        let rate = config.sample_rate.round() as u32;
        self.shared.rate.store(rate, Ordering::Relaxed);
        self.raw_seen = u64::MAX;
        self.settings();
        let v = &self.now;
        self.sent = [None; OUTPUTS];
        match &mut self.dsp {
            Some(d) => {
                d.set_sample_rate(rate);
                d.set(v);
            }
            None => self.dsp = Some((K::SPEC.sound)(rate, v)),
        }
        self.raw_set = u64::MAX;
        self.send_raw();
        self.latency = self.dsp.as_ref().map_or(0, |d| d.latency());
        if self.latency != 0 {
            ctx.set_latency_samples(self.latency);
        }
        true
    }

    fn reset(&mut self) {
        if let Some(d) = &mut self.dsp {
            d.reset();
        }
        self.sent = [None; OUTPUTS];
    }

    fn process(&mut self, buffer: &mut Buffer, aux: &mut AuxiliaryBuffers, ctx: &mut impl ProcessContext<Self>) -> ProcessStatus {
        self.settings();
        self.send_raw();
        let Some(dsp) = &mut self.dsp else { return ProcessStatus::Normal };
        dsp.set(&self.now);
        if K::USES_TRANSPORT {
            dsp.follow_transport(ctx.transport());
        }
        let frames = buffer.samples();
        let out = buffer.as_slice();
        if out.len() < 2 {
            return ProcessStatus::Normal;
        }
        let (left, right) = out.split_at_mut(1);
        let (left, right) = (&mut *left[0], &mut *right[0]);
        let mut live = if self.shared.editor_open.load(Ordering::Relaxed) { self.shared.live.try_lock().ok() } else { None };
        if let Some(live) = &mut live {
            live.hear(live::BEFORE, left, right);
        }
        self.shared.capture.hear(left, right);
        let key: Option<(&[f32], &[f32])> = aux.inputs.first_mut().map(Buffer::as_slice).and_then(|k| match k {
            [l, r, ..] => Some((&**l, &**r)),
            _ => None,
        });
        // A key acts from its own frame on.
        let mut done = 0;
        while done < frames {
            let event = if K::MIDI_INPUT == MidiConfig::None { None } else { ctx.next_event() };
            let to = event.as_ref().map_or(frames, |e| (e.timing() as usize).clamp(done, frames - 1));
            if to > done {
                let part = done..to;
                let (l, r) = (&mut left[part.clone()], &mut right[part.clone()]);
                let key = key.map(|(l, r)| (&l[part.clone()], &r[part.clone()]));
                match aux.outputs.len() {
                    0 => match key {
                        Some((kl, kr)) => dsp.process_key(l, r, kl, kr),
                        None => dsp.process(l, r),
                    },
                    1 => match aux.outputs[0].as_slice() {
                        [al, ar, ..] => dsp.process_aux(l, r, &mut al[part.clone()], &mut ar[part]),
                        _ => dsp.process(l, r),
                    },
                    _ => {
                        let mut ports = aux.outputs.iter_mut();
                        let mut sends: [(&mut [f32], &mut [f32]); SENDS] =
                            std::array::from_fn(|_| match ports.next().map(Buffer::as_slice) {
                                Some([l, r, ..]) => (&mut l[part.clone()], &mut r[part.clone()]),
                                _ => Default::default(),
                            });
                        dsp.process_ports(l, r, key.unwrap_or_default(), &mut sends);
                    }
                }
                done = to;
            }
            if let Some(event) = &event {
                dsp.event(event);
            }
        }
        self.shared.capture.add_click(left, right);
        if let Some(live) = &mut live {
            live.hear(live::AFTER, left, right);
            live.follow(ctx.transport());
            dsp.show(&mut live.values);
        }
        drop(live);
        if K::MIDI_OUTPUT >= MidiConfig::MidiCCs {
            let mut values = [0.0; OUTPUTS];
            let n = dsp.outputs(&mut values);
            ticks::send_outputs(ctx, &mut self.sent[..n], &values[..n], frames.saturating_sub(1) as u32);
        }
        let latency = dsp.latency();
        if latency != self.latency {
            self.latency = latency;
            ctx.set_latency_samples(latency);
        }
        if K::SPEC.rings && !dsp.is_quiet() { ProcessStatus::KeepAlive } else { ProcessStatus::Normal }
    }
}

impl<K: Kind> ClapPlugin for SmallFx<K> {
    const CLAP_ID: &'static str = K::CLAP_ID;
    const CLAP_DESCRIPTION: Option<&'static str> = Some(K::CLAP_DESCRIPTION);
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = K::CLAP_FEATURES;
}

impl<K: Kind> Vst3Plugin for SmallFx<K> {
    const VST3_CLASS_ID: [u8; 16] = K::VST3_CLASS_ID;
    const VST3_SUBCATEGORIES: &'static [Vst3SubCategory] = K::VST3_SUBCATEGORIES;
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const SPECS: [&Spec; 65] = [
        soft_clipper::SPEC,
        fast_distortion::SPEC,
        balance::SPEC,
        stereo_enhancer::SPEC,
        transient_processor::SPEC,
        chorus::SPEC,
        stereo_shaper::SPEC,
        filter::SPEC,
        flanger::SPEC,
        phaser::SPEC,
        peak_controller::SPEC,
        formula_controller::SPEC,
        vocoder::SPEC,
        step_gate::SPEC,
        step_repeat::SPEC,
        compressor::SPEC,
        tempo_delay::SPEC,
        send::SPEC,
        wave_shaper::SPEC,
        overdrive::SPEC,
        auto_pan::SPEC,
        multiband::SPEC,
        seven_band::SPEC,
        sweetener::SPEC,
        squeeze::SPEC,
        convolver::SPEC,
        morph_eq::SPEC,
        transient_splitter::SPEC,
        master_compressor::SPEC,
        voice_tuner::SPEC,
        loudness::SPEC,
        quick_loudness::SPEC,
        bass_harmonics::SPEC,
        pitch_shifter::SPEC,
        freq_shifter::SPEC,
        turntable::SPEC,
        delay_bank::SPEC,
        multiband_delay::SPEC,
        analog_phaser::SPEC,
        unison_flanger::SPEC,
        stereo_spread::SPEC,
        band_splitter::SPEC,
        classic_vocoder::SPEC,
        xy_controller::SPEC,
        xyz_controller::SPEC,
        notes::color_mapper::SPEC,
        notes::envelope::SPEC,
        notes::key_mapper::SPEC,
        notes::keyboard_splitter::SPEC,
        notes::level_scaler::SPEC,
        notes::script::SPEC,
        notes::sequencer::SPEC,
        clock::SPEC,
        level_meter::SPEC,
        spectrum::SPEC,
        tuner::SPEC,
        notebook::SPEC,
        rich_notebook::SPEC,
        web_notebook::SPEC,
        visualizer::SPEC,
        keyboard_lights::SPEC,
        midi_synth::SPEC,
        video_player::SPEC,
        mute::SPEC,
        tone_filter::SPEC,
    ];

    /// Every effect: ids unique, starts inside the ranges, a control per setting, the plugin ids distinct.
    #[test]
    fn the_effects_are_described_whole() {
        for s in SPECS {
            assert!(s.settings.len() <= MAX, "{}", s.name);
            for (k, set) in s.settings.iter().enumerate() {
                assert_eq!(s.index(set.id), Some(k), "{} {}", s.name, set.id);
                assert!((set.range.0..=set.range.1).contains(&set.start), "{} {}", s.name, set.id);
                if let Some(m) = set.magnet {
                    assert!((set.range.0..=set.range.1).contains(&m), "{} {}", s.name, set.id);
                }
                assert_eq!(s.controls.iter().filter(|c| c.id() == set.id).count(), 1, "{} {}", s.name, set.id);
                // Every value has a text, and typing it in gives a value with the same text.
                // (Of the longest ranges a share.)
                let step = (set.range.1 - set.range.0) as usize / 100_000 + 1;
                for v in (set.range.0..=set.range.1).step_by(step) {
                    let t = (s.text)(k, v);
                    let back = (s.parse)(k, &t).unwrap_or_else(|| panic!("{} {} {v}: {t}", s.name, set.id));
                    assert_eq!((s.text)(k, back), t, "{} {} {v}", s.name, set.id);
                }
            }
            assert!(s.name.starts_with("Lemon "));
        }
        let ids = [
            <soft_clipper::LemonSoftClipper as ClapPlugin>::CLAP_ID,
            <fast_distortion::LemonFastDistortion as ClapPlugin>::CLAP_ID,
            <balance::LemonBalance as ClapPlugin>::CLAP_ID,
            <stereo_enhancer::LemonStereoEnhancer as ClapPlugin>::CLAP_ID,
            <transient_processor::LemonTransientProcessor as ClapPlugin>::CLAP_ID,
            <chorus::LemonChorus as ClapPlugin>::CLAP_ID,
            <stereo_shaper::LemonStereoShaper as ClapPlugin>::CLAP_ID,
            <filter::LemonFilter as ClapPlugin>::CLAP_ID,
            <flanger::LemonFlanger as ClapPlugin>::CLAP_ID,
            <phaser::LemonPhaser as ClapPlugin>::CLAP_ID,
            <step_gate::LemonStepGate as ClapPlugin>::CLAP_ID,
            <step_repeat::LemonStepRepeat as ClapPlugin>::CLAP_ID,
            <compressor::LemonCompressor as ClapPlugin>::CLAP_ID,
            <tempo_delay::LemonTempoDelay as ClapPlugin>::CLAP_ID,
            <send::LemonSend as ClapPlugin>::CLAP_ID,
            <wave_shaper::LemonWaveShaper as ClapPlugin>::CLAP_ID,
            <overdrive::LemonOverdrive as ClapPlugin>::CLAP_ID,
            <auto_pan::LemonAutoPan as ClapPlugin>::CLAP_ID,
            <multiband::LemonMultibandCompressor as ClapPlugin>::CLAP_ID,
            <seven_band::LemonSevenBandEq as ClapPlugin>::CLAP_ID,
            <sweetener::LemonSweetener as ClapPlugin>::CLAP_ID,
            <squeeze::LemonSqueeze as ClapPlugin>::CLAP_ID,
            <convolver::LemonConvolver as ClapPlugin>::CLAP_ID,
            <morph_eq::LemonMorphEq as ClapPlugin>::CLAP_ID,
            <transient_splitter::LemonTransientSplitter as ClapPlugin>::CLAP_ID,
            <master_compressor::LemonMasterCompressor as ClapPlugin>::CLAP_ID,
            <voice_tuner::LemonVoiceTuner as ClapPlugin>::CLAP_ID,
            <loudness::LemonLoudness as ClapPlugin>::CLAP_ID,
            <quick_loudness::LemonQuickLoudness as ClapPlugin>::CLAP_ID,
            <bass_harmonics::LemonBassHarmonics as ClapPlugin>::CLAP_ID,
            <pitch_shifter::LemonPitchShifter as ClapPlugin>::CLAP_ID,
            <freq_shifter::LemonFrequencyShifter as ClapPlugin>::CLAP_ID,
            <turntable::LemonTurntable as ClapPlugin>::CLAP_ID,
            <delay_bank::LemonDelayBank as ClapPlugin>::CLAP_ID,
            <multiband_delay::LemonMultibandDelay as ClapPlugin>::CLAP_ID,
            <analog_phaser::LemonAnalogPhaser as ClapPlugin>::CLAP_ID,
            <unison_flanger::LemonUnisonFlanger as ClapPlugin>::CLAP_ID,
            <stereo_spread::LemonStereoSpread as ClapPlugin>::CLAP_ID,
            <band_splitter::LemonBandSplitter as ClapPlugin>::CLAP_ID,
            <classic_vocoder::LemonClassicVocoder as ClapPlugin>::CLAP_ID,
            <xy_controller::LemonXyController as ClapPlugin>::CLAP_ID,
            <xyz_controller::LemonXyzController as ClapPlugin>::CLAP_ID,
            <notes::color_mapper::LemonColorMapper as ClapPlugin>::CLAP_ID,
            <notes::envelope::LemonNoteEnvelope as ClapPlugin>::CLAP_ID,
            <notes::key_mapper::LemonKeyMapper as ClapPlugin>::CLAP_ID,
            <notes::keyboard_splitter::LemonKeyboardSplitter as ClapPlugin>::CLAP_ID,
            <notes::level_scaler::LemonLevelScaler as ClapPlugin>::CLAP_ID,
            <notes::script::LemonNoteScript as ClapPlugin>::CLAP_ID,
            <notes::sequencer::LemonNoteSequencer as ClapPlugin>::CLAP_ID,
            <clock::LemonClock as ClapPlugin>::CLAP_ID,
            <level_meter::LemonLevelMeter as ClapPlugin>::CLAP_ID,
            <spectrum::LemonSpectrum as ClapPlugin>::CLAP_ID,
            <tuner::LemonTuner as ClapPlugin>::CLAP_ID,
            <notebook::LemonNotebook as ClapPlugin>::CLAP_ID,
            <rich_notebook::LemonRichNotebook as ClapPlugin>::CLAP_ID,
            <web_notebook::LemonWebNotebook as ClapPlugin>::CLAP_ID,
            <visualizer::LemonVisualizer as ClapPlugin>::CLAP_ID,
            <keyboard_lights::LemonKeyboardLights as ClapPlugin>::CLAP_ID,
            <midi_synth::LemonMidiSynth as ClapPlugin>::CLAP_ID,
            <video_player::LemonVideoPlayer as ClapPlugin>::CLAP_ID,
            <mute::LemonMute as ClapPlugin>::CLAP_ID,
            <tone_filter::LemonToneFilter as ClapPlugin>::CLAP_ID,
        ];
        let classes = [
            <soft_clipper::LemonSoftClipper as Vst3Plugin>::VST3_CLASS_ID,
            <fast_distortion::LemonFastDistortion as Vst3Plugin>::VST3_CLASS_ID,
            <balance::LemonBalance as Vst3Plugin>::VST3_CLASS_ID,
            <stereo_enhancer::LemonStereoEnhancer as Vst3Plugin>::VST3_CLASS_ID,
            <transient_processor::LemonTransientProcessor as Vst3Plugin>::VST3_CLASS_ID,
            <chorus::LemonChorus as Vst3Plugin>::VST3_CLASS_ID,
            <stereo_shaper::LemonStereoShaper as Vst3Plugin>::VST3_CLASS_ID,
            <filter::LemonFilter as Vst3Plugin>::VST3_CLASS_ID,
            <flanger::LemonFlanger as Vst3Plugin>::VST3_CLASS_ID,
            <phaser::LemonPhaser as Vst3Plugin>::VST3_CLASS_ID,
            <step_gate::LemonStepGate as Vst3Plugin>::VST3_CLASS_ID,
            <step_repeat::LemonStepRepeat as Vst3Plugin>::VST3_CLASS_ID,
            <compressor::LemonCompressor as Vst3Plugin>::VST3_CLASS_ID,
            <tempo_delay::LemonTempoDelay as Vst3Plugin>::VST3_CLASS_ID,
            <send::LemonSend as Vst3Plugin>::VST3_CLASS_ID,
            <wave_shaper::LemonWaveShaper as Vst3Plugin>::VST3_CLASS_ID,
            <overdrive::LemonOverdrive as Vst3Plugin>::VST3_CLASS_ID,
            <auto_pan::LemonAutoPan as Vst3Plugin>::VST3_CLASS_ID,
            <multiband::LemonMultibandCompressor as Vst3Plugin>::VST3_CLASS_ID,
            <seven_band::LemonSevenBandEq as Vst3Plugin>::VST3_CLASS_ID,
            <sweetener::LemonSweetener as Vst3Plugin>::VST3_CLASS_ID,
            <squeeze::LemonSqueeze as Vst3Plugin>::VST3_CLASS_ID,
            <convolver::LemonConvolver as Vst3Plugin>::VST3_CLASS_ID,
            <morph_eq::LemonMorphEq as Vst3Plugin>::VST3_CLASS_ID,
            <transient_splitter::LemonTransientSplitter as Vst3Plugin>::VST3_CLASS_ID,
            <master_compressor::LemonMasterCompressor as Vst3Plugin>::VST3_CLASS_ID,
            <voice_tuner::LemonVoiceTuner as Vst3Plugin>::VST3_CLASS_ID,
            <loudness::LemonLoudness as Vst3Plugin>::VST3_CLASS_ID,
            <quick_loudness::LemonQuickLoudness as Vst3Plugin>::VST3_CLASS_ID,
            <bass_harmonics::LemonBassHarmonics as Vst3Plugin>::VST3_CLASS_ID,
            <pitch_shifter::LemonPitchShifter as Vst3Plugin>::VST3_CLASS_ID,
            <freq_shifter::LemonFrequencyShifter as Vst3Plugin>::VST3_CLASS_ID,
            <turntable::LemonTurntable as Vst3Plugin>::VST3_CLASS_ID,
            <delay_bank::LemonDelayBank as Vst3Plugin>::VST3_CLASS_ID,
            <multiband_delay::LemonMultibandDelay as Vst3Plugin>::VST3_CLASS_ID,
            <analog_phaser::LemonAnalogPhaser as Vst3Plugin>::VST3_CLASS_ID,
            <unison_flanger::LemonUnisonFlanger as Vst3Plugin>::VST3_CLASS_ID,
            <stereo_spread::LemonStereoSpread as Vst3Plugin>::VST3_CLASS_ID,
            <band_splitter::LemonBandSplitter as Vst3Plugin>::VST3_CLASS_ID,
            <classic_vocoder::LemonClassicVocoder as Vst3Plugin>::VST3_CLASS_ID,
            <xy_controller::LemonXyController as Vst3Plugin>::VST3_CLASS_ID,
            <xyz_controller::LemonXyzController as Vst3Plugin>::VST3_CLASS_ID,
            <notes::color_mapper::LemonColorMapper as Vst3Plugin>::VST3_CLASS_ID,
            <notes::envelope::LemonNoteEnvelope as Vst3Plugin>::VST3_CLASS_ID,
            <notes::key_mapper::LemonKeyMapper as Vst3Plugin>::VST3_CLASS_ID,
            <notes::keyboard_splitter::LemonKeyboardSplitter as Vst3Plugin>::VST3_CLASS_ID,
            <notes::level_scaler::LemonLevelScaler as Vst3Plugin>::VST3_CLASS_ID,
            <notes::script::LemonNoteScript as Vst3Plugin>::VST3_CLASS_ID,
            <notes::sequencer::LemonNoteSequencer as Vst3Plugin>::VST3_CLASS_ID,
            <clock::LemonClock as Vst3Plugin>::VST3_CLASS_ID,
            <level_meter::LemonLevelMeter as Vst3Plugin>::VST3_CLASS_ID,
            <spectrum::LemonSpectrum as Vst3Plugin>::VST3_CLASS_ID,
            <tuner::LemonTuner as Vst3Plugin>::VST3_CLASS_ID,
            <notebook::LemonNotebook as Vst3Plugin>::VST3_CLASS_ID,
            <rich_notebook::LemonRichNotebook as Vst3Plugin>::VST3_CLASS_ID,
            <web_notebook::LemonWebNotebook as Vst3Plugin>::VST3_CLASS_ID,
            <visualizer::LemonVisualizer as Vst3Plugin>::VST3_CLASS_ID,
            <keyboard_lights::LemonKeyboardLights as Vst3Plugin>::VST3_CLASS_ID,
            <midi_synth::LemonMidiSynth as Vst3Plugin>::VST3_CLASS_ID,
            <video_player::LemonVideoPlayer as Vst3Plugin>::VST3_CLASS_ID,
            <mute::LemonMute as Vst3Plugin>::VST3_CLASS_ID,
            <tone_filter::LemonToneFilter as Vst3Plugin>::VST3_CLASS_ID,
        ];
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                assert_ne!(ids[i], ids[j]);
                assert_ne!(classes[i], classes[j]);
            }
        }
        assert_eq!(<balance::LemonBalance as Plugin>::NAME, "Lemon Balance");
    }

    /// The older pages' cards (their ranges end before the last number): 6 px apart, 8 px from the editor's sides and
    /// over the hint well; the displays as far inside their cards on every side.
    #[test]
    fn the_older_pages_cards_are_6_px_apart_and_8_from_the_edges() {
        let older = [soft_clipper::SPEC, fast_distortion::SPEC, balance::SPEC, stereo_enhancer::SPEC, transient_processor::SPEC, chorus::SPEC, stereo_shaper::SPEC];
        for s in older {
            let mut cards: Vec<Rect> = s.cards.iter().map(|k| Rect::span(k.x0, k.x1, k.y0, k.y1)).collect();
            cards.extend(s.controls.iter().filter_map(|c| match *c {
                Control::Tile { x0, y0, x1, y1, .. } => Some(Rect::span(x0, x1, y0, y1)),
                _ => None,
            }));
            let w = s.size.0 as f32;
            assert_eq!(cards.iter().map(|r| r.x).fold(w, f32::min), 8.0, "{}", s.name);
            assert_eq!(cards.iter().map(|r| r.right()).fold(0.0, f32::max), w - 8.0, "{}", s.name);
            // The next card in its row starts 6 px after each.
            for a in &cards {
                let next = cards.iter().filter(|b| b.y == a.y && b.x > a.x).map(|b| b.x).fold(w, f32::min);
                assert!(next == w || next == a.right() + 6.0, "{} {a:?}", s.name);
            }
            let foot = cards.iter().map(|r| r.bottom()).fold(0.0, f32::max);
            assert_eq!(s.hint.map_or(s.size.1 as f32, |h| h.y), foot + 8.0, "{}", s.name);
            if let Some(d) = &s.display {
                let k = cards.iter().find(|k| k.x <= d.r.x && d.r.right() <= k.right()).unwrap();
                assert_eq!([d.r.x - k.x, k.right() - d.r.right(), d.r.y - k.y, k.bottom() - d.r.bottom()], [8.0; 4], "{}", s.name);
            }
        }
    }

    #[test]
    fn editor_edits_reach_the_sound_and_stored_bytes_play_as_stored() {
        let mut p = soft_clipper::LemonSoftClipper::default();
        assert_eq!(&p.settings()[..2], &[100, 128]);
        let id = p.params.p[0].as_ptr();
        p.params.live.set(id, 0.5);
        assert_eq!(p.settings()[0], 64);
        // A stored threshold of 0 (below the knob's 1) plays as stored while the knob is not moved.
        let q = FxParams::new(soft_clipper::SPEC);
        q.set_raw(vec![0, 0, 0, 0, 128, 0, 0, 0]);
        let mut p = soft_clipper::LemonSoftClipper { params: Arc::new(q), ..Default::default() };
        // The parameter is at its start (100), the stored field (0) differs: the parameter wins (it was edited).
        assert_eq!(p.settings()[0], 100);
        let id = p.params.p[0].as_ptr();
        p.params.live.set(id, 0.0);
        assert_eq!(p.settings()[0], 0);
    }

    /// The factory presets (`crates/os-session/factory-presets/<name>/`, one level of category folders) list every
    /// parameter by its name, as its step count from the minimum, and hold FL's presets (spec
    /// plugins/factory-presets.md).
    #[test]
    fn factory_presets_list_every_parameter_and_hold_fls_states() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/os-session/factory-presets");
        // Every preset of a plugin, as `[category/]name`.
        let all = |spec: &Spec| -> Vec<String> {
            let mut names = Vec::new();
            for e in std::fs::read_dir(root.join(spec.name)).unwrap() {
                let e = e.unwrap();
                let name = e.file_name().into_string().unwrap();
                if e.file_type().unwrap().is_dir() {
                    for f in std::fs::read_dir(e.path()).unwrap() {
                        let f = f.unwrap().file_name().into_string().unwrap();
                        names.push(format!("{name}/{}", f.strip_suffix(".ospreset").unwrap()));
                    }
                } else {
                    names.push(name.strip_suffix(".ospreset").unwrap().to_string());
                }
            }
            names
        };
        let read = |spec: &Spec, preset: &str| -> Vec<i32> {
            let text = std::fs::read_to_string(root.join(spec.name).join(format!("{preset}.ospreset"))).unwrap();
            let mut lines = text.lines();
            assert_eq!(lines.next(), Some("OSPRESET 1"));
            let head = lines.next().unwrap();
            assert!(head.starts_with(&format!("plugin={}	", spec.name)), "{head}");
            let mut v: Vec<Option<i32>> = vec![None; spec.settings.len()];
            for l in lines.filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
                let (name, steps) = l.split_once(" = ").unwrap();
                let k = spec.settings.iter().position(|s| s.name == name).unwrap_or_else(|| panic!("{}: {name}", spec.name));
                let (min, max) = spec.settings[k].range;
                let steps: i32 = steps.parse().unwrap();
                assert!((0..=max - min).contains(&steps), "{} {preset}: {name} = {steps}", spec.name);
                v[k] = Some(min + steps);
            }
            v.into_iter().map(|x| x.expect("every parameter listed")).collect()
        };
        for spec in [soft_clipper::SPEC, fast_distortion::SPEC, stereo_enhancer::SPEC, transient_processor::SPEC, chorus::SPEC, stereo_shaper::SPEC, filter::SPEC] {
            for name in all(spec) {
                read(spec, &name);
            }
            // Lemon Chorus starts on the spec's defaults; FL's "Default" preset has LFO 1's wave at 0 (the same shape).
            let mut start = spec.start();
            if spec.name == chorus::SPEC.name {
                start[os_engine::effects::chorus::WAVE[0]] = 0;
            }
            assert_eq!(read(spec, "Default"), start, "{}", spec.name);
        }
        assert_eq!(read(fast_distortion::SPEC, "Compressor"), [192, 1, 0, 104, 93]);
        assert_eq!(read(fast_distortion::SPEC, "Warmth"), [82, 7, 0, 128, 128]);
        assert_eq!(read(stereo_enhancer::SPEC, "For strings"), [-18, 256, -54, -248, 1, 0]);
        assert_eq!(read(stereo_enhancer::SPEC, "Subtle"), [0, 256, -40, -24, 1, 0]);
        assert_eq!(read(transient_processor::SPEC, "Overdriven"), [120, 110, 160, 53, 2, 1, 50, 80, 1]);
        assert_eq!(read(transient_processor::SPEC, "Subtle attack"), [132, 0, 80, 80, 0, 1, 0, 80, 1]);
        assert_eq!(std::fs::read_dir(root.join(transient_processor::SPEC.name)).unwrap().count(), 10);
        assert_eq!(read(chorus::SPEC, "Detune"), [40, 4375, 149, 3229, 0, 781, 587, 0, 1024, 65, 4531, 491]);
        assert_eq!(read(chorus::SPEC, "Ensemble"), [115, 3669, 0, 1458, 0, 0, 0, 0, 0, 0, 1719, 0]);
        assert_eq!(all(chorus::SPEC).len(), 8);
        // The Stereo Shaper's presets without the difference output (it has no parameter): FL's 21 of 25.
        assert_eq!(read(stereo_shaper::SPEC, "Mixing/LR to MS"), [8076, 8076, -8076, 8076, 0, 0, 1]);
        assert_eq!(read(stereo_shaper::SPEC, "Effects/Stereoize 3"), [0, 12800, 12800, 0, 1408, -2496, 1]);
        assert_eq!(read(stereo_shaper::SPEC, "Effects/Narrow"), [8176, 12800, 12800, 8076, -1952, 0, 0]);
        assert_eq!(all(stereo_shaper::SPEC).len(), 21);
        // FL's four, Center on in each.
        assert_eq!(read(filter::SPEC, "Party next door"), [160, 1024, 864, 0, 0, 0, 1]);
        assert_eq!(read(filter::SPEC, "Tiny speakers"), [544, 0, 0, 1024, 464, 1, 1]);
        assert_eq!(all(filter::SPEC).len(), 4);
        // FL's 27 Flanger and 27 Phaser presets. Their Default presets are not what a new instance holds: the Flanger's has
        // the phase at 119 and the feedback at 24 (a new one 118 and 23), the Phaser's is a slower, all-wet sweep.
        for spec in [flanger::SPEC, phaser::SPEC] {
            for name in all(spec) {
                read(spec, &name);
            }
            assert_eq!(all(spec).len(), 27, "{}", spec.name);
        }
        let mut start = flanger::SPEC.start();
        (start[os_engine::effects::flanger::PHASE], start[os_engine::effects::flanger::FEED]) = (119, 24);
        assert_eq!(read(flanger::SPEC, "Default"), start);
        assert_eq!(read(flanger::SPEC, "Rotary"), [597, 938, 4740, 165, 4010, 501, 82, 629, 747, 4323, 3281, 4323]);
        assert_eq!(read(phaser::SPEC, "Default"), [1500, 0, 900, 0, 512, 11, 693, 0, 2500]);
        assert_eq!(read(phaser::SPEC, "Whale song"), [547, 953, 1000, 1024, 512, 22, 990, 0, 3047]);
    }
}
