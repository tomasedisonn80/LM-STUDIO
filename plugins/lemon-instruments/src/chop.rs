// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Chop: a loop cut into slices, one to a key, with level, filter, speed and start moved by an envelope, an LFO,
//! velocity, chance and two modulation knobs.
//!
//! It stands in for FL's Slicex. The start of that plugin's saved state is public (DawVert): it holds the loop's path
//! and, unless it was left on disk, the loop itself as a WAV file whose cue points are the slices. Those are played
//! from key 60 up. The rest (the keys given to slices, the articulators and their curves) has no public layout.
//!
//! The knobs go for every slice. A second deck holds another loop, which the keys, a note's color, its velocity or
//! chance bring in. What a slice has of its own, markers moved by hand and drawn envelopes are lines after the path.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, Weak};

use lemon_slicer::{dump, slicing};
use lemon_small_fx::waves::Peaks;
use lemon_small_fx::{view, Control, Picked, Stroke};
use nih_plug::prelude::{new_nonzero_u32, AudioIOLayout};
use os_engine::sample::{from_bytes, load_shared, Sample};
use os_hostlink::NoteOut;
use os_theme::design::lemon as brand;
use os_ui::kit::lemon::plug;
use os_ui::{Canvas, Font, Rect};

use crate::bank::{resolve, Zone};
use crate::deep::drawn::{self, Curve};
use crate::def::{def, line, mid, names, pct, sec, switch, tab, time, Def, Line, Page, Unit};
use crate::instrument;
use crate::parts::{sine, Adsr, Env, Noise, Phase, Svf, Tuned};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const CUT_BY: usize = 0;
const SENSE: usize = 1;
const PIECES: usize = 2;
const FIRST: usize = 3;
const WHOLE: usize = 4;
const REVERSE: usize = 5;
const HALF: usize = 6;
const ALONE: usize = 7;
const FREE_START: usize = 8;
const LEVEL: usize = 9;
const PITCH: usize = 10;
const CHANCE: usize = 11;
const LFO: usize = 12;
const X: usize = 13;
const Y: usize = 14;
const FILTER: usize = 15;
const CUTOFF: usize = 16;
const RES: usize = 17;
const AMP: usize = 18;
const ENV: usize = 22;
const RATE: usize = 24;
const PAN: usize = 25;
const SPEED: usize = 26;
const START: usize = 27;
/// Six sources for each of the targets, target by target.
const MATRIX: usize = 28;
const SOURCES: usize = 6;
const TARGETS: usize = 5;
/// Everything from here on came later.
const LATER: usize = MATRIX + SOURCES * TARGETS;
const LAYERS: usize = LATER;
const FADE: usize = LATER + 1;
const DECK: usize = LATER + 2;
const SLICE: usize = LATER + 3;
const STRETCH: usize = LATER + 4;
const TIMES: usize = LATER + 5;
const GRAIN: usize = LATER + 6;
const SMOOTH: usize = LATER + 7;
const BACK_COLORS: usize = LATER + 8;
const DRAWN: usize = LATER + 9;
const POINT: usize = LATER + 10;
/// And these after that.
const LAST: usize = LATER + 11;
const ART: usize = LAST;
const ART_TARGET: usize = LAST + 1;
const ART_SOURCE: usize = LAST + 2;
const ART_POINT: usize = LAST + 3;
const COUNT: usize = LAST + 4;

/// The outputs beside the main one.
const OUTPUTS: usize = 8;

/// How the decks share the notes.
const WAYS: [&str; 12] = [
    "First deck only", "Side by side", "White and black keys", "Note color", "Both", "Both, evened out", "By velocity", "By modulation X", "By modulation Y", "Either, by chance",
    "In turns", "Nearest the song's tempo",
];
const SIDE: i32 = 1;
const WHITE: i32 = 2;
const COLOR: i32 = 3;
const FADES: [&str; 5] = ["None", "Linear", "Balanced", "Unbalanced", "Adding"];
/// What can be drawn, and the names its lines have.
const DRAWS: [(&str, &str); 4] = [("Volume", "draw_volume"), ("Cutoff", "draw_cutoff"), ("Speed", "draw_speed"), ("Pan", "draw_pan")];
const DRAW_NAMES: [&str; 4] = [DRAWS[0].0, DRAWS[1].0, DRAWS[2].0, DRAWS[3].0];

/// The sets of envelopes and a filter that slices are linked to.
const ARTS: usize = 8;
const ART_TARGETS: [&str; 6] = ["Pan", "Volume", "Cutoff", "Resonance", "Speed", "Start"];
const A_PAN: usize = 0;
const A_VOL: usize = 1;
const A_CUT: usize = 2;
const A_RES: usize = 3;
const A_SPEED: usize = 4;
const A_START: usize = 5;
const ART_SOURCES: [&str; 6] = ["Envelope", "LFO", "Velocity", "Modulation X", "Modulation Y", "Chance"];
/// Those before it run over time, the others over the values of their source.
const TIMED: usize = 2;
/// Their names in the lines.
const T_WORDS: [&str; 6] = ["pan", "vol", "cut", "res", "speed", "start"];
const S_WORDS: [&str; 6] = ["env", "lfo", "vel", "x", "y", "rand"];
const ART_FILTERS: [&str; 13] =
    ["Off", "Low pass 1x", "Low pass 2x", "Low pass 3x", "Band pass 1x", "Band pass 2x", "Band pass 3x", "Band stop 1x", "Band stop 2x", "Band stop 3x", "High pass 1x", "High pass 2x", "High pass 3x"];

/// 5 to 500 ms.
fn grain(v: i32) -> f64 {
    0.005 * 100f64.powf(f64::from(v) / 1000.0)
}

/// 0.05 to 30 Hz.
fn slow(v: i32) -> f64 {
    0.05 * 600f64.powf(f64::from(v) / 1000.0)
}

fn defs() -> Vec<Def> {
    let mut out = vec![
        names("cut_by", "Slices", &["Markers", "Beats found", "Equal parts"], 0),
        pct("sensitivity", "Sensitivity", "SENSE", 500),
        def("pieces", "Equal parts", "PARTS", Unit::Count, (1, 64), 16),
        def("first_key", "Key of the first slice", "KEY", Unit::Count, (0, 120), 60),
        switch("on", "Play on past the slice", "PLAY ON", false),
        switch("reverse", "Reverse", "REVERSE", false),
        switch("half", "Loop the slice's second half", "LOOP HALF", false),
        switch("alone", "A slice cuts the one before", "CUT", false),
        switch("free_start", "Start reaches the whole slice", "FULL START", false),
        pct("level", "Master level", "LEVEL", 700),
        def("pitch", "Master pitch", "PITCH", Unit::Cents(1), (-1200, 1200), 0),
        pct("chance", "Master randomness", "RANDOM", 1000),
        pct("lfo", "Master LFO", "LFO", 1000),
        pct("x", "Modulation X", "MOD X", 500),
        pct("y", "Modulation Y", "MOD Y", 500),
        names("filter", "Filter type", &["Off", "Low pass", "Low pass, steep", "Band pass", "Band stop", "High pass", "High pass, steep"], 0),
        crate::def::hertz("cutoff", "Filter cutoff", "CUT", 700),
        pct("resonance", "Filter resonance", "RES", 200),
        time("attack", "Volume attack", "ATT", 0),
        time("decay", "Volume decay", "DEC", 500),
        pct("sustain", "Volume sustain", "SUS", 1000),
        time("release", "Volume release", "REL", 160),
        time("env_attack", "Envelope attack", "ATT", 0),
        time("env_decay", "Envelope decay", "DEC", 350),
        def("lfo_rate", "LFO rate", "RATE", Unit::Hertz(slow), (0, 1000), 720),
        mid("pan", "Pan", "PAN", 0),
        def("speed", "Speed", "SPEED", Unit::Percent(1000), (100, 4000), 1000),
        pct("start", "Start", "START", 0),
    ];
    let sources = [("env", "Envelope", "ENV"), ("lfo", "LFO", "LFO"), ("velocity", "Velocity", "VEL"), ("x", "Modulation X", "MOD X"), ("y", "Modulation Y", "MOD Y"), ("random", "Chance", "RAND")];
    for (t, target) in [("volume", "volume"), ("cut", "cutoff"), ("speed", "speed"), ("pan", "pan"), ("start", "start")] {
        for (s, source, cap) in sources {
            let start = if (t, s) == ("volume", "velocity") { 600 } else { 0 };
            out.push(mid(crate::def::made(format!("{s}_{t}")), crate::def::made(format!("{source} to {target}")), cap, start));
        }
    }
    out.extend([
        def("layers", "What the decks play", "", Unit::Listed(&WAYS), (0, WAYS.len() as i32 - 1), 0),
        def("crossfade", "Crossfade between the decks", "", Unit::Listed(&FADES), (0, FADES.len() as i32 - 1), 1),
        names("deck", "Deck to edit", &["A", "B"], 0),
        def("slice", "Slice to edit", "SLICE", Unit::Count, (1, MOST as i32), 1),
        switch("stretch", "Time stretching", "STRETCH", false),
        def("stretch_length", "Stretched length", "LENGTH", Unit::Percent(1000), (100, 8000), 1000),
        def("stretch_grain", "Grain length", "GRAIN", Unit::Time(grain), (0, 1000), 500),
        pct("stretch_smooth", "Grain smoothing", "SMOOTH", 500),
        switch("color_reverse", "Note colors 15 and 16 play backwards", "15, 16 BACK", false),
        def("draw", "Envelope to draw", "", Unit::Listed(&DRAW_NAMES), (0, DRAWS.len() as i32 - 1), 0),
        def("point", "Point of the envelope", "POINT", Unit::Count, (1, drawn::POINTS as i32), 1),
        def("articulator", "Articulator to edit", "NUMBER", Unit::Count, (1, ARTS as i32), 1),
        def("art_target", "What the articulator moves", "", Unit::Listed(&ART_TARGETS), (0, 5), A_VOL as i32),
        def("art_source", "What moves it", "", Unit::Listed(&ART_SOURCES), (0, 5), 0),
        def("art_point", "Point of the articulator's envelope", "POINT", Unit::Count, (1, drawn::POINTS as i32), 1),
    ]);
    out
}

/// The deck the editor shows, 0 or 1.
fn deck(raw: &[u8]) -> usize {
    state::Block::read(raw, COUNT).map_or(0, |b| b.values[DECK].clamp(0, 1) as usize)
}

