// Copyright (C) 2026 ItsAlphaNeon
// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Drum Sampler editor: painting and hit regions (platform independent), in the Lemon "Pith" plugin look on a
//! 6 px grid: the header band (the lemon mark and "DRUMS" on one line, the bank buttons), the 4 × 4 pad grid (pad 1
//! at the bottom left), and the cards of the chosen pad (its key, cut groups and levels) and of its chosen layer (its
//! sample, velocity range and levels).
//!
// spec: plugins/lemon-drum-sampler.md §3, ui/lemon-design.md §11.1

use os_theme::design::lemon as brand;
use os_theme::Palette;
use os_ui::kit::lemon::{self, plug};
use os_ui::kit::{inst, State as Kst};
use os_dsp::curve::Curve;
use os_dsp::curve_edit as edit;
use os_ui::{Canvas, Color, Font, Rect};

use crate::state::{Pad, State, SW_MUTE, SW_SOLO};

/// Editor size in logical pixels.
pub const W: u32 = 618;
pub const H: u32 = 378;

/// Every card 6 px from the editor's edges and from its neighbours.
const GAP: f32 = 6.0;
/// A rect from its left, right, top and bottom edges (right and bottom exclusive).
const fn edges(x0: f32, x1: f32, y0: f32, y1: f32) -> Rect {
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}
const RIGHT: f32 = W as f32 - GAP;
const BOTTOM: f32 = H as f32 - GAP;

/// The header band and its centre line.
const HEAD: (f32, f32) = (GAP, 36.0);
const HEAD_Y: f32 = (HEAD.0 + HEAD.1) / 2.0;
pub const LOGO: Rect = edges(GAP, 156.0, HEAD.0, HEAD.1);
/// The bank buttons.
pub const BANK_A: Rect = edges(228.0, 276.0, HEAD_Y - 11.0, HEAD_Y + 11.0);
pub const BANK_B: Rect = edges(282.0, 330.0, HEAD_Y - 11.0, HEAD_Y + 11.0);
/// The pad grid's well; pads 75 px square, 6 px apart and from the well's edges.
pub const GRID: Rect = edges(GAP, 336.0, HEAD.1 + GAP, BOTTOM);
const PAD: f32 = 75.0;
/// The chosen pad's and layer's cards.
const COL: (f32, f32) = (342.0, RIGHT);
pub const PAD_CARD: Rect = edges(COL.0, COL.1, HEAD.1 + GAP, 192.0);
pub const LAYER_CARD: Rect = edges(COL.0, COL.1, 198.0, BOTTOM);
/// A card's title band.
const BAND: f32 = 18.0;
/// The value boxes' line and the knobs' line in each card; captions under them.
const PAD_BOX_Y: f32 = 102.0;
const PAD_KNOB_Y: f32 = 150.0;
const LAYER_BOX_Y: f32 = 258.0;
const LAYER_KNOB_Y: f32 = 318.0;
const BOX_X: [f32; 3] = [384.0, 474.0, 564.0];
const KNOB_X: [f32; 3] = [384.0, 474.0, 564.0];
const KNOB_R: f32 = 17.0;
/// The pad's name and the layer's sample fields; the layer's arrows and its load button.
pub const NAME: Rect = edges(COL.0 + 8.0, COL.1 - 116.0, HEAD.1 + GAP + BAND + 6.0, HEAD.1 + GAP + BAND + 24.0);
pub const MUTE: Rect = edges(COL.1 - 110.0, COL.1 - 62.0, HEAD.1 + GAP + BAND + 5.0, HEAD.1 + GAP + BAND + 25.0);
pub const SOLO: Rect = edges(COL.1 - 56.0, COL.1 - 8.0, HEAD.1 + GAP + BAND + 5.0, HEAD.1 + GAP + BAND + 25.0);
pub const PREV: Rect = edges(COL.0 + 6.0, COL.0 + 30.0, 199.0, 198.0 + BAND);
pub const NEXT: Rect = edges(COL.1 - 30.0, COL.1 - 6.0, 199.0, 198.0 + BAND);
pub const SAMPLE: Rect = edges(COL.0 + 8.0, 534.0, 198.0 + BAND + 6.0, 198.0 + BAND + 24.0);
pub const LAYER_ACTIONS: Rect = edges(530.0, 598.0, 248.0, 268.0);
pub const LOAD: Rect = edges(540.0, COL.1 - 8.0, 198.0 + BAND + 5.0, 198.0 + BAND + 25.0);

