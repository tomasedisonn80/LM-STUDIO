// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `cargo run -p parity -- [--references DIR] [--out DIR] [--only NAMES] [--update-gaps]`: measures how closely Lemon Studio matches
//! FL Studio and writes `report.md` into the output folder (`target/parity`), with the project files it rendered.
//! `--only rack.,mixer.solo` runs just the checks whose names start so, prints each and writes nothing.
//! `docs/fl-parity.md` says how to read it and how to make references.
//!
//! Exit code: 0 when nothing got worse, 1 when a check outside `data/known-gaps.txt` or a reference fails, 2 when it
//! could not run.

use std::path::PathBuf;
use std::process::ExitCode;

use parity::lab::Lab;
use parity::{references, report};

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("parity: {e}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let usage = "usage: parity [--references DIR] [--out DIR] [--only NAMES] [--update-gaps] | parity --load [SEED,...] | parity --song [SECONDS] | parity --edit [SECONDS] | parity --presets | parity --preset-map | parity --live [FILE,...]";
    let mut folder = std::env::var_os(references::FOLDER_VARIABLE).map(PathBuf::from);
    let mut out = PathBuf::from("target/parity");
    let mut update = false;
    let mut only = None;
    let mut load = None;
    let (mut sounds, mut map) = (false, false);
    let mut live = None;
    let (mut song, mut edit) = (None, None);
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().map(PathBuf::from).ok_or(usage);
        match a.to_str() {
            Some("--references") => folder = Some(value()?),
            Some("--out") => out = value()?,
            Some("--only") => only = Some(value()?),
            Some("--update-gaps") => update = true,
            Some("--load") => load = Some(args.next().map_or(vec![0, 1, 2], |a| a.to_string_lossy().split(',').filter_map(|s| s.parse().ok()).collect::<Vec<u32>>())),
            Some("--song") => song = Some(seconds(args.next(), 10)),
            Some("--presets") => sounds = true,
            Some("--preset-map") => map = true,
            Some("--live") => live = Some(args.next().map_or(Vec::new(), |a| a.to_string_lossy().split(',').map(PathBuf::from).collect::<Vec<_>>())),
            Some("--edit") => edit = Some(seconds(args.next(), 60)),
            _ => return Err(usage.into()),
        }
    }
    let lab = Lab::new(&out)?;
    parity::own_settings(&out);
    if let Some(seeds) = load {
        return parity::load::run(&out, 4, &seeds);
    }
    if map {
        return parity::preset_map::write(&lab).map(|()| true);
    }
    if sounds {
        return parity::presets::run(&lab);
    }
    if let Some(files) = live {
        return parity::live::run(&lab, 12, &files);
    }
    if let Some(seconds) = song {
        return parity::song::run(&lab, &out, seconds);
    }
    if let Some(seconds) = edit {
        return parity::song::edited(&lab, &out, seconds);
    }
    if let Some(names) = only {
        return Ok(some(&lab, &names.to_string_lossy()));
    }
    let cases = folder.map(|dir| references::run(&dir, &out.join("references"))).transpose()?;
    let report = report::run(&lab, cases);

    let path = out.join("report.md");
    std::fs::write(&path, report.markdown()).map_err(|e| format!("{}: {e}", path.display()))?;
    if update {
        std::fs::write(report::KNOWN_GAPS_PATH, report.gaps_file()).map_err(|e| format!("{}: {e}", report::KNOWN_GAPS_PATH))?;
    }
    let regressions = report.regressions();
    for r in &regressions {
        println!("NOT AS DOCUMENTED {}: FL Studio: {}. Measured: {}", r.check.id, r.check.expected, r.measured);
    }
    for id in report.closed() {
        println!("CLOSED {id}: take it out of the known gaps (--update-gaps)");
    }
    let wrong: Vec<_> = report.references.iter().flatten().filter(|c| !c.passes()).collect();
    for c in &wrong {
        println!("DIFFERS FROM FL STUDIO {}: {:?}", c.name, c.result);
    }
    let passed = report.rows.iter().filter(|r| r.pass).count();
    println!("{passed} of {} documented checks pass. Report: {}", report.rows.len(), path.display());
    Ok((update || regressions.is_empty()) && wrong.is_empty())
}

fn seconds(arg: Option<std::ffi::OsString>, usual: u64) -> u64 {
    arg.and_then(|a| a.to_str()?.parse().ok()).unwrap_or(usual)
}

/// Runs the checks whose names start with one of `names` (separated by commas) and says what each found.
fn some(lab: &Lab, names: &str) -> bool {
    let mut all = true;
    for check in parity::checks::all().iter().filter(|c| names.split(',').any(|n| c.id.starts_with(n))) {
        lab.begin(&check.id);
        let (pass, measured) = (check.measure)(lab).map_or_else(|e| (false, format!("could not be measured: {e}")), |o| (o.pass, o.measured));
        println!("{} {}: {measured}", if pass { "pass" } else { "FAIL" }, check.id);
        all &= pass;
    }
    all
}
