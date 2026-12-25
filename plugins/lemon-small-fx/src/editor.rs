// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A small effect's editor: a child of the host's window (Win32, X11 on Linux, an NSView on macOS) that paints `view`
//! with the os-ui canvas, and the editor logic (platform independent): knob drags with the cursor held in place, the
//! selectors, wheel and reset gestures, the parameter menus. Edits show and sound at once (`os_plugkit::vals`). Lemon
//! Delay's editor, with the effect's description (`Spec`) for its controls.
//!
// spec: plugins/lemon-small-effects.md (§2 the frame, §4 interaction), the plugin pages
// (plugins/lemon-soft-clipper.md, lemon-fast-distortion.md, lemon-balance.md, lemon-stereo-enhancer.md,
// lemon-transient-processor.md; each §2 controls, §4 magnets), plugins/host-link.md

use std::any::Any;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Arc;

use nih_plug::prelude::*;
use os_plugkit::vals::Vals;
use os_plugkit::MenuDef;
use os_ui::kit::menu::{Mark, MenuItem, MenuStyle};

use crate::params::{self, FxParams};
use crate::view::{self, Target, ViewState};
use crate::{Shared, Spec};

pub struct FxEditor {
    pub spec: &'static Spec,
    pub params: Arc<FxParams>,
    pub shared: Arc<Shared>,
    /// DPI scale as f32 bits.
    pub scale: AtomicU32,
    /// The open editor window (0 = closed): parameter changes post a repaint to it.
    #[cfg_attr(not(windows), allow(dead_code))]
    hwnd: Arc<AtomicIsize>,
    /// Linux and macOS: the open editor's thread waker, for the same.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    slot: os_plugkit::gui::Slot,
}

impl FxEditor {
    pub fn new(spec: &'static Spec, params: Arc<FxParams>, shared: Arc<Shared>) -> Self {
        FxEditor {
            spec,
            params,
            shared,
            scale: AtomicU32::new(1f32.to_bits()),
            hwnd: Arc::new(AtomicIsize::new(0)),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            slot: Default::default(),
        }
    }

    fn notify(&self) {
        #[cfg(windows)]
        win32::post_changed(self.hwnd.load(Ordering::Acquire));
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        os_plugkit::gui::notify(&self.slot);
    }
}

impl Editor for FxEditor {
    fn spawn(&self, parent: ParentWindowHandle, context: Arc<dyn GuiContext>) -> Box<dyn Any + Send> {
        let scale = f32::from_bits(self.scale.load(Ordering::Relaxed));
        match parent {
            #[cfg(windows)]
            ParentWindowHandle::Win32Hwnd(hwnd) => {
                Box::new(win32::open(hwnd, scale, self.spec, self.params.clone(), self.shared.clone(), context, self.hwnd.clone()))
            }
            #[cfg(target_os = "linux")]
            ParentWindowHandle::X11Window(window) => {
                Box::new(gui::open(window, scale, self.spec, self.params.clone(), self.shared.clone(), context, &self.slot))
            }
            // macOS hosts set no scale (sizes are points): the editor paints at its window's backing scale.
            #[cfg(target_os = "macos")]
            ParentWindowHandle::AppKitNsView(view) => {
                let scale = os_plugkit::gui::backing_scale(view as usize);
                Box::new(gui::open(view as usize, scale, self.spec, self.params.clone(), self.shared.clone(), context, &self.slot))
            }
            // Elsewhere no editor opens yet.
            _ => {
                let _ = (context, scale);
                Box::new(())
            }
        }
    }

    fn size(&self) -> (u32, u32) {
        self.spec.size
    }

    fn set_scale_factor(&self, factor: f32) -> bool {
        self.scale.store(factor.to_bits(), Ordering::Relaxed);
        true
    }

    fn param_value_changed(&self, _id: &str, _normalized_value: f32) {
        self.notify();
    }
    fn param_modulation_changed(&self, _id: &str, _modulation_offset: f32) {
        self.notify();
    }
    fn param_values_changed(&self) {
        self.notify();
    }
}

/// A text field's reader: its text and status from the saved state.
type TextShow = fn(&[u8]) -> (String, String);
/// A text field's writer: the saved state with a typed text.
type TextEdit = fn(&[u8], &str) -> Vec<u8>;
type LinesShow = fn(&[u8]) -> String;

/// The title of the dialog a [`crate::Control::File`] opens, and the files it lists.
const OPEN: &str = "Open an audio file";
const AUDIO: [&str; 12] = ["wav", "flac", "ogg", "wv", "aif", "aiff", "mp3", "m4a", "rx2", "rex", "rcy", "ds"];
/// The sampled instruments a [`crate::PROGRAM_FILE`] field takes besides.
const PROGRAMS: [&str; 3] = ["sf2", "sfz", "dwp"];

use crate::PICTURE;
const PICTURES: [&str; 4] = ["png", "jpg", "jpeg", "bmp"];

fn kinds(spec: &Spec, id: &str) -> Vec<&'static str> {
    if id == PICTURE || spec.name == "Lemon Image Synth" {
        return PICTURES.to_vec();
    }
    for c in spec.controls {
        match c {
            crate::Control::File { id: "address", .. } => return vec!["html", "htm", "xhtml", "txt"],
            crate::Control::File { id: "bank", .. } => return vec!["sf2"],
            crate::Control::File { id: "video", .. } => return vec!["mp4", "m4v", "mov"],
            _ => {}
        }
    }
    let programs = spec.controls.iter().any(|c| matches!(c, crate::Control::File { id: crate::PROGRAM_FILE, .. }));
    if programs { [&PROGRAMS[..], &AUDIO[..]].concat() } else { AUDIO.to_vec() }
}

// ---------------------------------------------------------------------------------------------------------------
// Laws (spec §4, as Lemon Delay's)

/// Pixels of drag for a knob's whole range.
pub const KNOB_PX: f32 = 200.0;
const FINE: f32 = 0.25;
/// Parameters with more steps than this move by 1/`WHEEL_STEPS` of their range per wheel notch.
const WHEEL_STEPS: f32 = 128.0;

// ---------------------------------------------------------------------------------------------------------------
// Menus

#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    None,
    Reset(String),
    CopyValue(String),
    PasteValue(String),
    TypeIn(String),
    DeleteLine(String, usize),
    Automate(String),
    Set(String, i32),
    /// Line of a [`crate::Control::Menu`].
    Line(String, usize),
    About,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuReq {
    Param(String),
    TextLine(String, usize),
    /// The values of a list.
    List(String),
    /// The lines of a [`crate::Control::Menu`].
    Lines(String),
    About,
}

// ---------------------------------------------------------------------------------------------------------------
// Editor logic

/// Something the window has to do after an event.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Repaint,
    /// Hide the cursor and hold it in place (knob drags).
    Lock,
    Menu(MenuReq, f32, f32),
    TypeIn(String, f32, f32),
    /// Ask the host for an automation clip of parameter `index` (host link).
    Automate(usize),
    /// The desktop's dialog for the file of a [`crate::Control::File`].
    Browse(String),
    /// Notes for the channel's piano roll; `automatic`: they came with a file that was chosen.
    Notes { notes: Vec<os_hostlink::NoteOut>, automatic: bool },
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

/// A drag: `v` = the unrounded normalised value it has reached (steps would swallow small moves), over `px` for the
/// whole range.
#[derive(Clone, Debug)]
struct Drag {
    id: String,
    v: f32,
    px: f32,
}

