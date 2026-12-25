// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A tool's settings as a dialog: pages of sliders, lists, switches, text fields and step bars, with a preview, Reset
//! and Accept. A tool builds a [`Sheet`] of rows, gets a call whenever one changes ([`App::sheet_changed`]) and one
//! when it closes ([`App::sheet_closed`]); `views::sheet` paints it. The automation clip tools, the Riff machine and
//! the video export are such sheets.

use crate::app::{App, Drag};
use crate::dialog::{Answer, Body, Field, Reply};
use crate::keys::{Key, NamedKey};

/// How a slider's value reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    /// A whole number, or one with two decimals.
    Whole,
    Number,
    /// A signed percentage.
    Signed,
    Beats,
    Bars,
    Times,
    Pixels,
}

/// A note's line height.
pub const NOTE_H: f32 = 17.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    Slider { v: f64, min: f64, max: f64, unit: Unit },
    Choice { v: usize, items: Vec<String> },
    Check(bool),
    Text(Field),
    /// One bar per step, 0..=1, drawn with the mouse.
    Bars(Vec<f32>),
    /// One cell per step that a click takes through the states (their marks); a right click goes back.
    Cells { v: Vec<u8>, marks: &'static [&'static str] },
    /// Lines to read, over the whole width.
    Note(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub kind: Kind,
    default: Kind,
}

impl Row {
    fn new(key: &'static str, label: &'static str, hint: &'static str, kind: Kind) -> Row {
        Row { key, label, hint, default: kind.clone(), kind }
    }

    pub fn slider(key: &'static str, label: &'static str, hint: &'static str, v: f64, min: f64, max: f64, unit: Unit) -> Row {
        Row::new(key, label, hint, Kind::Slider { v, min, max, unit })
    }

    pub fn percent(key: &'static str, label: &'static str, hint: &'static str, v: f64) -> Row {
        Row::slider(key, label, hint, v, 0.0, 1.0, Unit::Percent)
    }

    pub fn choice<T: Into<String>>(key: &'static str, label: &'static str, hint: &'static str, items: impl IntoIterator<Item = T>, v: usize) -> Row {
        Row::new(key, label, hint, Kind::Choice { v, items: items.into_iter().map(Into::into).collect() })
    }

    pub fn check(key: &'static str, label: &'static str, hint: &'static str, v: bool) -> Row {
        Row::new(key, label, hint, Kind::Check(v))
    }

    pub fn text(key: &'static str, label: &'static str, hint: &'static str, v: &str) -> Row {
        let mut f = Field::default();
        f.set(v);
        Row::new(key, label, hint, Kind::Text(f))
    }

    pub fn bars(key: &'static str, label: &'static str, hint: &'static str, v: Vec<f32>) -> Row {
        Row::new(key, label, hint, Kind::Bars(v))
    }

