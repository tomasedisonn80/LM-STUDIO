// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The instruments of `lemon-instruments` in Lemon Studio: compiled in, they play every channel of a project whose
//! plugin they stand in for (started from the state the file holds) and every one added from the picker, the browser or
//! the channel rack.
//!
//! One whose file plugin has a public layout saves its settings as that plugin, so the file keeps its own. For the
//! others, a channel from a file keeps the file's bytes (a change goes after them), and a new channel is saved under the
//! instrument's own name inside the wrapper, as Lemon Studio's effects are. See `docs/plugins/everyday-instruments.md`.

#![allow(deprecated)] // writes the project directly (`crate::locked`; control-plane step 14 removes this)
use lemon_instruments::{for_file, named, Entry, ALL};
use os_host::Descriptor;
use os_model::{Channel, ChannelKind, Project};

use crate::plugins::{Plugins, FX_KEY};

/// The instrument that plays channel `ch`, when a file's plugin on it has one.
pub fn of_channel(ch: &Channel) -> Option<&'static Entry> {
    (ch.kind == ChannelKind::Plugin).then_some(())?;
    for_file(ch.plugin.as_deref()?)
}

/// The instrument that plays the file's plugin `name`.
pub fn label(name: &str) -> Option<&'static str> {
    for_file(name).map(|e| e.name)
}

/// What a new channel of instrument `name` stores as its plugin: the file's plugin where its settings can be written as
/// that.
pub fn file_name(name: &str) -> Option<&'static str> {
    named(name).filter(|e| e.layout_known).map(|e| e.file_names[0])
}

/// Whether `name` is an instrument or a note tool saved in the wrapper: it has no file plugin it could be written as.
pub fn is_wrapped(name: &str) -> bool {
    named(name).is_some_and(|e| !e.layout_known) || is_note_tool(name)
}

/// Whether `name` is one of the tools that change notes on their way to an instrument.
pub fn is_note_tool(name: &str) -> bool {
    lemon_small_fx::notes::ALL.iter().any(|t| t.0 == name)
}

/// Whether the plugin hosted on rack row `key` plays the file's own plugin of its channel.
pub fn plays_channel(proj: &Project, key: usize, d: &Descriptor) -> bool {
    key < FX_KEY && crate::project_plugins::is_builtin(d) && proj.channels.get(key).and_then(of_channel).is_some_and(|e| e.name == d.name)
}

/// The plugin state an instrument starts from for a file's plugin `name` with state `raw`.
pub fn imported(name: &str, raw: &[u8]) -> Option<(&'static str, Vec<u8>)> {
    for_file(name).filter(|e| (e.plays)(raw)).map(|e| (e.name, (e.plugin_state_from_fl)(raw)))
}

/// The channel's stored state with other paths for the files its instrument plays. A file's own bytes are left alone:
/// only what Lemon Studio saved is changed.
pub(crate) fn map_media(ch: &Channel, raw: &[u8], map: &mut dyn FnMut(&str) -> Option<String>) -> Option<Vec<u8>> {
    if let Some(mut saved) = crate::project_plugins::wrapped_channel(ch) {
        let entry = named(&saved.name).filter(|_| saved.vendor == "Lemon Studio")?;
        saved.state = (entry.map_files)(&saved.state, map)?;
        return Some(os_flp::wrapper::encode(Some(raw), &saved));
    }
    let entry = of_channel(ch).filter(|_| lemon_instruments::state::is_added_to(raw))?;
    (entry.fl_from_plugin_state)(&(entry.map_files)(&(entry.plugin_state_from_fl)(raw), map)?)
}

/// The plugin's state with the files a project keeps beside itself where they are on this computer: the instrument
/// loads them on a thread that knows no project.
pub(crate) fn found(settings: &crate::settings_file::SettingsStore, name: &str, state: Vec<u8>) -> Vec<u8> {
    let Some(entry) = named(name) else { return state };
    let mut find = |path: &str| path.starts_with("./").then(|| crate::plugins::resolve_sample(settings, path));
    (entry.map_files)(&state, &mut find).unwrap_or(state)
}

impl Plugins {
    /// The instrument on rack row `row`, and its saved state.
    pub(crate) fn instrument_state(&self, row: usize) -> Option<(&'static Entry, Vec<u8>)> {
        let p = self.hosted.get(&row)?.lock_for_state()?;
        let entry = named(&p.desc().name).filter(|_| crate::project_plugins::is_builtin(p.desc()))?;
        Some((entry, p.save_state()?))
    }

