// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Loop Starter's local draft and its single Arranger edit.

use std::{collections::BTreeSet, path::Path, sync::Arc};

use os_session::loop_starter::{self as loops, genre::{self, GENRES}, Layout, Plan, Settings, Source};
use os_session::{perform::Rng, sounds::Sound};

use crate::{app::{App, Win}, dialog::{self, Body, Field, Kind, Then}, project_forms};

pub const TITLE: &str = "Loop Starter";

#[derive(Debug, Clone, PartialEq)]
pub struct Draft {
    pub(crate) sources: Vec<Source>,
    pub(crate) selected: Option<usize>,
    pub(crate) fallback: Field,
    pub(crate) focus: bool,
    pub(crate) layout: Layout,
    pub(crate) status: Option<String>,
    pub(crate) auditioning: bool,
    pub(crate) target_root: Option<u8>,
    pub(crate) tempo: Option<f64>,
    pub(crate) locked: BTreeSet<String>,
    /// The genre the draft began from (`genre::GENRES`), whose steps Generate steps draws.
    pub(crate) genre: usize,
}

/// Start from a genre: which, whether its tempo is taken, and the key the loops go to.
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    pub genre: usize,
    pub tempo: bool,
    pub root: Option<u8>,
}

impl Draft {
    pub(crate) fn fallback(&self) -> Result<f64, &'static str> {
        if self.sources.is_empty() {
            return Err("Add at least one local sound");
        }
        if self.sources.iter().all(|source| source.one_shot || source.quarters.is_some()) {
            return Ok(4.0);
        }
        self.fallback.text.trim().parse::<f64>().ok().filter(|v| (0.25..=128.0).contains(v))
            .ok_or("Enter 0.25–128 quarter notes for untagged loops")
    }

    fn settings(&self, fallback_quarters: f64) -> Settings {
        Settings { fallback_quarters, layout: self.layout, target_root: self.target_root, tempo: self.tempo }
    }

    pub(crate) fn selected_tempo(&self, project: &os_model::Project) -> Option<f64> {
        self.selected.and_then(|index| self.sources.get(index))?.tempo(project)
    }

    pub(crate) fn remove(&mut self) {
        if let Some(index) = self.selected {
            self.locked.remove(self.sources.remove(index).path());
            self.selected = self.sources.len().checked_sub(1).map(|last| index.min(last));
            self.status = None;
        }
    }

    pub(crate) fn toggle_lock(&mut self) {
        let Some(source) = self.selected.and_then(|index| self.sources.get(index)) else { return };
        if !self.locked.remove(source.path()) {
            self.locked.insert(source.path().to_owned());
        }
    }

    pub(crate) fn toggle_one_shot(&mut self) {
        if let Some(source) = self.selected.and_then(|index| self.sources.get_mut(index)) {
            source.one_shot = !source.one_shot;
        }
    }

    fn add(&mut self, result: Result<Source, String>) {
        self.status = match result {
            Err(problem) => Some(problem),
            Ok(source) if self.sources.iter().any(|old| old.same_file(&source)) => Some(format!("{} is already in the draft", source.name)),
            Ok(_) if self.sources.len() == loops::MAX_LOOPS => Some(format!("This draft holds up to {} sounds", loops::MAX_LOOPS)),
            Ok(source) => {
                self.selected = Some(self.sources.len());
                self.sources.push(source);
                None
            }
        };
    }
}

pub fn open(app: &mut App) {
    let s = &app.state;
    let mut fallback = Field::default();
    fallback.set(&loops::default_quarters(&s.session).to_string());
    let mut draft = Draft {
        sources: Vec::new(), selected: None, fallback, focus: false, layout: s.rack.loop_starter_layout,
        status: None, auditioning: false, target_root: None, tempo: None, locked: BTreeSet::new(), genre: 0,
    };
    for path in s.rack.sel.iter().filter_map(|&i| s.session.project.channels.get(i).and_then(|c| c.sample_path.as_deref())) {
        draft.add(Source::open(&s.session, path));
    }
    app.show_form(Body::Project(project_forms::Form::LoopStarter(draft)));
}

pub fn draft_top(app: &App) -> bool {
    matches!(app.state.dialogs.last().map(|modal| &modal.body), Some(Body::Project(project_forms::Form::LoopStarter(_))))
}