/// The layer card's button to the pad's envelopes.
pub const ENVELOPES: Rect = edges(530.0, 598.0, 272.0, 292.0);
/// The envelopes' card, where the layer's is: the curve, the time knobs and the buttons.
pub const CURVE: Rect = edges(COL.0 + 6.0, COL.1 - 6.0, 198.0 + BAND + 5.0, 300.0);
const SCALE_Y: f32 = 317.0;
const SCALE_X: [f32; 4] = [374.0, 441.0, 508.0, 575.0];
pub const ENV_ON: Rect = edges(COL.0 + 8.0, COL.0 + 88.0, 346.0, 366.0);
pub const ENV_TOOLS: Rect = edges(COL.0 + 95.0, COL.0 + 175.0, 346.0, 366.0);
pub const ENV_BACK: Rect = edges(COL.1 - 88.0, COL.1 - 8.0, 346.0, 366.0);

const SMALL: Font = Font::new(10);
const LABEL: Font = Font::new(11);
const PILL: Font = Font::new(10).bold();

/// The pad and layer settings the editor shows as boxes and knobs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Key,
    Cut,
    CutBy,
    PadOutput,
    PadVolume,
    PadPan,
    PadTune,
    VelLo,
    VelHi,
    LayerVolume,
    LayerPan,
    LayerTune,
    /// Time scale `k` (attack, decay, sustain offset, release) of the volume (false) or pan envelope.
    EnvTime(bool, u8),
}

impl Field {
    /// The value range.
    pub fn range(self) -> (i32, i32) {
        match self {
            Field::Key | Field::VelLo | Field::VelHi => (0, 127),
            Field::Cut | Field::CutBy => (-1, 15),
            Field::PadOutput => (0, crate::state::OUTPUT_OFFSETS as i32),
            Field::PadVolume | Field::LayerVolume => (0, 128),
            Field::PadPan | Field::LayerPan | Field::PadTune | Field::LayerTune | Field::EnvTime(_, 2) => (-128, 128),
            Field::EnvTime(..) => (0, 256),
        }
    }

    pub fn bipolar(self) -> bool {
        matches!(self, Field::PadPan | Field::LayerPan | Field::PadTune | Field::LayerTune | Field::EnvTime(..))
    }

    /// The hint's name.
    pub fn name(self) -> &'static str {
        match self {
            Field::Key => "Pad key",
            Field::Cut => "Cut group",
            Field::CutBy => "Cut by group",
            Field::PadOutput => "Mixer track offset",
            Field::PadVolume => "Pad volume",
            Field::PadPan => "Pad panning",
            Field::PadTune => "Pad tune",
            Field::VelLo => "Layer lowest velocity",
            Field::VelHi => "Layer highest velocity",
            Field::LayerVolume => "Layer volume",
            Field::LayerPan => "Layer panning",
            Field::LayerTune => "Layer tune",
            Field::EnvTime(_, k) => ["Envelope attack time", "Envelope decay time", "Envelope sustain level", "Envelope release time"][usize::from(k.min(3))],
        }
    }

    /// A value's text.
    pub fn text(self, v: i32) -> String {
        match self {
            Field::Key => key_name(v),
            Field::Cut | Field::CutBy => {
                if v < 0 { "--".into() } else { (v + 1).to_string() }
            }
            Field::PadVolume | Field::LayerVolume => format!("{}%", (v as f32 * 100.0 / 128.0).round()),
            Field::PadPan | Field::LayerPan => match v {
                0 => "Centered".into(),
                v if v < 0 => format!("{}% left", (-v as f32 * 100.0 / 128.0).round()),
                v => format!("{}% right", (v as f32 * 100.0 / 128.0).round()),
            },
            Field::PadTune | Field::LayerTune => {
                let c = crate::dsp::tune_cents(v);
                if c == 0.0 { "0 cents".into() } else { format!("{c:+.0} cents") }
            }
            Field::EnvTime(_, 2) => format!("{:+}%", (v as f32 * 100.0 / 128.0).round()),
            Field::EnvTime(..) => format!("{}%", (v as f32 * 100.0 / 128.0).round()),
            Field::VelLo | Field::VelHi => v.to_string(),
            Field::PadOutput => if v <= 0 { "Main".into() } else { format!("+{v}") },
        }
    }
}

