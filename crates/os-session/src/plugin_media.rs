// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The files Lemon Studio's own plugins play, wherever a project holds the plugin: a channel, a mixer slot or a
//! container. Zipping, saving elsewhere, renaming the data folder and Delete unused files all go by this list, so a
//! plugin that keeps a path in its saved state belongs in `map_state`.

#![cfg_attr(test, allow(deprecated))] // the tests write the project directly

use std::path::{Path, PathBuf};

use os_model::{Project, SlotPlugin};

use crate::container::CONTAINER;
use crate::plugins::{Plugins, FX_KEY};

/// Gives another path for one a state holds, or `None` to leave it. The flag: the path is stored in Latin-1.
pub(crate) type Map<'a> = &'a mut dyn FnMut(&str, bool) -> Option<String>;
type Mapped = Result<Option<Vec<u8>>, &'static str>;

/// The saved state of Lemon plugin `name` with other paths for its files; `None` when none changes.
pub(crate) fn map_state(name: &str, state: &[u8], map: Map) -> Mapped {
    if let Some(entry) = lemon_instruments::named(name) {
        return Ok((entry.map_files)(state, &mut |path| map(path, false)));
    }
    #[cfg(feature = "stock-slicer")]
    if name == crate::slicer::LEMON_SLICER {
        return lemon_slicer::params::map_native_media(state, |path| map(path, false));
    }
    #[cfg(feature = "stock-drum-sampler")]
    if name == crate::drums::LEMON_DRUMS {
        use lemon_drum_sampler::params;
        let Some(mut pads) = params::fl_from_plugin_state(state).and_then(|fl| lemon_drum_sampler::state::State::parse(&fl)) else { return Ok(None) };
        if !pads.map_sample_paths(|path| map(path, false)) {
            return Ok(None);
        }
        let fl = pads.to_bytes();
        let moved = params::plugin_state_from_fl(&fl, &params::stored_paths(&fl));
        return Ok(with_fields(state, &moved, &[params::STATE_FIELD, params::PATHS_FIELD]));
    }
    #[cfg(feature = "stock-soundfont")]
    if name == crate::soundfont::LEMON_SOUNDFONT {
        use lemon_soundfont::params;
        let Some(fl) = params::fl_from_plugin_state(state) else { return Ok(None) };
        let Some(fl) = crate::soundfont::map_media(&fl, |path| map(path, true))? else { return Ok(None) };
        let moved = params::plugin_state_from_fl(&fl, &params::stored_path(&fl));
        return Ok(with_fields(state, &moved, &[params::STATE_FIELD, params::PATH_FIELD]));
    }
    if [crate::plugins::LEMON_SAMPLER, crate::osc3::LEMON_TRIO].contains(&name) {
        let new = crate::plugins::sample_path_of(state).filter(|path| !path.is_empty()).and_then(|path| map(&path, false));
        return Ok(new.and_then(|new| crate::plugins::with_sample_path(state, &new)));
    }
    Ok(lemon_small_fx::params::map_file(name, state, &mut |path| map(path, false)))
}

/// `state` with the saved fields `names` of `from`.
#[cfg(any(feature = "stock-drum-sampler", feature = "stock-soundfont"))]
fn with_fields(state: &[u8], from: &[u8], names: &[&str]) -> Option<Vec<u8>> {
    let read = |blob| serde_json::from_slice::<serde_json::Value>(os_hostlink::state::json(blob).1).ok();
    let (mut to, mut from) = (read(state)?, read(from)?);
    for name in names {
        to.get_mut("fields")?.as_object_mut()?.insert((*name).into(), from.get_mut("fields")?.get_mut(name)?.take());
    }
    let json = serde_json::to_vec(&to).ok()?;
    let mut out = if os_hostlink::state::json(state).0 { (json.len() as u64).to_le_bytes().to_vec() } else { Vec::new() };
    out.extend(json);
    Some(out)
}

