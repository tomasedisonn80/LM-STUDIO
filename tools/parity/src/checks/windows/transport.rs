// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The transport, recording, and the keys that work in every window. Playback stands where a check puts it, so that the
//! notes come out the same on any computer, with or without a sound card.

use os_app::app::{Action, Win};
use os_app::keys::KeyCode;
use os_app::knobs::KnobId;
use os_app::record::{Opt, RecCmd};
use os_app::transport::State;
use os_model::{ClipSource, TimeMarker};

use super::{SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{Left, Right}, Desk};
use crate::lab::BEAT;

const PANELS: &str = "toolbar_panels.htm";
const NOTES: &str = "recording_scores.htm";
const STEPS: &str = "recording_step.htm";
const MOVES: &str = "recording_automation.htm";
const OPTIONS: &str = "menu_options.htm";
const VIEW: &str = "menu_view.htm";
const AREA: &str = "Recording and export";
const BAR: u32 = 4 * BEAT;
const STEP: u32 = BEAT / 4;

type Done = Result<Outcome, String>;

fn transport(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("transport.{id}"), AREA, page, expected, act)
}

/// A recording check: the empty pattern 3 in front, channel 1 selected, Record armed for notes and automation, the main
/// snap at (none), the typing keyboard on.
fn take(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    transport(id, page, expected, move |d| {
        d.key("Num 3")?;
        snap(d, "(none)")?;
        d.app.state.selected_channel = 0;
        d.app.rec_cmd(RecCmd::Arm { notes: true, automation: true });
        d.key("Ctrl+T")?;
        act(d)
    })
}

fn snap(d: &mut Desk, to: &str) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::GlobalSnap)?;
    d.choose(to)
}

/// Playback now stands at `tick` of the pattern, or of the song.
fn at(d: &mut Desk, tick: u32, song: bool) {
    d.app.state.session.transport.pretend_at(f64::from(tick), song);
    d.app.record_tick();
}

/// Plays a key of the typing keyboard from one time to another.
fn play(d: &mut Desk, key: KeyCode, from: u32, to: u32, song: bool) {
    at(d, from, song);
    d.app.typing_key(key, true, false, false);
    at(d, to, song);
    d.app.typing_key(key, false, false, false);
}

fn stop(d: &mut Desk) {
    d.app.act(Action::Stop);
    d.app.record_tick();
    d.settle();
}

fn record_menu(d: &mut Desk, entry: &str) -> Result<(), String> {
    d.click(Right, "", |a| *a == Action::Record)?;
    d.choose(entry)
}

/// Start and length of the notes of the pattern in front.
fn times(d: &Desk) -> Vec<(u32, u32)> {
    d.notes().iter().map(|n| (n.position, n.length)).collect()
}

fn state(d: &Desk) -> State {
    d.app.state.session.transport.state()
}

fn on(d: &Desk, o: Opt) -> bool {
    o.on(&d.app.state.session.settings)
}

/// A switch that a key turns on, and off again, with the channel rack in front (the piano roll, the playlist and the
/// mixer have uses of their own for some of the keys).
fn switch(id: &str, page: &str, key: &'static str, what: &str, read: impl Fn(&Desk) -> bool + 'static) -> Check {
    transport(id, page, &format!("{key} switches {what}"), move |d| {
        d.focus(Win::ChannelRack);
        let before = read(d);
        d.key(key)?;
        let once = read(d);
        d.key(key)?;
        Ok(Outcome { pass: once != before && read(d) == before, measured: format!("{before}, {once}, {}", read(d)) })
    })
}

/// A key that shows a window, and hides it again.
fn window(key: &'static str, win: Win, name: &str) -> Check {
    transport(&format!("window-{}", key.to_lowercase().replace('+', "-")), SHORTCUTS, &format!("{key} shows and hides the {name}"), move |d| {
        if d.shown(win) {
            d.app.act(Action::CloseWin(win));
            d.settle();
        }
        d.key(key)?;
        let shown = same(d.shown(win), true);
        d.key(key)?;
        Ok(both(shown, same(d.shown(win), false)))
    })
}