fn draft_mut(app: &mut App) -> Option<&mut Draft> {
    match &mut app.state.dialogs.last_mut()?.body {
        Body::Project(project_forms::Form::LoopStarter(draft)) => Some(draft),
        _ => None,
    }
}

pub fn stop(app: &mut App) {
    if draft_mut(app).is_some_and(|draft| std::mem::take(&mut draft.auditioning)) {
        app.state.session.transport.stop_preview();
    }
}

pub fn audition(app: &mut App) {
    let Some((source, settings)) = draft_mut(app).and_then(|draft| {
        let source = draft.sources.get(draft.selected?)?.clone();
        let fallback = draft.fallback.text.trim().parse::<f64>().unwrap_or(f64::NAN);
        Some((source, draft.settings(fallback)))
    }) else { return };
    stop(app);
    match loops::audition(&app.state.session, &source, settings) {
        Ok(project) => {
            app.state.browser_play = None;
            app.state.session.transport.preview_song(project);
            if let Some(draft) = draft_mut(app) {
                draft.auditioning = true;
                draft.status = None;
            }
        }
        Err(problem) => {
            if let Some(draft) = draft_mut(app) {
                draft.status = Some(problem);
            }
        }
    }
}

pub fn use_selected_tempo(app: &mut App) {
    let Some(Body::Project(project_forms::Form::LoopStarter(draft))) = app.state.dialogs.last().map(|modal| &modal.body) else { return };
    let tempo = draft.selected_tempo(&app.state.session.project);
    if let Some(draft) = draft_mut(app) {
        draft.tempo = tempo;
    }
    stop(app);
}

pub fn shuffle(app: &mut App, selection_only: bool) {
    stop(app);
    let s = &mut app.state;
    let Some(Body::Project(project_forms::Form::LoopStarter(draft))) = s.dialogs.last_mut().map(|modal| &mut modal.body) else { return };
    let count = shuffle_draft(&s.session, draft, selection_only, &mut os_session::perform::Rng(seed()));
    draft.status = Some(match count {
        0 => "No alternatives in the source folders".into(),
        1 => "Replaced 1 sound".into(),
        n => format!("Replaced {n} sounds"),
    });
}

/// Alternatives come from a source's immediate folder. A tagged slot keeps its musical length.
fn alternative(s: &crate::session::Session, source: &Source, used: &BTreeSet<String>, rng: &mut os_session::perform::Rng) -> Option<Source> {
    let entries = std::fs::read_dir(Path::new(source.path()).parent()?).ok()?;
    let mut alternatives: Vec<_> = entries.filter_map(Result::ok).filter_map(|entry| {
        let path = entry.path();
        let name = path.file_name()?.to_str()?;
        if !crate::browser_index::is_audio_file(name) || !path.is_file() {
            return None;
        }
        let path = path.into_os_string().into_string().ok()?;
        (!used.contains(&path)).then_some(path)
    }).collect();
    alternatives.sort_unstable();
    let start = rng.below(alternatives.len());
    let mut new = alternatives.iter().cycle().skip(start).take(alternatives.len()).find_map(|path| {
        let tagged = os_engine::sample::wav_tags(Path::new(path)).beats;
        if (source.one_shot && tagged.is_some()) || (!source.one_shot && source.quarters.is_some() && tagged != source.quarters) {
            return None;
        }
        Source::open(s, path).ok().filter(|new| !used.contains(new.path()))
    })?;
    new.one_shot = source.one_shot;
    new.steps = source.steps.clone();
    Some(new)
}

fn shuffle_draft(s: &crate::session::Session, draft: &mut Draft, selection_only: bool, rng: &mut os_session::perform::Rng) -> usize {
    let mut used: BTreeSet<_> = draft.sources.iter().map(|source| source.path().to_owned()).collect();
    let mut count = 0;
    for (i, source) in draft.sources.iter_mut().enumerate() {
        if draft.locked.contains(source.path()) || (selection_only && draft.selected != Some(i)) {
            continue;
        }
        if let Some(new) = alternative(s, source, &used, rng) {
            used.insert(new.path().into());
            *source = new;
            count += 1;
        }
    }
    count
}

