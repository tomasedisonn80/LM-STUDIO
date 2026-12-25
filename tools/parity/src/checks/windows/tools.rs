// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The piano roll's tool dialogs: each is opened by its key, set, accepted, and the notes are looked at.

use os_app::app::{Action, State};
use os_app::arpeggiate;
use os_app::piano_dlg::{Act, Tool};
use os_app::quantize::Mode;
use os_model::Note;

use super::both;
use super::piano::{Done, Span, TUNE, empty, mine, select, spans, tune};
use super::same;
use crate::checks::{Check, Outcome};
use crate::desk::{Button::Left, Desk};
use crate::lab::{BEAT, STEP, note};

fn accept(d: &mut Desk) -> Result<(), String> {
    d.click(Left, "", |a| *a == Action::PianoDlg(Act::Accept))
}

/// Opens a tool by its key and accepts it with these settings.
fn run(d: &mut Desk, key: &str, tool: Tool, set: impl Fn(&mut State)) -> Result<(), String> {
    d.key(key)?;
    if d.app.state.piano_dlg.tool != tool {
        return Err(format!("{key} does not open it"));
    }
    set(&mut d.app.state);
    accept(d)
}

/// The tune's spans after a tool.
fn makes(id: &str, page: &str, expected: &str, key: &'static str, tool: Tool, set: impl Fn(&mut State) + Copy + 'static, wanted: Vec<Span>) -> Check {
    tune(id, page, expected, move |d| {
        run(d, key, tool, set)?;
        Ok(same(spans(d), wanted.clone()))
    })
}

/// A check on these notes: ticks, length and key.
fn score(id: &str, page: &str, expected: &str, notes: Vec<(u32, u32, u16)>, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    empty(id, page, expected, move |d| {
        let p = d.app.state.session.project.get_mut();
        p.patterns[0].notes.extend(notes.iter().map(|&(at, len, key)| note(3, at, len, key)));
        p.patterns[0].notes.sort_by_key(|n| (n.position, n.channel));
        d.settle();
        act(d)
    })
}

/// One chord of three notes, a bar long.
fn chord(id: &str, page: &str, expected: &str, act: impl Fn(&mut Desk) -> Done + 'static) -> Check {
    score(id, page, expected, [60, 64, 67].map(|k| (0, 4 * BEAT, k)).to_vec(), act)
}

fn starts(d: &Desk) -> Vec<(u32, u16)> {
    mine(d).iter().map(|n| (n.position, n.key)).collect()
}

fn velocities(d: &Desk) -> Vec<u8> {
    mine(d).iter().map(|n| n.velocity).collect()
}

fn strum(d: &mut Desk, set: impl Fn(&mut os_app::strum::Settings)) -> Result<(), String> {
    d.key("Alt+S")?;
    set(&mut d.app.state.strum.set);
    d.click(Left, "", |a| *a == Action::Strum(os_app::strum::Act::Accept))
}

fn arp(d: &mut Desk, set: impl Fn(&mut arpeggiate::Settings)) -> Result<(), String> {
    d.key("Alt+A")?;
    set(&mut d.app.state.arp.set);
    d.click(Left, "", |a| *a == Action::Arp(arpeggiate::Act::Accept))
}

fn keys(notes: &[Note]) -> Vec<u16> {
    let mut keys: Vec<u16> = notes.iter().map(|n| n.key).collect();
    keys.sort_unstable();
    keys.dedup();
    keys
}

