// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The piano roll's Chord progression tool: progressions composed by weighted steps through the key's harmony, each
//! chord changeable by hand, and turned into notes with a voicing, a rhythm and a way of playing them. What the tool
//! offers follows the public description of FL Studio's; how it chooses chords is Lemon Studio's own: tables of how
//! often one degree follows another in tonal music, flattened as the tool gets more adventurous.

use os_model::Note;

use crate::chord_tool::Chord;

/// One chord of the progression.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub root: u8,
    pub intervals: Vec<u8>,
    /// A bass other than the root (a typed `C/E`).
    pub bass: Option<u8>,
    /// How many of the lowest notes go up an octave.
    pub inversion: u8,
    /// Octaves up or down from the tool's.
    pub octave: i8,
    /// Its share of the Length setting in halves: 2 is the whole of it.
    pub halves: u8,
    pub locked: bool,
    /// A bar without a chord.
    pub rest: bool,
}

impl Slot {
    fn new(root: u8, intervals: &[u8]) -> Self {
        Self { root: root % 12, intervals: intervals.to_vec(), bass: None, inversion: 0, octave: 0, halves: 2, locked: false, rest: false }
    }

    /// `C`, `F#m7`, `Bdim/D`.
    pub fn name(&self) -> String {
        if self.rest {
            return "(rest)".into();
        }
        let kind = KINDS.iter().find(|(_, k)| *k == self.intervals).map_or("?", |(n, _)| *n);
        let bass = self.bass.or_else(|| {
            let i = usize::from(self.inversion);
            (i > 0).then(|| self.intervals.get(i).map(|k| (self.root + k) % 12)).flatten()
        });
        let root = os_model::NOTE_NAMES[usize::from(self.root)];
        bass.map_or_else(|| format!("{root}{kind}"), |b| format!("{root}{kind}/{}", os_model::NOTE_NAMES[usize::from(b % 12)]))
    }

    fn classes(&self) -> u16 {
        self.intervals.iter().fold(0, |m, k| m | 1 << ((self.root + k) % 12))
    }
}

/// Chord endings and their notes; the ones [`crate::chord_tool::parse`] reads, so that names go both ways.
const KINDS: [(&str, &[u8]); 16] = [
    ("", &[0, 4, 7]),
    ("m", &[0, 3, 7]),
    ("dim", &[0, 3, 6]),
    ("aug", &[0, 4, 8]),
    ("sus2", &[0, 2, 7]),
    ("sus4", &[0, 5, 7]),
    ("7", &[0, 4, 7, 10]),
    ("maj7", &[0, 4, 7, 11]),
    ("m7", &[0, 3, 7, 10]),
    ("dim7", &[0, 3, 6, 9]),
    ("m7b5", &[0, 3, 6, 10]),
    ("6", &[0, 4, 7, 9]),
    ("m6", &[0, 3, 7, 9]),
    ("9", &[0, 4, 7, 10, 14]),
    ("m9", &[0, 3, 7, 10, 14]),
    ("add9", &[0, 4, 7, 14]),
];

/// A setting picked from a list with ‹ and ›.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($item:ident => $text:expr),+ $(,)? }) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
        pub enum $name { #[default] $($item),+ }
        impl $name {
            const ALL: &'static [$name] = &[$($name::$item),+];
            pub fn title(self) -> &'static str {
                match self { $($name::$item => $text),+ }
            }
            fn step(&mut self, up: bool) {
                let n = Self::ALL.len();
                *self = Self::ALL[(*self as usize + if up { 1 } else { n - 1 }) % n];
            }
        }
    };
}

// `#[default]` lands on the first item of each list.
choice!(/// How a chord's notes are spread.
    Voicing { Smooth => "Smooth", Block => "Block", Open => "Open", Octave => "Octave", Stacked => "Stacked" });
choice!(/// The notes under the chords.
    Bass { Root => "Root", Off => "Off", Fifth => "Root + fifth", Walk => "Walking" });
choice!(/// When the chords are struck.
    Beat { Hold => "Held", Quarters => "Quarters", Offbeat => "Offbeats", Push => "Pushed", Tresillo => "Tresillo", Eighths => "Eighths" });
choice!(/// How a struck chord is played.
    Play { Together => "Together", Strum => "Strum", Up => "Arp up", Down => "Arp down", UpDown => "Arp up/down", Chop => "Chop" });
choice!(/// Chord notes past the triad.
    Color { Auto => "Auto", Triads => "Triads", Sevenths => "Sevenths", Ninths => "Ninths" });
choice!(/// What happens to the notes that are there.
    Place { Append => "Add after", Replace => "Replace all", Keep => "Keep all", Clash => "Replace clashing", Snap => "Snap to chords" });

/// The dialog's steppers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Root,
    Mode,
    Count,
    Length,
    Octave,
    Adventure,
    Borrowed,
    Color,
    Voicing,
    Bass,
    Beat,
    Play,
    Humanize,
    Place,
}

impl Field {
    pub const ALL: [Field; 14] = [Field::Root, Field::Voicing, Field::Mode, Field::Bass, Field::Count, Field::Beat, Field::Length,
        Field::Play, Field::Octave, Field::Humanize, Field::Adventure, Field::Color, Field::Borrowed, Field::Place];

