// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Piano roll ▸ View ▸ Note colors ▸: the colours of note groups 2 to 16 (group 1 has the channel's). The palette is a
//! setting (`note_palette`); a preset is a text file with a `#rrggbb` line per group, in "Note color presets" of the
//! user folder.

use crate::app::{App, State};
use crate::piano_tools::COLOURS;
use crate::playlist::{Cmd, PItem};
use crate::sheet::{Page, Purpose, Row, Sheet};
use std::path::{Path, PathBuf};

const KEY: &str = "note_palette";
pub const EXTENSION: &str = "notecolors";

pub type Palette = [u32; 16];

pub fn default_palette() -> Palette {
    COLOURS.map(|c| c.1)
}

/// `#rrggbb` colours, one per word or line, for groups 2 on; `None` when a word isn't one or there are too few.
fn parse(text: &str) -> Option<Palette> {
    let mut p = default_palette();
    let mut words = text.split_whitespace();
    for c in &mut p[1..] {
        *c = hex(words.next()?)?;
    }
    Some(p)
}

fn hex(word: &str) -> Option<u32> {
    let h = word.trim().trim_start_matches('#');
    (h.len() == 6).then(|| u32::from_str_radix(h, 16).ok()).flatten()
}

fn write(p: &Palette, between: &str) -> String {
    p[1..].iter().map(|c| format!("#{c:06x}")).collect::<Vec<_>>().join(between)
}

thread_local! {
    /// The palette read last, with the settings' stamp then: notes ask for it one by one.
    static READ: std::cell::Cell<Option<((usize, u64), Palette)>> = const { std::cell::Cell::new(None) };
}

/// The palette in use.
pub fn current(s: &State) -> Palette {
    let stamp = s.session.settings.cache_stamp();
    if let Some((_, p)) = READ.get().filter(|(at, _)| *at == stamp) {
        return p;
    }
    let p = s.session.settings.get(KEY).and_then(|t| parse(&t)).unwrap_or_else(default_palette);
    READ.set(Some((stamp, p)));
    p
}

pub fn set(s: &State, p: &Palette) {
    s.session.settings.write(KEY, &write(p, " "));
}

/// Where presets are kept.
pub fn folder() -> Option<PathBuf> {
    if cfg!(test) {
        return Some(std::env::temp_dir().join(format!("lemon-note-colors-{}", std::process::id())));
    }
    os_paths::user_dir().map(|d| d.join("Note color presets"))
}

pub fn load(s: &State, path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    match std::fs::read_to_string(path).map(|t| parse(&t)) {
        Ok(Some(p)) => {
            set(s, &p);
            format!("Note colors: {name}")
        }
        Ok(None) => format!("{name} is not a note color preset"),
        Err(e) => format!("Could not read {name} ({e})"),
    }
}

pub fn save(s: &State, path: &Path) -> String {
    let path = path.with_extension(EXTENSION);
    match os_session::replace_file::replace(&path, (write(&current(s), "\n") + "\n").as_bytes()) {
        Ok(()) => format!("Saved {}", path.display()),
        Err(e) => format!("Could not write {} ({e})", path.display()),
    }
}

/// What a Note colors ▸ entry does.
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    Edit,
    Reset,
    Save,
    Browse,
    Load(PathBuf),
}

pub fn menu() -> PItem {
    let it = |label: String, d: Do| PItem::new(label, Cmd::NotePalette(d));
    let mut items = vec![
        it("Edit palette...".into(), Do::Edit),
        it("Reset palette".into(), Do::Reset),
        PItem::sep(),
        it("Save preset as...".into(), Do::Save),
        it("Browse presets...".into(), Do::Browse),
    ];
    let mut presets: Vec<PathBuf> = folder()
        .and_then(|d| std::fs::read_dir(d).ok())
        .map(|d| d.flatten().map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == EXTENSION)).collect())
        .unwrap_or_default();
    presets.sort();
    if !presets.is_empty() {
        items.push(PItem::sep());
    }
    items.extend(presets.into_iter().map(|p| it(p.file_stem().unwrap_or_default().to_string_lossy().into_owned(), Do::Load(p))));
    PItem::sub("Note colors", items)
}