fn show(raw: &[u8]) -> (String, String) {
    let text = state::text(raw, COUNT);
    if deck(raw) == 1 {
        let path = state::piece(text, PATH_B);
        let status = match (path.is_empty(), resolve(path)) {
            (true, _) => "The second deck is empty",
            (_, Some(_)) => "The second deck's loop",
            _ => "Not found on this computer: the second deck is empty",
        };
        return (path.into(), status.into());
    }
    let text = state::piece(text, "").trim();
    let status = if kept(state::original(raw, COUNT), text).is_some() {
        "Plays the loop kept in the project"
    } else if resolve(text).is_some() {
        "Plays from the loop on this computer"
    } else if text.is_empty() {
        "A loop to slice. Until one is chosen a built-in loop plays"
    } else {
        "Not found on this computer: a built-in loop plays"
    };
    (text.into(), status.into())
}

static PAGE: Page = Page {
    name: "Lemon Chop",
    word: "CHOP",
    about: "Lemon Studio's loop slicer with modulation",
    secs: &[
        tab("PLAY", "SLICES", 1, 9),
        line("MASTER", 1, 6),
        sec("FILTER", 1, 3),
        line("VOLUME ENVELOPE", 1, 4),
        sec("ENVELOPE", 1, 2),
        sec("LFO", 1, 1),
        sec("SLICE", 1, 3),
        line("TO VOLUME", 1, 6),
        sec("TO CUTOFF", 1, 6),
        line("TO SPEED", 1, 6),
        sec("TO PAN", 1, 6),
        line("TO START", 1, 6),
        sec("DECKS", 1, 2).at(LAYERS),
        tab("SLICES", "THE SLICE", 3, 0).panel(WIDTH, &ROWS),
        line("EDIT", 1, 2).at(DECK),
        sec("TIME STRETCH", 1, 4),
        sec("COLORS", 1, 1),
        tab("ENVELOPES", "DRAWN ENVELOPE", 4, 0).panel(WIDTH, &DRAWING),
        line("TO DRAW", 1, 2).at(DRAWN),
        tab("ARTICULATORS", "ARTICULATOR", 4, 0).panel(WIDTH, &ARTICULATOR),
        line("TO DRAW", 1, 4).at(ART),
    ],
    picture: None,
    text: Some(Line { id: "loop", heading: "LOOP FILE", show, edit: with_file }),
};

/// The WAV file inside a state.
fn wav_in(b: &[u8]) -> Option<&[u8]> {
    let mut at = 0;
    loop {
        at += b[at..].windows(4).position(|w| w == b"RIFF")?;
        let size = state::int(b, at + 4).unwrap_or(0) as u32 as usize;
        if b.get(at + 8..at + 12) == Some(b"WAVE") {
            return b.get(at..(at + 8).saturating_add(size).min(b.len()));
        }
        at += 4;
    }
}

/// The WAV file a project keeps, unless `path` names another loop than the project does.
fn kept<'a>(file: &'a [u8], path: &str) -> Option<&'a [u8]> {
    let wav = wav_in(file)?;
    let before = &file[..wav.as_ptr() as usize - file.as_ptr() as usize];
    (path.is_empty() || state::words(before).iter().any(|w| w == path)).then_some(wav)
}

/// The most slices of a deck: one for every key.
const MOST: usize = 128;

/// A loop as it was read, for the decks that play it and the editors that show it.
struct Audio {
    zone: Zone,
    info: slicing::WavInfo,
    peaks: Peaks,
    /// The slices' starts for each choice of cutting asked for so far: finding beats takes a while.
    starts: Mutex<BTreeMap<i32, Vec<u32>>>,
}

/// The loops in use, by [`key`].
static OPEN: Mutex<BTreeMap<String, Weak<Audio>>> = Mutex::new(BTreeMap::new());

/// What a loop is known by: its path, or some of the bytes the project keeps.
fn key(path: &str, wav: Option<&[u8]>) -> String {
    match wav {
        Some(b) => {
            let some: Vec<u8> = b.iter().step_by((b.len() / 256).max(1)).copied().collect();
            format!("{path}\n{} {:x}", b.len(), std::hash::BuildHasher::hash_one(&std::hash::BuildHasherDefault::<std::hash::DefaultHasher>::default(), some))
        }
        None => path.into(),
    }
}

impl Audio {
    fn new(sample: Arc<Sample>, info: slicing::WavInfo) -> Audio {
        let (l, r) = sample.to_stereo_f32();
        Audio { peaks: Peaks::new(&l, &r), zone: Zone::whole(sample), info, starts: Mutex::default() }
    }

    fn in_use(key: &str) -> Option<Arc<Audio>> {
        OPEN.lock().ok()?.get(key).and_then(Weak::upgrade)
    }

    fn open(path: &str, wav: Option<&[u8]>) -> Option<Arc<Audio>> {
        let name = key(path, wav);
        if let Some(a) = Self::in_use(&name) {
            return Some(a);
        }
        let read = || match wav {
            Some(b) => Some(Audio::new(Arc::new(from_bytes(b.to_vec(), Some("wav")).ok()?), slicing::wav_info(b))),
            None => {
                let p = resolve(path).filter(|p| p.is_file())?;
                Some(Audio::new(load_shared(&p).ok()?, slicing::wav_info(&std::fs::read(&p).ok()?)))
            }
        };
        Some(Self::keep(name, read()?))
    }

    /// The starter library's first drum loop, a marker on every eighth note.
    fn starter() -> Option<Arc<Audio>> {
        if let Some(a) = Self::in_use(STARTER) {
            return Some(a);
        }
        let own = os_library::loops::LOOPS.first()?;
        let audio = own.render();
        let step = audio.len() / (2 * own.beats().max(1) as usize);
        let info = slicing::WavInfo { beats: Some(own.beats() as f32), cues: (0..2 * own.beats()).map(|k| (k * step as u32, String::new())).collect(), ..Default::default() };
        Some(Self::keep(STARTER.into(), Audio::new(Arc::new(Sample::new(48000, audio.l, audio.r)), info)))
    }

    fn keep(name: String, made: Audio) -> Arc<Audio> {
        let made = Arc::new(made);
        if let Ok(mut open) = OPEN.lock() {
            open.retain(|_, a| a.strong_count() > 0);
            open.insert(name, Arc::downgrade(&made));
        }
        made
    }

    fn frames(&self) -> usize {
        self.zone.end
    }

    /// The song's beats it lasts.
    fn beats(&self) -> f32 {
        self.info.beats.filter(|b| *b > 0.0).unwrap_or_else(|| os_dsp::transients::guess_tempo(self.frames(), self.zone.rate as u32).0)
    }

    /// Where the slices of a choice ([`Chop::choice`]) start: at its own markers (found beats where it has none), at
    /// the beats found, or evenly.
    fn starts(&self, choice: i32) -> Vec<u32> {
        if let Some(s) = self.starts.lock().ok().and_then(|s| s.get(&choice).cloned()) {
            return s;
        }
        let (how, by) = ((choice % 4 - 1).max(0), choice / 4);
        let frames = self.frames();
        let markers = if how == 0 { slicing::builtin(&self.info, frames) } else { Vec::new() };
        let mut starts: Vec<u32> = if how == 2 {
            (0..by.max(1) as usize).map(|k| (k * frames / by.max(1) as usize) as u32).collect()
        } else if markers.is_empty() {
            let (l, r): (Vec<f32>, Vec<f32>) = (0..frames).map(|i| self.zone.at(i as f64)).unzip();
            // The rise a slice needs, from 14 dB down to 2.
            os_dsp::transients::detect(&l, &r, self.zone.rate as u32, 14.0 - 12.0 * by as f32 / 1000.0).into_iter().map(|x| x as u32).collect()
        } else {
            markers.iter().map(|s| s.start).collect()
        };
        starts.dedup();
        starts.truncate(MOST);
        if let Ok(mut all) = self.starts.lock() {
            // A sensitivity knob goes through many.
            if all.len() > 64 {
                all.clear();
            }
            all.insert(choice, starts.clone());
        }
        starts
    }
}

const STARTER: &str = "\nstarter";

/// The lines after the path: the second deck's path, and each deck's moved markers and slices.
const PATH_B: &str = "deck_b";
const CUTS: [&str; 2] = ["cuts_a", "cuts_b"];
const OWN: [&str; 2] = ["slice_a", "slice_b"];

/// Markers moved by hand: the choice of cutting they were made from, and their starts.
fn moved_cuts(text: &str, deck: usize, choice: i32) -> Option<Vec<u32>> {
    let mut words = state::piece(text, CUTS[deck]).split_whitespace().map(|w| w.parse::<u32>().ok());
    if words.next()?? as i32 != choice {
        return None;
    }
    let mut starts = words.take(MOST).collect::<Option<Vec<_>>>()?;
    starts.sort_unstable();
    starts.dedup();
    (!starts.is_empty()).then_some(starts)
}

/// What a slice has of its own.
const FIELDS: usize = 17;
const GAIN: usize = 0;
const S_PAN: usize = 1;
const SEMIS: usize = 2;
const FINE: usize = 3;
const CUT: usize = 4;
const S_RES: usize = 5;
const FROM: usize = 6;
const WAIT: usize = 7;
const FALL: usize = 8;
const GROUP: usize = 9;
const OUT: usize = 10;
const BACK: usize = 11;
const ON: usize = 12;
/// The articulators its level and pan, its filter, its speed and its start are linked to; 0: none.
const TO_AMP: usize = 13;
const TO_FILTER: usize = 14;
const TO_SPEED: usize = 15;
const TO_START: usize = 16;

/// Its name, range and what it is until it is changed.
const FIELD: [(&str, i32, i32, i32); FIELDS] = [
    ("GAIN", -48, 24, 0), ("PAN", -100, 100, 0), ("SEMI", -36, 36, 0), ("FINE", -100, 100, 0), ("CUTOFF", 0, 1000, 1000), ("RESONANCE", 0, 1000, 0), ("START", 0, 1000, 0),
    ("DELAY", 0, 1000, 0), ("RELEASE", 0, 1000, 1000), ("CUT GROUP", 0, 32, 0), ("OUTPUT", 0, OUTPUTS as i32, 0), ("REVERSE", 0, 1, 0), ("PLAY ON", 0, 1, 0),
    ("AMP ART", 0, ARTS as i32, 0), ("FILTER ART", 0, ARTS as i32, 0), ("SPEED ART", 0, ARTS as i32, 0), ("START ART", 0, ARTS as i32, 0),
];

type Fields = [i32; FIELDS];
const PLAIN: Fields = {
    let mut f = [0; FIELDS];
    let mut k = 0;
    while k < FIELDS {
        f[k] = FIELD[k].3;
        k += 1;
    }
    f
};