    /// The file's state of the instrument on rack row `row`; `None` when the row hosts something else, or the file's
    /// plugin has no place for its settings.
    pub fn instrument_file_state(&self, row: usize) -> Option<Vec<u8>> {
        let h = self.hosted.get(&row)?;
        let p = h.lock_for_state()?;
        let entry = named(&p.desc().name).filter(|_| crate::project_plugins::is_builtin(p.desc()))?;
        (entry.fl_from_plugin_state)(&p.save_state()?)
    }
}

/// Before a save: every hosted instrument on a file's channel writes its settings into it.
pub fn store(proj: &mut Project, plugins: &Plugins, resolve: impl Fn(&str) -> String) {
    for row in plugins.hosted.range(..FX_KEY).map(|(&k, _)| k).collect::<Vec<_>>() {
        let Some(d) = plugins.descriptor(row).filter(|d| plays_channel(proj, row, d)) else { continue };
        let _ = d;
        let Some(entry) = named(&d.name).filter(|e| e.file_sample) else {
            if let Some(st) = plugins.instrument_file_state(row) {
                proj.channels[row].plugin_state = Some(st);
            }
            continue;
        };
        // The sample is the channel's own, as every generator's of the file is; a stored path that still leads to it
        // stays as it is written.
        let Some(blob) = plugins.hosted.get(&row).and_then(|h| h.lock_for_state()?.save_state()) else { continue };
        let sample = (entry.sample)(&blob);
        let ch = &mut proj.channels[row];
        let was = ch.sample_path.as_deref().map(&resolve).unwrap_or_default();
        let held = ch.plugin_state.as_deref().map(|st| (entry.sample)(&(entry.plugin_state_from_fl)(st))).unwrap_or_default();
        if entry.layout_known || (held.is_empty() && sample == was) {
            if sample != was {
                ch.sample_path = (!sample.is_empty()).then(|| sample.clone());
            }
            let bare = (entry.with_sample)(&blob, "");
            ch.plugin_state = (entry.fl_from_plugin_state)(&bare).or(ch.plugin_state.take());
        } else if let Some(st) = (entry.fl_from_plugin_state)(&blob) {
            ch.plugin_state = Some(st);
        }
    }
}