    pub fn name(self) -> &'static str {
        match self {
            Field::Root => "Key",
            Field::Mode => "Scale",
            Field::Count => "Chords",
            Field::Length => "Length",
            Field::Octave => "Octave",
            Field::Adventure => "Adventure",
            Field::Borrowed => "Other keys",
            Field::Color => "Extensions",
            Field::Voicing => "Voicing",
            Field::Bass => "Bassline",
            Field::Beat => "Rhythm",
            Field::Play => "Playing",
            Field::Humanize => "Humanize",
            Field::Place => "Other notes",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Field::Root => "The key's root note",
            Field::Mode => "Major or minor",
            Field::Count => "How many chords",
            Field::Length => "How long a chord lasts",
            Field::Octave => "The octave the chords sit in",
            Field::Adventure => "From conventional (0%) to adventurous (100%) steps between chords",
            Field::Borrowed => "How often a chord comes from outside the key",
            Field::Color => "Sevenths and ninths on the chords",
            Field::Voicing => "How each chord's notes are spread",
            Field::Bass => "Notes under the chords",
            Field::Beat => "When the chords are struck",
            Field::Play => "How a chord is struck",
            Field::Humanize => "Small differences in time and velocity",
            Field::Place => "What happens to the notes that are already there",
        }
    }
}

/// The dialog's other controls. The ones for one chord work on the picked one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Do {
    Step(Field, bool),
    Pick(u8),
    Lock(u8),
    /// Another chord that fits between its neighbours.
    Other(bool),
    Invert(bool),
    Transpose(bool),
    /// A short chord that leads into the next one.
    Passing,
    Remove,
    /// New chords wherever none is locked.
    Generate,
    /// Changes about half of the chords that aren't locked.
    Rework,
    /// Unlocks everything, back to the settings a new tool has.
    StartOver,
    /// Reads the chords from the notes that are there.
    Analyze,
    Type,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub root: u8,
    pub minor: bool,
    pub count: u8,
    /// In beats.
    pub length: u8,
    pub octave: u8,
    /// Percent.
    pub adventure: u8,
    pub borrowed: u8,
    pub humanize: u8,
    pub color: Color,
    pub voicing: Voicing,
    pub bass: Bass,
    pub beat: Beat,
    pub play: Play,
    pub place: Place,
    pub seed: u32,
    pub picked: usize,
    pub slots: Vec<Slot>,
}

impl Default for Settings {
    fn default() -> Self {
        let mut s = Self { root: 0, minor: false, count: 4, length: 4, octave: 4, adventure: 20, borrowed: 0, humanize: 0,
            color: Color::default(), voicing: Voicing::default(), bass: Bass::default(), beat: Beat::default(), play: Play::default(),
            place: Place::default(), seed: 1, picked: 0, slots: Vec::new() };
        s.fill();
        s
    }
}

pub const MOST: usize = 16;
const MAJOR: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];
const MINOR: [u8; 7] = [0, 2, 3, 5, 7, 8, 10];

/// How readily degree (row) moves to degree (column), I to VII, in a major and a minor key.
const MAJOR_STEPS: [[f64; 7]; 7] = [
    [0.0, 2.0, 1.0, 3.5, 3.5, 3.0, 0.2],
    [0.5, 0.0, 0.3, 1.0, 5.0, 0.6, 0.6],
    [0.3, 1.0, 0.0, 3.0, 0.4, 4.0, 0.0],
    [3.0, 1.5, 0.5, 0.0, 4.5, 1.0, 0.2],
    [5.0, 0.3, 0.4, 1.5, 0.0, 3.0, 0.0],
    [0.6, 2.5, 1.0, 4.0, 2.0, 0.0, 0.0],
    [5.0, 0.1, 1.0, 0.1, 0.3, 1.0, 0.0],
];
const MINOR_STEPS: [[f64; 7]; 7] = [
    [0.0, 0.4, 1.5, 3.0, 1.8, 3.5, 3.0],
    [0.5, 0.0, 0.2, 0.3, 5.0, 0.2, 0.5],
    [0.5, 0.2, 0.0, 2.0, 0.4, 3.0, 2.5],
    [2.5, 0.4, 0.6, 0.0, 2.5, 1.0, 2.0],
    [5.0, 0.0, 0.4, 0.8, 0.0, 2.5, 0.4],
    [1.0, 0.4, 2.0, 1.5, 1.2, 0.0, 3.5],
    [3.0, 0.1, 2.5, 0.6, 0.3, 2.0, 0.0],
];

/// Small and repeatable: the same seed always writes the same music.
struct Rng(u64);

