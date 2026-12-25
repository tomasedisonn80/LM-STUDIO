// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! An audio clip's Extract stems from sample...: its whole sample taken apart by the trained model (`os_stems`) in the
//! background, and each chosen stem put on a playlist track of its own under the clip, as a copy of the clip on a copy
//! of its channel, so that trims, stretching and fades carry over. The options are those the manual lists
//! (playlist_stemseparation.htm). Each of the two models is downloaded the first time.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

use os_model::ClipSource;
use os_stems::{Cancel, Kind as Parts, Model, Stem, weights};

use crate::app::App;
use crate::dialog::{Body, Kind, spans};
use crate::edit::playlist as pl;
use crate::project_forms;

pub const TITLE: &str = "Extract stems from sample";
const STEP: &str = "Extract stems";

/// What happens to the clip the stems come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    MuteClip,
    MuteTrack,
    Nothing,
}

impl After {
    pub const ALL: [(After, &'static str); 3] = [(After::MuteClip, "Mute source clip"), (After::MuteTrack, "Mute source track"), (After::Nothing, "Do nothing")];
}

#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    clip: u32,
    pub(crate) parts: Parts,
    /// Which of [`Parts::Six`]'s stems to put in the playlist.
    pub(crate) stems: [bool; 6],
    pub(crate) after: After,
    pub(crate) group: bool,
    pub(crate) mixers: bool,
    pub(crate) limit: bool,
    /// The model is not here yet: the form says what it will download.
    pub(crate) download: bool,
}

pub(crate) const PARTS: [Parts; 2] = [Parts::Four, Parts::Six];

impl Form {
    pub(crate) fn check(&mut self, i: u8) {
        match i {
            0..=5 => self.stems[usize::from(i)] ^= true,
            6 => self.group ^= true,
            7 => self.mixers ^= true,
            8 => self.limit ^= true,
            _ => {}
        }
    }

    pub(crate) fn split(&mut self, parts: Parts) {
        self.parts = parts;
        self.download = needs_download(parts);
    }

    /// The stems to choose from: each one's place in `stems`.
    pub(crate) fn choices(&self) -> impl Iterator<Item = (usize, Stem)> {
        let parts = self.parts;
        Parts::Six.stems().iter().copied().enumerate().filter(move |(_, stem)| parts.stems().contains(stem))
    }

    fn wanted(&self) -> Vec<Stem> {
        self.choices().filter(|&(i, _)| self.stems[i]).map(|(_, stem)| stem).collect()
    }

    pub(crate) fn problem(&self) -> Option<&'static str> {
        self.wanted().is_empty().then_some("Choose at least one stem.")
    }
}

enum Done {
    /// The stems' files, in order.
    Made(Vec<(Stem, PathBuf)>),
    Cancelled,
    Failed(String),
}

/// A separation at work.
pub(crate) struct Pending {
    form: Form,
    /// The clip's channel, to tell whether the clip still plays the same sample at the end.
    sample: String,
    cancel: Cancel,
    progress: Arc<Progress>,
    rx: mpsc::Receiver<Done>,
}

/// What the worker is doing: downloading (below 1000 thousandths) or separating (1000 on).
#[derive(Default)]
struct Progress(AtomicU32);

impl Progress {
    fn set(&self, separating: bool, share: f32) {
        let v = u32::from(separating) * 1000 + (share.clamp(0.0, 0.999) * 1000.0) as u32;
        if self.0.swap(v, Ordering::Relaxed) / 10 != v / 10 {
            crate::wake_ui();
        }
    }
}

/// Where a model's files are kept.
fn model_dir(parts: Parts) -> Option<PathBuf> {
    let (chosen, name) = match parts {
        Parts::Four => ("OPENSTUDIO_STEM_MODEL", "umxhq"),
        Parts::Six => ("OPENSTUDIO_STEM_MODEL_6", "mega53"),
    };
    std::env::var_os(chosen).map(PathBuf::from).or_else(|| Some(os_paths::user_dir()?.join("Models").join(name)))
}

