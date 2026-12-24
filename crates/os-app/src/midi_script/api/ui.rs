// Copyright (C) 2026 tomasedisonn80
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `ui`. The keys go where the typing keyboard's would.

use std::time::{Duration, Instant};

use super::transport::{command, focused, shortcut};
use super::{Answer, App, Args, NOTHING, events, is, out_of_range, unknown};
use crate::app::{Action, Scroll, State, Win};
use crate::keys::{Key, NamedKey};
use crate::playlist::Snap;
use crate::record::Opt;
use crate::views::browser as rows;

/// `midi.wid*` of a window, and back.
const MIXER: i64 = 0;
const RACK: i64 = 1;
const PLAYLIST: i64 = 2;
const PIANO_ROLL: i64 = 3;
const BROWSER: i64 = 4;
const PLUGIN: i64 = 5;
const EFFECT: i64 = 6;
const GENERATOR: i64 = 7;
const PICKER: i64 = 8;

/// `midi.FPT_Up` to `FPT_Right`.
const UP: i64 = 40;
const RIGHT: i64 = 43;

/// Snap settings by `midi.Snap_*`, which leave numbers out.
const SNAPS: [(i64, Snap); 14] = [
    (0, Snap::Line), (1, Snap::Cell), (3, Snap::None), (4, Snap::SixthStep), (5, Snap::QuarterStep), (6, Snap::ThirdStep),
    (7, Snap::HalfStep), (8, Snap::Step), (9, Snap::SixthBeat), (10, Snap::QuarterBeat), (11, Snap::ThirdBeat),
    (12, Snap::HalfBeat), (13, Snap::Beat), (14, Snap::Bar),
];

fn window(id: i64) -> Result<Win, String> {
    Ok(match id {
        MIXER => Win::Mixer,
        RACK => Win::ChannelRack,
        PLAYLIST => Win::Playlist,
        PIANO_ROLL => Win::PianoRoll,
        BROWSER => Win::Browser,
        PICKER => Win::PluginPalette,
        _ => return Err("Unknown window".into()),
    })
}

/// Whether window `w` is plugin window kind `id`.
fn is_plugin(w: Win, id: i64) -> bool {
    match w {
        Win::Hosted(key) => match crate::plugins::fx_of(key) {
            Some(_) => matches!(id, PLUGIN | EFFECT),
            None => matches!(id, PLUGIN | GENERATOR),
        },
        Win::Plugin => matches!(id, PLUGIN | GENERATOR),
        _ => false,
    }
}

/// The front window of plugin window kind `id`.
fn plugin_window(s: &State, id: i64) -> Option<Win> {
    s.z.iter().rev().copied().find(|&w| s.shown(w) && is_plugin(w, id))
}

fn visible(s: &State, id: i64) -> Result<bool, String> {
    match id {
        PLUGIN | EFFECT | GENERATOR => Ok(plugin_window(s, id).is_some()),
        BROWSER => Ok(s.browser_shown()),
        _ => Ok(s.shown(window(id)?)),
    }
}

fn show(app: &mut App, id: i64, on: bool) -> Answer {
    let w = match id {
        PLUGIN | EFFECT | GENERATOR => match plugin_window(&app.state, id) {
            Some(w) => w,
            None => return NOTHING,
        },
        _ => window(id)?,
    };
    if on != visible(&app.state, id)? {
        app.act(Action::ToggleWin(w));
    }
    if on {
        app.state.raise(w);
    }
    app.invalidate();
    NOTHING
}

/// The plugin of window `w`: a rack row, or a mixer track and slot.
fn plugin_of(s: &State, w: Win) -> Option<(usize, Option<(u16, u8)>)> {
    match w {
        Win::Hosted(key) => Some((key, crate::plugins::fx_of(key))),
        Win::Plugin => Some((s.plugin_channel, None)),
        _ => None,
    }
}

fn caption(s: &State) -> String {
    match focused(s) {
        Some(Win::Mixer) => format!("Mixer - {}", crate::edit::mixer::name(&s.session, s.selected_mixer)),
        Some(Win::ChannelRack) => "Channel rack".into(),
        Some(Win::Playlist) => format!("Playlist - {}", crate::edit::playlist::arrangement_name(&s.session)),
        Some(Win::PianoRoll) => format!("Piano roll - {}", crate::edit::rack::channel_name(&s.session, s.selected_channel)),
        Some(Win::Browser) => "Browser".into(),
        Some(w) => plugin_of(s, w).map_or(String::new(), |p| crate::params::owner_name(&s.session, p.0)),
        None => String::new(),
    }
}

/// A key; 1 for the script, as the functions answer when Lemon Studio took it.
fn press(app: &mut App, key: NamedKey, times: i64) -> Answer {
    for _ in 0..times.unsigned_abs().min(64) {
        app.key(&Key::Named(key), false, false);
    }
    is(1)
}