/// The wrapped plugin `raw` with other paths, when it is one of Lemon Studio's.
pub(crate) fn map_wrapped(raw: &[u8], map: Map) -> Mapped {
    let Some(mut saved) = os_flp::wrapper::decode(raw).filter(|p| p.vendor == crate::plugin_db::BUILTIN_VENDOR) else { return Ok(None) };
    let Some(state) = map_state(&saved.name, &saved.state, map)? else { return Ok(None) };
    saved.state = state;
    Ok(Some(os_flp::wrapper::encode(Some(raw), &saved)))
}

/// A container's state with other paths in its plugins.
pub(crate) fn map_container(raw: &[u8], map: Map) -> Mapped {
    let Some((mut members, wiring)) = crate::container::decode_routed(raw) else { return Ok(None) };
    let mut changed = false;
    for member in &mut members {
        if let Some(state) = map_state(&member.name, &member.state, map)? {
            member.state = state;
            changed = true;
        }
    }
    Ok(changed.then(|| crate::container::encode_with_wiring(&members, &wiring)))
}

fn map_slot(slot: &SlotPlugin, map: Map) -> Mapped {
    match slot.name.as_str() {
        CONTAINER => map_container(&slot.state, map),
        os_flp::wrapper::WRAPPER => map_wrapped(&slot.state, map),
        _ => Ok(None),
    }
}

/// Visits the files of the mixer's effects; a callback returning no replacement leaves the slot as it is.
pub(crate) fn visit_slots(project: &mut Project, map: Map) -> Result<(), &'static str> {
    for slot in project.mixer.iter_mut().flat_map(|track| &mut track.slots).flatten() {
        if let Some(state) = map_slot(slot, map)? {
            slot.state = state;
        }
    }
    Ok(())
}

/// The files of the mixer's effects in `project`.
pub(crate) fn slot_files(project: &Project, inspect: &mut dyn FnMut(&str)) {
    for slot in project.mixer.iter().flat_map(|track| &track.slots).flatten() {
        let _ = map_slot(slot, &mut |path, _| {
            inspect(path);
            None
        });
    }
}

/// The running plugins that keep files in a state only this module knows, and their states: those in the mixer and in
/// containers, and the instruments with no other way to tell (`project_files::visit_project_media` asks the rest).
fn live(plugins: &Plugins) -> impl Iterator<Item = (usize, String, Vec<u8>)> + '_ {
    use crate::{drums::LEMON_DRUMS, osc3::LEMON_TRIO, plugins::LEMON_SAMPLER, slicer::LEMON_SLICER, soundfont::LEMON_SOUNDFONT};
    let asked = [LEMON_SAMPLER, LEMON_TRIO, LEMON_SLICER, LEMON_DRUMS, LEMON_SOUNDFONT];
    plugins.hosted.iter().filter_map(move |(&key, hosted)| {
        let plugin = hosted.lock_for_state()?;
        let name = plugin.desc().name.clone();
        let ours = crate::project_plugins::is_builtin(plugin.desc()) && has_files(&name);
        (ours && (key >= FX_KEY || !asked.contains(&name.as_str()))).then_some(())?;
        Some((key, name, plugin.save_state()?))
    })
}

/// The files those plugins use now, with the rack row of an instrument.
pub(crate) fn live_files(plugins: &Plugins, inspect: &mut dyn FnMut(Option<usize>, &str)) {
    for (key, name, state) in live(plugins) {
        let _ = map_state(&name, &state, &mut |path, _| {
            inspect((key < FX_KEY).then_some(key), path);
            None
        });
    }
}

/// Files were moved: the running plugins take them from where they are now.
pub(crate) fn follow(plugins: &Plugins, moved: &std::collections::HashMap<String, String>) {
    for (key, name, state) in live(plugins) {
        if let Ok(Some(state)) = map_state(&name, &state, &mut |path, _| moved.get(path).cloned()) {
            plugins.set_state(key, &state);
        }
    }
}

/// Whether plugin `name` can hold a path at all: the states of the others, which can be large, are not read.
fn has_files(name: &str) -> bool {
    use crate::{drums::LEMON_DRUMS, osc3::LEMON_TRIO, plugins::LEMON_SAMPLER, slicer::LEMON_SLICER, soundfont::LEMON_SOUNDFONT};
    [LEMON_SAMPLER, LEMON_TRIO, LEMON_SLICER, LEMON_DRUMS, LEMON_SOUNDFONT].contains(&name)
        || lemon_instruments::named(name).is_some()
        || lemon_small_fx::params::WITH_FILE.contains(&name)
}

