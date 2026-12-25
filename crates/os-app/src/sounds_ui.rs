// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The browser's Find sounds... and Find similar sounds, and Loop Starter's look through the sounds: the user's
//! folders are listened to on a thread of its own (`os_session::sounds`), then what was found is listed in the browser
//! in place of the folders until Show all files again.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use os_session::perform::Rng;
use os_session::sounds::{self, Instrument, Query, Sort, Sound};

use crate::app::{App, State};
use crate::dialog::{spans, Kind};
use crate::sheet::{Purpose, Row as Line, Sheet, Unit};
use crate::views::browser::{self as view, Row};

pub const FIND: &str = "Find sounds...";
pub const SIMILAR: &str = "Find similar sounds";
pub const ALL_FILES: &str = "Show all files again";
/// How many sounds Find similar sounds lists.
const ALIKE: usize = 50;

/// What the sounds are listened to for.
#[derive(Debug, Clone, PartialEq)]
pub enum Want {
    Query(Query),
    Similar(PathBuf),
    /// Loop Starter: a draft from a genre; the selected sound changed for one like it.
    Genre(crate::loop_starter_ui::Start),
    Swap(PathBuf),
}

/// What the browser lists in place of its folders.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub paths: Vec<String>,
}

/// The rows of what was found, and holds the search text if there is any.
pub fn rows(s: &State) -> Option<Vec<Row>> {
    let f = s.browser_found.as_ref()?;
    let q = s.browser_search.to_lowercase();
    Some(f.paths.iter().map(|p| view::file_row("found:", p, None)).filter(|r| q.is_empty() || r.label.to_lowercase().contains(&q)).collect())
}

/// Find sounds...: what to look for.
pub fn open(app: &mut App) {
    let bpm = app.state.tempo();
    let instruments = std::iter::once("Any").chain(Instrument::ALL.iter().map(|i| i.1));
    let rows = vec![
        Line::text("snd_words", "Words", "All of these; OR for either, NOT or - for without, \"quotes\" for several together", ""),
        Line::choice("snd_type", "Type", "Loops repeat; one-shots play once", ["Loops and one-shots", "Loops", "One-shots"], 0),
        Line::choice("snd_kind", "Instrument", "Told from the file's name or its folder's", instruments, 0),
        Line::choice("snd_bpm", "Tempo", "Of loops, from the file or its name", ["Any", "The project's", "Near the project's (10 %)", "From and to below"], 0),
        Line::slider("snd_from", "From (BPM)", "Used when Tempo says so", bpm, 40.0, 240.0, Unit::Number),
        Line::slider("snd_to", "To (BPM)", "Used when Tempo says so", bpm, 40.0, 240.0, Unit::Number),
        Line::choice("snd_root", "Key", "From the file's name", std::iter::once("Any").chain(os_model::NOTE_NAMES), 0),
        Line::choice("snd_scale", "Scale", "From the file's name", ["Major and minor", "Major", "Minor"], 0),
        Line::choice("snd_sort", "Sort by", "The order they are listed in", ["Name", "Newest", "Shortest", "Longest", "Random"], 0),
    ];
    let mut sheet = Sheet::single("Find sounds", Purpose::Sounds, rows);
    sheet.accept = "Find";
    app.open_sheet(sheet);
}

/// What the sheet asks for, in a project of tempo `bpm`.
fn query(s: &Sheet, bpm: f32) -> Query {
    let (from, to) = (s.num("snd_from") as f32, s.num("snd_to") as f32);
    Query {
        words: s.text("snd_words").to_string(),
        is_loop: [None, Some(true), Some(false)][s.pick("snd_type").min(2)],
        instrument: s.pick("snd_kind").checked_sub(1).and_then(|i| Instrument::ALL.get(i)).map(|i| i.0),
        bpm: match s.pick("snd_bpm") {
            1 => Some((bpm - 0.5, bpm + 0.5)),
            2 => Some((bpm * 0.9, bpm * 1.1)),
            3 => Some((from.min(to), from.max(to))),
            _ => None,
        },
        root: s.pick("snd_root").checked_sub(1).map(|r| r as u8),
        minor: [None, Some(false), Some(true)][s.pick("snd_scale").min(2)],
        sort: match s.pick("snd_sort") {
            1 => Sort::Newest,
            2 => Sort::Shortest,
            3 => Sort::Longest,
            4 => Sort::Random(crate::loop_starter_ui::seed()),
            _ => Sort::Name,
        },
    }
}

pub fn accept(app: &mut App, s: &Sheet) {
    let q = query(s, app.state.tempo() as f32);
    listen(app, Want::Query(q));
}

/// The row menu's Find similar sounds.
pub fn similar(app: &mut App, path: &str) {
    listen(app, Want::Similar(path.into()));
}

/// Every sound in `roots`.
fn files(roots: &[PathBuf]) -> Vec<PathBuf> {
    let name = |p: &Path| p.file_name().is_some_and(|n| crate::browser_index::is_audio_file(&n.to_string_lossy()));
    let mut v: Vec<PathBuf> = crate::browser_index::build(roots).entries.into_iter().filter(|e| !e.dir && name(&e.path)).map(|e| e.path).collect();
    v.sort_unstable();
    v.dedup();
    v.truncate(sounds::MOST);
    v
}