fn own_name(deck: usize, slice: usize) -> String {
    format!("{}{}", OWN[deck], slice + 1)
}

fn fields(line: &str) -> Fields {
    let mut f = PLAIN;
    for (k, x) in line.split_whitespace().enumerate().take(FIELDS).filter_map(|(k, w)| Some((k, w.parse::<i32>().ok()?))) {
        f[k] = x.clamp(FIELD[k].1, FIELD[k].2);
    }
    f
}

fn own_line(f: &Fields) -> String {
    if *f == PLAIN {
        return String::new();
    }
    f.map(|x| x.to_string()).join(" ")
}

/// The slices' own lines after one was added (`by` 1) or removed (-1) at `at`: those after it move along.
fn renumbered(text: &str, deck: usize, at: usize, by: isize) -> String {
    let mut out = Vec::new();
    for (n, l) in text.split('\n').enumerate() {
        let place = || {
            let (name, rest) = l.strip_prefix(OWN[deck])?.split_once('=')?;
            Some((name.parse::<usize>().ok()?.checked_sub(1)?, rest))
        };
        match place().filter(|_| n > 0) {
            Some((k, _)) if by < 0 && k == at => {}
            Some((k, rest)) if k >= at => out.push(format!("{}={rest}", own_name(deck, k.saturating_add_signed(by)))),
            _ => out.push(l.into()),
        }
    }
    out.join("\n")
}

/// Another file for the deck shown: its slices are its own.
fn with_file(raw: &[u8], path: &str) -> Vec<u8> {
    let deck = deck(raw);
    let Some(block) = state::Block::read(raw, COUNT) else { return raw.to_vec() };
    let of_deck = |l: &str| l.starts_with(CUTS[deck]) || l.starts_with(OWN[deck]);
    let (first, rest) = block.text.split_once('\n').unwrap_or((&block.text, ""));
    let kept: Vec<&str> = std::iter::once(first).chain(rest.split('\n').filter(|l| !l.is_empty() && !of_deck(l))).collect();
    let text = state::put_piece(&kept.join("\n"), ["", PATH_B][deck], path);
    state::Block { text, ..block }.to_bytes()
}

/// A loop in slices, with what each has of its own.
struct Deck {
    audio: Arc<Audio>,
    /// The tempo the loop was played at.
    tempo: f32,
    slices: Vec<(usize, usize)>,
    own: Vec<Fields>,
}

impl Deck {
    fn new(audio: Arc<Audio>, text: &str, deck: usize, choice: i32) -> Deck {
        let starts = moved_cuts(text, deck, choice).unwrap_or_else(|| audio.starts(choice));
        let frames = audio.frames();
        let at = |k: usize| starts.get(k).map_or(frames, |&x| (x as usize).min(frames));
        let slices: Vec<_> = (0..starts.len()).map(|k| (at(k), at(k + 1))).collect();
        let own = (0..slices.len()).map(|k| fields(state::piece(text, &own_name(deck, k)))).collect();
        let tempo = audio.beats() * 60.0 * audio.zone.rate / frames.max(1) as f32;
        Deck { audio, tempo, slices, own }
    }
}

/// A filter and an envelope for each source of each target.
#[derive(Clone, Default)]
struct Art {
    /// Of [`ART_FILTERS`].
    filter: i32,
    /// How far the envelope and the LFO reach the cutoff, and the cutoff itself, 0..1000.
    depth: i32,
    cut: i32,
    curves: [[Option<Curve>; ART_SOURCES.len()]; ART_TARGETS.len()],
}

fn art_name(art: usize) -> String {
    format!("art{}", art + 1)
}

fn art_curve_name(art: usize, target: usize, source: usize) -> String {
    format!("art{}_{}_{}", art + 1, T_WORDS[target], S_WORDS[source])
}

/// The filter, its envelope's amount and its cutoff, in an articulator's line.
const KNOBS: [(&str, i32, i32, i32); 3] = [("FILTER", 0, ART_FILTERS.len() as i32 - 1, 0), ("ENV AND LFO", 0, 1000, 1000), ("CUTOFF", 0, 1000, 700)];

fn knobs(line: &str) -> [i32; 3] {
    let mut words = line.split_whitespace().map(|w| w.parse::<i32>().ok());
    KNOBS.map(|(_, low, high, plain)| words.next().flatten().unwrap_or(plain).clamp(low, high))
}

impl Art {
    fn read(text: &str, art: usize) -> Art {
        let [filter, depth, cut] = knobs(state::piece(text, &art_name(art)));
        let curves = std::array::from_fn(|t| std::array::from_fn(|s| Curve::read(state::piece(text, &art_curve_name(art, t, s)))));
        Art { filter, depth, cut, curves }
    }

    /// The heights of a target's envelopes now, by source, 0..1.
    fn heights(&self, target: usize, n: &Note, c: &Ctx, t: f32, gone: Option<f32>, luck: f32) -> impl Iterator<Item = (usize, f32)> {
        let values = [0.0, 0.0, n.velocity, c.n(X), c.n(Y), luck];
        self.curves[target].iter().enumerate().filter_map(move |(s, curve)| {
            let curve = curve.as_ref()?;
            let y = match s {
                0 => curve.over(t, gone, c.tempo),
                1 => {
                    // Round and round from its first point to its last.
                    let t = if curve.beats { t * c.tempo / 60.0 } else { t };
                    let long = curve.knees.last().map_or(0.0, |k| k.x).max(0.001);
                    curve.at(t % long)
                }
                s => curve.at(values[s]),
            };
            Some((s, if s == 1 { 0.5 + (y - 0.5) * c.n(LFO) } else if s == 5 { 0.5 + (y - 0.5) * c.n(CHANCE) } else { y }))
        })
    }

    /// The sum of a target's envelopes, each from -1 to 1; `depth` counts for those over time.
    fn sum(&self, target: usize, n: &Note, c: &Ctx, t: f32, gone: Option<f32>, luck: f32, depth: f32) -> f32 {
        self.heights(target, n, c, t, gone, luck).map(|(s, y)| (2.0 * y - 1.0) * if s < TIMED { depth } else { 1.0 }).sum()
    }
}

/// The decks, the drawn envelopes and the articulators.
pub struct Loop {
    decks: [Option<Deck>; 2],
    curves: [Option<Curve>; DRAWS.len()],
    arts: [Art; ARTS],
}

impl Loop {
    /// The articulator a slice's field links it to.
    fn art(&self, own: &Fields, field: usize) -> Option<&Art> {
        self.arts.get(usize::try_from(own[field] - 1).ok()?)
    }
}

/// One deck's part of a note.
struct Part {
    deck: usize,
    slice: usize,
    /// Frames into the loop.
    at: f64,
    /// When it is stretched: two windows, where they read and how far they are, 0..1.
    grains: Option<[(f64, f32); 2]>,
    /// Frames until it starts.
    wait: u32,
    level: f32,
    svf: [[Svf; 2]; 3],
    /// Its articulator's filter, three times over for the steepest.
    steep: [[Svf; 3]; 2],
    /// A few frames of fade at both ends of what is played.
    faded: f32,
    /// The number of its cut group's newest slice when it began.
    turn: u32,
    cut: f32,
    over: bool,
}

pub struct Chopper {
    now: Option<Arc<Loop>>,
    noise: Noise,
    /// Notes so far: a voice of an older one is cut.
    count: u32,
    /// How many slices each cut group has started.
    groups: [u32; 33],
    ports: [[[f32; STEP]; 2]; OUTPUTS],
    used: [bool; OUTPUTS],
}

pub struct Voice {
    parts: [Option<Part>; 2],
    amp: Env,
    env: Env,
    lfo: Phase,
    luck: [f32; TARGETS],
    /// Chance for each of an articulator's targets, 0..1.
    chance: [f32; ART_TARGETS.len()],
    number: u32,
    cut: f32,
    /// Seconds since it began, and until its key was let go.
    t: f32,
    gone: Option<f32>,
    /// A note's color can turn it round.
    back: bool,
}

/// What a setting's six sources add up to, with its drawn envelope.
fn moved(c: &Ctx, v: &Voice, n: &Note, target: usize, drawn: f32) -> f32 {
    let at = MATRIX + target * SOURCES;
    let lfo = sine(v.lfo.0) * c.n(LFO);
    // Velocity and the knobs pull down from their full value, as the amounts say.
    drawn + [v.env.level(), lfo, n.velocity, 2.0 * c.n(X) - 1.0, 2.0 * c.n(Y) - 1.0, v.luck[target] * c.n(CHANCE)].into_iter().enumerate().map(|(k, x)| c.n(at + k) * x).sum::<f32>()
}

/// A key's place among the white (0) or black (1) keys from `first` on.
fn colored(first: i32, key: i32) -> Option<(usize, usize)> {
    let black = |k: i32| usize::from([1, 3, 6, 8, 10].contains(&k.rem_euclid(12)));
    (key >= first).then(|| (black(key), (first..key).filter(|k| black(*k) == black(key)).count()))
}

/// The levels of both decks between the first (0) and the second (1).
fn faded(curve: i32, x: f32) -> [f32; 2] {
    let x = x.clamp(0.0, 1.0);
    match curve {
        0 => [f32::from(u8::from(x < 0.5)), f32::from(u8::from(x >= 0.5))],
        1 => [1.0 - x, x],
        2 => [(x * std::f32::consts::FRAC_PI_2).cos(), (x * std::f32::consts::FRAC_PI_2).sin()],
        // Both are full in the middle.
        3 => [(2.0 - 2.0 * x).min(1.0), (2.0 * x).min(1.0)],
        _ => [1.0, x],
    }
}

