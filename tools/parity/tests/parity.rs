// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Fails when something that was as FL Studio's manual describes no longer is, or when a reference render differs. In a
//! file of its own, with one test, because it sets the process's settings folder.

use std::path::{Path, PathBuf};

use parity::lab::Lab;
use parity::{references, report};

#[test]
fn nothing_moved_away_from_fl_studio() {
    let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join("parity");
    let lab = Lab::new(&out).unwrap();
    parity::own_settings(&out);
    let folder = std::env::var_os(references::FOLDER_VARIABLE).map(PathBuf::from);
    if folder.is_none() {
        eprintln!("{} not set: nothing is compared with FL Studio's own exports", references::FOLDER_VARIABLE);
    }
    let cases = folder.map(|dir| references::run(&dir, &out.join("references")).unwrap());
    let report = report::run(&lab, cases);
    std::fs::write(out.join("report.md"), report.markdown()).unwrap();

    let mut failures: Vec<String> =
        report.regressions().iter().map(|r| format!("{}: FL Studio: {}. Measured: {}", r.check.id, r.check.expected, r.measured)).collect();
    failures.extend(report.references.iter().flatten().filter(|c| !c.passes()).map(|c| format!("reference {}: {:?}", c.name, c.result)));
    assert!(failures.is_empty(), "not as FL Studio (docs/fl-parity.md):\n{}", failures.join("\n"));
    for id in report.closed() {
        eprintln!("closed: {id}. Take it out of the known gaps: cargo run -p parity -- --update-gaps");
    }
}
