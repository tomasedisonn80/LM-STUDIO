// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Piano roll ▸ Tools ▸ Riff machine (Alt+E): a riff built in eight steps, each of which can be switched off: note
//! progression, chords, arpeggiation, mirroring, levels, articulation, groove and fit. It opens as a sheet
//! (`crate::sheet`) with a page per step; the piano roll shows and plays the riff as it changes, and Accept makes it
//! one undo step.
//!
//! The progressions, chord shapes, arpeggio patterns and grooves are Lemon Studio's own; mirroring, levels, groove and
//! fit are the piano roll tools of those names (`flip`, `randomize`, `quantize`, `limit`).

use crate::app::{App, State};
use crate::arpeggiate::{Pattern, Row as Mark};
use crate::sheet::{unit, Page, Purpose, Row, Sheet, Unit};
use crate::{chords, flip, limit, piano, quantize, randomize};
use os_model::Note;

/// Scale degrees of a chord each; a riff takes them round and round.
const PROGRESSIONS: [(&str, &[usize]); 12] = [
    ("Home and away", &[0, 3, 4, 0]),
    ("Four chords", &[0, 4, 5, 3]),
    ("Sad four chords", &[5, 3, 0, 4]),
    ("Turnaround", &[0, 5, 3, 4]),
    ("Two and five", &[1, 4, 0, 0]),
    ("Falling", &[0, 6, 5, 4]),
    ("Climbing", &[0, 1, 2, 3]),
    ("Lifting", &[3, 4, 5, 0]),
    ("Blues", &[0, 0, 0, 0, 3, 3, 0, 0, 4, 3, 0, 4]),
    ("Circle", &[0, 3, 6, 2, 5, 1, 4, 0]),
    ("Rocking", &[0, 3]),
    ("One chord", &[0]),
];

/// Scale steps above the note.
const CHORDS: [(&str, &[usize]); 9] = [
    ("Triad", &[0, 2, 4]),
    ("Seventh", &[0, 2, 4, 6]),
    ("Ninth", &[0, 2, 4, 6, 8]),
    ("Sixth", &[0, 2, 4, 5]),
    ("Suspended second", &[0, 1, 4]),
    ("Suspended fourth", &[0, 3, 4]),
    ("Fifth", &[0, 4]),
    ("Fifth and octave", &[0, 4, 7]),
    ("Octave", &[0, 7]),
];

const ARPS: [&str; 10] = ["Up", "Down", "Up and down", "Inwards", "Broken", "Gallop", "Off the beat", "Root and top", "Chord pulse", "Random"];
const MODES: [&str; 3] = ["Normal", "Flip", "Alternate"];

/// Where a bar's marks lie, in 96ths of a beat, and how far apart.
const GROOVES: [(&str, u32, u32); 9] = [
    // Name, grid, how late every second mark is.
    ("Sixteenths", 24, 0),
    ("Sixteenths, light swing", 24, 4),
    ("Sixteenths, swing", 24, 8),
    ("Sixteenths, hard swing", 24, 12),
    ("Eighths", 48, 0),
    ("Eighths, swing", 48, 16),
    ("Eighth triplets", 32, 0),
    ("Sixteenth triplets", 16, 0),
    ("Quarters", 96, 0),
];

/// Where the riff goes and what it is counted in.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    channel: u16,
    colour: u8,
    ppq: u32,
    /// The snap, a sixteenth without one.
    step: u32,
    bar: u32,
    start: u32,
    /// The notes there: the selected ones, or all of the channel's.
    base: Vec<Note>,
}

