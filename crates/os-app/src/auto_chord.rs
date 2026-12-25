// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The piano roll's automatic chords. Top down, the clicked note is the top of a chord built below it; bottom up, a
//! chord is chosen near the click, and need not hold the clicked note. Both keep to the scale and lead on from the
//! chord before. Also Create chords: a chord under each note of a melody.
//!
//! FL's manual says what the two do, not how a chord is chosen: the choice here is Lemon Studio's own.

use os_model::Note;

use crate::app::State;
use crate::piano::{self, TOP_KEY};

/// The undo step of Create chords.
pub const CREATE: &str = "Create chords";

/// The scale chords are made of, as pitch classes from its root up: the highlighted one, else the one the pattern's
/// notes suggest, else C major. A scale of other than seven notes has no thirds to stack: the major or minor scale on
/// its root stands in.
fn scale(s: &State) -> Vec<i32> {
    let h = s.session.project.scale_highlight.unwrap_or_default();
    let (index, root) = if h.is_scale() {
        (h.mode as usize, h.label_root())
    } else {
        let notes = piano::notes(&s.session);
        let used = notes.iter().fold(0u16, |m, n| m | 1 << (n.key % 12));
        let first = notes.iter().min_by_key(|n| (n.position, n.key)).map_or(0, |n| (n.key % 12) as u8);
        os_model::detect_scale(used, first).unwrap_or((0, 0))
    };
    let set = os_model::scale_keys(index, root);
    let root = i32::from(root);
    let classes: Vec<i32> = (0..12).map(|d| (root + d) % 12).filter(|pc| set & (1 << pc) != 0).collect();
    if classes.len() == 7 {
        return classes;
    }
    let minor = set & (1 << ((root + 3) % 12)) != 0 && set & (1 << ((root + 4) % 12)) == 0;
    let steps = if minor { [0, 2, 3, 5, 7, 8, 10] } else { [0, 2, 4, 5, 7, 9, 11] };
    steps.iter().map(|d| (root + d) % 12).collect()
}

/// The keys of the last chord before `tick` in the channel: the notes of the latest start.
fn before(notes: &[Note], ch: u16, tick: u32) -> Vec<i32> {
    let mine = || notes.iter().filter(|n| n.channel == ch && n.position < tick);
    let Some(at) = mine().map(|n| n.position).max() else { return Vec::new() };
    mine().filter(|n| n.position == at).map(|n| i32::from(n.key)).collect()
}

/// How far the voices move from `from` to `to`, per note.
fn motion(from: &[i32], to: &[i32]) -> f32 {
    if from.is_empty() || to.is_empty() {
        return 0.0;
    }
    to.iter().map(|k| from.iter().map(|f| (f - k).abs()).min().unwrap_or(0)).sum::<i32>() as f32 / to.len() as f32
}

/// The pitch classes of the chord on each degree of the scale: triads, and with `sevenths` those with a seventh.
fn chords(scale: &[i32], sevenths: bool) -> Vec<(usize, Vec<i32>)> {
    let on = |d: usize, n: usize| (d, (0..n).map(|k| scale[(d + 2 * k) % 7]).collect::<Vec<_>>());
    (0..7).map(|d| on(d, 3)).chain((0..7).filter(|_| sevenths).map(|d| on(d, 4))).collect()
}

/// How much a degree is held back: the tonic, fourth, fifth and sixth come first, the diminished seventh last.
const DEGREE: [f32; 7] = [0.0, 0.8, 1.2, 0.2, 0.1, 0.3, 3.0];

/// One of the three best choices; `turn` picks, so the same place gives another chord the next time.
fn choose(mut v: Vec<(f32, Vec<i32>)>, turn: u64) -> Vec<i32> {
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    v.truncate(3);
    if v.is_empty() {
        return Vec::new();
    }
    let i = (turn % v.len() as u64) as usize;
    v.swap_remove(i).1
}

fn same_chord(a: &[i32], b: &[i32]) -> bool {
    let set = |v: &[i32]| v.iter().fold(0u16, |m, k| m | 1 << k.rem_euclid(12));
    set(a) == set(b)
}

/// A chord whose highest note is `top`: the chord's other notes right below it, each once.
fn below(scale: &[i32], top: i32, prev: &[i32], turn: u64) -> Vec<i32> {
    let pc = top.rem_euclid(12);
    let made: Vec<(f32, Vec<i32>)> = chords(scale, true)
        .into_iter()
        .filter(|(_, c)| c.contains(&pc))
        .map(|(d, c)| {
            let mut keys = vec![top];
            keys.extend((1..12).map(|k| top - k).filter(|k| c.contains(&k.rem_euclid(12))));
            let seventh = if c.len() == 4 { 1.0 } else { 0.0 };
            let again = if same_chord(prev, &keys) { 2.0 } else { 0.0 };
            (DEGREE[d] + seventh + again + motion(prev, &keys), keys)
        })
        .collect();
    // A note outside the scale: the plain major or minor triads it tops.
    let made = if made.is_empty() { vec![(0.0, vec![top, top - 5, top - 8]), (0.5, vec![top, top - 5, top - 9])] } else { made };
    choose(made, turn)
}