    pub fn cells(key: &'static str, label: &'static str, hint: &'static str, marks: &'static [&'static str], v: Vec<u8>) -> Row {
        Row::new(key, label, hint, Kind::Cells { v, marks })
    }

    pub fn note(lines: Vec<String>) -> Row {
        Row::new("", "", "", Kind::Note(lines))
    }

    /// The value as the row shows it.
    pub fn text_of(&self) -> String {
        match &self.kind {
            Kind::Slider { v, unit, .. } => match unit {
                Unit::Percent => format!("{:.0}%", v * 100.0),
                Unit::Signed => format!("{:+.0}%", v * 100.0),
                Unit::Whole => format!("{v:.0}"),
                Unit::Number => format!("{v:.2}"),
                Unit::Beats => format!("{v:.2} beats"),
                Unit::Bars => format!("{v:.0} {}", if v.round() == 1.0 { "bar" } else { "bars" }),
                Unit::Times => format!("{v:.2}x"),
                Unit::Pixels => format!("{v:.0} px"),
            },
            Kind::Choice { v, items } => items.get(*v).cloned().unwrap_or_default(),
            Kind::Text(f) => f.text.clone(),
            Kind::Check(_) | Kind::Bars(_) | Kind::Cells { .. } | Kind::Note(_) => String::new(),
        }
    }

    /// The slider's place, 0..=1.
    pub fn place(&self) -> f32 {
        match self.kind {
            Kind::Slider { v, min, max, .. } if max > min => ((v - min) / (max - min)) as f32,
            _ => 0.0,
        }
    }

    fn set_place(&mut self, k: f64) {
        if let Kind::Slider { v, min, max, unit } = &mut self.kind {
            let x = *min + (*max - *min) * k.clamp(0.0, 1.0);
            *v = match unit {
                Unit::Whole | Unit::Bars | Unit::Pixels => x.round(),
                _ => (x * 100.0).round() / 100.0,
            }
            .clamp(*min, *max);
        }
    }

    fn height(&self) -> f32 {
        match self.kind {
            Kind::Bars(_) => 74.0,
            Kind::Note(ref lines) => lines.len() as f32 * NOTE_H + 8.0,
            _ => 27.0,
        }
    }

    fn randomize(&mut self, rng: &mut u64) {
        match &mut self.kind {
            Kind::Slider { .. } => self.set_place(unit(rng)),
            Kind::Choice { v, items } => *v = (next(rng) % items.len().max(1) as u64) as usize,
            Kind::Check(v) => *v = next(rng) & 1 == 1,
            Kind::Bars(v) => v.iter_mut().for_each(|b| *b = unit(rng) as f32),
            Kind::Cells { v, marks } => v.iter_mut().for_each(|c| *c = (next(rng) % marks.len().max(1) as u64) as u8),
            Kind::Text(_) | Kind::Note(_) => {}
        }
    }
}

/// xorshift64*.
pub fn next(rng: &mut u64) -> u64 {
    *rng ^= *rng >> 12;
    *rng ^= *rng << 25;
    *rng ^= *rng >> 27;
    rng.wrapping_mul(0x2545_f491_4f6c_dd1d)
}

/// 0..1.
pub fn unit(rng: &mut u64) -> f64 {
    (next(rng) >> 11) as f64 / (1u64 << 53) as f64
}

#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    pub name: &'static str,
    /// The page can be switched off (a step of the Riff machine).
    pub on: Option<bool>,
    pub rows: Vec<Row>,
}

/// What the sheet sets up.
#[derive(Debug, Clone, PartialEq)]
pub enum Purpose {
    /// An automation clip tool (`crate::auto_tools`).
    Automation(crate::auto_tools::Work),
    /// The piano roll's note colours (`crate::note_palette`).
    NotePalette,
    /// The browser's Add a tag and Edit tags (`crate::browser_tags`).
    Tags(crate::browser_tags::Work),
    /// FILE ▸ Export video... (`crate::video_export`).
    Video,
    /// FILE ▸ Export master..., with the mix when it is rendered already, and the comparison (`crate::master_ui`).
    Master(Option<crate::master_ui::Held<os_session::mastering::Mix>>),
    MasterCompare(crate::master_ui::Compare),
    /// The browser's Find sounds... (`crate::sounds_ui`), and Loop Starter's genre (`crate::loop_starter_ui`).
    Sounds,
    LoopGenre,
    /// TOOLS > Assistant... (`crate::assistant_ui`).
    Assistant,
    /// The Riff machine (`crate::riff_machine`).
    Riff(Box<crate::riff_machine::Place>),
}

/// What the preview box shows: the curve as it was and as it will be, over 0..=1 both ways.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    pub before: Vec<(f32, f32)>,
    pub after: Vec<(f32, f32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub title: &'static str,
    pub pages: Vec<Page>,
    pub page: usize,
    pub purpose: Purpose,
    pub preview: Option<Preview>,
    pub accept: &'static str,
    /// Shows Random, which draws every value of the page anew.
    pub random: bool,
    /// More buttons at the bottom: label and hint.
    pub extras: &'static [(&'static str, &'static str)],
    /// The row whose list is open; the row whose text takes the keys.
    pub open: Option<usize>,
    pub focus: Option<usize>,
    pub rng: u64,
}

/// The parts of a sheet that take clicks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SHit {
    Page(usize),
    PageOn(usize),
    /// A row's control, and an entry of the open list.
    Row(usize),
    Item(usize),
    /// Step `.1` of row `.0`'s cells.
    Cell(usize, usize),
    Reset,
    Random,
    /// One of the sheet's own buttons.
    Extra(usize),
}