fn names<T>(of: &[(&'static str, T)]) -> Vec<&'static str> {
    of.iter().map(|x| x.0).collect()
}

/// The scales by name, "(none)" first.
fn scales() -> Vec<String> {
    std::iter::once("(none)".to_string()).chain((chords::FIRST_SCALE..=chords::ENTRIES.len()).map(|k| chords::label(k).to_string())).collect()
}

fn keys() -> Vec<String> {
    (0..=10).flat_map(|o| limit::KEYS.map(|k| format!("{k}{o}"))).collect()
}

/// TOOLS > Riff machine...: a new channel with a preset drawn from the instruments' own, then the Riff machine on it.
pub fn on_new_channel(app: &mut App) {
    use crate::presets;
    let instruments: Vec<String> = app.state.session.plugins.available.iter().map(|a| presets::folder_name(&a.desc.name)).collect();
    let melodic = |path: &std::path::Path| {
        let p = path.to_string_lossy().to_lowercase();
        !["drum", "kit", "perc", "fx", "effect", "loop", "noise"].iter().any(|w| p.contains(w))
    };
    let sounds: Vec<std::path::PathBuf> = presets::factory_plugins()
        .into_iter()
        .filter(|p| instruments.iter().any(|i| i == p))
        .flat_map(|p| presets::factory(&app.state.session.settings, p))
        .map(|p| p.path)
        .filter(|p| melodic(p))
        .collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64 | 1);
    let pick = os_session::perform::Rng(now).below(sounds.len());
    if let Some(m) = sounds.get(pick).and_then(|p| crate::presets_ui::in_new_channel(app, p)) {
        app.say(m);
    }
    app.state.raise(crate::app::Win::PianoRoll);
    open(app);
}

pub fn open(app: &mut App) {
    let s = &mut app.state;
    let Some(channel) = piano::channel(s) else { return };
    crate::control_ui::settle_ids(s);
    let project = &s.session.project;
    let ppq = u32::from(project.ppq.max(4));
    let start = s.piano.range.map_or(0, |r| r.0);
    let bars = project.pattern_bars(s.pattern());
    let bar = bars.iter().rev().find(|b| b.0 <= start).or(bars.first()).map_or(ppq * 4, |b| b.1).max(1);
    let all = piano::notes(&s.session);
    let base: Vec<Note> = piano::targets(s).into_iter().filter_map(|i| all.get(i).copied()).collect();
    let step = crate::piano_snap::unit(s).filter(|u| *u > 1).unwrap_or(ppq / 4).max(1);
    let place = Place { channel, colour: s.piano.colour, ppq, step, bar, start, base };
    let existing = !place.base.is_empty() && !s.piano.selection(s.pattern(), Some(channel)).is_empty();
    let on = |name, on, rows| Page { name, on: Some(on), rows };
    let pages = vec![
        Page {
            name: "Riff",
            on: None,
            rows: vec![
                Row::slider("bars", "Length", "How many bars the riff covers", 4.0, 1.0, 32.0, Unit::Bars),
                Row::check("existing", "Work on existing score", "Start from the selected notes, or all of the channel's, instead of a new riff", existing),
                Row::check("upto", "Preview up to current step", "Play the riff as it is after the step whose page is open", false),
            ],
        },
        on("1 Progression", true, vec![
            Row::choice("prog", "Pattern", "The chords' roots, as steps of the scale", names(&PROGRESSIONS), 0),
            Row::choice("prog_mul", "Time mul", "How long a chord lasts", ["Half a bar", "1 bar", "2 bars", "4 bars"], 1),
            Row::percent("prog_vol", "Volume", "The notes' velocity", 0.78),
        ]),
        on("2 Chords", true, vec![
            Row::choice("chord", "Pattern", "The chord built on each note", names(&CHORDS), 0),
            Row::choice("inv", "Inversion", "How many of the lowest notes go up an octave", ["None", "First", "Second"], 0),
            Row::check("open", "Open voicing", "The second note goes up an octave", false),
            Row::percent("chord_vol", "Volume", "The added notes' velocity against the root's", 1.0),
        ]),
        on("3 Arpeggio", true, vec![
            Row::choice("arp", "Pattern", "The order the chord's notes play in", ARPS, 0),
            Row::choice("arp_mode", "Pattern mode", "As it is, upside down, or each in turn", MODES, 0),
            Row::choice("arp_mul", "Time mul", "A note's length in snap steps", ["1/2 step", "1 step", "2 steps", "3 steps", "4 steps"], 2),
            Row::slider("range", "Range", "Octaves the arpeggio runs through", 1.0, 1.0, 4.0, Unit::Whole),
            Row::choice("range_mode", "Range mode", "Octaves going up, down, or both", ["Up", "Down", "Up and down"], 0),
            Row::choice("sync", "Sync", "When the pattern starts again", ["Time", "Block", "Chord"], 2),
            Row::slider("gate", "Gate", "How much of its length each note sounds", 0.9, 0.05, 1.0, Unit::Percent),
        ]),
        on("4 Mirror", false, vec![
            Row::check("fliph", "Flip horizontally", "Play the riff backwards", true),
            Row::check("keep", "Preserve start times", "The rhythm stays, the keys go backwards", true),
            Row::check("flipv", "Flip vertically", "Turn the riff upside down", false),
        ]),
        on("5 Levels", true, {
            let level = |key, label, hint, v| Row::slider(key, label, hint, v, -1.0, 1.0, Unit::Signed);
            vec![
                level("l0", "Panning", "How far the panning may move", 0.0),
                level("l1", "Velocity", "How far the velocity may move", 0.2),
                level("l2", "Release", "How far the release velocity may move", 0.0),
                level("l3", "Mod X", "How far modulation X may move", 0.0),
                level("l4", "Mod Y", "How far modulation Y may move", 0.0),
                level("l5", "Pitch", "How far the fine pitch may move", 0.0),
                Row::check("reset", "Reset before processing", "Start from the default values instead of the notes'", false),
                Row::check("bipolar", "Bipolar", "Move values both up and down", true),
                Row::slider("lseed", "Seed", "Another number draws other values", 1.0, 0.0, 999.0, Unit::Whole),
            ]
        }),
        on("6 Articulation", false, vec![
            Row::slider("len", "Multiply", "Times each note's length", 1.0, 0.1, 4.0, Unit::Times),
            Row::percent("var", "Variation", "How far lengths differ from each other", 0.0),
            Row::check("own", "Use lengths", "Work on the notes' own lengths, not on the time to the next note", true),
            Row::slider("aseed", "Seed", "Another number draws other lengths", 1.0, 0.0, 999.0, Unit::Whole),
        ]),
        on("7 Groove", false, vec![
            Row::choice("groove", "Pattern", "Where the notes are pulled to", GROOVES.map(|g| g.0), 2),
            Row::percent("gstart", "Start time", "How far starts move to the groove", 1.0),
            Row::percent("gsens", "Sensitivity", "How far from the groove a note may be and still move", 1.0),
            Row::percent("gdur", "Duration", "How far lengths or ends move", 0.5),
            Row::choice("gmode", "Quantize", "What happens to the notes' ends", quantize::Mode::ALL.map(|m| m.name()), 0),
        ]),
        on("8 Fit", true, vec![
            Row::choice("key", "Key", "The riff's key", limit::KEYS, usize::from(s.piano.scale_root % 12)),
            Row::choice("scale", "Scale", "The riff's scale", scales(), s.piano.scale.saturating_sub(chords::FIRST_SCALE - 1).max(1)),
            Row::choice("snap", "Snap", "Where a note halfway between two keys goes", limit::Snap::ALL.map(|x| x.name()), 0),
            Row::choice("lo", "Lowest key", "The bottom of the range", keys(), 48),
            Row::choice("hi", "Highest key", "The top of the range", keys(), 84),
            Row::check("wrap", "Wrap to bottom", "Notes above the range start again at its bottom", false),
            Row::slider("move", "Offset", "Semitones added at the end", 0.0, -36.0, 36.0, Unit::Whole),
        ]),
    ];
    let mut sheet = Sheet::new("Riff machine", Purpose::Riff(Box::new(place)), pages);
    sheet.random = true;
    sheet.extras = &[("Start over", "Every step back as it opened"), ("Throw dice", "A new riff: other patterns and other seeds")];
    app.open_sheet(sheet);
}

/// An extra button of the sheet: Start over, Throw dice.
pub fn extra(f: &mut Sheet, i: usize) {
    if i == 0 {
        return f.reset_all();
    }
    let page = f.page;
    // Key, range, lengths and the groove are the player's; the notes and seeds are the dice's.
    for p in 1..=4 {
        f.page = p;
        f.randomize();
    }
    f.page = page;
    for key in ["lseed", "aseed"] {
        let seed = (unit(&mut f.rng) * 1000.0).floor();
        f.set_num(key, seed);
    }
    f.set_num("prog_vol", 0.78);
    let gate = f.num("gate").max(0.3);
    f.set_num("gate", gate);
}

/// The key `n` steps of the scale `on` (by pitch class) above `key`, or below it.
fn along(on: &[bool; 12], key: i32, n: i32) -> i32 {
    let mut k = key;
    let mut left = n.abs();
    while left > 0 && (0..200).contains(&k) {
        k += n.signum();
        left -= i32::from(on[k.rem_euclid(12) as usize]);
    }
    k
}

/// The riff the sheet describes, after its steps up to `last`.
fn riff(f: &Sheet, c: &Place, last: usize) -> Vec<Note> {
    let on = |step: usize| step <= last && f.pages.get(step).is_some_and(|p| p.on == Some(true));
    let root = f.pick("key") as i32;
    let scale = match f.pick("scale") {
        0 => 0,
        k => k + chords::FIRST_SCALE - 1,
    };
    let in_scale = chords::classes(if scale == 0 { chords::FIRST_SCALE } else { scale }, root as u8);
    let end = c.start.saturating_add(f.num("bars") as u32 * c.bar);
    let mut notes = if f.check("existing") {
        c.base.clone()
    } else {
        let (_, degrees) = PROGRESSIONS[if on(1) { f.pick("prog") } else { PROGRESSIONS.len() - 1 }];
        let each = if on(1) { (c.bar << f.pick("prog_mul")) / 2 } else { c.bar }.max(1);
        let velocity = (if on(1) { f.num("prog_vol") } else { 0.78 } * 128.0).round().clamp(1.0, 128.0) as u8;
        (c.start..end)
            .step_by(each as usize)
            .zip(degrees.iter().cycle())
            .map(|(at, &d)| {
                let key = along(&in_scale, 60 + root, d as i32);
                let mut n = Note { length: each.min(end - at), key: key as u16, velocity, ..Note::step(c.channel, at) };
                n.set_colour(c.colour);
                n
            })
            .collect()
    };
    notes.sort_by_key(|n| (n.position, n.key));
    if on(2) {
        notes = chorded(f, &notes, &in_scale);
    }
    if on(3) {
        notes = arpeggio(f, &notes, c);
    }
    if on(4) {
        notes = flip::flip(notes, &flip::Settings { horizontal: f.check("fliph"), preserve: f.check("keep"), vertical: f.check("flipv") });
        notes.sort_by_key(|n| (n.position, n.key));
    }
    if on(5) {
        let amounts = ["l0", "l1", "l2", "l3", "l4", "l5"].map(|k| f.num(k) as f32);
        let set = randomize::Settings { levels: true, amounts, reset_before: f.check("reset"), bipolar: f.check("bipolar"), levels_seed: f.num("lseed") as u32, ..Default::default() };
        notes = randomize::levels(notes, &set);
    }
    if on(6) {
        articulate(f, &mut notes, end);
    }
    if on(7) {
        let (_, grid, late) = GROOVES[f.pick("groove")];
        let rows = (0..384 / grid).map(|k| Mark::plain(k * grid + if k % 2 == 1 { late } else { 0 }, grid, 60)).collect();
        let mut set = quantize::Settings { start: f.num("gstart") as f32, dur: f.num("gdur") as f32, mode: quantize::Mode::ALL[f.pick("gmode")], levels: [0.0; 6], ..Default::default() };
        set.set_sens_pos(f.num("gsens") as f32);
        notes = quantize::quantize(notes, &Pattern { name: String::new(), path: None, ppq: 96, rows }, &set, c.ppq);
    }
    if on(8) {
        let (a, b) = (f.pick("lo") as u16, f.pick("hi") as u16);
        let range = (a.min(b), a.max(b));
        let set = limit::Settings { key: root as u8, scale, snap: limit::Snap::ALL[f.pick("snap")], wrap: f.check("wrap"), range: Some(range), transpose: f.num("move") as i32 };
        notes = limit::limit(notes, &set, range);
    }
    let top = piano::TOP_KEY as u16;
    for n in &mut notes {
        (n.channel, n.key, n.length) = (c.channel, n.key.min(top), n.length.max(1));
    }
    notes
}

/// Step 2: a chord on every note.
fn chorded(f: &Sheet, notes: &[Note], in_scale: &[bool; 12]) -> Vec<Note> {
    let (_, shape) = CHORDS[f.pick("chord")];
    let (inversion, volume) = (f.pick("inv"), f.num("chord_vol"));
    let mut out = Vec::new();
    for n in notes {
        let mut keys: Vec<(i32, bool)> = shape.iter().enumerate().map(|(i, &d)| (along(in_scale, i32::from(n.key), d as i32), i > 0)).collect();
        if f.check("open") && keys.len() > 2 {
            keys[1].0 += 12;
        }
        for k in keys.iter_mut().take(inversion.min(shape.len() - 1)) {
            k.0 += 12;
        }
        keys.sort_unstable();
        keys.dedup_by_key(|k| k.0);
        out.extend(keys.into_iter().filter(|k| k.0 <= piano::TOP_KEY).map(|(key, added)| {
            let velocity = if added { (f64::from(n.velocity) * volume).round().max(1.0) as u8 } else { n.velocity };
            Note { key: key as u16, velocity, ..*n }
        }));
    }
    out
}

/// The tones an arpeggio pattern plays of `n`, one entry per step; an empty one rests.
fn arp_steps(pattern: usize, n: usize) -> Vec<Vec<usize>> {
    let one = |v: Vec<usize>| v.into_iter().map(|i| vec![i.min(n - 1)]).collect::<Vec<_>>();
    match pattern {
        0 => one((0..n).collect()),
        1 => one((0..n).rev().collect()),
        2 => one((0..n).chain((1..n.saturating_sub(1)).rev()).collect()),
        3 => one((0..n).map(|i| if i % 2 == 0 { i / 2 } else { n - 1 - i / 2 }).collect()),
        4 => one(vec![0, n - 1, 1, n - 1]),
        5 => vec![vec![0], vec![], vec![1.min(n - 1)], vec![n - 1]],
        6 => (0..n).flat_map(|i| [vec![], vec![i]]).collect(),
        7 => one(vec![0, n - 1]),
        _ => vec![(0..n).collect()],
    }
}

/// Step 3: the notes that start together are chopped up and played one after another.
fn arpeggio(f: &Sheet, notes: &[Note], c: &Place) -> Vec<Note> {
    let (pattern, mode) = (f.pick("arp"), f.pick("arp_mode"));
    let len = [c.step / 2, c.step, c.step * 2, c.step * 3, c.step * 4][f.pick("arp_mul")].max(1);
    let (octaves, range_mode) = (f.num("range") as usize, f.pick("range_mode"));
    let gate = f.num("gate");
    let mut rng = (f.num("lseed") as u64 + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::new();
    let mut from = 0;
    let first = notes.first().map_or(0, |n| n.position);
    // Every octave in turn: up, down, or up and back.
    let round: Vec<usize> = match range_mode {
        0 => (0..octaves).collect(),
        1 => (0..octaves).rev().collect(),
        _ => (0..octaves).chain((1..octaves.saturating_sub(1)).rev()).collect(),
    };
    while let Some(head) = notes.get(from) {
        let to = from + notes[from..].iter().take_while(|n| n.position == head.position).count();
        let mut block = notes[from..to].to_vec();
        block.sort_by_key(|n| n.key);
        let next = notes.get(to).map_or(u32::MAX, |n| n.position);
        let end = block.iter().map(|n| n.position.saturating_add(n.length)).max().unwrap_or(0).min(next);
        let steps = arp_steps(pattern, block.len());
        let zero = match f.pick("sync") {
            0 => 0,
            1 => first,
            _ => head.position,
        };
        let mut at = head.position;
        while at < end {
            let k = ((at - zero.min(at)) / len) as usize;
            let (turn, i) = (k / steps.len(), k % steps.len());
            let octave = round[turn % round.len()] as i32 * 12;
            let turned = mode == 1 || (mode == 2 && turn % 2 == 1);
            let tones = if pattern == 9 { vec![(unit(&mut rng) * block.len() as f64) as usize] } else { steps[i].clone() };
            for t in tones {
                let n = block[if turned { block.len() - 1 - t } else { t }];
                let length = (f64::from(len.min(end - at)) * gate).round().max(1.0) as u32;
                let key = i32::from(n.key) + octave;
                if key <= piano::TOP_KEY {
                    out.push(Note { position: at, length, key: key as u16, ..n });
                }
            }
            at += len;
        }
        from = to;
    }
    out
}

/// Step 6: each note's length, or the time to the next one, times the multiplier and a draw.
fn articulate(f: &Sheet, notes: &mut [Note], end: u32) {
    let (times, variation) = (f.num("len"), f.num("var"));
    let mut rng = (f.num("aseed") as u64 + 1).wrapping_mul(0xa24b_aed4_963e_e407) | 1;
    let starts: Vec<u32> = notes.iter().map(|n| n.position).collect();
    for n in notes.iter_mut() {
        let next = starts.iter().copied().filter(|&s| s > n.position).min().unwrap_or(end.max(n.position + 1));
        let whole = if f.check("own") { n.length } else { next - n.position };
        let draw = 1.0 + variation * (2.0 * unit(&mut rng) - 1.0);
        n.length = (f64::from(whole) * times * draw).round().max(1.0) as u32;
    }
}

/// Puts the riff in the piano roll: over the notes it was made from, or in place of the channel's notes in its bars.
fn put(s: &mut State, f: &Sheet, c: &Place, last: usize) {
    let new = riff(f, c, last);
    let end = c.start.saturating_add(f.num("bars") as u32 * c.bar);
    let gone: Vec<usize> = if f.check("existing") {
        piano::targets(s)
    } else {
        let notes = piano::notes(&s.session).iter().enumerate();
        notes.filter(|(_, n)| n.channel == c.channel && (c.start..end).contains(&n.position)).map(|(i, _)| i).collect()
    };
    let p = piano::pattern_mut(&mut s.session);
    let mut i = 0;
    p.notes.retain(|_| {
        i += 1;
        !gone.contains(&(i - 1))
    });
    let from = p.notes.len();
    p.notes.extend(new);
    let to = p.notes.len();
    s.piano.select(s.pattern(), c.channel, (from..to).collect());
    piano::finish_edit(s);
    s.session.dirty = true;
}

/// The sheet changed: the riff it makes shows and plays in the piano roll.
pub fn preview(s: &mut State, f: &Sheet, c: &Place) {
    if !crate::piano_dlg::restore_script(s) {
        return;
    }
    let last = if f.check("upto") && f.page > 0 { f.page } else { 8 };
    let _ = crate::piano_dlg::script_preview(s, |s| {
        put(s, f, c, last);
        Ok(())
    });
}

/// The sheet closed: the notes as they were, or the riff as one undo step.
pub fn close(s: &mut State, f: &Sheet, c: &Place, accept: bool) {
    const STEP: &str = "Riff machine";
    if !crate::piano_dlg::restore_script(s) || !accept {
        return;
    }
    let number = s.pattern();
    if s.session.project.pattern(number).is_none() {
        let notes = riff(f, c, 8);
        crate::piano_dlg::in_new_pattern(s, STEP, number, c.channel, &notes);
    } else {
        piano::snapshot_as(&mut s.session, STEP);
        put(s, f, c, 8);
    }
    s.message = Some("Piano roll: riff accepted".into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{Key, NamedKey};
    use crate::sheet::SHit;

    fn app() -> App {
        let mut app = App::new(None);
        app.state.session.project = crate::locked::Locked::new(crate::projects::test_project());
        app.state.raise(crate::app::Win::PianoRoll);
        app
    }

    fn own(app: &App) -> Vec<Note> {
        let ch = piano::channel(&app.state);
        let mut v: Vec<Note> = piano::notes(&app.state.session).iter().filter(|n| Some(n.channel) == ch).copied().collect();
        v.sort_by_key(|n| (n.position, n.key));
        v
    }

    fn page_off(app: &mut App, but: &[usize]) {
        let f = app.sheet().unwrap();
        for (i, p) in f.pages.iter_mut().enumerate().skip(1) {
            p.on = Some(but.contains(&i));
        }
    }

    #[test]
    fn each_step_builds_on_the_one_before() {
        let mut app = app();
        let before = own(&app);
        open(&mut app);
        page_off(&mut app, &[1]);
        app.sheet_changed();
        let keys = |app: &App| own(app).iter().map(|n| (n.position, n.key)).collect::<Vec<_>>();
        let bar = 384;
        assert_eq!(keys(&app), [(0, 60), (bar, 65), (2 * bar, 67), (3 * bar, 60)], "C major: C F G C");
        page_off(&mut app, &[1, 2]);
        app.sheet_changed();
        assert_eq!(keys(&app)[..6], [(0, 60), (0, 64), (0, 67), (bar, 65), (bar, 69), (bar, 72)]);
        page_off(&mut app, &[1, 2, 3]);
        app.sheet().unwrap().set_num("range", 2.0);
        app.sheet_changed();
        let riff = own(&app);
        let step = riff[1].position;
        assert!(step > 0 && riff.iter().all(|n| n.position % step == 0 && n.length <= step));
        assert_eq!(riff[..6].iter().map(|n| n.key).collect::<Vec<_>>(), [60, 64, 67, 72, 76, 79], "up, then an octave higher");
        // Up to the chords again, on the chord page.
        app.sheet().unwrap().set_check("upto", true);
        app.sheet_click(SHit::Page(2), false);
        assert_eq!(own(&app).len(), 12);
        // Closed without Accept, nothing is left of it.
        app.key(&Key::Named(NamedKey::Escape), false, false);
        assert!(app.sheet().is_none());
        assert_eq!(own(&app), before);
    }

    #[test]
    fn accept_is_one_undo_step_and_fit_keeps_the_scale() {
        let mut app = app();
        let before = own(&app);
        open(&mut app);
        for _ in 0..12 {
            app.sheet_click(SHit::Extra(1), false);
            app.sheet().unwrap().set_pick("key", 2);
            app.sheet().unwrap().set_num("range", 4.0);
            app.sheet_changed();
            let c = chords::classes(chords::FIRST_SCALE, 2);
            let riff = own(&app);
            assert!(!riff.is_empty() && riff.iter().all(|n| c[usize::from(n.key % 12)] && (48..=84).contains(&n.key)), "{riff:?}");
        }
        let shown = own(&app);
        app.key(&Key::Named(NamedKey::Enter), false, false);
        assert_eq!(own(&app), shown, "accepted as it was heard");
        crate::history_ui::undo(&mut app.state);
        assert_eq!(own(&app), before);
    }

    /// Work on existing score: a selected chord is arpeggiated; the notes not selected stay.
    #[test]
    fn existing_notes_are_worked_on() {
        let mut app = app();
        let ch = piano::channel(&app.state).unwrap();
        let note = |position, key| Note { position, length: 384, key, velocity: 100, ..Note::step(ch, 0) };
        piano::paste(&mut app.state, &[note(0, 62), note(0, 65), note(0, 69)], 384 * 8);
        let rest = own(&app).len() - 3;
        open(&mut app);
        assert!(app.sheet().unwrap().check("existing"));
        page_off(&mut app, &[3]);
        app.sheet_changed();
        let all = own(&app);
        let made: Vec<u16> = all.iter().filter(|n| n.position >= 384 * 8).map(|n| n.key).collect();
        assert_eq!(all.len() - made.len(), rest);
        assert_eq!(made[..4], [62, 65, 69, 62]);
        app.key(&Key::Named(NamedKey::Escape), false, false);
        assert_eq!(own(&app).len(), rest + 3);
    }
}