/// A chord near `key`: every inversion of every triad whose middle is within a third of it.
fn around(scale: &[i32], key: i32, prev: &[i32], turn: u64) -> Vec<i32> {
    let mut made = Vec::new();
    for (d, c) in chords(scale, false) {
        for low in key - 9..=key {
            if !c.contains(&low.rem_euclid(12)) {
                continue;
            }
            let keys: Vec<i32> = (0..12).map(|k| low + k).filter(|k| c.contains(&k.rem_euclid(12))).collect();
            let middle = (keys[0] + keys[keys.len() - 1]) as f32 / 2.0;
            let far = (middle - key as f32).abs();
            if far <= 4.0 {
                let again = if same_chord(prev, &keys) { 4.0 } else { 0.0 };
                made.push((DEGREE[d] + 0.5 * far + again + motion(prev, &keys), keys));
            }
        }
    }
    choose(made, turn)
}

/// The next number of the piano roll's random state.
fn turn(s: &mut State) -> u64 {
    let x = &mut s.piano.rng;
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    *x >> 8
}

/// The keys an automatic chord stamps for a click on row `key` at `tick`, the clicked key first when it is in it.
pub fn stamped(s: &mut State, ch: u16, tick: u32, key: i32, bottom_up: bool) -> Vec<i32> {
    let (scale, turn) = (scale(s), turn(s));
    let prev = before(piano::notes(&s.session), ch, tick);
    let keys = if bottom_up { around(&scale, key, &prev, turn) } else { below(&scale, key, &prev, turn) };
    keys.into_iter().filter(|k| (0..=TOP_KEY).contains(k)).collect()
}

/// Create chords: under each of the channel's notes that start in the ruler's time selection (every note without one),
/// the highest where several start together, the rest of a chord as long and as loud as it. Each chord is a group.
/// Returns how many chords were made.
pub fn create(s: &mut State, ch: u16) -> usize {
    let range = s.piano.range;
    let scale = scale(s);
    let mut melody: Vec<Note> = piano::notes(&s.session)
        .iter()
        .filter(|n| n.channel == ch && !n.muted() && range.is_none_or(|(a, b)| (a..b).contains(&n.position)))
        .copied()
        .collect();
    melody.sort_by_key(|n| (n.position, std::cmp::Reverse(n.key)));
    melody.dedup_by_key(|n| n.position);
    if melody.is_empty() {
        return 0;
    }
    piano::snapshot_as(&mut s.session, CREATE);
    let mut prev = Vec::new();
    for top in &melody {
        // The smoothest chord each time: a whole melody is not left to chance.
        let keys = below(&scale, i32::from(top.key), &prev, 0);
        let group = crate::note_groups::free_group(piano::notes(&s.session));
        let notes = &mut piano::pattern_mut(&mut s.session).notes;
        for &k in keys.iter().filter(|k| (0..=TOP_KEY).contains(*k)) {
            let there = notes.iter_mut().find(|n| n.channel == ch && n.position == top.position && i32::from(n.key) == k);
            match there {
                Some(n) => n.unk14 = group,
                None => notes.push(Note { key: k as u16, unk14: group, ..*top }),
            }
        }
        prev = keys;
    }
    s.piano.clear_selection();
    s.piano.range = range;
    s.session.dirty = true;
    melody.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    const C_MAJOR: [i32; 7] = [0, 2, 4, 5, 7, 9, 11];

    #[test]
    fn every_chord_keeps_to_the_scale() {
        for key in 48..84 {
            for turn in 0..3 {
                let up = around(&C_MAJOR, key, &[60, 64, 67], turn);
                assert!(up.len() == 3 && up.iter().all(|k| C_MAJOR.contains(&k.rem_euclid(12))), "{key}: {up:?}");
                if C_MAJOR.contains(&(key % 12)) {
                    let down = below(&C_MAJOR, key, &[60, 64, 67], turn);
                    assert_eq!(down.iter().max(), Some(&key));
                    assert!(down.len() >= 3 && down.iter().all(|k| C_MAJOR.contains(&k.rem_euclid(12))), "{key}: {down:?}");
                }
            }
        }
    }

    #[test]
    fn the_same_place_gives_different_chords() {
        assert_ne!(below(&C_MAJOR, 72, &[], 0), below(&C_MAJOR, 72, &[], 1));
        assert_ne!(around(&C_MAJOR, 60, &[], 0), around(&C_MAJOR, 60, &[], 1));
    }
}
