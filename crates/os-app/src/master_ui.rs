// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Export master...: the song rendered, then mastered (`os_session::mastering`) for one or two reference
//! genres, then compared with the mix by ear, by name or blind, and saved. FL sends the mix to FL Cloud for this;
//! here it stays on the computer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use os_session::mastering::{self, Mix, Settings, Take, GENRES, PLATFORMS};

use crate::app::App;
use crate::dialog::{spans, Kind, Then};
use crate::export::{Options, FORMATS, EXTENSIONS};
use crate::filedlg::{FileDlg, Mode};
use crate::sheet::{Page, Preview, Purpose, Row, Sheet, Unit};

pub const LABEL: &str = "Export master...";
const TITLE: &str = "Master";
const STEPS: [&str; 3] = ["-1", "0", "+1"];
/// Points of the waveform the comparison draws.
const POINTS: usize = 400;

/// Something large a dialog holds, the same as itself only.
#[derive(Debug)]
pub struct Held<T>(pub Arc<T>);

impl<T> Clone for Held<T> {
    fn clone(&self) -> Self {
        Held(self.0.clone())
    }
}

impl<T> PartialEq for Held<T> {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The comparison: what was made, the order its sounds are listed in, and what plays since when, from which second.
#[derive(Debug, Clone, PartialEq)]
pub struct Compare {
    take: Held<Take>,
    order: Vec<usize>,
    blind: bool,
    playing: Option<(Instant, f64, usize, bool)>,
}

/// FILE ▸ Export master...
pub fn open(app: &mut App) {
    if !app.state.session.project.arrangement().is_some_and(|a| !a.clips.is_empty()) {
        return app.tell(Kind::Warning, TITLE, spans(&["Nothing to master: the arranger is empty."]));
    }
    settings_sheet(app, None);
}

/// The settings, for a mix that is already rendered when `mix` holds one.
fn settings_sheet(app: &mut App, mix: Option<Held<Mix>>) {
    let st = &app.state.session.settings;
    let num = |k: &str, or: f64| st.get(k).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(or);
    let pick = |k: &str, or: usize| num(k, or as f64).max(0.0) as usize;
    let sites = PLATFORMS.iter().map(|(n, l)| format!("{n} ({l:.0} LUFS)")).chain(["Loudness below".to_string()]);
    let genres = || GENRES.iter().map(|g| g.name.to_string());
    let step = |key: &'static str, label, hint| Row::choice(key, label, hint, STEPS, pick(key, 1));
    let main = vec![
        Row::choice("master_site", "Loudness for", "The loudness this site turns songs to", sites, pick("master_site", 0)),
        Row::slider("master_target", "Loudness (LUFS)", "Used when Loudness for says so", num("master_target", -14.0), mastering::QUIETEST, mastering::LOUDEST, Unit::Number),
        Row::choice("master_genre", "Reference", "The genre whose balance the master is brought nearer to", std::iter::once("Found from the mix".to_string()).chain(genres()), pick("master_genre", 1)),
        Row::choice("master_other", "Compare with", "A second master, to choose between the two by ear", std::iter::once("None".to_string()).chain(genres()), pick("master_other", 0)),
        Row::choice("master_format", "File type", "Quality and extra data are those of Export audio", FORMATS, pick("master_format", 0)),
    ];
    let tuning = vec![
        step("master_bass", "Bass", "A little less or more bass"),
        step("master_mid", "Mid", "A little less or more in the middle, where voices are"),
        step("master_bright", "Brightness", "A little less or more treble"),
        step("master_warmth", "Warmth", "A little less or more low middle, bent softly"),
        Row::check("master_hf", "HF exciter", "Adds overtones at the top", st.flag("master_hf", false)),
        Row::check("master_lf", "LF exciter", "Adds overtones to the bass, for small speakers", st.flag("master_lf", false)),
        Row::check("master_mb", "MB compressor", "Holds bass, middle and treble together, each by itself", st.flag("master_mb", true)),
        Row::check("master_wide", "Widener", "Louder sides above the bass", st.flag("master_wide", false)),
    ];
    let pages = vec![Page { name: "Master", on: None, rows: main }, Page { name: "Tuning", on: None, rows: tuning }];
    let mut sheet = Sheet::new(TITLE, Purpose::Master(mix), pages);
    sheet.accept = "Master";
    app.open_sheet(sheet);
}

/// What the settings say: once for each reference.
fn wanted(s: &Sheet) -> Vec<Settings> {
    let target = PLATFORMS.get(s.pick("master_site")).map_or_else(|| s.num("master_target"), |p| p.1);
    let first = Settings {
        target,
        reference: s.pick("master_genre").checked_sub(1),
        tune: ["master_bass", "master_mid", "master_bright", "master_warmth"].map(|k| s.pick(k) as i8 - 1),
        high_exciter: s.check("master_hf"),
        low_exciter: s.check("master_lf"),
        compressor: s.check("master_mb"),
        widener: s.check("master_wide"),
    };
    let other = s.pick("master_other").checked_sub(1).filter(|&o| Some(o) != first.reference);
    std::iter::once(first).chain(other.map(|o| Settings { reference: Some(o), ..first })).collect()
}

/// The settings were accepted: the song renders (`rendered` goes on), unless it is there already.
pub fn accept(app: &mut App, s: &Sheet, mix: Option<Held<Mix>>) {
    for row in s.pages.iter().flat_map(|p| &p.rows) {
        let v = match &row.kind {
            crate::sheet::Kind::Slider { v, .. } => v.to_string(),
            crate::sheet::Kind::Choice { v, .. } => v.to_string(),
            crate::sheet::Kind::Check(v) => {
                app.state.session.settings.set_flag(row.key, *v);
                continue;
            }
            _ => continue,
        };
        app.state.session.settings.write(row.key, &v);
    }
    let settings = wanted(s);
    if let Some(mix) = mix {
        return work(app, settings, move |_| Ok(mix.0));
    }
    if app.loading() {
        return;
    }
    let dir = match tempfile::Builder::new().prefix("lemon-master-").tempdir() {
        Ok(d) => d,
        Err(e) => {
            app.state.message = Some(format!("Master failed: {e}"));
            return;
        }
    };
    let mut job = crate::pattern_render_ui::job(&app.state, dir.path(), "mix");
    job.options.master_fx = true;
    let tempo = app.state.tempo();
    app.start_export(job, true);
    if app.state.session.export.is_some() {
        app.playlist_render = Some(crate::playlist::Render::Master(Box::new(Pending { settings, tempo, dir })));
    }
}

/// A master whose mix is being rendered, into `dir`.
#[derive(Debug)]
pub struct Pending {
    settings: Vec<Settings>,
    tempo: f64,
    dir: tempfile::TempDir,
}

/// The mix is there.
pub fn rendered(app: &mut App, p: Pending, wav: PathBuf) {
    let Pending { settings, tempo, dir } = p;
    work(app, settings, move |_| {
        let sound = os_engine::sample::load(&wav).map_err(|e| e.to_string())?;
        let (l, r) = sound.to_stereo_f32();
        drop(dir);
        Ok(Arc::new(Mix { audio: l.iter().zip(r.iter()).flat_map(|(l, r)| [*l, *r]).collect(), rate: sound.rate, tempo }))
    });
}

/// Masters on a thread of its own, behind the panel.
fn work(app: &mut App, settings: Vec<Settings>, mix: impl FnOnce(()) -> Result<Arc<Mix>, String> + Send + 'static) {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    crate::zipped_ui::run(app, crate::zipped::Job::Master, Path::new(TITLE), Some(stop), move |done, total| {
        let mix = mix(())?;
        total.store(settings.len() as u64 * 1000, Ordering::Relaxed);
        let mut masters = Vec::new();
        for (i, s) in settings.iter().enumerate() {
            masters.push(mastering::master(&mix.audio, mix.rate, mix.tempo, s, &|p| {
                done.store((i as f64 * 1000.0 + p * 1000.0) as u64, Ordering::Relaxed);
                if flag.load(Ordering::Relaxed) { Err(crate::export::CANCELLED.into()) } else { Ok(()) }
            })?);
        }
        Ok(crate::zipped::Done::Mastered(Take { loudness: mastering::loudness(&mix.audio, mix.rate), mix, masters }))
    });
}