/// The name of key `k` (60 = C5).
pub fn key_name(k: i32) -> String {
    const NAMES: [&str; 12] = ["C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B"];
    format!("{}{}", NAMES[k.rem_euclid(12) as usize], k.div_euclid(12))
}

/// What a region of the editor does when clicked or dragged.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Pad `n` (0..32): a click chooses it and plays it.
    Pad(usize),
    Bank(usize),
    /// A value box or knob: vertical drag / wheel; type-in on right click.
    Value(Field),
    Prev,
    Next,
    Load,
    LayerActions,
    /// The pad's envelopes instead of its layers, and back.
    Envelopes,
    EnvBack,
    /// The other of the two envelopes.
    EnvOther,
    EnvOn,
    EnvTools,
    EnvArea,
    EnvPoint(usize),
    /// The bend of the segment that ends on the point.
    EnvTension(usize),
    /// The pad's name: a click renames it.
    Name,
    Mute,
    Solo,
    Logo,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub r: Rect,
    pub t: Target,
}

/// The pointer, the pressed control, the bank shown and the chosen pad and layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewState {
    pub mouse: Option<(f32, f32)>,
    pub pressed: Option<Target>,
    pub bank: usize,
    pub pad: usize,
    pub layer: usize,
    /// The pads wait for keys to be played (drawn on the pad's card).
    pub learning: bool,
    /// The envelope shown in place of the layers: volume 0, pan 1.
    pub envelope: Option<usize>,
    /// The time the envelope's view spans while a point is dragged.
    pub span: Option<f64>,
}

/// What a paint shows besides the state.
pub struct Look<'a> {
    pub state: &'a State,
    /// Whether each pad has a sample that opened.
    pub loaded: &'a [bool],
    /// Pads lit by a note just now.
    pub lit: &'a [bool],
    /// Whether the chosen layer's sample opened.
    pub layer_loaded: bool,
}

struct Ui<'a> {
    c: &'a mut Canvas,
    t: &'a Palette,
    st: &'a ViewState,
    hits: Vec<Hit>,
}

impl Ui<'_> {
    fn hit(&mut self, r: Rect, t: Target) {
        self.hits.push(Hit { r, t });
    }
    fn state(&self, r: Rect, t: &Target) -> Kst {
        let pressed = self.st.pressed.as_ref() == Some(t);
        let hover = !pressed && self.st.pressed.is_none() && self.st.mouse.is_some_and(|(x, y)| r.contains(x, y));
        Kst { hover, pressed, ..Kst::NORMAL }
    }
}

/// Pad `n`'s square: bank `n / 16`, pad 1 of a bank at the bottom left, 4 to a row.
pub fn pad_rect(n: usize) -> Rect {
    let i = n % 16;
    let (col, row) = ((i % 4) as f32, (3 - i / 4) as f32);
    Rect::new(GRID.x + GAP + col * (PAD + GAP), GRID.y + GAP + row * (PAD + GAP), PAD, PAD)
}

/// The value of a field of a pad and layer.
pub fn value(p: &Pad, layer: usize, f: Field) -> Option<i32> {
    let l = p.layers.get(layer);
    Some(match f {
        Field::Key => p.key,
        Field::Cut => p.cut,
        Field::CutBy => p.cut_by,
        Field::PadOutput => p.output,
        Field::PadVolume => p.volume,
        Field::PadPan => p.pan,
        Field::PadTune => p.tune,
        Field::VelLo => l?.vel_lo,
        Field::VelHi => l?.vel_hi,
        Field::LayerVolume => l?.volume,
        Field::LayerPan => l?.pan,
        Field::LayerTune => l?.tune,
        Field::EnvTime(pan, k) => p.envelopes[usize::from(pan)].as_ref()?.scales[usize::from(k)],
    })
}

/// A pad's colour: the stored Windows colour (0x00bbggrr), or the panel's face when none.
fn pad_color(p: &Pad) -> Option<Color> {
    (p.color != 0).then(|| Color::rgb(((p.color & 0xff) << 16) | (p.color & 0xff00) | ((p.color >> 16) & 0xff)))
}

/// The file name of a stored path.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// Paints the editor. `hint` (not hosted: the host shows it otherwise) goes in the head, right of the banks.
pub fn paint(c: &mut Canvas, t: &Palette, st: &ViewState, look: &Look, hint: &str) -> Vec<Hit> {
    let mut ui = Ui { c, t, st, hits: Vec::new() };
    ui.c.begin_frame(None);
    ui.c.clear(plug::BG);
    header(&mut ui, hint);
    grid(&mut ui, look);
    let pads = look.state.pads();
    let pad = pads.get(st.pad);
    pad_card(&mut ui, pad, st.pad);
    match st.envelope {
        Some(k) => envelope_card(&mut ui, pad, k),
        None => layer_card(&mut ui, pad, st.layer, look.layer_loaded),
    }
    ui.hits
}