fn needs_download(parts: Parts) -> bool {
    model_dir(parts).is_none_or(|dir| !weights::missing(parts, &dir).is_empty())
}

fn sample_of(app: &App, clip: u32) -> Option<(usize, u16, String)> {
    let s = &app.state.session;
    let i = pl::clips(s).iter().position(|c| c.id.0 == clip)?;
    let ClipSource::Channel(ch) = pl::clips(s)[i].source else { return None };
    Some((i, ch, s.project.channel(ch)?.sample_path.clone().filter(|p| !p.is_empty())?))
}

pub fn open(app: &mut App, clip: usize) {
    if app.stems.is_some() {
        app.say("Finishing the current stem extraction".into());
        return;
    }
    crate::playlist::clip_ids(&mut app.state);
    let Some(clip) = pl::clips(&app.state.session).get(clip).map(|c| c.id.0) else { return };
    if sample_of(app, clip).is_none() {
        return;
    }
    let parts = Parts::Four;
    let download = needs_download(parts);
    let form = Form { clip, parts, stems: [true; 6], after: After::MuteClip, group: true, mixers: false, limit: false, download };
    app.show_form(Body::Project(project_forms::Form::Stems(form)));
}

/// TOOLS > Remix a song...: `song` goes on the arranger's first empty track, and its stems are asked for.
pub fn remix(app: &mut App, song: &Path) {
    let s = &mut app.state;
    let track = (0..).find(|t| !pl::clips(&s.session).iter().any(|c| c.track == *t)).unwrap_or(0);
    let Some(clip) = crate::playlist::add_audio_clip(s, &song.to_string_lossy(), track, 0) else {
        return app.tell(Kind::Warning, "Remix a song", spans(&["The file could not be read as audio"]));
    };
    s.set_song_mode(true);
    s.raise(crate::app::Win::Playlist);
    open(app, clip);
}

pub(crate) fn start(app: &mut App, form: Form) {
    let Some((_, _, sample)) = sample_of(app, form.clip) else {
        app.tell(Kind::Warning, TITLE, spans(&["The clip was removed"]));
        return;
    };
    let Some(models) = model_dir(form.parts) else {
        app.tell(Kind::Warning, TITLE, spans(&["There is no user folder to keep the separation model in"]));
        return;
    };
    let file = PathBuf::from(crate::plugins::resolve_sample(&app.state.session.settings, &sample));
    let out = crate::playlist::render_dir(&app.state).join("Stems");
    let (cancel, progress) = (Cancel::default(), Arc::new(Progress::default()));
    let (tx, rx) = mpsc::channel();
    let (stop, told, stems) = (cancel.clone(), progress.clone(), form.wanted());
    let parts = form.parts;
    let cores = std::thread::available_parallelism().map_or(2, usize::from);
    let threads = if form.limit { 1 } else { (cores - 1).clamp(1, if parts == Parts::Six { 16 } else { 4 }) };
    let worker = std::thread::Builder::new().name("stems".into()).spawn(move || {
        let done = match make(&file, parts, &models, &out, &stems, threads, &stop, &told) {
            _ if stop.is_set() => Done::Cancelled,
            Ok(files) => Done::Made(files),
            Err(e) => Done::Failed(e),
        };
        let _ = tx.send(done);
        crate::wake_ui();
    });
    if let Err(e) = worker {
        app.tell(Kind::Warning, TITLE, spans(&[&e.to_string()]));
        return;
    }
    app.stems = Some(Pending { form, sample, cancel, progress, rx });
    app.show_form(Body::Project(project_forms::Form::StemsProgress(0)));
}

