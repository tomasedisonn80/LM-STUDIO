// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The piano roll: the tools, the mouse with its modifier keys, the note properties, the zoom levels and the keys.

use os_app::app::{Action, Win};
use os_app::piano::{self, KeyLabels, Lane, Tool};
use os_app::piano_tools::{self, NCmd};
use os_model::Note;

use super::{SHORTCUTS, both, same, used};
use crate::checks::{Check, Outcome};
use crate::desk::{Button::{self, Left, Right}, Desk};
use crate::lab::{BEAT, STEP, note};

const PIANO: &str = "pianoroll.htm";
const MENU: &str = "pianoroll_menu.htm";
const AREA: &str = "Piano roll";

pub(super) type Done = Result<Outcome, String>;
/// A note's start and end in steps from 0, and its key.
pub(super) type Span = (u32, u32, u16);

/// A check with an empty channel's piano roll in front.
pub(super) fn empty(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    used(&format!("piano.{id}"), AREA, page, expected, move |d| {
        d.app.state.selected_channel = 3;
        d.app.state.rack.select_only(3);
        d.focus(Win::PianoRoll);
        act(d)
    })
}

/// A check on four notes: steps 1 to 4 (key 60), 5 to 8 (62), 9 to 12 (64) and 13 to 16 (60).
pub(super) fn tune(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    empty(id, page, expected, move |d| {
        let p = d.app.state.session.project.get_mut();
        p.patterns[0].notes.extend([60, 62, 64, 60].iter().zip(0..).map(|(&key, i)| note(3, i * BEAT, BEAT, key)));
        p.patterns[0].notes.sort_by_key(|n| (n.position, n.channel));
        d.settle();
        act(d)
    })
}

pub(super) fn mine(d: &Desk) -> Vec<Note> {
    let mut notes: Vec<Note> = d.notes().into_iter().filter(|n| n.channel == 3).collect();
    notes.sort_by_key(|n| (n.position, n.key));
    notes
}

pub(super) fn spans(d: &Desk) -> Vec<Span> {
    mine(d).iter().map(|n| (n.position / STEP, (n.position + n.length) / STEP, n.key)).collect()
}

pub(super) const TUNE: [Span; 4] = [(0, 4, 60), (4, 8, 62), (8, 12, 64), (12, 16, 60)];

/// The keys of the selected notes, from the first to the last.
fn chosen(d: &Desk) -> Vec<(u32, u16)> {
    let s = &d.app.state;
    let notes = d.notes();
    let mut keys: Vec<_> = s.piano.selection(s.pattern(), Some(3)).iter().map(|&i| (notes[i].position / STEP, notes[i].key)).collect();
    keys.sort_unstable();
    keys
}

/// The point `step` steps in on a key's row.
fn at(d: &Desk, step: f32, key: u16) -> Result<(f32, f32), String> {
    let g = d.app.piano_geom().ok_or("the piano roll is not shown")?;
    let row = g.y_of(i32::from(key)) + g.row / 2.0;
    Ok((g.x_of(step * STEP as f32), row))
}

pub(super) fn click(d: &mut Desk, button: Button, held: &str, step: f32, key: u16) -> Result<(), String> {
    let p = at(d, step, key)?;
    d.click_at(button, held, p);
    Ok(())
}

fn drag(d: &mut Desk, button: Button, held: &str, from: (f32, u16), to: (f32, u16)) -> Result<(), String> {
    let (a, b) = (at(d, from.0, from.1)?, at(d, to.0, to.1)?);
    d.drag(button, held, a, b);
    Ok(())
}

/// Selects the notes that start at these steps.
pub(super) fn select(d: &mut Desk, starts: &[u32]) {
    let s = &mut d.app.state;
    let pattern = s.pattern();
    let picked = d_notes(s).iter().enumerate().filter(|(_, n)| n.channel == 3 && starts.contains(&(n.position / STEP))).map(|(i, _)| i).collect();
    s.piano.select(pattern, 3, picked);
}

fn d_notes(s: &os_app::app::State) -> Vec<Note> {
    os_app::piano::notes(&s.session).to_vec()
}

fn tool(d: &Desk) -> Tool {
    d.app.state.piano.tool
}

/// The bars across the window, and the first one in view, from 0.
fn view(d: &Desk) -> (f32, f32) {
    let g = d.app.piano_geom().expect("shown");
    let bar = (4 * BEAT) as f32;
    ((g.grid.w / g.ppt / bar * 100.0).round() / 100.0, (g.scroll_x / bar * 100.0).round() / 100.0)
}

/// Where the event panel shows the level `v` (0 at the bottom, 1 at the top) of the note at a step.
fn level(d: &Desk, step: f32, v: f32) -> Result<(f32, f32), String> {
    let panel = d.find(|a| *a == Action::PianoVelocity)?;
    Ok((at(d, step, 60)?.0 + 2.0, panel.bottom() - 2.0 - v * (panel.h - 4.0)))
}

/// A key that picks a tool.
fn picks(id: &str, key: &'static str, name: &str, wanted: Tool) -> Check {
    empty(id, SHORTCUTS, &format!("{key} picks the {name} tool"), move |d| {
        d.app.state.piano.tool = if wanted == Tool::Draw { Tool::Paint } else { Tool::Draw };
        d.key(key)?;
        Ok(same(tool(d), wanted))
    })
}