impl Sheet {
    pub fn new(title: &'static str, purpose: Purpose, pages: Vec<Page>) -> Sheet {
        let rng = 0x9e37_79b9_7f4a_7c15;
        Sheet { title, pages, page: 0, purpose, preview: None, accept: "Accept", random: false, extras: &[], open: None, focus: None, rng }
    }

    /// A sheet of one page.
    pub fn single(title: &'static str, purpose: Purpose, rows: Vec<Row>) -> Sheet {
        Sheet::new(title, purpose, vec![Page { name: "", on: None, rows }])
    }

    pub fn rows(&self) -> &[Row] {
        &self.pages[self.page].rows
    }

    pub fn row(&self, key: &str) -> Option<&Row> {
        self.pages.iter().flat_map(|p| &p.rows).find(|r| r.key == key)
    }

    pub fn row_mut(&mut self, key: &str) -> Option<&mut Row> {
        self.pages.iter_mut().flat_map(|p| &mut p.rows).find(|r| r.key == key)
    }

    pub fn num(&self, key: &str) -> f64 {
        match self.row(key).map(|r| &r.kind) {
            Some(Kind::Slider { v, .. }) => *v,
            _ => 0.0,
        }
    }

    pub fn pick(&self, key: &str) -> usize {
        match self.row(key).map(|r| &r.kind) {
            Some(Kind::Choice { v, .. }) => *v,
            _ => 0,
        }
    }

    pub fn check(&self, key: &str) -> bool {
        matches!(self.row(key).map(|r| &r.kind), Some(Kind::Check(true)))
    }

    pub fn text(&self, key: &str) -> &str {
        match self.row(key).map(|r| &r.kind) {
            Some(Kind::Text(f)) => &f.text,
            _ => "",
        }
    }

    pub fn bars(&self, key: &str) -> &[f32] {
        match self.row(key).map(|r| &r.kind) {
            Some(Kind::Bars(v)) => v,
            _ => &[],
        }
    }

    pub fn cells(&self, key: &str) -> &[u8] {
        match self.row(key).map(|r| &r.kind) {
            Some(Kind::Cells { v, .. }) => v,
            _ => &[],
        }
    }

    pub fn set_num(&mut self, key: &str, to: f64) {
        if let Some(Row { kind: Kind::Slider { v, min, max, .. }, .. }) = self.row_mut(key) {
            *v = to.clamp(*min, *max);
        }
    }

    pub fn set_pick(&mut self, key: &str, to: usize) {
        if let Some(Row { kind: Kind::Choice { v, items }, .. }) = self.row_mut(key) {
            *v = to.min(items.len().saturating_sub(1));
        }
    }

    pub fn set_check(&mut self, key: &str, to: bool) {
        if let Some(Row { kind: Kind::Check(v), .. }) = self.row_mut(key) {
            *v = to;
        }
    }

    /// The shown page's values as the tool opened with.
    pub fn reset(&mut self) {
        (self.open, self.focus) = (None, None);
        for r in &mut self.pages[self.page].rows {
            r.kind = r.default.clone();
        }
    }

    pub fn reset_all(&mut self) {
        for p in &mut self.pages {
            p.rows.iter_mut().for_each(|r| r.kind = r.default.clone());
        }
    }

    pub fn randomize(&mut self) {
        let mut rng = self.rng;
        self.pages[self.page].rows.iter_mut().for_each(|r| r.randomize(&mut rng));
        self.rng = rng;
    }

    /// The rows' tops from the first one's, and the height of the tallest page (every page takes it, so the sheet keeps
    /// its size).
    pub fn tops(&self) -> Vec<f32> {
        self.rows().iter().scan(0.0, |y, r| Some(std::mem::replace(y, *y + r.height()))).collect()
    }

    pub fn rows_h(&self) -> f32 {
        self.pages.iter().map(|p| p.rows.iter().map(Row::height).sum::<f32>()).fold(0.0, f32::max)
    }
}

impl App {
    pub fn open_sheet(&mut self, s: Sheet) {
        self.state.playlist.popup = None;
        self.show_form(Body::Sheet(Box::new(s)));
        self.sheet_changed();
    }