#[expect(clippy::too_many_arguments)]
fn make(file: &Path, parts: Parts, models: &Path, out: &Path, wanted: &[Stem], threads: usize, cancel: &Cancel, progress: &Progress) -> Result<Vec<(Stem, PathBuf)>, String> {
    let sample = os_engine::sample::load_shared(file).map_err(|e| format!("Could not read {}: {e}", file.display()))?;
    if sample.frames() == 0 {
        return Err("The sample is empty".into());
    }
    download(parts, models, cancel, progress)?;
    progress.set(true, 0.0);
    let model = Model::load(parts, models).map_err(|e| format!("The separation model could not be read: {e}"))?;
    let (left, right) = sample.to_stereo_f32();
    let Some(stems) = model.separate(&left, &right, sample.rate, threads, cancel, &|v| progress.set(true, v)) else { return Ok(Vec::new()) };
    std::fs::create_dir_all(out).map_err(|e| e.to_string())?;
    let base = file.file_stem().map_or_else(|| "Sample".into(), |n| n.to_string_lossy().into_owned());
    // One number for the whole set.
    let path = |stem: Stem, k: usize| out.join(if k == 1 { format!("{base} - {}.wav", stem.name()) } else { format!("{base} - {} {k}.wav", stem.name()) });
    let k = (1..).find(|&k| parts.stems().iter().all(|&s| !path(s, k).exists())).expect("unbounded");
    let mut files = Vec::new();
    for (stem, [l, r]) in parts.stems().iter().copied().zip(stems).filter(|(s, _)| wanted.contains(s)) {
        let audio: Vec<f32> = l.iter().zip(&r).flat_map(|(&l, &r)| [l, r]).collect();
        let path = path(stem, k);
        std::fs::File::create(&path)
            .and_then(|f| os_engine::wav::write_f32_stereo(&mut std::io::BufWriter::new(f), sample.rate, &audio))
            .map_err(|e| format!("Could not write {}: {e}", path.display()))?;
        files.push((stem, path));
    }
    Ok(files)
}

/// Fetches the model's files that are not in `dir`.
fn download(parts: Parts, dir: &Path, cancel: &Cancel, progress: &Progress) -> Result<(), String> {
    let missing = weights::missing(parts, dir);
    let total: u64 = missing.iter().map(|f| f.size).sum();
    let mut before = 0;
    for f in &missing {
        let failed = |e: String| format!("The separation model could not be downloaded: {e}");
        let mut request = crate::suno_mcp::web_agent(f.url, 600, 3).map_err(failed)?.get(f.url);
        if let Some(start) = f.start {
            request = request.header("Range", format!("bytes={start}-{}", start + f.size - 1));
        }
        let mut response = request.call().map_err(|e| failed(e.to_string()))?;
        if f.start.is_some() && response.status().as_u16() != 206 {
            return Err(failed("the server does not send parts of files".into()));
        }
        let mut body = response.body_mut().as_reader().take(f.size + 1);
        let mut bytes = Vec::with_capacity(f.size as usize);
        let mut part = vec![0u8; 1 << 16];
        loop {
            if cancel.is_set() {
                return Ok(());
            }
            let n = body.read(&mut part).map_err(|e| failed(e.to_string()))?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&part[..n]);
            progress.set(false, (before + bytes.len() as u64) as f32 / total as f32);
        }
        weights::install(dir, f, &bytes).map_err(|e| failed(e.to_string()))?;
        before += f.size;
    }
    Ok(())
}

fn close_progress(app: &mut App) {
    let before = app.state.dialogs.len();
    app.state.dialogs.retain(|modal| !matches!(modal.body, Body::Project(project_forms::Form::StemsProgress(_))));
    if app.state.dialogs.len() != before {
        app.modal_changed();
    }
}

pub(crate) fn cancel(app: &mut App, report: bool) {
    if let Some(pending) = app.stems.take() {
        pending.cancel.set();
        close_progress(app);
        if report {
            app.say("Stem extraction cancelled".into());
        }
    }
}