/// A key on the selected notes of the tune.
fn after(id: &str, page: &str, expected: &str, picked: &'static [u32], key: &'static str, wanted: Vec<Span>) -> Check {
    tune(id, page, expected, move |d| {
        select(d, picked);
        d.key(key)?;
        Ok(same(spans(d), wanted.clone()))
    })
}

/// A key that opens one of the tools' windows.
fn opens(key: &'static str, name: &'static str, win: Win) -> Check {
    tune(&format!("opens-{}", name.to_lowercase().replace(' ', "-")), SHORTCUTS, &format!("{key} opens the {name} tool"), move |d| {
        d.key(key)?;
        Ok(same(d.shown(win), true))
    })
}

fn with_tool(d: &mut Desk, wanted: Tool) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::PianoTool(wanted))
}

pub fn checks() -> Vec<Check> {
    let mut checks = vec![
        picks("tool-draw", "P", "Draw", Tool::Draw),
        picks("tool-paint", "B", "Paint", Tool::Paint),
        picks("tool-drum", "N", "Paint drum sequencer", Tool::PaintDrum),
        picks("tool-delete", "D", "Delete", Tool::Delete),
        picks("tool-mute", "T", "Mute", Tool::Mute),
        picks("tool-slice", "C", "Slice", Tool::Slice),
        picks("tool-select", "E", "Select", Tool::Select),
        picks("tool-zoom", "Z", "Zoom", Tool::Zoom),
        picks("tool-playback", "Y", "Playback", Tool::Playback),
        tune("quantize-right-alt", SHORTCUTS, "right Alt and a right click quantizes the notes", |d| {
            d.app.state.session.project.get_mut().patterns[0].notes.iter_mut().filter(|n| n.channel == 3).for_each(|n| n.position += 3);
            d.settle();
            let place = at(d, 5.0, 62)?;
            d.drag(Right, "RAlt", place, place);
            Ok(same(spans(d), TUNE.to_vec()))
        }),
        empty("back-wave", PIANO, "an audio file dropped on the piano roll shows behind the notes, and Alt+N hides it", |d| {
            let file = d.project().channels[0].sample_path.clone().ok_or("no sample")?;
            let over = at(d, 4.0, 60)?;
            d.app.mouse_move(over.0, over.1);
            d.app.drop_file(file.clone().into());
            d.settle();
            let shown = same((d.app.state.piano.wave.clone(), d.app.state.piano.wave_on), (Some(file), true));
            d.key("Alt+N")?;
            Ok(both(shown, same(d.app.state.piano.wave_on, false)))
        }),
        empty("back-wave-browser", PIANO, "a sample dragged from the browser to the piano roll does the same", |d| {
            let file = d.project().channels[0].sample_path.clone().ok_or("no sample")?;
            let over = at(d, 4.0, 60)?;
            d.app.mouse_move(over.0, over.1);
            d.app.browser_drop(os_app::views::browser::Item::Sample(file.clone()), true);
            Ok(both(same(d.app.state.piano.wave.clone(), Some(file)), same(d.project().channels.len(), 4)))
        }),
        empty("keyboard-view", SHORTCUTS, "M switches how the keyboard looks", |d| {
            d.key("M")?;
            let list = same(d.app.state.piano.key_list, true);
            d.key("M")?;
            Ok(both(list, same(d.app.state.piano.key_list, false)))
        }),
        empty("key-labels", MENU, "keyboard labels: every note, the white ones only, the scale's notes, or none", |d| {
            let mut got = Vec::new();
            let count = |d: &Desk| piano::labelled(&d.app.state).iter().filter(|&&l| l).count();
            got.push(count(d));
            for l in [KeyLabels::All, KeyLabels::Scale, KeyLabels::None] {
                piano_tools::run(&mut d.app, NCmd::KeyLabels(l));
                got.push(count(d));
            }
            piano_tools::run(&mut d.app, NCmd::KeyLabels(KeyLabels::All));
            piano_tools::run(&mut d.app, NCmd::WhiteLabels);
            got.push(count(d));
            Ok(same(got, vec![1, 12, 1, 0, 7]))
        }),
        empty("draw", PIANO, "in Draw a left click adds a note at the nearest snap line", |d| {
            click(d, Left, "", 4.2, 60)?;
            Ok(same(mine(d).iter().map(|n| (n.position / STEP, n.key)).collect::<Vec<_>>(), vec![(4, 60)]))
        }),
        empty("draw-drag", PIANO, "dragging before letting go moves the new note", |d| {
            drag(d, Left, "", (0.2, 60), (4.2, 62))?;
            Ok(same(mine(d).iter().map(|n| (n.position / STEP, n.key)).collect::<Vec<_>>(), vec![(4, 62)]))
        }),
        empty("draw-length", PIANO, "Shift with a drag adds a note and draws its length", |d| {
            drag(d, Left, "Shift", (0.2, 60), (7.9, 60))?;
            Ok(same(spans(d), vec![(0, 8, 60)]))
        }),
        empty("draw-alt", PIANO, "Alt adds a note without the snap", |d| {
            click(d, Left, "Alt", 4.5, 60)?;
            let at = mine(d).first().map(|n| n.position);
            Ok(Outcome { pass: at.is_some_and(|p| p.abs_diff(4 * STEP + STEP / 2) <= 2), measured: format!("tick {at:?}") })
        }),
        tune("last-length", PIANO, "new notes are as long as the note touched last", |d| {
            click(d, Left, "", 5.0, 62)?;
            click(d, Left, "", 4.2, 66)?;
            Ok(same(spans(d).contains(&(4, 8, 66)), true))
        }),
        tune("right-delete", PIANO, "in Draw a right click deletes a note", |d| {
            click(d, Right, "", 5.0, 62)?;
            Ok(same(spans(d), vec![TUNE[0], TUNE[2], TUNE[3]]))
        }),
        tune("right-delete-drag", PIANO, "dragging with the right button deletes every note on the way", |d| {
            drag(d, Right, "", (1.0, 60), (15.0, 60))?;
            Ok(same(spans(d), vec![TUNE[1], TUNE[2]]))
        }),
        tune("move", PIANO, "dragging a note moves it in time and pitch", |d| {
            drag(d, Left, "", (5.0, 62), (6.0, 65))?;
            Ok(same(spans(d), vec![TUNE[0], (5, 9, 65), TUNE[2], TUNE[3]]))
        }),
        tune("move-selection", PIANO, "dragging one selected note moves them all", |d| {
            select(d, &[4, 8]);
            drag(d, Left, "", (5.0, 62), (5.0, 63))?;
            Ok(same(spans(d), vec![TUNE[0], (4, 8, 63), (8, 12, 65), TUNE[3]]))
        }),
        tune("resize", PIANO, "dragging the right edge of a note changes its length", |d| {
            let edge = at(d, 8.0, 62)?;
            let to = at(d, 6.0, 62)?;
            d.drag(Left, "", (edge.0 - 2.0, edge.1), (to.0 - 2.0, to.1));
            Ok(same(spans(d), vec![TUNE[0], (4, 6, 62), TUNE[2], TUNE[3]]))
        }),
        tune("resize-left-off", PIANO, "resizing from the left edge is off until it is allowed in the menu", |d| {
            let edge = at(d, 4.0, 62)?;
            let to = at(d, 6.0, 62)?;
            d.drag(Left, "", (edge.0 + 2.0, edge.1), (to.0 + 2.0, to.1));
            Ok(same(spans(d)[1..3].to_vec(), vec![(6, 10, 62), (8, 12, 64)]))
        }),
        tune("resize-left", SHORTCUTS, "Ctrl+Alt+Home allows resizing from the left edge", |d| {
            d.key("Ctrl+Alt+Home")?;
            let edge = at(d, 4.0, 62)?;
            let to = at(d, 6.0, 62)?;
            d.drag(Left, "", (edge.0 + 2.0, edge.1), (to.0 + 2.0, to.1));
            Ok(same(spans(d), vec![TUNE[0], (6, 8, 62), TUNE[2], TUNE[3]]))
        }),
        tune("move-lock", PIANO, "Shift pressed after the click keeps the notes on their keys", |d| {
            let (from, to) = (at(d, 5.0, 62)?, at(d, 6.0, 66)?);
            d.app.mouse_move(from.0, from.1);
            d.app.mouse_down();
            d.app.shift = true;
            d.app.mouse_move(to.0, to.1);
            d.app.mouse_up();
            d.app.shift = false;
            Ok(same(spans(d), vec![TUNE[0], (5, 9, 62), TUNE[2], TUNE[3]]))
        }),
        tune("clone", PIANO, "Shift and a drag copies the selection", |d| {
            select(d, &[0]);
            drag(d, Left, "Shift", (1.0, 60), (17.0, 60))?;
            Ok(same(spans(d), vec![TUNE[0], TUNE[1], TUNE[2], TUNE[3], (16, 20, 60)]))
        }),
        empty("paint", PIANO, "Paint adds a note at every step of the drag", |d| {
            with_tool(d, Tool::Paint)?;
            d.app.state.piano.last_len = STEP;
            drag(d, Left, "", (0.5, 60), (3.5, 60))?;
            Ok(same(spans(d), vec![(0, 1, 60), (1, 2, 60), (2, 3, 60), (3, 4, 60)]))
        }),
        tune("drum-mute", PIANO, "in Paint drum sequencer mode a left click on a note mutes and unmutes it", |d| {
            with_tool(d, Tool::PaintDrum)?;
            click(d, Left, "", 5.0, 62)?;
            let muted = mine(d).iter().map(Note::muted).collect::<Vec<_>>();
            click(d, Left, "", 5.0, 62)?;
            Ok(both(same(muted, vec![false, true, false, false]), same(mine(d).iter().any(Note::muted), false)))
        }),
        empty("drum-length", PIANO, "in Paint drum sequencer mode the snap sets the note length", |d| {
            with_tool(d, Tool::PaintDrum)?;
            d.app.state.piano.last_len = 4 * STEP;
            drag(d, Left, "", (0.2, 60), (2.2, 60))?;
            Ok(same(spans(d), vec![(0, 1, 60), (1, 2, 60), (2, 3, 60)]))
        }),
        empty("drum-half", PIANO, "in Paint drum sequencer mode Alt paints at half the snap", |d| {
            with_tool(d, Tool::PaintDrum)?;
            drag(d, Left, "Alt", (0.1, 60), (1.9, 60))?;
            Ok(same(mine(d).iter().map(|n| n.position * 2 / STEP).collect::<Vec<_>>(), vec![0, 1, 2, 3]))
        }),
        tune("delete-tool", PIANO, "Delete removes the notes a drag passes over", |d| {
            with_tool(d, Tool::Delete)?;
            drag(d, Left, "", (1.0, 60), (15.0, 60))?;
            Ok(same(spans(d), vec![TUNE[1], TUNE[2]]))
        }),
        tune("mute-tool", PIANO, "Mute mutes the notes a drag passes over", |d| {
            with_tool(d, Tool::Mute)?;
            drag(d, Left, "", (1.0, 60), (15.0, 60))?;
            Ok(same(mine(d).iter().map(Note::muted).collect::<Vec<_>>(), vec![true, false, false, true]))
        }),
        tune("slice-tool", PIANO, "Slice cuts the notes on a vertical line", |d| {
            with_tool(d, Tool::Slice)?;
            drag(d, Left, "", (6.0, 64), (6.0, 59))?;
            Ok(same(spans(d), vec![TUNE[0], (4, 6, 62), (6, 8, 62), TUNE[2], TUNE[3]]))
        }),
        tune("slice-shift", PIANO, "with Slice, Shift and a click cut without a drag", |d| {
            with_tool(d, Tool::Slice)?;
            click(d, Left, "Shift", 6.0, 62)?;
            Ok(same(spans(d), vec![TUNE[0], (4, 6, 62), (6, 8, 62), TUNE[2], TUNE[3]]))
        }),
        tune("slice-right-shift", SHORTCUTS, "right Shift with the left button cuts in the Draw tool", |d| {
            drag(d, Left, "RShift", (6.0, 64), (6.0, 59))?;
            Ok(same(spans(d), vec![TUNE[0], (4, 6, 62), (6, 8, 62), TUNE[2], TUNE[3]]))
        }),
        tune("slice-trim", SHORTCUTS, "right Shift with the right button cuts and deletes the smaller part", |d| {
            drag(d, Right, "RShift", (7.0, 64), (7.0, 59))?;
            Ok(same(spans(d), vec![TUNE[0], (4, 7, 62), TUNE[2], TUNE[3]]))
        }),
        tune("select-tool", PIANO, "Select picks the notes in the box dragged", |d| {
            with_tool(d, Tool::Select)?;
            drag(d, Left, "", (3.9, 66), (11.0, 61))?;
            Ok(same(chosen(d), vec![(4, 62), (8, 64)]))
        }),
        tune("select-tool-shift", PIANO, "with Select, Shift adds a note to the selection and takes it off", |d| {
            with_tool(d, Tool::Select)?;
            click(d, Left, "", 1.0, 60)?;
            click(d, Left, "Shift", 5.0, 62)?;
            let two = chosen(d);
            click(d, Left, "Shift", 1.0, 60)?;
            Ok(both(same(two, vec![(0, 60), (4, 62)]), same(chosen(d), vec![(4, 62)])))
        }),
        tune("ctrl-box", PIANO, "Ctrl and a drag select the notes in the box in any tool", |d| {
            drag(d, Left, "Ctrl", (3.9, 66), (11.0, 61))?;
            Ok(same(chosen(d), vec![(4, 62), (8, 64)]))
        }),
        tune("ctrl-click", PIANO, "Ctrl and a click select a note", |d| {
            click(d, Left, "Ctrl", 5.0, 62)?;
            Ok(same(chosen(d), vec![(4, 62)]))
        }),
        tune("ctrl-shift", PIANO, "Ctrl+Shift adds notes to the selection and takes single ones off", |d| {
            click(d, Left, "Ctrl", 5.0, 62)?;
            drag(d, Left, "Ctrl+Shift", (7.9, 66), (15.0, 59))?;
            let more = chosen(d);
            click(d, Left, "Ctrl+Shift", 9.0, 64)?;
            Ok(both(same(more, vec![(4, 62), (8, 64), (12, 60)]), same(chosen(d), vec![(4, 62), (12, 60)])))
        }),
        tune("ctrl-empty", PIANO, "Ctrl and a click on empty space deselect all", |d| {
            select(d, &[0, 4]);
            click(d, Left, "Ctrl", 5.0, 66)?;
            Ok(same(chosen(d), vec![]))
        }),
        tune("ruler-select", PIANO, "Ctrl and a drag on the ruler select the notes of a time range", |d| {
            let y = d.find(|a| *a == Action::PianoRuler)?.cy();
            let (a, b) = (at(d, 4.0, 60)?.0, at(d, 12.0, 60)?.0);
            d.drag(Left, "Ctrl", (a, y), (b, y));
            Ok(both(same(d.app.state.piano.range, Some((4 * STEP, 12 * STEP))), same(chosen(d), vec![(4, 62), (8, 64)])))
        }),
        tune("ruler-double", PIANO, "a double click and drag on the ruler select the notes of a time range", |d| {
            let y = d.find(|a| *a == Action::PianoRuler)?.cy();
            let (a, b) = (at(d, 4.0, 60)?.0, at(d, 12.0, 60)?.0);
            d.click_at(Left, "", (a, y));
            d.drag(Left, "", (a, y), (b, y));
            Ok(same(d.app.state.piano.range, Some((4 * STEP, 12 * STEP))))
        }),
        tune("keys-select", PIANO, "Ctrl and a click on the preview keyboard select a pitch, a drag a range", |d| {
            let x = d.find(|a| *a == Action::PianoKeys)?.x + 4.0;
            let (low, high) = (at(d, 0.0, 60)?.1, at(d, 0.0, 62)?.1);
            d.click_at(Left, "Ctrl", (x, low));
            let one = chosen(d);
            d.drag(Left, "Ctrl", (x, low), (x, high));
            Ok(both(same(one, vec![(0, 60), (12, 60)]), same(chosen(d), vec![(0, 60), (4, 62), (12, 60)])))
        }),
        tune("zoom-box", PIANO, "Zoom fits the box dragged to the window", |d| {
            with_tool(d, Tool::Zoom)?;
            drag(d, Left, "", (4.0, 66), (12.0, 58))?;
            let v = view(d);
            Ok(Outcome { pass: (v.0 - 0.5).abs() < 0.03 && (v.1 - 0.25).abs() < 0.02, measured: format!("{} bars from bar {}", v.0, v.1 + 1.0) })
        }),
        tune("zoom-ctrl-right", PIANO, "in the other tools Ctrl with a right drag zooms", |d| {
            drag(d, Right, "Ctrl", (4.0, 66), (12.0, 58))?;
            let v = view(d);
            Ok(Outcome { pass: (v.0 - 0.5).abs() < 0.03, measured: format!("{} bars", v.0) })
        }),
        tune("zoom-pages", SHORTCUTS, "PgUp zooms in and PgDn out", |d| {
            let start = view(d).0;
            d.key("PgUp")?;
            let near = view(d).0;
            d.keys(&["PgDn", "PgDn"])?;
            Ok(Outcome { pass: near < start && view(d).0 > start, measured: format!("{start}, {near}, {} bars", view(d).0) })
        }),
        tune("zoom-levels", SHORTCUTS, "Shift+1, 2 and 3 are three zoom levels", |d| {
            let mut bars = Vec::new();
            for key in ["Shift+1", "Shift+2", "Shift+3"] {
                d.key(key)?;
                bars.push(view(d).0);
            }
            Ok(Outcome { pass: bars[0] > bars[1] && bars[1] > bars[2], measured: format!("{bars:?} bars") })
        }),
        tune("zoom-out", SHORTCUTS, "Shift+4 zooms all the way out", |d| {
            d.key("Shift+4")?;
            let far = view(d).0;
            d.key("PgDn")?;
            Ok(both(same(view(d).0 == far, true), Outcome { pass: far > 8.0, measured: format!("{far} bars") }))
        }),
        tune("zoom-selection", SHORTCUTS, "Shift+5 zooms to the time selection", |d| {
            d.app.state.piano.range = Some((4 * STEP, 12 * STEP));
            d.key("Shift+5")?;
            Ok(same(view(d), (0.5, 0.25)))
        }),
        tune("zoom-notes", SHORTCUTS, "Shift+6 fits the notes to the window", |d| {
            d.key("Shift+6")?;
            Ok(same(view(d), (1.0, 0.0)))
        }),
        tune("zoom-menu", PIANO, "a right click on the Zoom tool lists the quick zooms", |d| {
            d.click(Right, "", |a| *a == Action::PianoTool(Tool::Zoom))?;
            d.choose("Fit the notes")?;
            Ok(same(view(d), (1.0, 0.0)))
        }),
        tune("center", SHORTCUTS, "Shift+0 centers the view on the play position", |d| {
            d.app.state.session.pat_pos = 16 * BEAT;
            d.key("Shift+0")?;
            let (wide, first) = view(d);
            Ok(Outcome { pass: (first + wide / 2.0 - 4.0).abs() < 0.05, measured: format!("bar {} in the middle", first + wide / 2.0 + 1.0) })
        }),
        tune("wheel-property", PIANO, "Alt and the wheel over a note change its velocity", |d| {
            let p = at(d, 5.0, 62)?;
            let before = mine(d)[1].velocity;
            d.wheel("Alt", p, -1.0);
            let notes = mine(d);
            Ok(Outcome { pass: notes[1].velocity < before && notes[0].velocity == before, measured: format!("{before}, then {}", notes[1].velocity) })
        }),
        tune("wheel-fine", PIANO, "Ctrl+Alt and the wheel change it finely", |d| {
            let p = at(d, 5.0, 62)?;
            let before = mine(d)[1].velocity;
            d.wheel("Ctrl+Alt", p, -1.0);
            Ok(same(before - mine(d)[1].velocity, 1))
        }),
        tune("wheel-nudge", PIANO, "Shift+Alt and the wheel over a note move it in time", |d| {
            let p = at(d, 5.0, 62)?;
            d.wheel("Shift+Alt", p, 1.0);
            Ok(Outcome { pass: mine(d)[1].position > BEAT, measured: format!("tick {}", mine(d)[1].position) })
        }),
        tune("wheel-nudge-menu", PIANO, "with \"Nudge notes with mouse wheel\" on, Shift alone does it", |d| {
            d.click(Left, "", |a| *a == Action::PianoOptionsMenu)?;
            d.choose("Nudge notes with mouse wheel")?;
            let p = at(d, 5.0, 62)?;
            d.wheel("Shift", p, 1.0);
            Ok(Outcome { pass: mine(d)[1].position > BEAT, measured: format!("tick {}", mine(d)[1].position) })
        }),
        tune("panel-velocity", PIANO, "a click in the event panel sets the velocity of the note there", |d| {
            let p = level(d, 4.0, 0.5)?;
            d.click_at(Left, "", p);
            let v: Vec<u8> = mine(d).iter().map(|n| n.velocity).collect();
            Ok(Outcome { pass: v[1].abs_diff(64) < 4 && v[0] == v[2], measured: format!("{v:?}") })
        }),
        tune("panel-same", PIANO, "Shift and a drag in the event panel set the notes to one level", |d| {
            let (a, b) = (level(d, 0.0, 0.5)?, level(d, 12.0, 0.9)?);
            d.drag(Left, "Shift", a, b);
            let v: Vec<u8> = mine(d).iter().map(|n| n.velocity).collect();
            Ok(Outcome { pass: v.iter().all(|&x| x == v[0]) && v[0].abs_diff(64) < 4, measured: format!("{v:?}") })
        }),
        tune("panel-reset", PIANO, "Alt and a click in the event panel reset the level", |d| {
            let p = level(d, 4.0, 0.2)?;
            d.click_at(Left, "", p);
            let low = mine(d)[1].velocity;
            d.click_at(Left, "Alt", p);
            Ok(both(same(low < 50, true), same(mine(d)[1].velocity, 100)))
        }),
        tune("panel-lane", SHORTCUTS, "F and Shift+F go through the note properties", |d| {
            d.key("F")?;
            let first = d.app.state.piano.lane;
            d.key("Shift+F")?;
            Ok(both(same(first, Lane::Release), same(d.app.state.piano.lane, Lane::Cutoff)))
        }),
        tune("panel-flip", SHORTCUTS, "Shift+Enter shows and hides the event panel", |d| {
            let shown = |d: &Desk| !d.app.state.piano.split.panel_collapsed();
            let before = shown(d);
            d.key("Shift+Enter")?;
            let after = shown(d);
            d.key("Shift+Enter")?;
            Ok(same((before, after, shown(d)), (true, false, true)))
        }),
        after("nudge-snap", PIANO, "Shift and the arrow keys move the selection by the snap", &[4], "Shift+Right", vec![TUNE[0], (5, 9, 62), TUNE[2], TUNE[3]]),
        after("transpose", PIANO, "Shift+Up moves the selection up a semitone", &[4], "Shift+Up", vec![TUNE[0], (4, 8, 63), TUNE[2], TUNE[3]]),
        after("octave", SHORTCUTS, "Ctrl+Down moves the selection down an octave", &[4], "Ctrl+Down", vec![TUNE[0], (4, 8, 50), TUNE[2], TUNE[3]]),
        tune("nudge-pixel", PIANO, "Alt and the arrow keys move the selection by a pixel", |d| {
            select(d, &[4]);
            d.key("Alt+Right")?;
            let ppt = d.app.piano_geom().ok_or("not shown")?.ppt;
            let moved = mine(d)[1].position - BEAT;
            Ok(Outcome { pass: moved == (1.0 / ppt).round().max(1.0) as u32, measured: format!("{moved} ticks") })
        }),
        after("delete", SHORTCUTS, "Del deletes the selection", &[4, 8], "Del", vec![TUNE[0], TUNE[3]]),
        after("cut", SHORTCUTS, "Ctrl+X cuts the selection", &[4, 8], "Ctrl+X", vec![TUNE[0], TUNE[3]]),
        after("glue", SHORTCUTS, "Ctrl+G joins selected notes on one key that touch", &[0], "Ctrl+G", TUNE.to_vec()),
        after("discard-lengths", SHORTCUTS, "Shift+D makes the selected notes as short as the snap allows", &[4], "Shift+D", vec![TUNE[0], (4, 5, 62), TUNE[2], TUNE[3]]),
        tune("glue-touching", PIANO, "slicing a note and gluing the parts gives the note back", |d| {
            with_tool(d, Tool::Slice)?;
            drag(d, Left, "", (6.0, 64), (6.0, 59))?;
            let cut = mine(d).len();
            select(d, &[4, 6]);
            d.key("Ctrl+G")?;
            Ok(both(same(cut, 5), same(spans(d), TUNE.to_vec())))
        }),
        tune("duplicate", PIANO, "Ctrl+B repeats the notes to the right", |d| {
            d.key("Ctrl+B")?;
            let mut twice = TUNE.to_vec();
            twice.extend(TUNE.map(|(a, b, k)| (a + 16, b + 16, k)));
            Ok(same(spans(d), twice))
        }),
        tune("duplicate-range", PIANO, "a time selection sets the interval Ctrl+B repeats at", |d| {
            select(d, &[0]);
            d.app.state.piano.range = Some((0, 32 * STEP));
            d.key("Ctrl+B")?;
            Ok(same(spans(d).last().copied(), Some((32, 36, 60))))
        }),
        tune("select-all", SHORTCUTS, "Ctrl+A selects all and Ctrl+D none", |d| {
            d.key("Ctrl+A")?;
            let all = chosen(d).len();
            d.key("Ctrl+D")?;
            Ok(both(same(all, 4), same(chosen(d).len(), 0)))
        }),
        tune("invert", PIANO, "Shift+I inverts the selection", |d| {
            select(d, &[0, 4]);
            d.key("Shift+I")?;
            Ok(same(chosen(d), vec![(8, 64), (12, 60)]))
        }),
        tune("time-around", SHORTCUTS, "Ctrl+Enter selects the time of the selected notes", |d| {
            select(d, &[4, 8]);
            d.key("Ctrl+Enter")?;
            Ok(same(d.app.state.piano.range, Some((4 * STEP, 12 * STEP))))
        }),
        tune("time-after", SHORTCUTS, "Ctrl+Right selects the same length of time after it", |d| {
            d.app.state.piano.range = Some((0, 4 * STEP));
            d.key("Ctrl+Right")?;
            Ok(same(d.app.state.piano.range, Some((4 * STEP, 8 * STEP))))
        }),
        tune("insert-space", SHORTCUTS, "Ctrl+Insert adds the selected time and Ctrl+Del takes it out", |d| {
            d.app.state.piano.range = Some((4 * STEP, 8 * STEP));
            d.key("Ctrl+Ins")?;
            let wide = spans(d);
            d.app.state.piano.range = Some((4 * STEP, 8 * STEP));
            d.key("Ctrl+Del")?;
            Ok(both(same(wide, vec![TUNE[0], (8, 12, 62), (12, 16, 64), (16, 20, 60)]), same(spans(d), TUNE.to_vec())))
        }),
        tune("rotate", SHORTCUTS, "Ctrl+Shift+Right rotates the notes", |d| {
            d.key("Ctrl+A")?;
            d.key("Ctrl+Shift+Right")?;
            let starts: Vec<u32> = mine(d).iter().map(|n| n.position / STEP).collect();
            Ok(Outcome { pass: starts != [0, 4, 8, 12] && starts.len() == 4, measured: format!("steps {starts:?}") })
        }),
        tune("mute-keys", SHORTCUTS, "Alt+M mutes the selection and Alt+Shift+M unmutes it", |d| {
            select(d, &[4]);
            d.key("Alt+M")?;
            let on = mine(d)[1].muted();
            d.key("Alt+Shift+M")?;
            Ok(same((on, mine(d)[1].muted()), (true, false)))
        }),
        tune("group", PIANO, "Shift+G groups notes, so that moving one moves them all, and Alt+G ungroups", |d| {
            select(d, &[4, 8]);
            d.key("Shift+G")?;
            d.key("Ctrl+D")?;
            drag(d, Left, "", (5.0, 62), (5.0, 63))?;
            let together = spans(d);
            select(d, &[4, 8]);
            d.key("Alt+G")?;
            d.key("Ctrl+D")?;
            drag(d, Left, "", (5.0, 63), (5.0, 62))?;
            Ok(both(same(together[1..3].to_vec(), vec![(4, 8, 63), (8, 12, 65)]), same(spans(d)[1..3].to_vec(), vec![(4, 8, 62), (8, 12, 65)])))
        }),
        tune("recolor", SHORTCUTS, "Alt+C gives the selected notes the chosen color", |d| {
            select(d, &[4]);
            d.app.state.piano.colour = 5;
            d.key("Alt+C")?;
            Ok(same(mine(d).iter().map(Note::colour).collect::<Vec<_>>(), vec![0, 5, 0, 0]))
        }),
        tune("select-color", SHORTCUTS, "Shift+C selects the notes of the chosen color", |d| {
            select(d, &[4]);
            d.app.state.piano.colour = 5;
            d.keys(&["Alt+C", "Ctrl+D", "Shift+C"])?;
            Ok(same(chosen(d), vec![(4, 62)]))
        }),
        empty("slide", SHORTCUTS, "S makes the new notes slide and O gives them portamento", |d| {
            d.key("S")?;
            click(d, Left, "", 0.5, 60)?;
            d.keys(&["S", "O"])?;
            click(d, Left, "", 8.5, 60)?;
            Ok(same(mine(d).iter().map(|n| (n.slide(), n.porta())).collect::<Vec<_>>(), vec![(true, false), (false, true)]))
        }),
        tune("quantize", SHORTCUTS, "Ctrl+Q moves the notes to the grid", |d| {
            let p = d.app.state.session.project.get_mut();
            p.patterns[0].notes.iter_mut().filter(|n| n.channel == 3).for_each(|n| n.position += 5);
            d.key("Ctrl+Q")?;
            Ok(same(mine(d).iter().map(|n| n.position).collect::<Vec<_>>(), vec![0, BEAT, 2 * BEAT, 3 * BEAT]))
        }),
        tune("legato", SHORTCUTS, "Ctrl+L makes the notes last until the next one", |d| {
            let p = d.app.state.session.project.get_mut();
            p.patterns[0].notes.iter_mut().filter(|n| n.channel == 3).for_each(|n| n.length = STEP);
            d.key("Ctrl+L")?;
            Ok(same(spans(d)[..3].to_vec(), TUNE[..3].to_vec()))
        }),
        tune("chop", SHORTCUTS, "Ctrl+U chops the notes to the grid", |d| {
            d.key("Ctrl+U")?;
            Ok(same(mine(d).len(), 16))
        }),
        tune("undo", SHORTCUTS, "Ctrl+Z takes back the last change", |d| {
            select(d, &[4]);
            d.keys(&["Del", "Ctrl+Z"])?;
            Ok(same(spans(d), TUNE.to_vec()))
        }),
        tune("snap-off", SHORTCUTS, "Backspace switches the global snap off, so that notes move freely", |d| {
            d.key("Backspace")?;
            let (a, b) = (at(d, 5.0, 62)?, at(d, 5.0, 62)?);
            d.drag(Left, "", a, (b.0 + 5.0, b.1));
            let moved = mine(d)[1].position - BEAT;
            Ok(Outcome { pass: moved > 0 && !moved.is_multiple_of(STEP), measured: format!("{moved} ticks") })
        }),
        tune("channels", SHORTCUTS, "G and K go to the channel above and below, H and J to one with notes", |d| {
            let row = |d: &Desk| d.app.state.selected_channel + 1;
            let mut rows = Vec::new();
            for key in ["G", "K", "H", "J"] {
                d.key(key)?;
                rows.push(row(d));
            }
            Ok(same(rows, vec![3, 4, 2, 4]))
        }),
        tune("ghosts", SHORTCUTS, "Alt+V switches the ghost channels", |d| {
            let first = d.app.state.piano.ghosts;
            d.key("Alt+V")?;
            Ok(same(d.app.state.piano.ghosts, !first))
        }),
        tune("ghost-swap", PIANO, "a double right click on a ghost note goes to its channel", |d| {
            if !d.app.state.piano.ghosts {
                d.key("Alt+V")?;
            }
            d.app.state.session.project.get_mut().patterns[0].notes.push(note(2, 4 * STEP, 4 * STEP, 66));
            d.settle();
            click(d, Right, "", 5.0, 66)?;
            click(d, Right, "", 5.0, 66)?;
            Ok(same(d.app.state.selected_channel + 1, 3))
        }),
        tune("properties", PIANO, "a double click on a note opens its properties", |d| {
            click(d, Left, "", 5.0, 62)?;
            click(d, Left, "", 5.0, 62)?;
            Ok(same(d.app.state.shown(Win::PianoDlg), true))
        }),
        tune("chords-icon", PIANO, "a right click on the Tools icon opens the chord progression tool", |d| {
            d.click(Right, "", |a| *a == Action::PianoToolsMenu)?;
            Ok(same(d.shown(Win::PianoDlg), true))
        }),
        empty("snap-length", PIANO, "a right click on the snap icon sets the default note length", |d| {
            d.click(Right, "", |a| *a == Action::PianoSnapMenu)?;
            let menu = d.menu();
            Ok(Outcome { pass: menu.len() > 3, measured: menu.join(", ") })
        }),
        empty("target-wheel", PIANO, "the wheel over the target channel goes through the channels with notes, with Ctrl through all", |d| {
            let r = d.find(|a| *a == Action::PianoTarget)?;
            let p = (r.cx(), r.cy());
            d.wheel("Ctrl", p, 1.0);
            let all = d.app.state.selected_channel + 1;
            d.wheel("", p, 1.0);
            Ok(both(same(all, 3), same(d.app.state.selected_channel + 1, 2)))
        }),
        empty("copy-paste", PIANO, "Ctrl+C and Ctrl+V bring notes to another channel", |d| {
            d.app.state.session.project.get_mut().patterns[0].notes.push(note(3, 0, BEAT, 60));
            d.settle();
            d.keys(&["Ctrl+A", "Ctrl+C", "G", "Ctrl+V"])?;
            Ok(same(d.notes().iter().filter(|n| n.channel == 2).map(|n| (n.position, n.length, n.key)).collect::<Vec<_>>(), vec![(0, BEAT, 60)]))
        }),
        tune("select-odd", MENU, "Shift+O selects the notes off the beat", |d| {
            let notes = &mut d.app.state.session.project.get_mut().patterns[0].notes;
            notes.push(note(3, 6 * STEP, STEP, 70));
            notes.sort_by_key(|n| (n.position, n.channel));
            d.settle();
            d.key("Shift+O")?;
            Ok(same(chosen(d), vec![(6, 70)]))
        }),
    ];
    checks.extend([
        opens("Alt+Q", "Quantize", Win::PianoDlg),
        opens("Alt+U", "Chop", Win::PianoDlg),
        opens("Alt+L", "Articulate", Win::PianoDlg),
        opens("Alt+S", "Strum", Win::Strum),
        opens("Alt+A", "Arpeggiate", Win::Arp),
        opens("Alt+F", "Flam", Win::PianoDlg),
        opens("Alt+W", "Claw machine", Win::PianoDlg),
        opens("Alt+K", "Limit", Win::PianoDlg),
        opens("Alt+Y", "Flip", Win::PianoDlg),
        opens("Alt+R", "Randomize", Win::PianoDlg),
        opens("Alt+X", "Scale levels", Win::PianoDlg),
        opens("Alt+O", "LFO", Win::PianoDlg),
        opens("Alt+P", "Chord progression", Win::PianoDlg),
    ]);
    checks
}
