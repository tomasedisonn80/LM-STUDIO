// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `general` and `launchMapPages`.

use super::{Answer, App, Args, NOTHING, events, is, unknown};
use crate::history_ui;
use crate::record::Opt;

/// The scripting interface's version, as `general.getVersion` answers it: the newest whose functions there are.
const API_VERSION: i64 = 45;

pub(super) fn call(app: &mut App, f: &str, a: Args<'_>) -> Answer {
    let session = &app.state.session;
    let history = &session.history;
    match f {
        // Every edit already makes its own undo step.
        "saveUndo" => {
            a.str(0)?;
            NOTHING
        }
        "undo" => step(app, history_ui::ctrl_z),
        "undoUp" => step(app, history_ui::undo),
        "undoDown" => step(app, history_ui::redo),
        "undoUpDown" => {
            let by = a.int(0)?;
            for _ in 0..by.unsigned_abs().min(1000) {
                step(app, if by > 0 { history_ui::undo } else { history_ui::redo })?;
            }
            is(1)
        }
        "restoreUndo" => step(app, history_ui::undo),
        // Position 1 is the newest step; older ones have higher numbers.
        "restoreUndoLevel" | "setUndoHistoryPos" | "setUndoHistoryLast" => {
            let back = usize::try_from(a.int(0)? - 1).unwrap_or(0);
            let to = history.len().saturating_sub(back);
            let message = history_ui::go_to(&mut app.state, to);
            said(app, message);
            if f == "restoreUndoLevel" { is(1) } else { NOTHING }
        }
        "getUndoLevelHint" => is(format!("{}/{}", history.done(), history.len())),
        "getUndoHistoryPos" | "getUndoHistoryLast" => is(history.len() - history.done() + 1),
        "getUndoHistoryCount" => is(history.len()),
        "setUndoHistoryCount" => {
            // The newest steps stay. How many there can be is a setting of the user's.
            let keep = usize::try_from(a.int(0)?).map_err(|_| "The count must be 0 or more")?;
            app.state.session.history.keep(keep);
            app.invalidate();
            NOTHING
        }
        "getRecPPB" => is(session.project.bar_ticks()),
        "getRecPPQ" => is(session.project.ppq),
        "getUseMetronome" => is(crate::metronome::on()),
        "getPrecount" => is(i32::from(Opt::Precount.on(&session.settings))),
        "getChangedFlag" => is(i32::from(session.dirty)),
        "getVersion" => is(API_VERSION),
        "processRECEvent" => events::process(app, a),
        "dumpScoreLog" => {
            let within = std::time::Duration::from_secs(a.int(0)?.clamp(0, 86_400) as u64);
            let message = app.dump_log(within, a.on(1));
            said(app, message);
            NOTHING
        }
        "clearLog" => {
            app.state.session.rec.log.clear();
            NOTHING
        }
        "safeToEdit" => is(!app.modal_open() && app.drag.is_none()),
        "setRecPPQ" => {
            let ppq = u16::try_from(a.int(0)?).map_err(|_| "Not a timebase")?;
            let message = app.set_timebase(ppq);
            said(app, message);
            NOTHING
        }
        "setNumerator" | "setDenominator" => {
            let v = u16::try_from(a.int(0)?).ok().filter(|v| (1..=16).contains(v)).ok_or("A time signature's numbers are from 1 to 16")?;
            let (num, den) = session.project.signature().unwrap_or((4, 4));
            let mut c = crate::control::Command::set_project();
            if let crate::control::Command::SetProject { beats, steps, signature, .. } = &mut c {
                (*beats, *steps) = if f == "setNumerator" { (Some(v), Some(den)) } else { (Some(num), Some(v)) };
                *signature = Some(true);
            }
            super::edit(app, "Time signature", vec![c])
        }
        "getProjectTitle" => is(session.project.info.title.clone().unwrap_or_default()),
        "getProjectAuthor" => is(session.project.info.author.clone().unwrap_or_default()),
        "getProjectGenre" => is(session.project.info.genre.clone().unwrap_or_default()),
        _ => unknown(),
    }
}

fn step(app: &mut App, f: fn(&mut crate::app::State) -> Option<String>) -> Answer {
    let message = f(&mut app.state);
    said(app, message);
    is(1)
}

fn said(app: &mut App, message: Option<String>) {
    if message.is_some() {
        app.state.message = message;
    }
    app.invalidate();
}

/// Launch maps are pages that FL Studio keeps in files of its own: there are none.
pub(super) fn launch_map(f: &str) -> Answer {
    match f {
        "init" | "createOverlayMap" | "updateMap" | "processMapItem" | "releaseMapItem" | "checkMapForHiddenItem" => NOTHING,
        "length" | "getMapItemColor" | "getMapCount" | "getMapItemAftertouch" => is(0),
        "getMapItemChannel" | "setMapItemTarget" => is(-1),
        _ => unknown(),
    }
}
