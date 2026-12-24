// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Runs the checks, holds them against the list of known gaps, and writes the report.

use std::collections::BTreeSet;
use std::fmt::Write;

use crate::checks::{AREAS, Check, Kind};
use crate::lab::Lab;
use crate::references::Case;

/// The checks that fail today, one per line with the reason. A check outside it that fails is a regression.
pub const KNOWN_GAPS: &str = include_str!("../data/known-gaps.txt");
pub const KNOWN_GAPS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/data/known-gaps.txt");

pub struct Row {
    pub check: Check,
    pub pass: bool,
    pub measured: String,
}

pub struct Report {
    pub rows: Vec<Row>,
    /// `None` when no folder of reference renders was given.
    pub references: Option<Vec<Case>>,
}

pub fn known_gaps() -> BTreeSet<&'static str> {
    KNOWN_GAPS.lines().filter_map(|l| l.split('#').next()).map(str::trim).filter(|l| !l.is_empty()).collect()
}

pub fn run(lab: &Lab, references: Option<Vec<Case>>) -> Report {
    let rows = crate::checks::all()
        .into_iter()
        .map(|check| {
            lab.begin(&check.id);
            match (check.measure)(lab) {
                Ok(o) => Row { pass: o.pass, measured: o.measured, check },
                Err(e) => Row { pass: false, measured: format!("could not be measured: {e}"), check },
            }
        })
        .collect();
    Report { rows, references }
}

impl Report {
    /// Checks that fail and are not known to.
    pub fn regressions(&self) -> Vec<&Row> {
        let known = known_gaps();
        self.rows.iter().filter(|r| !r.pass && !known.contains(r.check.id.as_str())).collect()
    }

    /// Known gaps that pass now, or are no check any more: lines to take out of the list.
    pub fn closed(&self) -> Vec<&'static str> {
        known_gaps().into_iter().filter(|id| !self.rows.iter().any(|r| r.check.id == *id && !r.pass)).collect()
    }

    /// The list of known gaps as it should be now.
    pub fn gaps_file(&self) -> String {
        let mut out: String = KNOWN_GAPS.lines().take_while(|l| l.starts_with('#')).flat_map(|l| [l, "\n"]).collect();
        for r in self.rows.iter().filter(|r| !r.pass) {
            let _ = writeln!(out, "{} # {}", r.check.id, r.measured);
        }
        out
    }

    pub fn markdown(&self) -> String {
        let mut out = String::from("# FL Studio parity, measured\n\n## Proven: compared with FL Studio's own exports\n\n");
        match &self.references {
            None => out.push_str("Nothing. No reference exports were given, so no sound here is proven to match FL Studio.\n"),
            Some(cases) if cases.is_empty() => out.push_str("Nothing. The folder holds no project with an export beside it.\n"),
            Some(cases) => {
                let passed = cases.iter().filter(|c| c.passes()).count();
                let _ = writeln!(out, "{passed} of {} projects match.\n", cases.len());
                out.push_str("| Project | Result | Null | Null after level and delay | Level | Delay | Spectrum | Length |\n|---|---|--:|--:|--:|--:|--:|--:|\n");
                for c in cases {
                    let verdict = if c.passes() { "pass" } else { "FAIL" };
                    let _ = match &c.result {
                        Ok(d) => writeln!(
                            out,
                            "| {} | {verdict} ({:?}) | {:.1} dB | {:.1} dB | {:+.2} dB | {} frames | {:.2} dB | {:+.2} s |",
                            cell(&c.name), c.require, d.null_db, d.shape_db, d.gain_db, d.lag, d.spectrum_db, d.length_s
                        ),
                        Err(e) => writeln!(out, "| {} | {verdict}: {} | | | | | | |", cell(&c.name), cell(e)),
                    };
                }
            }
        }
        out.push_str(
            "\n## Documented only: compared with Image-Line's public manual\n\n\"Behaves\" checks ran the feature and measured it. \
             \"Exists\" checks only found that it is there, which says nothing about its sound.\n\n| Area | Behaves as documented | Exists |\n|---|--:|--:|\n",
        );
        let count = |area: Option<&str>, kind: Kind| {
            let rows = || self.rows.iter().filter(|r| r.check.kind == kind && area.is_none_or(|a| r.check.area == a));
            match rows().count() {
                0 => "not checked".to_string(),
                n => format!("{} of {n}", rows().filter(|r| r.pass).count()),
            }
        };
        for area in AREAS {
            let _ = writeln!(out, "| {area} | {} | {} |", count(Some(area), Kind::Behaves), count(Some(area), Kind::Exists));
        }
        let _ = writeln!(out, "| **All** | **{}** | **{}** |", count(None, Kind::Behaves), count(None, Kind::Exists));
        for (title, pass) in [("Failing", false), ("Passing", true)] {
            let _ = writeln!(out, "\n### {title}\n\n| Check | FL Studio | Measured | Kind |\n|---|---|---|---|");
            for r in self.rows.iter().filter(|r| r.pass == pass) {
                let kind = if r.check.kind == Kind::Behaves { "behaves" } else { "exists" };
                let _ = writeln!(out, "| `{}` | [{}]({}) | {} | {kind} |", r.check.id, cell(&r.check.expected), r.check.source, cell(&r.measured));
            }
        }
        out
    }
}

/// Text that stays in its table cell.
fn cell(s: &str) -> String {
    s.replace('|', "\\|").replace(['\n', '\r'], " ")
}