/// The masters are there: the comparison opens.
pub fn made(app: &mut App, take: Take) {
    let order = (0..=take.masters.len()).collect();
    compare_sheet(app, Compare { take: Held(Arc::new(take)), order, blind: false, playing: None }, 1);
}

/// The sounds' names in the order listed: 0 is the mix, then the masters. Blind, they are letters.
fn names(c: &Compare) -> Vec<String> {
    let t = &c.take.0;
    c.order
        .iter()
        .enumerate()
        .map(|(k, &i)| match i.checked_sub(1) {
            _ if c.blind => char::from(b'A' + k as u8).to_string(),
            None => format!("Original ({:.1} LUFS)", t.loudness),
            Some(m) => format!("{} ({:.1} LUFS, {:.1} dB peak)", GENRES[t.masters[m].reference].name, t.masters[m].loudness, t.masters[m].peak),
        })
        .collect()
}

fn compare_sheet(app: &mut App, c: Compare, listen: usize) {
    let rows = vec![
        Row::choice("listen", "Listen to", "Change while it plays: it goes on at the same place", names(&c), listen),
        Row::check("blind", "Hide the names", "Letters in a new order, to choose by ear alone", c.blind),
        Row::check("even", "Even loudness", "Everything as loud as the quietest, since louder always seems better", true),
    ];
    let mut sheet = Sheet::single("Compare the master", Purpose::MasterCompare(c), rows);
    sheet.accept = "Save this one...";
    sheet.extras = &[("Play / Stop", "Play the sound chosen, or stop"), ("Change settings...", "Master the same mix again")];
    app.open_sheet(sheet);
}