    /// The sheet on top.
    pub fn sheet(&mut self) -> Option<&mut Sheet> {
        match &mut self.state.dialogs.last_mut()?.body {
            Body::Sheet(s) => Some(s),
            _ => None,
        }
    }

    pub fn sheet_click(&mut self, h: SHit, back: bool) {
        let x = self.mouse;
        if let (SHit::Extra(_), Some(Purpose::Assistant)) = (h, self.sheet().map(|s| &s.purpose)) {
            return crate::assistant_ui::connect(self);
        }
        if let (SHit::Extra(i), Some(Purpose::MasterCompare(_))) = (h, self.sheet().map(|s| &s.purpose)) {
            return crate::master_ui::extra(self, i);
        }
        let Some(s) = self.sheet() else { return };
        let was_open = s.open.take();
        if !matches!(h, SHit::Row(_)) {
            s.focus = None;
        }
        match h {
            SHit::Page(p) if p < s.pages.len() => s.page = p,
            SHit::Page(_) => {}
            SHit::PageOn(p) => {
                if let Some(Page { on: Some(on), .. }) = s.pages.get_mut(p) {
                    *on = !*on;
                }
            }
            SHit::Reset => s.reset(),
            SHit::Random => s.randomize(),
            SHit::Extra(i) => match s.purpose {
                Purpose::Riff(_) => crate::riff_machine::extra(s, i),
                Purpose::Automation(_) | Purpose::NotePalette | Purpose::Tags(_) | Purpose::Video | Purpose::Master(_) | Purpose::MasterCompare(_) | Purpose::Sounds | Purpose::LoopGenre | Purpose::Assistant => {}
            },
            SHit::Item(i) => {
                let page = s.page;
                if let Some(Row { kind: Kind::Choice { v, items }, .. }) = was_open.and_then(|r| s.pages[page].rows.get_mut(r)) {
                    *v = i.min(items.len().saturating_sub(1));
                }
            }
            SHit::Cell(r, i) => {
                let page = s.page;
                if let Some(Row { kind: Kind::Cells { v, marks }, .. }) = s.pages[page].rows.get_mut(r)
                    && let Some(c) = v.get_mut(i)
                {
                    let n = marks.len() as u8;
                    *c = if back { (*c + n - 1) % n } else { (*c + 1) % n };
                }
            }
            SHit::Row(r) => {
                let page = s.page;
                let Some(row) = s.pages[page].rows.get_mut(r) else { return };
                s.focus = None;
                match &mut row.kind {
                    // A right click puts the slider back.
                    Kind::Slider { .. } if back => row.kind = row.default.clone(),
                    Kind::Slider { .. } | Kind::Bars(_) => {
                        self.drag = Some(Drag::Sheet(r));
                        return self.sheet_drag(r, x.0, x.1);
                    }
                    Kind::Choice { .. } => s.open = if was_open == Some(r) { None } else { Some(r) },
                    Kind::Check(v) => *v = !*v,
                    Kind::Text(f) => {
                        f.select_all();
                        s.focus = Some(r);
                    }
                    Kind::Cells { .. } | Kind::Note(_) => {}
                }
            }
        }
        self.sheet_changed();
    }

    /// The pointer over row `r`'s slider or bars with the button held.
    pub fn sheet_drag(&mut self, r: usize, x: f32, y: f32) {
        let hit = self.hits.iter().rev().find(|h| h.action == crate::app::Action::Dlg(crate::dialog::DHit::Sheet(SHit::Row(r)))).map(|h| h.rect);
        let (Some(rect), Some(s)) = (hit, self.sheet()) else { return };
        let page = s.page;
        let Some(row) = s.pages[page].rows.get_mut(r) else { return };
        let k = f64::from((x - rect.x) / rect.w.max(1.0));
        match &mut row.kind {
            Kind::Slider { .. } => row.set_place(k),
            Kind::Bars(v) => {
                let n = v.len();
                let level = (1.0 - (y - rect.y) / rect.h.max(1.0)).clamp(0.0, 1.0);
                if let Some(b) = v.get_mut(((k * n as f64).max(0.0) as usize).min(n.saturating_sub(1))) {
                    *b = level;
                }
            }
            _ => {}
        }
        self.sheet_changed();
    }