/// The head's free room right of the banks, over the cards' column: where an unhosted editor shows its hint.
pub const HINT: Rect = edges(COL.0 + 8.0, COL.1 - 8.0, HEAD.0, HEAD.1);

/// A missing sample's ink (a pad's name, the layer's file).
const MISSING: Color = Color::rgb(0xd06050);

/// `s` as it fits in `max_w`: whole, or cut at its end with an ellipsis ("Kick_Hard_Ro…").
pub fn elide(c: &mut Canvas, f: Font, s: &str, max_w: f32) -> String {
    if c.text_width(f, s) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let cut = |k: usize| format!("{}…", chars[..k].iter().collect::<String>().trim_end());
    // The longest start that fits with the ellipsis (widths grow with the length).
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if c.text_width(f, &cut(mid)) <= max_w { lo = mid } else { hi = mid - 1 }
    }
    cut(lo)
}

fn header(ui: &mut Ui, hint: &str) {
    // The emblem: the lemon mark and "DRUMS" on one line.
    let f = Font::condensed(18, 0).bold();
    let s: f32 = 6.0;
    let (wl, gap) = (2.2 * s, (s * 1.3).round());
    let x = LOGO.x + 4.0;
    let lh = ui.c.line_height(f);
    lemon::lemon_mark(ui.c, x + wl / 2.0, HEAD_Y, s, brand::MAIN);
    lemon::spaced(ui.c, f, x + wl + gap, (HEAD_Y - lh / 2.0).round(), plug::WORDMARK, "DRUMS", 3.0);
    ui.hit(LOGO, Target::Logo);
    for (b, r, label) in [(0, BANK_A, "BANK A"), (1, BANK_B, "BANK B")] {
        let t = Target::Bank(b);
        let mut kst = ui.state(r, &t);
        kst.on = ui.st.bank == b;
        let ink = lemon::plug_button(ui.c, r, 6.0, kst);
        ui.c.text_center(PILL, r, ink, os_ui::lang::t(label));
        ui.hit(r, t);
    }
    if !hint.is_empty() {
        let hint = &*os_ui::lang::made(hint);
        let (left, right) = hint.split_once('\t').unwrap_or((hint, ""));
        let s = if right.is_empty() { left.to_string() } else { format!("{left}  ({right})") };
        let s = elide(ui.c, SMALL, &s, HINT.w);
        let lh = ui.c.line_height(SMALL);
        ui.c.text(SMALL, HINT.x, (HEAD_Y - lh / 2.0).round(), plug::DIM, &s);
    }
}

/// The 16 pads of the bank shown: number and name, key, the pad's colour along its bottom; the chosen pad lit.
fn grid(ui: &mut Ui, look: &Look) {
    lemon::plug_well(ui.c, GRID, 8.0);
    let pads = look.state.pads();
    for i in 0..16 {
        let n = ui.st.bank * 16 + i;
        let Some(p) = pads.get(n) else { continue };
        let r = pad_rect(n);
        let t = Target::Pad(n);
        let mut kst = ui.state(r, &t);
        kst.on = ui.st.pad == n || look.lit.get(n).copied().unwrap_or(false);
        let ink = lemon::plug_button(ui.c, r, 6.0, kst);
        if let Some(col) = pad_color(p) {
            ui.c.fill_rect(Rect::new(r.x + 6.0, r.bottom() - 6.0, r.w - 12.0, 2.0), col);
        }
        let loaded = look.loaded.get(n).copied().unwrap_or(false);
        let has = p.sounding().next().is_some();
        ui.c.text(SMALL.bold(), r.x + 6.0, r.y + 5.0, ink, &(i + 1).to_string());
        let kn = key_name(p.key);
        let kw = ui.c.text_width(SMALL, &kn);
        ui.c.text(SMALL, r.right() - 6.0 - kw, r.y + 5.0, ink, &kn);
        let name = if !p.name.is_empty() {
            p.name.clone()
        } else if let Some((_, l)) = p.sounding().next() {
            file_name(&l.path).to_string()
        } else {
            "empty".into()
        };
        let col = if !has { plug::OFF } else if !loaded { MISSING } else { ink };
        let name = elide(ui.c, SMALL, &name, r.w - 12.0);
        ui.c.text(SMALL, r.x + 6.0, r.cy() - 2.0, col, &name);
        ui.hit(r, t);
    }
}