/// Listens to the folders the browser shows, then goes on with `want` (`heard`).
pub fn listen(app: &mut App, want: Want) {
    if app.state.session.zipping.is_some() {
        return;
    }
    let roots = crate::browser::index_roots(&app.state);
    if roots.is_empty() {
        return app.tell(Kind::Info, "Find sounds", spans(&["There are no folders to look in yet. Drop a folder of sounds on the browser first."]));
    }
    app.state.sounds_for = Some(want);
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    crate::zipped_ui::run(app, crate::zipped::Job::Sounds, Path::new("sounds"), Some(stop), move |done, total| {
        let files = files(&roots);
        total.store(files.len() as u64, Ordering::Relaxed);
        let all = sounds::listen_all(&files, done, &flag);
        if flag.load(Ordering::Relaxed) { Err(crate::export::CANCELLED.into()) } else { Ok(crate::zipped::Done::Sounds(all)) }
    });
}

/// The folders were listened to.
pub fn heard(app: &mut App, all: &[Arc<Sound>]) {
    let Some(want) = app.state.sounds_for.take() else { return };
    let found = match &want {
        Want::Query(q) => sounds::find(q, all),
        Want::Similar(p) => match sounds::sound(p) {
            Some(s) => sounds::similar(&s, all, ALIKE),
            None => {
                app.state.message = Some("This file could not be read as a sound".into());
                return;
            }
        },
        Want::Genre(start) => return crate::loop_starter_ui::begin(app, start, all, &mut Rng(crate::loop_starter_ui::seed())),
        Want::Swap(p) => return crate::loop_starter_ui::swap(app, p, all),
    };
    let s = &mut app.state;
    s.message = Some(match found.len() {
        0 => "No sounds found".into(),
        1 => "1 sound found".into(),
        n => format!("{n} sounds found"),
    });
    if !found.is_empty() {
        s.browser_found = Some(Found { paths: found.iter().map(|f| f.path.to_string_lossy().into_owned()).collect() });
        s.browser_search.clear();
        s.browser_scroll = 0.0;
        s.raise(crate::app::Win::Browser);
        s.show_browser = true;
    }
    app.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The library's sounds named, in a folder the browser shows.
    pub(crate) fn sounds(dir: &Path, loops: &[&str], shots: &[&str]) {
        for l in os_library::LOOPS.iter().filter(|l| loops.contains(&l.name)) {
            let d = dir.join(l.folder);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{}.wav", l.title())), os_library::wav(&l.render(), os_library::Tags { beats: Some((l.beats(), l.bpm as f32)) })).unwrap();
        }
        for s in os_library::SHOTS.iter().filter(|s| shots.contains(&s.name)) {
            let d = dir.join(s.folder);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(format!("{}.wav", s.name)), os_library::wav(&os_library::render(s), os_library::Tags { beats: None })).unwrap();
        }
    }

    fn all(dir: &Path) -> Vec<Arc<Sound>> {
        sounds::listen_all(&files(&[dir.to_path_buf()]), &Default::default(), &AtomicBool::new(false))
    }

    #[test]
    fn a_search_lists_what_it_found_until_all_files_are_back() {
        let dir = tempfile::tempdir().unwrap();
        sounds(dir.path(), &["House Classic", "Techno Drive"], &["Kick House", "Kick Punch", "Hat Closed"]);
        let all = all(dir.path());
        assert_eq!(all.len(), 5);
        let mut app = App::new(None);
        open(&mut app);
        let sheet = app.sheet().unwrap();
        sheet.set_pick("snd_type", 1);
        sheet.set_pick("snd_bpm", 3);
        sheet.set_num("snd_from", 126.0);
        sheet.set_num("snd_to", 120.0);
        let q = query(sheet, 140.0);
        app.state.sounds_for = Some(Want::Query(q));
        heard(&mut app, &all);
        let labels = |app: &App| view::rows(&app.state).into_iter().map(|r| r.label).collect::<Vec<_>>();
        assert_eq!(labels(&app), ["House Classic 124"]);
        let kick = all.iter().find(|s| s.name == "Kick House").unwrap().path.clone();
        app.state.sounds_for = Some(Want::Similar(kick));
        heard(&mut app, &all);
        assert_eq!(labels(&app)[0], "Kick Punch");
        app.browser_cmd(crate::browser::BCmd::AllFiles);
        assert!(app.state.browser_found.is_none());
    }

    #[test]
    fn loop_starter_begins_from_a_genre_and_writes_steps() {
        let dir = tempfile::tempdir().unwrap();
        sounds(dir.path(), &["House Classic", "Techno Drive", "Bass House Offbeat", "Chords House Piano", "Tops House Shaker", "Trap Bounce"], &["Kick House", "Snare House", "Hat House", "Open Hat House", "Kick Trap"]);
        let all = all(dir.path());
        let mut app = App::new(None);
        crate::loop_starter_ui::open(&mut app);
        let start = crate::loop_starter_ui::Start { genre: 0, tempo: true, root: Some(9) };
        crate::loop_starter_ui::begin(&mut app, &start, &all, &mut Rng(5));
        let names = crate::loop_starter_ui::names(&app);
        assert_eq!(names.len(), 8, "{names:?}");
        assert!(names[0].starts_with("House Classic") && names.iter().any(|n| n == "Snare House"), "{names:?}");
        app.dialog_key(&crate::keys::Key::Named(crate::keys::NamedKey::Enter), false, false);
        assert_eq!(app.state.tempo(), 124.0);
        let p = &app.state.session.project;
        let pattern = p.patterns.iter().find(|p| p.name.as_deref() == Some("Loop Starter pattern")).unwrap();
        let snare = p.channels.iter().find(|c| c.name.as_deref() == Some("Snare House")).unwrap().index;
        let steps: Vec<u32> = pattern.notes.iter().filter(|n| n.channel == snare).map(|n| n.position * 4 / u32::from(p.ppq)).collect();
        assert!([4, 12, 20, 28].iter().all(|k| steps.contains(k)), "claps on two and four: {steps:?}");
    }
}