impl Rng {
    fn new(seed: u32) -> Self {
        Self((u64::from(seed) + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1)
    }

    /// 0 up to 1.
    fn next(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick(&mut self, weights: &[f64]) -> usize {
        let mut at = self.next() * weights.iter().sum::<f64>();
        for (i, w) in weights.iter().enumerate() {
            at -= w;
            if at < 0.0 {
                return i;
            }
        }
        weights.iter().rposition(|w| *w > 0.0).unwrap_or(0)
    }
}

impl Settings {
    fn scale(&self) -> [u8; 7] {
        if self.minor { MINOR } else { MAJOR }
    }

    /// The key's own chord on a degree, `size` notes in thirds.
    fn diatonic(&self, degree: usize, size: usize) -> Slot {
        let scale = self.scale();
        let at = |i: usize| scale[i % 7] + 12 * (i / 7) as u8;
        let base = at(degree);
        Slot::new(self.root + base, &(0..size).map(|k| at(degree + 2 * k) - base).collect::<Vec<_>>())
    }

    /// The scale degree of a chord's root.
    fn degree(&self, slot: &Slot) -> Option<usize> {
        let rel = (slot.root + 12 - self.root % 12) % 12;
        self.scale().iter().position(|&s| s == rel)
    }

    /// How well `to` follows `from`, adventure included. A chord from outside the key leads anywhere, a dominant a
    /// fifth above the next root best.
    fn follows(&self, from: &Slot, to: &Slot) -> f64 {
        let steps = if self.minor { &MINOR_STEPS } else { &MAJOR_STEPS };
        let a = f64::from(self.adventure) / 100.0;
        let base = match (self.degree(from), self.degree(to)) {
            (Some(f), Some(t)) => steps[f][t],
            _ if (from.root + 5) % 12 == to.root => 4.0,
            _ if from.root == to.root => 0.0,
            _ => 1.0,
        };
        if from.root == to.root {
            return 0.0;
        }
        // Cautious: the usual steps stand out more. Adventurous: every step gets nearly the same chance.
        (base + 0.02 + 0.6 * a).powf(1.8 - 1.4 * a)
    }

    fn size(&self, rng: &mut Rng) -> usize {
        match self.color {
            Color::Triads => 3,
            Color::Sevenths => 4,
            Color::Ninths => 5,
            Color::Auto => if rng.next() < f64::from(self.adventure) / 125.0 { 4 } else { 3 },
        }
    }

    /// Takes a ninth or seventh back when the key's own is a harsh one, so every chord has a name.
    fn named(mut slot: Slot) -> Slot {
        while slot.intervals.len() > 3 && !KINDS.iter().any(|(_, k)| *k == slot.intervals) {
            slot.intervals.pop();
        }
        slot
    }

    /// Chords from outside the key that musicians borrow: from the parallel key, and dominants of other degrees.
    fn outside(&self) -> Vec<Slot> {
        let (r, major, minor): (_, &[u8], &[u8]) = (self.root, &[0, 4, 7], &[0, 3, 7]);
        if self.minor {
            vec![Slot::new(r + 5, major), Slot::new(r + 7, major), Slot::new(r + 1, major), Slot::new(r, &[0, 4, 7, 10])]
        } else {
            vec![Slot::new(r + 5, minor), Slot::new(r + 8, major), Slot::new(r + 10, major), Slot::new(r + 3, major),
                Slot::new(r + 2, &[0, 4, 7, 10]), Slot::new(r + 4, &[0, 4, 7, 10])]
        }
    }

    /// Composes every chord that `change` names, between the ones that stay.
    fn compose(&mut self, change: &[bool]) {
        let mut rng = Rng::new(self.seed);
        for i in 0..self.slots.len() {
            if !change[i] {
                continue;
            }
            let a = f64::from(self.adventure) / 100.0;
            let before = i.checked_sub(1).map(|k| self.slots[k].clone()).filter(|s| !s.rest);
            // The last chord leads back to the first; one that stays ahead is led into.
            let after = if i + 1 == self.slots.len() { Some(self.slots[0].clone()).filter(|_| i > 0) }
                else { Some(self.slots[i + 1].clone()).filter(|_| !change[i + 1]) }.filter(|s| !s.rest);
            let weight = |to: &Slot| {
                let start = match (&before, self.degree(to)) {
                    (Some(b), _) => self.follows(b, to),
                    (None, Some(0)) => 1.0,
                    (None, Some(d)) => a * [0.0, 0.3, 0.2, 0.6, 0.2, 0.8, 0.05][d],
                    (None, None) => 0.0,
                };
                start * after.as_ref().map_or(1.0, |n| self.follows(to, n))
            };
            let outside = self.outside();
            let slot = if before.is_some() && rng.next() < f64::from(self.borrowed) / 100.0 {
                outside[rng.pick(&outside.iter().map(weight).collect::<Vec<_>>())].clone()
            } else {
                let weights: Vec<f64> = (0..7).map(|d| weight(&self.diatonic(d, 3))).collect();
                let degree = rng.pick(&weights);
                Self::named(self.diatonic(degree, self.size(&mut rng)))
            };
            self.slots[i] = Slot { halves: self.slots[i].halves, ..slot };
        }
    }

    /// Makes the progression as long as Count says; new chords are composed.
    fn fill(&mut self) {
        let old = self.slots.len();
        let n = usize::from(self.count);
        self.slots.resize_with(n, || Slot::new(0, &[0, 4, 7]));
        self.compose(&(0..n).map(|i| i >= old).collect::<Vec<_>>());
        self.picked = self.picked.min(n - 1);
    }

    /// Chords that fit the picked place, the best first.
    pub fn alternatives(&self, i: usize) -> Vec<Slot> {
        let Some(here) = self.slots.get(i) else { return Vec::new() };
        let size = here.intervals.len().clamp(3, 5);
        let mut all: Vec<Slot> = (0..7).map(|d| Self::named(self.diatonic(d, size))).chain(self.outside()).collect();
        let n = self.slots.len();
        let score = |c: &Slot| {
            let before = if i > 0 { self.follows(&self.slots[i - 1], c) } else { 1.0 };
            let after = if n > 1 { self.follows(c, &self.slots[(i + 1) % n]) } else { 1.0 };
            let inside = if self.degree(c).is_some_and(|d| self.diatonic(d, 3).intervals[..3] == c.intervals[..3]) { 1.0 } else { 0.25 };
            before * after * inside
        };
        all.sort_by(|a, b| score(b).total_cmp(&score(a)));
        all
    }

    fn step(&mut self, field: Field, up: bool) {
        let turn = |v: u8, by: u8, top: u8| if up { (v + by).min(top) } else { v.saturating_sub(by) };
        match field {
            Field::Root => {
                let by = if up { 1 } else { 11 };
                self.root = (self.root + by) % 12;
                for s in &mut self.slots {
                    s.root = (s.root + by) % 12;
                    s.bass = s.bass.map(|b| (b + by) % 12);
                }
            }
            Field::Mode => {
                // Each of the key's chords becomes the one on the same degree.
                let old: Vec<_> = self.slots.iter().map(|s| self.degree(s)).collect();
                self.minor = !self.minor;
                for (i, degree) in old.into_iter().enumerate() {
                    if let Some(d) = degree {
                        let was = &self.slots[i];
                        let now = Self::named(self.diatonic(d, was.intervals.len().clamp(3, 5)));
                        self.slots[i] = Slot { root: now.root, intervals: now.intervals, ..was.clone() };
                    }
                }
            }
            Field::Count => {
                self.count = turn(self.count, 1, MOST as u8).max(1);
                self.fill();
            }
            Field::Length => {
                const BEATS: [u8; 6] = [1, 2, 3, 4, 8, 16];
                let i = BEATS.iter().position(|&b| b == self.length).unwrap_or(3);
                self.length = BEATS[if up { (i + 1).min(5) } else { i.saturating_sub(1) }];
            }
            Field::Octave => self.octave = turn(self.octave, 1, 8).max(2),
            Field::Adventure => self.adventure = turn(self.adventure, 10, 100),
            Field::Borrowed => self.borrowed = turn(self.borrowed, 10, 100),
            Field::Humanize => self.humanize = turn(self.humanize, 10, 100),
            Field::Color => {
                self.color.step(up);
                let mut rng = Rng::new(self.seed);
                for i in 0..self.slots.len() {
                    let size = self.size(&mut rng);
                    let Some(d) = self.degree(&self.slots[i]).filter(|_| !self.slots[i].locked) else { continue };
                    let own = self.diatonic(d, size);
                    let slot = &mut self.slots[i];
                    // Only the key's own chords: a suspended or borrowed one stays what it is.
                    if own.intervals[..3] == slot.intervals[..3.min(slot.intervals.len())] {
                        slot.intervals = Self::named(own).intervals;
                        slot.inversion = slot.inversion.min(slot.intervals.len() as u8 - 1);
                    }
                }
            }
            Field::Voicing => self.voicing.step(up),
            Field::Bass => self.bass.step(up),
            Field::Beat => self.beat.step(up),
            Field::Play => self.play.step(up),
            Field::Place => self.place.step(up),
        }
    }

    pub fn text(&self, field: Field) -> String {
        match field {
            Field::Root => os_model::NOTE_NAMES[usize::from(self.root)].into(),
            Field::Mode => if self.minor { "Minor" } else { "Major" }.into(),
            Field::Count => self.slots.len().to_string(),
            Field::Length => format!("{} beat{}", self.length, if self.length == 1 { "" } else { "s" }),
            Field::Octave => self.octave.to_string(),
            Field::Adventure => format!("{}%", self.adventure),
            Field::Borrowed => format!("{}%", self.borrowed),
            Field::Humanize => format!("{}%", self.humanize),
            Field::Color => self.color.title().into(),
            Field::Voicing => self.voicing.title().into(),
            Field::Bass => self.bass.title().into(),
            Field::Beat => self.beat.title().into(),
            Field::Play => self.play.title().into(),
            Field::Place => self.place.title().into(),
        }
    }

    /// One control, but for Analyze and Type, which need more than the settings. False when nothing changes the notes.
    pub fn act(&mut self, a: Do) -> bool {
        let i = self.picked.min(self.slots.len().saturating_sub(1));
        match a {
            Do::Step(field, up) => self.step(field, up),
            Do::Pick(k) => {
                self.picked = usize::from(k).min(self.slots.len() - 1);
                return false;
            }
            Do::Lock(k) => {
                if let Some(s) = self.slots.get_mut(usize::from(k)) {
                    s.locked = !s.locked;
                }
                return false;
            }
            Do::Other(up) => {
                let all = self.alternatives(i);
                let here = &self.slots[i];
                let at = all.iter().position(|c| c.root == here.root && c.intervals == here.intervals);
                let next = match at {
                    Some(k) => (k + if up { 1 } else { all.len() - 1 }) % all.len(),
                    None => 0,
                };
                self.slots[i] = Slot { halves: here.halves, octave: here.octave, locked: here.locked, ..all[next].clone() };
            }
            Do::Invert(up) => {
                let s = &mut self.slots[i];
                let n = s.intervals.len() as u8;
                s.bass = None;
                s.inversion = (s.inversion + if up { 1 } else { n - 1 }) % n;
            }
            Do::Transpose(up) => {
                let s = &mut self.slots[i];
                s.octave = (s.octave + if up { 1 } else { -1 }).clamp(-3, 3);
            }
            Do::Passing => {
                if self.slots.len() >= MOST || self.slots[i].halves < 2 {
                    return false;
                }
                let next = self.slots[(i + 1) % self.slots.len()].clone();
                self.slots[i].halves = 1;
                let lead = if next.root == (self.slots[i].root + 5) % 12 { Slot::new(next.root + 11, &[0, 3, 6, 9]) }
                    else { Slot::new(next.root + 7, &[0, 4, 7, 10]) };
                self.slots.insert(i + 1, Slot { halves: 1, ..lead });
                self.count = self.slots.len() as u8;
            }
            Do::Remove => {
                if self.slots.len() < 2 {
                    return false;
                }
                self.slots.remove(i);
                self.count = self.slots.len() as u8;
                self.picked = i.min(self.slots.len() - 1);
            }
            Do::Generate => {
                self.seed = self.seed.wrapping_add(1);
                for s in self.slots.iter_mut().filter(|s| !s.locked) {
                    s.halves = 2;
                }
                let change: Vec<bool> = self.slots.iter().map(|s| !s.locked).collect();
                self.compose(&change);
            }
            Do::Rework => {
                self.seed = self.seed.wrapping_add(1);
                let mut rng = Rng::new(self.seed ^ 0x5eed);
                let open: Vec<usize> = (0..self.slots.len()).filter(|&k| !self.slots[k].locked).collect();
                if open.is_empty() {
                    return false;
                }
                let mut change: Vec<bool> = (0..self.slots.len()).map(|k| open.contains(&k) && rng.next() < 0.5).collect();
                if !change.contains(&true) {
                    change[open[(rng.next() * open.len() as f64) as usize]] = true;
                }
                self.compose(&change);
            }
            Do::StartOver => *self = Self { seed: self.seed.wrapping_add(1), root: self.root, minor: self.minor, ..Self::default() }.fresh(),
            Do::Analyze | Do::Type => return false,
        }
        true
    }

    fn fresh(mut self) -> Self {
        self.slots.clear();
        self.fill();
        self
    }

    /// The chords of a typed progression take the place of the ones shown.
    pub fn typed(&mut self, chords: &[Option<Chord>]) {
        self.slots = chords.iter().take(MOST).map(|c| match c {
            Some(c) => Slot { bass: c.bass, ..Slot::new(c.root, &c.intervals) },
            None => Slot { rest: true, ..Slot::new(0, &[0, 4, 7]) },
        }).collect();
        self.count = self.slots.len() as u8;
        self.picked = 0;
    }

    /// Reads the chords and the key from notes: one chord for each Length from the first note on, the one whose notes
    /// are the most of what sounds there. False without notes.
    pub fn analyze(&mut self, notes: &[Note], ppq: u32) -> bool {
        let Some(first) = notes.iter().map(|n| n.position).min() else { return false };
        let end = notes.iter().map(|n| n.position + n.length.max(1)).max().unwrap_or(first);
        let span = u32::from(self.length) * ppq;
        let from = first / span * span;
        let mut slots: Vec<Slot> = Vec::new();
        for a in (from..end).step_by(span as usize).take(MOST) {
            let mut heard = [0.0f64; 12];
            let mut low: Option<u16> = None;
            for n in notes {
                let time = (n.position + n.length.max(1)).min(a + span).saturating_sub(n.position.max(a));
                // A tail from the chord before doesn't count.
                if time > ppq / 8 {
                    heard[usize::from(n.key % 12)] += f64::from(time);
                    low = Some(low.map_or(n.key, |l| l.min(n.key)));
                }
            }
            let Some(low) = low else {
                slots.push(Slot { rest: true, ..Slot::new(0, &[0, 4, 7]) });
                continue;
            };
            let total: f64 = heard.iter().sum();
            let score = |root: u8, kind: &[u8]| {
                let inside: f64 = kind.iter().map(|k| heard[usize::from((root + k) % 12)]).sum();
                let missing = kind.iter().filter(|k| heard[usize::from((root + **k) % 12)] == 0.0).count() as f64;
                inside / total - 0.22 * missing + if u16::from(root) == low % 12 { 0.08 } else { 0.0 } - 0.005 * kind.len() as f64
            };
            let best = (0..12u8).flat_map(|r| KINDS.iter().map(move |(_, k)| (r, *k)))
                .max_by(|a, b| score(a.0, a.1).total_cmp(&score(b.0, b.1))).unwrap_or((0, KINDS[0].1));
            let mut slot = Slot::new(best.0, best.1);
            slot.inversion = best.1.iter().position(|k| u16::from((best.0 + k) % 12) == low % 12).unwrap_or(0) as u8;
            slots.push(slot);
        }
        // The key that holds the most of the chords' notes, its own tonic first or last weighing in.
        let fit = |root: u8, minor: bool| {
            let scale = if minor { MINOR } else { MAJOR };
            let mask = scale.iter().fold(0u16, |m, s| m | 1 << ((root + s) % 12));
            let third = if minor { 3 } else { 4 };
            let tonic = |s: Option<&Slot>| if s.is_some_and(|s| !s.rest && s.root == root && s.intervals.contains(&third)) { 1.5 } else { 0.0 };
            slots.iter().filter(|s| !s.rest).map(|s| f64::from((s.classes() & mask).count_ones()) - 2.0 * f64::from((s.classes() & !mask).count_ones())).sum::<f64>()
                + tonic(slots.first()) + tonic(slots.last())
        };
        let key = (0..12u8).flat_map(|r| [(r, false), (r, true)]).max_by(|a, b| fit(a.0, a.1).total_cmp(&fit(b.0, b.1)));
        (self.root, self.minor) = key.unwrap_or((0, false));
        self.count = slots.len() as u8;
        self.slots = slots;
        self.picked = 0;
        true
    }

    /// Each chord's place, in ticks from the progression's start, with its length.
    fn spans(&self, ppq: u32) -> Vec<(u32, u32)> {
        let mut at = 0;
        self.slots.iter().map(|s| {
            let len = (u32::from(self.length) * ppq * u32::from(s.halves) / 2).max(1);
            at += len;
            (at - len, len)
        }).collect()
    }

    /// A chord's keys, low to high, spread as Voicing says.
    fn keys(&self, slot: &Slot, before: Option<&[i32]>) -> Vec<i32> {
        let base = 12 * (i32::from(self.octave) + i32::from(slot.octave)) + i32::from(slot.root);
        let close = |inversion: usize| {
            let n = slot.intervals.len();
            let mut v: Vec<i32> = slot.intervals.iter().enumerate()
                .map(|(i, &k)| base + i32::from(k) + if i < inversion % n { 12 } else { 0 }).collect();
            v.sort_unstable();
            v
        };
        let mut v = close(slot.inversion.into());
        match self.voicing {
            Voicing::Block => {}
            // The inversion and octave whose notes move least from the chord before, unless one was chosen by hand.
            Voicing::Smooth => {
                if let Some(before) = before.filter(|b| !b.is_empty() && slot.inversion == 0 && slot.octave == 0) {
                    let moved = |v: &[i32]| v.iter().map(|k| before.iter().map(|b| (k - b).abs()).min().unwrap_or(0)).sum::<i32>()
                        + before.iter().map(|b| v.iter().map(|k| (k - b).abs()).min().unwrap_or(0)).sum::<i32>();
                    v = (0..slot.intervals.len()).flat_map(|i| [-12, 0].map(|o| close(i).iter().map(|k| k + o).collect::<Vec<_>>()))
                        .min_by_key(|v| (moved(v), (v[0] - base).abs())).unwrap_or(v);
                }
            }
            // The second lowest note an octave up.
            Voicing::Open => {
                v[1] += 12;
                v.sort_unstable();
            }
            Voicing::Octave => v.push(v[0] + 12),
            Voicing::Stacked => v = v.iter().copied().chain(v.iter().map(|k| k + 12)).collect(),
        }
        v.dedup();
        v
    }

    /// The strikes in a chord of `len` ticks: start and length.
    fn strikes(&self, len: u32, ppq: u32) -> Vec<(u32, u32)> {
        let e = ppq / 2;
        let starts: Vec<u32> = match self.beat {
            Beat::Hold => vec![0],
            Beat::Quarters => (0..len).step_by(ppq as usize).collect(),
            Beat::Eighths => (0..len).step_by(e as usize).collect(),
            Beat::Offbeat => (e..len).step_by(ppq as usize).collect(),
            Beat::Push => (0..len).step_by(4 * ppq as usize).flat_map(|b| [b, b + 3 * e]).filter(|&t| t < len).collect(),
            Beat::Tresillo => (0..len).step_by(2 * ppq as usize).flat_map(|b| [b, b + 3 * ppq / 4, b + 3 * ppq / 2]).filter(|&t| t < len).collect(),
        };
        let short = matches!(self.beat, Beat::Offbeat) || self.play == Play::Chop;
        starts.iter().enumerate().map(|(i, &a)| {
            let gap = starts.get(i + 1).copied().unwrap_or(len) - a;
            (a, if short { gap.min(e).max(1) } else { gap })
        }).collect()
    }

    /// The progression's notes on `channel` from tick `at`.
    pub fn notes(&self, channel: u16, at: u32, ppq: u32) -> Vec<Note> {
        let mut out = Vec::new();
        let mut push = |t: u32, len: u32, key: i32, velocity: u8| {
            if (0..=131).contains(&key) {
                out.push(Note { key: key as u16, length: len.max(1), velocity, ..Note::step(channel, at + t) });
            }
        };
        let mut before: Option<Vec<i32>> = None;
        let spans = self.spans(ppq);
        for (i, (slot, &(start, len))) in self.slots.iter().zip(&spans).enumerate() {
            if slot.rest {
                continue;
            }
            let keys = self.keys(slot, before.as_deref());
            let s16 = (ppq / 4).max(1);
            for (a, l) in self.strikes(len, ppq) {
                match self.play {
                    Play::Together => keys.iter().for_each(|&k| push(start + a, l, k, 100)),
                    Play::Strum => for (n, &k) in keys.iter().enumerate() {
                        let late = (n as u32 * (ppq / 24).max(1)).min(l.saturating_sub(1));
                        push(start + a + late, l - late, k, 100);
                    },
                    Play::Chop => for t in (0..l).step_by(2 * s16 as usize) {
                        keys.iter().for_each(|&k| push(start + a + t, s16.min(l - t), k, 100));
                    },
                    Play::Up | Play::Down | Play::UpDown => {
                        let mut order = keys.clone();
                        match self.play {
                            Play::Down => order.reverse(),
                            Play::UpDown => order.extend(keys[1..keys.len() - 1].iter().rev()),
                            _ => {}
                        }
                        for (n, t) in (0..l).step_by(s16 as usize).enumerate() {
                            push(start + a + t, s16.min(l - t), order[n % order.len()], 100);
                        }
                    }
                }
            }
            before = Some(keys);
            // The bass stays an octave under the tool's octave, whatever the chord does.
            let low = 12 * (i32::from(self.octave) - 1);
            let root = low + i32::from(slot.bass.unwrap_or_else(|| (slot.root + slot.intervals[usize::from(slot.inversion).min(slot.intervals.len() - 1)]) % 12));
            let fifth = low + i32::from((slot.root + slot.intervals[2.min(slot.intervals.len() - 1)]) % 12);
            match self.bass {
                Bass::Off => if let Some(b) = slot.bass {
                    push(start, len, low + i32::from(b), 100);
                },
                Bass::Root => push(start, len, root, 100),
                Bass::Fifth => {
                    push(start, len - len / 2, root, 100);
                    push(start + len - len / 2, len / 2, fifth, 100);
                }
                Bass::Walk => {
                    let third = low + i32::from((slot.root + slot.intervals[1]) % 12);
                    let next = self.slots[(i + 1) % self.slots.len()].root;
                    let beats = (len / ppq).max(1);
                    for b in 0..beats {
                        // The last beat steps into the next chord's root from below.
                        let key = if b > 0 && b + 1 == beats { low + i32::from((next + 11) % 12) } else { [root, third, fifth][b as usize % 3] };
                        push(start + b * ppq, ppq.min(len), key, 100);
                    }
                }
            }
        }
        if self.humanize > 0 {
            let mut rng = Rng::new(self.seed ^ 0xb00);
            let much = f64::from(self.humanize) / 100.0;
            for n in &mut out {
                n.position += (rng.next() * much * f64::from(ppq) / 12.0) as u32;
                n.velocity = (f64::from(n.velocity) - rng.next() * much * 35.0) as u8;
            }
        }
        out
    }

    /// The notes of the channel after the tool has run: the ones there, treated as Place says, and the new ones.
    /// `at` is where the progression starts.
    pub fn arrange(&self, there: &[Note], channel: u16, at: u32, ppq: u32) -> (Vec<Note>, Vec<Note>) {
        let new = self.notes(channel, at, ppq);
        let spans = self.spans(ppq);
        let end = at + spans.last().map_or(0, |(a, l)| a + l);
        let kept = there.iter().filter_map(|n| {
            if n.position < at || n.position >= end {
                return Some(*n);
            }
            let i = spans.partition_point(|(a, l)| at + a + l <= n.position);
            let slot = &self.slots[i];
            let inside = slot.rest || slot.classes() >> (n.key % 12) & 1 == 1;
            match self.place {
                Place::Append | Place::Keep => Some(*n),
                Place::Replace => None,
                Place::Clash => inside.then_some(*n),
                Place::Snap if inside => Some(*n),
                Place::Snap => {
                    let near = (1..=6u16).flat_map(|d| [n.key.saturating_sub(d), n.key + d]).find(|k| slot.classes() >> (k % 12) & 1 == 1);
                    Some(Note { key: near.unwrap_or(n.key), ..*n })
                }
            }
        }).collect();
        (kept, new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PPQ: u32 = 96;

    fn names(s: &Settings) -> Vec<String> {
        s.slots.iter().map(Slot::name).collect()
    }

    fn typed(text: &str) -> Settings {
        let mut s = Settings::default();
        s.typed(&crate::chord_tool::parse(text).unwrap());
        s
    }

    #[test]
    fn a_cautious_progression_stays_in_the_key_and_starts_at_home() {
        for seed in 0..200 {
            let mut s = Settings { adventure: 0, seed, count: 8, ..Settings::default() }.fresh();
            assert_eq!(s.slots[0].root, 0, "seed {seed}");
            assert!(s.slots.iter().all(|c| c.classes() & !0b1010_1011_0101 == 0), "{:?}", names(&s));
            assert!(s.slots.windows(2).all(|w| w[0].root != w[1].root), "{:?}", names(&s));
            let before = names(&s);
            s.seed = seed;
            assert_eq!(names(&s.clone().fresh()), before, "the same seed, the same music");
        }
    }

    #[test]
    fn adventure_and_other_keys_widen_the_choice() {
        let kinds = |adventure, borrowed| {
            let mut seen = std::collections::HashSet::new();
            for seed in 0..100 {
                seen.extend(names(&Settings { adventure, borrowed, seed, ..Settings::default() }.fresh()));
            }
            seen.len()
        };
        let (plain, bold, outside) = (kinds(0, 0), kinds(100, 0), kinds(0, 60));
        assert!(plain < bold && plain < outside, "{plain} {bold} {outside}");
    }

    #[test]
    fn locked_chords_stay_and_rework_changes_some() {
        let mut s = typed("C G Am F Dm G C F");
        s.act(Do::Lock(2));
        for _ in 0..30 {
            s.act(Do::Rework);
            assert_eq!(s.slots[2].name(), "Am");
            s.act(Do::Generate);
            assert_eq!(s.slots[2].name(), "Am");
        }
        s.act(Do::StartOver);
        assert!(s.slots.len() == 4 && s.slots.iter().all(|c| !c.locked));
    }

    #[test]
    fn a_chord_is_changed_by_hand() {
        let mut s = typed("C Am F G");
        s.act(Do::Pick(1));
        s.act(Do::Invert(true));
        assert_eq!(s.slots[1].name(), "Am/C");
        s.act(Do::Passing);
        assert_eq!(names(&s), ["C", "Am/C", "C7", "F", "G"], "the dominant of the next chord");
        assert_eq!(s.spans(PPQ), [(0, 384), (384, 192), (576, 192), (768, 384), (1152, 384)]);
        s.act(Do::Pick(2));
        s.act(Do::Remove);
        s.act(Do::Pick(0));
        let mut seen = std::collections::HashSet::new();
        for _ in 0..11 {
            seen.insert(s.slots[0].name());
            s.act(Do::Other(true));
        }
        assert!(seen.len() >= 11, "{seen:?}");
        // The key moves every chord.
        let mut s = typed("C G/B Am F");
        s.act(Do::Step(Field::Root, true));
        assert_eq!(names(&s), ["C#", "G#/C", "A#m", "F#"]);
    }

    #[test]
    fn chords_are_read_back_from_their_notes() {
        for (text, root, minor) in [("C G Am F", 0, false), ("Dm Gm A7 Dm", 2, true), ("Fmaj7 Em7 Dm7 Cmaj7", 0, false)] {
            let mut s = typed(text);
            s.voicing = Voicing::Open;
            let notes = s.notes(0, 0, PPQ);
            let mut read = Settings::default();
            assert!(read.analyze(&notes, PPQ));
            assert_eq!(names(&read), names(&s), "{text}");
            assert_eq!((read.root, read.minor), (root, minor), "{text}");
        }
        assert!(!Settings::default().analyze(&[], PPQ));
    }

    #[test]
    fn smooth_voicing_moves_less_than_blocks() {
        let far = |v| {
            let mut s = typed("C G Am F");
            (s.voicing, s.bass) = (v, Bass::Off);
            let notes = s.notes(0, 0, PPQ);
            let tops: Vec<i32> = (0..4).map(|i| notes.iter().filter(|n| n.position == i * 384).map(|n| i32::from(n.key)).max().unwrap()).collect();
            tops.windows(2).map(|w| (w[0] - w[1]).abs()).sum::<i32>()
        };
        assert!(far(Voicing::Smooth) * 2 < far(Voicing::Block), "{} {}", far(Voicing::Smooth), far(Voicing::Block));
    }

    #[test]
    fn every_way_of_playing_stays_inside_its_chord() {
        for &beat in Beat::ALL {
            for &play in Play::ALL {
                for &bass in Bass::ALL {
                    for &voicing in Voicing::ALL {
                        for length in [1, 3, 4] {
                            let mut s = typed("C G7 _ F");
                            (s.beat, s.play, s.bass, s.voicing, s.length) = (beat, play, bass, voicing, length);
                            let span = u32::from(length) * PPQ;
                            let notes = s.notes(3, 1000, PPQ);
                            assert!(!notes.is_empty());
                            for n in &notes {
                                let i = (n.position - 1000) / span;
                                assert!(i != 2 && i < 4 && n.length > 0 && n.channel == 3);
                                assert!(n.position + n.length <= 1000 + (i + 1) * span, "{beat:?} {play:?} {bass:?} {length}: {n:?}");
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn notes_already_there_are_treated_as_asked() {
        let mut s = typed("C G");
        let note = |position, key| Note { key, length: 96, ..Note::step(0, position) };
        let there = [note(0, 64), note(96, 61), note(384, 62), note(900, 61)];
        let keys = |s: &Settings| s.arrange(&there, 0, 0, PPQ).0.iter().map(|n| n.key).collect::<Vec<_>>();
        for (place, want) in [(Place::Keep, vec![64, 61, 62, 61]), (Place::Replace, vec![61]), (Place::Clash, vec![64, 62, 61]), (Place::Snap, vec![64, 60, 62, 61])] {
            s.place = place;
            assert_eq!(keys(&s), want, "{place:?}");
        }
    }
}