/// Another loop of the same length in place of the one that rack row `row` plays, as one undo step. Returns its name.
pub(crate) fn reroll(app: &mut App, row: usize) -> Result<String, String> {
    use crate::control::Command;
    crate::mixer::track_ids(&mut app.state);
    let s = &app.state.session;
    let ch = s.project.channels.get(row).ok_or("There is no such channel")?;
    let path = ch.sample_path.as_deref().filter(|_| ch.kind == os_model::ChannelKind::AudioClip);
    let source = path.and_then(|p| Source::open(s, p).ok()).filter(|source| source.quarters.is_some());
    let source = source.ok_or("The channel is not a Loop Starter loop")?;
    let used: BTreeSet<_> = s.project.channels.iter().filter_map(|c| c.sample_path.clone()).chain([source.path().to_owned()]).collect();
    let mut rng = os_session::perform::Rng(seed());
    let new = alternative(s, &source, &used, &mut rng).ok_or("There is no other loop of this length in its folder")?;
    let channel = ch.id.0;
    let mut named = Command::set_channel(channel);
    if let Command::SetChannel { name, .. } = &mut named {
        *name = Some(new.name.clone());
    }
    let commands = vec![Command::RelinkSample { channel, path: new.path().into() }, named];
    crate::control_ui::command(&mut app.state, "Reroll loop", None, commands)?;
    Ok(new.name)
}

pub(crate) fn seed() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_nanos() as u64).max(1)
}

/// Start from genre...: which one, over the draft.
pub fn genre_open(app: &mut App) {
    use crate::sheet::{Purpose, Row, Sheet};
    stop(app);
    let Some(genre) = draft_mut(app).map(|d| d.genre) else { return };
    let keys = ["As the loops are", "Random"].into_iter().chain(os_model::NOTE_NAMES);
    let rows = vec![
        Row::choice("loop_genre", "Genre", "Sets the loops, the drum sounds and their steps", GENRES.iter().map(|g| g.name), genre),
        Row::check("loop_tempo", "Use its tempo", "The project goes to the genre's usual tempo; else the loops are stretched to the project's", true),
        Row::choice("loop_key", "Key", "Loops whose key is known are moved to this root", keys, 0),
    ];
    let mut sheet = Sheet::single("Start from genre", Purpose::LoopGenre, rows);
    sheet.accept = "Start";
    app.open_sheet(sheet);
}

pub fn genre_accept(app: &mut App, s: &crate::sheet::Sheet) {
    let root = match s.pick("loop_key") {
        0 => None,
        1 => Some(os_session::perform::Rng(seed()).below(12) as u8),
        n => Some((n - 2) as u8),
    };
    let start = Start { genre: s.pick("loop_genre").min(GENRES.len() - 1), tempo: s.check("loop_tempo"), root };
    crate::sounds_ui::listen(app, crate::sounds_ui::Want::Genre(start));
}

/// The sounds are known: the draft is filled for the genre. Locked sounds stay.
pub(crate) fn begin(app: &mut App, start: &Start, all: &[Arc<Sound>], rng: &mut Rng) {
    let genre = &GENRES[start.genre];
    let Some(kept) = draft_mut(app).map(|d| d.sources.iter().filter(|s| d.locked.contains(s.path())).cloned().collect::<Vec<_>>()) else { return };
    let keep: Vec<_> = kept.iter().map(|s| std::path::PathBuf::from(s.path())).collect();
    let mut sources = kept;
    for (path, part) in genre::pick(genre, all, &keep, rng) {
        if sources.len() == loops::MAX_LOOPS {
            break;
        }
        let Some(mut source) = path.to_str().and_then(|p| Source::open(&app.state.session, p).ok()) else { continue };
        let sound = all.iter().find(|s| s.path == path);
        if !sound.is_some_and(|s| s.is_loop) {
            source.one_shot = true;
            source.steps = Some(genre.steps(part, rng));
        }
        sources.push(source);
    }
    // A file rarely says its loop's key in a tag; its name does.
    for source in sources.iter_mut().filter(|s| !s.one_shot) {
        source.root = os_session::sounds::key_in(&source.name).map(|k| k.0).or(source.root);
    }
    let project = app.state.session.project.tick_tempo(1.0);
    let Some(draft) = draft_mut(app) else { return };
    draft.status = sources.is_empty().then(|| "No sounds suit this genre".into());
    if !sources.is_empty() {
        draft.selected = Some(0);
        draft.sources = sources;
        draft.genre = start.genre;
        draft.target_root = start.root;
        draft.tempo = start.tempo.then_some(genre.tempo / project);
    }
    app.invalidate();
}