    /// A step of the wheel over row `r`.
    pub fn sheet_wheel(&mut self, up: f32) {
        let (x, y) = self.mouse;
        let row = match self.top_hit(x, y).map(|h| &h.action) {
            Some(crate::app::Action::Dlg(crate::dialog::DHit::Sheet(SHit::Row(r)))) => *r,
            _ => return,
        };
        let Some(s) = self.sheet() else { return };
        let page = s.page;
        match s.pages[page].rows.get_mut(row) {
            Some(r) if matches!(r.kind, Kind::Slider { .. }) => {
                let step = match r.kind {
                    Kind::Slider { min, max, unit: Unit::Whole | Unit::Bars, .. } => 1.0 / (max - min).max(1.0),
                    _ => 0.02,
                };
                let k = f64::from(r.place()) + step * f64::from(up.signum());
                r.set_place(k);
            }
            Some(Row { kind: Kind::Choice { v, items }, .. }) => {
                *v = if up > 0.0 { v.saturating_sub(1) } else { (*v + 1).min(items.len().saturating_sub(1)) };
            }
            _ => return,
        }
        self.sheet_changed();
    }

    /// A key while the sheet is on top; the answer it gives, if it closes the sheet.
    pub fn sheet_key(&mut self, key: &Key, ctrl: bool, alt: bool) -> Option<Reply> {
        let s = self.sheet()?;
        match key {
            Key::Named(NamedKey::Escape) => {
                if s.open.take().is_none() && s.focus.take().is_none() {
                    return Some(Reply::Button(Answer::Cancel));
                }
            }
            Key::Named(NamedKey::Enter) => return Some(Reply::Button(Answer::Ok)),
            _ => {
                let page = s.page;
                if let Some(Row { kind: Kind::Text(f), .. }) = s.focus.and_then(|r| s.pages[page].rows.get_mut(r)) {
                    f.key(key, ctrl, alt);
                    self.sheet_changed();
                }
            }
        }
        None
    }

    /// A value of the top sheet changed: its preview follows.
    pub fn sheet_changed(&mut self) {
        self.invalidate();
        let Some(s) = self.sheet() else { return };
        match s.purpose {
            Purpose::Automation(_) => s.preview = crate::auto_tools::preview(s),
            Purpose::NotePalette | Purpose::Tags(_) | Purpose::Video | Purpose::Master(_) | Purpose::Sounds | Purpose::LoopGenre | Purpose::Assistant => {}
            Purpose::MasterCompare(_) => crate::master_ui::changed(self),
            Purpose::Riff(_) => {
                let f = s.clone();
                if let Purpose::Riff(place) = &f.purpose {
                    crate::riff_machine::preview(&mut self.state, &f, place);
                }
            }
        }
    }

    /// The sheet closed, by Accept or not.
    pub fn sheet_closed(&mut self, s: Sheet, accept: bool) {
        match &s.purpose {
            Purpose::Riff(place) => crate::riff_machine::close(&mut self.state, &s, place, accept),
            Purpose::Tags(w) => {
                if accept {
                    crate::browser_tags::accept(self, &s, w);
                }
            }
            Purpose::Master(mix) => {
                if accept {
                    crate::master_ui::accept(self, &s, mix.clone());
                }
            }
            Purpose::Assistant => {
                if accept {
                    crate::assistant_ui::accept(self, &s);
                }
            }
            Purpose::Sounds => {
                if accept {
                    crate::sounds_ui::accept(self, &s);
                }
            }
            Purpose::LoopGenre => {
                if accept {
                    crate::loop_starter_ui::genre_accept(self, &s);
                }
            }
            Purpose::MasterCompare(c) => crate::master_ui::compared(self, &s, c, accept),
            Purpose::Video => {
                if accept {
                    crate::video_export::accept(self, &s);
                }
            }
            Purpose::NotePalette => {
                if accept {
                    crate::note_palette::accept(self, &s);
                }
            }
            Purpose::Automation(w) => {
                if accept {
                    let points = crate::auto_tools::result(&s, w);
                    self.state.message = crate::auto_tools::put(&mut self.state, w.channel, points);
                }
            }
        }
        self.invalidate();
    }
}