fn sound(t: &Take, i: usize) -> &[f32] {
    i.checked_sub(1).map_or(&t.mix.audio, |m| &t.masters[m].audio)
}

/// The gain that makes sound `i` as loud as the quietest.
fn even(t: &Take, i: usize) -> f32 {
    let all = || std::iter::once(t.loudness).chain(t.masters.iter().map(|m| m.loudness));
    let least = all().fold(f64::MAX, f64::min);
    10f64.powf((least - all().nth(i).unwrap_or(least)) / 20.0) as f32
}

/// The comparison's own state behind the sheet, and what the sheet says: the sound chosen and Even loudness.
fn state(app: &mut App) -> Option<(&mut Compare, usize, bool, bool)> {
    let s = app.sheet()?;
    let (listen, blind, level) = (s.pick("listen"), s.check("blind"), s.check("even"));
    match &mut s.purpose {
        Purpose::MasterCompare(c) => Some((c, listen, blind, level)),
        _ => None,
    }
}

fn play(app: &mut App, from: f64) {
    let Some((c, listen, _, level)) = state(app) else { return };
    let i = c.order.get(listen).copied().unwrap_or(0);
    let t = c.take.0.clone();
    let start = ((from.max(0.0) * f64::from(t.mix.rate)) as usize).min(t.mix.audio.len() / 2) * 2;
    c.playing = Some((Instant::now(), from, i, level));
    let gain = if level { even(&t, i) } else { 1.0 };
    let (l, r) = sound(&t, i)[start..].chunks_exact(2).map(|f| (f[0] * gain, f[1] * gain)).unzip();
    app.state.session.transport.preview_sample(os_engine::sample::Sample::new(t.mix.rate, l, r));
}

