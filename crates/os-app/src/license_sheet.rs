// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! FILE ▸ Export sound licenses...: a PDF that names every sound file the project uses and its licence, as FL Studio
//! writes one for the sounds of its catalogue. Only the starter library's licence is known here; the user's own files
//! are listed as theirs to check.

use std::collections::BTreeSet;
use std::path::Path;

use crate::app::App;
use crate::dialog::{spans, Kind, Then};
use crate::filedlg::{FileDlg, Mode};

pub const LABEL: &str = "Export sound licenses...";
const TITLE: &str = "Sound licenses";

/// The sounds of the starter library the project uses, and its other sound files, each once.
fn sounds(project: &os_model::Project, library: Option<&Path>) -> (Vec<String>, Vec<String>) {
    let paths: BTreeSet<&str> = project.channels.iter().filter_map(|c| c.sample_path.as_deref()).filter(|p| !p.is_empty()).collect();
    let (mut ours, mut others) = (Vec::new(), Vec::new());
    for p in paths {
        // A project from another computer names that computer's library.
        let marker = format!("/{}/", os_session::library::FOLDER);
        let slashed = p.replace('\\', "/");
        let inside = library.and_then(|l| Path::new(p).strip_prefix(l).ok()).map(|r| r.to_string_lossy().into_owned());
        match inside.or_else(|| slashed.split_once(&marker).map(|(_, r)| r.to_string())) {
            Some(r) => ours.push(r),
            None => others.push(p.to_string()),
        }
    }
    (ours, others)
}

fn lines(name: &str, ours: &[String], others: &[String]) -> Vec<(bool, String)> {
    let mut v = vec![(true, format!("Sounds used in {name}")), (false, format!("Written by Lemon Studio on {}", chrono::Local::now().format("%Y-%m-%d"))), (false, String::new())];
    if !ours.is_empty() {
        v.push((true, format!("Lemon Studio starter library ({})", ours.len())));
        v.push((false, "CC0 1.0, public domain: free in any music, sold or not, with no credit needed.".into()));
        v.push((false, "https://creativecommons.org/publicdomain/zero/1.0/".into()));
        v.extend(ours.iter().map(|p| (false, format!("    {p}"))));
        v.push((false, String::new()));
    }
    if !others.is_empty() {
        v.push((true, format!("Other files ({})", others.len())));
        v.push((false, "Lemon Studio does not know their license. Check it where you got them.".into()));
        v.extend(others.iter().map(|p| (false, format!("    {p}"))));
    }
    v
}

pub fn open(app: &mut App) {
    let s = &app.state;
    let (ours, others) = sounds(&s.session.project, os_session::library::root().as_deref());
    if ours.is_empty() && others.is_empty() {
        return app.tell(Kind::Info, TITLE, spans(&["This project uses no sound files."]));
    }
    let path = s.session.path.as_deref();
    let name = path.and_then(Path::file_stem).map_or_else(|| "Untitled".to_string(), |n| n.to_string_lossy().into_owned());
    let pdf = crate::score_sheet::text_pdf(&lines(&name, &ours, &others));
    let dlg = FileDlg::new(Mode::Save, TITLE, "sound licenses", Then::ScoreSheet(pdf.into()))
        .filter("PDF document", &["pdf"])
        .start(path.and_then(Path::parent))
        .name(&format!("{name} sound licenses.pdf"));
    app.file_dialog(dlg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_listed_once_under_its_license() {
        let mut p = os_session::projects::test_project();
        let lib = format!("C:\\Users\\me\\{}\\Drums\\Kicks\\Kick House.wav", os_session::library::FOLDER);
        p.channels[0].sample_path = Some(lib.clone());
        p.channels[1].sample_path = Some(lib);
        p.channels[2].sample_path = Some("/home/me/My (own) hat.wav".into());
        let (ours, others) = sounds(&p, None);
        assert_eq!(ours, ["Drums/Kicks/Kick House.wav"]);
        assert_eq!(others, ["/home/me/My (own) hat.wav"]);
        let pdf = String::from_utf8(crate::score_sheet::text_pdf(&lines("Song", &ours, &others))).unwrap();
        assert!(pdf.contains("CC0 1.0") && pdf.contains("Kick House.wav") && pdf.contains("My \\(own\\) hat.wav"));
        let many: Vec<String> = (0..200).map(|i| format!("{i}.wav")).collect();
        assert!(String::from_utf8(crate::score_sheet::text_pdf(&lines("Song", &many, &[]))).unwrap().contains("/Count 4"));
    }
}
