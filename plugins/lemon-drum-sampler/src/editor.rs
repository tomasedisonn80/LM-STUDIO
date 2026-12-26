// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The plugin editor: a child of the host's window (Win32, X11 on Linux, an NSView on macOS) that paints `view` with
//! the os-ui canvas, and the editor logic (platform independent): choosing and playing pads, the banks, the chosen
//! pad's and layer's values (vertical drags with the cursor held in place, the wheel, typed values), loading a
//! sample onto a pad (the open dialog, or a file dropped on the pad). Every edit changes the saved state the voices
//! play.
//!
// spec: plugins/lemon-drum-sampler.md §3, plugins/host-link.md

use std::any::Any;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Arc;

use nih_plug::prelude::*;
use os_dsp::curve::{Curve, SYNCED};
use os_dsp::curve_edit as edit;
use os_plugkit::MenuDef;
use os_ui::kit::menu::{Mark, MenuItem, MenuStyle};

use crate::params::DrumParams;
use crate::state::{self, State};
use crate::view::{self, Field, Target, ViewState};
use crate::Shared;

pub struct DrumEditor {
    pub params: Arc<DrumParams>,
    pub shared: Arc<Shared>,
    /// DPI scale as f32 bits.
    pub scale: AtomicU32,
    /// The open editor window (0 = closed).
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: Arc<AtomicIsize>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    slot: os_plugkit::gui::Slot,
}

impl DrumEditor {
    pub fn new(params: Arc<DrumParams>, shared: Arc<Shared>) -> Self {
        DrumEditor {
            params,
            shared,
            scale: AtomicU32::new(1f32.to_bits()),
            hwnd: Arc::new(AtomicIsize::new(0)),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            slot: Default::default(),
        }
    }
}

impl Editor for DrumEditor {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn Any + Send> {
        let scale = f32::from_bits(self.scale.load(Ordering::Relaxed));
        let _ = &context;
        match parent {
            #[cfg(windows)]
            ParentWindowHandle::Win32Hwnd(hwnd) => Box::new(win32::open(hwnd, scale, self.params.clone(), self.shared.clone(), self.hwnd.clone())),
            #[cfg(target_os = "linux")]
            ParentWindowHandle::X11Window(window) => Box::new(gui::open(window, scale, self.params.clone(), self.shared.clone(), &self.slot)),
            // macOS hosts set no scale (sizes are points): the editor paints at its window's backing scale.
            #[cfg(target_os = "macos")]
            ParentWindowHandle::AppKitNsView(view) => {
                let scale = os_plugkit::gui::backing_scale(view as usize);
                Box::new(gui::open(view as usize, scale, self.params.clone(), self.shared.clone(), &self.slot))
            }
            _ => {
                let _ = scale;
                Box::new(())
            }
        }
    }

    fn size(&self) -> (u32, u32) {
        (view::W, view::H)
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.scale.store(factor.to_bits(), Ordering::Relaxed);
        true
    }

    fn param_value_changed(&self, _id: &str, _normalized_value: f32) {}
    fn param_modulation_changed(&self, _id: &str, _modulation_offset: f32) {}
    fn param_values_changed(&self) {}
}

// ---------------------------------------------------------------------------------------------------------------
// Laws