fn letter(app: &mut App, l: &str) -> Answer {
    shortcut(app, l);
    is(1)
}

fn transport(app: &mut App, c: i64, value: i64) -> Answer {
    is(command(app, c, value)?)
}

/// The browser's selected row.
fn node(s: &State) -> Option<rows::Row> {
    rows::rows(s).into_iter().find(|r| Some(&r.key) == s.browser_sel.as_ref())
}

/// The kind of a file by its ending (`midi.SBN_*`); -1 for a folder and what is no file.
fn file_type(row: &rows::Row) -> i64 {
    let name = match (&row.path, &row.item) {
        (Some(p), _) => p.to_string_lossy().into_owned(),
        (_, rows::Item::Sample(p) | rows::Item::File(p) | rows::Item::Preset(p)) => p.clone(),
        _ => return -1,
    };
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "flp" => 1,
        "zip" => 2,
        "flm" => 3,
        "fst" => 4,
        "wav" => 7,
        "xi" => 8,
        "fpr" => 9,
        "fsc" => 10,
        "sf2" => 11,
        "mp3" => 13,
        "ogg" => 14,
        "flac" => 15,
        "rex" | "rx2" => 17,
        "dwp" => 18,
        "fnv" => 19,
        "fxb" | "fxp" => 20,
        "aif" | "aiff" => 21,
        "txt" => 22,
        "wv" => 24,
        "mid" | "midi" => 27,
        "m4a" => 35,
        _ => -1,
    }
}

fn browse(app: &mut App, direction: i64) -> Answer {
    let key = match direction {
        UP => NamedKey::ArrowUp,
        41 => NamedKey::ArrowDown,
        42 => NamedKey::ArrowLeft,
        RIGHT => NamedKey::ArrowRight,
        _ => return Err("The direction must be one of FPT_Up, FPT_Down, FPT_Left and FPT_Right".into()),
    };
    app.browser_arrow(key);
    app.invalidate();
    is(node(&app.state).map_or(String::new(), |r| r.label))
}