pub(crate) fn tick(app: &mut App) {
    let Some(pending) = &app.stems else { return };
    let done = match pending.rx.try_recv() {
        Ok(done) => done,
        Err(mpsc::TryRecvError::Empty) => {
            let now = pending.progress.0.load(Ordering::Relaxed);
            let changed = app.state.dialogs.iter_mut().any(|modal| match &mut modal.body {
                Body::Project(project_forms::Form::StemsProgress(shown)) => std::mem::replace(shown, now) != now,
                _ => false,
            });
            if changed {
                app.invalidate();
            }
            return;
        }
        Err(mpsc::TryRecvError::Disconnected) => Done::Failed("The separation stopped unexpectedly".into()),
    };
    let pending = app.stems.take().expect("checked above");
    close_progress(app);
    match done {
        Done::Cancelled => {}
        Done::Failed(e) => app.tell(Kind::Warning, TITLE, spans(&[&e])),
        Done::Made(files) => match place(app, &pending.form, &pending.sample, &files) {
            Ok(()) => app.say(format!("Extracted {} stem{}", files.len(), if files.len() == 1 { "" } else { "s" })),
            Err(e) => app.tell(Kind::Warning, TITLE, spans(&[&e])),
        },
    }
    app.invalidate();
}

/// The stems on new tracks under the clip's, as one undo step.
fn place(app: &mut App, form: &Form, sample: &str, files: &[(Stem, PathBuf)]) -> Result<(), String> {
    let folder = files.first().and_then(|(_, f)| f.parent()).map(|d| d.display().to_string()).unwrap_or_default();
    let (i, ch, _) = sample_of(app, form.clip).filter(|(_, _, now)| now == sample)
        .ok_or_else(|| format!("The clip changed in the meantime. The stems are in {folder}"))?;
    let track = pl::clips(&app.state.session)[i].track;
    if usize::from(track) + files.len() >= usize::from(pl::TRACKS) {
        return Err(format!("There is no room for the stems below this track. They are in {folder}"));
    }
    app.finish_rack_graph();
    crate::piano_dlg::cancel_tool(&mut app.state);
    crate::control_ui::edit_app(app, STEP, crate::control::command::Region::Project, |app| {
        let stems: Vec<_> = files.iter().map(|(stem, file)| (stem.name(), file.to_string_lossy().into_owned())).collect();
        let s = &mut app.state.session;
        os_session::stems::place(s, i, ch, &stems, form.group, form.mixers);
        match form.after {
            After::MuteClip => pl::arr_mut(s).clips[i].muted = true,
            After::MuteTrack => pl::arr_mut(s).tracks[usize::from(track)].enabled = false,
            After::Nothing => {}
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app_with_clip(dir: &Path) -> (App, u32) {
        let path = dir.join("Song.wav");
        let audio: Vec<f32> = (0..22_050).flat_map(|i| [(i as f32 * 0.05).sin() * 0.4, (i as f32 * 0.03).sin() * 0.3]).collect();
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 44_100, &audio).unwrap();
        let mut app = App::new(None);
        crate::playlist::add_audio_clip(&mut app.state, path.to_str().unwrap(), 2, 96).expect("the clip is added");
        crate::playlist::clip_ids(&mut app.state);
        let id = pl::clips(&app.state.session).last().unwrap().id.0;
        (app, id)
    }

    #[test]
    fn stems_go_under_the_clip_in_one_undo_step() {
        let dir = std::env::temp_dir().join(format!("lemon-stems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, clip) = app_with_clip(&dir);
        let before = app.state.session.project.clone();
        let source = *pl::clips(&app.state.session).last().unwrap();
        let sample = sample_of(&app, clip).unwrap().2;
        let form = Form { clip, parts: Parts::Four, stems: [true; 6], after: After::MuteClip, group: true, mixers: true, limit: false, download: false };
        let files: Vec<_> = [Stem::Vocals, Stem::Drums].map(|s| (s, dir.join("Song.wav"))).to_vec();
        place(&mut app, &form, &sample, &files).unwrap();
        let s = &app.state.session;
        let clips = pl::clips(s);
        let made: Vec<_> = clips.iter().filter(|c| c.track == 3 || c.track == 4).collect();
        assert_eq!(made.len(), 2);
        assert!(made.iter().all(|c| (c.position, c.length, c.window, c.muted) == (source.position, source.length, source.window, false)));
        assert!(clips.iter().find(|c| c.id.0 == clip).unwrap().muted);
        assert_eq!(pl::track_info(s, 3).unwrap().name.as_deref(), Some("Vocals"));
        assert!(pl::track_info(s, 4).unwrap().grouped);
        let [a, b] = [made[0], made[1]].map(|c| {
            let ClipSource::Channel(ch) = c.source else { panic!("an audio clip") };
            s.project.channel(ch).unwrap().mixer_track
        });
        assert!(a != b && a > 0 && b > 0);
        crate::history_ui::undo(&mut app.state);
        let now = &app.state.session.project;
        assert_eq!(now.arrangements, before.arrangements);
        assert_eq!((now.channels.len(), now.mixer.len()), (before.channels.len(), before.mixer.len()));
        assert!(place(&mut app, &form, "another.wav", &files).is_err(), "the clip plays something else now");
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// With the model's files in `OPENSTUDIO_STEM_MODEL`: from the menu to the stems in the playlist.
    #[test]
    fn the_whole_way_with_the_model() {
        if std::env::var_os("OPENSTUDIO_STEM_MODEL").is_some() {
            whole_way(Parts::Four, &["Vocals", "Drums", "Instruments"]);
        }
    }

    /// The same with the six-stem model's in `OPENSTUDIO_STEM_MODEL_6`.
    #[test]
    fn the_whole_way_with_six_stems() {
        if std::env::var_os("OPENSTUDIO_STEM_MODEL_6").is_some() {
            whole_way(Parts::Six, &["Vocals", "Drums", "Guitar", "Piano", "Instruments"]);
        }
    }

    /// Fetches both models from their servers into a new folder, when `OS_STEMS_DOWNLOAD` is set.
    #[test]
    fn both_models_can_be_downloaded() {
        if std::env::var_os("OS_STEMS_DOWNLOAD").is_none() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("lemon-stems-download-{}", std::process::id()));
        for parts in PARTS {
            download(parts, &dir, &Cancel::default(), &Progress::default()).unwrap();
            assert!(weights::missing(parts, &dir).is_empty());
            Model::load(parts, &dir).unwrap();
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn whole_way(parts: Parts, wanted: &[&str]) {
        let dir = std::env::temp_dir().join(format!("lemon-stems-model-{}-{}", wanted.len(), std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, clip) = app_with_clip(&dir);
        app.state.session.path = Some(dir.join("Song.lemon"));
        let i = pl::clips(&app.state.session).iter().position(|c| c.id.0 == clip).unwrap();
        crate::playlist::run(&mut app, crate::playlist::Cmd::ClipStems(i));
        let split = PARTS.iter().position(|p| *p == parts).unwrap() as u8;
        assert!(app.form_click(project_forms::FHit::Seg(1, split)).is_none());
        assert!(app.form_click(project_forms::FHit::Check(2)).is_none());
        // `OS_STEMS_SHOT=<folder>`: a picture of the dialog.
        if let Some(out) = std::env::var_os("OS_STEMS_SHOT") {
            let mut c = os_ui::Canvas::new(1280, 720, 1.0).unwrap();
            app.invalidate();
            app.paint(&mut c, None);
            c.pixmap.save_png(Path::new(&out).join(format!("stems-{}.png", wanted.len()))).unwrap();
        }
        app.dialog_key(&crate::keys::Key::Named(crate::keys::NamedKey::Enter), false, false);
        assert!(app.stems.is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while app.stems.is_some() {
            assert!(std::time::Instant::now() < deadline);
            app.export_tick();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!app.modal_open(), "no complaint");
        let names: Vec<_> = (3..3 + wanted.len() as u16).map(|t| pl::track_info(&app.state.session, t).unwrap().name.clone().unwrap()).collect();
        assert_eq!(names, wanted);
        assert!(dir.join("Rendered/Stems/Song - Vocals.wav").is_file());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