/// The slices a note plays: on each deck which one, and how loud.
fn chosen(now: &Loop, n: &Note, c: &Ctx, luck: f32, count: u32) -> [Option<(usize, f32)>; 2] {
    let k = usize::try_from(i32::from(n.key) - c.v[FIRST]).ok();
    let both = |g: [f32; 2]| g.map(|g| k.filter(|_| g > 0.0).map(|k| (k, g)));
    let either = |d: usize| both([f32::from(u8::from(d == 0)), f32::from(u8::from(d == 1))]);
    match c.v[LAYERS] {
        SIDE => {
            let first = now.decks[0].as_ref().map_or(0, |d| d.slices.len());
            match k {
                Some(k) if k >= first => [None, Some((k - first, 1.0))],
                _ => either(0),
            }
        }
        WHITE => {
            let mut out = [None; 2];
            if let Some((d, k)) = colored(c.v[FIRST], n.key.into()) {
                out[d] = Some((k, 1.0));
            }
            out
        }
        COLOR => either(usize::from(n.channel % 2)),
        4 => both([1.0; 2]),
        5 => both([std::f32::consts::FRAC_1_SQRT_2; 2]),
        6 => both(faded(c.v[FADE], n.velocity)),
        7 => both(faded(c.v[FADE], c.n(X))),
        8 => both(faded(c.v[FADE], c.n(Y))),
        9 => either(usize::from(luck > 0.0)),
        10 => either(count as usize % 2),
        11 => {
            // By how many times faster or slower the loop is; one that has the slice, where only one does.
            let far = |d: usize| {
                let deck = now.decks[d].as_ref().filter(|deck| k.is_some_and(|k| k < deck.slices.len()))?;
                Some((deck.tempo / c.tempo.max(1.0)).log2().abs())
            };
            either(match (far(0), far(1)) {
                (Some(a), Some(b)) => usize::from(b < a),
                (None, Some(_)) => 1,
                _ => 0,
            })
        }
        _ => either(0),
    }
}

/// The filters of one side over a stretch.
fn filter(svf: &mut [Svf; 2], kind: i32, t: &Tuned, x: &mut [f32]) {
    for x in x {
        let (low, band, high) = svf[0].step(*x, t);
        *x = match kind {
            1 => low,
            2 => svf[1].step(low, t).0,
            3 => band,
            4 => low + high,
            5 => high,
            _ => svf[1].step(high, t).2,
        };
    }
}

impl Sound for Chopper {
    type Voice = Voice;
    type Bank = Loop;
    const PLAYS_ON: bool = true;

    fn new(_rate: f32) -> Chopper {
        Chopper { now: None, noise: Noise::new(13), count: 0, groups: [0; 33], ports: [[[0.0; STEP]; 2]; OUTPUTS], used: [false; OUTPUTS] }
    }

    fn load(text: &str) -> Option<Loop> {
        Self::load_from(text, &[])
    }

    fn load_from(text: &str, file: &[u8]) -> Option<Loop> {
        let (choice, text) = text.split_once('\n').unwrap_or(("", text));
        let choice: i32 = choice.parse().unwrap_or(0);
        let path = state::piece(text, "").trim();
        let first = kept(file, path).and_then(|b| Audio::open(path, Some(b))).or_else(|| Audio::open(path, None)).or_else(Audio::starter)?;
        let second = Some(state::piece(text, PATH_B)).filter(|p| !p.is_empty()).and_then(|p| Audio::open(p, None));
        Some(Loop {
            decks: [Some(Deck::new(first, text, 0, choice)), second.map(|a| Deck::new(a, text, 1, choice))],
            curves: DRAWS.map(|(_, name)| Curve::read(state::piece(text, name))),
            arts: std::array::from_fn(|k| Art::read(text, k)),
        })
    }

    fn take(&mut self, bank: Option<Arc<Loop>>) -> Option<Arc<Loop>> {
        std::mem::replace(&mut self.now, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(32)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        self.count = self.count.wrapping_add(1);
        let mut v = Voice {
            parts: [None, None],
            amp: Env::default(),
            env: Env::default(),
            lfo: Phase(0.0),
            luck: std::array::from_fn(|_| self.noise.next()),
            chance: std::array::from_fn(|_| 0.5 + 0.5 * self.noise.next()),
            number: self.count,
            cut: 1.0,
            t: 0.0,
            gone: None,
            back: c.on(BACK_COLORS) && matches!(n.channel, 14 | 15),
        };
        let luck = if c.v[LAYERS] == 9 { self.noise.next() } else { 0.0 };
        let Some(now) = &self.now else { return v };
        let picked = chosen(now, n, c, luck, self.count);
        let found = |d: usize| {
            let deck = now.decks[d].as_ref()?;
            let (k, level) = picked[d]?;
            Some((deck, k, level, *deck.slices.get(k)?, deck.own[k]))
        };
        // Slices struck together do not end each other.
        for (_, _, _, _, own) in (0..2).filter_map(found) {
            let g = &mut self.groups[own[GROUP] as usize];
            *g = g.wrapping_add(1);
        }
        let moves = moved(c, &v, n, 4, 0.0);
        for d in 0..2 {
            let Some((deck, slice, level, (a, b), own)) = found(d) else { continue };
            let zone = &deck.audio.zone;
            // A tenth of a second, unless the start may go anywhere in the slice.
            let reach = if c.on(FREE_START) { (b - a) as f32 } else { ((b - a) as f32).min(0.1 * zone.rate) };
            let from = (c.n(START) + moves).clamp(0.0, 0.99) * reach + own[FROM] as f32 / 1000.0 * (b - a) as f32;
            let moved = now.art(&own, TO_START).map_or(0.0, |a| a.sum(A_START, n, c, 0.0, None, v.chance[A_START], 1.0));
            let from = (from + moved * reach).max(0.0);
            let from = f64::from(from).min((b - a).saturating_sub(1) as f64);
            v.parts[d] = Some(Part {
                deck: d,
                slice,
                at: if backward(&own, c, v.back) { b as f64 - 1.0 - from } else { a as f64 + from },
                grains: None,
                wait: (own[WAIT] as f32 / 1000.0 * c.rate) as u32,
                level,
                svf: Default::default(),
                steep: Default::default(),
                faded: 0.0,
                turn: self.groups[own[GROUP] as usize],
                cut: 1.0,
                over: false,
            });
        }
        v
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
        v.gone = Some(v.t);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let Some(now) = &self.now else { return false };
        let (len, dt) = (l.len(), 1.0 / c.rate);
        let env = Adsr { attack: c.secs(ENV), hold: 0.0, decay: c.secs(ENV + 1), sustain: 0.0, release: c.secs(ENV + 1) };
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        v.lfo.step(slow(c.v[RATE]) as f32 * len as f32 * dt);
        v.t += len as f32 * dt;
        let drawn = |k: usize| now.curves[k].as_ref().map(|curve| curve.over(v.t, v.gone, c.tempo));
        let both = |k: usize| drawn(k).map_or(0.0, |y| 2.0 * y - 1.0);
        let bend = n.pitch - f32::from(n.key) + c.v[PITCH] as f32 / 100.0;
        let velocity = c.n(MATRIX + 2);
        // Velocity's share comes off the level instead of adding to it.
        let volume = (1.0 + moved(c, v, n, 0, 0.0) - velocity.max(0.0)).clamp(0.0, 2.0) * c.n(LEVEL) * 1.4 * drawn(0).unwrap_or(1.0);
        let pan = c.n(PAN) + moved(c, v, n, 3, both(3));
        let faster = 2.0 * moved(c, v, n, 2, both(2));
        let share = (c.n(CUTOFF) + 0.7 * moved(c, v, n, 1, both(1))).clamp(0.0, 1.0);
        let amp = Adsr { attack: c.secs(AMP), hold: 0.0, decay: c.secs(AMP + 1), sustain: c.n(AMP + 2), release: c.secs(AMP + 3) };
        let cut = c.on(ALONE) && v.number != self.count;
        let mut gains = [0.0f32; STEP];
        for g in &mut gains[..len] {
            if cut {
                v.cut = (v.cut - 300.0 * dt).max(0.0);
            }
            *g = v.amp.step(&amp, dt) * volume * v.cut;
        }
        let mut alive = false;
        let (turned, gone, chance) = (v.back, v.gone.map(|g| v.t - g), v.chance);
        let (now_t, let_go) = (v.t, v.gone);
        for p in v.parts.iter_mut().flatten().filter(|p| !p.over) {
            let Some(deck) = &now.decks[p.deck] else { continue };
            let (Some(&(a, b)), Some(own)) = (deck.slices.get(p.slice), deck.own.get(p.slice)) else { continue };
            let zone = &deck.audio.zone;
            let sign = if backward(own, c, turned) { -1.0 } else { 1.0 };
            let ratio = crate::parts::semitones(bend + own[SEMIS] as f32 + own[FINE] as f32 / 100.0);
            let rate = zone.rate * dt;
            let sum = |field: usize, target: usize, depth: f32| now.art(own, field).map_or(0.0, |a| a.sum(target, n, c, now_t, let_go, chance[target], depth));
            // A quarter of the way down stands still, half of it plays backwards.
            let own_speed = c.v[SPEED] as f32 / 1000.0 * (1.0 + 4.0 * sum(TO_SPEED, A_SPEED, 1.0));
            // Stretched, the pitch and the way through the slice are apart.
            let (step, through) = if c.on(STRETCH) {
                (ratio, own_speed / (c.v[TIMES] as f32 / 1000.0) + faster)
            } else {
                let both = own_speed * ratio + faster;
                (both, both)
            };
            let [step, through] = [step, through].map(|x| f64::from(x.clamp(-8.0, 8.0) * rate) * sign);
            let half = c.on(HALF);
            let (from, end) = (if half { (a + b) / 2 } else { a } as f64, if c.on(WHOLE) || own[ON] != 0 { zone.end } else { b } as f64);
            let inside = |at: f64| if half && !(a as f64..end).contains(&at) { from + (at - from).rem_euclid((end - from).max(1.0)) } else { at };
            let (window, wide) = (dt / grain(c.v[GRAIN]) as f32, 0.5 * c.n(SMOOTH).max(0.02));
            let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
            for i in 0..len {
                if p.wait > 0 {
                    p.wait -= 1;
                    continue;
                }
                p.at = inside(p.at);
                if !(a as f64..end).contains(&p.at) {
                    p.over = true;
                    break;
                }
                // Two milliseconds in and out, so a cut never clicks.
                let edge = if half { f64::MAX } else if through < 0.0 { p.at - a as f64 } else { end - p.at };
                p.faded = (p.faded + 500.0 * dt).min(1.0).min((edge as f32 * 0.01).max(0.0));
                let (q, w) = if c.on(STRETCH) {
                    let at = p.at;
                    let mut sum = (0.0, 0.0);
                    for g in p.grains.get_or_insert([(at, 0.5), (at, 0.0)]) {
                        // Two of them half a window apart: together always at full level.
                        let level = ((0.25 - (g.1 - 0.5).abs()) / wide + 0.5).clamp(0.0, 1.0);
                        let place = inside(g.0);
                        if level > 0.0 && (a as f64..end).contains(&place) {
                            let (q, w) = zone.at(place);
                            sum = (sum.0 + q * level, sum.1 + w * level);
                        }
                        *g = if g.1 + window >= 1.0 { (at, g.1 + window - 1.0) } else { (g.0 + step, g.1 + window) };
                    }
                    sum
                } else {
                    zone.at(p.at)
                };
                (x[i], y[i]) = (q * p.faded, w * p.faded);
                p.at += through;
            }
            let (x, y) = (&mut x[..len], &mut y[..len]);
            if own[CUT] < 1000 || own[S_RES] > 0 {
                let t = Tuned::new(crate::def::cutoff(own[CUT]) as f32, own[S_RES] as f32 / 1000.0 * 0.95, c.rate);
                for (svf, x) in p.svf[2].iter_mut().zip([&mut *x, &mut *y]) {
                    x.iter_mut().for_each(|x| *x = svf.step(*x, &t).0);
                }
            }
            if let Some(art) = now.art(own, TO_FILTER).filter(|a| a.filter > 0) {
                let (kind, times) = ((art.filter - 1) / 3, (art.filter - 1) as usize % 3 + 1);
                let share = (art.cut as f32 / 1000.0 + sum(TO_FILTER, A_CUT, art.depth as f32 / 1000.0)).clamp(0.0, 1.0);
                let res = (own[S_RES] as f32 / 1000.0 + sum(TO_FILTER, A_RES, 1.0)).clamp(0.0, 1.0);
                let t = Tuned::new(20.0 * 1000f32.powf(share), res * 0.95 / times as f32, c.rate);
                for (svf, x) in p.steep.iter_mut().zip([&mut *x, &mut *y]) {
                    for svf in &mut svf[..times] {
                        x.iter_mut().for_each(|x| {
                            let (low, band, high) = svf.step(*x, &t);
                            *x = [low, band, low + high, high][kind as usize];
                        });
                    }
                }
            }
            if c.v[FILTER] > 0 {
                let t = Tuned::new(20.0 * 1000f32.powf(share), c.n(RES) * 0.95, c.rate);
                for (svf, x) in p.svf.iter_mut().zip([&mut *x, &mut *y]) {
                    filter(svf, c.v[FILTER], &t, x);
                }
            }
            let level = now.art(own, TO_AMP).map_or(1.0, |a| a.heights(A_VOL, n, c, now_t, let_go, chance[A_VOL]).map(|h| h.1).product::<f32>());
            let pan = (pan + own[S_PAN] as f32 / 100.0 + sum(TO_AMP, A_PAN, 1.0)).clamp(-1.0, 1.0);
            // A slice's own release ends it before the envelope does.
            let fall = gone.filter(|_| own[FALL] < 1000).map_or(1.0, |t| (1.0 - t / (crate::def::seconds(own[FALL]) as f32).max(0.005)).max(0.0));
            let gain = level * p.level * 10f32.powf(own[GAIN] as f32 / 20.0) * fall;
            let ended = own[GROUP] > 0 && p.turn != self.groups[own[GROUP] as usize];
            let port = usize::try_from(own[OUT] - 1).ok().filter(|k| *k < OUTPUTS);
            for i in 0..len {
                if ended {
                    p.cut = (p.cut - 300.0 * dt).max(0.0);
                }
                let g = gains[i] * gain * p.cut;
                let (q, w) = (x[i] * g * (1.0 - pan).min(1.0), y[i] * g * (1.0 + pan).min(1.0));
                match port {
                    Some(k) => {
                        self.ports[k][0][i] += q;
                        self.ports[k][1][i] += w;
                    }
                    None => {
                        l[i] += q;
                        r[i] += w;
                    }
                }
            }
            if let Some(k) = port {
                self.used[k] = true;
            }
            p.over |= p.cut <= 0.0 || fall <= 0.0;
            alive |= !p.over;
        }
        alive && !v.amp.done() && v.cut > 0.0
    }

    fn outputs(&mut self, n: usize, to: &mut dyn FnMut(usize, &[f32], &[f32])) {
        for (k, used) in self.used.iter_mut().enumerate().filter(|(_, u)| **u) {
            to(k, &self.ports[k][0][..n], &self.ports[k][1][..n]);
            self.ports[k] = [[0.0; STEP]; 2];
            *used = false;
        }
    }
}

/// Whether a slice plays from its end; two reasons to turn it round undo each other.
fn backward(own: &Fields, c: &Ctx, turned: bool) -> bool {
    c.on(REVERSE) ^ (own[BACK] != 0) ^ turned
}

/// The deck the editor shows.
struct Shown {
    deck: usize,
    audio: Arc<Audio>,
    starts: Vec<u32>,
}

impl Shown {
    fn of(raw: &[u8], v: &[i32]) -> Result<Shown, &'static str> {
        let text = state::text(raw, COUNT);
        let deck = v[DECK].clamp(0, 1) as usize;
        let audio = if deck == 1 {
            let path = state::piece(text, PATH_B);
            if path.is_empty() {
                return Err("Choose a loop for the second deck");
            }
            Audio::in_use(&key(path, None))
        } else {
            let path = state::piece(text, "").trim();
            let kept = kept(state::original(raw, COUNT), path);
            Audio::in_use(&key(path, kept)).or_else(|| Audio::in_use(&key(path, None))).or_else(|| Audio::in_use(STARTER))
        };
        let audio = audio.ok_or("Loading...")?;
        let choice = <Chop as crate::Instrument>::choice(v);
        let starts = moved_cuts(text, deck, choice).unwrap_or_else(|| audio.starts(choice));
        Ok(Shown { deck, audio, starts })
    }