pub(super) fn call(app: &mut App, f: &str, a: Args<'_>) -> Answer {
    let s = &app.state;
    match f {
        "navigateBrowser" | "navigateBrowserMenu" => {
            let direction = a.int(0)?;
            // Held, Right opens the node and Left closes it, which they do anyway.
            if s.playlist.popup.is_some() {
                let key = if direction == UP { NamedKey::ArrowUp } else { NamedKey::ArrowDown };
                press(app, key, 1)?;
                return is("");
            }
            browse(app, direction)
        }
        "navigateBrowserTabs" => {
            let by: i64 = if matches!(a.int(0)?, 42 | UP) { -1 } else { 1 };
            let count = rows::TIPS.len() as i64;
            app.state.browser_tab = (app.state.browser_tab as i64 + by).rem_euclid(count) as usize;
            app.state.browser_scroll = 0.0;
            app.invalidate();
            is(rows::TIPS[app.state.browser_tab])
        }
        "previewBrowserMenuItem" => {
            if let Some(rows::Item::Sample(path)) = node(s).map(|r| r.item) {
                app.preview_sample(&path);
            }
            NOTHING
        }
        "selectBrowserMenuItem" => {
            let list = rows::rows(s);
            if let Some(i) = list.iter().position(|r| Some(&r.key) == s.browser_sel.as_ref()) {
                app.act(Action::BrowserRow(i));
                app.invalidate();
            }
            NOTHING
        }
        "getFocusedNodeCaption" => is(node(s).map_or(String::new(), |r| r.label)),
        "getFocusedNodeFileType" => is(node(s).map_or(-1, |r| file_type(&r))),
        "isBrowserAutoHide" => is(rows::opt(s, rows::OPT_AUTOHIDE)),
        "setBrowserAutoHide" => {
            if a.on(0) != rows::opt(s, rows::OPT_AUTOHIDE) {
                app.browser_cmd(crate::browser::BCmd::Toggle(rows::OPT_AUTOHIDE));
            }
            NOTHING
        }
        "toggleBrowserNode" => {
            if let Some(row) = node(s)
                && let Some(open) = row.open
                && a.switch(0, open)? != open
            {
                if open {
                    app.state.browser_open.remove(&row.key);
                } else {
                    app.state.browser_open.insert(row.key);
                }
                app.invalidate();
            }
            NOTHING
        }
        "cut" => letter(app, "x"),
        "copy" => letter(app, "c"),
        "paste" => letter(app, "v"),
        "insert" => press(app, NamedKey::Insert, 1),
        "delete" => press(app, NamedKey::Delete, 1),
        "enter" | "yes" => press(app, NamedKey::Enter, 1),
        "escape" | "no" => press(app, NamedKey::Escape, 1),
        "up" => press(app, NamedKey::ArrowUp, a.int(0)?),
        "down" => press(app, NamedKey::ArrowDown, a.int(0)?),
        "left" => press(app, NamedKey::ArrowLeft, a.int(0)?),
        "right" => press(app, NamedKey::ArrowRight, a.int(0)?),
        "previous" => transport(app, 5, 1),
        "next" => transport(app, 6, 1),
        "jog" => transport(app, 0, a.int(0)?),
        "jog2" => transport(app, 1, a.int(0)?),
        "strip" => transport(app, 2, a.int(0)?),
        "stripJog" => transport(app, 3, a.int(0)?),
        "stripHold" => transport(app, 4, a.int(0)?),
        "moveJog" => transport(app, 8, a.int(0)?),
        "horZoom" => transport(app, 44, a.int(0)?),
        "verZoom" => transport(app, 45, a.int(0)?),
        "nextWindow" => transport(app, 58, 1),
        "selectWindow" => transport(app, 59, if a.on(0) { -1 } else { 1 }),
        "getVisible" => is(i32::from(visible(s, a.int(0)?)?)),
        "showWindow" | "setFocused" => show(app, a.int(0)?, true),
        "hideWindow" => show(app, a.int(0)?, false),
        "getFocused" => {
            let id = a.int(0)?;
            is(i32::from(match focused(s) {
                Some(w) if matches!(id, PLUGIN | EFFECT | GENERATOR) => is_plugin(w, id),
                w => w == Some(window(id)?),
            }))
        }
        "getFocusedFormCaption" => is(caption(s)),
        "getFocusedFormID" => is(match focused(s) {
            Some(Win::Mixer) => MIXER,
            Some(Win::ChannelRack) => RACK,
            Some(Win::Playlist) => PLAYLIST,
            Some(Win::PianoRoll) => PIANO_ROLL,
            Some(Win::Browser) => BROWSER,
            Some(w) => match plugin_of(s, w) {
                // An effect's: the track in the upper half, the slot in the lower.
                Some((_, Some((track, slot)))) => i64::from(track) << 22 | i64::from(slot) << 16,
                Some((row, None)) => row as i64,
                None => -1,
            },
            None => -1,
        }),
        "getFocusedPluginName" => {
            let key = focused(s).and_then(|w| plugin_of(s, w)).map(|p| p.0);
            is(key.map_or(String::new(), |k| super::plugins::plugin_name(s, k)))
        }
        "scrollWindow" => {
            let (id, v) = (a.int(0)?, a.int(1)?);
            let at = v.max(0) as f32;
            match id {
                MIXER => {
                    let t = u16::try_from(v).ok().filter(|&t| t <= crate::edit::mixer::inserts(&s.session)).ok_or_else(out_of_range)?;
                    app.scroll_mixer_track_into_view(t);
                }
                RACK => {
                    let r = super::channels::row(s, v, false)?;
                    crate::rack::scroll_to_row(&mut app.state, r);
                }
                PLAYLIST if a.on(2) => {
                    let x = at * app.state.playlist_bar_w;
                    app.scroll_set(Scroll::PlaylistX, x);
                }
                PLAYLIST => {
                    let y = (at - 1.0).max(0.0) * app.state.playlist.row_h;
                    app.scroll_set(Scroll::PlaylistY, y);
                }
                _ => window(id).map(drop)?,
            }
            app.invalidate();
            NOTHING
        }
        "closeAllMenu" | "closeActivePopupMenu" => {
            app.state.playlist.popup = None;
            app.state.menu_open = None;
            app.state.menu_sub = None;
            app.invalidate();
            NOTHING
        }
        "isInPopupMenu" => is(s.playlist.popup.is_some() || s.menu_open.is_some()),
        "isClosing" => is(false),
        "isMetronomeEnabled" => is(crate::metronome::on()),
        "isStartOnInputEnabled" => is(Opt::Wait.on(&s.session.settings)),
        "isPrecountEnabled" => is(Opt::Precount.on(&s.session.settings)),
        "isLoopRecEnabled" => is(Opt::Loop.on(&s.session.settings)),
        "getSnapMode" => is(SNAPS.iter().find(|x| x.1 == s.global_snap.now).map_or(-2, |x| x.0)),
        "snapMode" => transport(app, 49, a.int(0)?),
        "setSnapMode" => {
            let v = a.int(0)?;
            // The list has no unit larger than a bar.
            let snap = SNAPS.iter().find(|x| x.0 == v).ok_or("Unknown snap mode")?.1;
            let message = crate::snap::set(&mut app.state, snap);
            app.state.message = Some(message);
            app.invalidate();
            NOTHING
        }
        "snapOnOff" => transport(app, 48, 1),
        "getTimeDispMin" => is(s.clock.mode != crate::clock::Mode::Bar),
        "setTimeDispMin" => {
            app.state.clock.toggle();
            app.state.clock.save();
            app.invalidate();
            NOTHING
        }
        "getHintMsg" => is(s.message.clone().unwrap_or_default()),
        "setHintMsg" => {
            app.say(a.str(0)?.to_string());
            NOTHING
        }
        // FL Studio's notifications are its own news.
        "showNotification" => NOTHING,
        "getHintValue" => {
            let (v, max) = (a.float(0)?, a.float(1)?);
            is(format!("{:.0}%", if max == 0.0 { 0.0 } else { v / max * 100.0 }))
        }
        "getProgTitle" => is(app.title()),
        "getVersion" => {
            let version = crate::version::VERSION.trim_start_matches('v');
            let mut parts = version.split(['.', '-', '+']).map(|p| p.parse::<i64>().unwrap_or(0));
            match a.int(0)? {
                n @ 0..=3 => is(parts.nth(n as usize).unwrap_or(0)),
                6 => is(format!("{} {version}", std::env::consts::ARCH)),
                _ => is(format!("Lemon Studio {version}")),
            }
        }
        "getStepEditMode" => is(crate::step_edit::on(&s.session.settings)),
        "setStepEditMode" => {
            if a.on(0) != crate::step_edit::on(&s.session.settings) {
                app.toggle_step_edit();
            }
            NOTHING
        }
        "launchAudioEditor" => {
            let t = u16::try_from(a.int(2)?).ok().filter(|&t| t <= crate::edit::mixer::inserts(&s.session)).ok_or_else(out_of_range)?;
            app.audio_editor(t, !a.on(0));
            is(1)
        }
        "openEventEditor" => open_editor(app, a.int(0)?),
        "crDisplayRect" => {
            let ms = a.int(4)?.clamp(0, 600_000) as u64;
            app.midi_script.highlight = (ms > 0).then(|| Instant::now() + Duration::from_millis(ms));
            NOTHING
        }
        "miDisplayRect" => {
            const CURRENT: i64 = 501;
            let last = i64::from(crate::edit::mixer::inserts(&s.session));
            let track = |v: i64| if v == CURRENT { i64::from(s.selected_mixer) } else { v };
            let (from, to) = (track(a.int(0)?).max(0), track(a.int(1)?).min(last));
            let tracks = (from..=to).map(|t| t as u16).collect();
            frame(app, tracks, a.int(2)?)
        }
        "miDisplayDockRect" => {
            // Tracks by their place in the left (0) or right (1) dock.
            let docks = crate::views::mixer::docks(s);
            let part = match a.int(2)? {
                0 => &docks.parts[0],
                1 => &docks.parts[2],
                _ => return Err("The dock must be 0 (left) or 1 (right)".into()),
            };
            let (start, count) = (a.int(0)?.max(0) as usize, a.int(1)?.max(0) as usize);
            let tracks = part.iter().skip(start).take(count).map(|p| p.0).collect();
            frame(app, tracks, a.int(3)?)
        }
        "showPicker" => {
            if a.int(0)? == 0 {
                show(app, PICKER, true)
            } else {
                app.act(Action::PickerOpen);
                app.invalidate();
                NOTHING
            }
        }
        _ => unknown(),
    }
}