pub fn checks() -> Vec<Check> {
    let mut checks = vec![
        // Playing.
        transport("mode-key", SHORTCUTS, "L switches between pattern and song mode", |d| {
            let before = d.app.state.song_mode();
            d.key("L")?;
            Ok(same(d.app.state.song_mode(), !before))
        }),
        transport("mode-right-click", PANELS, "a right click on PAT shows the channel rack, on SONG the playlist", |d| {
            for w in [Win::ChannelRack, Win::Playlist] {
                if d.shown(w) {
                    d.app.act(Action::CloseWin(w));
                }
            }
            d.settle();
            d.click(Right, "", |a| *a == Action::PatSong(false))?;
            let rack = same((d.shown(Win::ChannelRack), d.shown(Win::Playlist)), (true, false));
            d.click(Right, "", |a| *a == Action::PatSong(true))?;
            Ok(both(rack, same(d.shown(Win::Playlist), true)))
        }),
        transport("space-stops", SHORTCUTS, "Space stops playback", |d| {
            at(d, BEAT, false);
            d.key("Space")?;
            Ok(same(state(d), State::Stopped))
        }),
        transport("ctrl-space-pauses", SHORTCUTS, "Ctrl+Space pauses playback", |d| {
            at(d, BEAT, false);
            d.app.act(Action::Play);
            Ok(same(state(d), State::Paused))
        }),
        transport("stop-keeps-start", PANELS, "after Stop, playback starts from the selected position", |d| {
            d.app.act(Action::PatSong(true));
            d.app.state.session.song_pos = BAR;
            at(d, BAR + BEAT, true);
            stop(d);
            Ok(same(d.app.state.session.song_pos, BAR))
        }),
        transport("stop-rewinds", PANELS, "without Remember seek time, playback starts from the beginning after Stop", |d| {
            d.click(Right, "", |a| *a == Action::Stop)?;
            d.choose("Remember seek time")?;
            d.app.act(Action::PatSong(true));
            d.app.state.session.song_pos = BAR;
            at(d, BAR + BEAT, true);
            stop(d);
            Ok(same(d.app.state.session.song_pos, 0))
        }),
        transport("stop-double-click", PANELS, "a double click on Stop stops all sound", |d| {
            d.app.state.message = None;
            d.click(Left, "", |a| *a == Action::Stop)?;
            let once = same(d.app.state.message.is_some(), false);
            d.click(Left, "", |a| *a == Action::Stop)?;
            Ok(both(once, same(d.app.state.message.clone(), Some("Sound stopped".into()))))
        }),
        transport("next-bar", SHORTCUTS, "* and / of the number pad go a bar on and back in song mode", |d| {
            d.app.act(Action::PatSong(true));
            d.app.state.session.song_pos = BEAT;
            d.key("Num *")?;
            let on = same(d.app.state.session.song_pos, BAR);
            d.key("Num /")?;
            Ok(both(on, same(d.app.state.session.song_pos, 0)))
        }),
        transport("fast-forward", SHORTCUTS, "0 of the number pad plays faster while held", |d| {
            at(d, BEAT, true);
            let speed = || f32::from_bits(os_app::transport::speed_flag().load(std::sync::atomic::Ordering::Relaxed));
            d.app.typing_key(KeyCode::Numpad0, true, false, false);
            let held = speed();
            d.app.typing_key(KeyCode::Numpad0, false, false, false);
            Ok(Outcome { pass: held > 1.0 && speed() == 1.0, measured: format!("{held} times, then {}", speed()) })
        }),
        // Tempo, time, pitch.
        transport("tempo-drag", PANELS, "the tempo's large digits go by whole beats per minute, the small ones by thousandths", |d| {
            let r = d.find(|a| *a == Action::Tempo)?;
            let start = d.app.state.tempo();
            d.drag(Left, "", (r.x + 4.0, r.cy()), (r.x + 4.0, r.cy() - 5.0));
            let whole = d.app.state.tempo() - start;
            let at = d.app.state.tempo();
            d.drag(Left, "", (r.right() - 3.0, r.cy()), (r.right() - 3.0, r.cy() - 5.0));
            let fine = d.app.state.tempo() - at;
            Ok(Outcome { pass: (whole - 5.0).abs() < 1e-6 && (fine - 0.005).abs() < 1e-6, measured: format!("{whole:+.3}, then {fine:+.3}") })
        }),
        transport("tempo-range", PANELS, "the tempo goes from 10 to 522 beats per minute", |d| {
            let r = d.find(|a| *a == Action::Tempo)?;
            let mut ends = Vec::new();
            for y in [r.cy() + 900.0, r.cy() - 900.0] {
                d.drag(Left, "", (r.x + 4.0, r.cy()), (r.x + 4.0, y));
                ends.push(d.app.state.tempo());
            }
            Ok(same(ends, vec![10.0, 522.0]))
        }),
        transport("tempo-preset", PANELS, "the tempo's menu has tempos to choose", |d| {
            d.click(Right, "", |a| *a == Action::Tempo)?;
            d.choose("100 BPM")?;
            Ok(same(d.app.state.tempo(), 100.0))
        }),
        transport("half-speed", PANELS, "Half speed leaves the tempo shown as it is", |d| {
            let before = d.app.state.tempo();
            d.click(Right, "", |a| *a == Action::Tempo)?;
            d.choose("Half speed")?;
            let half = os_app::tempo_menu::half_speed();
            let shown = d.app.state.tempo();
            os_app::tempo_menu::half_flag().store(false, std::sync::atomic::Ordering::Relaxed);
            Ok(both(same(half, true), same(shown == before, true)))
        }),
        transport("clock", PANELS, "the time shows bars or minutes, with steps or beats in the middle", |d| {
            use os_app::clock::Mode;
            let first = same(d.app.state.clock.mode == Mode::Bar, true);
            d.click(Left, "", |a| *a == Action::Clock)?;
            let time = d.app.state.clock.mode == Mode::Msc;
            d.click(Right, "", |a| *a == Action::Clock)?;
            d.choose("Beat")?;
            Ok(both(first, same((time, d.app.state.clock.beat), (true, true))))
        }),
        transport("master-pitch", PANELS, "master pitch goes by 100 cents, freely with Shift", |d| {
            let knob = |a: &Action| *a == Action::Knob(KnobId::MasterPitch);
            let cents = |d: &Desk| (f64::from(d.app.state.knob(KnobId::MasterPitch)) - 0.5) * 2400.0;
            let r = d.find(knob)?;
            d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() - 23.0));
            let whole = cents(d);
            d.drag(Left, "Shift", (r.cx(), r.cy()), (r.cx(), r.cy() - 20.0));
            let free = cents(d);
            let off = |c: f64| (c / 100.0 - (c / 100.0).round()).abs() * 100.0;
            Ok(Outcome { pass: whole > 1.0 && off(whole) < 0.5 && off(free) > 0.5, measured: format!("{whole:.1}, then {free:.1} cents") })
        }),
        transport("song-position", PANELS, "the song position is dragged", |d| {
            d.app.act(Action::PatSong(true));
            d.settle();
            let r = d.find(|a| *a == Action::SongPos)?;
            d.click_at(Right, "", (r.cx(), r.cy()));
            let half = d.app.state.session.song_pos;
            Ok(Outcome { pass: half > BEAT && half < 2 * BAR, measured: format!("tick {half} of {}", 2 * BAR) })
        }),
        // Recording.
        transport("record-key", SHORTCUTS, "R arms and disarms recording", |d| {
            d.app.rec_cmd(RecCmd::AskOff);
            d.key("R")?;
            let armed = same(d.app.state.session.rec.armed, true);
            d.key("R")?;
            Ok(both(armed, same(d.app.state.session.rec.armed, false)))
        }),
        transport("record-question", PANELS, "Shift+click on Record asks what to record, also when that is off", |d| {
            d.app.rec_cmd(RecCmd::AskOff);
            d.click(Left, "Shift", |a| *a == Action::Record)?;
            Ok(same(d.menu().first().cloned(), Some("What would you like to record?".into())))
        }),
        transport("record-filter", PANELS, "the record filter has automation, notes, audio and clips", |d| {
            d.click(Right, "", |a| *a == Action::Record)?;
            let menu = d.menu();
            let missing: Vec<&str> = ["Automation", "Notes", "Audio", "Clips"].into_iter().filter(|l| !menu.iter().any(|m| m == l)).collect();
            Ok(same(missing, vec![]))
        }),
        take("record-notes", NOTES, "notes played are recorded into the selected pattern, as long as they were held", |d| {
            play(d, KeyCode::KeyZ, 10, 50, false);
            play(d, KeyCode::KeyX, 100, 130, false);
            stop(d);
            Ok(both(same(times(d), vec![(10, 40), (100, 30)]), same(d.notes().iter().all(|n| n.channel == 0), true)))
        }),
        take("record-channel", NOTES, "the selected channel gets the notes", |d| {
            d.app.state.selected_channel = 2;
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            Ok(same(d.notes().iter().map(|n| n.channel).collect::<Vec<_>>(), vec![2]))
        }),
        take("record-off", PANELS, "without Notes in the record filter no notes are recorded", |d| {
            record_menu(d, "Notes")?;
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            Ok(same(times(d).len(), 0))
        }),
        take("quantize", NOTES, "the main snap quantizes the start and the end", |d| {
            snap(d, "1/2 beat")?;
            play(d, KeyCode::KeyZ, 10, BEAT + 5, false);
            stop(d);
            Ok(same(times(d), vec![(0, BEAT)]))
        }),
        take("quantize-line", NOTES, "Line does not quantize what is recorded", |d| {
            snap(d, "Line")?;
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            Ok(same(times(d), vec![(10, 40)]))
        }),
        take("quantize-start", NOTES, "without Note end time only the start is quantized", |d| {
            snap(d, "Beat")?;
            record_menu(d, "Note end time")?;
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            Ok(same(times(d), vec![(0, 50)]))
        }),
        take("quantize-end", NOTES, "without Note start time only the end is quantized", |d| {
            snap(d, "Beat")?;
            record_menu(d, "Note start time")?;
            play(d, KeyCode::KeyZ, 10, 80, false);
            stop(d);
            Ok(same(times(d), vec![(10, BEAT - 10)]))
        }),
        take("keep-length", NOTES, "Leave note duration moves the note and keeps its length", |d| {
            snap(d, "Beat")?;
            record_menu(d, "Leave note duration")?;
            let ends = on(d, Opt::QuantizeEnd);
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            Ok(both(same(ends, false), same(times(d), vec![(0, 40)])))
        }),
        take("record-steps", NOTES, "Record to step sequencer writes steps", |d| {
            record_menu(d, "Record to step sequencer")?;
            play(d, KeyCode::KeyZ, STEP + 5, BEAT + 50, false);
            stop(d);
            Ok(same(times(d), vec![(STEP, 0)]))
        }),
        take("replace", OPTIONS, "recorded notes take the place of the old ones", |d| {
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            play(d, KeyCode::KeyX, 0, 60, false);
            stop(d);
            Ok(same(times(d), vec![(0, 60)]))
        }),
        take("blend", OPTIONS, "with Blend recorded notes the old ones stay", |d| {
            d.app.toggle_record_option(Opt::Blend);
            play(d, KeyCode::KeyZ, 10, 50, false);
            stop(d);
            play(d, KeyCode::KeyX, 0, 60, false);
            stop(d);
            Ok(same(times(d), vec![(0, 60), (10, 40)]))
        }),
        take("record-song", NOTES, "in song mode the recorded pattern appears in the playlist and grows with the notes", |d| {
            d.app.act(Action::PatSong(true));
            play(d, KeyCode::KeyZ, 10, 50, true);
            play(d, KeyCode::KeyX, BAR + 10, BAR + 50, true);
            stop(d);
            let clips: Vec<(u32, u32)> = d.clips().iter().filter(|c| c.source == ClipSource::Pattern(3)).map(|c| (c.position, c.length)).collect();
            Ok(both(same(clips, vec![(0, 2 * BAR)]), same(times(d), vec![(10, 40), (BAR + 10, 40)])))
        }),
        take("stop-marker", PANELS, "a Stop recording marker ends what is recorded", |d| {
            punch_out(d);
            play(d, KeyCode::KeyZ, BEAT, BEAT + 40, true);
            at(d, BAR + 1, true);
            play(d, KeyCode::KeyX, BAR + 20, BAR + 60, true);
            stop(d);
            Ok(same(times(d), vec![(BEAT, 40)]))
        }),
        take("markers-off", PANELS, "without Enable recording markers the markers do nothing", |d| {
            punch_out(d);
            record_menu(d, "Enable recording markers")?;
            play(d, KeyCode::KeyZ, BEAT, BEAT + 40, true);
            at(d, BAR + 1, true);
            play(d, KeyCode::KeyX, BAR + 20, BAR + 60, true);
            stop(d);
            Ok(same(times(d), vec![(BEAT, 40), (BAR + 20, 40)]))
        }),
        take("disarm", PANELS, "Disarm on stop turns Record off when playback stops", |d| {
            at(d, 0, false);
            stop(d);
            let stays = same(d.app.state.session.rec.armed, true);
            record_menu(d, "Disarm on stop")?;
            at(d, 0, false);
            stop(d);
            Ok(both(stays, same(d.app.state.session.rec.armed, false)))
        }),
        take("cancel", NOTES, "Cancel recording takes back what was recorded since playback started", |d| {
            at(d, 0, false);
            play(d, KeyCode::KeyZ, 10, 50, false);
            let recorded = same(times(d).len(), 1);
            d.app.cancel_recording();
            d.settle();
            Ok(both(recorded, same((times(d).len(), state(d)), (0, State::Stopped))))
        }),
        take("undo", NOTES, "undo takes back the whole recording", |d| {
            play(d, KeyCode::KeyZ, 10, 50, false);
            play(d, KeyCode::KeyX, 100, 130, false);
            stop(d);
            d.key("Ctrl+Z")?;
            Ok(same(times(d).len(), 0))
        }),
        take("wait", OPTIONS, "with Start on input, Play waits for the first note", |d| {
            d.key("Ctrl+I")?;
            d.app.act(Action::Play);
            Ok(same((d.app.state.session.rec.waiting, state(d)), (true, State::Stopped)))
        }),
        take("record-automation", MOVES, "moving a control records it into the selected pattern", |d| {
            at(d, 10, false);
            turn_volume(d)?;
            stop(d);
            Ok(same(points(d).first().copied(), Some(10)))
        }),
        take("automation-off", MOVES, "without Automation in the record filter moving a control records nothing", |d| {
            record_menu(d, "Automation")?;
            at(d, 10, false);
            turn_volume(d)?;
            stop(d);
            Ok(same(points(d).len(), 0))
        }),
        take("automation-quantize", PANELS, "recorded automation can be quantized", |d| {
            snap(d, "Beat")?;
            record_menu(d, "Automation points")?;
            at(d, BEAT + 10, false);
            turn_volume(d)?;
            stop(d);
            Ok(same(points(d).first().copied(), Some(BEAT)))
        }),
        take("score-log", NOTES, "what was played without recording can be put into the pattern", |d| {
            d.app.act(Action::Record);
            d.app.typing_key(KeyCode::KeyZ, true, false, false);
            std::thread::sleep(std::time::Duration::from_millis(30));
            d.app.typing_key(KeyCode::KeyZ, false, false, false);
            let before = same(times(d).len(), 0);
            d.app.rec_cmd(RecCmd::Dump(3));
            Ok(both(before, same(times(d).len(), 1)))
        }),
        // Entering steps.
        steps("step-entry", "each key adds a note as long as the snap and goes on by it", |d| {
            tap(d, KeyCode::KeyZ);
            tap(d, KeyCode::KeyX);
            Ok(same(times(d), vec![(0, BEAT), (BEAT, BEAT)]))
        }),
        steps("step-skip", "* leaves a step empty, / goes back to replace one", |d| {
            tap(d, KeyCode::KeyZ);
            tap(d, KeyCode::NumpadMultiply);
            tap(d, KeyCode::KeyX);
            let skipped = same(times(d), vec![(0, BEAT), (2 * BEAT, BEAT)]);
            tap(d, KeyCode::NumpadDivide);
            tap(d, KeyCode::NumpadDivide);
            tap(d, KeyCode::KeyC);
            Ok(both(skipped, same(times(d), vec![(0, BEAT), (BEAT, BEAT), (2 * BEAT, BEAT)])))
        }),
        steps("step-length", "* while a note is held makes it longer", |d| {
            d.app.typing_key(KeyCode::KeyZ, true, false, false);
            tap(d, KeyCode::NumpadMultiply);
            d.app.typing_key(KeyCode::KeyZ, false, false, false);
            Ok(same(times(d), vec![(0, 2 * BEAT)]))
        }),
        // Windows.
        transport("max-playlist", SHORTCUTS, "Enter makes the playlist fill the workspace, and small again", |d| {
            d.focus(Win::Playlist);
            if d.app.state.is_max(Win::Playlist) {
                d.app.act(Action::MaxWin(Win::Playlist));
            }
            d.key("Enter")?;
            let large = same(d.app.state.is_max(Win::Playlist), true);
            d.key("Enter")?;
            Ok(both(large, same(d.app.state.is_max(Win::Playlist), false)))
        }),
        transport("cycle", SHORTCUTS, "Tab goes through the windows", |d| {
            d.focus(Win::Playlist);
            d.focus(Win::Mixer);
            d.focus(Win::ChannelRack);
            let count = d.app.state.z.len();
            let mut seen = Vec::new();
            for _ in 0..count {
                d.key("Tab")?;
                seen.extend(d.app.state.z.last().copied());
            }
            let all = d.app.state.z.iter().all(|w| seen.contains(w));
            Ok(Outcome { pass: all && seen.last() == Some(&Win::ChannelRack), measured: format!("{seen:?}") })
        }),
        transport("escape", SHORTCUTS, "Esc closes the window in front", |d| {
            d.focus(Win::Playlist);
            d.focus(Win::Mixer);
            d.key("Esc")?;
            Ok(same((d.shown(Win::Mixer), d.shown(Win::Playlist)), (false, true)))
        }),
        transport("close-all", VIEW, "F12 closes all windows", |d| {
            d.focus(Win::Mixer);
            d.key("F12")?;
            Ok(same(d.app.state.z.len(), 0))
        }),
        transport("close-unfocused", VIEW, "Ctrl+F12 closes all windows but the one in front", |d| {
            d.focus(Win::Playlist);
            d.focus(Win::Mixer);
            d.key("Ctrl+F12")?;
            Ok(same(d.app.state.z.clone(), vec![Win::Mixer]))
        }),
        transport("hide-toolbar", SHORTCUTS, "Ctrl+F11 hides the toolbar", |d| {
            d.key("Ctrl+F11")?;
            Ok(same(d.app.state.toolbar.hidden, true))
        }),
        transport("midi-settings", SHORTCUTS, "F10 opens the MIDI settings", |d| {
            d.key("F10")?;
            Ok(same((d.app.state.settings.open, d.app.state.settings.tab), (true, os_app::views::settings::MIDI)))
        }),
        transport("project-info", SHORTCUTS, "F11 opens the project's information", |d| {
            d.key("F11")?;
            Ok(same((d.app.state.settings.open, d.app.state.settings.tab), (true, os_app::views::settings::INFO)))
        }),
        transport("snap-key", SHORTCUTS, "Backspace turns the main snap off and on in any window", |d| {
            d.focus(Win::Mixer);
            let before = d.app.state.global_snap.now;
            d.key("Backspace")?;
            let off = same(d.app.state.global_snap.now, os_app::playlist::Snap::None);
            d.key("Backspace")?;
            Ok(both(off, same(d.app.state.global_snap.now == before, true)))
        }),
        // Patterns.
        transport("pattern-keys", SHORTCUTS, "the number pad selects patterns 1 to 9, + and - the next and the previous", |d| {
            let mut seen = Vec::new();
            for key in ["Num 2", "Num +", "Num -", "Num 9"] {
                d.key(key)?;
                seen.push(d.app.state.pattern());
            }
            Ok(same(seen, vec![2, 3, 2, 9]))
        }),
        transport("pattern-empty", SHORTCUTS, "Ctrl+F4 goes to the next empty pattern", |d| {
            d.key("Num 1")?;
            d.key("Ctrl+F4")?;
            Ok(same(d.app.state.pattern(), 3))
        }),
        transport("pattern-clone", SHORTCUTS, "Shift+Ctrl+C copies the pattern after itself", |d| {
            d.key("Num 1")?;
            let notes = d.notes().len();
            d.key("Ctrl+Shift+C")?;
            Ok(same((d.app.state.pattern(), d.notes().len()), (2, notes)))
        }),
        transport("pattern-move", SHORTCUTS, "Shift+Ctrl+Down moves the pattern down in the list", |d| {
            d.key("Num 1")?;
            let notes = d.notes().len();
            d.key("Ctrl+Shift+Down")?;
            Ok(same((d.app.state.pattern(), d.notes().len()), (2, notes)))
        }),
        switch("metronome", SHORTCUTS, "Ctrl+M", "the metronome", |_| os_app::metronome::on()),
        switch("precount", SHORTCUTS, "Ctrl+P", "the recording precount", |d| on(d, Opt::Precount)),
        switch("wait-key", SHORTCUTS, "Ctrl+I", "waiting for input", |d| on(d, Opt::Wait)),
        switch("blend-key", SHORTCUTS, "Ctrl+B", "blending notes", |d| on(d, Opt::Blend)),
        switch("step-key", SHORTCUTS, "Ctrl+E", "step editing", |d| os_app::step_edit::on(&d.app.state.session.settings)),
        switch("typing-key", SHORTCUTS, "Ctrl+T", "the typing keyboard", |d| d.app.typing_on()),
    ];
    checks.extend([
        window("F5", Win::Playlist, "playlist"),
        window("F6", Win::ChannelRack, "channel rack"),
        window("F7", Win::PianoRoll, "piano roll"),
        window("F9", Win::Mixer, "mixer"),
        window("Alt+F7", Win::Touch, "touch controller"),
    ]);
    checks
}