    fn place(&self, k: usize) -> f32 {
        self.starts.get(k).map_or(1.0, |&x| x as f32 / self.audio.frames().max(1) as f32)
    }

    fn at(&self, x: f32) -> Option<usize> {
        (0..self.starts.len()).rev().find(|&k| self.place(k) <= x)
    }

    /// The key that plays a slice.
    fn key(&self, raw: &[u8], v: &[i32], k: usize) -> Option<u8> {
        let first = v[FIRST];
        let key = match v[LAYERS] {
            SIDE if self.deck == 1 => {
                let other = Shown::of(raw, &{
                    let mut v = v.to_vec();
                    v[DECK] = 0;
                    v
                });
                first + (other.ok()?.starts.len() + k) as i32
            }
            WHITE => (first..128).find(|key| colored(first, *key) == Some((self.deck, k)))?,
            0 if self.deck == 1 => return None,
            _ => first + k as i32,
        };
        u8::try_from(key).ok().filter(|k| *k < 128)
    }
}

const SMALL: Font = Font::new(10).bold();

fn draw(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], window: (f32, f32), _mouse: Option<(f32, f32)>) {
    let lh = c.line_height(SMALL);
    let s = match Shown::of(raw, v) {
        Ok(s) => s,
        Err(say) => return c.text_center(SMALL, Rect::new(r.x, (r.cy() - lh / 2.0).round(), r.w, lh), plug::DIM, os_ui::lang::t(say)),
    };
    let chosen = Some(v[SLICE] as usize - 1);
    // Slices are light and dark by turns, the chosen one lemon.
    let col = |x: f32| match s.at(x) {
        k if k.is_some() && k == chosen => brand::MAIN,
        Some(k) if k % 2 == 0 => plug::DIM,
        Some(_) => plug::FAINT,
        None => plug::TRACK,
    };
    view::waveform(c, r, window, col, |a, b| s.audio.peaks.between(a, b));
    let mut free = f32::MIN;
    for k in 0..s.starts.len() {
        let Some(x) = view::wave_x(r, window, s.place(k)) else { continue };
        c.fill_rect(Rect::new(x.round(), r.y + 3.0, 1.0, r.h - 6.0), brand::MAIN.with_alpha(150));
        c.fill_rect(Rect::new(x.round(), r.y + 3.0, 5.0, 6.0), brand::MAIN);
        // Its number, where there is room for it.
        let name = (k + 1).to_string();
        if x > free {
            c.text(SMALL, x + 8.0, r.y + 2.0, brand::TEXT, &name);
            free = x + 12.0 + c.text_width(SMALL, &name);
        }
    }
}

/// The state with other lines, a path that is empty included.
fn with_lines(raw: &[u8], text: String) -> Option<Vec<u8>> {
    state::Block::read(raw, COUNT).map(|b| state::Block { text, ..b }.to_bytes())
}

/// Left moves a marker, or adds one with Ctrl or a double click; right takes one away. Elsewhere a slice is chosen and
/// heard.
fn edit(raw: &[u8], v: &[i32], stroke: &mut Stroke) -> Option<Vec<u8>> {
    let mut s = Shown::of(raw, v).ok()?;
    let len = s.audio.frames();
    let frame = |x: f32| (f64::from(x.clamp(0.0, 1.0)) * len as f64).round() as u32;
    let x = stroke.to.0;
    let mut text = state::text(raw, COUNT).to_string();
    if stroke.first {
        let far = |k: usize| (s.place(k) - x).abs();
        stroke.held = (0..s.starts.len()).min_by(|&a, &b| far(a).total_cmp(&far(b))).filter(|&k| far(k) <= stroke.near.0).unwrap_or(usize::MAX);
        match stroke.held {
            usize::MAX if stroke.add && s.starts.len() < MOST => {
                let k = s.starts.partition_point(|&a| a < frame(x));
                s.starts.insert(k, frame(x).min(len as u32 - 1));
                text = renumbered(&text, s.deck, k, 1);
                stroke.held = k;
            }
            usize::MAX => {
                let k = s.at(x)?;
                stroke.play = s.key(raw, v, k);
                return drawn::with_values(raw, COUNT, &[(SLICE, k as i32 + 1)]);
            }
            // The last one stays.
            k if stroke.right => {
                stroke.held = usize::MAX;
                if s.starts.len() == 1 {
                    return None;
                }
                s.starts.remove(k);
                text = renumbered(&text, s.deck, k, -1);
            }
            // Pressed, not yet moved.
            _ => return None,
        }
    } else {
        let k = stroke.held;
        // Between its neighbours, a millisecond from either.
        let room = (s.audio.zone.rate / 1000.0) as u32;
        let low = if k == 0 { 0 } else { s.starts.get(k.checked_sub(1)?)? + room };
        let high = s.starts.get(k.checked_add(1)?).map_or(len as u32, |&x| x).saturating_sub(room);
        *s.starts.get_mut(k)? = frame(x).min(high).max(low);
    }
    let starts: String = s.starts.iter().map(|x| format!(" {x}")).collect();
    let choice = <Chop as crate::Instrument>::choice(v);
    with_lines(raw, state::put_piece(&text, CUTS[s.deck], &format!("{choice}{starts}")))
}