/// The rows' keys, by group from 2.
const ROWS: [&str; 15] = ["2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16"];

pub fn run(app: &mut App, what: Do) {
    use crate::dialog::Then;
    use crate::filedlg::{FileDlg, Mode};
    match what {
        Do::Edit => {
            let p = current(&app.state);
            let rows: Vec<Row> = (1..16).map(|g| Row::text(ROWS[g - 1], COLOURS[g].0, "The colour as #rrggbb", &format!("#{:06x}", p[g]))).collect();
            let (a, b) = rows.split_at(8);
            let pages = vec![Page { name: "Colors 2 to 9", on: None, rows: a.to_vec() }, Page { name: "Colors 10 to 16", on: None, rows: b.to_vec() }];
            return app.open_sheet(Sheet::new("Note colors", Purpose::NotePalette, pages));
        }
        Do::Reset => set(&app.state, &default_palette()),
        Do::Load(p) => app.state.message = Some(load(&app.state, &p)),
        Do::Save | Do::Browse => {
            let save = what == Do::Save;
            let dir = folder();
            if let Some(d) = &dir {
                let _ = std::fs::create_dir_all(d);
            }
            let (mode, title) = if save { (Mode::Save, "Save note colors as") } else { (Mode::Open, "Open note colors") };
            let mut dlg = FileDlg::new(mode, title, "note colors", Then::NotePalette(save)).filter("Note colors", &[EXTENSION]).start(dir.as_deref());
            if save {
                dlg = dlg.name("Palette");
            }
            app.file_dialog(dlg);
        }
    }
    app.invalidate();
}

/// The palette sheet was accepted: colours that read as one are taken, the others stay.
pub fn accept(app: &mut App, sheet: &Sheet) {
    let mut p = current(&app.state);
    let mut wrong = Vec::new();
    for (g, key) in ROWS.iter().enumerate() {
        match hex(sheet.text(key)) {
            Some(c) => p[g + 1] = c,
            None => wrong.push(COLOURS[g + 1].0),
        }
    }
    set(&app.state, &p);
    if !wrong.is_empty() {
        app.state.message = Some(format!("Not a colour, left as it was: {}", wrong.join(", ")));
    }
    app.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_are_edited_saved_and_loaded() {
        let mut app = App::new(None);
        assert_eq!(current(&app.state), default_palette());
        run(&mut app, Do::Edit);
        app.sheet().expect("the sheet").row_mut("2").unwrap().kind = Row::text("", "", "", "#123456").kind;
        app.sheet().unwrap().row_mut("16").unwrap().kind = Row::text("", "", "", "blue").kind;
        app.key(&crate::keys::Key::Named(crate::keys::NamedKey::Enter), false, false);
        let edited = current(&app.state);
        assert_eq!((edited[1], edited[15]), (0x123456, COLOURS[15].1));
        assert!(app.state.message.as_deref().is_some_and(|m| m.ends_with(COLOURS[15].0)));
        let dir = folder().unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Mine.notecolors");
        assert!(save(&app.state, &file).starts_with("Saved"));
        assert!(menu().children.iter().any(|i| i.label == "Mine"));
        run(&mut app, Do::Reset);
        assert_eq!(current(&app.state), default_palette());
        run(&mut app, Do::Load(file.clone()));
        assert_eq!(current(&app.state), edited);
        std::fs::write(&file, "#12 nonsense").unwrap();
        assert!(load(&app.state, &file).contains("not a note color preset"));
        assert_eq!(current(&app.state), edited);
        let _ = std::fs::remove_dir_all(dir);
    }
}