/// Hosts the instrument of every channel that has one and no instance yet, started from the channel's saved state. A row
/// waiting for the picker's own instance is left to it; a row whose instance failed is not tried again.
pub fn sync_instruments(s: &mut crate::session::Session) {
    // The installed originals play these channels instead (`host_native`).
    if crate::project_plugins::native_first() {
        return;
    }
    let pending = s.pending_plugin.map(|(r, _)| r);
    let rows: Vec<(usize, &'static Entry)> = (0..s.project.channels.len())
        .filter_map(|r| Some((r, of_channel(&s.project.channels[r])?)))
        .filter(|&(r, _)| !s.hosted_rows.contains(&r) && !s.plugins.wrap_failed.contains(&r) && Some(r) != pending)
        // One whose file lacks what it plays stays a missing plugin (Slicex without its loop).
        .filter(|&(r, e)| (e.plays)(s.project.channels[r].plugin_state.as_deref().unwrap_or_default()))
        .collect();
    if rows.is_empty() {
        return;
    }
    let mut added = false;
    for (row, entry) in rows {
        let Some(index) = s.plugins.index_of(entry.name) else { continue };
        if s.plugins.past_deadline() {
            break;
        }
        let ch = &s.project.channels[row];
        let mut state = ch.plugin_state.as_deref().map(entry.plugin_state_from_fl);
        if let Some(path) = ch.sample_path.as_deref().filter(|p| entry.file_sample && !p.is_empty()) {
            let blob = state.unwrap_or_else(|| (entry.plugin_state_from_fl)(&[]));
            let empty = (entry.sample)(&blob).is_empty();
            state = Some(if empty { (entry.with_sample)(&blob, &crate::plugins::resolve_sample(&s.settings, path)) } else { blob });
        }
        let state = state.map(|state| found(&s.settings, entry.name, state));
        match s.plugins.create_with(row, index, state.as_deref()) {
            Ok(_) => {
                s.hosted_rows.push(row);
                added = true;
            }
            Err(e) => {
                s.plugins.wrap_failed.push(row);
                s.touched.views.push(crate::session::View::Message(format!("{}: {e}", entry.name)));
            }
        }
    }
    if added {
        s.transport.set_instruments(s.plugins.instruments());
        s.dirty = true;
    }
    s.touched.repaint = true;
}

/// The names of the instruments and the note tools.
pub fn names() -> impl Iterator<Item = &'static str> {
    ALL.iter().map(|e| e.name).chain(lemon_small_fx::notes::ALL.iter().map(|t| t.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project_io, session::Session, settings_file::SettingsStore};

    fn session(project: Project) -> Session {
        let mut s = Session::new(project, crate::transport::Transport::new(None), SettingsStore::memory());
        s.plugins = Plugins::builtins();
        s.plugins.set_rate(48000);
        s
    }

    fn sounds(s: &Session, row: usize) -> f32 {
        let mut p = s.plugins.hosted[&row].plugin.lock().unwrap();
        let (mut l, mut r) = (vec![0.0f32; 4800], vec![0.0f32; 4800]);
        // A drum synth has no sound on 60, the others do.
        p.note_on(0, 60, 0.78);
        p.note_on(0, 36, 0.78);
        // A drum may be over in the first block, and a sound with samples start in the second.
        let mut peak = 0.0f32;
        for _ in 0..2 {
            p.process(48000, &mut l, &mut r);
            peak = l.iter().fold(peak, |m, v| m.max(v.abs()));
        }
        p.note_off(0, 60);
        p.note_off(0, 36);
        peak
    }

    /// Every file plugin with an instrument opens, sounds, and is written back as it was: in a project file of either
    /// format.
    #[test]
    fn file_channels_open_play_and_keep_their_bytes() {
        let dir = tempfile::tempdir().unwrap();
        for entry in &ALL {
            for file in entry.file_names {
                let state = if entry.layout_known {
                    (entry.fl_from_plugin_state)(&(entry.plugin_state_from_fl)(&[])).unwrap()
                } else if !(entry.plays)(&[]) {
                    // A loop slicer plays the loop its state names.
                    let wave = dir.path().join("Loop.wav");
                    let tone: Vec<f32> = (0..96000).map(|i| (i as f32 * 0.02).sin() * 0.5).collect();
                    os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&wave).unwrap(), 48000, &tone).unwrap();
                    [b"\x02\0\0\0", wave.to_str().unwrap().as_bytes(), b"\0\x07"].concat()
                } else {
                    b"\x02\0\0\0some state\0\x07".to_vec()
                };
                assert!(crate::project_plugins::has_recreation(file), "{file}");
                let mut s = session(crate::projects::test_project());
                let row = crate::projects::add_plugin_channel_in(&mut s, file, "It".into(), state.clone());
                sync_instruments(&mut s);
                assert_eq!(s.plugins.descriptor(row).unwrap().name, entry.name);
                assert!(sounds(&s, row) > 0.01, "{file}");
                let snapshot = s.project.clone();
                let path = dir.path().join("It.flp");
                project_io::write_in(&mut s, &path, snapshot, Vec::new(), project_io::WriteKind::Project, &mut |_| {}).0.unwrap();
                let (_, again, _) = project_io::read(&path).unwrap();
                assert_eq!(again.channels[row].plugin.as_deref(), Some(*file));
                assert_eq!(again.channels[row].plugin_state.as_deref(), Some(state.as_slice()), "{file}");
            }
        }
    }

    /// A channel's sample is what its instrument plays, and a file chosen in the instrument is the channel's.
    #[test]
    fn a_channels_sample_is_its_instruments() {
        let dir = tempfile::tempdir().unwrap();
        let wavs = ["one.wav", "two.wav"].map(|n| dir.path().join(n).to_string_lossy().into_owned());
        for entry in ALL.iter().filter(|e| e.file_sample) {
            let state = if entry.layout_known { (entry.fl_from_plugin_state)(&(entry.plugin_state_from_fl)(&[])).unwrap() } else { b"\x02\0\0\0other\0".to_vec() };
            let mut s = session(crate::projects::test_project());
            let row = crate::projects::add_plugin_channel_in(&mut s, entry.file_names[0], "It".into(), state.clone());
            s.project.get_mut().channels[row].sample_path = Some(wavs[0].clone());
            sync_instruments(&mut s);
            let held = |s: &Session| (entry.sample)(&s.plugins.hosted[&row].plugin.lock().unwrap().save_state_now().unwrap());
            assert_eq!(held(&s), wavs[0], "{}", entry.name);
            let store = |s: &mut Session| store(s.project.get_mut(), &s.plugins, |p| p.to_string());
            store(&mut s);
            assert_eq!(s.project.channels[row].plugin_state.as_deref(), Some(state.as_slice()), "{}", entry.name);
            assert_eq!(s.project.channels[row].sample_path.as_deref(), Some(wavs[0].as_str()));
            // Another file, chosen in the instrument.
            let mut p = s.plugins.hosted[&row].plugin.lock().unwrap();
            let blob = (entry.with_sample)(&p.save_state_now().unwrap(), &wavs[1]);
            p.load_state(&blob);
            drop(p);
            store(&mut s);
            let mut again = session(s.project.clone());
            sync_instruments(&mut again);
            assert_eq!(held(&again), wavs[1], "{}", entry.name);
        }
    }

    /// The files an instrument's text names go into a zipped project and play from beside it.
    #[test]
    fn a_zip_holds_the_instruments_files() {
        let dir = tempfile::tempdir().unwrap();
        let wavs = ["one", "two"].map(|n| {
            let path = dir.path().join(n).join("Loop.wav");
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let hz = if n == "one" { 0.02 } else { 0.05 };
            let tone: Vec<f32> = (0..96000).map(|i| (i as f32 * hz).sin() * 0.5).collect();
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 48000, &tone).unwrap();
            path.to_str().unwrap().to_string()
        });
        // A new channel, and one of a file's Slicex that was changed here.
        let name = "Lemon Chop";
        let entry = named(name).unwrap();
        let mut second = String::new();
        let blob = (entry.with_sample)(&(entry.plugin_state_from_fl)(&[]), &format!("{}\ndeck_b={}", wavs[0], wavs[1]));
        let mut s = session(crate::projects::test_project());
        s.project.get_mut().channels.truncate(1);
        let row = crate::projects::add_plugin_channel(s.project.get_mut(), name);
        let index = s.plugins.index_of(name).unwrap();
        s.plugins.create_with(row, index, Some(&blob)).unwrap();
        s.hosted_rows.push(row);
        let old = (entry.fl_from_plugin_state)(&(entry.with_sample)(&(entry.plugin_state_from_fl)(b"\x02\0\0\0some state\0"), &wavs[0])).unwrap();
        crate::projects::add_plugin_channel_in(&mut s, entry.file_names[0], "Old".into(), old);
        crate::project_plugins::store_hosted(s.project.get_mut(), &s.plugins);
        let mut project = s.project.clone();
        let mut pack = crate::zipped::Pack { project: "Song.flp".into(), ..Default::default() };
        pack.gather(&s.settings, &mut project).unwrap();
        assert_eq!((pack.files.len(), pack.missing.len()), (2, 0));
        // Opened elsewhere, with the originals gone.
        let there = dir.path().join("there");
        std::fs::create_dir_all(&there).unwrap();
        for (from, to) in &pack.files {
            std::fs::rename(from, there.join(to)).unwrap();
        }
        os_engine::sample::set_thread_search_folders(vec![there.clone()]);
        let mut again = session(project);
        crate::project_plugins::sync_wrapped(&mut again);
        sync_instruments(&mut again);
        for at in [row, row + 1] {
            assert_eq!(again.plugins.descriptor(at).unwrap().name, name);
            let state = again.plugins.hosted[&at].plugin.lock().unwrap().save_state_now().unwrap();
            assert_eq!((entry.sample)(&state), there.join("Loop.wav").to_str().unwrap());
            (entry.map_files)(&state, &mut |p| {
                second = p.into();
                None
            });
            assert!(std::path::Path::new(&second).is_file() && sounds(&again, at) > 0.01);
        }
        os_engine::sample::set_thread_search_folders(Vec::new());
    }

    /// A folder of recordings and an SFZ file go into the zip with every recording, each in its place, and none of them
    /// counts as unused.
    #[test]
    fn a_zip_holds_folders_and_sfz_files() {
        let dir = tempfile::tempdir().unwrap();
        let wave = |path: &str| {
            let path = dir.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let tone: Vec<f32> = (0..96000).map(|i| (i as f32 * 0.02).sin() * 0.5).collect();
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(path).unwrap(), 48000, &tone).unwrap();
        };
        ["Pad/Soft/a_C5.wav", "Pad/Loud/b_C5.wav", "Keys/Samples/k C5.wav"].map(wave);
        std::fs::create_dir_all(dir.path().join("Keys/Programs")).unwrap();
        std::fs::write(dir.path().join("Keys/Programs/Keys.sfz"), "<region> sample=../Samples/k C5.wav\n<region> sample=gone.wav\n<region> sample=*sine").unwrap();
        let name = "Lemon Zones";
        let entry = named(name).unwrap();
        let mut s = session(crate::projects::test_project());
        s.project.get_mut().channels.truncate(1);
        let mut rows = Vec::new();
        for path in ["Pad", "Keys/Programs/Keys.sfz", "Pad"] {
            let blob = (entry.with_sample)(&(entry.plugin_state_from_fl)(&[]), dir.path().join(path).to_str().unwrap());
            let row = crate::projects::add_plugin_channel(s.project.get_mut(), name);
            let index = s.plugins.index_of(name).unwrap();
            s.plugins.create_with(row, index, Some(&blob)).unwrap();
            s.hosted_rows.push(row);
            rows.push(row);
        }
        let used = crate::project_files::media_files(&s);
        assert!(["Pad/Soft/a_C5.wav", "Keys/Samples/k C5.wav"].iter().all(|p| used.contains(&dir.path().join(p))));
        crate::project_plugins::store_hosted(s.project.get_mut(), &s.plugins);
        let mut project = s.project.clone();
        let mut pack = crate::zipped::Pack { project: "Song.lemon".into(), ..Default::default() };
        pack.gather(&s.settings, &mut project).unwrap();
        let mut names: Vec<_> = pack.files.iter().map(|f| f.1.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Keys/Programs/Keys.sfz", "Keys/Samples/k C5.wav", "Pad/Loud/b_C5.wav", "Pad/Soft/a_C5.wav"]);
        assert_eq!(pack.missing, ["gone.wav"]);
        let zip = dir.path().join("there").join("Song.zip");
        std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let (done, total) = Default::default();
        crate::zipped::write_zip(&zip, &os_flp::project::create(&project).unwrap().to_bytes().unwrap(), &pack, &done, &total).unwrap();
        for old in ["Pad", "Keys"] {
            std::fs::remove_dir_all(dir.path().join(old)).unwrap();
        }
        let opened = crate::zipped::unzip(&zip, None, &done, &total).unwrap();
        let (_, project, _) = project_io::read(&opened).unwrap();
        let beside = opened.parent().unwrap().to_owned();
        os_engine::sample::set_thread_search_folders(vec![beside.clone()]);
        let mut again = session(project);
        crate::project_plugins::sync_wrapped(&mut again);
        for (row, place) in rows.into_iter().zip(["Pad", "Keys/Programs/Keys.sfz", "Pad"]) {
            let state = again.plugins.hosted[&row].plugin.lock().unwrap().save_state_now().unwrap();
            let path = (entry.sample)(&state);
            assert_eq!(std::path::Path::new(&path), beside.join(place));
            let bank = lemon_instruments::bank::Bank::open(&path).unwrap();
            assert_eq!(bank.programs.len(), if place == "Pad" { 2 } else { 1 });
        }
        os_engine::sample::set_thread_search_folders(Vec::new());
    }

    /// An instrument added from the picker sounds, and the saved project plays it again.
    #[test]
    fn new_channels_save_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        for entry in &ALL {
            let mut s = session(crate::projects::test_project());
            let row = crate::projects::add_plugin_channel(s.project.get_mut(), entry.name);
            let index = s.plugins.index_of(entry.name).unwrap();
            s.plugins.create_with(row, index, None).unwrap();
            s.hosted_rows.push(row);
            assert!(sounds(&s, row) > 0.01, "{}", entry.name);
            let snapshot = s.project.clone();
            let path = dir.path().join("New.flp");
            project_io::write_in(&mut s, &path, snapshot, Vec::new(), project_io::WriteKind::Project, &mut |_| {}).0.unwrap();
            let (_, model, _) = project_io::read(&path).unwrap();
            assert_eq!(crate::project_plugins::plugin_title(&model.channels[row]).as_deref(), Some(entry.name));
            let mut again = session(model);
            crate::project_plugins::sync_wrapped(&mut again);
            sync_instruments(&mut again);
            assert_eq!(again.plugins.descriptor(row).map(|d| d.name).as_deref(), Some(entry.name));
            assert!(sounds(&again, row) > 0.01, "{}", entry.name);
        }
    }
}