/// A frame around mixer tracks `tracks` for `ms` milliseconds, two seconds at most.
fn frame(app: &mut App, tracks: std::collections::BTreeSet<u16>, ms: i64) -> Answer {
    let ms = ms.clamp(0, 2000) as u64;
    let on = ms > 0 && !tracks.is_empty();
    app.midi_script.frame = on.then(|| Instant::now() + Duration::from_millis(ms));
    app.state.mixer.framed = if on { tracks } else { Default::default() };
    app.invalidate();
    NOTHING
}

/// The piano roll of a channel's notes (its id and `midi.REC_Chan_PianoRoll`), or the event editor of a control.
fn open_editor(app: &mut App, event: i64) -> Answer {
    const NOTES: i64 = 0x4000;
    if (0..0x1000_0000).contains(&event) && event & 0xf000 == NOTES {
        let index = (event >> 16) as u16;
        let r = app.state.session.project.channels.iter().position(|c| c.index == index).ok_or_else(out_of_range)?;
        app.focus_channel(r);
        app.state.raise(Win::PianoRoll);
        app.invalidate();
        return is(1);
    }
    let id = events::id(event).ok_or("There is no control with this event id")?;
    let level = events::level(&app.state, id).ok_or("There is no control with this event id")?;
    let range = events::range(&app.state, id);
    let name = events::name(&app.state, id);
    crate::playlist::run(app, crate::playlist::Cmd::EditEvents(id, name, level, Some(range)));
    app.invalidate();
    is(1)
}