/// Step editing in the empty pattern 3 with a snap of a beat, stopped.
fn steps(id: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    transport(id, STEPS, expected, move |d| {
        d.app.act(Action::PatSong(false));
        d.key("Num 3")?;
        snap(d, "Beat")?;
        if d.shown(Win::PianoRoll) {
            d.app.act(Action::CloseWin(Win::PianoRoll));
        }
        d.app.state.selected_channel = 0;
        d.key("Ctrl+E")?;
        d.key("Ctrl+T")?;
        act(d)
    })
}

fn tap(d: &mut Desk, key: KeyCode) {
    d.app.typing_key(key, true, false, false);
    d.app.typing_key(key, false, false, false);
}

/// Song mode with a Stop recording marker at bar 2.
fn punch_out(d: &mut Desk) {
    d.app.act(Action::PatSong(true));
    let p = d.app.state.session.project.get_mut();
    p.arrangements[0].markers.push(TimeMarker { kind: TimeMarker::PUNCH_OUT, ..TimeMarker::new(BAR, "Stop") });
}

fn turn_volume(d: &mut Desk) -> Result<(), String> {
    let r = d.find(|a| *a == Action::Knob(KnobId::ChanVol(0)))?;
    d.drag(Left, "", (r.cx(), r.cy()), (r.cx(), r.cy() + 20.0));
    Ok(())
}

/// Where the pattern in front has automation points.
fn points(d: &Desk) -> Vec<u32> {
    let shown = d.app.state.pattern();
    d.project().patterns.iter().find(|p| p.number == shown).map(|p| p.controls.iter().map(|c| c.position).collect()).unwrap_or_default()
}