/// The pad held: what it moves across and up, its place, and the setting that is off meanwhile with its value.
type HeldPad = (&'static str, &'static str, os_ui::Rect, Option<(&'static str, f32)>);

pub struct Logic {
    pub spec: &'static Spec,
    pub vals: Vals,
    pub params: Arc<FxParams>,
    pub shared: Arc<Shared>,
    pub view: ViewState,
    pub hits: Vec<view::Hit>,
    drag: Option<Drag>,
    /// The stroke on a graph, with the graph's id and place.
    stroke: Option<(String, os_ui::Rect, crate::Stroke)>,
    pad: Option<HeldPad>,
    /// The button held to listen, and what was heard since.
    listening: Option<(String, crate::live::Heard)>,
    /// The graph moved along: its place, whether by its bar, and the pointer's last place across.
    panning: Option<(os_ui::Rect, bool, f32)>,
    /// The key the editor plays.
    playing: Option<u8>,
    /// Hint text.
    pub hint: String,
    copied: Option<f32>,
    pub hosted: bool,
    /// Writes to the state from the editor, and how many of them the host was told of (`take_edit`).
    made: std::cell::Cell<u64>,
    told: u64,
    /// A file was chosen, and a [`crate::Control::Menu`] waits for it to load.
    loading: bool,
}

impl Logic {
    /// The parameters, for a write to the state from the editor: counted for the host (`take_edit`).
    pub fn raw(&self) -> &Arc<FxParams> {
        self.made.set(self.made.get() + 1);
        &self.params
    }

    /// Whether the host is to be told of edits made since the last call (host link `Edited`): once a drag is let go,
    /// so a drag is one edit.
    pub fn take_edit(&mut self) -> bool {
        if self.made.get() == self.told || self.dragging() || self.loading {
            return false;
        }
        self.told = self.made.get();
        true
    }

    pub fn new(spec: &'static Spec, params: Arc<FxParams>, shared: Arc<Shared>, ctx: Option<Arc<dyn GuiContext>>) -> Self {
        if spec.controls.iter().any(|c| matches!(c, crate::Control::Live { .. } | crate::Control::Listen { .. }))
            && let Ok(mut live) = shared.live.lock()
        {
            live.open(shared.rate.load(Ordering::Relaxed));
        }
        let vals = Vals::new(&*params, params.live.clone(), ctx);
        Logic { spec, vals, params, shared, view: ViewState::default(), hits: Vec::new(), drag: None, stroke: None, pad: None, listening: None, panning: None, playing: None, hint: String::new(), copied: None, hosted: false, made: std::cell::Cell::new(0), told: 0, loading: false }
    }

    pub fn dragging(&self) -> bool {
        self.drag.is_some() || self.stroke.is_some() || self.pad.is_some() || self.listening.is_some() || self.panning.is_some()
    }

    /// The pointer moves on a graph with a button down (or is just pressed): the graph's description edits the state.
    fn draw_on(&mut self, x: f32, y: f32) {
        let Some((id, rect, mut stroke)) = self.stroke.clone() else { return };
        let edit = self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::Graph { id: i, edit, .. } => (i == id).then_some((edit, false)),
            crate::Control::Wave { id: i, edit, .. } => (i == id).then_some((edit, true)),
            _ => None,
        });
        let along = edit.is_some_and(|(_, along)| along);
        let window = if along { view::window(&self.view) } else { (0.0, 1.0) };
        stroke.to = view::wave_at(rect, window, x, y);
        let m = 2.0 * view::GRAPH_MARGIN;
        stroke.near = (5.0 / (rect.w - m) * (window.1 - window.0), 5.0 / (rect.h - m));
        if stroke.first {
            stroke.from = stroke.to;
        }
        let raw = self.params.raw_copy();
        let values = self.params.shown_settings(&raw);
        if let Some(edited) = edit.and_then(|(f, _)| f(&raw, &values[..self.spec.settings.len()], &mut stroke)) {
            self.settle(&raw, edited);
        }
        if stroke.first && stroke.play.is_some() {
            self.play(stroke.play);
        }
        (stroke.first, stroke.from) = (false, stroke.to);
        self.stroke = Some((id, rect, stroke));
    }

    /// Plays a key of the instrument until the next call.
    fn play(&mut self, key: Option<u8>) {
        let last = std::mem::replace(&mut self.playing, key);
        if let Ok(mut q) = self.shared.previews.lock() {
            q.extend(last.map(|k| (k, None)));
            q.extend(key.map(|k| (k, Some(0.8))));
        }
    }

    /// Lets go of the button held to listen: its description edits the state by what was heard.
    fn heard(&mut self, id: &str, heard: &crate::live::Heard) {
        let act = self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::Listen { id: i, act, .. } if i == id => Some(act),
            _ => None,
        });
        let raw = self.params.raw_copy();
        let values = self.params.shown_settings(&raw);
        match act.filter(|_| heard.looks > 0).and_then(|f| f(&raw, &values[..self.spec.settings.len()], heard)) {
            Some(edited) => self.raw().set_raw(edited),
            None => self.hint = "Nothing was heard: hold the button while the sound plays".into(),
        }
    }

    /// Moves the part of the sound in view, which keeps its length.
    fn pan(&mut self, by: f32) {
        let (a, b) = view::window(&self.view);
        let by = by.clamp(-a, 1.0 - b);
        self.view.window = (a + by, b + by);
    }

    /// What line `line` of a menu does.
    fn pick_line(&mut self, id: &str, line: usize) -> Vec<Act> {
        let pick = self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::Menu { id: i, pick, .. } if i == id => Some(pick),
            _ => None,
        });
        let raw = self.params.raw_copy();
        let values = self.params.shown_settings(&raw);
        let tempo = f64::from(self.shared.tempo.load(Ordering::Relaxed)) / 100.0;
        match pick.map(|f| f(&raw, &values[..self.spec.settings.len()], line, tempo)) {
            Some(crate::Picked::Notes(notes)) if self.hosted => return vec![Act::Notes { notes, automatic: false }],
            Some(crate::Picked::Notes(_)) => self.hint = "The piano roll takes notes only in Lemon Studio".into(),
            Some(crate::Picked::State(raw)) => self.raw().set_raw(raw),
            Some(crate::Picked::Wait) => self.hint = "Loading...".into(),
            Some(crate::Picked::Said(say)) => self.hint = say,
            Some(crate::Picked::Nothing) | None => {}
        }
        vec![Act::Repaint]
    }

    /// Sends notes to the host. Those that came with a chosen file are one edit with it.
    pub fn send_notes(&mut self, notes: Vec<os_hostlink::NoteOut>, automatic: bool, send: impl Fn(os_hostlink::Cmd, isize) -> isize) {
        let editor_edit = automatic && self.take_edit();
        let token = os_hostlink::post_note_batch(os_hostlink::NoteBatch { notes, editor_edit });
        if token == 0 || send(os_hostlink::Cmd::Notes, token) == 0 {
            os_hostlink::take_note_batch(token);
            if editor_edit {
                send(os_hostlink::Cmd::Edited, 0);
            }
        }
    }

    /// What there is to do from time to time: a chosen file that has loaded, a recording that has ended.
    pub fn tick(&mut self) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.loading {
            let auto = self.spec.controls.iter().find_map(|c| if let crate::Control::Menu { auto, .. } = *c { auto } else { None });
            let raw = self.params.raw_copy();
            let values = self.params.shown_settings(&raw);
            let picked = auto.map(|f| f(&raw, &values[..self.spec.settings.len()]));
            self.loading = picked == Some(crate::Picked::Wait);
            if let (Some(crate::Picked::Notes(notes)), true) = (picked, self.hosted) {
                acts.push(Act::Notes { notes, automatic: true });
            }
        }
        if let Some(sound) = self.shared.capture.finished() {
            self.recorded(&sound, crate::capture::folder().as_deref());
        }
        acts
    }

    /// A recording has ended: it goes to a file, and the file into the saved state.
    pub(crate) fn recorded(&mut self, sound: &[f32], folder: Option<&std::path::Path>) {
        if sound.is_empty() {
            self.hint = "Nothing was recorded".into();
            return;
        }
        let save = self.spec.controls.iter().find_map(|c| if let crate::Control::Record { save, .. } = *c { Some(save) } else { None });
        let file = folder.ok_or_else(|| "no folder for it".to_string())
            .and_then(|f| crate::capture::save(f, self.shared.rate.load(Ordering::Relaxed), sound).map_err(|e| e.to_string()));
        match (file, save) {
            (Ok(path), Some(save)) => {
                let raw = save(&self.params.raw_copy(), &path.to_string_lossy());
                self.raw().set_raw(raw);
                self.hint = format!("Recorded {}", path.display());
            }
            (Err(e), _) => self.hint = format!("The recording could not be saved: {e}"),
            _ => {}
        }
    }

    /// A click on a button: its description edits the state.
    fn press(&mut self, id: &str) {
        let act = self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::Button { id: i, act, .. } if i == id => Some(act),
            _ => None,
        });
        let raw = self.params.fl_state();
        let values = self.params.shown_settings(&raw);
        if let Some(edited) = act.and_then(|f| f(&raw, &values[..self.spec.settings.len()])) {
            self.settle(&raw, edited);
        }
    }

    /// Takes an edited state, and the settings that moved in it.
    fn settle(&mut self, was: &[u8], edited: Vec<u8>) {
        for (k, s) in self.spec.settings.iter().enumerate() {
            let new = params::setting(self.spec, &edited, k);
            if new != params::setting(self.spec, was, k) {
                self.vals.edit_plain(s.id, new as f32);
            }
        }
        self.raw().set_raw(edited);
    }

    /// A file dropped on the editor goes to its file field; whether it has one.
    pub fn dropped(&mut self, path: &str) -> bool {
        let end = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        let picture = PICTURES.contains(&end.as_str());
        let fields = || self.spec.controls.iter().filter(|c| matches!(c, crate::Control::File { .. })).map(|c| c.id());
        // A picture goes to the field for one, if there is one.
        let id = fields().find(|id| (*id == PICTURE) == picture).or_else(|| fields().next());
        if let Some(id) = id {
            self.typed(id, path);
        }
        id.is_some()
    }

    fn hit(&self, x: f32, y: f32) -> Option<(Target, os_ui::Rect)> {
        self.hits.iter().rev().find(|h| h.r.contains(x, y)).map(|h| (h.t.clone(), h.r))
    }

    fn hint_for(&self, t: Option<&Target>) -> String {
        match t {
            Some(Target::Text(id) | Target::File(id)) => match self.text_control(id) {
                Some((show, _)) => {
                    let mut name = id.clone();
                    name[..1].make_ascii_uppercase();
                    format!("{name}: {}", show(&self.params.shown_state()).1)
                }
                None => String::new(),
            },
            Some(Target::TextLine(..)) => "Click to edit a comment line".into(),
            Some(Target::TextScroll(_)) => "Scroll comments".into(),
            Some(t) => view::hint(self.spec, t, &self.vals),
            None => String::new(),
        }
    }

    /// A text field's readers ([`crate::Control::Text`]).
    fn text_control(&self, id: &str) -> Option<(TextShow, TextEdit)> {
        self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::Text { id: i, show, edit, .. } | crate::Control::File { id: i, show, edit, .. } if i == id => Some((show, edit)),
            _ => None,
        })
    }

    fn line_control(&self, id: &str) -> Option<(LinesShow, TextEdit, usize)> {
        self.spec.controls.iter().find_map(|c| match *c {
            crate::Control::TextLines { id: i, rect, show, edit } if i == id => Some((show, edit, view::visible_lines(rect))),
            _ => None,
        })
    }

    fn line_field<'a>(&self, field: &'a str) -> Option<(&'a str, usize)> {
        let (id, index) = field.rsplit_once('/')?;
        self.line_control(id)?;
        Some((id, index.parse().ok()?))
    }

    fn last_scroll(&self, id: &str) -> usize {
        self.line_control(id).map_or(0, |(show, _, rows)| {
            (view::lines(&show(&self.params.shown_state())).len() + 1).saturating_sub(rows)
        })
    }

    fn edit_line(&mut self, id: &str, index: usize, replacement: Option<&str>) {
        let Some((show, edit, _)) = self.line_control(id) else { return };
        let raw = self.params.shown_state();
        let text = show(&raw);
        let mut lines = view::lines(&text);
        match replacement {
            Some(value) if index == lines.len() => lines.push(value),
            Some(value) if index < lines.len() => lines[index] = value,
            None if index < lines.len() => { lines.remove(index); }
            _ => return,
        }
        let edited = edit(&raw, &lines.join("\n"));
        if edited != raw {
            self.raw().set_raw(edited);
            self.view.text_scroll = self.view.text_scroll.min(self.last_scroll(id));
        }
    }

    fn range(&self, id: &str) -> (i32, i32) {
        self.spec.index(id).map_or((0, 1), |k| self.spec.settings[k].range)
    }

    fn edit(&mut self, id: &str, norm: f32) {
        self.vals.edit(id, norm);
    }

    /// A drag position `v` (normalised) moved onto its magnet, if it has one (spec §4).
    fn snapped(&self, id: &str, v: f32) -> f32 {
        let Some(k) = self.spec.index(id) else { return v };
        let (lo, hi) = self.range(id);
        let plain = lo as f32 + v * (hi - lo) as f32;
        match params::snap(self.spec, k, plain) {
            Some(p) => self.vals.plain_to_norm(id, p as f32),
            None => v,
        }
    }

    fn reset(&mut self, id: &str) {
        let d = self.vals.default_norm(id);
        self.edit(id, d);
    }

    fn begin_drag(&mut self, id: &str, px: f32, t: Target) -> Vec<Act> {
        self.vals.begin(id);
        self.drag = Some(Drag { id: id.into(), v: self.vals.norm(id), px });
        self.view.pressed = Some(t);
        vec![Act::Repaint, Act::Lock]
    }

    pub fn down(&mut self, x: f32, y: f32, btn: Btn, m: Mods, dbl: bool) -> Vec<Act> {
        self.view.mouse = Some((x, y));
        let Some((t, rect)) = self.hit(x, y) else { return vec![] };
        let id = t.id().to_string();
        let mut acts = vec![Act::Repaint];
        match (&t, btn) {
            (Target::Logo, Btn::Left | Btn::Right) => acts.push(Act::Menu(MenuReq::About, x, y)),
            (Target::Logo, _) => {}
            (Target::Tab(n), Btn::Left) => self.view.tab = *n,
            (Target::Tab(_), _) => {}
            // A text field types its text in (it has no value to reset or automate).
            (Target::Text(_), Btn::Left | Btn::Right) => acts.push(Act::TypeIn(id, x, y)),
            (Target::Text(_), _) => {}
            (Target::File(_), Btn::Left) => acts.push(Act::Browse(id)),
            (Target::File(_), Btn::Right) => acts.push(Act::TypeIn(id, x, y)),
            (Target::File(_), _) => {}
            (Target::Button(_), Btn::Left) => self.press(&id),
            (Target::Button(_), _) => {}
            (Target::Menu(_), Btn::Left | Btn::Right) => acts.push(Act::Menu(MenuReq::Lines(id), x, y)),
            (Target::Record(_), Btn::Left) => self.shared.capture.press(self.shared.rate.load(Ordering::Relaxed)),
            (Target::Click(_), Btn::Left) => self.shared.capture.click(),
            (Target::Menu(_) | Target::Record(_) | Target::Click(_), _) => {}
            (Target::TextLine(_, index), Btn::Left) => acts.push(Act::TypeIn(format!("{id}/{index}"), x, y)),
            (Target::TextLine(_, index), Btn::Right) => acts.push(Act::Menu(MenuReq::TextLine(id, *index), x, y)),
            (Target::TextScroll(_), Btn::Left) => {
                let pos = ((y - rect.y) / rect.h).clamp(0.0, 1.0);
                self.view.text_scroll = (pos * self.last_scroll(&id) as f32).round() as usize;
            }
            (Target::TextLine(..) | Target::TextScroll(_), _) => {}
            (Target::Listen(_), Btn::Left) => {
                if let Ok(live) = self.shared.live.lock() {
                    self.listening = Some((id, crate::live::Heard::from(&live)));
                }
                self.view.pressed = Some(t.clone());
            }
            (Target::Listen(_), _) => {}
            (Target::Wave(_), Btn::Middle) | (Target::WaveBar(_), Btn::Left | Btn::Middle) => {
                let bar = matches!(t, Target::WaveBar(_));
                let (a, b) = view::window(&self.view);
                let at = (x - rect.x) / rect.w;
                if bar && !(a..=b).contains(&at) {
                    self.pan(at - 0.5 * (a + b));
                }
                self.panning = Some((rect, bar, x));
                self.view.pressed = Some(t.clone());
            }
            (Target::WaveBar(_), _) => {}
            (Target::Graph(_) | Target::Wave(_), Btn::Left | Btn::Right) => {
                let stroke = crate::Stroke { from: (0.0, 0.0), to: (0.0, 0.0), first: true, right: btn == Btn::Right, held: usize::MAX, add: m.ctrl || dbl, ..Default::default() };
                self.stroke = Some((id, rect, stroke));
                self.view.pressed = Some(t.clone());
                self.draw_on(x, y);
            }
            (Target::Graph(_), _) => {}
            (Target::Pad(_, across, up), Btn::Left) => {
                let off = self.spec.controls.iter().find_map(|c| match *c.inner() {
                    crate::Control::Pad { id: i, off, .. } if i == id => off,
                    _ => None,
                });
                self.pad = Some((*across, *up, rect, off.map(|o| (o, self.vals.norm(o)))));
                self.view.pressed = Some(t.clone());
                self.vals.begin(across);
                self.vals.begin(up);
                if let Some(o) = off {
                    self.edit(o, 0.0);
                }
                self.move_pad(x, y);
            }
            (Target::Pad(..), _) => {}
            (Target::List(_), Btn::Left) if !m.alt => acts.push(Act::Menu(MenuReq::List(id.clone()), x, y)),
            (_, Btn::Left) if m.alt => self.reset(&id),
            (_, Btn::Middle) => self.reset(&id),
            (_, Btn::Right) => acts.push(Act::Menu(MenuReq::Param(id), x, y)),
            (Target::Knob(_), Btn::Left) => acts = self.begin_drag(&id, KNOB_PX, t.clone()),
            (Target::Fader(_, px), Btn::Left) => acts = self.begin_drag(&id, *px, t.clone()),
            (Target::List(_), Btn::Left) => {}
            (Target::Choice(_, v), Btn::Left) => {
                let n = self.vals.plain_to_norm(&id, *v as f32);
                self.edit(&id, n);
            }
        }
        self.hint = self.hint_for(Some(&t));
        acts
    }

    /// Mouse movement during a locked drag (logical px since the last event).
    pub fn delta(&mut self, _dx: f32, dy: f32, m: Mods) -> Vec<Act> {
        let Some(Drag { id, v, px }) = self.drag.clone() else { return vec![] };
        let f = if m.ctrl { FINE } else { 1.0 };
        let v = (v - dy * f / px).clamp(0.0, 1.0);
        // The drag keeps its own position; the setting lands on a magnet (Shift drags freely).
        let shown = if m.shift { v } else { self.snapped(&id, v) };
        self.vals.set(&id, shown);
        self.drag = Some(Drag { id, v, px });
        let t = self.view.pressed.clone();
        self.hint = self.hint_for(t.as_ref());
        vec![Act::Repaint]
    }

    /// Puts a held pad's settings where the pointer is.
    fn move_pad(&mut self, x: f32, y: f32) {
        let Some((across, up, rect, _)) = self.pad else { return };
        let (h, v) = view::graph_at(rect, x, y);
        self.vals.set(across, h);
        self.vals.set(up, v);
        let t = self.view.pressed.clone();
        self.hint = self.hint_for(t.as_ref());
    }

    pub fn up(&mut self, _btn: Btn) -> Vec<Act> {
        if self.playing.is_some() {
            self.play(None);
        }
        if let Some((id, heard)) = self.listening.take() {
            self.view.pressed = None;
            self.heard(&id, &heard);
            return vec![Act::Repaint];
        }
        if self.panning.take().is_some() {
            self.view.pressed = None;
            return vec![Act::Repaint];
        }
        if let Some((across, up, _, off)) = self.pad.take() {
            self.vals.end(across);
            self.vals.end(up);
            if let Some((id, was)) = off {
                self.edit(id, was);
            }
            self.view.pressed = None;
            return vec![Act::Repaint];
        }
        if self.stroke.take().is_some() {
            self.view.pressed = None;
            return vec![Act::Repaint];
        }
        let Some(d) = self.drag.take() else { return vec![] };
        self.vals.end(&d.id);
        self.view.pressed = None;
        vec![Act::Repaint]
    }

    pub fn moved(&mut self, x: f32, y: f32, _m: Mods) -> Vec<Act> {
        self.view.mouse = Some((x, y));
        self.draw_on(x, y);
        self.move_pad(x, y);
        if let Some((rect, bar, last)) = self.panning {
            let (a, b) = view::window(&self.view);
            let by = if bar { (x - last) / rect.w } else { (last - x) / (rect.w - 2.0 * view::GRAPH_MARGIN) * (b - a) };
            self.pan(by);
            self.panning = Some((rect, bar, x));
        }
        if !self.dragging() {
            let t = self.hit(x, y).map(|h| h.0);
            self.hint = self.hint_for(t.as_ref());
        }
        vec![Act::Repaint]
    }

    pub fn leave(&mut self) -> Vec<Act> {
        self.view.mouse = None;
        self.hint.clear();
        vec![Act::Repaint]
    }

    /// Wheel: one step per notch (1/128 of the range for the settings with many steps).
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32, m: Mods) -> Vec<Act> {
        if let Some((Target::Wave(_) | Target::WaveBar(_), rect)) = self.hit(x, y) {
            // The place under the pointer stays there.
            let (a, b) = view::window(&self.view);
            let share = view::graph_at(rect, x, y).0;
            let long = ((b - a) * 0.8f32.powf(notches)).clamp(0.002, 1.0);
            let from = (a + share * (b - a - long)).clamp(0.0, 1.0 - long);
            self.view.window = (from, from + long);
            return vec![Act::Repaint];
        }
        let Some((t, _)) = self.hit(x, y).filter(|(t, _)| !matches!(t, Target::Logo | Target::Tab(_) | Target::Text(_) | Target::File(_) | Target::Graph(_) | Target::Listen(_) | Target::Button(_) | Target::Menu(_) | Target::Record(_) | Target::Click(_) | Target::Pad(..))) else { return vec![] };
        if let Target::TextLine(id, _) | Target::TextScroll(id) = &t {
            let end = self.last_scroll(id);
            self.view.text_scroll = self.view.text_scroll.min(end).saturating_add_signed(-notches.signum() as isize).min(end);
            return vec![Act::Repaint];
        }
        let id = t.id().to_string();
        let (lo, hi) = self.range(&id);
        let steps = (hi - lo) as f32;
        let step = if steps > WHEEL_STEPS { (steps / WHEEL_STEPS).round() } else { 1.0 };
        let cur = self.vals.plain(&id);
        let mut plain = (cur + notches.signum() * step).clamp(lo as f32, hi as f32);
        if let (Some(k), false) = (self.spec.index(&id), m.shift) {
            plain = params::snap_step(self.spec, k, cur.round() as i32, plain.round() as i32) as f32;
        }
        self.vals.edit_plain(&id, plain);
        self.hint = self.hint_for(Some(&t));
        vec![Act::Repaint]
    }

    pub fn menu(&self, req: &MenuReq) -> MenuDef<Cmd> {
        match req {
            MenuReq::Param(id) => {
                let mut m = MenuDef::new(MenuStyle::Context);
                m.head(&view::name(self.spec, id), Cmd::None);
                m.add(MenuItem::item("Reset"), Cmd::Reset(id.clone()));
                m.sep(Cmd::None);
                m.add(MenuItem::item("Copy value"), Cmd::CopyValue(id.clone()));
                m.add(MenuItem::item("Paste value").enabled(self.copied.is_some()), Cmd::PasteValue(id.clone()));
                m.add(MenuItem::item("Enter value..."), Cmd::TypeIn(id.clone()));
                // Automation belongs to the host: offered when Lemon Studio hosts the editor (host link).
                m.sep(Cmd::None);
                m.add(MenuItem::item("Create automation clip").enabled(self.hosted), Cmd::Automate(id.clone()));
                m.sep(Cmd::None);
                m.add(MenuItem::item(&format!("About {}...", self.spec.name)), Cmd::About);
                m
            }
            MenuReq::TextLine(id, index) => {
                let mut m = MenuDef::new(MenuStyle::Context);
                let exists = self.line_control(id).is_some_and(|(show, _, _)| *index < view::lines(&show(&self.params.shown_state())).len());
                let title = if exists { "Edit line..." } else { "Add line..." };
                m.add(MenuItem::item(title), Cmd::TypeIn(format!("{id}/{index}")));
                if exists {
                    m.add(MenuItem::item("Delete line"), Cmd::DeleteLine(id.clone(), *index));
                }
                m
            }
            MenuReq::List(id) => {
                let mut m = MenuDef::new(MenuStyle::Context);
                let names = self.spec.controls.iter().find_map(|c| match *c.inner() {
                    crate::Control::List { id: i, names, .. } if i == id => Some(names),
                    _ => None,
                });
                let chosen = self.vals.plain(id).round() as i32;
                for (v, name) in (self.range(id).0..).zip(names.unwrap_or_default()) {
                    m.add(MenuItem::item(name).mark(Mark::Radio(v == chosen)), Cmd::Set(id.clone(), v));
                }
                m
            }
            MenuReq::Lines(id) => {
                let mut m = MenuDef::new(MenuStyle::Context);
                let items = self.spec.controls.iter().find_map(|c| match *c {
                    crate::Control::Menu { id: i, items, .. } if i == id => Some(items),
                    _ => None,
                });
                for (k, (name, tick)) in items.map(|f| f(&self.params.raw_copy())).unwrap_or_default().into_iter().enumerate() {
                    let item = MenuItem::item(name);
                    m.add(match tick { Some(on) => item.mark(Mark::Check(on)), None => item }, Cmd::Line(id.clone(), k));
                }
                m
            }
            MenuReq::About => {
                let mut m = MenuDef::new(MenuStyle::Context);
                m.head(self.spec.name, Cmd::None);
                m.add(MenuItem::item(&format!("Version {}", env!("CARGO_PKG_VERSION"))).enabled(false), Cmd::None);
                m.add(MenuItem::item(self.spec.about).enabled(false), Cmd::None);
                m
            }
        }
    }

    pub fn pick(&mut self, _req: &MenuReq, cmd: Cmd, x: f32, y: f32) -> Vec<Act> {
        match cmd {
            Cmd::None => {}
            Cmd::Reset(id) => self.reset(&id),
            Cmd::Set(id, v) => self.vals.edit_plain(&id, v as f32),
            Cmd::CopyValue(id) => self.copied = Some(self.vals.norm(&id)),
            Cmd::PasteValue(id) => {
                if let Some(v) = self.copied {
                    self.edit(&id, v);
                }
            }
            Cmd::TypeIn(id) => return vec![Act::TypeIn(id, x, y)],
            Cmd::DeleteLine(id, index) => self.edit_line(&id, index, None),
            Cmd::Automate(id) => return self.spec.index(&id).map(Act::Automate).into_iter().collect(),
            Cmd::Line(id, k) => return self.pick_line(&id, k),
            Cmd::About => return vec![Act::Menu(MenuReq::About, x, y)],
        }
        vec![Act::Repaint]
    }

    /// The value text a type-in box starts with.
    pub fn value_text(&self, id: &str) -> String {
        if let Some((control, index)) = self.line_field(id)
            && let Some((show, _, _)) = self.line_control(control)
        {
            return view::lines(&show(&self.params.shown_state())).get(index).copied().unwrap_or("").to_string();
        }
        match self.text_control(id) {
            Some((show, _)) => show(&self.params.raw_copy()).0,
            None => self.vals.text(id),
        }
    }

    /// The type-in box that opened on `start` closed with Enter on `text`: an unchanged box changes nothing (re-reading
    /// a text several values show could pick another of them).
    pub fn entered(&mut self, id: &str, start: &str, text: &str) {
        if text != start {
            self.typed(id, text);
        }
    }

    /// Applies a typed value (a text field's text goes into the saved state). Where several values show the text of
    /// the one picked, the current value stays if it is one of them, else the default if it is.
    pub fn typed(&mut self, id: &str, text: &str) {
        if let Some((control, index)) = self.line_field(id) {
            self.edit_line(control, index, Some(text));
            return;
        }
        if let Some((_, edit)) = self.text_control(id) {
            let raw = edit(&self.params.raw_copy(), text);
            self.raw().set_raw(raw);
            let file = |c: &crate::Control| matches!(c, crate::Control::File { id: i, .. } if *i == id);
            self.loading = self.spec.controls.iter().any(file) && self.spec.controls.iter().any(|c| matches!(c, crate::Control::Menu { auto: Some(_), .. }));
            self.hint = self.hint_for(Some(&Target::Text(id.into())));
            return;
        }
        let Some(k) = self.spec.index(id) else { return };
        let Some(picked) = (self.spec.parse)(k, text) else { return };
        let shown = (self.spec.text)(k, picked);
        let cur = self.vals.plain(id).round() as i32;
        let v = [cur, self.spec.settings[k].start].into_iter().find(|&v| (self.spec.text)(k, v) == shown).unwrap_or(picked);
        if v != cur {
            self.vals.edit_plain(id, v as f32);
        }
    }

    /// Paints the editor; `hint` is drawn when the host does not show it.
    pub fn paint(&mut self, c: &mut os_ui::Canvas, palette: &os_theme::Palette) {
        let hint = if self.hosted { String::new() } else { self.hint.clone() };
        self.view.capture = self.shared.capture.stage();
        if self.spec.controls.iter().any(|c| matches!(c, crate::Control::Text { .. } | crate::Control::File { .. } | crate::Control::TextLines { .. } | crate::Control::Graph { .. } | crate::Control::Wave { .. } | crate::Control::Button { .. } | crate::Control::Cells { .. })) {
            self.view.raw = self.params.shown_state();
        }
        if self.spec.controls.iter().any(|c| matches!(c, crate::Control::Live { .. }))
            && let Ok(live) = self.shared.live.lock()
        {
            self.view.live.clone_from(&live);
            drop(live);
            self.view.live.raw = self.params.shown_state();
        }
        if let Some((_, heard)) = &mut self.listening
            && let Ok(live) = self.shared.live.lock()
        {
            let live = live.clone();
            heard.listen(&live);
        }
        // The display pictures the settings as they play, stored values outside the ranges included (spec §2 Display).
        if self.spec.display.is_some() {
            let n = self.spec.settings.len();
            self.view.settings = self.params.settings(&self.params.raw_copy())[..n].to_vec();
        }
        self.hits = view::paint(self.spec, c, palette, &self.vals, &self.view, &hint);
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The window

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::Arc;

    use nih_plug::prelude::GuiContext;
    use os_plugkit::win::{self as pw, CursorLock};
    use os_theme::Palette;
    use os_ui::Canvas;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::InvalidateRect;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OPENFILENAMEW};
    use windows_sys::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, SetFocus, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    use super::{kinds, Act, Btn, Logic, Mods};
    use crate::params::FxParams;
    use crate::{Shared, Spec};

    const TIMER: usize = 1;
    const WM_CHANGED: u32 = WM_APP + 1;

    struct Win {
        hwnd: HWND,
        canvas: Canvas,
        buf: Vec<u32>,
        scale: f32,
        /// Painted size in device px.
        size: (u32, u32),
        logic: Logic,
        palette: Palette,
        last_hint: String,
        lock: CursorLock,
        tracking: bool,
        slot: Arc<AtomicIsize>,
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

    pub fn post_changed(hwnd: isize) {
        if hwnd != 0 {
            unsafe { PostMessageW(hwnd as HWND, WM_CHANGED, 0, 0) };
        }
    }

    fn mods() -> Mods {
        let (ctrl, shift, alt) = pw::mods();
        Mods { ctrl, shift, alt }
    }

    pub fn open(
        parent: *mut c_void,
        scale: f32,
        spec: &'static Spec,
        params: Arc<FxParams>,
        shared: Arc<Shared>,
        ctx: Arc<dyn GuiContext>,
        slot: Arc<AtomicIsize>,
    ) -> Handle {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let px = |v: u32| (v as f32 * scale).round() as u32;
        let size = (px(spec.size.0), px(spec.size.1));
        shared.editor_open.store(true, Ordering::Relaxed);
        unsafe {
            // One window procedure for all the effects; `register` names the class after it, so each plugin module
            // has its own.
            let class = pw::register("LemonSmallFxView", Some(wndproc));
            let win = Box::new(Win {
                hwnd: std::ptr::null_mut(),
                canvas: Canvas::new(size.0, size.1, scale).expect("canvas"),
                buf: vec![0; (size.0 * size.1) as usize],
                scale,
                size,
                logic: Logic::new(spec, params, shared.clone(), Some(ctx)),
                palette: os_plugkit::palette(),
                last_hint: String::new(),
                lock: CursorLock::default(),
                tracking: false,
                slot: slot.clone(),
            });
            let title = pw::wide(spec.name);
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
            if spec.controls.iter().any(|c| matches!(c, crate::Control::File { .. })) {
                DragAcceptFiles(hwnd, 1);
            }
            // About 33 checks a second (edits the host confirms, the hint).
            SetTimer(hwnd, TIMER, 30, None);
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
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, w as isize as _);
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
                WM_TIMER | WM_CHANGED => {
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
                    if w.logic.dragging() && !acts.contains(&Act::Lock) {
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
                    // Another window took the mouse (not this one capturing again): end the drag.
                    if w.logic.dragging() && lp as HWND != hwnd {
                        w.lock.unlock();
                        let acts = w.logic.up(Btn::Left);
                        w.run(acts);
                    }
                    0
                }
                WM_MOUSEWHEEL => {
                    // Wheel positions are screen coordinates.
                    let mut r: RECT = std::mem::zeroed();
                    GetWindowRect(hwnd, &mut r);
                    let (sx, sy) = pw::xy(lp);
                    let (x, y) = ((sx - r.left) as f32 / w.scale, (sy - r.top) as f32 / w.scale);
                    let notches = ((wp >> 16) & 0xffff) as u16 as i16 as f32 / 120.0;
                    let acts = w.logic.wheel(x, y, notches, mods());
                    w.run(acts);
                    0
                }
                WM_DROPFILES => {
                    let drop = wp as HDROP;
                    let mut buf = vec![0u16; 1024];
                    let n = DragQueryFileW(drop, 0, buf.as_mut_ptr(), buf.len() as u32) as usize;
                    DragFinish(drop);
                    if n > 0 && w.logic.dropped(&String::from_utf16_lossy(&buf[..n])) {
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

        /// Timer / parameter change: expire confirmed overlay values and repaint.
        fn poll(&mut self) {
            self.logic.vals.expire();
            let acts = self.logic.tick();
            self.run(acts);
            self.invalidate();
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
                    Act::TypeIn(id, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        let cur = self.logic.value_text(&id);
                        if let Some(t) = pw::type_in(self.hwnd, sx, sy, &cur, self.scale) {
                            self.logic.entered(&id, &cur, &t);
                        }
                        repaint = true;
                    }
                    Act::Automate(i) => {
                        os_hostlink::to_host(self.hwnd as isize, os_hostlink::Cmd::Automate, i as isize);
                    }
                    Act::Browse(id) => {
                        if let Some(path) = file_dialog(self.hwnd, &kinds(self.logic.spec, &id)) {
                            self.logic.typed(&id, &path);
                        }
                        repaint = true;
                    }
                    Act::Notes { notes, automatic } => {
                        let hwnd = self.hwnd as isize;
                        self.logic.send_notes(notes, automatic, |cmd, arg| os_hostlink::to_host(hwnd, cmd, arg));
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
                Cmd::PageIcon => PageIcon::Plugin as LRESULT,
                Cmd::GetPage | Cmd::SetPage => 0,
                Cmd::Metrics => os_hostlink::pack_size(self.logic.spec.size.0, self.logic.spec.size.1),
                Cmd::Hint => {
                    if lp != 0 {
                        // SAFETY: the host passes a `HintBuf` of its own process (spec: host-link.md).
                        unsafe { &mut *(lp as *mut os_hostlink::HintBuf) }.set(&self.logic.hint);
                    }
                    1
                }
                Cmd::Changed | Cmd::Note | Cmd::Automate | Cmd::Audio | Cmd::Resizable | Cmd::SetSize | Cmd::Notes | Cmd::Edited => 0,
            }
        }

        fn paint(&mut self) {
            let (hdc, ps) = pw::begin_paint(self.hwnd);
            self.logic.paint(&mut self.canvas, &self.palette);
            self.buf.resize((self.size.0 * self.size.1) as usize, 0);
            self.canvas.copy_to_xrgb(&mut self.buf);
            pw::blit(hdc, &self.buf, self.size.0, self.size.1);
            pw::end_paint(self.hwnd, &ps);
        }
    }

    /// The open dialog; `None` when cancelled or in tests that allow no modal loops.
    fn file_dialog(owner: HWND, kinds: &[&str]) -> Option<String> {
        if os_plugkit::no_modal() {
            return None;
        }
        let mut file = vec![0u16; 1024];
        let kinds = kinds.iter().map(|e| format!("*.{e}")).collect::<Vec<_>>().join(";");
        let filter: Vec<u16> = format!("Audio files\0{kinds}\0All files\0*.*\0\0").encode_utf16().collect();
        let title = pw::wide(super::OPEN);
        // SAFETY: the texts and the buffer outlive the call.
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
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod gui {
    use std::sync::atomic::Ordering;
    use std::sync::Arc;

    use nih_plug::prelude::GuiContext;
    use os_hostlink::{Cmd, PageIcon, Peer};
    use os_plugkit::gui::{self as px, Button, Input, Window};
    use os_theme::Palette;
    use os_ui::Canvas;

    use super::{kinds, Act, Btn, Logic, Mods};
    use crate::params::FxParams;
    use crate::{Shared, Spec};

    /// The editor on its GUI thread.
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
        /// The host link: the host finds the editor by the window it gave it (spec: plugins/host-link.md).
        link: Arc<Peer>,
    }

    impl Drop for Ed {
        /// The editor closes: the host no longer finds it.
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

    pub fn open(
        parent: px::Parent,
        scale: f32,
        spec: &'static Spec,
        params: Arc<FxParams>,
        shared: Arc<Shared>,
        ctx: Arc<dyn GuiContext>,
        slot: &px::Slot,
    ) -> Handle {
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let size = ((spec.size.0 as f32 * scale).round() as u32, (spec.size.1 as f32 * scale).round() as u32);
        let sh = shared.clone();
        // One page; joined, the editor keeps its size (it has no strip row of its own).
        let wake = slot.clone();
        let link = Peer::register(parent as u64, vec![PageIcon::Plugin], spec.size, move || px::notify(&wake));
        let peer = link.clone();
        let thread = px::spawn(parent, size, slot, move |win| {
            let Ok(canvas) = Canvas::new(size.0, size.1, scale) else { return };
            let logic = Logic::new(spec, params, shared, Some(ctx));
            let ed = Ed { win, canvas, buf: Vec::new(), scale, size, logic, palette: os_plugkit::palette(), last_hint: String::new(), dirty: true, link: peer };
            #[cfg(target_os = "macos")]
            if spec.controls.iter().any(|c| matches!(c, crate::Control::File { .. })) {
                ed.win.accept_files();
            }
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
                    Input::Drop { path } => self.dirty |= self.logic.dropped(&path),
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

        /// Timer / parameter change: expire confirmed overlay values and repaint.
        fn poll(&mut self) {
            self.logic.vals.expire();
            let acts = self.logic.tick();
            self.act(acts);
            self.dirty = true;
            if self.logic.hint != self.last_hint {
                self.last_hint.clone_from(&self.logic.hint);
                // The host shows the hint in its title bar (hosted mode).
                self.link.set_hint(&self.logic.hint);
                self.link.to_host(Cmd::Changed, 0);
            }
            if self.logic.take_edit() {
                self.link.to_host(Cmd::Edited, 0);
            }
            // Joined the strip: "Create automation clip" works and the host shows the hint.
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
                    Act::TypeIn(id, x, y) => {
                        let (sx, sy) = self.screen(x, y);
                        let cur = self.logic.value_text(&id);
                        if let Some(t) = self.win.type_in(sx, sy, &cur, self.scale) {
                            self.logic.entered(&id, &cur, &t);
                        }
                        self.dirty = true;
                    }
                    // The host makes the clip; the index is the parameter's list position.
                    Act::Automate(i) => {
                        self.link.to_host(Cmd::Automate, i as isize);
                    }
                    Act::Browse(id) => {
                        if let Some(path) = file_dialog(&self.win, kinds(self.logic.spec, &id)) {
                            self.logic.typed(&id, &path);
                        }
                        self.dirty = true;
                    }
                    Act::Notes { notes, automatic } => {
                        self.logic.send_notes(notes, automatic, |cmd, arg| self.link.to_host(cmd, arg));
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

    /// The desktop's open dialog (through its portal on Linux; on macOS AppKit's).
    fn file_dialog(win: &Window, kinds: Vec<&'static str>) -> Option<String> {
        if os_plugkit::no_modal() {
            return None;
        }
        let path = win.dialog(move || rfd::FileDialog::new().set_title(super::OPEN).add_filter("Audio files", &kinds).pick_file());
        path.flatten().map(|p| p.to_string_lossy().into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::SPECS;
    use crate::{balance, chorus, fast_distortion, filter, flanger, formula_controller, peak_controller, phaser, soft_clipper, stereo_enhancer, stereo_shaper, transient_processor, Control};

    fn logic(spec: &'static Spec) -> Logic {
        let mut l = Logic::new(spec, Arc::new(FxParams::new(spec)), Arc::new(Shared::default()), None);
        paint(&mut l);
        l
    }

    fn paint(l: &mut Logic) {
        let mut c = os_ui::Canvas::new(l.spec.size.0, l.spec.size.1, 1.0).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
    }

    fn centre(l: &Logic, t: &Target) -> (f32, f32) {
        let h = l.hits.iter().rev().find(|h| &h.t == t).unwrap_or_else(|| panic!("no hit {t:?}"));
        (h.r.cx(), h.r.cy())
    }

    /// How many pages an effect's editor has.
    fn pages(spec: &Spec) -> usize {
        spec.controls.iter().find_map(|c| if let Control::Tabs { names, .. } = c { Some(names.len()) } else { None }).unwrap_or(1)
    }

    /// Every way to set the settings that say which controls show.
    fn shown_by(spec: &Spec) -> Vec<Vec<(usize, i32)>> {
        let mut by = std::collections::BTreeSet::new();
        for mut c in spec.controls {
            while let Control::When { setting, control, .. } = c {
                by.insert(*setting);
                c = control;
            }
        }
        by.into_iter().fold(vec![vec![]], |all, k| {
            let (a, b) = spec.settings[k].range;
            all.iter().flat_map(|way| (a..=b).map(move |v| way.iter().copied().chain([(k, v)]).collect())).collect()
        })
    }

    #[test]
    fn every_setting_has_a_control_and_controls_do_not_overlap() {
        for spec in SPECS {
            let mut l = logic(spec);
            let mut seen = std::collections::BTreeSet::new();
            for page in 0..pages(spec) {
                l.view.tab = page;
                // With every value of the settings others depend on.
                for shown in shown_by(spec) {
                    for (k, v) in shown {
                        l.vals.edit_plain(spec.settings[k].id, v as f32);
                    }
                    paint(&mut l);
                    seen.extend(l.hits.iter().map(|h| h.t.id().to_string()));
                    one_page_is_tidy(spec, &l, page);
                }
            }
            // A slot shows when the saved state has something for it.
            let slot = |id: &str| spec.controls.iter().any(|c| matches!(c, Control::Slot { id: i, .. } if *i == id));
            for s in spec.settings.iter().filter(|s| !slot(s.id)) {
                assert!(seen.contains(s.id), "{} {}", spec.name, s.id);
            }
        }
    }

    fn one_page_is_tidy(spec: &Spec, l: &Logic, page: usize) {
            let (w, h) = (spec.size.0 as f32, spec.size.1 as f32);
            for (i, a) in l.hits.iter().enumerate() {
                assert!(a.r.x >= 0.0 && a.r.y >= 0.0 && a.r.x + a.r.w <= w && a.r.y + a.r.h <= h, "{} {:?}", spec.name, a.t);
                for b in &l.hits[i + 1..] {
                    let apart = a.r.x + a.r.w <= b.r.x || b.r.x + b.r.w <= a.r.x || a.r.y + a.r.h <= b.r.y || b.r.y + b.r.h <= a.r.y;
                    assert!(apart, "{}: {:?} overlaps {:?}", spec.name, a.t, b.t);
                }
            }
            // Controls sit inside a card (a tile is its own); the display too. Cards, the hint well and the wordmark
            // stay apart.
            let on = |k: &crate::Card| os_ui::Rect::span(k.x0, k.x1, k.y0, k.y1);
            let mut cards: Vec<os_ui::Rect> = spec.cards.iter().map(on).collect();
            let mut at = page;
            for c in spec.controls {
                match c {
                    Control::Tab(n) => at = *n,
                    Control::Card(k) if at == page => cards.push(on(k)),
                    _ => {}
                }
            }
            let within = |r: os_ui::Rect, k: &os_ui::Rect| r.x >= k.x && r.right() <= k.right() && r.y >= k.y && r.bottom() <= k.bottom();
            for c in spec.controls {
                if matches!(c, Control::Tile { .. }) || c.id().is_empty() {
                    continue;
                }
                for r in l.hits.iter().filter(|h| h.t.id() == c.id()).map(|h| h.r) {
                    assert!(cards.iter().any(|k| within(r, k)), "{} {} outside its card", spec.name, c.id());
                }
            }
            if let Some(d) = &spec.display {
                assert!(cards.iter().any(|k| within(d.r, k)), "{} display", spec.name);
            }
            let logo = l.hits.iter().find(|h| h.t == Target::Logo).unwrap().r;
            let mut boxes = cards.clone();
            boxes.extend(spec.hint);
            for (i, a) in boxes.iter().enumerate() {
                assert!(a.x >= 0.0 && a.y >= 0.0 && a.right() <= w && a.bottom() <= h, "{} {a:?}", spec.name);
                let apart = |b: &os_ui::Rect| a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                assert!(boxes[i + 1..].iter().all(apart), "{}: {a:?} overlaps", spec.name);
                assert!(Some(*a) == spec.hint || apart(&logo), "{}: {a:?} under the wordmark", spec.name);
            }
    }

    #[test]
    fn knob_drags_wheel_magnets_and_reset() {
        let mut l = logic(balance::SPEC);
        let t = Target::Knob("balance".into());
        let (x, y) = centre(&l, &t);
        let acts = l.down(x, y, Btn::Left, Mods::default(), false);
        assert!(acts.contains(&Act::Lock));
        // 200 px = the whole range (-128..128): 25 px down = -32.
        for _ in 0..25 {
            l.delta(0.0, 1.0, Mods::default());
        }
        l.up(Btn::Left);
        assert_eq!(l.params.v(0), -32);
        assert_eq!(l.hint, "Balance: 25.0% left");
        // Back up to within the magnet of the centre (3.84 of 256): lands on it; Shift lets the drag sit there.
        l.down(x, y, Btn::Left, Mods::default(), false);
        for _ in 0..23 {
            l.delta(0.0, -1.0, Mods::default());
        }
        assert_eq!(l.vals.plain("balance"), 0.0);
        assert_eq!(l.hint, "Balance: Centred");
        l.delta(0.0, 0.0, Mods { shift: true, ..Mods::default() });
        assert_eq!(l.vals.plain("balance"), -3.0);
        l.up(Btn::Left);
        // The wheel: two steps of the 256, stopping on the centre.
        l.vals.edit_plain("balance", -1.0);
        l.wheel(x, y, 1.0, Mods::default());
        assert_eq!(l.vals.plain("balance"), 0.0);
        l.wheel(x, y, 1.0, Mods::default());
        assert_eq!(l.vals.plain("balance"), 2.0);
        // Alt click and middle click reset.
        l.down(x, y, Btn::Left, Mods { alt: true, ..Mods::default() }, false);
        assert_eq!(l.vals.plain("balance"), 0.0);
        let acts = l.down(x, y, Btn::Right, Mods::default(), false);
        assert!(matches!(acts.last(), Some(Act::Menu(MenuReq::Param(id), _, _)) if id == "balance"));
    }

    #[test]
    fn selectors_pick_their_value() {
        let mut l = logic(stereo_enhancer::SPEC);
        let (x, y) = centre(&l, &Target::Choice("invert".into(), 2));
        l.down(x, y, Btn::Left, Mods::default(), false);
        assert_eq!(l.params.v(os_engine::effects::stereo_enhancer::INVERT), 2);
        assert_eq!(l.hint, "Inversion: Right");
        let (x, y) = centre(&l, &Target::Choice("placement".into(), 0));
        l.down(x, y, Btn::Left, Mods::default(), false);
        assert_eq!(l.params.v(os_engine::effects::stereo_enhancer::PLACEMENT), 0);
        assert_eq!(l.hint, "Phase offset placement: Pre");
        let mut l = logic(fast_distortion::SPEC);
        let (x, y) = centre(&l, &Target::Choice("type".into(), 1));
        l.down(x, y, Btn::Left, Mods::default(), false);
        assert_eq!(l.params.v(os_engine::effects::fast_dist::TYPE), 1);
        assert_eq!(l.hint, "Type: B");
        let mut l = logic(stereo_shaper::SPEC);
        let (x, y) = centre(&l, &Target::Choice("position".into(), -1));
        l.down(x, y, Btn::Left, Mods::default(), false);
        assert_eq!(l.params.v(6), -1);
        assert_eq!(l.hint, "Effects position: Off");
    }

    /// A fader drags over its travel; a shape button steps through the shapes; a whole tile turns its dial.
    #[test]
    fn faders_shape_buttons_and_tiles() {
        let mut l = logic(stereo_shaper::SPEC);
        let t = Target::Fader("left".into(), 204.0);
        let (x, y) = centre(&l, &t);
        l.down(x, y, Btn::Left, Mods::default(), false);
        // The travel (204 px) is the whole range (-25600..25600): 51 px down from 100 % (12800) is 0.
        for _ in 0..51 {
            l.delta(0.0, 1.0, Mods { shift: true, ..Mods::default() });
        }
        l.up(Btn::Left);
        assert_eq!(l.params.v(1), 0);
        assert!(l.hint.starts_with("Left: "), "{}", l.hint);
        let mut l = logic(transient_processor::SPEC);
        let k = transient_processor::SPEC.index("attack_shape").unwrap();
        let start = l.params.v(k);
        for i in 1..=3 {
            let h = l.hits.iter().find(|h| h.t.id() == "attack_shape").unwrap().clone();
            l.down(h.r.cx(), h.r.cy(), Btn::Left, Mods::default(), false);
            paint(&mut l);
            assert_eq!(l.params.v(k), (start + i) % 3);
        }
        assert!(l.hint.starts_with("Attack shape: "), "{}", l.hint);
        let mut l = logic(chorus::SPEC);
        let h = l.hits.iter().find(|h| h.t.id() == "wave1").unwrap().clone();
        assert_eq!(h.t, Target::Knob("wave1".into()));
        // The tile's right end (the value text) turns the dial too: up to the top.
        l.down(h.r.right() - 4.0, h.r.cy(), Btn::Left, Mods::default(), false);
        for _ in 0..200 {
            l.delta(0.0, -1.0, Mods::default());
        }
        l.up(Btn::Left);
        assert_eq!(l.params.v(os_engine::effects::chorus::WAVE[0]), 1024);
        assert_eq!(l.hint, "LFO 1 wave: Sharp sines");
    }

    #[test]
    fn menus_offer_reset_type_in_automation_and_about() {
        let mut l = logic(soft_clipper::SPEC);
        let m = l.menu(&MenuReq::Param("post".into()));
        assert_eq!(m.find("Reset"), Some(Cmd::Reset("post".into())));
        assert_eq!(m.find("Enter value..."), Some(Cmd::TypeIn("post".into())));
        assert_eq!(m.find("About Lemon Soft Clipper..."), Some(Cmd::About));
        l.vals.edit_plain("post", 10.0);
        l.pick(&MenuReq::Param("post".into()), Cmd::Reset("post".into()), 0.0, 0.0);
        assert_eq!(l.vals.plain("post"), 128.0);
        l.typed("post", "-6");
        assert_eq!(l.vals.text("post"), "-6.0dB");
        // A threshold is never silent: "-inf" changes nothing.
        l.typed("threshold", "-inf");
        assert_eq!(l.vals.plain("threshold"), 100.0);
        l.typed("threshold", "-6");
        assert_eq!(l.vals.plain("threshold"), 64.0);
        assert_eq!(l.pick(&MenuReq::Param("post".into()), Cmd::Automate("post".into()), 0.0, 0.0), vec![Act::Automate(1)]);
        let (x, y) = centre(&l, &Target::Logo);
        assert!(matches!(l.down(x, y, Btn::Left, Mods::default(), false).last(), Some(Act::Menu(MenuReq::About, _, _))));
        assert_eq!(l.hint, "Lemon Soft Clipper");
        assert!(l.wheel(x, y, 1.0, Mods::default()).is_empty());
        let about = l.menu(&MenuReq::About);
        assert_eq!(about.find("Lemon Studio's soft clipper"), Some(Cmd::None));
    }

    /// A text field (Lemon Formula Controller's formula): a click types its text in, the typed text goes into the
    /// saved state, the hint and the field show whether it compiles; the wheel and middle clicks leave it.
    #[test]
    fn text_fields_type_into_the_saved_state() {
        let mut l = logic(formula_controller::SPEC);
        let t = Target::Text("formula".into());
        let (x, y) = centre(&l, &t);
        assert_eq!(l.down(x, y, Btn::Left, Mods::default(), false).last(), Some(&Act::TypeIn("formula".into(), x, y)));
        assert_eq!(l.hint, "Formula: Syntax error: no formula");
        assert_eq!(l.value_text("formula"), "");
        l.typed("formula", "a*0.5+SongTime/48");
        assert_eq!(l.value_text("formula"), "a*0.5+SongTime/48");
        assert_eq!(l.hint, "Formula: Compiled ok");
        let s = os_engine::effects::formula_ctrl::Settings::from_state(&l.params.raw_copy()).unwrap();
        assert_eq!(s.formula, "a*0.5+SongTime/48");
        assert!(l.wheel(x, y, 1.0, Mods::default()).is_empty());
        l.down(x, y, Btn::Middle, Mods::default(), false);
        assert_eq!(l.value_text("formula"), "a*0.5+SongTime/48");
        paint(&mut l);
        assert_eq!(l.view.raw, l.params.raw_copy());
        l.typed("formula", "a*");
        assert_eq!(l.hint, "Formula: Syntax error: function or operand has too few arguments");
    }

    #[test]
    fn formula_comments_scroll_and_edit_one_line_at_a_time() {
        use os_engine::effects::formula_ctrl::Settings;

        let mut l = logic(formula_controller::SPEC);
        let mut st = Settings { formula: "a+b".into(), ..Settings::default() };
        let rtf = "{\\rtf1First\\par Second\\par Third\\par Fourth\\par Fifth}";
        st.set_comments(rtf);
        let raw = st.to_state();
        l.params.set_raw(raw.clone());
        paint(&mut l);
        let id = "comments".to_string();
        let first = Target::TextLine(id.clone(), 0);
        let (x, y) = centre(&l, &first);
        assert_eq!(l.down(x, y, Btn::Left, Mods::default(), false).last(), Some(&Act::TypeIn("comments/0".into(), x, y)));
        assert_eq!(l.value_text("comments/0"), "First");
        l.entered("comments/0", "First", "First");
        assert_eq!(l.params.raw_copy(), raw);
        assert!(!l.take_edit());

        l.wheel(x, y, -1.0, Mods::default());
        paint(&mut l);
        assert!(!l.hits.iter().any(|hit| hit.t == first));
        assert!(l.hits.iter().any(|hit| hit.t == Target::TextLine(id.clone(), 4)));
        l.entered("comments/4", "Fifth", "Fifth line");
        let req = MenuReq::TextLine(id.clone(), 1);
        let cmd = l.menu(&req).find("Delete line").unwrap();
        l.pick(&req, cmd, x, y);
        l.typed("comments/4", "Added");
        let saved = Settings::from_state(&l.params.raw_copy()).unwrap();
        assert_eq!(saved.comments(), "First\rThird\rFourth\rFifth line\rAdded");
        assert_eq!(saved.formula, "a+b");
        assert!(l.take_edit());
    }

    /// The editor painted at `scale`: its pixels (`0xRRGGBB`) and their row length.
    fn pixels(l: &mut Logic, scale: f32) -> (Vec<u32>, usize) {
        let (w, h) = ((l.spec.size.0 as f32 * scale) as u32, (l.spec.size.1 as f32 * scale) as u32);
        let mut c = os_ui::Canvas::new(w, h, scale).unwrap();
        l.paint(&mut c, &os_plugkit::palette());
        let mut px = vec![0u32; (w * h) as usize];
        c.copy_to_xrgb(&mut px);
        (px.iter().map(|p| p & 0xff_ffff).collect(), w as usize)
    }

    /// The displays picture the settings as they play: stored values outside the ranges as stored, not as the knobs
    /// (which keep to their ranges) show them.
    #[test]
    fn displays_draw_stored_values_outside_the_ranges() {
        let cases: [(&'static Spec, &[(&str, i32)]); 3] = [
            (balance::SPEC, &[("balance", -300), ("volume", 400)]),
            (fast_distortion::SPEC, &[("threshold", 0), ("type", 1)]),
            (soft_clipper::SPEC, &[("threshold", 0), ("post", 300)]),
        ];
        for (spec, stored) in cases {
            let mut l = logic(spec);
            let mut raw = l.params.raw_copy();
            let mut v: Vec<i32> = spec.settings.iter().map(|s| s.start).collect();
            for &(id, x) in stored {
                let k = spec.index(id).unwrap();
                crate::params::set_setting(spec, &mut raw, k, x);
                v[k] = x;
            }
            l.params.set_raw(raw.clone());
            // The knobs at the stored values as their ranges keep them (as a loaded state sets them).
            let knobs = crate::params::values_of(spec, &raw);
            for (k, x) in knobs.iter().enumerate() {
                l.vals.edit_plain(spec.settings[k].id, *x as f32);
            }
            // The display's inside (clear of the well's rounded corners), as painted and as drawn over from `values`.
            let d = spec.display.as_ref().unwrap();
            let inside = |px: &[u32]| -> Vec<u32> {
                let w = spec.size.0 as usize;
                let (x0, y0) = (d.r.x as usize + 6, d.r.y as usize + 6);
                (y0..(d.r.bottom() as usize - 6)).flat_map(|y| px[y * w + x0..y * w + d.r.right() as usize - 6].to_vec()).collect()
            };
            let (px, _) = pixels(&mut l, 1.0);
            let mut drawn = |values: &[i32]| {
                let mut c = os_ui::Canvas::new(spec.size.0, spec.size.1, 1.0).unwrap();
                l.paint(&mut c, &os_plugkit::palette());
                os_ui::kit::lemon::plug_well(&mut c, d.r, 6.0);
                (d.draw)(&mut c, d.r, values);
                let mut px = vec![0u32; (spec.size.0 * spec.size.1) as usize];
                c.copy_to_xrgb(&mut px);
                inside(&px.iter().map(|p| p & 0xff_ffff).collect::<Vec<u32>>())
            };
            assert!(inside(&px) == drawn(&v), "{}", spec.name);
            assert!(inside(&px) != drawn(&knobs), "{}", spec.name);
        }
    }

    /// Enter on a type-in box left as it opened changes nothing, also where its text reads back as another value.
    #[test]
    fn enter_on_an_unchanged_type_in_box_changes_nothing() {
        let spec = soft_clipper::SPEC;
        let k = spec.index("threshold").unwrap();
        let (lo, hi) = spec.settings[k].range;
        let v = (lo..=hi).find(|&v| v != spec.settings[k].start && (spec.parse)(k, &(spec.text)(k, v)) != Some(v)).unwrap();
        let mut l = logic(spec);
        l.vals.edit_plain("threshold", v as f32);
        let t = l.vals.text("threshold");
        l.entered("threshold", &t, &t);
        assert_eq!(l.vals.plain("threshold"), v as f32);
    }

    /// A typed text that several values show keeps the current value if it is one of them, else the default if it is
    /// (else the nearest, as the effect's parse picks).
    #[test]
    fn a_typed_text_several_values_show_keeps_the_current_or_the_default() {
        let spec = soft_clipper::SPEC;
        let k = spec.index("threshold").unwrap();
        let (lo, hi) = spec.settings[k].range;
        let (text, parse, start) = (spec.text, spec.parse, spec.settings[k].start);
        let v = (lo..=hi).find(|&v| v != start && parse(k, &text(k, v)) != Some(v)).unwrap();
        let mut l = logic(spec);
        l.vals.edit_plain("threshold", v as f32);
        // The text changed (no unit), the value it shows the same: the current value stays.
        let t = text(k, v);
        l.entered("threshold", &t, t.trim_end_matches("dB"));
        assert_eq!(l.vals.plain("threshold"), v as f32);
        // The default's text, which reads back as another value, from elsewhere: the default.
        assert_ne!(parse(k, &text(k, start)), Some(start));
        l.vals.edit_plain("threshold", 64.0);
        l.entered("threshold", &text(k, 64), &text(k, start));
        assert_eq!(l.vals.plain("threshold"), start as f32);
        // A text only one value shows: that value.
        l.entered("threshold", &text(k, start), &text(k, 64));
        assert_eq!(l.vals.plain("threshold"), 64.0);
    }

    /// A heading's rules are there at every scale or at none.
    #[test]
    fn heading_rules_do_not_come_and_go_with_the_scale() {
        for spec in SPECS {
            let mut l = logic(spec);
            // Whether each heading has its rule: the rule's grey 5 px into the card on the rule's lower row.
            let mut rules = |s: f32| -> Vec<bool> {
                let (px, w) = pixels(&mut l, s);
                let cards = spec.cards.iter().filter(|k| !k.heading.is_empty());
                cards.map(|k| px[((k.y0 - 11.0) * s) as usize * w + ((k.x0 + 5.5) * s) as usize] == 0x3c3c3c).collect()
            };
            let one = rules(1.0);
            assert_eq!(rules(1.5), one, "{}", spec.name);
            assert_eq!(rules(2.0), one, "{}", spec.name);
        }
    }

    /// The newer pages' wordmarks end 6 px clear of the right edge (Lemon Filter's at x 480, spec
    /// plugins/lemon-filter.md §2).
    #[test]
    fn the_newer_pages_wordmarks_end_6_px_from_the_right_edge() {
        let specs = [filter::SPEC, flanger::SPEC, phaser::SPEC, peak_controller::SPEC, formula_controller::SPEC, crate::vocoder::SPEC];
        for spec in specs {
            let mut l = logic(spec);
            let (px, w) = pixels(&mut l, 1.0);
            let logo = l.hits.iter().find(|h| h.t == Target::Logo).unwrap().r;
            // The wordmark's ink: anything but the background in its rows.
            let ink = |x: usize| (logo.y as usize..logo.bottom() as usize).any(|y| px[y * w + x] != 0x2b2b2b);
            let last = (0..w).rev().find(|&x| ink(x)).unwrap();
            assert_eq!(last, w - 7, "{}", spec.name);
        }
        assert_eq!(filter::SPEC.size.0 - 7, 480);
    }

    /// A hint or status too wide for its well ends in "…" after a whole character, and fits (Lemon Balance's longest
    /// hint, in its 86 px).
    #[test]
    fn texts_too_wide_for_their_wells_end_in_an_ellipsis() {
        let mut c = os_ui::Canvas::new(100, 40, 1.0).unwrap();
        let f = os_ui::Font::new(11);
        let s = "Balance: 100.0% right";
        let whole = c.text_width(f, s);
        assert_eq!(view::fitted(&mut c, f, s, whole), s);
        for max in [86.0, 60.0, 30.0] {
            let t = view::fitted(&mut c, f, s, max);
            assert!(c.text_width(f, &t) <= max, "{t}");
            let kept = t.strip_suffix('…').unwrap();
            assert!(!kept.is_empty() && s.starts_with(kept), "{t}");
        }
    }

    /// `SMALLFX_PNG=<dir> cargo test -p lemon-small-fx -- --ignored`: the editors at a few settings, as PNGs.
    #[test]
    #[ignore]
    fn render_editor() {
        let Some(dir) = std::env::var_os("SMALLFX_PNG") else { return };
        let save = |l: &mut Logic, name: &str, scale: f32| {
            let (w, h) = ((l.spec.size.0 as f32 * scale) as u32, (l.spec.size.1 as f32 * scale) as u32);
            let mut c = os_ui::Canvas::new(w, h, scale).unwrap();
            l.paint(&mut c, &os_plugkit::palette());
            let mut px = vec![0u32; (w * h) as usize];
            c.copy_to_xrgb(&mut px);
            let mut pm = tiny_skia::Pixmap::new(w, h).unwrap();
            for (o, p) in pm.data_mut().chunks_mut(4).zip(&px) {
                o.copy_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]);
            }
            pm.save_png(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
        };
        let settings: [(&Spec, &str, &[(&str, i32)]); 25] = [
            (soft_clipper::SPEC, "soft_clipper", &[("threshold", 64), ("post", 150)]),
            (fast_distortion::SPEC, "fast_distortion", &[("pre", 192), ("threshold", 3), ("type", 1), ("mix", 100), ("post", 110)]),
            (balance::SPEC, "balance", &[("balance", -70), ("volume", 220)]),
            (stereo_enhancer::SPEC, "stereo_enhancer", &[("separation", -54), ("phase", -248), ("pan", -18), ("invert", 1)]),
            (
                transient_processor::SPEC,
                "transient_processor",
                &[("attack", 160), ("drive", 38), ("release", 120), ("attack_shape", 2), ("split", 30), ("balance", 50), ("on", 0)],
            ),
            (chorus::SPEC, "chorus", &[("delay", 40), ("depth", 4375), ("stereo", 149), ("speed1", 3229), ("wave1", 587), ("wave3", 1024), ("cross", 65), ("cutoff", 4531), ("wet", 491)]),
            (stereo_shaper::SPEC, "stereo_shaper", &[("rl", 8076), ("left", 8076), ("right", -8076), ("lr", 8076), ("delay", 1408), ("phase", -2496), ("position", 0)]),
            (filter::SPEC, "filter", &[("cutoff", 544), ("resonance", 900), ("low", 0), ("band", 1024), ("high", 464), ("x2", 1)]),
            (flanger::SPEC, "flanger", &[("delay", 300), ("depth", 4200), ("rate", 900), ("shape", 512), ("feed", 70), ("invert_feed", 0), ("damp", 1500), ("cross", 0)]),
            (phaser::SPEC, "phaser", &[("sweep", 4000), ("range", 1024), ("stages", 15), ("feedback", 850), ("dry_wet", 0), ("gain", 2500)]),
            (peak_controller::SPEC, "peak_controller", &[("base", 13568), ("amount", -120), ("decay", 30), ("lfo_amount", 200), ("speed", 13000), ("shape", 3), ("ramp", 1)]),
            (formula_controller::SPEC, "formula_controller", &[("a", 46592), ("b", 65536), ("c", 32768)]),
            (crate::vocoder::SPEC, "vocoder", &[("car", 8000), ("noise", 6400), ("mod_input", 1), ("car_input", 0), ("rms", 1), ("order", 4), ("bands", 16), ("lr", 1)]),
            (crate::compressor::SPEC, "compressor", &[("threshold", -240), ("ratio", 40), ("gain", 60), ("type", 3)]),
            (crate::tempo_delay::SPEC, "tempo_delay", &[("time", 160), ("offset", -200), ("mode", 2), ("cutoff", 90)]),
            (crate::send::SPEC, "send", &[("target", 12), ("pan", 40), ("dry", 256)]),
            (crate::wave_shaper::SPEC, "wave_shaper", &[("pre", 150), ("bipolar", 1), ("oversample", 2)]),
            (crate::overdrive::SPEC, "overdrive", &[("pre_band", 4000), ("pre_amp", 3000), ("post_gain", 6000)]),
            (crate::auto_pan::SPEC, "auto_pan", &[("pan", 60), ("target", 1), ("shape", 1)]),
            (crate::multiband::SPEC, "multiband", &[("low_threshold", 30000), ("low_ratio", 50000), ("low_gain", 40000), ("mid_state", 2), ("filter", 1)]),
            (crate::seven_band::SPEC, "seven_band", &[("level1", 600), ("level4", -900), ("type6", 4), ("type7", 1), ("main", 200)]),
            (crate::sweetener::SPEC, "sweetener", &[("mode", 3), ("amount", 1000)]),
            (crate::squeeze::SPEC, "squeeze", &[("squarize", 900), ("preserve", 150), ("relation", 1), ("freq", 700)]),
            (crate::convolver::SPEC, "convolver", &[("wet", 700), ("in_separation", 400), ("stretch", -300)]),
            (crate::morph_eq::SPEC, "morph_eq", &[("show", 1), ("bank", 0), ("mix", -400), ("tool", 2)]),
        ];
        for (spec, name, values) in settings {
            let mut l = logic(spec);
            l.hint = format!("{}: {}", spec.settings[0].name, l.vals.text(spec.settings[0].id));
            save(&mut l, &format!("{name}_default"), 1.0);
            save(&mut l, &format!("{name}_default_x2"), 2.0);
            for (id, v) in values {
                l.vals.edit_plain(id, *v as f32);
            }
            if spec.name == formula_controller::SPEC.name {
                l.typed("formula", "a+Sin(SongTime*Pi/4)*b*0.5");
            }
            save(&mut l, &format!("{name}_set"), 1.0);
        }
        // The pages laid out from their settings, with a sound to picture.
        for spec in crate::tests::SPECS.iter().skip(settings.len() + 2) {
            let mut l = logic(spec);
            {
                let mut live = l.shared.live.lock().unwrap();
                live.open(48000);
                let x: Vec<f32> = (0..crate::live::FRAMES).map(|i| (i as f32 * 0.03).sin() * (-((i % 5000) as f32) / 1200.0).exp()).collect();
                live.hear(crate::live::BEFORE, &x, &x);
                live.hear(crate::live::AFTER, &x, &x);
                (live.playing, live.tempo, live.beats, live.seconds, live.bar) = (true, 130.0, 37.4, 17.26, 4.0);
                let mut sound = (spec.sound)(48000, &spec.start());
                let (mut a, mut b) = (x.clone(), x.clone());
                sound.process(&mut a, &mut b);
                sound.show(&mut live.values);
            }
            l.hint = spec.settings.first().map_or(String::new(), |s| format!("{}: {}", s.name, l.vals.text(s.id)));
            save(&mut l, &spec.name[6..].to_ascii_lowercase().replace(' ', "_"), 1.0);
        }
    }
}
