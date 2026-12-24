// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Reference renders: projects with FL Studio's own export beside each, `<name>.flp` and `<name>.wav`. They are the
//! only proof of a match. The folder is not part of the repository (project files and audio never are); see
//! `docs/fl-parity.md` for how to make one.
//!
//! A text file `<name>.parity` beside a pair says how close it has to come: `exact`, `null` (the default) or
//! `spectrum` ([`crate::compare::Require`]).

use std::path::{Path, PathBuf};

use crate::compare::{Audio, Difference, Require, compare};
use crate::lab;

/// Names the folder of references for the program and its test.
pub const FOLDER_VARIABLE: &str = "OPENSTUDIO_FL_REFERENCES";

pub struct Case {
    pub name: String,
    pub require: Require,
    pub result: Result<Difference, String>,
}

impl Case {
    pub fn passes(&self) -> bool {
        self.result.as_ref().is_ok_and(|d| self.require.met(d))
    }
}

/// The project files under `dir` with an export beside them, in name order.
pub fn pairs(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|e| format!("{}: {e}", folder.display()))? {
            let entry = entry.map_err(|e| format!("{}: {e}", folder.display()))?;
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                folders.push(path);
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("flp")) && path.with_extension("wav").is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Exports every project of `dir` at its reference's rate into `out` and compares the two.
pub fn run(dir: &Path, out: &Path) -> Result<Vec<Case>, String> {
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let cases = pairs(dir)?.into_iter().enumerate().map(|(k, project)| {
        let name = project.strip_prefix(dir).unwrap_or(&project).with_extension("").to_string_lossy().into_owned();
        let wanted = std::fs::read_to_string(project.with_extension("parity"));
        let (require, wrong) = match wanted.as_deref().map(Require::parse) {
            Ok(Ok(r)) => (r, None),
            Ok(Err(e)) => (Require::Null, Some(e)),
            Err(_) => (Require::Null, None),
        };
        let result = match wrong {
            Some(e) => Err(e),
            None => Audio::load(&project.with_extension("wav")).and_then(|reference| {
                let ours = lab::export(&project, &out.join(format!("{k}.wav")), reference.rate)?;
                compare(&reference, &ours)
            }),
        };
        Case { name, require, result }
    });
    Ok(cases.collect())
}