fn pick(raw: &[u8], v: &[i32], line: usize, tempo: f64) -> Picked {
    let Some(&(_, mode)) = dump::Mode::MENU.get(line) else { return Picked::Nothing };
    let s = match Shown::of(raw, v) {
        Ok(s) => s,
        Err("Loading...") => return Picked::Wait,
        Err(_) => return Picked::Nothing,
    };
    let beats = match mode {
        dump::Mode::Original => s.audio.frames() as f64 / f64::from(s.audio.zone.rate) * tempo / 60.0,
        _ => f64::from(s.audio.beats()),
    };
    let at = |k: usize| f64::from(s.place(k)) * beats;
    let notes: Vec<NoteOut> = (0..s.starts.len()).map_while(|k| Some(NoteOut { start: at(k), end: at(k + 1), key: s.key(raw, v, k)?, velocity: dump::VELOCITY, ..Default::default() })).collect();
    if notes.is_empty() {
        return Picked::Nothing;
    }
    let seed = std::hash::BuildHasher::hash_one(&std::hash::RandomState::new(), ());
    Picked::Notes(dump::arrange(notes, mode, seed))
}

const WIDTH: f32 = 700.0;
const ACROSS: usize = 5;

macro_rules! slider {
    ($k:expr, $id:literal, $help:literal) => {
        Control::Graph {
            id: $id,
            rect: Rect::new(($k % ACROSS) as f32 * 140.0, ($k / ACROSS) as f32 * 42.0, 134.0, 30.0),
            help: $help,
            draw: |c, r, raw, v, _| draw_slider(c, r, raw, v, $k),
            edit: |raw, v, s| edit_slider(raw, v, s, $k),
        }
    };
}

const ROWS: [Control; FIELDS] = [
    slider!(0, "slice_gain", "The chosen slice's level in decibels; right-click undoes a change"),
    slider!(1, "slice_pan", "The slice's place between left and right"),
    slider!(2, "slice_semi", "The slice's pitch in semitones"),
    slider!(3, "slice_fine", "The slice's pitch in cents"),
    slider!(4, "slice_cutoff", "The slice's own low pass filter, before the one for all"),
    slider!(5, "slice_resonance", "The resonance of the slice's own filter"),
    slider!(6, "slice_start", "Where in the slice it starts"),
    slider!(7, "slice_delay", "The time before the slice sounds"),
    slider!(8, "slice_release", "The time the slice fades out after its key"),
    slider!(9, "slice_cut_group", "A slice ends those that play in its cut group; 0 is none"),
    slider!(10, "slice_output", "The output the slice goes to; 0 is the main one"),
    slider!(11, "slice_reverse", "Plays the slice backwards"),
    slider!(12, "slice_on", "Plays on past the slice's end"),
    slider!(13, "slice_amp_art", "The articulator that moves the slice's level and pan; 0 is none"),
    slider!(14, "slice_filter_art", "The articulator whose filter the slice goes through; 0 is none"),
    slider!(15, "slice_speed_art", "The articulator that moves the slice's speed; 0 is none"),
    slider!(16, "slice_start_art", "The articulator that moves the slice's start; 0 is none"),
];

/// A field in words.
fn worded(k: usize, x: i32) -> String {
    match k {
        GAIN => format!("{x} dB"),
        S_RES | FROM => format!("{}%", x / 10),
        CUT if x >= 1000 => os_ui::lang::t("Off").into(),
        CUT => format!("{:.0} Hz", crate::def::cutoff(x)),
        WAIT => format!("{x} ms"),
        FALL if x >= 1000 => os_ui::lang::t("Off").into(),
        FALL => format!("{:.2} s", crate::def::seconds(x)),
        TO_AMP..=TO_START if x == 0 => os_ui::lang::t("Off").into(),
        BACK | ON => os_ui::lang::t(if x > 0 { "On" } else { "Off" }).into(),
        _ => x.to_string(),
    }
}

/// The line of the slice that is edited.
fn edited(v: &[i32]) -> String {
    own_name(v[DECK].clamp(0, 1) as usize, v[SLICE].max(1) as usize - 1)
}

fn draw_bar(c: &mut Canvas, r: Rect, name: &str, share: f32, words: &str) {
    let bar = Rect::new(r.x + 4.0, r.bottom() - 6.0, r.w - 8.0, 2.0);
    c.fill_rect(bar, plug::TICK);
    c.fill_rect(Rect { w: bar.w * share, ..bar }, brand::MAIN);
    c.text(SMALL, r.x + 4.0, r.y + 4.0, plug::DIM, os_ui::lang::t(name));
    c.text_right(SMALL, r.right() - 4.0, r.y + 4.0, brand::TEXT, words);
}

fn draw_slider(c: &mut Canvas, r: Rect, raw: &[u8], v: &[i32], k: usize) {
    let (name, low, high, _) = FIELD[k];
    let x = fields(state::piece(state::text(raw, COUNT), &edited(v)))[k];
    draw_bar(c, r, name, (x - low) as f32 / (high - low) as f32, &worded(k, x));
}

fn edit_slider(raw: &[u8], v: &[i32], s: &mut Stroke, k: usize) -> Option<Vec<u8>> {
    let (_, low, high, plain) = FIELD[k];
    let name = edited(v);
    let text = state::text(raw, COUNT);
    let mut f = fields(state::piece(text, &name));
    f[k] = if s.right { plain } else { low + (s.to.0.clamp(0.0, 1.0) * (high - low) as f32).round() as i32 };
    with_lines(raw, state::put_piece(text, &name, &own_line(&f)))
}

/// The envelope the page shows, with its line's name.
fn curve(raw: &[u8], v: &[i32]) -> (&'static str, Curve) {
    let k = (v[DRAWN].max(0) as usize).min(DRAWS.len() - 1);
    let plain = if k == 0 { [(0.0, 1.0), (2.0, 1.0)] } else { [(0.0, 0.5), (2.0, 0.5)] };
    (DRAWS[k].1, Curve::read(state::piece(state::text(raw, COUNT), DRAWS[k].1)).unwrap_or_else(|| Curve::of(&plain)))
}

const DRAWING: [Control; 4] = [
    Control::Graph {
        id: "envelope",
        rect: Rect::new(0.0, 0.0, WIDTH, 210.0),
        help: "Drag a point, or a line to bend it; right-click adds or removes a point. Beside the volume, the middle moves nothing",
        draw: |c, r, raw, v, _| curve(raw, v).1.paint(c, r, true, v[POINT] as usize - 1),
        edit: |raw, v, s| {
            let (name, mut curve) = curve(raw, v);
            let (point, changed) = curve.draw_on(s, true)?;
            let raw = if changed { with_lines(raw, state::put_piece(state::text(raw, COUNT), name, &curve.write()))? } else { raw.to_vec() };
            drawn::with_values(&raw, COUNT, &[(POINT, point as i32 + 1)])
        },
    },
    Control::Button {
        id: "wait_here",
        rect: Rect::new(0.0, 220.0, 94.0, 20.0),
        caption: "HOLD HERE",
        help: "The envelope waits at the chosen point until the key is let go",
        on: |b| state::Block::read(b, COUNT).is_some_and(|block| curve(b, &block.values).1.around.is_some()),
        act: |b, v| {
            let (name, mut curve) = curve(b, v);
            let at = (v[POINT] as usize - 1).min(curve.knees.len() - 1);
            curve.around = if curve.around.is_some() { None } else { Some((at, at)) };
            with_lines(b, state::put_piece(state::text(b, COUNT), name, &curve.write()))
        },
    },
    Control::Button {
        id: "in_beats",
        rect: Rect::new(100.0, 220.0, 94.0, 20.0),
        caption: "IN BEATS",
        help: "The ruler's seconds are beats of the song",
        on: |b| state::Block::read(b, COUNT).is_some_and(|block| curve(b, &block.values).1.beats),
        act: |b, v| {
            let (name, curve) = curve(b, v);
            with_lines(b, state::put_piece(state::text(b, COUNT), name, &Curve { beats: !curve.beats, ..curve }.write()))
        },
    },
    Control::Button {
        id: "envelope_off",
        rect: Rect::new(200.0, 220.0, 94.0, 20.0),
        caption: "CLEAR",
        help: "Takes the drawn envelope away",
        on: |_| false,
        act: |b, v| with_lines(b, state::put_piece(state::text(b, COUNT), curve(b, v).0, "")),
    },
];

/// The articulator's envelope the page shows, with its line's name and whether it runs over time.
fn art_curve(raw: &[u8], v: &[i32]) -> (String, Curve, bool) {
    let of = |k: usize, most: usize| (v[k].max(0) as usize).min(most - 1);
    let (art, target, source) = (v[ART].clamp(1, ARTS as i32) as usize - 1, of(ART_TARGET, ART_TARGETS.len()), of(ART_SOURCE, ART_SOURCES.len()));
    let name = art_curve_name(art, target, source);
    let end = if source < TIMED { 2.0 } else { 1.0 };
    let y = if target == A_VOL { 1.0 } else { 0.5 };
    let curve = Curve::read(state::piece(state::text(raw, COUNT), &name)).unwrap_or_else(|| Curve::of(&[(0.0, y), (end, y)]));
    (name, curve, source < TIMED)
}

/// The state with the articulator's envelope changed.
fn art_changed(b: &[u8], v: &[i32], f: impl FnOnce(&mut Curve)) -> Option<Vec<u8>> {
    let (name, mut curve, _) = art_curve(b, v);
    f(&mut curve);
    with_lines(b, state::put_piece(state::text(b, COUNT), &name, &curve.write()))
}

macro_rules! art_knob {
    ($k:expr, $id:literal, $help:literal) => {
        Control::Graph {
            id: $id,
            rect: Rect::new($k as f32 * 140.0, 216.0, 134.0, 30.0),
            help: $help,
            draw: |c, r, raw, v, _| {
                let x = knobs(state::piece(state::text(raw, COUNT), &art_name(v[ART] as usize - 1)))[$k];
                let words = match $k {
                    0 => os_ui::lang::t(ART_FILTERS[x as usize]).to_string(),
                    1 => format!("{}%", x / 10),
                    _ => format!("{:.0} Hz", 20.0 * 1000f32.powf(x as f32 / 1000.0)),
                };
                let (name, low, high, _) = KNOBS[$k];
                draw_bar(c, r, name, (x - low) as f32 / (high - low) as f32, &words);
            },
            edit: |raw, v, s| {
                let (text, name) = (state::text(raw, COUNT), art_name(v[ART] as usize - 1));
                let mut all = knobs(state::piece(text, &name));
                let (_, low, high, plain) = KNOBS[$k];
                all[$k] = if s.right { plain } else { low + (s.to.0.clamp(0.0, 1.0) * (high - low) as f32).round() as i32 };
                with_lines(raw, state::put_piece(text, &name, &all.map(|x| x.to_string()).join(" ")))
            },
        }
    };
}

