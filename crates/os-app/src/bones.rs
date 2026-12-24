// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Export project bones...: every instrument's and effect's settings as preset files and every pattern's notes
//! as score files, for use in another project. FILE ▸ Export project data files...: the samples the project uses, and
//! the same presets, copied into one folder. Both ask for a folder and make a new one in it named after the project, so
//! nothing that is there is written over (FL writes into the folder chosen itself).

use std::path::{Path, PathBuf};

use os_flp::score::Score;

use crate::app::{App, State};
use crate::dialog::Then;
use crate::filedlg::{FileDlg, Mode};
use crate::playlist::file_safe;

pub const BONES_LABEL: &str = "Export project bones...";
pub const DATA_LABEL: &str = "Export project data files...";

/// The folder picker for the bones, or for the data files.
pub fn choose(app: &mut App, data: bool) {
    let start = app.state.session.path.as_deref().and_then(Path::parent).map(Path::to_path_buf);
    let (title, remember) = if data { ("Export project data files to", "project data") } else { ("Export project bones to", "project bones") };
    app.file_dialog(FileDlg::new(Mode::Folder, title, remember, Then::Bones(data)).start(start.as_deref()));
}

/// The folder was picked.
pub fn chosen(app: &mut App, root: PathBuf, data: bool) {
    if data {
        return crate::zipped_ui::export_data(app, &root);
    }
    let dir = new_folder(&app.state, &root, "bones");
    app.state.message = Some(match write(&app.state, &dir) {
        Ok((presets, scores)) => os_lang::tr!("Exported {} presets and {} scores to {}", presets, scores, dir.display()),
        Err(e) => os_lang::tr!("Export project bones failed: {}", e),
    });
    app.invalidate();
}

/// A folder in `root` that is not there yet: "<project> <what>", then "<project> <what> (2)" and on.
pub fn new_folder(s: &State, root: &Path, what: &str) -> PathBuf {
    let base = format!("{} {what}", file_safe(&crate::backup::project_name(s.session.path.as_deref())));
    std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base} ({n})")))
        .map(|n| root.join(n))
        .find(|d| !d.exists())
        .expect("a free name")
}

fn write(s: &State, dir: &Path) -> Result<(usize, usize), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let presets = write_presets(s, dir)?;
    let scores = write_scores(s, dir)?;
    let nfo = format!("Title={}\n", crate::backup::project_name(s.session.path.as_deref()));
    // The browser reads about a folder in the .nfo beside it, which FL's bones have too.
    let mut path = dir.as_os_str().to_owned();
    path.push(".nfo");
    std::fs::write(&path, nfo).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok((presets, scores))
}

/// The settings of every plugin, in "Channels" and "Mixer". A number leads each name: names repeat.
pub fn write_presets(s: &State, dir: &Path) -> Result<usize, String> {
    let ses = &s.session;
    let mut todo: Vec<(usize, PathBuf)> = (0..ses.project.channels.len())
        .map(|r| (r, dir.join("Channels").join(file_safe(&format!("{:02} {}", r + 1, crate::edit::rack::channel_name(ses, r))))))
        .collect();
    for (t, track) in ses.project.mixer.iter().enumerate() {
        for slot in 0..os_model::MAX_FX_SLOTS {
            let key = os_session::plugins::fx_key(t as u16, slot as u8);
            let Some(d) = ses.plugins.descriptor(key) else { continue };
            let track = track.name.clone().unwrap_or_else(|| crate::plugin_window::track_name(t as u16));
            todo.push((key, dir.join("Mixer").join(file_safe(&format!("{t:03} {track} - {:02} {}", slot + 1, d.name)))));
        }
    }
    let mut n = 0;
    for (key, path) in todo {
        let (Some(h), Some(state)) = (crate::presets_ui::header(s, key), ses.plugins.state(key)) else { continue };
        let mut path = path.into_os_string();
        path.push(format!(".{}", crate::presets::EXT));
        crate::presets::save(Path::new(&path), &h, &state).map_err(|e| format!("{}: {e}", path.display()))?;
        n += 1;
    }
    Ok(n)
}

/// Each channel's notes in each pattern, in "Scores".
fn write_scores(s: &State, dir: &Path) -> Result<usize, String> {
    let ses = &s.session;
    let p = &ses.project;
    let dir = dir.join("Scores");
    let mut n = 0;
    for pat in &p.patterns {
        for (r, ch) in p.channels.iter().enumerate() {
            let notes: Vec<_> = pat.notes.iter().filter(|n| n.channel == ch.index).copied().collect();
            if notes.is_empty() {
                continue;
            }
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let name = format!("{:03} {} - {:02} {}", pat.number, crate::edit::patterns::name_of(ses, pat.number), r + 1, crate::edit::rack::channel_name(ses, r));
            crate::piano_score::save(&Score { notes, ppq: p.ppq }, &dir.join(format!("{}.fsc", file_safe(&name))))?;
            n += 1;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(dir: &Path) -> Vec<String> {
        let mut v = Vec::new();
        let mut todo = vec![dir.to_path_buf()];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                if e.path().is_dir() {
                    todo.push(e.path());
                } else {
                    v.push(e.path().strip_prefix(dir).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        v.sort();
        v
    }

    /// The bones hold each instrument's preset and each channel's notes by pattern; what they hold opens again. A second
    /// export goes beside the first. The data files hold the samples and the presets.
    #[test]
    fn bones_and_data_files() {
        let root = tempfile::tempdir().unwrap();
        let wave = root.path().join("Kick.wav");
        os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&wave).unwrap(), 44_100, &[0.5; 512]).unwrap();
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        app.state.session.project.get_mut().patterns[0].notes = vec![os_model::Note::step(0, 0), os_model::Note::step(1, 24), os_model::Note::step(1, 48)];
        app.sample_to_channel(wave.to_string_lossy().into_owned(), None);
        app.state.session.plugins = crate::plugins::Plugins::builtins();
        let sampler = app.state.session.plugins.index_of(crate::plugins::LEMON_SAMPLER).unwrap();
        app.state.session.plugins.create(1, sampler).unwrap();
        let notes: usize = app.state.session.project.patterns.iter().map(|p| p.notes.len()).sum();
        chosen(&mut app, root.path().into(), false);
        let dir = root.path().join("untitled bones");
        let found = files(&dir);
        let scores: Vec<_> = found.iter().filter(|f| f.starts_with("Scores/")).collect();
        let read: usize = scores.iter().map(|f| Score::decode(&std::fs::read(dir.join(f)).unwrap()).unwrap().notes.len()).sum();
        assert!(notes > 0 && read == notes, "{read} of {notes} notes in {scores:?}");
        let presets: Vec<_> = found.iter().filter(|f| f.starts_with("Channels/")).collect();
        assert!(!presets.is_empty(), "{found:?}");
        for p in presets {
            assert!(crate::presets::decode(&std::fs::read(dir.join(p)).unwrap()).is_some(), "{p}");
        }
        assert!(root.path().join("untitled bones.nfo").is_file());
        chosen(&mut app, root.path().into(), false);
        assert_eq!(files(&root.path().join("untitled bones (2)")), found);

        chosen(&mut app, root.path().into(), true);
        for _ in 0..500 {
            crate::zipped_ui::tick(&mut app);
            if app.state.session.zipping.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let data = root.path().join("untitled data");
        assert_eq!(std::fs::read(data.join("Kick.wav")).unwrap(), std::fs::read(&wave).unwrap());
        assert!(files(&data).iter().any(|f| f.starts_with("Presets/Channels/")));
    }
}