/// A state about to go into plugin `name`, with the files that are not where it says taken from the project's folders:
/// one kept beside the project (`./name`), or one that moved along with it. Plugins load on threads that know no
/// project, so they need the whole path.
pub(crate) fn found(name: &str, state: &[u8]) -> Option<Vec<u8>> {
    if !has_files(name) {
        return None;
    }
    let folders = os_engine::sample::search_folders();
    let library = os_engine::SampleLibrary::new(None);
    map_state(name, state, &mut |stored, _| {
        let literal = Path::new(stored);
        let relative = os_engine::sample::project_relative_path(stored).is_some();
        if !relative && os_engine::sample::reachable(literal) && literal.exists() {
            return None;
        }
        // The longest end of the path that is in one of the folders: "Kit/Snares/A.wav" before "A.wav".
        let parts: Vec<&str> = stored.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let end = (parts.len().saturating_sub(4)..parts.len().saturating_sub(1)).filter(|_| !relative).find_map(|at| {
            let end = &parts[at..];
            if end.iter().any(|p| matches!(*p, "." | "..") || p.contains(':')) {
                return None;
            }
            os_engine::sample::in_search_folders(&folders, &end.iter().collect::<PathBuf>())
        });
        // Never the place itself: the plugin would look there. Its name says what is missing.
        let unknown = os_paths::stranger(literal).then(|| PathBuf::from(parts.last().copied().unwrap_or_default()));
        end.or_else(|| library.resolve(stored).filter(|p| os_engine::sample::reachable(p) && p.exists())).or(unknown)?.into_os_string().into_string().ok()
    }).ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project_files, project_io, session::Session, settings_file::SettingsStore};

    const EFFECTS: [&str; 5] = [
        lemon_small_fx::convolver::NAME, lemon_small_fx::turntable::NAME, lemon_small_fx::video_player::NAME, lemon_small_fx::web_notebook::NAME,
        lemon_small_fx::midi_synth::NAME,
    ];

    fn session(project: Project) -> Session {
        let mut s = Session::new(project, crate::transport::Transport::new(None), SettingsStore::memory());
        s.plugins = Plugins::builtins();
        s.plugins.set_rate(48000);
        s
    }

    /// A plugin's first state, playing `path`.
    fn playing(plugins: &mut Plugins, name: &str, path: &str) -> Vec<u8> {
        let state = |made: Result<(os_host::SharedPlugin, String), String>| made.unwrap().0.lock().unwrap().save_state_now().unwrap();
        let blank = if let Some(i) = plugins.effects.iter().position(|a| a.desc.name == name) {
            state(plugins.instantiate_effect(i, None))
        } else {
            let i = plugins.index_of(name).unwrap();
            state(plugins.instantiate(i, None))
        };
        if let Some(entry) = lemon_instruments::named(name) {
            return (entry.with_sample)(&blank, path);
        }
        if let Some(set) = crate::plugins::with_sample_path(&blank, path).filter(|_| name == crate::plugins::LEMON_SAMPLER) {
            return set;
        }
        // Through the plugin's own bytes: a new one names no file that could be replaced.
        let (_, json) = os_hostlink::state::json(&blank);
        let mut value: serde_json::Value = serde_json::from_slice(json).unwrap();
        let field = value["fields"]["state"].as_str().unwrap().trim_matches('"').to_owned();
        let hex: String = path.bytes().map(|b| format!("{b:02x}")).collect();
        let built_in: String = ":hall".bytes().map(|b| format!("{b:02x}")).collect();
        let raw = if name == lemon_small_fx::web_notebook::NAME {
            format!("01000000{:02x}{hex}", path.len())
        } else {
            format!("{}{hex}", field.strip_suffix(&built_in).unwrap_or(&field))
        };
        value["fields"]["state"] = format!("\"{raw}\"").into();
        serde_json::to_vec(&value).unwrap()
    }

    fn files_of(name: &str, state: &[u8]) -> Vec<String> {
        let mut found = Vec::new();
        map_state(name, state, &mut |path, _| {
            found.push(path.to_owned());
            None
        }).unwrap();
        found
    }

    fn live_of(s: &Session) -> Vec<PathBuf> {
        let mut found = Vec::new();
        live_files(&s.plugins, &mut |_, path| found.push(PathBuf::from(path)));
        found.sort();
        found.dedup();
        found
    }

    /// Effects in the mixer, a container on a channel and one in the mixer, and an instrument: a clean-up keeps their
    /// files, a zip holds them, and they play from beside the project there, and again after its folder moved.
    #[test]
    fn effects_and_containers_keep_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let samples = dir.path().join("Samples");
        std::fs::create_dir_all(&samples).unwrap();
        let mut made = Vec::new();
        let mut file = |name: &str| {
            let path = samples.join(name);
            std::fs::write(&path, name).unwrap();
            made.push(path.clone());
            path.to_str().unwrap().to_owned()
        };
        let mut s = session(crate::projects::test_project());
        s.project.get_mut().channels.truncate(1);
        // The effects in slots of their own.
        for (k, (name, end)) in EFFECTS.iter().zip(["wav", "wav", "mp4", "html", "sf2"]).enumerate() {
            let state = playing(&mut s.plugins, name, &file(&format!("{k}.{end}")));
            let index = s.plugins.effects.iter().position(|a| a.desc.name == *name).unwrap();
            s.project.get_mut().mixer[1].slots[k] = Some(SlotPlugin { id: os_model::Id::NONE, name: os_flp::wrapper::WRAPPER.into(), state: Vec::new() });
            let track = s.project.mixer[1].index;
            s.plugins.create_effect(track, k as u8, index, Some(&state)).unwrap();
        }
        // An instrument, in a channel.
        let synth = "Lemon Chop";
        let state = playing(&mut s.plugins, synth, &file("loop.wav"));
        let row = crate::projects::add_plugin_channel(s.project.get_mut(), synth);
        let index = s.plugins.index_of(synth).unwrap();
        s.plugins.create_with(row, index, Some(&state)).unwrap();
        s.hosted_rows.push(row);
        // The containers.
        let mut member = |plugins: &mut Plugins, name: &str, id: u32, path: &str| {
            let effect = plugins.effects.iter().find(|a| a.desc.name == name).map(|a| a.desc.clone());
            let desc = effect.clone().unwrap_or_else(|| plugins.available[plugins.index_of(name).unwrap()].desc.clone());
            let state = playing(plugins, name, path);
            crate::container::Member { id, instrument: effect.is_none(), uid: desc.uid(), name: name.into(), wet: 1.0, state, ..Default::default() }
        };
        let fx = crate::container::encode(&[member(&mut s.plugins, EFFECTS[0], 1, &file("inside.wav"))]);
        s.project.get_mut().mixer[1].slots[6] = Some(SlotPlugin { id: os_model::Id::NONE, name: CONTAINER.into(), state: fx });
        let layers = [(crate::plugins::LEMON_SAMPLER, "layer.wav"), ("Lemon Chop", "chop.wav")];
        let list: Vec<_> = layers.iter().enumerate().map(|(k, (name, wave))| member(&mut s.plugins, name, k as u32 + 1, &file(wave))).collect();
        let mut channel = s.project.channels[row].clone();
        (channel.id, channel.index, channel.plugin) = (os_model::Id::NONE, 40, Some(CONTAINER.into()));
        channel.plugin_state = Some(crate::container::encode(&list));
        s.project.get_mut().channels.push(channel);
        made.sort();

        let extra = samples.join("unused.wav");
        std::fs::write(&extra, "").unwrap();
        let unused = |s: &Session| project_files::unused_files(dir.path(), &project_files::media_files(s));
        assert_eq!(unused(&s), vec![extra.clone()], "a clean-up leaves what plays");
        crate::container::sync_containers_in(&mut s);
        assert_eq!(live_of(&s), made);
        assert_eq!(unused(&s), vec![extra.clone()]);

        // Into a zip, and out of it on a computer without the originals.
        let mut pack = crate::zipped::Pack { project: "Song.lemon".into(), ..Default::default() };
        let (settings, before, copy) = (SettingsStore::memory(), s.project.clone(), dir.path().join("Copy.lemon"));
        project_io::write_in(&mut s, &copy, before, Vec::new(), project_io::WriteKind::Archive, &mut |p| pack.gather(&settings, p).unwrap()).0.unwrap();
        let mut packed: Vec<_> = pack.files.iter().map(|f| f.0.clone()).collect();
        packed.sort();
        assert_eq!((packed, pack.missing.len()), (made.clone(), 0));
        let zip = dir.path().join("there").join("Song.zip");
        std::fs::create_dir_all(zip.parent().unwrap()).unwrap();
        let (done, total) = Default::default();
        crate::zipped::write_zip(&zip, &std::fs::read(&copy).unwrap(), &pack, &done, &total).unwrap();
        std::fs::remove_dir_all(&samples).unwrap();
        let opened = crate::zipped::unzip(&zip, None, &done, &total).unwrap();
        let open = |path: &Path| {
            let (_, project, _) = project_io::read(path).unwrap();
            let folder = path.parent().unwrap().to_owned();
            os_engine::sample::set_thread_search_folders(vec![folder.clone()]);
            let mut s = session(project);
            crate::project_plugins::sync_wrapped(&mut s);
            crate::container::sync_containers_in(&mut s);
            let files = live_of(&s);
            assert_eq!(files.len(), made.len());
            assert!(files.iter().all(|f| f.is_file() && f.parent() == Some(&folder)), "{files:?}");
            s
        };
        let mut s = open(&opened);
        // Saved there, its folder moved: the paths it holds now are gone, the files are still beside it.
        let before = s.project.clone();
        project_io::write_in(&mut s, &opened, before, Vec::new(), project_io::WriteKind::Project, &mut |_| {}).0.unwrap();
        let moved = dir.path().join("moved");
        std::fs::rename(opened.parent().unwrap(), &moved).unwrap();
        let mut s = open(&moved.join(opened.file_name().unwrap()));
        // The project's folder renamed from here: what plays follows, and so does the saved file.
        s.path = Some(moved.join(opened.file_name().unwrap()));
        let renamed = dir.path().join("renamed");
        let plan = project_files::FolderMedia::plan(&s, &moved, &renamed).unwrap();
        std::fs::rename(&moved, &renamed).unwrap();
        os_engine::sample::set_thread_search_folders(Vec::new());
        let (before, song) = (s.project.clone(), renamed.join(opened.file_name().unwrap()));
        project_io::write_in(&mut s, &song, before, Vec::new(), project_io::WriteKind::FolderRename(&plan), &mut |_| {}).0.unwrap();
        plan.reload(&mut s);
        assert!(live_of(&s).iter().all(|f| f.is_file() && f.parent() == Some(&renamed)));
        let saved = session(project_io::read(&song).unwrap().1);
        let mut used = project_files::media_files(&saved);
        assert!(used.len() >= made.len());
        used.retain(|f| !f.starts_with(&renamed));
        assert!(used.is_empty(), "{used:?}");
        os_engine::sample::set_thread_search_folders(Vec::new());
    }

    /// Undoing a recording puts its file away, unless a plugin plays it.
    #[test]
    fn undo_leaves_a_recording_a_plugin_plays() {
        let dir = tempfile::tempdir().unwrap();
        for used in [false, true] {
            let take = dir.path().join(format!("Take {used}.wav"));
            std::fs::write(&take, "take").unwrap();
            let mut s = session(crate::projects::test_project());
            if used {
                let state = playing(&mut s.plugins, EFFECTS[0], take.to_str().unwrap());
                let index = s.plugins.effects.iter().position(|a| a.desc.name == EFFECTS[0]).unwrap();
                s.plugins.create_effect(1, 0, index, Some(&state)).unwrap();
            }
            crate::history::record(&mut s, crate::one_click::RECORDED, crate::history::Snap::Commands(Vec::new()));
            crate::history::remember_recorded_files(&mut s, [take.clone()]);
            crate::history::undo_in(&mut s).unwrap();
            assert_eq!(take.is_file(), used);
            crate::history::redo_in(&mut s).unwrap();
            assert!(take.is_file());
        }
    }

    /// The drum pads and the SoundFont player in a container, whose states hold their path twice.
    #[test]
    #[cfg(all(feature = "stock-drum-sampler", feature = "stock-soundfont"))]
    fn both_places_of_a_path_change() {
        let mut state = lemon_soundfont::state::State::parse(&lemon_soundfont::params::default_state()).unwrap();
        state.set_path("/a/one.sf2");
        let font = lemon_soundfont::params::plugin_state_from_fl(&state.to_bytes(), "/a/one.sf2");
        let mut pads = lemon_drum_sampler::state::State::parse(&lemon_drum_sampler::params::default_state()).unwrap();
        assert!(pads.load_layer(0, 0, "/a/one.wav"));
        let drums = lemon_drum_sampler::params::plugin_state_from_fl(&pads.to_bytes(), &["/a/one.wav".into()]);
        for (name, state) in [(crate::soundfont::LEMON_SOUNDFONT, font), (crate::drums::LEMON_DRUMS, drums)] {
            assert!(files_of(name, &state).iter().any(|f| f.starts_with("/a/one")), "{name}");
            let new = map_state(name, &state, &mut |path, _| Some(path.replace("/a/one", "/b/two"))).unwrap().unwrap();
            assert!(files_of(name, &new).iter().any(|f| f.starts_with("/b/two")) && !String::from_utf8_lossy(&new).contains("/a/one"), "{name}");
        }
    }

    /// The impulses made here and pages of the web are no files, and what was drawn on an impulse goes along with it.
    #[test]
    fn only_files_are_files() {
        let mut plugins = session(crate::projects::test_project()).plugins;
        assert!(files_of(EFFECTS[0], &playing(&mut plugins, EFFECTS[0], ":plate")).is_empty());
        assert!(files_of(EFFECTS[3], &playing(&mut plugins, EFFECTS[3], "https://example.com/a.html")).is_empty());
        let state = playing(&mut plugins, EFFECTS[0], "/a/hall.wav\0edits");
        assert_eq!(files_of(EFFECTS[0], &state), ["/a/hall.wav"]);
    }

    /// Every built-in plugin given a state whose numbers are all far out of range takes them into its ranges and plays.
    #[test]
    fn states_with_wild_numbers_play() {
        let all = crate::plugins::builtin().into_iter().chain(crate::plugins::builtin_effects());
        for a in all {
            for wild in [1_000_000_000, -1_000_000_000] {
                let plugin = a.lib.clone().create(&a.desc.id).unwrap();
                let mut p = plugin.lock().unwrap();
                p.activate(48_000);
                let state = p.save_state().unwrap();
                let (length_first, json) = os_hostlink::state::json(&state);
                let mut v: serde_json::Value = serde_json::from_slice(json).unwrap();
                for value in v["params"].as_object_mut().unwrap().values_mut().flat_map(|p| p.as_object_mut().unwrap().values_mut()) {
                    if value.is_i64() {
                        *value = wild.into();
                    } else if value.is_f64() {
                        *value = f64::from(wild).into();
                    }
                }
                let json = serde_json::to_vec(&v).unwrap();
                let mut state = if length_first { (json.len() as u64).to_le_bytes().to_vec() } else { Vec::new() };
                state.extend(json);
                p.load_state(&state);
                p.note_on(0, 60, 0.8);
                let (mut l, mut r) = ([0.1f32; 256], [0.1f32; 256]);
                p.process(48_000, &mut l, &mut r);
                p.process_fx(48_000, &mut l, &mut r);
                let kept: serde_json::Value = serde_json::from_slice(os_hostlink::state::json(&p.save_state().unwrap()).1).unwrap();
                for (id, value) in kept["params"].as_object().unwrap() {
                    // Flags are bits: every number is one of theirs.
                    let same = value.as_object().unwrap().values().any(|v| v.as_f64() == Some(f64::from(wild)));
                    assert!(!same || id.ends_with("_flags"), "{} {id}: {value}", a.desc.name);
                }
            }
        }
    }
}