/// Pixels of drag for a value's whole range (at least 2 px a step).
const DRAG_PX: f32 = 200.0;
const FINE: f32 = 0.25;
/// How long a pad stays lit after a click (editor ticks of 50 ms).
const LIT_TICKS: u8 = 4;

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    None,
    TypeIn(Field),
    Reset(Field),
    Envelope(usize),
    /// Clears the chosen pad's samples.
    Clear,
    AddLayer,
    RemoveLayer,
    SpreadEven,
    /// Swaps the chosen layer with its neighbour.
    MoveLayer(isize),
    /// Neighbouring velocity ranges move together.
    LockLayers,
    Switch(i32),
    Rename,
    Colors,
    Color(u32),
    /// The next key played goes to the chosen pad; `true`: and the keys after it to the bank's other pads.
    Learn(bool),
    StopLearning,
    LastKey,
    /// Every pad back on a new kit's key.
    NewKeys,
    SaveSfz,
    /// On the envelope shown.
    Curve(CurveCmd),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CurveCmd {
    Delete(usize),
    Mode(usize, u8),
    /// The decay (0), loop start (1) or sustain (2) marker at the point, or off.
    Marker(usize, u8),
    /// A point's level, typed.
    Level(usize),
    Copy,
    Paste,
    Reset,
    Tool(edit::Tool),
    /// Scale levels...
    Scale,
    /// Times in beats instead of seconds.
    Tempo,
    /// Analyze audio file...
    Analyze,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuReq {
    Value(Field),
    Pad,
    Colors,
    Layers,
    EnvPoint(usize),
    EnvTools,
    About,
}

/// Something the window has to do after an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Repaint,
    /// Hide the cursor and hold it in place (value drags).
    Lock,
    Menu(MenuReq, f32, f32),
    TypeIn(Field, f32, f32),
    OpenDialog { append: bool },
    /// A text for the pad or its envelope, typed.
    TypeText(Text, f32, f32),
    SaveSfz,
    /// A sound whose loudness becomes the envelope.
    Analyze,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Text {
    Name,
    /// How much to scale the envelope's levels by.
    Scale,
    /// The level of a point of the envelope.
    Level(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum EnvDrag {
    /// A point, with the time the view spans.
    Point(usize, f64),
    /// A segment's bend, and which way up bends it.
    Tension(usize, f32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Btn {
    Left,
    Right,
    Middle,
}

pub struct Logic {
    pub params: Arc<DrumParams>,
    pub shared: Arc<Shared>,
    pub view: ViewState,
    pub hits: Vec<view::Hit>,
    /// The value being dragged and where it stands (in steps, fractional).
    drag: Option<(Field, f32)>,
    /// Hint text (a tab before the right-aligned part).
    pub hint: String,
    pub hosted: bool,
    /// Writes to the state from the editor, and how many of them the host was told of (`take_edit`).
    made: std::cell::Cell<u64>,
    told: u64,
    lit: Vec<u8>,
    /// Waiting for keys: how many had been played when it began, and whether the whole bank learns.
    learning: Option<(u64, bool)>,
    /// Neighbouring velocity ranges move together.
    lock_layers: bool,
    env_drag: Option<EnvDrag>,
    env_clip: Option<Curve>,
}

/// Colors for pads (0x00bbggrr, as the state stores them).
const COLORS: [(&str, u32); 9] = [
    ("No color", 0), ("Red", 0x4a55d9), ("Orange", 0x3f8fe8), ("Yellow", 0x45cbe8), ("Green", 0x5bb85c),
    ("Teal", 0xa19145), ("Blue", 0xd98a4a), ("Purple", 0xc865a0), ("Pink", 0xa878e6),
];

impl Logic {
    /// The parameters, for a write to the state from the editor: counted for the host (`take_edit`).
    fn raw(&self) -> &Arc<DrumParams> {
        self.made.set(self.made.get() + 1);
        &self.params
    }

    /// Whether the host is to be told of edits made since the last call (host link `Edited`): once a drag is let go,
    /// so a drag is one edit.
    pub fn take_edit(&mut self) -> bool {
        if self.made.get() == self.told || self.dragging() {
            return false;
        }
        self.told = self.made.get();
        true
    }

    pub fn new(params: Arc<DrumParams>, shared: Arc<Shared>) -> Self {
        Logic { params, shared, view: ViewState::default(), hits: Vec::new(), drag: None, hint: String::new(), hosted: false, made: std::cell::Cell::new(0), told: 0, lit: vec![0; state::PADS], learning: None, lock_layers: false, env_drag: None, env_clip: None }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.env_drag.is_some()
    }

    fn hit(&self, x: f32, y: f32) -> Option<Target> {
        self.hits.iter().rev().find(|h| h.r.contains(x, y)).map(|h| h.t.clone())
    }

    fn state(&self) -> State {
        self.params.state()
    }

    /// The chosen pad's value of a field.
    pub fn value(&self, f: Field) -> Option<i32> {
        self.state().pad(self.view.pad).and_then(|p| view::value(&p, self.view.layer, f))
    }

    /// Sets a field of the chosen pad (or its chosen layer), clamped to its range; the voices play it at once.
    pub fn set(&mut self, f: Field, v: i32) {
        let (lo, hi) = f.range();
        let v = v.clamp(lo, hi);
        if self.value(f) == Some(v) {
            return;
        }
        let mut st = self.state();
        let (p, l) = (self.view.pad, self.view.layer);
        if self.lock_layers && matches!(f, Field::VelLo | Field::VelHi) {
            // The layers that met this one's end keep meeting it.
            let old = self.value(f);
            for (j, other) in st.pad(p).map(|p| p.layers).unwrap_or_default().iter().enumerate().filter(|(j, _)| *j != l) {
                match f {
                    Field::VelHi if Some(other.vel_lo) == old => st.set_layer(p, j, state::L_VEL_LO, v),
                    Field::VelLo if Some(other.vel_hi) == old => st.set_layer(p, j, state::L_VEL_HI, v),
                    _ => {}
                }
            }
        }
        match f {
            Field::Key => st.set_pad(p, state::PAD_KEY, v),
            Field::Cut => st.set_pad(p, state::PAD_CUT, v),
            Field::CutBy => st.set_pad(p, state::PAD_CUT_BY, v),
            Field::PadOutput => st.set_pad(p, state::PAD_OUTPUT, v),
            Field::PadVolume => st.set_pad(p, state::PAD_VOLUME, v),
            Field::PadPan => st.set_pad(p, state::PAD_PAN, v),
            Field::PadTune => st.set_pad(p, state::PAD_TUNE, v),
            Field::VelLo => st.set_layer(p, l, state::L_VEL_LO, v),
            Field::VelHi => st.set_layer(p, l, state::L_VEL_HI, v),
            Field::LayerVolume => st.set_layer(p, l, state::L_VOLUME, v),
            Field::LayerPan => st.set_layer(p, l, state::L_PAN, v),
            Field::LayerTune => st.set_layer(p, l, state::L_TUNE, v),
            Field::EnvTime(pan, k) => {
                let k = usize::from(k);
                if let Some(mut c) = st.pad(p).and_then(|p| p.envelopes[usize::from(pan)].clone()) {
                    c.scales[k] = v;
                    st.set_envelope(p, usize::from(pan), &c);
                }
            }
        }
        self.shared.set_state(self.raw(), &st);
    }

    /// A field's default (a new pad's).
    fn default_of(f: Field) -> i32 {
        match f {
            Field::Key => 60,
            Field::Cut | Field::CutBy => -1,
            Field::PadOutput => 0,
            Field::PadVolume => state::NEW_PAD_VOLUME,
            Field::LayerVolume => state::NEW_LAYER_VOLUME,
            Field::VelHi => 127,
            Field::EnvTime(_, 0 | 1 | 3) => 128,
            _ => 0,
        }
    }

    fn hint_for(&self, t: Option<&Target>) -> String {
        let st = self.state();
        match t {
            Some(Target::Pad(n)) => match st.pad(*n) {
                Some(p) => {
                    let name = if p.name.is_empty() { String::new() } else { format!(": {}", p.name) };
                    let layers = p.sounding().count();
                    format!("Pad {}{}{name}\t{}, {} layer{}", if *n >= 16 { "B" } else { "A" }, n % 16 + 1, view::key_name(p.key), layers, if layers == 1 { "" } else { "s" })
                }
                None => String::new(),
            },
            Some(Target::Bank(b)) => format!("Bank {}", if *b == 0 { "A" } else { "B" }),
            Some(Target::Value(f)) => match self.value(*f) {
                Some(v) if *f == Field::Key => match os_engine::gm::drum_name(v) {
                    Some(drum) => format!("{}: {} ({drum})", f.name(), f.text(v)),
                    None => format!("{}: {}", f.name(), f.text(v)),
                },
                Some(v) => format!("{}: {}", f.name(), f.text(v)),
                None => f.name().into(),
            },
            Some(Target::Prev) => "Previous layer".into(),
            Some(Target::Next) => "Next layer".into(),
            Some(Target::Load) => "Load a sample into the selected layer".into(),
            Some(Target::LayerActions) => "Add, remove or spread sample layers".into(),
            Some(Target::Envelopes) => "Volume and pan envelopes of the pad".into(),
            Some(Target::EnvBack) => "Back to the pad's layers".into(),
            Some(Target::EnvOther) => "The other envelope".into(),
            Some(Target::EnvOn) => "Turn the envelope on or off".into(),
            Some(Target::EnvTools) => "Envelope tools".into(),
            Some(Target::EnvArea) => "Right click to add a point".into(),
            Some(Target::EnvPoint(i)) => self.envelope().and_then(|c| Some((*edit::times(&c).get(*i)?, c.points[*i].level, c.flags & SYNCED != 0))).map_or_else(String::new, |(t, l, beats)| {
                format!("Point {}\t{t:.3} {}, {:.0}%", i + 1, if beats { "beats" } else { "s" }, l * 100.0)
            }),
            Some(Target::EnvTension(_)) => "Drag to bend, middle click for a straight line".into(),
            Some(Target::Name) => "Rename pad".into(),
            Some(Target::Mute) => "Mute pad".into(),
            Some(Target::Solo) => "Solo pad".into(),
            Some(Target::Logo) => "Lemon Drum Sampler".into(),
            None => String::new(),
        }
    }

    /// Plays pad `n` at the velocity of the click's height (top soft, bottom hard) and lights it.
    fn play(&mut self, n: usize, y: f32) {
        let Some(p) = self.state().pad(n) else { return };
        let r = view::pad_rect(n);
        let vel = (((y - r.y) / r.h).clamp(0.0, 1.0) * 126.0 + 1.0).round() / 127.0;
        if let (Ok(k), Ok(mut q)) = (u8::try_from(p.key), self.shared.previews.lock())
            && k < 128
        {
            q.push((k, vel));
        }
        if let Some(l) = self.lit.get_mut(n) {
            *l = LIT_TICKS;
        }
    }

    pub fn down(&mut self, x: f32, y: f32, btn: Btn, m: Mods, _dbl: bool) -> Vec<Act> {
        self.view.mouse = Some((x, y));
        let Some(t) = self.hit(x, y) else { return vec![] };
        let mut acts = vec![Act::Repaint];
        match (&t, btn) {
            (Target::Pad(n), Btn::Left) => {
                if self.view.pad != *n {
                    self.view.layer = 0;
                }
                self.view.pad = *n;
                self.learning = None;
                self.view.pressed = Some(t.clone());
                self.play(*n, y);
            }
            (Target::Pad(n), Btn::Right) => {
                self.view.pad = *n;
                self.view.layer = 0;
                acts.push(Act::Menu(MenuReq::Pad, x, y));
            }
            (Target::Bank(b), Btn::Left) => {
                self.view.bank = *b;
                self.view.pad = b * 16 + self.view.pad % 16;
                self.view.layer = 0;
            }
            (Target::Value(f), Btn::Left) if m.alt => self.set(*f, Self::default_of(*f)),
            (Target::Value(f), Btn::Middle) => self.set(*f, Self::default_of(*f)),
            (Target::Value(f), Btn::Left) => {
                if let Some(v) = self.value(*f) {
                    self.drag = Some((*f, v as f32));
                    self.view.pressed = Some(t.clone());
                    acts.push(Act::Lock);
                }
            }
            (Target::Value(f), Btn::Right) => acts.push(Act::Menu(MenuReq::Value(*f), x, y)),
            (Target::Name, Btn::Left) => acts.push(Act::TypeText(Text::Name, x, y)),
            (Target::Name, Btn::Right) => acts.push(Act::Menu(MenuReq::Pad, x, y)),
            (Target::Mute, Btn::Left) => self.switch(state::SW_MUTE),
            (Target::Solo, Btn::Left) => self.switch(state::SW_SOLO),
            (Target::Envelopes, Btn::Left) => self.view.envelope = Some(0),
            (Target::EnvBack, Btn::Left) => self.view.envelope = None,
            (Target::EnvOther, Btn::Left) => self.view.envelope = self.view.envelope.map(|k| 1 - k.min(1)),
            (Target::EnvOn, Btn::Left) => self.edit_envelope(|c| c.enabled = !c.enabled),
            (Target::EnvTools, Btn::Left) => acts.push(Act::Menu(MenuReq::EnvTools, x, y)),
            (Target::EnvPoint(i), Btn::Right) => acts.push(Act::Menu(MenuReq::EnvPoint(*i), x, y)),
            (Target::EnvPoint(i), Btn::Left) if m.alt => self.edit_envelope(|c| {
                edit::delete_point(c, *i);
            }),
            (Target::EnvPoint(i), Btn::Left) => {
                if let Some(c) = self.envelope() {
                    let span = view::curve_span(&c);
                    self.env_drag = Some(EnvDrag::Point(*i, span));
                    self.view.span = Some(span);
                    self.view.pressed = Some(t.clone());
                }
            }
            (Target::EnvTension(i), Btn::Left) => {
                if let Some(mut c) = self.envelope() {
                    // Up raises the segment's middle, whichever way a tension bends it.
                    let mut mid = |t: f32| {
                        edit::set_tension(&mut c, *i, t);
                        edit::segment_level(&c, *i, 0.5)
                    };
                    let sign = if mid(0.5) >= mid(-0.5) { 1.0 } else { -1.0 };
                    self.env_drag = Some(EnvDrag::Tension(*i, sign));
                    self.view.pressed = Some(t.clone());
                    acts.push(Act::Lock);
                }
            }
            (Target::EnvTension(i), Btn::Middle) => self.edit_envelope(|c| edit::set_tension(c, *i, 0.0)),
            (Target::EnvArea, Btn::Right) => {
                if let Some(c) = self.envelope() {
                    let (t, level) = view::curve_at(x, y, view::curve_span(&c));
                    self.edit_envelope(|c| {
                        edit::insert_point(c, t, level);
                    });
                }
            }
            (Target::Prev, Btn::Left) => self.view.layer = self.view.layer.saturating_sub(1),
            (Target::Next, Btn::Left) => self.view.layer += 1,
            (Target::Load, Btn::Left) => acts.push(Act::OpenDialog { append: false }),
            (Target::LayerActions, Btn::Left | Btn::Right) | (Target::Load, Btn::Right) => {
                acts.push(Act::Menu(MenuReq::Layers, x, y));
            }
            (Target::Logo, Btn::Left | Btn::Right) => acts.push(Act::Menu(MenuReq::About, x, y)),
            _ => {}
        }
        self.clamp_layer();
        self.hint = self.hint_for(Some(&t));
        acts
    }

    /// The envelope shown.
    pub fn envelope(&self) -> Option<Curve> {
        self.state().pad(self.view.pad)?.envelopes[self.view.envelope?.min(1)].clone()
    }

    /// Changes the envelope shown; the voices play it at once.
    fn edit_envelope(&mut self, change: impl FnOnce(&mut Curve)) {
        let (Some(k), Some(old)) = (self.view.envelope, self.envelope()) else { return };
        let mut c = old.clone();
        change(&mut c);
        if c != old {
            let mut st = self.state();
            st.set_envelope(self.view.pad, k.min(1), &c);
            self.shared.set_state(self.raw(), &st);
        }
    }

    fn curve_cmd(&mut self, cmd: CurveCmd) {
        let n = self.envelope().map_or(0, |c| c.points.len());
        let clip = self.env_clip.clone();
        let pan = self.view.envelope == Some(1);
        match cmd {
            CurveCmd::Copy => self.env_clip = self.envelope(),
            CurveCmd::Delete(i) | CurveCmd::Mode(i, _) | CurveCmd::Marker(i, _) if i >= n => {}
            cmd => self.edit_envelope(|c| match cmd {
                CurveCmd::Delete(i) => {
                    edit::delete_point(c, i);
                }
                CurveCmd::Mode(i, mode) => edit::set_mode(c, i, mode),
                CurveCmd::Marker(i, which) => {
                    let m = match which {
                        0 => &mut c.decay,
                        1 => &mut c.loop_start,
                        _ => &mut c.sustain,
                    };
                    *m = if *m == i as i32 { -1 } else { i as i32 };
                    c.prepare();
                }
                CurveCmd::Paste => {
                    if let Some(clip) = clip {
                        *c = clip;
                    }
                }
                CurveCmd::Reset => {
                    let on = c.enabled;
                    if let Some(new) = State::default().pad(0).and_then(|p| p.envelopes[usize::from(pan)].clone()) {
                        *c = new;
                        c.enabled = on;
                    }
                }
                CurveCmd::Tool(tool) => edit::apply(c, tool),
                CurveCmd::Tempo => c.flags ^= SYNCED,
                CurveCmd::Copy | CurveCmd::Level(_) | CurveCmd::Scale | CurveCmd::Analyze => {}
            }),
        }
    }

    /// The envelope takes the loudness of the sound at `path`.
    pub fn analyze(&mut self, path: &str) {
        let sample = match os_engine::sample::load_shared(std::path::Path::new(path)) {
            Ok(s) => s,
            Err(e) => return self.hint = format!("{path}: {e}"),
        };
        let (l, r) = sample.to_stereo_f32();
        let mut heard = false;
        self.edit_envelope(|c| {
            heard = edit::analyze(c, &l, &r, sample.rate as f32);
            if heard {
                c.enabled = true;
                c.flags &= !SYNCED;
            }
        });
        if !heard {
            self.hint = "The file is silent".into();
        }
    }

    /// What a text box opens with.
    pub fn text_of(&self, t: Text) -> String {
        match t {
            Text::Name => self.name(),
            Text::Scale => "100%".into(),
            Text::Level(i) => self.envelope().and_then(|c| c.points.get(i).map(|p| format!("{:.0}%", p.level * 100.0))).unwrap_or_default(),
        }
    }

    pub fn typed_text(&mut self, t: Text, text: &str) {
        if text.trim() == self.text_of(t) {
            return;
        }
        match t {
            Text::Name => self.rename(text),
            Text::Scale => {
                if let Some(by) = edit::parse_scale(text) {
                    self.edit_envelope(|c| edit::scale(c, by));
                }
            }
            Text::Level(i) => {
                if let Some(level) = edit::parse_scale(text) {
                    self.edit_envelope(|c| {
                        if let Some(&t) = edit::times(c).get(i) {
                            edit::move_point(c, i, t, level, false);
                        }
                    });
                }
            }
        }
    }

    /// Turns one of the chosen pad's switches (`state::SW_*`).
    fn switch(&mut self, bit: i32) {
        let mut st = self.state();
        let Some(p) = st.pad(self.view.pad) else { return };
        st.set_pad(self.view.pad, state::PAD_SWITCHES, p.switches ^ bit);
        self.shared.set_state(self.raw(), &st);
    }

    /// The chosen pad's name.
    pub fn name(&self) -> String {
        self.state().pad(self.view.pad).map(|p| p.name).unwrap_or_default()
    }

    pub fn rename(&mut self, name: &str) {
        let name = name.trim();
        if name != self.name() {
            let mut st = self.state();
            st.set_name(self.view.pad, name);
            self.shared.set_state(self.raw(), &st);
        }
    }

    /// Gives the keys played since `Cmd::Learn` to the pads waiting for them.
    fn learn(&mut self) -> bool {
        let mut any = false;
        while let Some((n, bank)) = self.learning
            && n < self.shared.keys_played()
        {
            let Some(key) = self.shared.key_played(n) else {
                self.learning = Some((n + 1, bank));
                continue;
            };
            self.set(Field::Key, i32::from(key));
            self.learning = (bank && self.view.pad % 16 < 15).then(|| {
                self.view.pad += 1;
                self.view.layer = 0;
                (n + 1, bank)
            });
            any = true;
        }
        any
    }

    /// Saves the kit as an SFZ file at `path`, with its samples in a folder beside it.
    pub fn save_sfz(&mut self, path: &std::path::Path) {
        self.hint = match crate::sfz::save(&self.params, path) {
            Ok(0) => "Kit saved".into(),
            Ok(1) => "Kit saved without 1 sample that is missing".into(),
            Ok(n) => format!("Kit saved without {n} samples that are missing"),
            Err(e) => format!("The kit was not saved: {e}"),
        };
    }

    fn clamp_layer(&mut self) {
        let n = self.state().pad(self.view.pad).map_or(0, |p| p.layers.len());
        self.view.layer = self.view.layer.min(n.saturating_sub(1));
    }

    /// Mouse movement during a locked drag (logical px since the last event).
    pub fn delta(&mut self, _dx: f32, dy: f32, m: Mods) -> Vec<Act> {
        if let Some(EnvDrag::Tension(i, sign)) = self.env_drag {
            let by = sign * dy * if m.ctrl { FINE } else { 1.0 } / 100.0;
            self.edit_envelope(|c| {
                let t = c.points.get(i).map_or(0.0, |p| p.tension) - by;
                if i < c.points.len() {
                    edit::set_tension(c, i, t);
                }
            });
            return vec![Act::Repaint];
        }
        let Some((f, v)) = self.drag else { return vec![] };
        let (lo, hi) = f.range();
        let per_px = ((hi - lo) as f32 / DRAG_PX).min(0.5) * if m.ctrl { FINE } else { 1.0 };
        let v = (v - dy * per_px).clamp(lo as f32, hi as f32);
        self.drag = Some((f, v));
        self.set(f, v.round() as i32);
        let t = self.view.pressed.clone();
        self.hint = self.hint_for(t.as_ref());
        vec![Act::Repaint]
    }

    pub fn up(&mut self, _btn: Btn) -> Vec<Act> {
        self.drag = None;
        self.env_drag = None;
        self.view.span = None;
        self.view.pressed = None;
        vec![Act::Repaint]
    }

    pub fn moved(&mut self, x: f32, y: f32, _m: Mods) -> Vec<Act> {
        self.view.mouse = Some((x, y));
        if let Some(EnvDrag::Point(i, span)) = self.env_drag {
            let (t, level) = view::curve_at(x, y, span);
            self.edit_envelope(|c| edit::move_point(c, i, t, level, true));
            self.hint = self.hint_for(Some(&Target::EnvPoint(i)));
        } else if self.drag.is_none() {
            let t = self.hit(x, y);
            self.hint = self.hint_for(t.as_ref());
        }
        vec![Act::Repaint]
    }

    pub fn leave(&mut self) -> Vec<Act> {
        self.view.mouse = None;
        self.hint.clear();
        vec![Act::Repaint]
    }

    /// Wheel: a value moves a step (5 with shift), the bank buttons and pads choose.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32, m: Mods) -> Vec<Act> {
        let Some(t) = self.hit(x, y) else { return vec![] };
        let d = notches.signum() as i32 * if m.shift { 5 } else { 1 };
        match &t {
            Target::Value(f) => {
                if let Some(v) = self.value(*f) {
                    self.set(*f, v + d);
                }
            }
            _ => return vec![],
        }
        self.hint = self.hint_for(Some(&t));
        vec![Act::Repaint]
    }

    pub fn menu(&self, req: &MenuReq) -> MenuDef<Cmd> {
        let mut m = MenuDef::new(MenuStyle::Context);
        match req {
            MenuReq::Value(f) => {
                m.head(f.name(), Cmd::None);
                m.add(MenuItem::item("Reset"), Cmd::Reset(*f));
                m.add(MenuItem::item("Enter value..."), Cmd::TypeIn(*f));
                if *f == Field::Key {
                    if self.learning.is_some() {
                        m.add(MenuItem::item("Stop learning"), Cmd::StopLearning);
                    } else {
                        m.add(MenuItem::item("Learn from the next key"), Cmd::Learn(false));
                        m.add(MenuItem::item("Learn keys for the whole bank"), Cmd::Learn(true));
                    }
                    m.add(MenuItem::item("Use the last key played").enabled(self.shared.keys_played() > 0), Cmd::LastKey);
                    m.add(MenuItem::item("Put all pads on a new kit's keys"), Cmd::NewKeys);
                }
            }
            MenuReq::Pad => {
                let n = self.view.pad;
                m.head(&format!("Pad {}{}", if n >= 16 { "B" } else { "A" }, n % 16 + 1), Cmd::None);
                let pad = self.state().pad(n);
                let has = pad.as_ref().is_some_and(|p| p.sounding().next().is_some());
                m.add(MenuItem::item("Rename pad...").enabled(pad.is_some()), Cmd::Rename);
                m.add(MenuItem::item("Change color...").enabled(pad.is_some()), Cmd::Colors);
                m.add(MenuItem::item("Clear pad").enabled(has), Cmd::Clear);
                for (index, name) in ["Volume envelope", "Pan envelope"].into_iter().enumerate() {
                    let enabled = pad.as_ref().and_then(|p| p.envelopes[index].as_ref()).is_some_and(|c| c.enabled);
                    m.add(MenuItem::item(name).mark(Mark::Check(enabled)).enabled(pad.is_some()), Cmd::Envelope(index));
                }
                let any = self.state().pads().iter().any(|p| p.sounding().next().is_some());
                m.add(MenuItem::item("Save kit as SFZ...").enabled(any), Cmd::SaveSfz);
            }
            MenuReq::Colors => {
                m.head("Pad color", Cmd::None);
                let now = self.state().pad(self.view.pad).map(|p| p.color);
                for (name, color) in COLORS {
                    m.add(MenuItem::item(name).mark(Mark::Check(now == Some(color))), Cmd::Color(color));
                }
            }
            MenuReq::Layers => {
                m.head("Sample layers", Cmd::None);
                let pad = self.state().pad(self.view.pad);
                let count = pad.as_ref().map_or(0, |p| p.layers.len());
                let has_sample = pad.as_ref().and_then(|p| p.layers.get(self.view.layer)).is_some_and(|l| !l.path.is_empty());
                let sounding = pad.as_ref().map_or(0, |p| p.sounding().count());
                m.add(MenuItem::item("Add sample layer...").enabled(pad.is_some() && count < state::MAX_LAYERS), Cmd::AddLayer);
                m.add(MenuItem::item("Remove selected layer").enabled(count > 1 || has_sample), Cmd::RemoveLayer);
                m.add(MenuItem::item("Spread Even").enabled((2..=state::MAX_LAYERS).contains(&sounding)), Cmd::SpreadEven);
                m.add(MenuItem::item("Move layer up").enabled(self.view.layer > 0), Cmd::MoveLayer(-1));
                m.add(MenuItem::item("Move layer down").enabled(self.view.layer + 1 < count), Cmd::MoveLayer(1));
                m.add(MenuItem::item("Lock neighboring velocity ranges").mark(Mark::Check(self.lock_layers)), Cmd::LockLayers);
                let turns = pad.as_ref().is_some_and(|p| p.switches & state::SW_TAKE_TURNS != 0);
                m.add(MenuItem::item("Play overlapping layers in turn").mark(Mark::Check(turns)).enabled(pad.is_some()), Cmd::Switch(state::SW_TAKE_TURNS));
            }
            MenuReq::EnvPoint(i) => {
                let Some(c) = self.envelope().filter(|c| *i < c.points.len()) else { return m };
                let cmd = Cmd::Curve;
                m.head(&format!("Point {}/{}", i + 1, c.points.len()), Cmd::None);
                m.add(MenuItem::item("Delete").enabled(*i > 0), cmd(CurveCmd::Delete(*i)));
                m.add(MenuItem::item("Enter value..."), cmd(CurveCmd::Level(*i)));
                for (k, (name, at)) in [("Decay", c.decay), ("Loop start", c.loop_start), ("Sustain / loop end", c.sustain)].into_iter().enumerate() {
                    m.add(MenuItem::item(name).mark(Mark::Check(at == *i as i32)), cmd(CurveCmd::Marker(*i, k as u8)));
                }
                if *i > 0 {
                    m.head("Mode", Cmd::None);
                    for (name, mode) in edit::POINT_MODES {
                        m.add(MenuItem::item(name).mark(Mark::Radio(c.points[*i].mode == mode)), cmd(CurveCmd::Mode(*i, mode)));
                    }
                }
            }
            MenuReq::EnvTools => {
                let cmd = Cmd::Curve;
                m.head("Envelope", Cmd::None);
                m.add(MenuItem::item("Copy state"), cmd(CurveCmd::Copy));
                m.add(MenuItem::item("Paste state").enabled(self.env_clip.is_some()), cmd(CurveCmd::Paste));
                m.add(MenuItem::item("Reset"), cmd(CurveCmd::Reset));
                let beats = self.envelope().is_some_and(|c| c.flags & SYNCED != 0);
                m.add(MenuItem::item("Tempo-based time").mark(Mark::Check(beats)), cmd(CurveCmd::Tempo));
                m.head("Tools", Cmd::None);
                for (name, tool) in edit::TOOLS {
                    m.add(MenuItem::item(name), cmd(CurveCmd::Tool(tool)));
                }
                m.add(MenuItem::item("Scale levels..."), cmd(CurveCmd::Scale));
                m.add(MenuItem::item("Analyze audio file..."), cmd(CurveCmd::Analyze));
            }
            MenuReq::About => {
                m.head("Lemon Drum Sampler", Cmd::None);
                m.add(MenuItem::item(&format!("Version {}", env!("CARGO_PKG_VERSION"))).enabled(false), Cmd::None);
                m.add(MenuItem::item("Lemon Studio's recreation of FPC").enabled(false), Cmd::None);
            }
        }
        m
    }

    pub fn pick(&mut self, _req: &MenuReq, cmd: Cmd, x: f32, y: f32) -> Vec<Act> {
        match cmd {
            Cmd::None => {}
            Cmd::TypeIn(f) => return vec![Act::TypeIn(f, x, y)],
            Cmd::Reset(f) => self.set(f, Self::default_of(f)),
            Cmd::Envelope(index) => {
                let mut st = self.state();
                let enabled = st.pad(self.view.pad).and_then(|p| p.envelopes.get(index).and_then(|e| e.as_ref()).map(|c| c.enabled)).unwrap_or(false);
                st.set_envelope_enabled(self.view.pad, index, !enabled);
                self.shared.set_state(self.raw(), &st);
            }
            Cmd::AddLayer => return vec![Act::OpenDialog { append: true }],
            Cmd::Rename => return vec![Act::TypeText(Text::Name, x, y)],
            Cmd::Curve(CurveCmd::Scale) => return vec![Act::TypeText(Text::Scale, x, y)],
            Cmd::Curve(CurveCmd::Level(i)) => return vec![Act::TypeText(Text::Level(i), x, y)],
            Cmd::Curve(CurveCmd::Analyze) => return vec![Act::Analyze],
            Cmd::Curve(cmd) => self.curve_cmd(cmd),
            Cmd::Colors => return vec![Act::Menu(MenuReq::Colors, x, y)],
            Cmd::SaveSfz => return vec![Act::SaveSfz],
            Cmd::Color(color) => {
                let mut st = self.state();
                st.set_pad(self.view.pad, state::PAD_COLOR, color as i32);
                self.shared.set_state(self.raw(), &st);
            }
            Cmd::Switch(bit) => self.switch(bit),
            Cmd::LockLayers => self.lock_layers = !self.lock_layers,
            Cmd::Learn(bank) => {
                self.learning = Some((self.shared.keys_played(), bank));
                if bank {
                    self.view.pad -= self.view.pad % 16;
                    self.view.layer = 0;
                }
            }
            Cmd::StopLearning => self.learning = None,
            Cmd::LastKey => {
                if let Some(key) = self.shared.keys_played().checked_sub(1).and_then(|n| self.shared.key_played(n)) {
                    self.set(Field::Key, i32::from(key));
                }
            }
            Cmd::NewKeys => {
                let mut st = self.state();
                for (i, key) in state::NEW_KEYS.into_iter().enumerate() {
                    st.set_pad(i, state::PAD_KEY, key);
                }
                self.shared.set_state(self.raw(), &st);
            }
            Cmd::MoveLayer(by) => {
                let mut st = self.state();
                if st.move_layer(self.view.pad, self.view.layer, by) {
                    self.shared.set_state(self.raw(), &st);
                    self.view.layer = self.view.layer.saturating_add_signed(by);
                }
            }
            Cmd::RemoveLayer | Cmd::SpreadEven => {
                let mut st = self.state();
                let changed = if cmd == Cmd::RemoveLayer {
                    st.remove_layer(self.view.pad, self.view.layer)
                } else {
                    st.spread_even(self.view.pad)
                };
                if changed {
                    self.shared.set_state(self.raw(), &st);
                    self.clamp_layer();
                }
            }
            Cmd::Clear => {
                let mut st = self.state();
                st.set_sample(self.view.pad, "");
                st.set_name(self.view.pad, "");
                self.shared.set_state(self.raw(), &st);
            }
        }
        vec![Act::Repaint]
    }

    /// The value text a type-in box starts with: the text its box shows.
    pub fn value_text(&self, f: Field) -> String {
        self.value(f).map_or_else(String::new, |v| f.text(v))
    }

    /// Applies a typed value in the units its box shows (`parse_value`). A box left as it opened changes nothing; a
    /// text several values show keeps the current value, else the default when it shows it, else the nearest.
    pub fn typed(&mut self, f: Field, text: &str) {
        let t = text.trim();
        if t == self.value_text(f) {
            return;
        }
        let Some(n) = parse_value(f, t) else { return };
        let (lo, hi) = f.range();
        let n = n.clamp(lo, hi);
        let shown = f.text(n);
        // A text finer than the box ("29.8%") names its own value.
        let v = if !reads_as(t, &shown) {
            n
        } else {
            self.value(f).into_iter().chain([Self::default_of(f)]).find(|&v| f.text(v) == shown).unwrap_or(n)
        };
        self.set(f, v);
    }

    /// Replace the selected layer. A drop over another pad replaces that pad's first layer.
    pub fn load(&mut self, n: Option<usize>, path: &str) {
        self.load_with(n, path, false);
    }

    fn load_with(&mut self, n: Option<usize>, path: &str, append: bool) {
        let pad = n.unwrap_or(self.view.pad);
        let layer = if append {
            self.state().pad(pad).map_or(0, |p| p.layers.len())
        } else if pad == self.view.pad {
            self.view.layer
        } else {
            0
        };
        match self.shared.load(&self.params, pad, layer, path) {
            Ok(()) => {
                self.made.set(self.made.get() + 1);
                self.view.pad = pad;
                self.view.bank = pad / 16;
                self.view.layer = layer;
            }
            Err(error) => self.hint = error,
        }
    }

    /// The pad under a point, if any.
    pub fn pad_at(&self, x: f32, y: f32) -> Option<usize> {
        match self.hit(x, y) {
            Some(Target::Pad(n)) => Some(n),
            _ => None,
        }
    }

    /// Timer: the lit pads fade and pads take the keys they wait for; true when something changed.
    pub fn tick(&mut self) -> bool {
        let mut any = self.learn();
        for l in self.lit.iter_mut().filter(|l| **l > 0) {
            *l -= 1;
            any = true;
        }
        any
    }

    /// Paints the editor; `hint` is drawn when the host does not show it.
    pub fn paint(&mut self, c: &mut os_ui::Canvas, palette: &os_theme::Palette) {
        let st = self.state();
        self.view.bank = self.view.bank.min(1);
        self.view.learning = self.learning.is_some();
        self.clamp_layer();
        let loaded: Vec<bool> = st.pads().iter().enumerate().map(|(i, p)| p.sounding().any(|(j, _)| self.shared.loaded(i, j))).collect();
        let lit: Vec<bool> = self.lit.iter().map(|&l| l > 0).collect();
        let hint = if self.hosted { String::new() } else { self.hint.clone() };
        let layer_loaded = self.shared.loaded(self.view.pad, self.view.layer);
        let look = view::Look { state: &st, loaded: &loaded, lit: &lit, layer_loaded };
        self.hits = view::paint(c, palette, &self.view, &look, &hint);
    }
}

/// A typed value of field `f` in the units its box shows, as the nearest stored value (not yet clamped): the key as a
/// number or a name ("C3", "F#5"), cut groups from 1 ("--" = none), volumes in percent, pans in percent left / right
/// ("Centered", "50% left", or a signed number), tunes in cents, velocities as they are.
pub fn parse_value(f: Field, s: &str) -> Option<i32> {
    let s = s.trim();
    let lower = s.to_ascii_lowercase();
    let num = || -> Option<f64> {
        let is_num = |c: &char| c.is_ascii_digit() || matches!(c, '-' | '+' | '.');
        s.chars().skip_while(|c| !is_num(c)).take_while(is_num).collect::<String>().parse().ok()
    };
    let x = match f {
        Field::Key => return parse_key(s).or_else(|| s.parse().ok()),
        Field::Cut | Field::CutBy if !s.is_empty() && s.chars().all(|c| c == '-') => return Some(-1),
        Field::Cut | Field::CutBy => num()? - 1.0,
        Field::PadVolume | Field::LayerVolume => num()? * 128.0 / 100.0,
        Field::PadPan | Field::LayerPan if lower.starts_with("cent") => return Some(0),
        Field::PadPan | Field::LayerPan => {
            let x = num()? * 128.0 / 100.0;
            if lower.contains("left") { -x.abs() } else { x }
        }
        Field::PadTune | Field::LayerTune => num()? * 128.0 / 1200.0,
        Field::PadOutput if lower == "main" => return Some(0),
        Field::EnvTime(..) => num()? * 128.0 / 100.0,
        Field::VelLo | Field::VelHi | Field::PadOutput => num()?,
    };
    x.is_finite().then(|| x.round() as i32)
}

/// Whether a typed text reads as `shown`: the same words, or their number without the unit ("31" for "31%").
fn reads_as(typed: &str, shown: &str) -> bool {
    let (t, s) = (typed.trim().to_lowercase(), shown.trim().to_lowercase());
    !t.is_empty() && s.strip_prefix(t.as_str()).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_digit() || c == '.'))
}

/// A key name ("C5" = 60, "F#3", "Db4") as a key number.
pub fn parse_key(s: &str) -> Option<i32> {
    let s = s.trim();
    let mut ch = s.chars();
    let base = match ch.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest: String = ch.collect();
    let (acc, oct) = match rest.chars().next() {
        Some('#') => (1, &rest[1..]),
        Some('b') => (-1, &rest[1..]),
        _ => (0, rest.as_str()),
    };
    let o: i32 = oct.parse().ok()?;
    Some((o * 12 + base + acc).clamp(0, 127))
}

// ---------------------------------------------------------------------------------------------------------------
// The window

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;

    use os_plugkit::win::{self as pw, CursorLock};
    use os_theme::Palette;
    use os_ui::Canvas;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, GetSaveFileNameW, OFN_OVERWRITEPROMPT, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
    use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
    use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, DragQueryPoint, HDROP};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use super::{Act, Btn, Logic, Mods};
    use crate::params::DrumParams;
    use crate::view;
    use crate::Shared;

    const TIMER: usize = 1;

    struct Win {
        hwnd: HWND,
        canvas: Canvas,
        buf: Vec<u32>,
        scale: f32,
        size: (u32, u32),
        logic: Logic,
        palette: Palette,
        last_hint: String,
        lock: CursorLock,
        tracking: bool,
        slot: Arc<AtomicIsize>,
        last_raw: u64,
        last_kit: u64,
    }

    /// Owns the window; dropping it closes the editor.
    pub struct Handle(isize, Arc<AtomicIsize>, Arc<Shared>);

    // SAFETY: the handle is only an HWND value; the wrapper drops it on the GUI thread.
    unsafe impl Send for Handle {}

    impl Drop for Handle {
        fn drop(&mut self) {
            self.1.store(0, Ordering::Release);
            self.2.editor_open.store(false, Ordering::Relaxed);
            unsafe { DestroyWindow(self.0 as HWND) };
        }
    }

    fn mods() -> Mods {
        let (ctrl, shift, alt) = pw::mods();
        Mods { ctrl, shift, alt }
    }

    pub fn open(parent: *mut c_void, scale: f32, params: Arc<DrumParams>, shared: Arc<Shared>, slot: Arc<AtomicIsize>) -> Handle {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let px = |v: u32| (v as f32 * scale).round() as u32;
        let size = (px(view::W), px(view::H));
        shared.editor_open.store(true, Ordering::Relaxed);
        unsafe {
            let class = pw::register("LemonDrumSamplerView", Some(wndproc));
            let win = Box::new(Win {
                hwnd: std::ptr::null_mut(),
                canvas: Canvas::new(size.0, size.1, scale).expect("canvas"),
                buf: vec![0; (size.0 * size.1) as usize],
                scale,
                size,
                logic: Logic::new(params, shared.clone()),
                palette: os_plugkit::palette(),
                last_hint: String::new(),
                lock: CursorLock::default(),
                tracking: false,
                slot: slot.clone(),
                last_raw: u64::MAX,
                last_kit: u64::MAX,
            });
            let title = pw::wide("Lemon Drum Sampler");
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
                0,
                0,
                size.0 as i32,
                size.1 as i32,
                parent as HWND,
                std::ptr::null_mut(),
                GetModuleHandleW(std::ptr::null()),
                Box::into_raw(win) as *const c_void,
            );
            slot.store(hwnd as isize, Ordering::Release);
            DragAcceptFiles(hwnd, 1);
            SetTimer(hwnd, TIMER, 50, None);
            Handle(hwnd as isize, slot, shared)
        }
    }

    unsafe fn state(hwnd: HWND) -> Option<&'static mut Win> {
        let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Win;
        if p.is_null() { None } else { Some(unsafe { &mut *p }) }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // SAFETY: the system's own arguments, passed on.
        unsafe { os_plugkit::win::contained(hwnd, msg, wp, lp, on_message) }
    }

    unsafe fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        unsafe {
            if msg == WM_NCCREATE {
                let cs = lp as *const CREATESTRUCTW;
                let w = (*cs).lpCreateParams as *mut Win;
                (*w).hwnd = hwnd;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, w as isize);
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            if msg == WM_NCDESTROY {
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Win;
                if !p.is_null() {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    (*p).slot.store(0, Ordering::Release);
                    drop(Box::from_raw(p));
                }
                return DefWindowProcW(hwnd, msg, wp, lp);
            }
            let Some(w) = state(hwnd) else { return DefWindowProcW(hwnd, msg, wp, lp) };
            if msg == os_hostlink::message() {
                return w.host_link(wp, lp);
            }
            match msg {
                WM_PAINT => {
                    w.paint();
                    0
                }
                WM_ERASEBKGND => 1,
                WM_TIMER => {
                    w.poll();
                    0
                }
                WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_RBUTTONDBLCLK | WM_MBUTTONDOWN => {
                    SetFocus(hwnd);
                    let (x, y) = w.mouse(lp);
                    let btn = match msg {
                        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Btn::Right,
                        WM_MBUTTONDOWN => Btn::Middle,
                        _ => Btn::Left,
                    };
                    let acts = w.logic.down(x, y, btn, mods(), msg == WM_LBUTTONDBLCLK);
                    if !acts.contains(&Act::Lock) {
                        SetCapture(hwnd);
                    }
                    w.run(acts);
                    0
                }
                WM_MOUSEMOVE => {
                    if !w.tracking {
                        let mut tme = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
                        TrackMouseEvent(&mut tme);
                        w.tracking = true;
                    }
                    if let Some((dx, dy)) = w.lock.delta() {
                        if dx != 0 || dy != 0 {
                            let acts = w.logic.delta(dx as f32 / w.scale, dy as f32 / w.scale, mods());
                            w.run(acts);
                        }
                        return 0;
                    }
                    let (x, y) = w.mouse(lp);
                    let acts = w.logic.moved(x, y, mods());
                    w.run(acts);
                    0
                }
                WM_MOUSELEAVE => {
                    w.tracking = false;
                    if !w.lock.locked() && !w.logic.dragging() {
                        let acts = w.logic.leave();
                        w.run(acts);
                    }
                    0
                }
                WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                    w.lock.unlock();
                    ReleaseCapture();
                    let acts = w.logic.up(Btn::Left);
                    w.run(acts);
                    0
                }
                WM_CAPTURECHANGED => {
                    if w.logic.dragging() && lp as HWND != hwnd {
                        w.lock.unlock();
                        let acts = w.logic.up(Btn::Left);
                        w.run(acts);
                    }
                    0
                }
                WM_MOUSEWHEEL => {
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut r);
                    let (sx, sy) = pw::xy(lp);
                    let (x, y) = ((sx - r.left) as f32 / w.scale, (sy - r.top) as f32 / w.scale);
                    let notches = ((wp >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                    let acts = w.logic.wheel(x, y, notches, mods());
                    w.run(acts);
                    0
                }
                // A file dropped on a pad loads onto that pad (elsewhere: onto the chosen pad).
                WM_DROPFILES => {
                    let drop = wp as HDROP;
                    let mut buf = vec![0u16; 1024];
                    let n = DragQueryFileW(drop, 0, buf.as_mut_ptr(), buf.len() as u32) as usize;
                    let mut pt = POINT { x: 0, y: 0 };
                    DragQueryPoint(drop, &mut pt);
                    DragFinish(drop);
                    if n > 0 {
                        let path = String::from_utf16_lossy(&buf[..n]);
                        let pad = w.logic.pad_at(pt.x as f32 / w.scale, pt.y as f32 / w.scale);
                        w.logic.load(pad, &path);
                        w.invalidate();
                    }
                    0
                }
                WM_DESTROY => {
                    KillTimer(hwnd, TIMER);
                    w.lock.unlock();
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
    }

    impl Win {
        fn mouse(&self, l: LPARAM) -> (f32, f32) {
            let (x, y) = pw::xy(l);
            (x as f32 / self.scale, y as f32 / self.scale)
        }

        fn screen(&self, x: f32, y: f32) -> (i32, i32) {
            pw::to_screen(self.hwnd, (x * self.scale) as i32, (y * self.scale) as i32)
        }

        fn invalidate(&self) {
            unsafe { InvalidateRect(self.hwnd, std::ptr::null(), 0) };
        }

        /// Timer: repaint when the state, the kit or a lit pad changed; the hint goes to the host.
        fn poll(&mut self) {
            let lit = self.logic.tick();
            let raw = self.logic.params.raw_version.load(Ordering::Acquire);
            let kit = self.logic.shared.kit_version.load(Ordering::Acquire);
            if lit || raw != self.last_raw || kit != self.last_kit {
                self.invalidate();
            }
            if self.logic.hint != self.last_hint {
                self.last_hint = self.logic.hint.clone();
                if self.logic.hosted {
                    os_hostlink::to_host(self.hwnd as isize, os_hostlink::Cmd::Changed, 0);
                }
            }
            if self.logic.take_edit() && self.logic.hosted {
                os_hostlink::to_host(self.hwnd as isize, os_hostlink::Cmd::Edited, 0);
            }
        }

        fn run(&mut self, acts: Vec<Act>) {
            let mut repaint = false;
            for a in acts {
                match a {
                    Act::Repaint => repaint = true,
                    Act::Lock => self.lock.lock(self.hwnd),
                    Act::Menu(req, x, y) => {
                        let def = self.logic.menu(&req);
                        let (sx, sy) = self.screen(x, y);
                        if let Some(cmd) = pw::popup(self.hwnd, sx, sy, &def, &self.palette, self.scale) {
                            let acts = self.logic.pick(&req, cmd, x, y);
                            self.run(acts);
                        }
                        repaint = true;
                    }
                    Act::TypeIn(f, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        let cur = self.logic.value_text(f);
                        if let Some(t) = pw::type_in(self.hwnd, sx, sy, &cur, self.scale) {
                            self.logic.typed(f, &t);
                        }
                        repaint = true;
                    }
                    Act::Analyze => {
                        if let Some(path) = file_dialog(self.hwnd) {
                            self.logic.analyze(&path);
                        }
                        repaint = true;
                    }
                    Act::TypeText(what, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        if let Some(t) = pw::type_in(self.hwnd, sx, sy, &self.logic.text_of(what), self.scale) {
                            self.logic.typed_text(what, &t);
                        }
                        repaint = true;
                    }
                    Act::SaveSfz => {
                        if let Some(path) = save_dialog(self.hwnd) {
                            self.logic.save_sfz(&path);
                        }
                        repaint = true;
                    }
                    Act::OpenDialog { append } => {
                        if let Some(path) = file_dialog(self.hwnd) {
                            self.logic.load_with(None, &path, append);
                        }
                        repaint = true;
                    }
                }
            }
            if repaint {
                self.invalidate();
            }
        }

        /// Answers the host (spec `plugins/host-link.md`): one page, the hint line. Unknown commands return 0.
        unsafe fn host_link(&mut self, wp: WPARAM, lp: LPARAM) -> LRESULT {
            use os_hostlink::{Cmd, PageIcon};
            let Some(cmd) = Cmd::from_usize(wp) else { return 0 };
            match cmd {
                Cmd::Hello => {
                    self.logic.hosted = true;
                    self.invalidate();
                    os_hostlink::VERSION as LRESULT
                }
                Cmd::PageCount => 1,
                Cmd::PageIcon => PageIcon::Sample as LRESULT,
                Cmd::Metrics => os_hostlink::pack_size(view::W, view::H),
                Cmd::Hint => {
                    if lp != 0 {
                        // SAFETY: the host passes a `HintBuf` of its own process (spec: host-link.md).
                        unsafe { &mut *(lp as *mut os_hostlink::HintBuf) }.set(&self.logic.hint);
                    }
                    1
                }
                _ => 0,
            }
        }

        fn paint(&mut self) {
            let (hdc, ps) = pw::begin_paint(self.hwnd);
            self.logic.paint(&mut self.canvas, &self.palette);
            self.last_raw = self.logic.params.raw_version.load(Ordering::Acquire);
            self.last_kit = self.logic.shared.kit_version.load(Ordering::Acquire);
            self.buf.resize((self.size.0 * self.size.1) as usize, 0);
            self.canvas.copy_to_xrgb(&mut self.buf);
            pw::blit(hdc, &self.buf, self.size.0, self.size.1);
            pw::end_paint(self.hwnd, &ps);
        }
    }

    /// The open sample dialog; `None` when cancelled or in tests that allow no modal loops.
    fn file_dialog(owner: HWND) -> Option<String> {
        if os_plugkit::no_modal() {
            return None;
        }
        let mut file = vec![0u16; 1024];
        let filter: Vec<u16> = "Audio files\0*.wav;*.flac;*.ogg;*.wv;*.aif;*.aiff;*.mp3;*.m4a\0All files\0*.*\0\0".encode_utf16().collect();
        let title = pw::wide("Sample for the pad");
        unsafe {
            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = owner;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.lpstrFile = file.as_mut_ptr();
            ofn.nMaxFile = file.len() as u32;
            ofn.lpstrTitle = title.as_ptr();
            ofn.Flags = OFN_NOCHANGEDIR | OFN_FILEMUSTEXIST;
            if GetOpenFileNameW(&mut ofn) == 0 {
                return None;
            }
        }
        let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        Some(String::from_utf16_lossy(&file[..end]))
    }

    /// Where to save the kit; `None` when cancelled.
    fn save_dialog(owner: HWND) -> Option<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        if os_plugkit::no_modal() {
            return None;
        }
        let mut file = vec![0u16; 1024];
        let name = pw::wide("Kit.sfz");
        file[..name.len()].copy_from_slice(&name);
        let filter: Vec<u16> = "SFZ files\0*.sfz\0\0".encode_utf16().collect();
        let (title, ext) = (pw::wide("Save kit as SFZ"), pw::wide("sfz"));
        // SAFETY: every pointer is to a buffer that outlives the call.
        let confirmed = unsafe {
            let mut ofn: OPENFILENAMEW = std::mem::zeroed();
            ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
            ofn.hwndOwner = owner;
            ofn.lpstrFilter = filter.as_ptr();
            ofn.lpstrFile = file.as_mut_ptr();
            ofn.nMaxFile = file.len() as u32;
            ofn.lpstrTitle = title.as_ptr();
            ofn.lpstrDefExt = ext.as_ptr();
            ofn.Flags = OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT;
            GetSaveFileNameW(&mut ofn) != 0
        };
        let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
        confirmed.then(|| std::ffi::OsString::from_wide(&file[..end]).into())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod gui {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use os_hostlink::{Cmd, PageIcon, Peer};
    use os_plugkit::gui::{self as px, Button, Input, Window};
    use os_theme::Palette;
    use os_ui::Canvas;

    use super::{Act, Btn, Logic, Mods};
    use crate::params::DrumParams;
    use crate::view;
    use crate::Shared;

    struct Ed {
        win: Window,
        canvas: Canvas,
        buf: Vec<u32>,
        scale: f32,
        size: (u32, u32),
        logic: Logic,
        palette: Palette,
        last_hint: String,
        dirty: bool,
        link: Arc<Peer>,
    }

    impl Drop for Ed {
        fn drop(&mut self) {
            self.link.unregister();
        }
    }

    /// Owns the editor thread; dropping it closes the editor.
    pub struct Handle(Option<px::EditorThread>, Arc<Shared>);

    impl Drop for Handle {
        fn drop(&mut self) {
            self.0.take();
            self.1.editor_open.store(false, Ordering::Relaxed);
        }
    }

    pub fn open(parent: px::Parent, scale: f32, params: Arc<DrumParams>, shared: Arc<Shared>, slot: &px::Slot) -> Handle {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let size = ((view::W as f32 * scale).round() as u32, (view::H as f32 * scale).round() as u32);
        let sh = shared.clone();
        let wake = slot.clone();
        let link = Peer::register(parent as u64, vec![PageIcon::Sample], (view::W, view::H), move || px::notify(&wake));
        let peer = link.clone();
        let thread = px::spawn(parent, size, slot, move |win| {
            let Ok(canvas) = Canvas::new(size.0, size.1, scale) else { return };
            let logic = Logic::new(params, shared);
            let ed = Ed { win, canvas, buf: Vec::new(), scale, size, logic, palette: os_plugkit::palette(), last_hint: String::new(), dirty: true, link: peer };
            ed.run();
        });
        if thread.is_none() {
            link.unregister();
        }
        sh.editor_open.store(thread.is_some(), Ordering::Relaxed);
        Handle(thread, sh)
    }

    fn btn(b: Button) -> Btn {
        match b {
            Button::Left => Btn::Left,
            Button::Right => Btn::Right,
            Button::Middle => Btn::Middle,
        }
    }

    impl Ed {
        fn run(mut self) {
            while let Some(input) = self.win.next() {
                match input {
                    Input::Expose => self.dirty = true,
                    Input::Tick => self.poll(),
                    Input::Down { x, y, btn: b, dbl } => {
                        let (x, y) = (x / self.scale, y / self.scale);
                        let acts = self.logic.down(x, y, btn(b), self.mods(), dbl && b == Button::Left);
                        self.act(acts);
                    }
                    Input::Move { x, y } => {
                        let acts = self.logic.moved(x / self.scale, y / self.scale, self.mods());
                        self.act(acts);
                    }
                    Input::Delta { dx, dy } => {
                        let acts = self.logic.delta(dx / self.scale, dy / self.scale, self.mods());
                        self.act(acts);
                    }
                    Input::Up { .. } => {
                        self.win.unlock();
                        let acts = self.logic.up(Btn::Left);
                        self.act(acts);
                    }
                    Input::Leave => {
                        if !self.win.locked() && !self.logic.dragging() {
                            let acts = self.logic.leave();
                            self.act(acts);
                        }
                    }
                    Input::Wheel { x, y, notches } => {
                        let acts = self.logic.wheel(x / self.scale, y / self.scale, notches, self.mods());
                        self.act(acts);
                    }
                    // A dropped file loads onto the chosen pad.
                    Input::Drop { path } => {
                        self.logic.load(None, &path);
                        self.dirty = true;
                    }
                    Input::Key { .. } => {}
                }
                if self.dirty && self.win.idle() {
                    self.paint();
                }
            }
        }

        fn mods(&self) -> Mods {
            let (ctrl, shift, alt) = self.win.mods();
            Mods { ctrl, shift, alt }
        }

        fn screen(&self, x: f32, y: f32) -> (i32, i32) {
            self.win.to_root((x * self.scale) as i32, (y * self.scale) as i32)
        }

        fn poll(&mut self) {
            self.logic.tick();
            self.dirty = true;
            if self.logic.hint != self.last_hint {
                self.last_hint.clone_from(&self.logic.hint);
                self.link.set_hint(&self.logic.hint);
                self.link.to_host(Cmd::Changed, 0);
            }
            if self.logic.take_edit() {
                self.link.to_host(Cmd::Edited, 0);
            }
            self.logic.hosted = self.link.hosted();
        }

        fn act(&mut self, acts: Vec<Act>) {
            for a in acts {
                match a {
                    Act::Repaint => self.dirty = true,
                    Act::Lock => self.win.lock(),
                    Act::Menu(req, x, y) => {
                        let def = self.logic.menu(&req);
                        let (sx, sy) = self.screen(x, y);
                        if let Some(cmd) = self.win.popup(sx, sy, &def, &self.palette, self.scale) {
                            let acts = self.logic.pick(&req, cmd, x, y);
                            self.act(acts);
                        }
                        self.dirty = true;
                    }
                    Act::TypeIn(f, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        let cur = self.logic.value_text(f);
                        if let Some(t) = self.win.type_in(sx, sy, &cur, self.scale) {
                            self.logic.typed(f, &t);
                        }
                        self.dirty = true;
                    }
                    Act::Analyze => {
                        if let Some(path) = file_dialog(&self.win) {
                            self.logic.analyze(&path);
                        }
                        self.dirty = true;
                    }
                    Act::TypeText(what, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        if let Some(t) = self.win.type_in(sx, sy, &self.logic.text_of(what), self.scale) {
                            self.logic.typed_text(what, &t);
                        }
                        self.dirty = true;
                    }
                    Act::SaveSfz => {
                        if let Some(path) = save_dialog(&self.win) {
                            self.logic.save_sfz(&path);
                        }
                        self.dirty = true;
                    }
                    Act::OpenDialog { append } => {
                        if let Some(path) = file_dialog(&self.win) {
                            self.logic.load_with(None, &path, append);
                        }
                        self.dirty = true;
                    }
                }
            }
        }

        fn paint(&mut self) {
            self.dirty = false;
            self.logic.paint(&mut self.canvas, &self.palette);
            self.buf.resize((self.size.0 * self.size.1) as usize, 0);
            self.canvas.copy_to_xrgb(&mut self.buf);
            self.win.blit(&self.buf, self.size.0, self.size.1);
        }
    }

    /// The open sample dialog: the desktop's own (through its portal on Linux; on macOS AppKit's).
    fn file_dialog(win: &Window) -> Option<String> {
        if os_plugkit::no_modal() {
            return None;
        }
        let path = win.dialog(move || {
            rfd::FileDialog::new()
                .set_title("Sample for the pad")
                .add_filter("Audio files", &["wav", "flac", "ogg", "wv", "aif", "aiff", "mp3", "m4a", "rx2", "rex", "rcy", "ds"])
                .pick_file()
        });
        path.flatten().map(|p| p.to_string_lossy().into_owned())
    }

    /// Where to save the kit; `None` when cancelled.
    fn save_dialog(win: &Window) -> Option<std::path::PathBuf> {
        if os_plugkit::no_modal() {
            return None;
        }
        win.dialog(|| rfd::FileDialog::new().set_title("Save kit as SFZ").set_file_name("Kit.sfz").add_filter("SFZ files", &["sfz"]).save_file()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logic() -> Logic {
        let mut l = Logic::new(Arc::new(DrumParams::default()), Arc::new(Shared::default()));
        paint(&mut l);
        l
    }

    fn paint(l: &mut Logic) {
        let mut c = os_ui::Canvas::new(view::W, view::H, 1.0).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
    }

    fn centre(l: &Logic, t: &Target) -> (f32, f32) {
        let h = l.hits.iter().find(|h| &h.t == t).unwrap_or_else(|| panic!("{t:?}"));
        (h.r.cx(), h.r.cy())
    }

    #[test]
    fn pads_choose_play_and_take_dropped_samples() {
        let mut l = logic();
        let (x, y) = centre(&l, &Target::Pad(1));
        l.down(x, y, Btn::Left, Mods::default(), false);
        assert_eq!(l.view.pad, 1);
        assert_eq!(l.shared.previews.lock().unwrap().as_slice().first().map(|p| p.0), Some(36));
        assert!(l.hint.starts_with("Pad A2"), "{}", l.hint);
        l.up(Btn::Left);
        // A file dropped on pad 3 goes onto pad 3.
        let wav = crate::tests::wav("drop", 0.5);
        let (x, y) = centre(&l, &Target::Pad(2));
        let at = l.pad_at(x, y);
        let _ = l.take_edit();
        l.load(at, &wav.to_string_lossy());
        assert!(l.take_edit(), "the host hears of the load");
        assert_eq!(l.view.pad, 2);
        assert_eq!(l.state().pad(2).unwrap().layers[0].path, wav.to_string_lossy());
        assert!(l.shared.loaded(2, 0));
        paint(&mut l);
        // Bank B shows pads 17..32.
        let (x, y) = centre(&l, &Target::Bank(1));
        l.down(x, y, Btn::Left, Mods::default(), false);
        paint(&mut l);
        assert!(l.hits.iter().any(|h| h.t == Target::Pad(31)) && !l.hits.iter().any(|h| h.t == Target::Pad(0)));
        let _ = std::fs::remove_file(wav);
    }

    #[test]
    fn the_layer_menu_loads_and_spreads_without_erasing_sibling_samples() {
        let mut l = logic();
        let files: Vec<_> = (0..3).map(|i| crate::tests::wav(&format!("layer-edit-{i}"), 0.2 * (i + 1) as f32)).collect();
        l.load(None, &files[0].to_string_lossy());
        assert!(l.take_edit());
        let menu = l.menu(&MenuReq::Layers);
        assert_eq!(menu.find("Add sample layer..."), Some(Cmd::AddLayer));
        assert_eq!(l.pick(&MenuReq::Layers, Cmd::AddLayer, 0.0, 0.0), [Act::OpenDialog { append: true }]);
        l.load_with(None, &files[1].to_string_lossy(), true);
        assert!(l.take_edit());
        assert_eq!(l.view.layer, 1);
        l.pick(&MenuReq::Layers, Cmd::SpreadEven, 0.0, 0.0);
        assert!(l.take_edit());
        let before = l.state().pad(0).unwrap();
        assert_eq!(before.layers.iter().map(|layer| (layer.vel_lo, layer.vel_hi)).collect::<Vec<_>>(), [(0, 64), (64, 127)]);

        l.load(None, &files[2].to_string_lossy());
        assert!(l.take_edit());
        let after = l.state().pad(0).unwrap();
        assert_eq!(l.view.layer, 1);
        assert_eq!(after.layers[0], before.layers[0]);
        assert_eq!((after.layers[1].path.as_str(), after.layers[1].vel_lo, after.layers[1].vel_hi), (files[2].to_str().unwrap(), 64, 127));
        l.pick(&MenuReq::Layers, Cmd::SpreadEven, 0.0, 0.0);
        assert!(!l.take_edit(), "unchanged ranges do not emit an edit");
        l.load(None, "missing-sample.wav");
        assert!(!l.take_edit(), "a missing file leaves history and the kit alone");
        assert_eq!(l.state().pad(0).unwrap(), after);
        l.pick(&MenuReq::Layers, Cmd::RemoveLayer, 0.0, 0.0);
        assert!(l.take_edit());
        assert_eq!(l.view.layer, 0);
        assert_eq!(l.state().pad(0).unwrap().layers, [before.layers[0].clone()]);
        for file in files { std::fs::remove_file(file).unwrap(); }
    }

    #[test]
    fn values_drag_wheel_and_type_in() {
        let mut l = logic();
        let (x, y) = centre(&l, &Target::Value(Field::PadVolume));
        let acts = l.down(x, y, Btn::Left, Mods::default(), false);
        assert!(acts.contains(&Act::Lock));
        l.delta(0.0, -40.0, Mods::default());
        l.up(Btn::Left);
        assert!(l.value(Field::PadVolume).unwrap() > state::NEW_PAD_VOLUME);
        let (x, y) = centre(&l, &Target::Value(Field::Key));
        l.wheel(x, y, 1.0, Mods::default());
        assert_eq!(l.value(Field::Key), Some(38));
        l.typed(Field::Key, "C5");
        assert_eq!(l.value(Field::Key), Some(60));
        // Cut groups show from 1: the "4" typed is group 4 (stored 3).
        l.typed(Field::Cut, "4");
        assert_eq!(l.value(Field::Cut), Some(3));
        l.typed(Field::PadPan, "-200");
        assert_eq!(l.value(Field::PadPan), Some(-128));
        assert_eq!((parse_key("F#3"), parse_key("Db4"), parse_key("x")), (Some(42), Some(49), None));
        // The state keeps everything else as it was.
        let st = l.state();
        assert_eq!(st.pad(0).unwrap().pan, -128);
        assert_eq!(st.pad(1).unwrap(), State::default().pad(1).unwrap());
    }

    /// A type-in box opens on the text its box shows and takes the units shown (spec §3: groups from 1, volumes in
    /// percent, pans in percent left / right, tunes in cents).
    #[test]
    fn typed_values_read_the_units_their_boxes_show() {
        let mut l = logic();
        assert_eq!(l.value_text(Field::Cut), "--");
        l.typed(Field::Cut, "4");
        assert_eq!((l.value(Field::Cut), l.value_text(Field::Cut).as_str()), (Some(3), "4"));
        l.typed(Field::Cut, "--");
        assert_eq!(l.value(Field::Cut), Some(-1));
        l.typed(Field::CutBy, "1");
        assert_eq!(l.value(Field::CutBy), Some(0));
        l.typed(Field::PadVolume, "50%");
        assert_eq!((l.value(Field::PadVolume), l.value_text(Field::PadVolume).as_str()), (Some(64), "50%"));
        for (text, v) in [("50% left", -64), ("25% right", 32), ("-100", -128), ("Centered", 0)] {
            l.typed(Field::PadPan, text);
            assert_eq!(l.value(Field::PadPan), Some(v), "{text}");
        }
        l.typed(Field::PadTune, "+300 cents");
        assert_eq!((l.value(Field::PadTune), l.value_text(Field::PadTune).as_str()), (Some(32), "+300 cents"));
        l.typed(Field::PadTune, "-1200");
        assert_eq!(l.value(Field::PadTune), Some(-128));
        assert_eq!(l.value_text(Field::Key), "C#3");
        l.typed(Field::Key, "F#3");
        assert_eq!(l.value(Field::Key), Some(42));
    }

    /// A text several values show keeps the current value; a finer text names the nearest; an unchanged box is no edit.
    #[test]
    fn typed_values_keep_the_current_value_on_a_tie() {
        let mut l = logic();
        // 38 and 39 both show 30%.
        assert_eq!((Field::PadVolume.text(38), Field::PadVolume.text(39)), ("30%".into(), "30%".into()));
        l.set(Field::PadVolume, 39);
        l.typed(Field::PadVolume, "30%");
        assert_eq!(l.value(Field::PadVolume), Some(39));
        l.typed(Field::PadVolume, "30");
        assert_eq!(l.value(Field::PadVolume), Some(39));
        l.typed(Field::PadVolume, "29.8%");
        assert_eq!(l.value(Field::PadVolume), Some(38));
        l.set(Field::PadVolume, 39);
        let open = l.value_text(Field::PadVolume);
        l.typed(Field::PadVolume, &open);
        assert_eq!(l.value(Field::PadVolume), Some(39));
    }

    /// The value menu names the item as every plugin does (naming review).
    #[test]
    fn the_value_menu_offers_enter_value() {
        let l = logic();
        let m = l.menu(&MenuReq::Value(Field::PadTune));
        assert_eq!(m.find("Enter value..."), Some(Cmd::TypeIn(Field::PadTune)));
    }

    /// Pads take the keys played: one, or a bank's one after another.
    #[test]
    fn pads_learn_keys() {
        let mut l = logic();
        l.shared.played(90);
        l.view.pad = 5;
        l.pick(&MenuReq::Value(Field::Key), Cmd::Learn(false), 0.0, 0.0);
        assert!(!l.tick(), "the key played before does not count");
        l.shared.played(61);
        assert!(l.tick() && l.take_edit());
        l.shared.played(62);
        assert!(!l.tick());
        assert_eq!((l.view.pad, l.value(Field::Key)), (5, Some(61)));
        l.pick(&MenuReq::Value(Field::Key), Cmd::LastKey, 0.0, 0.0);
        assert_eq!(l.value(Field::Key), Some(62));
        l.pick(&MenuReq::Value(Field::Key), Cmd::Learn(true), 0.0, 0.0);
        for key in 40..60 {
            l.shared.played(key);
        }
        l.tick();
        assert_eq!(l.state().pads()[..16].iter().map(|p| p.key).collect::<Vec<_>>(), (40..56).collect::<Vec<_>>());
        assert_eq!(l.state().pad(16), State::default().pad(16));
        assert!(l.menu(&MenuReq::Value(Field::Key)).find("Stop learning").is_none());
    }

    /// Mute, solo, layers in turn, names, colors, the order of layers and locked ranges.
    #[test]
    fn pads_and_layers_are_set_up() {
        let mut l = logic();
        for (t, bit) in [(Target::Mute, state::SW_MUTE), (Target::Solo, state::SW_SOLO)] {
            let (x, y) = centre(&l, &t);
            l.down(x, y, Btn::Left, Mods::default(), false);
            assert_eq!(l.state().pad(0).unwrap().switches, bit);
            l.down(x, y, Btn::Left, Mods::default(), false);
        }
        l.pick(&MenuReq::Layers, Cmd::Switch(state::SW_TAKE_TURNS), 0.0, 0.0);
        l.pick(&MenuReq::Colors, Cmd::Color(0x4a55d9), 0.0, 0.0);
        l.rename(" Boom ");
        let p = l.state().pad(0).unwrap();
        assert_eq!((p.switches, p.color, p.name.as_str()), (state::SW_TAKE_TURNS, 0x4a55d9, "Boom"));
        let mut st = l.state();
        for (j, path) in ["a.wav", "b.wav"].into_iter().enumerate() {
            st.load_layer(0, j, path);
        }
        st.spread_even(0);
        l.shared.set_state(&l.params, &st);
        let ranges = |l: &Logic| l.state().pad(0).unwrap().layers.iter().map(|y| (y.path.clone(), y.vel_lo, y.vel_hi)).collect::<Vec<_>>();
        l.set(Field::VelHi, 50);
        assert_eq!(ranges(&l), [("a.wav".into(), 0, 50), ("b.wav".into(), 64, 127)]);
        l.set(Field::VelHi, 64);
        l.pick(&MenuReq::Layers, Cmd::LockLayers, 0.0, 0.0);
        l.set(Field::VelHi, 50);
        assert_eq!(ranges(&l), [("a.wav".into(), 0, 50), ("b.wav".into(), 50, 127)]);
        l.pick(&MenuReq::Layers, Cmd::MoveLayer(1), 0.0, 0.0);
        assert_eq!(l.view.layer, 1);
        assert_eq!(ranges(&l), [("b.wav".into(), 50, 127), ("a.wav".into(), 0, 50)]);
    }

    /// A pad's envelopes are drawn: points added, dragged, bent and deleted, times scaled, and tools run.
    #[test]
    fn envelopes_are_drawn() {
        let mut l = logic();
        let click = |l: &mut Logic, t: Target, b: Btn| {
            let (x, y) = centre(l, &t);
            let acts = l.down(x, y, b, Mods::default(), false);
            paint(l);
            acts
        };
        click(&mut l, Target::Envelopes, Btn::Left);
        click(&mut l, Target::EnvOn, Btn::Left);
        assert!(l.envelope().unwrap().enabled && l.take_edit());
        let n = l.envelope().unwrap().points.len();
        let area = view::CURVE;
        l.down(area.right() - 20.0, area.y + 20.0, Btn::Right, Mods::default(), false);
        paint(&mut l);
        assert_eq!(l.envelope().unwrap().points.len(), n + 1);
        let _ = l.take_edit();
        let (x, y) = centre(&l, &Target::EnvPoint(1));
        l.down(x, y, Btn::Left, Mods::default(), false);
        l.moved(x + 10.0, y + 30.0, Mods::default());
        assert!(!l.take_edit(), "the host hears of a drag once it is let go");
        l.up(Btn::Left);
        assert!(l.take_edit() && l.envelope().unwrap().points[1].level < 0.7);
        paint(&mut l);
        assert!(click(&mut l, Target::EnvTension(2), Btn::Left).contains(&Act::Lock));
        let before = l.envelope().unwrap().points[2].tension;
        l.delta(0.0, -20.0, Mods::default());
        l.up(Btn::Left);
        assert_ne!(l.envelope().unwrap().points[2].tension, before);
        l.set(Field::EnvTime(false, 3), 64);
        assert_eq!((l.envelope().unwrap().scales, l.value_text(Field::EnvTime(false, 3))), ([128, 128, 0, 64], "50%".into()));
        l.pick(&MenuReq::EnvPoint(n), Cmd::Curve(CurveCmd::Delete(n)), 0.0, 0.0);
        assert_eq!(l.envelope().unwrap().points.len(), n);
        l.typed_text(Text::Level(1), "20%");
        l.typed_text(Text::Scale, "0%");
        assert!(l.envelope().unwrap().points.iter().all(|p| p.level == 0.5));
        l.pick(&MenuReq::EnvTools, Cmd::Curve(CurveCmd::Reset), 0.0, 0.0);
        assert_eq!(l.envelope().unwrap().points, State::default().pad(0).unwrap().envelopes[0].as_ref().unwrap().points);
        let wav = crate::tests::wav("analyze", 0.5);
        l.analyze(&wav.to_string_lossy());
        assert_eq!(l.envelope().unwrap().sustain, -1);
        // The other envelope is its own.
        paint(&mut l);
        click(&mut l, Target::EnvOther, Btn::Left);
        assert!(!l.envelope().unwrap().enabled);
        let _ = std::fs::remove_file(wav);
    }

    fn pixels(l: &mut Logic) -> Vec<u32> {
        let mut c = os_ui::Canvas::new(view::W, view::H, 1.0).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
        let mut px = vec![0u32; (view::W * view::H) as usize];
        c.copy_to_xrgb(&mut px);
        px
    }

    fn area(px: &[u32], r: os_ui::Rect) -> Vec<u32> {
        (r.y as usize..r.bottom() as usize).flat_map(|y| (r.x as usize..r.right() as usize).map(move |x| px[y * view::W as usize + x])).collect()
    }

    /// Not hosted, the hint sits in the head right of the banks: the pads and their colour bars stay clear.
    #[test]
    fn the_hint_leaves_the_pads_clear() {
        let mut l = logic();
        let mut st = l.state();
        st.set_pad(0, state::PAD_COLOR, 0x00a19145);
        l.shared.set_state(&l.params, &st);
        let bare = pixels(&mut l);
        l.hint = "Pad A1: Kick_Hard_Room_Long_Tail_Version_Two.wav, 1 layer\tleft click plays, right click: Clear pad".into();
        let with = pixels(&mut l);
        assert_eq!(area(&bare, view::GRID), area(&with, view::GRID));
        assert_ne!(area(&bare, view::HINT), area(&with, view::HINT));
        assert!(view::HINT.x >= view::BANK_B.right() && view::HINT.bottom() <= view::GRID.y);
    }

    /// A layer whose file did not open shows it red, as its pad does.
    #[test]
    fn a_missing_layer_file_is_red() {
        let mut l = logic();
        let mut st = l.state();
        st.set_sample(0, "C:/nowhere/missing.wav");
        l.shared.set_state(&l.params, &st);
        assert!(!l.shared.loaded(0, 0));
        let px = pixels(&mut l);
        let red = |p: &u32| {
            let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
            r > 150 && r > g + 60 && r > b + 60
        };
        assert!(area(&px, view::SAMPLE).iter().filter(|p| red(p)).count() > 20);
    }

    /// Renders the editor with a few pads loaded to `OS_SHOT_DIR` (for a look by eye).
    #[test]
    fn render_editor() {
        let Ok(dir) = std::env::var("OS_SHOT_DIR") else { return };
        let mut l = logic();
        let wav = crate::tests::wav("shot", 0.5);
        for n in [0, 1, 2, 5] {
            l.load(Some(n), &wav.to_string_lossy());
        }
        let mut st = l.state();
        st.set_name(1, "Kick");
        st.set_pad(1, state::PAD_COLOR, 0x00a19145);
        l.shared.set_state(&l.params, &st);
        l.view.pad = 1;
        l.view.mouse = Some(centre(&l, &Target::Value(Field::PadPan)));
        let mut c = os_ui::Canvas::new(view::W * 2, view::H * 2, 2.0).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
        c.pixmap.save_png(std::path::Path::new(&dir).join("lemon_drum_sampler.png")).unwrap();
        l.view.envelope = Some(0);
        l.edit_envelope(|c| c.enabled = true);
        l.paint(&mut c, &os_plugkit::palette());
        c.pixmap.save_png(std::path::Path::new(&dir).join("lemon_drum_sampler_envelope.png")).unwrap();
        let _ = std::fs::remove_file(wav);
    }
}
