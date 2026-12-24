// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Save and back up, and Settings ▸ File ▸ Backup's check for it on every save: the project and its samples in a
//! .zip in a folder of the user's choice. FL sends that zip to its own cloud storage; Lemon Studio has none, so the
//! folder can be one that Dropbox, OneDrive or the like keeps in the cloud, or on another drive. Opening the zip opens
//! the project.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::app::App;
use crate::dialog::Then;
use crate::filedlg::{FileDlg, Mode};
use crate::prefs::BACKUP_ZIP;

pub const LABEL: &str = "Save and back up";
/// The settings.txt key of the folder.
const FOLDER_KEY: &str = "backup_zip_folder";
/// The zips kept of one project; the oldest beyond them go.
const KEPT: usize = 10;
/// How long closing Lemon Studio waits for a zip being written.
const LAST_WAIT: Duration = Duration::from_secs(60);

fn folder(app: &App) -> Option<PathBuf> {
    app.state.session.settings.get(FOLDER_KEY).map(PathBuf::from).filter(|d| d.is_dir())
}

/// `every`: asked by the check, which goes on once a folder is chosen; else by Save and back up.
fn ask_folder(app: &mut App, every: bool) {
    let start = folder(app);
    app.file_dialog(FileDlg::new(Mode::Folder, "Folder for zipped backups", "zipped backups", Then::BackupZip(every)).start(start.as_deref()));
}

pub fn folder_chosen(app: &mut App, dir: &Path, every: bool) {
    app.state.session.settings.write(FOLDER_KEY, &dir.to_string_lossy());
    if every {
        app.pref_toggle(BACKUP_ZIP.label);
        app.state.message = Some(os_lang::tr!("Every save also puts a zipped copy in {}", dir.display()));
        app.invalidate();
    } else {
        save(app);
    }
}

/// The check was clicked: ticking it asks for the folder.
pub fn toggle(app: &mut App) {
    if app.state.session.settings.check(&BACKUP_ZIP) {
        app.pref_toggle(BACKUP_ZIP.label);
    } else {
        ask_folder(app, true);
    }
}

/// FILE ▸ Save and back up. A project without a file yet is saved first, by name.
pub fn save(app: &mut App) {
    if folder(app).is_none() {
        return ask_folder(app, false);
    }
    let Some(path) = app.state.session.path.clone().filter(|p| crate::project_files::is_project(p) && !crate::project_files::is_flp(p)) else {
        app.state.message = Some("Save the project first, then back it up".into());
        return app.save(false);
    };
    if app.save_to_result(path) && !app.state.session.settings.check(&BACKUP_ZIP) {
        write(app);
    }
}

/// The project was saved by hand.
pub fn saved(app: &mut App) {
    if app.state.session.settings.check(&BACKUP_ZIP) {
        write(app);
    }
}

fn write(app: &mut App) {
    let Some(dir) = folder(app) else {
        app.state.message = Some("Saved, but not backed up: the folder for zipped backups is not there".into());
        return;
    };
    if app.state.session.zipping.is_some() {
        app.state.message = Some("Saved, but not backed up: another zip is being written".into());
        return;
    }
    let name = crate::backup::project_name(app.state.session.path.as_deref());
    let zip = dir.join(file_name(&name, chrono::Local::now().naive_local()));
    prune(&dir, &name, &zip);
    crate::zipped_ui::export(app, zip);
}

/// "<name> (backup 2026-12-24 18.05.09).zip": in the order of time.
fn file_name(name: &str, t: chrono::NaiveDateTime) -> String {
    format!("{name} (backup {}).zip", t.format("%Y-%m-%d %H.%M.%S"))
}

/// Whether `file` is a zip this wrote for project `name`.
fn is_backup(file: &str, name: &str) -> bool {
    file.strip_prefix(name)
        .and_then(|r| r.strip_prefix(" (backup "))
        .and_then(|r| r.strip_suffix(").zip"))
        .is_some_and(|t| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H.%M.%S").is_ok())
}

/// Deletes the project's oldest zips, so that with `new` there are `KEPT`.
fn prune(dir: &Path, name: &str, new: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut old: Vec<PathBuf> = entries.flatten().filter(|e| e.file_name().to_str().is_some_and(|f| is_backup(f, name))).map(|e| e.path()).filter(|p| p != new).collect();
    old.sort();
    let extra = (old.len() + 1).saturating_sub(KEPT);
    for p in &old[..extra] {
        let _ = std::fs::remove_file(p);
    }
}

/// Lemon Studio is closing: a zip being written is finished first.
pub fn finish(app: &mut App) {
    let limit = Instant::now() + LAST_WAIT;
    while app.state.session.zipping.as_ref().is_some_and(|z| z.job == crate::zipped::Job::Export) && Instant::now() < limit {
        crate::zipped_ui::tick(app);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zips(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        v.sort();
        v
    }

    /// Save and back up writes the project and a zip that opens; with the check on each save does. The oldest of the
    /// project's zips go, other files stay.
    #[test]
    fn saves_leave_zips() {
        let root = tempfile::tempdir().unwrap();
        let out = root.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let mut app = App::new(None);
        let song = root.path().join("Song.lemon");
        assert!(app.save_to_result(song.clone()));
        finish(&mut app);
        assert!(zips(&out).is_empty(), "off to begin with");

        for i in 0..KEPT {
            std::fs::write(out.join(format!("Song (backup 2020-01-01 10.00.{i:02}).zip")), "old").unwrap();
        }
        for other in ["Song (mine).zip", "Song 2 (backup 2020-01-01 10.00.00).zip"] {
            std::fs::write(out.join(other), "other").unwrap();
        }
        folder_chosen(&mut app, &out, false);
        finish(&mut app);
        let v = zips(&out);
        assert_eq!(v.len(), KEPT + 2, "{v:?}");
        assert!(!v.contains(&"Song (backup 2020-01-01 10.00.00).zip".into()), "the oldest went");
        assert!(v.contains(&"Song (mine).zip".into()) && v.contains(&"Song 2 (backup 2020-01-01 10.00.00).zip".into()));
        let new = v.iter().filter(|f| is_backup(f, "Song")).next_back().unwrap();
        let (done, total) = Default::default();
        let project = crate::zipped::unzip(&out.join(new), None, &done, &total).unwrap();
        assert_eq!(project.file_name().unwrap(), "Song.lemon");

        std::fs::remove_file(out.join(new)).unwrap();
        folder_chosen(&mut app, &out, true);
        assert!(app.state.session.settings.check(&BACKUP_ZIP));
        assert!(app.save_to_result(song));
        finish(&mut app);
        assert!(zips(&out).iter().any(|f| is_backup(f, "Song") && !f.contains("2020-")), "{:?}", zips(&out));
        toggle(&mut app);
        assert!(!app.state.session.settings.check(&BACKUP_ZIP));
    }
}