/// The comparison's own buttons.
pub fn extra(app: &mut App, button: usize) {
    let Some((c, ..)) = state(app) else { return };
    let mix = Held(c.take.0.mix.clone());
    let playing = c.playing.take().filter(|(since, from, ..)| from + since.elapsed().as_secs_f64() < seconds(&c.take.0)).is_some();
    if button == 0 && !playing {
        return play(app, 0.0);
    }
    app.state.session.transport.stop_preview();
    if button == 1 {
        app.state.dialogs.pop();
        settings_sheet(app, Some(mix));
    }
    app.invalidate();
}

fn seconds(t: &Take) -> f64 {
    (t.mix.audio.len() / 2) as f64 / f64::from(t.mix.rate.max(1))
}

/// The peaks along the song, 0..=1 both ways.
fn outline(audio: &[f32]) -> Vec<(f32, f32)> {
    let n = (audio.len() / POINTS).max(1);
    audio.chunks(n).take(POINTS).enumerate().map(|(k, c)| (k as f32 / (POINTS - 1) as f32, c.iter().fold(0.0f32, |m, x| m.max(x.abs())).min(1.0))).collect()
}

/// Something in the comparison changed: the names, the picture and what plays follow.
pub fn changed(app: &mut App) {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64) | 1;
    let Some((c, mut listen, blind, level)) = state(app) else { return };
    if blind != c.blind {
        let chosen = c.order.get(listen).copied().unwrap_or(0);
        c.blind = blind;
        c.order = (0..=c.take.0.masters.len()).collect();
        if blind {
            let mut rng = nanos;
            for k in (1..c.order.len()).rev() {
                c.order.swap(k, (crate::sheet::next(&mut rng) >> 32) as usize % (k + 1));
            }
            listen = 0;
        } else {
            listen = chosen;
        }
    }
    let i = c.order.get(listen).copied().unwrap_or(0);
    let list = names(c);
    let t = c.take.0.clone();
    // While the names are hidden, the picture gives nothing away.
    let preview = if c.blind { Preview::default() } else { Preview { before: outline(&t.mix.audio), after: outline(sound(&t, i)) } };
    let moved = c.playing.filter(|p| (p.2, p.3) != (i, level)).map(|(since, from, ..)| from + since.elapsed().as_secs_f64());
    if let Some(s) = app.sheet() {
        s.preview = Some(preview);
        if let Some(row) = s.row_mut("listen") {
            row.kind = crate::sheet::Kind::Choice { v: listen, items: list };
        }
    }
    if let Some(at) = moved.filter(|at| *at < seconds(&t)) {
        play(app, at);
    }
}

/// The comparison closed: with Save this one..., where to.
pub fn compared(app: &mut App, s: &Sheet, c: &Compare, accept: bool) {
    app.state.session.transport.stop_preview();
    if !accept {
        return;
    }
    let listen = s.pick("listen");
    let Some(master) = c.order.get(listen).and_then(|i| i.checked_sub(1)) else {
        compare_sheet(app, Compare { playing: None, ..c.clone() }, listen);
        return app.tell(Kind::Warning, TITLE, spans(&["This is the original mix. Choose a master to save, or use Export audio for the mix."]));
    };
    let format = app.state.session.settings.get("master_format").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(0).min(FORMATS.len() - 1);
    let path = app.state.session.path.clone();
    let name = format!("{} (master).{}", crate::backup::project_name(path.as_deref()), EXTENSIONS[format]);
    let dlg = FileDlg::new(Mode::Save, "Save the master", "master", Then::SaveMaster(c.take.clone(), master, format))
        .filter(FORMATS[format], &[EXTENSIONS[format]])
        .start(path.as_deref().and_then(Path::parent))
        .name(&name);
    app.file_dialog(dlg);
}