const ARTICULATOR: [Control; 7] = [
    Control::Graph {
        id: "art_envelope",
        rect: Rect::new(0.0, 0.0, WIDTH, 206.0),
        help: "Drag a point, or a line to bend it; right-click adds or removes a point. Velocity, modulation and chance run from left to right",
        draw: |c, r, raw, v, _| {
            let (_, curve, timed) = art_curve(raw, v);
            curve.paint(c, r, timed, v[ART_POINT] as usize - 1);
        },
        edit: |raw, v, s| {
            let (name, mut curve, timed) = art_curve(raw, v);
            let (point, changed) = curve.draw_on(s, timed)?;
            let raw = if changed { with_lines(raw, state::put_piece(state::text(raw, COUNT), &name, &curve.write()))? } else { raw.to_vec() };
            drawn::with_values(&raw, COUNT, &[(ART_POINT, point as i32 + 1)])
        },
    },
    art_knob!(0, "art_filter", "The filter of slices linked to this articulator, and how steep it is"),
    art_knob!(1, "art_depth", "How far the envelope and the LFO move the cutoff"),
    art_knob!(2, "art_cutoff", "The filter's cutoff"),
    Control::Button {
        id: "art_wait",
        rect: Rect::new(426.0, 221.0, 86.0, 20.0),
        caption: "HOLD HERE",
        help: "The envelope waits at the chosen point until the key is let go",
        on: |b| state::Block::read(b, COUNT).is_some_and(|block| art_curve(b, &block.values).1.around.is_some()),
        act: |b, v| {
            art_changed(b, v, |curve| {
                let at = (v[ART_POINT] as usize - 1).min(curve.knees.len() - 1);
                curve.around = if curve.around.is_some() { None } else { Some((at, at)) };
            })
        },
    },
    Control::Button {
        id: "art_beats",
        rect: Rect::new(518.0, 221.0, 86.0, 20.0),
        caption: "IN BEATS",
        help: "The ruler's seconds are beats of the song",
        on: |b| state::Block::read(b, COUNT).is_some_and(|block| art_curve(b, &block.values).1.beats),
        act: |b, v| art_changed(b, v, |curve| curve.beats = !curve.beats),
    },
    Control::Button {
        id: "art_clear",
        rect: Rect::new(610.0, 221.0, 86.0, 20.0),
        caption: "CLEAR",
        help: "Takes the drawn envelope away",
        on: |_| false,
        act: |b, v| with_lines(b, state::put_piece(state::text(b, COUNT), &art_curve(b, v).0, "")),
    },
];