/// Generate steps: new ones for every one-shot that is not locked.
pub fn generate_steps(app: &mut App) {
    stop(app);
    let mut rng = Rng(seed());
    let Some(draft) = draft_mut(app) else { return };
    let genre = &GENRES[draft.genre];
    let mut count = 0;
    for source in draft.sources.iter_mut().filter(|s| s.one_shot && !draft.locked.contains(s.path())) {
        source.steps = Some(genre.steps(genre::part_of(source), &mut rng));
        count += 1;
    }
    draft.status = Some(match count {
        0 => "There are no one-shots to write steps for".into(),
        _ => format!("New steps in the style of {}", genre.name),
    });
}

/// Find similar: the selected sound gives way to one like it.
pub fn similar(app: &mut App) {
    stop(app);
    let Some(path) = draft_mut(app).and_then(|d| Some(d.sources.get(d.selected?)?.path().to_owned())) else { return };
    crate::sounds_ui::listen(app, crate::sounds_ui::Want::Swap(path.into()));
}

/// The sounds are known: `path` in the draft gives way to one of the few most like it.
pub(crate) fn swap(app: &mut App, path: &Path, all: &[Arc<Sound>]) {
    let used: BTreeSet<_> = draft_mut(app).into_iter().flat_map(|d| &d.sources).map(|s| s.path().to_owned()).collect();
    let near = os_session::sounds::sound(path).map(|s| os_session::sounds::similar(&s, all, 5 + used.len())).unwrap_or_default();
    let own = os_session::sounds::sound(path).is_some_and(|s| s.is_loop);
    let near: Vec<_> = near.into_iter().filter(|s| s.is_loop == own && !used.contains(&*s.path.to_string_lossy())).take(5).collect();
    let new = near.get(Rng(seed()).below(near.len())).and_then(|s| Source::open(&app.state.session, s.path.to_str()?).ok());
    let Some(draft) = draft_mut(app) else { return };
    draft.status = Some(match (new, draft.sources.iter_mut().find(|s| Path::new(s.path()) == path)) {
        (Some(mut new), Some(old)) => {
            new.one_shot = old.one_shot;
            new.steps = old.steps.take();
            new.root = os_session::sounds::key_in(&new.name).map(|k| k.0).or(new.root);
            let text = format!("{} in place of {}", new.name, old.name);
            *old = new;
            text
        }
        _ => "There is no other sound like it".into(),
    });
    app.invalidate();
}

#[cfg(test)]
pub(crate) fn names(app: &App) -> Vec<String> {
    match app.state.dialogs.last().map(|modal| &modal.body) {
        Some(Body::Project(project_forms::Form::LoopStarter(d))) => d.sources.iter().map(|s| s.name.clone()).collect(),
        _ => Vec::new(),
    }
}

pub fn choose_audio(app: &mut App) {
    stop(app);
    let dir = app.state.session.path.as_deref().and_then(Path::parent);
    let dlg = crate::filedlg::FileDlg::new(crate::filedlg::Mode::Open, "Add local sound", "audio", Then::LoopStarterSample)
        .filter("Audio", &["wav", "flac", "mp3", "ogg", "aif", "aiff", "m4a", "wv", "rx2", "rex", "rcy", "ds"])
        .start(dir);
    app.file_dialog(dlg);
}

pub fn add_path(app: &mut App, path: &Path) {
    if !draft_top(app) {
        return;
    }
    stop(app);
    let source = path.to_str().ok_or_else(|| "The audio path needs to be valid Unicode".to_string())
        .and_then(|path| Source::open(&app.state.session, path));
    if let Some(draft) = draft_mut(app) {
        draft.add(source);
    }
    app.invalidate();
}