pub fn checks() -> Vec<Check> {
    let sixteen = || (0..16).map(|i| (i * STEP, STEP, 60)).collect::<Vec<_>>();
    let half = STEP / 2;
    let late = move || (0..4).map(|i| (i * BEAT + half, BEAT, 60)).collect::<Vec<_>>();
    vec![
        makes("flip-vertical", "pianoroll_flip.htm", "Flip Vertically turns the pitches over", "Alt+Y", Tool::Flip,
            |s| (s.piano_dlg.flip.horizontal, s.piano_dlg.flip.vertical) = (false, true),
            vec![(0, 4, 64), (4, 8, 62), (8, 12, 60), (12, 16, 64)]),
        score("flip-horizontal", "pianoroll_flip.htm", "Flip Horizontally mirrors the score in time; Preserve Start Times keeps the places where notes start",
            vec![(0, BEAT, 60), (BEAT, 3 * BEAT, 64)], |d| {
                run(d, "Alt+Y", Tool::Flip, |s| s.piano_dlg.flip.preserve = false)?;
                let mirrored = spans(d);
                d.key("Ctrl+Z")?;
                run(d, "Alt+Y", Tool::Flip, |s| s.piano_dlg.flip.preserve = true)?;
                let kept: Vec<_> = starts(d).iter().map(|&(at, key)| (at / STEP, key)).collect();
                Ok(both(same(mirrored, vec![(0, 12, 64), (12, 16, 60)]), same(kept, vec![(0, 64), (4, 60)])))
            }),
        tune("flip-selection", "pianoroll_flip.htm", "Flip works on the selected notes only, when there are any", |d| {
            select(d, &[0, 8]);
            run(d, "Alt+Y", Tool::Flip, |s| (s.piano_dlg.flip.horizontal, s.piano_dlg.flip.vertical) = (false, true))?;
            Ok(same(spans(d), vec![(0, 4, 64), (4, 8, 62), (8, 12, 60), (12, 16, 60)]))
        }),
        tune("tool-reset", "pianoroll_flip.htm", "Reset brings a tool back to its default state", |d| {
            d.key("Alt+Y")?;
            let first = d.app.state.piano_dlg.flip;
            d.app.state.piano_dlg.flip.vertical = !first.vertical;
            d.click(Left, "", |a| *a == Action::PianoDlg(Act::Reset))?;
            Ok(same(d.app.state.piano_dlg.flip == os_app::flip::Settings::default(), true))
        }),
        tune("tool-undo", "pianoroll_flip.htm", "Ctrl+Z takes an accepted tool back in one step", |d| {
            run(d, "Alt+Y", Tool::Flip, |s| s.piano_dlg.flip.vertical = true)?;
            let changed = spans(d) != TUNE;
            d.key("Ctrl+Z")?;
            Ok(both(same(changed, true), same(spans(d), TUNE.to_vec())))
        }),
        tune("scale-multiply", "pianoroll_scale.htm", "Multiply at 50% halves the velocities and keeps their differences in proportion", |d| {
            for (n, v) in d.app.state.session.project.get_mut().patterns[0].notes.iter_mut().filter(|n| n.channel == 3).zip([40, 60, 80, 100]) {
                n.velocity = v;
            }
            run(d, "Alt+X", Tool::Levels, |s| s.piano_dlg.levels.mult = 0.5)?;
            let v = velocities(d);
            let pass = v.iter().zip([20u8, 30, 40, 50]).all(|(&v, w)| v.abs_diff(w) <= 1);
            Ok(Outcome { pass, measured: format!("{v:?}") })
        }),
        tune("scale-offset", "pianoroll_scale.htm", "Offset adds the same to every level", |d| {
            let notes = &mut d.app.state.session.project.get_mut().patterns[0].notes;
            for (n, v) in notes.iter_mut().filter(|n| n.channel == 3).zip([40, 50, 60, 70]) {
                n.velocity = v;
            }
            run(d, "Alt+X", Tool::Levels, |s| s.piano_dlg.levels.offset = 0.25)?;
            let v = velocities(d);
            let pass = v.windows(2).all(|w| (9..=11).contains(&w[1].saturating_sub(w[0]))) && v[0].abs_diff(72) <= 1;
            Ok(Outcome { pass, measured: format!("{v:?}") })
        }),
        makes("limit-range", "pianoroll_limit.htm", "notes outside the range are moved by octaves into it", "Alt+K", Tool::Limit,
            |s| s.piano_dlg.limit.range = Some((48, 59)),
            vec![(0, 4, 48), (4, 8, 50), (8, 12, 52), (12, 16, 48)]),
        makes("limit-root", "pianoroll_limit.htm", "the root key moves the whole score by its distance", "Alt+K", Tool::Limit,
            |s| s.piano_dlg.limit.transpose = -5,
            vec![(0, 4, 55), (4, 8, 57), (8, 12, 59), (12, 16, 55)]),
        score("claw-trash", "pianoroll_claw.htm", "Trash every 4/4 of a beat takes every fourth step out; Stretch to compensate fills the space again",
            sixteen(), |d| {
                run(d, "Alt+W", Tool::Claw, |s| (s.piano_dlg.claw.trash, s.piano_dlg.claw.stretch) = (3, false))?;
                let (count, end) = (mine(d).len(), mine(d).last().map(|n| n.position + n.length));
                d.key("Ctrl+Z")?;
                run(d, "Alt+W", Tool::Claw, |s| (s.piano_dlg.claw.trash, s.piano_dlg.claw.stretch) = (3, true))?;
                let stretched = (mine(d).len(), mine(d).last().map(|n| n.position + n.length));
                Ok(both(same((count, end), (12, Some(12 * STEP))), same(stretched, (12, Some(16 * STEP)))))
            }),
        score("claw-time", "pianoroll_claw.htm", "Time distortion pushes the notes toward one end of the period", sixteen(), |d| {
            run(d, "Alt+W", Tool::Claw, |s| (s.piano_dlg.claw.trash, s.piano_dlg.claw.time, s.piano_dlg.claw.period) = (9, 0.75, 2))?;
            let at: Vec<u32> = mine(d).iter().map(|n| n.position).collect();
            let gaps: Vec<u32> = at.windows(2).map(|w| w[1] - w[0]).collect();
            let falling = gaps.windows(2).all(|w| w[1] <= w[0] + 1);
            let rising = gaps.windows(2).all(|w| w[1] + 1 >= w[0]);
            Ok(Outcome { pass: gaps.first() != gaps.last() && (falling || rising), measured: format!("gaps {gaps:?}") })
        }),
        score("lfo", "pianoroll_lfo.htm", "the LFO draws a sine over the bar into the levels", sixteen(), |d| {
            d.app.state.piano.lane = os_app::piano::Lane::Velocity;
            run(d, "Alt+O", Tool::Lfo, |s| {
                let k = &mut s.piano_dlg.lfo.start;
                (k.value, k.range, k.speed) = (0.5, 0.5, 0.0);
            })?;
            let v = velocities(d);
            let (top, low) = (v[4], v[12]);
            Ok(Outcome { pass: v.len() == 16 && top > 100 && low < 28 && v[0].abs_diff(64) < 16, measured: format!("{v:?}") })
        }),
        score("quantize-start", "pianoroll_qnt.htm", "Start time all the way right puts the starts on the grid, in the middle halfway", late(), move |d| {
            let set = |share: f32| move |s: &mut State| (s.piano_dlg.quant.start, s.piano_dlg.quant.mode) = (share, Mode::LeaveDuration);
            run(d, "Alt+Q", Tool::Quantize, set(0.5))?;
            let middle = starts(d)[1].0 - BEAT;
            d.key("Ctrl+Z")?;
            run(d, "Alt+Q", Tool::Quantize, set(1.0))?;
            let notes = mine(d);
            let on_grid = notes.iter().all(|n| n.position.is_multiple_of(STEP) && n.length == BEAT);
            Ok(Outcome { pass: on_grid && middle != half && !middle.is_multiple_of(STEP), measured: format!("{middle} ticks late, then on the grid: {on_grid}") })
        }),
        score("quantize-leave-end", "pianoroll_qnt.htm", "Leave end time keeps the ends of the notes", late(), |d| {
            let ends = |d: &Desk| mine(d).iter().map(|n| n.position + n.length).collect::<Vec<_>>();
            let before = ends(d);
            run(d, "Alt+Q", Tool::Quantize, |s| (s.piano_dlg.quant.start, s.piano_dlg.quant.mode) = (1.0, Mode::LeaveEnd))?;
            let moved = mine(d).iter().all(|n| n.position.is_multiple_of(STEP));
            Ok(both(same(moved, true), same(ends(d) == before, true)))
        }),
        tune("chop", "pianoroll_chp.htm", "Chop cuts each note into pieces that cover it, grouped with Group notes on", |d| {
            run(d, "Alt+U", Tool::Chop, |s| s.piano_dlg.chop.group = true)?;
            let notes = mine(d);
            let length: u32 = notes.iter().map(|n| n.length).sum();
            let grouped = notes.iter().all(|n| n.unk14 != 0);
            Ok(Outcome { pass: notes.len() > 4 && length <= 4 * BEAT && grouped, measured: format!("{} pieces, {length} ticks, grouped: {grouped}", notes.len()) })
        }),
        tune("chop-time", "pianoroll_chp.htm", "Time Multiplier to the left runs the pattern faster, into more pieces", |d| {
            let mut counts = Vec::new();
            for mul in [3, 1] {
                run(d, "Alt+U", Tool::Chop, move |s| s.piano_dlg.chop.time_mul = mul)?;
                counts.push(mine(d).len());
                d.key("Ctrl+Z")?;
            }
            Ok(Outcome { pass: counts[1] > counts[0], measured: format!("{} pieces, then {}", counts[0], counts[1]) })
        }),
        tune("randomize-levels", "pianoroll_random.htm", "with Pattern off the notes stay and their velocities change", |d| {
            let before = velocities(d);
            run(d, "Alt+R", Tool::Randomize, |s| {
                s.piano_dlg.rand.pattern = false;
                s.piano_dlg.rand.amounts = [0.5; 6];
            })?;
            Ok(both(same(spans(d), TUNE.to_vec()), same(velocities(d) == before, false)))
        }),
        empty("randomize-pattern", "pianoroll_random.htm", "Pattern makes notes within the octaves of Range, fewer with less Population", |d| {
            let mut made = Vec::new();
            for population in [1.0, 0.3] {
                run(d, "Alt+R", Tool::Randomize, move |s| {
                    let r = &mut s.piano_dlg.rand;
                    (r.pattern, r.levels, r.octave, r.range, r.population, r.glue) = (true, false, 5, 1, population, false);
                })?;
                made.push(mine(d));
                d.key("Ctrl+Z")?;
            }
            let within = made.iter().flatten().all(|n| (60..72).contains(&n.key));
            Ok(Outcome { pass: within && made[0].len() > made[1].len() && !made[1].is_empty(), measured: format!("{} notes, then {}, in range: {within}", made[0].len(), made[1].len()) })
        }),
        empty("randomize-seed", "pianoroll_random.htm", "the Seed arrows give another combination", |d| {
            d.key("Alt+R")?;
            let first = starts(d);
            d.click(Left, "", |a| *a == Action::PianoDlg(Act::Seed { levels: false, up: true }))?;
            let second = starts(d);
            Ok(both(same(first.is_empty() || second.is_empty(), false), same(first == second, false)))
        }),
        chord("strum-up", "pianoroll_strum.htm", "a positive start time strums from the low to the high notes, a negative one from the high to the low", |d| {
            let mut orders = Vec::new();
            for time in [0.4, -0.4] {
                strum(d, |s| s.time = time)?;
                orders.push(starts(d));
                d.key("Ctrl+Z")?;
            }
            let order = |v: &Vec<(u32, u16)>| v.iter().map(|n| n.1).collect::<Vec<_>>();
            let apart = orders.iter().all(|v| v.windows(2).all(|w| w[0].0 < w[1].0));
            let got = (apart, order(&orders[0]), order(&orders[1]));
            Ok(same(got, (true, vec![60, 64, 67], vec![67, 64, 60])))
        }),
        chord("strum-end", "pianoroll_strum.htm", "Preserve end keeps the ends of strummed notes", |d| {
            strum(d, |s| (s.time, s.preserve_end) = (0.4, true))?;
            Ok(same(mine(d).iter().map(|n| n.position + n.length).collect::<Vec<_>>(), vec![4 * BEAT; 3]))
        }),
        chord("strum-velocity", "pianoroll_strum.htm", "a positive velocity makes each strummed note softer than the one before", |d| {
            strum(d, |s| (s.time, s.vel) = (0.4, 0.4))?;
            let v = velocities(d);
            Ok(Outcome { pass: v[0] > v[1] && v[1] > v[2], measured: format!("{v:?}") })
        }),
        score("strum-alternate", "pianoroll_strum.htm", "Alternate direction turns the strum round at every other chord",
            [0, 1].iter().flat_map(|&b| [60, 64, 67].map(|k| (b * 4 * BEAT, 4 * BEAT, k))).collect(), |d| {
                strum(d, |s| (s.time, s.alternate) = (0.4, true))?;
                Ok(same(starts(d).iter().map(|n| n.1).collect::<Vec<_>>(), vec![60, 64, 67, 67, 64, 60]))
            }),
        score("flam", "pianoroll_flam.htm", "Flam adds a quick stroke to a note; with Before it comes ahead of the note", vec![(BEAT, BEAT, 60)], |d| {
            let mut made = Vec::new();
            for before in [false, true] {
                run(d, "Alt+F", Tool::Flam, move |s| s.piano_dlg.flam.before = before)?;
                made.push(mine(d));
                d.key("Ctrl+Z")?;
            }
            let first: Vec<u32> = made.iter().filter_map(|v| v.first()).map(|n| n.position).collect();
            let pass = made.iter().all(|v| v.len() == 2) && first[0] == BEAT && first[1] < BEAT;
            Ok(Outcome { pass, measured: format!("{} and {} notes, the first at {first:?}", made[0].len(), made[1].len()) })
        }),
        chord("arpeggiate", "pianoroll_arpeggiate.htm", "Arpeggiate plays the chord's notes one at a time; Range adds octaves", |d| {
            let mut made = Vec::new();
            for range in [1, 2] {
                arp(d, |s| s.range = range)?;
                made.push(mine(d));
                d.key("Ctrl+Z")?;
            }
            let alone = made.iter().all(|v| v.windows(2).all(|w| w[0].position + w[0].length <= w[1].position));
            let got = (alone, keys(&made[0]), keys(&made[1]));
            Ok(same(got, (true, vec![60, 64, 67], vec![60, 64, 67, 72, 76, 79])))
        }),
        chord("arpeggiate-gate", "pianoroll_arpeggiate.htm", "Gate shortens the arpeggiated notes", |d| {
            let mut lengths = Vec::new();
            for gate in [1.0, 0.5] {
                arp(d, |s| s.gate = gate)?;
                lengths.push(mine(d)[0].length);
                d.key("Ctrl+Z")?;
            }
            Ok(same(lengths[1] * 2, lengths[0]))
        }),
    ]
}