instrument!(Chop, Chopper, PAGE, defs(), "lemon-chop", b"LemonStudioChopS", [Sampler], &["Slicex"],
    const READS_FILE: bool = true;,
    // It had one deck and no slices of their own.
    const WAS: &'static [usize] = &[LAST, LATER];,
    const LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        aux_output_ports: &[new_nonzero_u32(2); OUTPUTS],
        ..AudioIOLayout::const_default()
    }];,
    const WAVE: Option<crate::def::Wave> = Some(crate::def::Wave {
        id: "slices",
        heading: "LOOP",
        help: "Click a slice to hear and edit it; drag a marker; Ctrl-click adds one, right-click removes it; the wheel zooms",
        draw,
        edit,
        menu: Some(crate::def::Menu {
            id: "dump",
            caption: "TO PIANO ROLL",
            help: "Send the deck's slices to the piano roll, as they are or changed",
            items: |_| dump::Mode::MENU.iter().map(|(name, _)| (*name, None)).collect(),
            pick,
            auto: None,
        }),
    });,
    fn plays(raw: &[u8]) -> bool {
        // Without its loop there is nothing of the channel to play.
        let path = state::first_line(raw, COUNT);
        kept(state::original(raw, COUNT), path).is_some() || resolve(path).is_some_and(|p| p.is_file())
    },
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = words.iter().find(|w| w.len() < 260 && [".wav", ".flac", ".ogg", ".mp3", ".wv", ".aif", ".rx2", ".rex"].iter().any(|k| w.to_ascii_lowercase().ends_with(k))).cloned().unwrap_or_default();
    },
    fn choice(v: &[i32]) -> i32 {
        // How it is cut, from 1, and the number that goes with it.
        1 + v[CUT_BY] + 4 * if v[CUT_BY] == 2 { v[PIECES] } else { v[SENSE] }
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;
    use crate::Instrument;

    /// A second of a tone that steps up, with a cue at each step.
    fn marked() -> Vec<u8> {
        let mut data = Vec::new();
        for i in 0..48000u32 {
            let hz = [220.0, 440.0, 880.0][(i / 16000) as usize];
            data.extend(((sine((i as f32 * hz / 48000.0).fract()) * 16000.0) as i16).to_le_bytes());
        }
        let chunk = |id: &[u8], b: &[u8]| [id, &(b.len() as u32).to_le_bytes(), b].concat();
        let mut cue = 3u32.to_le_bytes().to_vec();
        for k in 0..3u32 {
            for v in [k + 1, k * 16000] {
                cue.extend(v.to_le_bytes());
            }
            cue.extend(b"data");
            for v in [0, 0, k * 16000] {
                cue.extend(v.to_le_bytes());
            }
        }
        let format = [&1u16.to_le_bytes()[..], &1u16.to_le_bytes(), &48000u32.to_le_bytes(), &96000u32.to_le_bytes(), &2u16.to_le_bytes(), &16u16.to_le_bytes()].concat();
        chunk(b"RIFF", &[&b"WAVE"[..], &chunk(b"fmt ", &format), &chunk(b"data", &data), &chunk(b"cue ", &cue)].concat())
    }

    #[test]
    fn a_projects_own_loop_plays_by_its_markers() {
        // The start of the state as DawVert reads it: ten numbers, then the path and the WAV.
        let mut file = vec![0u8; 4 + 40 + 45 + 1 + 2 + 4];
        let path = br"C:\Loops\Steps.wav";
        file.push(path.len() as u8);
        file.extend(path);
        let wav = marked();
        file.extend((wav.len() as u32).to_le_bytes());
        file.extend(&wav);
        let raw = state::from_fl::<Chop>(&file);
        let block = state::Block::read(&raw, COUNT).unwrap();
        assert!(block.text.ends_with(r"C:\Loops\Steps.wav"), "{}", block.text);
        assert_eq!(state::to_fl::<Chop>(&raw), Some(file.clone()));
        assert!(Chop::plays(&raw) && !Chop::plays(&state::from_fl::<Chop>(&[0xef, 0, 0x42])));
        // Another loop named by hand is played instead of the project's.
        assert!(kept(&file, r"C:\Loops\Steps.wav").is_some() && kept(&file, "/other.wav").is_none());
        let bank = Chopper::load_from(&format!("{}\n{}", Chop::choice(&block.values), block.text), &block.original).unwrap();
        assert_eq!(bank.decks[0].as_ref().unwrap().slices, [(0, 16000), (16000, 32000), (32000, 48000)]);
        let mut p = Voices::<Chop>::new(48000.0);
        p.sound.take(Some(Arc::new(bank)));
        for (key, hz) in [(60, 220.0), (61, 440.0), (62, 880.0)] {
            let (mut l, mut r) = (vec![0.0; 20000], vec![0.0; 20000]);
            p.note_on(key, 1.0, None, &block.values);
            p.render(&mut l, &mut r, &block.values);
            let crossings = l[1000..15000].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
            assert!((crossings * 48000.0 / 14000.0 - hz).abs() < 6.0, "{key}: {crossings}");
            // The slice ends by itself.
            assert!(!p.has_voices() && l[16100..].iter().all(|x| *x == 0.0));
        }
    }

    #[test]
    fn a_loop_is_cut_three_ways() {
        let wav = marked();
        let cuts = |choice: i32| Chopper::load_from(&format!("{choice}\n"), &wav).unwrap().decks[0].as_ref().unwrap().slices.len();
        let mut v: Vec<i32> = Chop::defs().iter().map(|d| d.start).collect();
        assert_eq!(cuts(Chop::choice(&v)), 3);
        v[CUT_BY] = 2;
        v[PIECES] = 7;
        assert_eq!(cuts(Chop::choice(&v)), 7);
        assert!(Chopper::load("").unwrap().decks[0].as_ref().unwrap().slices.len() >= 8);
    }

    fn set(pairs: &[(usize, i32)]) -> Vec<i32> {
        let mut v: Vec<i32> = Chop::defs().iter().map(|d| d.start).collect();
        pairs.iter().for_each(|&(k, x)| v[k] = x);
        v
    }

    /// The marked tone, and a copy an octave up as the second deck.
    fn two() -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let paths = [1usize, 2].map(|by| {
            let x: Vec<f32> = (0..48000usize).flat_map(|i| [0.5 * sine((i as f32 * [220.0, 440.0, 880.0][i / 16000] * by as f32 / 48000.0).fract()); 2]).collect();
            let path = dir.path().join(format!("{by}.wav"));
            os_engine::wav::write_f32_stereo(&mut std::fs::File::create(&path).unwrap(), 48000, &x).unwrap();
            path.to_str().unwrap().to_string()
        });
        (dir, format!("{}\ndeck_b={}", paths[0], paths[1]))
    }

    /// The pitch heard and the peak, of a note on a channel.
    fn heard(text: &str, v: &[i32], key: u8, velocity: f32, channel: u8) -> (f32, f32, usize) {
        let mut p = Voices::<Chop>::new(48000.0);
        p.sound.take(Chopper::load(&format!("{}\n{text}", Chop::choice(v))).map(Arc::new));
        p.note_from(channel, key, velocity, None, v);
        let (mut l, mut r) = (vec![0.0; 60000], vec![0.0; 60000]);
        p.render(&mut l, &mut r, v);
        let crossings = l[2000..7000].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32;
        let end = l.iter().rposition(|x| x.abs() > 1e-4).map_or(0, |k| k + 1);
        (crossings * 9.6, l.iter().fold(0.0f32, |m, x| m.max(x.abs())), end)
    }

    #[test]
    fn the_second_deck_comes_in_every_way() {
        let (_dir, text) = two();
        let even = [(CUT_BY, 2), (PIECES, 3)];
        let hz = |way: i32, key: u8, velocity: f32, channel: u8| heard(&text, &set(&[&even[..], &[(LAYERS, way), (FADE, 0)]].concat()), key, velocity, channel).0;
        let near = |a: f32, b: f32| assert!((a - b).abs() < 12.0, "{a} {b}");
        near(hz(0, 60, 1.0, 0), 220.0);
        near(hz(SIDE, 62, 1.0, 0), 880.0);
        near(hz(SIDE, 63, 1.0, 0), 440.0);
        // The first black key plays the second deck's first slice, the second white one the first's second.
        near(hz(WHITE, 61, 1.0, 0), 440.0);
        near(hz(WHITE, 62, 1.0, 0), 440.0);
        near(hz(COLOR, 60, 1.0, 1), 440.0);
        near(hz(6, 60, 0.2, 0), 220.0);
        near(hz(6, 60, 0.9, 0), 440.0);
        assert_eq!(faded(2, 0.0), [1.0, 0.0]);
        assert_eq!((faded(3, 0.5), faded(4, 0.25)), ([1.0, 1.0], [1.0, 0.25]));
    }

    #[test]
    fn slices_have_settings_of_their_own() {
        let (_dir, text) = two();
        let v = set(&[(CUT_BY, 2), (PIECES, 3)]);
        let with = |k: usize, x: i32| {
            let mut f = PLAIN;
            f[k] = x;
            heard(&state::put_piece(&text, "slice_a1", &own_line(&f)), &v, 60, 1.0, 0)
        };
        let plain = heard(&text, &v, 60, 1.0, 0);
        assert!((with(SEMIS, 12).0 - 440.0).abs() < 12.0);
        assert!((with(GAIN, -12).1 / plain.1 - 0.251).abs() < 0.01);
        assert!(with(CUT, 100).1 < 0.3 * plain.1);
        assert!((15900..=16001).contains(&plain.2), "{}", plain.2);
        assert!((with(WAIT, 100).2 as i32 - plain.2 as i32 - 4800).abs() < 10);
        assert!((with(FROM, 500).2 as i32 - 8000).abs() < 100);
        assert!(with(ON, 1).2 > 47000);
        // Its key's neighbour is as it was.
        assert_eq!(heard(&state::put_piece(&text, "slice_a1", "-12"), &v, 61, 1.0, 0), heard(&text, &v, 61, 1.0, 0));
        // Stretched to twice its length it keeps its pitch.
        let long = heard(&text, &set(&[(CUT_BY, 2), (PIECES, 3), (STRETCH, 1), (TIMES, 2000)]), 60, 1.0, 0);
        assert!((long.0 - 220.0).abs() < 25.0 && (31000..=32001).contains(&long.2), "{long:?}");
        // A drawn volume that ends after a tenth of a second.
        let short = heard(&state::put_piece(&text, DRAWS[0].1, "|0 1|0.1 0"), &v, 60, 1.0, 0);
        assert!((4600..=4900).contains(&short.2), "{short:?}");
    }

    #[test]
    fn a_cut_group_and_outputs() {
        let (_dir, text) = two();
        let v = set(&[(CUT_BY, 2), (PIECES, 3)]);
        let mut f = PLAIN;
        f[GROUP] = 4;
        f[OUT] = 2;
        let text = state::put_piece(&state::put_piece(&text, "slice_a1", &own_line(&f)), "slice_a2", &own_line(&f));
        let mut p = Voices::<Chop>::new(48000.0);
        p.sound.take(Chopper::load(&format!("{}\n{text}", Chop::choice(&v))).map(Arc::new));
        let run = |p: &mut Voices<Chop>| {
            let mut peak = 0.0f32;
            let (mut l, mut r) = (vec![0.0; 1280], vec![0.0; 1280]);
            p.render_ports(&mut l, &mut r, &v, &mut |k, _, x, _| {
                assert_eq!(k, 1);
                peak = x.iter().fold(peak, |m, x| m.max(x.abs()));
                true
            });
            assert!(l.iter().all(|x| *x == 0.0));
            peak
        };
        p.note_on(60, 1.0, None, &v);
        assert!(run(&mut p) > 0.1);
        p.note_on(61, 1.0, None, &v);
        run(&mut p);
        p.note_off(61, None, &v);
        // The first was cut by the second, and that one was let go.
        (0..20).for_each(|_| _ = run(&mut p));
        assert!(!p.has_voices());
    }

    #[test]
    fn slices_are_edited_in_the_picture() {
        let (_dir, text) = two();
        let v = set(&[(CUT_BY, 2), (PIECES, 4)]);
        let raw = state::Block { values: v.clone(), text: format!("{text}\nslice_a3=-6"), ..Default::default() }.to_bytes();
        let _held = Chopper::load(&format!("{}\n{text}", Chop::choice(&v))).unwrap();
        let mut s = Stroke { first: true, near: (0.01, 0.05), to: (0.6, 0.5), ..Default::default() };
        let picked = edit(&raw, &v, &mut s).unwrap();
        assert_eq!((state::Block::read(&picked, COUNT).unwrap().values[SLICE], s.play), (3, Some(62)));
        // A marker before it: its settings move along with it, and back.
        (s.to, s.add) = ((0.1, 0.5), true);
        let more = edit(&raw, &v, &mut s).unwrap();
        assert_eq!((Shown::of(&more, &v).ok().unwrap().starts.len(), state::piece(state::text(&more, COUNT), "slice_a4")), (5, "-6"));
        (s.to, s.add, s.right) = ((0.1, 0.5), false, true);
        let fewer = edit(&more, &v, &mut s).unwrap();
        assert_eq!((Shown::of(&fewer, &v).ok().unwrap().starts.len(), state::piece(state::text(&fewer, COUNT), "slice_a3")), (4, "-6"));
        let Picked::Notes(notes) = pick(&raw, &v, 0, 120.0) else { panic!() };
        assert_eq!(notes.iter().map(|n| n.key).collect::<Vec<_>>(), [60, 61, 62, 63]);
        // Another file for the second deck leaves the first alone; for the first it takes its slices away.
        let mut b = v.clone();
        b[DECK] = 1;
        let on_b = drawn::with_values(&raw, COUNT, &[(DECK, 1)]).unwrap();
        let on_b = with_file(&on_b, "/other.wav");
        assert_eq!([PATH_B, "slice_a3"].map(|n| state::piece(state::text(&on_b, COUNT), n)), ["/other.wav", "-6"]);
        assert_eq!(state::piece(state::text(&with_file(&raw, "/x.wav"), COUNT), "slice_a3"), "");
    }

    #[test]
    fn articulators_move_the_slices_linked_to_them() {
        let (_dir, text) = two();
        let v = set(&[(CUT_BY, 2), (PIECES, 3)]);
        let with = |field: usize, lines: &[(&str, &str)]| {
            let mut f = PLAIN;
            f[field] = 3;
            let text = lines.iter().fold(state::put_piece(&text, "slice_a1", &own_line(&f)), |t, (name, line)| state::put_piece(&t, name, line));
            let v = v.clone();
            move |velocity: f32| heard(&text, &v, 60, velocity, 0)
        };
        let plain = with(TO_AMP, &[])(1.0);
        // A volume that ends, and one that turns velocity round.
        let short = with(TO_AMP, &[("art3_vol_env", "|0 1|0.1 0")])(1.0);
        assert!((4600..=4900).contains(&short.2), "{short:?}");
        let turned = with(TO_AMP, &[("art3_vol_vel", "|0 1|1 0")]);
        assert!(turned(1.0).1 < 1e-3 && turned(0.2).1 > 0.05);
        // Another articulator's envelope is not this slice's.
        assert_eq!(with(TO_AMP, &[("art2_vol_env", "|0 1|0.1 0")])(1.0), plain);
        assert!(with(TO_FILTER, &[("art3", "3 1000 100")])(1.0).1 < 0.1 * plain.1);
        assert!(with(TO_FILTER, &[("art3", "10 1000 900")])(1.0).1 < 0.1 * plain.1);
        // An LFO that stays at the bottom closes an open filter.
        assert!(with(TO_FILTER, &[("art3", "3 1000 1000"), ("art3_cut_lfo", "|0 0|1 0")])(1.0).1 < 0.1 * plain.1);
        // A quarter up is twice as fast, a quarter down stands still.
        let fast = with(TO_SPEED, &[("art3_speed_env", "|0 0.625|1 0.625")])(1.0);
        assert!((fast.2 as i32 - 8000).abs() < 60, "{fast:?}");
        assert!(with(TO_SPEED, &[("art3_speed_env", "|0 0.375|1 0.375")])(1.0).2 < 100);
        let mut free = v.clone();
        free[FREE_START] = 1;
        let mut f = PLAIN;
        f[TO_START] = 8;
        let late = state::put_piece(&state::put_piece(&text, "slice_a1", &own_line(&f)), "art8_start_vel", "|0 0.5|1 0.75");
        assert!((heard(&late, &free, 60, 1.0, 0).2 as i32 - 8000).abs() < 100);
    }

    #[test]
    fn the_deck_nearest_the_songs_tempo_plays() {
        let (dir, _) = two();
        // The same second of sound, called four beats and two.
        let paths = [1usize, 2].map(|by| dir.path().join(format!("{by}.wav")));
        for (path, beats) in paths.iter().zip([2u32, 4]) {
            let mut b = std::fs::read(path).unwrap();
            let mut acid = b"acid".to_vec();
            acid.extend(24u32.to_le_bytes());
            acid.extend([0u8; 12]);
            acid.extend(beats.to_le_bytes());
            acid.extend([4, 0, 4, 0]);
            acid.extend((beats as f32 * 60.0).to_le_bytes());
            b.extend(acid);
            let size = (b.len() - 8) as u32;
            b[4..8].copy_from_slice(&size.to_le_bytes());
            std::fs::write(path, b).unwrap();
        }
        let v = set(&[(CUT_BY, 2), (PIECES, 3), (LAYERS, 11)]);
        let text = format!("{}\n{}\ndeck_b={}", Chop::choice(&v), paths[0].display(), paths[1].display());
        let now = Chopper::load(&text).unwrap();
        assert_eq!([0, 1].map(|d| now.decks[d].as_ref().unwrap().tempo.round()), [120.0, 240.0]);
        let picked = |tempo: f32| {
            let c = Ctx { v: &v, rate: 48000.0, tempo, time: 0, wheel: 0.0, pitch: 0.0 };
            chosen(&now, &Note { key: 60, ..Note::default() }, &c, 0.0, 0).map(|d| d.is_some())
        };
        assert_eq!([picked(100.0), picked(200.0)], [[true, false], [false, true]]);
    }
}