/// A card with its title centred in a band and a line under the band.
fn titled(ui: &mut Ui, r: Rect, title: &str) {
    let title = os_ui::lang::t(title);
    lemon::plug_panel(ui.c, r);
    ui.c.fill_rect(Rect::new(r.x + 1.0, r.y + BAND, r.w - 2.0, 1.0), plug::PANEL_LINE);
    ui.c.text_center(SMALL.bold(), Rect::new(r.x, r.y, r.w, BAND), plug::DIM, title);
}

/// A value box (drag, wheel, type-in) with its caption under it.
fn value_box(ui: &mut Ui, cx: f32, y: f32, f: Field, v: Option<i32>, caption: &str) {
    let r = Rect::new(cx - 30.0, y - 10.0, 60.0, 20.0);
    let t = Target::Value(f);
    let mut kst = ui.state(r, &t);
    kst.disabled = v.is_none();
    lemon::field(ui.c, r, kst);
    if let Some(v) = v {
        let col = if kst.hover || kst.pressed { brand::TEXT } else { brand::MAIN };
        let s = if f == Field::Key { key_name(v) } else { f.text(v) };
        ui.c.text_center(SMALL.bold(), r, col, &s);
    }
    inst::caption(ui.c, ui.t, cx, y + 16.0, caption, v.is_none());
    ui.hit(r, t);
}