/// The file was chosen: the master is written on a thread.
pub fn save(app: &mut App, take: Held<Take>, master: usize, format: usize, target: PathBuf) {
    let ext = EXTENSIONS[format];
    let target = if target.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) { target } else { PathBuf::from(format!("{}.{ext}", target.display())) };
    let (Some(dir), Some(stem)) = (target.parent(), target.file_stem()) else { return };
    let mut job = crate::pattern_render_ui::job(&app.state, dir, &stem.to_string_lossy());
    let kept = Options::load(&app.state.session.settings);
    // The master is finished: only the file type, its quality and its rate are still open.
    job.options = Options {
        formats: std::array::from_fn(|f| f == format),
        dither: true,
        channels: 0,
        split: false,
        markers: false,
        note_markers: false,
        loops: false,
        create_new: false,
        ..kept
    };
    let file = job.file(format);
    crate::zipped_ui::run(app, crate::zipped::Job::Master, &file, None, move |_, _| {
        let t = &take.0;
        let audio = t.masters[master].audio.clone();
        let frames = audio.len() as u64 / 2;
        let files = crate::export::write(&job, t.mix.rate, audio, Vec::new(), frames)?;
        files.into_iter().next().map(crate::zipped::Done::Video).ok_or_else(|| "no file was written".into())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::SHit;

    fn mix() -> Arc<Mix> {
        let audio = (0..48_000 * 3).flat_map(|i| { let t = i as f32 / 48_000.0; [0.1 * (300.0 * t).sin() + 0.05 * (9000.0 * t).sin(), 0.1 * (300.0 * t).sin()] }).collect();
        Arc::new(Mix { audio, rate: 48_000, tempo: 124.0 })
    }

    fn finish(app: &mut App) {
        while app.state.session.zipping.is_some() {
            crate::zipped_ui::tick(app);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn a_master_is_made_compared_blind_and_saved() {
        let mut app = App::new(None);
        settings_sheet(&mut app, Some(Held(mix())));
        let s = app.sheet().unwrap();
        s.set_pick("master_site", 2);
        s.set_pick("master_other", 2);
        s.set_pick("master_format", crate::export::FLAC);
        let sheet = app.sheet().unwrap().clone();
        assert_eq!(wanted(&sheet).iter().map(|s| (s.target, s.reference)).collect::<Vec<_>>(), [(-16.0, Some(0)), (-16.0, Some(1))]);
        app.state.dialogs.pop();
        app.sheet_closed(sheet, true);
        finish(&mut app);

        let s = app.sheet().expect("the comparison");
        assert_eq!(s.pick("listen"), 1);
        assert!(s.row("listen").unwrap().text_of().starts_with("Default (-16."), "{}", s.row("listen").unwrap().text_of());
        assert!(!s.preview.as_ref().unwrap().after.is_empty());
        app.sheet_click(SHit::Extra(0), false);
        assert!(state(&mut app).unwrap().0.playing.is_some());
        app.sheet().unwrap().set_pick("listen", 2);
        app.sheet_changed();
        assert_eq!(state(&mut app).unwrap().0.playing.unwrap().2, 2, "the other one goes on");
        app.sheet().unwrap().set_check("blind", true);
        app.sheet_changed();
        assert_eq!(app.sheet().unwrap().row("listen").unwrap().text_of(), "A");
        assert!(app.sheet().unwrap().preview.as_ref().unwrap().after.is_empty());
        app.sheet().unwrap().set_check("blind", false);
        app.sheet_changed();

        let take = state(&mut app).unwrap().0.take.clone();
        let quiet = even(&take.0, 0).min(even(&take.0, 1));
        assert!(quiet < 1.0 && even(&take.0, 0).max(even(&take.0, 1)) > 0.99);
        let dir = tempfile::tempdir().unwrap();
        save(&mut app, take, 1, crate::export::FLAC, dir.path().join("Song"));
        finish(&mut app);
        let sound = os_engine::sample::load(&dir.path().join("Song.flac")).unwrap();
        let (l, r) = sound.to_stereo_f32();
        let audio: Vec<f32> = l.iter().zip(r.iter()).flat_map(|(l, r)| [*l, *r]).collect();
        assert!((mastering::loudness(&audio, sound.rate) + 16.0).abs() < 0.3);
        // The other button goes back to the settings with the same mix.
        app.sheet_click(SHit::Extra(1), false);
        assert!(matches!(app.sheet().unwrap().purpose, Purpose::Master(Some(_))));
    }
}