pub fn send(app: &mut App, draft: Draft) {
    let planned = draft.fallback().map_err(str::to_owned)
        .and_then(|quarters| Plan::prepare(&app.state.session, &draft.sources, draft.settings(quarters)));
    match planned {
        Ok(plan) => {
            app.finish_rack_graph();
            crate::piano_dlg::cancel_tool(&mut app.state);
            let (loops, one_shots) = crate::control_ui::edit_app(app, loops::STEP, crate::control::command::Region::Project, |app| {
                plan.apply(&mut app.state.session)
            });
            app.state.rack.loop_starter_layout = draft.layout;
            app.state.raise(Win::Playlist);
            let clips = if loops == 1 { "1 loop".into() } else { format!("{loops} loops") };
            let shots = if one_shots == 1 { "1 one-shot".into() } else { format!("{one_shots} one-shots") };
            let sent = match (loops, one_shots) {
                (0, _) => shots,
                (_, 0) => clips,
                _ => format!("{clips} and {shots}"),
            };
            app.state.message = Some(format!("Sent {sent} to the Arranger"));
        }
        Err(problem) => {
            app.show_form(Body::Project(project_forms::Form::LoopStarter(draft)));
            app.tell(Kind::Warning, TITLE, dialog::spans(&[&problem]));
        }
    }
    app.invalidate();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{keys::{Key, NamedKey}, rack::RCmd};

    #[test]
    fn local_loop_starter_cancels_and_sends_one_undoable_group() {
        let dir = std::env::temp_dir().join(format!("lemon-app-loop-starter-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("First.wav");
        let b = dir.join("Second.wav");
        let c = dir.join("Third.wav");
        let tone: Vec<_> = (0..4800).flat_map(|i| [(i as f32 * 0.07).sin() * 0.2; 2]).collect();
        for path in [&a, &b, &c] {
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(path).unwrap(), 48000, &tone).unwrap();
        }
        let mut app = App::new(None);
        let s = &mut app.state.session;
        s.project.get_mut().channels[0].sample_path = Some(a.to_str().unwrap().into());
        let before = s.project.clone();
        let history = s.history.done;
        let open = |app: &mut App| crate::rack::run(app, RCmd::LoopStarter);
        let key = |app: &mut App, key| app.dialog_key(&Key::Named(key), false, false);

        open(&mut app);
        app.dialog_drop(b.clone());
        let Some(Body::Project(project_forms::Form::LoopStarter(draft))) = app.state.dialogs.last().map(|d| &d.body) else {
            panic!("expected a local loop draft");
        };
        assert_eq!(draft.sources.iter().map(|source| source.name.as_str()).collect::<Vec<_>>(), ["First", "Second"]);
        key(&mut app, NamedKey::Space);
        assert!(draft_mut(&mut app).unwrap().auditioning);
        app.form_click(crate::project_forms::FHit::Tile(0));
        assert!(!draft_mut(&mut app).unwrap().auditioning);
        app.form_click(crate::project_forms::FHit::Check(5));
        app.form_click(crate::project_forms::FHit::Check(7));
        assert_eq!(draft_mut(&mut app).unwrap().sources[0].name, "First");
        app.form_click(crate::project_forms::FHit::Check(6));
        let names: Vec<_> = draft_mut(&mut app).unwrap().sources.iter().map(|source| source.name.as_str()).collect();
        assert_eq!(names, ["First", "Third"]);
        key(&mut app, NamedKey::Space);
        key(&mut app, NamedKey::Escape);
        assert!(!app.modal_open());
        assert_eq!(app.state.session.project, before);
        assert_eq!(app.state.session.history.done, history);

        crate::rack::run(&mut app, RCmd::LoopStarterLayout(Layout::Group));
        open(&mut app);
        app.dialog_done(Then::LoopStarterSample, dialog::Reply::File(Some(b)));
        app.form_click(crate::project_forms::FHit::Check(8));
        key(&mut app, NamedKey::Enter);
        assert!(!app.modal_open());
        let s = &app.state.session;
        let arr = s.project.arrangement().unwrap();
        assert_eq!(s.history.done, history + 1);
        assert_eq!(arr.clips.len(), 2);
        let os_model::ClipSource::Pattern(pattern) = arr.clips[1].source else { panic!("expected the editable one-shot pattern") };
        assert_eq!(s.project.pattern(pattern).unwrap().notes.len(), 4);
        assert_eq!((arr.tracks[0].grouped, arr.tracks[1].grouped), (false, true));
        assert!(arr.clips.iter().all(|clip| clip.position == 0 && clip.length == 384));
        assert_eq!(s.project.channels.len(), before.channels.len() + 2);
        assert_eq!(crate::history_ui::undo(&mut app.state).as_deref(), Some(loops::STEP));
        assert_eq!(app.state.session.project.channels.len(), before.channels.len());
        assert!(crate::playlist::clips(&app.state.session).is_empty());
        assert_eq!(crate::history_ui::redo(&mut app.state).as_deref(), Some(loops::STEP));
        assert_eq!(crate::playlist::clips(&app.state.session).len(), 2);
        drop(app);
        crate::plugins::sweep_retired();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