/// A knob (hit area 40 px across), caption under it.
fn knob(ui: &mut Ui, cx: f32, cy: f32, f: Field, v: Option<i32>, caption: &str) {
    let t = Target::Value(f);
    let hr = Rect::new(cx - KNOB_R - 3.0, cy - KNOB_R - 3.0, 2.0 * KNOB_R + 6.0, 2.0 * KNOB_R + 6.0);
    let mut kst = ui.state(hr, &t);
    kst.disabled = v.is_none();
    let (lo, hi) = f.range();
    let norm = v.map_or(0.0, |v| (v.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32);
    lemon::dial(ui.c, cx, cy, KNOB_R, 2.8, norm, f.bipolar(), brand::MAIN, kst);
    inst::caption(ui.c, ui.t, cx, cy + KNOB_R + 8.0, caption, v.is_none());
    ui.hit(hr, t);
}

/// The chosen pad: its name, key and cut groups, and its volume, pan and tune.
fn pad_card(ui: &mut Ui, pad: Option<&Pad>, n: usize) {
    let id = format!("{}{}", if n >= 16 { "B" } else { "A" }, n % 16 + 1);
    let title = if ui.st.learning { os_ui::lang::tr!("PLAY A KEY FOR PAD {}", id) } else { os_ui::lang::tr!("PAD {}", id) };
    titled(ui, PAD_CARD, &title);
    lemon::field(ui.c, NAME, Kst { disabled: pad.is_none(), ..Kst::NORMAL });
    let name = pad.map(|p| p.name.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| "(no name)".into());
    ui.c.text_center(LABEL, NAME, if pad.is_some_and(|p| !p.name.is_empty()) { brand::TEXT } else { plug::FAINT }, &name);
    ui.hit(NAME, Target::Name);
    for (r, t, bit, label) in [(MUTE, Target::Mute, SW_MUTE, "MUTE"), (SOLO, Target::Solo, SW_SOLO, "SOLO")] {
        let mut kst = ui.state(r, &t);
        kst.on = pad.is_some_and(|p| p.switches & bit != 0);
        let ink = lemon::plug_button(ui.c, r, 6.0, kst);
        ui.c.text_center(PILL, r, ink, os_ui::lang::t(label));
        ui.hit(r, t);
    }
    let v = |f: Field| pad.and_then(|p| value(p, 0, f));
    for (x, field, label) in [(376.0, Field::Key, "KEY"), (442.0, Field::Cut, "CUT"), (508.0, Field::CutBy, "CUT BY"), (574.0, Field::PadOutput, "OUTPUT")] {
        value_box(ui, x, PAD_BOX_Y, field, v(field), label);
    }
    knob(ui, KNOB_X[0], PAD_KNOB_Y, Field::PadVolume, v(Field::PadVolume), "VOLUME");
    knob(ui, KNOB_X[1], PAD_KNOB_Y, Field::PadPan, v(Field::PadPan), "PAN");
    knob(ui, KNOB_X[2], PAD_KNOB_Y, Field::PadTune, v(Field::PadTune), "TUNE");
}

/// The chosen layer: which of the pad's layers, its sample and load button, its velocity range and its levels.
fn layer_card(ui: &mut Ui, pad: Option<&Pad>, layer: usize, loaded: bool) {
    let n = pad.map_or(0, |p| p.layers.len());
    let layer = layer.min(n.saturating_sub(1));
    titled(ui, LAYER_CARD, &if n == 0 { "LAYER".to_string() } else { os_ui::lang::tr!("LAYER {} OF {}", layer + 1, n) });
    for (r, t, left) in [(PREV, Target::Prev, true), (NEXT, Target::Next, false)] {
        let enabled = if left { layer > 0 } else { layer + 1 < n };
        let kst = ui.state(r, &t);
        let col = if !enabled { plug::OFF } else if kst.hover { brand::TEXT } else { plug::DIM };
        let (x, y) = (r.cx(), r.cy());
        let d = if left { -1.0 } else { 1.0 };
        ui.c.fill_polygon(&[(x - 3.0 * d, y - 4.0), (x - 3.0 * d, y + 4.0), (x + 3.0 * d, y)], col);
        if enabled {
            ui.hit(r, t);
        }
    }
    let l = pad.and_then(|p| p.layers.get(layer));
    lemon::field(ui.c, SAMPLE, Kst { disabled: l.is_none(), ..Kst::NORMAL });
    let file = l.map(|l| file_name(&l.path).to_string()).filter(|s| !s.is_empty());
    // A file that did not open is red, as on its pad.
    let col = match &file { None => plug::FAINT, Some(_) if !loaded => MISSING, Some(_) => brand::TEXT };
    let s = elide(ui.c, LABEL, file.as_deref().unwrap_or("No sample: LOAD opens one"), SAMPLE.w - 12.0);
    ui.c.text(LABEL, SAMPLE.x + 6.0, SAMPLE.cy() - 7.0, col, &s);
    let kst = ui.state(LOAD, &Target::Load);
    let ink = lemon::plug_button(ui.c, LOAD, 6.0, kst);
    ui.c.text_center(PILL, LOAD, ink, os_ui::lang::t("LOAD"));
    ui.hit(LOAD, Target::Load);
    let v = |f: Field| pad.and_then(|p| value(p, layer, f));
    value_box(ui, BOX_X[0], LAYER_BOX_Y, Field::VelLo, v(Field::VelLo), "VEL LOW");
    value_box(ui, BOX_X[1], LAYER_BOX_Y, Field::VelHi, v(Field::VelHi), "VEL HIGH");
    if pad.is_some() {
        let kst = ui.state(LAYER_ACTIONS, &Target::LayerActions);
        let ink = lemon::plug_button(ui.c, LAYER_ACTIONS, 6.0, kst);
        ui.c.text_center(PILL, LAYER_ACTIONS, ink, os_ui::lang::t("LAYERS"));
        ui.hit(LAYER_ACTIONS, Target::LayerActions);
        let mut kst = ui.state(ENVELOPES, &Target::Envelopes);
        kst.on = pad.is_some_and(|p| p.envelopes.iter().flatten().any(|c| c.enabled));
        let ink = lemon::plug_button(ui.c, ENVELOPES, 6.0, kst);
        ui.c.text_center(PILL, ENVELOPES, ink, os_ui::lang::t("ENVELOPES"));
        ui.hit(ENVELOPES, Target::Envelopes);
    }
    knob(ui, KNOB_X[0], LAYER_KNOB_Y, Field::LayerVolume, v(Field::LayerVolume), "VOLUME");
    knob(ui, KNOB_X[1], LAYER_KNOB_Y, Field::LayerPan, v(Field::LayerPan), "PAN");
    knob(ui, KNOB_X[2], LAYER_KNOB_Y, Field::LayerTune, v(Field::LayerTune), "TUNE");
}

/// The time the envelope's view spans: the curve's and a tenth more, at least a tenth of a second.
pub fn curve_span(c: &Curve) -> f64 {
    (edit::times(c).last().copied().unwrap_or(0.0) * 1.1).max(0.1)
}

/// The time and level at a place of the envelope's view.
pub fn curve_at(x: f32, y: f32, span: f64) -> (f64, f32) {
    let r = CURVE.inset(6.0);
    (f64::from(((x - r.x) / r.w).max(0.0)) * span, ((r.bottom() - y) / r.h).clamp(0.0, 1.0))
}

fn curve_xy(t: f64, level: f32, span: f64) -> (f32, f32) {
    let r = CURVE.inset(6.0);
    (r.x + r.w * (t / span) as f32, r.bottom() - r.h * level.clamp(0.0, 1.0))
}

/// The pad's volume or pan envelope: its curve, its time knobs, its switch and its tools.
fn envelope_card(ui: &mut Ui, pad: Option<&Pad>, k: usize) {
    titled(ui, LAYER_CARD, ["VOLUME ENVELOPE", "PAN ENVELOPE"][k.min(1)]);
    for (r, d) in [(PREV, -1.0), (NEXT, 1.0)] {
        let kst = ui.state(r, &Target::EnvOther);
        let (x, y) = (r.cx(), r.cy());
        ui.c.fill_polygon(&[(x - 3.0 * d, y - 4.0), (x - 3.0 * d, y + 4.0), (x + 3.0 * d, y)], if kst.hover { brand::TEXT } else { plug::DIM });
        ui.hit(r, Target::EnvOther);
    }
    lemon::plug_well(ui.c, CURVE, 6.0);
    let c = pad.and_then(|p| p.envelopes[k.min(1)].as_ref());
    if let Some(c) = c {
        envelope_curve(ui, c, k == 1);
    }
    for (i, (x, caption)) in SCALE_X.into_iter().zip(["ATT", "DEC", "SUS", "REL"]).enumerate() {
        let f = Field::EnvTime(k == 1, i as u8);
        let v = pad.and_then(|p| value(p, 0, f));
        let t = Target::Value(f);
        let hr = Rect::new(x - 11.0, SCALE_Y - 11.0, 22.0, 22.0);
        let mut kst = ui.state(hr, &t);
        kst.disabled = v.is_none();
        let (lo, hi) = f.range();
        let norm = v.map_or(0.5, |v| (v.clamp(lo, hi) - lo) as f32 / (hi - lo) as f32);
        lemon::dial(ui.c, x, SCALE_Y, 9.0, 2.0, norm, true, brand::MAIN, kst);
        inst::caption(ui.c, ui.t, x, SCALE_Y + 14.0, caption, v.is_none());
        ui.hit(hr, t);
    }
    let on = c.is_some_and(|c| c.enabled);
    for (r, t, label, lit) in [(ENV_ON, Target::EnvOn, "ON", on), (ENV_TOOLS, Target::EnvTools, "TOOLS", false), (ENV_BACK, Target::EnvBack, "LAYERS", false)] {
        let mut kst = ui.state(r, &t);
        kst.on = lit;
        let ink = lemon::plug_button(ui.c, r, 6.0, kst);
        ui.c.text_center(PILL, r, ink, os_ui::lang::t(label));
        ui.hit(r, t);
    }
}

fn envelope_curve(ui: &mut Ui, c: &Curve, centred: bool) {
    let r = CURVE;
    let span = ui.st.span.unwrap_or_else(|| curve_span(c));
    let ts = edit::times(c);
    let n = ts.len();
    for k in 1..4 {
        let y = curve_xy(0.0, k as f32 / 4.0, span).1.round();
        ui.c.fill_rect(Rect::new(r.x + 1.0, y, r.w - 2.0, 1.0), if k == 2 && centred { plug::TICK } else { plug::GRID });
    }
    ui.hit(r, Target::EnvArea);
    let mut line = vec![curve_xy(0.0, c.points[0].level, span)];
    for i in 1..n {
        let (x0, x1) = (curve_xy(ts[i - 1], 0.0, span).0, curve_xy(ts[i], 0.0, span).0);
        let steps = ((x1 - x0) / 2.0).ceil().clamp(1.0, 200.0) as usize;
        for s in 1..=steps {
            let at = s as f64 / steps as f64;
            line.push((x0 + (x1 - x0) * at as f32, curve_xy(0.0, edit::segment_level(c, i, at), span).1));
        }
        line.push(curve_xy(ts[i], c.points[i].level, span));
    }
    line.push((r.right() - 6.0, line.last().map_or(0.0, |p| p.1)));
    let ink = if c.enabled { brand::MAIN } else { plug::FAINT };
    let base = curve_xy(0.0, if centred { 0.5 } else { 0.0 }, span).1;
    let mut area = line.clone();
    area.extend([(line[line.len() - 1].0, base), (line[0].0, base)]);
    ui.c.fill_polygon(&area, ink.with_alpha(36));
    ui.c.polyline(&line, 1.5, ink);
    // The decay's, the loop's and the sustain's points.
    for (i, tag) in [(c.decay, "D"), (c.loop_start, "L"), (c.sustain, "S")] {
        if let Some(&t) = usize::try_from(i).ok().and_then(|i| ts.get(i)) {
            let x = curve_xy(t, 0.0, span).0.round();
            ui.c.fill_rect(Rect::new(x, r.y + 1.0, 1.0, r.h - 2.0), plug::TICK);
            ui.c.text(SMALL.bold(), x + 3.0, r.bottom() - 14.0, plug::DIM, tag);
        }
    }
    for i in 1..n {
        if c.points[i].mode == 2 {
            continue;
        }
        let x = (curve_xy(ts[i - 1], 0.0, span).0 + curve_xy(ts[i], 0.0, span).0) / 2.0;
        let y = curve_xy(0.0, edit::segment_level(c, i, 0.5), span).1;
        let hr = Rect::new(x - 4.0, y - 4.0, 8.0, 8.0);
        let kst = ui.state(hr, &Target::EnvTension(i));
        ui.c.stroke_circle(x, y, 3.0, 1.0, if kst.hover || kst.pressed { brand::TEXT } else { ink });
        ui.hit(hr, Target::EnvTension(i));
    }
    for (i, &t) in ts.iter().enumerate() {
        let (x, y) = curve_xy(t, c.points[i].level, span);
        let hr = Rect::new(x - 5.0, y - 5.0, 10.0, 10.0);
        let kst = ui.state(hr, &Target::EnvPoint(i));
        let hot = kst.hover || kst.pressed;
        ui.c.fill_circle(x, y, if hot { 4.0 } else { 3.0 }, if hot { brand::HIGHLIGHT } else { ink });
        ui.hit(hr, Target::EnvPoint(i));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every card and pad sits on the 6 px grid, inside the editor, 6 px from its neighbours.
    #[test]
    fn the_layout_keeps_its_grid() {
        assert_eq!((W % 6, H % 6), (0, 0));
        for r in [LOGO, GRID, PAD_CARD, LAYER_CARD, BANK_A, BANK_B] {
            assert!(r.x >= GAP && r.right() <= RIGHT && r.y >= GAP && r.bottom() <= BOTTOM, "{r:?}");
            assert_eq!(r.x % 6.0, 0.0, "{r:?}");
        }
        assert_eq!(PAD_CARD.x - GRID.right(), GAP);
        assert_eq!(LAYER_CARD.y - PAD_CARD.bottom(), GAP);
        assert_eq!(BANK_B.x - BANK_A.right(), GAP);
        // The pads fill the well with 6 px around and between them; pad 1 at the bottom left, 16 at the top right.
        let (p1, p4, p16) = (pad_rect(0), pad_rect(3), pad_rect(15));
        assert_eq!((p1.x - GRID.x, GRID.bottom() - p1.bottom()), (GAP, GAP));
        assert_eq!((GRID.right() - p4.right(), p16.y - GRID.y), (GAP, GAP));
        assert_eq!(pad_rect(1).x - p1.right(), GAP);
        assert_eq!(pad_rect(16), p1);
        assert_eq!((key_name(60), key_name(36)), ("C5".into(), "C3".into()));
        assert_eq!((Field::Cut.text(-1), Field::Cut.text(0)), ("--".into(), "1".into()));
    }

    /// Names too long for their room end in an ellipsis inside it; short ones stay whole.
    #[test]
    fn long_names_are_elided() {
        let mut c = Canvas::new(W, H, 2.0).unwrap();
        let long = "Kick_Hard_Room_Long_Tail_Version_Two.wav";
        for (f, w) in [(SMALL, PAD - 12.0), (LABEL, SAMPLE.w - 12.0)] {
            let s = elide(&mut c, f, long, w);
            assert!(s.ends_with('…') && c.text_width(f, &s) <= w && s.chars().count() > 5, "{s:?}");
            assert!(long.starts_with(s.trim_end_matches('…')));
        }
        assert_eq!(elide(&mut c, SMALL, "Kick", PAD - 12.0), "Kick");
    }
}
