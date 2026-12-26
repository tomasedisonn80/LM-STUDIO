// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The starter library's demo projects and project templates, written as code: which channels, which notes, where the
//! patterns lie. The music is Lemon Studio's own and dedicated to the public domain (CC0 1.0), as the sounds are.

use std::path::Path;

use os_model::{Channel, Clip, ClipSource, MixerTrack, Note, Pattern, Project, ProjectInfo, Rgb};

pub struct Demo {
    pub name: &'static str,
    pub make: fn(&Path) -> Project,
}

pub struct Template {
    /// The template folder's category.
    pub category: &'static str,
    pub name: &'static str,
    pub make: fn(&Path) -> Project,
}

pub const DEMOS: &[Demo] = &[
    Demo { name: "Sunrise Avenue (House)", make: sunrise_avenue },
    Demo { name: "Paper Lanterns (Lo-Fi)", make: paper_lanterns },
    Demo { name: "Concrete Halo (Trap)", make: concrete_halo },
    Demo { name: "Neon Coastline (Synthwave)", make: neon_coastline },
    Demo { name: "Glass Runner (Drum and Bass)", make: glass_runner },
    Demo { name: "Winter Window (Piano and Strings)", make: winter_window },
];

pub const TEMPLATES: &[Template] = &[
    Template { category: "Genres", name: "House", make: |l| template(l, 124.0, HOUSE) },
    Template { category: "Genres", name: "Techno", make: |l| template(l, 134.0, TECHNO) },
    Template { category: "Genres", name: "Trap", make: |l| template(l, 142.0, TRAP) },
    Template { category: "Genres", name: "Lo-Fi", make: |l| template(l, 82.0, LOFI) },
    Template { category: "Genres", name: "Drum and Bass", make: |l| template(l, 174.0, DNB) },
    Template { category: "Genres", name: "Synthwave", make: |l| template(l, 104.0, SYNTHWAVE) },
    Template { category: "Bands", name: "Rock Band", make: |l| template(l, 118.0, ROCK) },
    Template { category: "Bands", name: "Acoustic Trio", make: |l| template(l, 96.0, ACOUSTIC) },
    Template { category: "Scoring", name: "Piano and Strings", make: |l| template(l, 80.0, SCORE) },
    Template { category: "Beginner", name: "Drums, Bass and Keys", make: |l| template(l, 120.0, BASIC) },
];

const PPQ: u16 = 96;
/// Ticks of a sixteenth and of a 4/4 bar.
const STEP: u32 = PPQ as u32 / 4;
const BAR: u32 = STEP * 16;
/// The tracks a new project has: the master, sixteen inserts and the hidden last one.
const TRACKS: u16 = 18;

const RED: Rgb = Rgb { r: 0xd0, g: 0x5a, b: 0x5a };
const ORANGE: Rgb = Rgb { r: 0xd0, g: 0x8c, b: 0x4a };
const GREEN: Rgb = Rgb { r: 0x6a, g: 0xb0, b: 0x6a };
const BLUE: Rgb = Rgb { r: 0x5a, g: 0x8c, b: 0xc8 };
const VIOLET: Rgb = Rgb { r: 0x96, g: 0x78, b: 0xc8 };

/// What a channel plays.
#[derive(Clone, Copy)]
enum Sound {
    /// A drum sound of the library.
    Shot(&'static str),
    /// One of its instruments.
    Font(&'static str),
    Kit(&'static str),
    /// A factory preset: "Kumquat/Pads/Halo".
    Preset(&'static str),
}
use Sound::{Font, Kit, Preset, Shot};

/// A channel on its own mixer insert: name, sound, the insert's level (0.8 = 0 dB), pan, effects by the names a project
/// file has for them, colour.
type Part = (&'static str, Sound, f64, f64, &'static [&'static str], Rgb);

const REVERB: &str = "Fruity Reeverb 2";
const DELAY: &str = "Fruity Delay 3";
const EQ: &str = "Fruity Parametric EQ 2";
const LIMITER: &str = "Fruity Limiter";
const CHORUS: &str = "Fruity Chorus";
const CLIPPER: &str = "Fruity Soft Clipper";

/// An effect as a new slot of it is saved.
fn slot(file: &str) -> os_model::SlotPlugin {
    use crate::plugins as p;
    let lemon = p::slot_label(file).to_string();
    if lemon == p::LEMON_EQ {
        return p::new_slot(&lemon);
    }
    let state = p::recreation_state_from_fl(&lemon, &[]).and_then(|b| p::fl_from_recreation_state(&lemon, &b)).unwrap_or_default();
    os_model::SlotPlugin { id: os_model::Id::NONE, name: file.into(), state }
}

struct Song {
    project: Project,
    root: std::path::PathBuf,
    /// Ticks an off-beat sixteenth comes late.
    late: u32,
}

impl Song {
    fn new(root: &Path, title: &str, genre: &str, tempo: f64) -> Song {
        let mut mixer: Vec<MixerTrack> = (0..TRACKS).map(MixerTrack::new).collect();
        mixer[usize::from(TRACKS) - 1].routes.clear();
        mixer[0].slots[0] = Some(slot(LIMITER));
        let mut arrangement = os_flp::project::default_arrangement();
        arrangement.clips.clear();
        let project = Project {
            ppq: PPQ,
            tempo: Some(tempo),
            current_pattern: Some(1),
            mixer,
            arrangements: vec![arrangement],
            play_truncated: true,
            info: ProjectInfo {
                title: Some(title.into()),
                author: Some("Lemon Studio".into()),
                genre: Some(genre.into()),
                comments: Some("From Lemon Studio's starter library. CC0 1.0 (public domain): use it in any way you like.".into()),
                url: None,
            },
            ..Project::default()
        };
        Song { project, root: root.into(), late: 0 }
    }

    /// Adds `part`'s channel; its number.
    fn add(&mut self, part: &Part) -> u16 {
        let &(name, sound, level, pan, effects, color) = part;
        let index = self.project.channels.len() as u16;
        let insert = index + 1;
        assert!(insert < TRACKS - 1, "{name}: no insert left");
        let sampler = || crate::projects::sampler_channel(index, name, insert);
        // An instrument this build leaves out is an empty sampler channel, so that the rest keeps its place.
        let base: Channel = match sound {
            Shot(s) => Channel { sample_path: Some(super::shot_path(&self.root, s).to_string_lossy().into_owned()), ..sampler() },
            Font(f) => super::instrument_channel(&self.root, f).unwrap_or_else(sampler),
            Kit(k) => super::kit_channel(&self.root, k).unwrap_or_else(sampler),
            // The presets are set about 5 dB below the library's sounds: full channel level evens that.
            Preset(p) => super::preset_channel(name, p).map(|c| Channel { volume: 1.0, ..c }).unwrap_or_else(sampler),
        };
        self.project.channels.push(Channel { index, name: Some(name.into()), mixer_track: insert, color: Some(color), ..base });
        let track = &mut self.project.mixer[usize::from(insert)];
        (track.name, track.color, track.volume, track.pan) = (Some(name.into()), Some(color), Some(level), Some(pan));
        for (k, e) in effects.iter().enumerate() {
            track.slots[k] = Some(slot(e));
        }
        index
    }

    fn all<const N: usize>(&mut self, parts: &[Part; N]) -> [u16; N] {
        std::array::from_fn(|i| self.add(&parts[i]))
    }

    /// Adds a pattern of `bars` bars; its number.
    fn pattern(&mut self, name: &str, color: Rgb, bars: u32, mut notes: Vec<Note>) -> u16 {
        for n in &mut notes {
            if n.position % (2 * STEP) == STEP {
                n.position += self.late;
            }
        }
        notes.sort_by_key(|n| (n.position, n.channel, n.key));
        if let Some(n) = notes.iter().find(|n| n.position >= bars * BAR) {
            panic!("{name}: a note at tick {} of {bars} bars", n.position);
        }
        let number = self.project.patterns.len() as u16 + 1;
        self.project.patterns.push(Pattern { number, name: Some(name.into()), color: Some(color), notes, length: Some(bars * BAR), ..Pattern::default() });
        number
    }

    /// Places `pattern` on playlist track `track` (from 1) over bars `from..to` (from 1, `to` not included), repeated.
    fn place(&mut self, pattern: u16, track: u16, from: u32, to: u32) {
        let p = &self.project.patterns[usize::from(pattern) - 1];
        let length = p.length.unwrap_or(BAR);
        let (name, color) = (p.name.clone(), p.color);
        let arrangement = &mut self.project.arrangements[0];
        let lane = &mut arrangement.tracks[usize::from(track) - 1];
        if lane.name.is_none() {
            (lane.name, lane.color) = (name, color);
        }
        let (mut at, end) = ((from - 1) * BAR, (to - 1) * BAR);
        while at < end {
            arrangement.clips.push(Clip::new(at, length.min(end - at), track - 1, ClipSource::Pattern(pattern)));
            at += length;
        }
    }

    fn song(mut self) -> Project {
        self.project.arrangements[0].clips.sort_by_key(|c| (c.position, c.track));
        self.project.song_mode = Some(true);
        self.finish()
    }

    fn finish(mut self) -> Project {
        if self.project.patterns.is_empty() {
            self.pattern("Pattern 1", BLUE, 1, Vec::new());
            self.project.patterns[0].length = None;
        }
        self.project
    }
}

/// Step notes: `x` plays, `X` louder, `o` softer, `.` rests; spaces are for the eye.
fn steps(channel: u16, line: &str) -> Vec<Note> {
    drum(channel, 60, line)
}

/// [`steps`] on key `key` (a pad of a drum kit).
fn drum(channel: u16, key: u16, line: &str) -> Vec<Note> {
    line.chars()
        .filter(|c| !c.is_whitespace())
        .enumerate()
        .filter_map(|(i, c)| {
            let velocity = match c {
                'X' => 116,
                'x' => 96,
                'o' => 62,
                _ => return None,
            };
            Some(Note { key, velocity, ..Note::step(channel, i as u32 * STEP) })
        })
        .collect()
}

/// The key of a note's name: C5 is 60, as the piano roll shows it.
fn key(name: &str) -> u16 {
    let (letter, rest) = name.split_at(1);
    let base = match letter {
        "C" => 0,
        "D" => 2,
        "E" => 4,
        "F" => 5,
        "G" => 7,
        "A" => 9,
        "B" => 11,
        _ => panic!("note {name}"),
    };
    let (sharp, octave) = match rest.as_bytes()[0] {
        b'#' => (1, &rest[1..]),
        b'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    (octave.parse::<i32>().unwrap_or_else(|_| panic!("note {name}")) * 12 + base + sharp) as u16
}

/// A line of notes: `C5/4` a note of four sixteenths, `C4+E4+G4/8` a chord, `r/2` a rest; `!` after the length plays
/// louder, `?` softer.
fn line(channel: u16, velocity: u8, text: &str) -> Vec<Note> {
    let mut at = 0;
    let mut out = Vec::new();
    for word in text.split_whitespace().filter(|w| *w != "|") {
        let (notes, length) = word.split_once('/').unwrap_or_else(|| panic!("{word}"));
        let velocity = match length.chars().last() {
            Some('!') => velocity + 18,
            Some('?') => velocity - 24,
            _ => velocity,
        };
        let length: u32 = length.trim_end_matches(['!', '?']).parse().unwrap_or_else(|_| panic!("{word}"));
        if notes != "r" {
            for n in notes.split('+') {
                // A hair short of its end, so that a repeated note speaks again.
                out.push(Note { key: key(n), velocity, length: length * STEP - 2, flags: 0x4000, ..Note::step(channel, at * STEP) });
            }
        }
        at += length;
    }
    out
}

/// The same notes `by` keys higher.
fn up(notes: Vec<Note>, by: i32) -> Vec<Note> {
    notes.into_iter().map(|n| Note { key: (i32::from(n.key) + by) as u16, ..n }).collect()
}

/// An 808 line in the pitches it sounds at: the sample's own pitch is F2, played by key 60.
fn sub(channel: u16, velocity: u8, text: &str) -> Vec<Note> {
    up(line(channel, velocity, text), 60 - i32::from(key("F2")))
}

fn sunrise_avenue(root: &Path) -> Project {
    let mut s = Song::new(root, "Sunrise Avenue", "House", 124.0);
    let [kick, clap, hat, open, shaker, bass, keys, stab, pad, lead, fx] = s.all(&[
        ("Kick", Shot("Kick House"), 0.80, 0.0, &[], RED),
        ("Clap", Shot("Clap House"), 0.66, 0.0, &[REVERB], RED),
        ("Hat", Shot("Hat House"), 0.52, 0.12, &[], RED),
        ("Open hat", Shot("Open Hat House"), 0.54, -0.08, &[], RED),
        ("Shaker", Shot("Shaker"), 0.46, -0.3, &[], RED),
        ("Bass", Preset("Kumquat/Bass/Round Fingers"), 0.72, 0.0, &[], ORANGE),
        ("Piano", Font("Studio Piano"), 0.60, 0.0, &[EQ, REVERB], BLUE),
        ("Stab", Preset("Kumquat/Synths/Neon Stab"), 0.52, 0.15, &[DELAY], BLUE),
        ("Pad", Preset("Kumquat/Pads/Velvet Strings"), 0.52, 0.0, &[], VIOLET),
        ("Lead", Preset("Kumquat/Plucks/Festival Pluck"), 0.58, 0.0, &[DELAY], GREEN),
        ("Effects", Shot("Riser 2 Bars"), 0.50, 0.0, &[], VIOLET),
    ]);
    let kicks = s.pattern("Kick", RED, 1, steps(kick, "X... X... X... X..."));
    let tops = s.pattern(
        "Tops",
        RED,
        2,
        [steps(clap, ".... x... .... x... .... x... .... x..o"), steps(open, "..x. ..x. ..x. ..x. ..x. ..x. ..x. ..x."), steps(hat, "o.ox o.ox o.ox o.ox o.ox o.ox o.ox ooxx"), steps(shaker, "xoxo xoxo xoxo xoxo xoxo xoxo xoxo xoxo")].concat(),
    );
    // F minor: Fm9, Dbmaj7, Ab, Eb.
    let chords = "r/2 F4+Ab4+C5+Eb5/3 r/3 F4+Ab4+C5+Eb5/2! r/2 F4+Ab4+C5/2 r/2 | r/2 F4+Ab4+C5+Db5/3 r/3 F4+Ab4+C5+Db5/2! r/2 F4+Ab4+Db5/2 r/2 \
                  | r/2 Eb4+Ab4+C5/3 r/3 Eb4+Ab4+C5/2! r/2 Eb4+Ab4+C5/2 r/2 | r/2 Eb4+G4+Bb4/3 r/3 Eb4+G4+Bb4+Db5/2! r/2 Eb4+G4+Bb4/2 r/2";
    let piano = s.pattern("Piano", BLUE, 4, line(keys, 88, chords));
    let stabs = s.pattern("Stab", BLUE, 4, up(line(stab, 74, "r/6 F4+C5/1 r/9 | r/6 F4+Db5/1 r/9 | r/6 Eb4+C5/1 r/9 | r/6 Eb4+Bb4/1 r/3 Eb4+Bb4/1 r/5"), 12));
    let low = s.pattern(
        "Bass",
        ORANGE,
        4,
        line(bass, 98, "r/2 F2/2 r/2 F2/2 F3/1 r/1 F2/2 r/2 Ab2/2 | r/2 Db2/2 r/2 Db2/2 Db3/1 r/1 Db2/2 r/2 C2/2 | r/2 Ab2/2 r/2 Ab2/2 Ab3/1 r/1 Ab2/2 r/2 G2/2 | r/2 Eb2/2 r/2 Eb2/2 Eb3/1 r/1 Eb2/2 E2/2 Eb2/2"),
    );
    let pads = s.pattern("Pad", VIOLET, 4, line(pad, 70, "F3+C4+Ab4+Eb5/16 Db3+Ab3+F4+C5/16 Ab3+Eb4+C5/16 Eb3+Bb3+G4+Db5/16"));
    let hook = s.pattern("Lead", GREEN, 4, line(lead, 92, "C6/3 Ab5/3 F5/2 r/2 Ab5/2 Bb5/2 C6/2 | Db6/3 C6/3 Ab5/2 r/2 F5/2 Ab5/2 F5/2 | Eb6/3 C6/3 Ab5/2 r/2 C6/2 Eb6/2 C6/2 | Bb5/3 G5/3 Eb5/2 r/2 G5/2 Bb5/2 G5/2"));
    let rise = s.pattern("Riser", VIOLET, 2, line(fx, 90, "C5/32"));
    s.place(kicks, 1, 1, 17);
    s.place(kicks, 1, 21, 37);
    s.place(tops, 2, 5, 16);
    s.place(tops, 2, 21, 37);
    s.place(low, 3, 9, 17);
    s.place(low, 3, 21, 37);
    s.place(piano, 4, 1, 37);
    s.place(stabs, 5, 13, 17);
    s.place(stabs, 5, 21, 37);
    s.place(pads, 6, 9, 41);
    s.place(hook, 7, 21, 37);
    s.place(rise, 8, 7, 9);
    s.place(rise, 8, 19, 21);
    s.song()
}

fn paper_lanterns(root: &Path) -> Project {
    let mut s = Song::new(root, "Paper Lanterns", "Lo-fi hip hop", 82.0);
    s.late = 6;
    let [drums, bass, keys, bells, pad, air] = s.all(&[
        ("Drums", Kit("Lo-Fi Kit"), 0.68, 0.0, &[EQ], RED),
        ("Upright", Font("Upright Bass"), 0.76, 0.0, &[], ORANGE),
        ("Tines", Font("Tine Electric Piano"), 0.72, 0.0, &[CHORUS, REVERB], BLUE),
        ("Vibes", Font("Vibraphone"), 0.58, 0.25, &[DELAY, REVERB], GREEN),
        ("Pad", Preset("Kumquat/Pads/Tape Clouds"), 0.48, 0.0, &[], VIOLET),
        ("Shaker", Shot("Shaker Long"), 0.40, -0.35, &[], RED),
    ]);
    let beat = s.pattern(
        "Beat",
        RED,
        2,
        [
            drum(drums, 36, "X..o .... ..x. .... X..o ...x ..x. ...."),
            drum(drums, 38, ".... X... .... X..o .... X... .... X..."),
            drum(drums, 42, "x.o. x.o. x.o. x.ox x.o. x.o. x.o. x..."),
            drum(drums, 46, ".... .... .... .... .... .... .... ..o."),
            steps(air, "o.x. o.x. o.x. o.x. o.x. o.x. o.x. o.x."),
        ]
        .concat(),
    );
    // Dm9, G13, Cmaj9, A7b9.
    let chords = s.pattern(
        "Tines",
        BLUE,
        4,
        line(keys, 74, "F4+A4+C5+E5/6 r/4 F4+A4+C5/4? r/2 | F4+B4+E5/6 r/4 F4+A4+B4+E5/4? r/2 | E4+G4+B4+D5/6 r/4 E4+G4+B4/4? r/2 | C#4+G4+Bb4+E5/6 r/4 C#4+G4+Bb4/4? r/2"),
    );
    let low = s.pattern("Upright", ORANGE, 4, line(bass, 92, "D3/6 A2/2 r/2 D3/3 F3/1 E3/2 | G2/6 D3/2 r/2 G2/3 B2/1 D3/2 | C3/6 G2/2 r/2 C3/3 E3/1 D3/2 | A2/6 E3/2 r/2 A2/3 G2/1 C#3/2"));
    let tune = s.pattern("Vibes", GREEN, 4, line(bells, 78, "r/4 A5/2 C6/2 E6/4 D6/2 C6/2 | B5/6 r/2 A5/2 B5/2 D6/4? | r/4 G5/2 B5/2 D6/4 E6/2 D6/2 | C#6/6 r/2 Bb5/2 A5/2 G5/4?"));
    let wash = s.pattern("Pad", VIOLET, 4, line(pad, 66, "D4+F4+C5/16 G3+F4+B4/16 C4+E4+B4/16 A3+G4+C#5/16"));
    s.place(chords, 1, 1, 25);
    s.place(wash, 2, 1, 5);
    s.place(wash, 2, 13, 25);
    s.place(beat, 3, 5, 21);
    s.place(low, 4, 5, 25);
    s.place(tune, 5, 9, 21);
    s.song()
}

fn concrete_halo(root: &Path) -> Project {
    let mut s = Song::new(root, "Concrete Halo", "Trap", 142.0);
    let [kick, snare, clap, hat, open, sub808, bell, pad, choir, fx] = s.all(&[
        ("Kick", Shot("Kick Trap"), 0.78, 0.0, &[], RED),
        ("Snare", Shot("Snare Trap"), 0.70, 0.0, &[REVERB], RED),
        ("Clap", Shot("Clap Trap"), 0.56, 0.0, &[], RED),
        ("Hat", Shot("Hat Trap"), 0.52, 0.1, &[], RED),
        ("Open hat", Shot("Open Hat Trap"), 0.48, -0.15, &[], RED),
        ("808", Shot("808 Warm"), 0.66, 0.0, &[CLIPPER], ORANGE),
        ("Bell", Preset("Kumquat/Bells/Ice Bell"), 0.46, 0.1, &[DELAY], GREEN),
        ("Pad", Preset("Smith/Pads/Silver Choir"), 0.50, 0.0, &[], VIOLET),
        ("Choir", Font("Choir"), 0.58, -0.1, &[REVERB], VIOLET),
        ("Impact", Shot("Impact Deep"), 0.60, 0.0, &[], VIOLET),
    ]);
    let mut roll = steps(hat, "x.x. x.x. x.x. x.x. x.x. x.x. x.x. x...");
    // A roll of thirty-seconds at the end of the second bar.
    roll.extend((0..8u32).map(|i| Note { velocity: 58 + 7 * i as u8, ..Note::step(hat, BAR + 12 * STEP + i * STEP / 2) }).filter(|n| n.position > BAR + 12 * STEP));
    let hats = s.pattern("Hats", RED, 2, [roll, steps(open, ".... .... .... .... .... .... ..x. ....")].concat());
    let beat = s.pattern(
        "Beat",
        RED,
        2,
        [steps(kick, "X... ..x. ..x. .... X..x .... ..x. ...."), steps(snare, ".... .... X... .... .... .... X... ...."), steps(clap, ".... .... x... .... .... .... x... ...o")].concat(),
    );
    // C minor: i, VI, iv, V.
    let low = s.pattern("808", ORANGE, 8, sub(sub808, 104, "C3/14 r/2 | r/6 C3/4 Eb3/6 | Ab2/14 r/2 | r/6 Ab2/4 G2/6 | F2/14 r/2 | r/6 F2/4 Ab2/6 | G2/14 r/2 | r/6 G2/4 B2/6"));
    let tune = s.pattern("Bell", GREEN, 4, line(bell, 88, "G5/4 Eb6/4 D6/4 C6/4 | G5/4 C6/4 B5/2 C6/2 Eb6/4 | F5/4 C6/4 Ab5/4 F5/4 | G5/4 D6/4 B5/4 G5/4"));
    let wash = s.pattern("Pad", VIOLET, 8, line(pad, 74, "C4+Eb4+G4/32 Ab3+C4+Eb4/32 F3+Ab3+C4/32 G3+B3+D4/32"));
    let voices = s.pattern("Choir", VIOLET, 8, line(choir, 80, "G4+C5+Eb5/32 Eb4+Ab4+C5/32 F4+Ab4+C5/32 D4+G4+B4/32"));
    let hit = s.pattern("Impact", VIOLET, 1, line(fx, 100, "C5/16"));
    s.place(tune, 1, 1, 49);
    s.place(wash, 2, 1, 49);
    s.place(hit, 3, 9, 10);
    s.place(hit, 3, 33, 34);
    s.place(beat, 4, 9, 25);
    s.place(beat, 4, 33, 49);
    s.place(hats, 5, 9, 25);
    s.place(hats, 5, 29, 49);
    s.place(low, 6, 9, 25);
    s.place(low, 6, 33, 49);
    s.place(voices, 7, 25, 49);
    s.song()
}

fn neon_coastline(root: &Path) -> Project {
    let mut s = Song::new(root, "Neon Coastline", "Synthwave", 104.0);
    let [drums, tom, bass, arp, poly, lead, strings] = s.all(&[
        ("Drums", Kit("Drum Machine Kit"), 0.78, 0.0, &[EQ], RED),
        ("Snare hall", Shot("Snare Hall"), 0.56, 0.0, &[], RED),
        ("Bass", Preset("Kumquat/Bass/Pump Eighths"), 0.70, 0.0, &[], ORANGE),
        ("Arp", Preset("Kumquat/Synths/Glass Sequence"), 0.54, 0.2, &[DELAY], GREEN),
        ("Poly", Preset("Kumquat/Synths/Seventies Poly"), 0.56, -0.1, &[REVERB], BLUE),
        ("Lead", Preset("Kumquat/Leads/Silver Thread"), 0.60, 0.0, &[], GREEN),
        ("Strings", Preset("Kumquat/Strings/Tape Strings"), 0.50, 0.0, &[], VIOLET),
    ]);
    let beat = s.pattern(
        "Beat",
        RED,
        2,
        [drum(drums, 36, "X... .... X... .... X... ..x. X... ...."), drum(drums, 42, "x.o. x.o. x.o. x.o. x.o. x.o. x.o. x.o."), steps(tom, ".... X... .... X... .... X... .... X...")].concat(),
    );
    let fill = s.pattern("Fill", RED, 1, [drum(drums, 50, "xx.. .... .... ...."), drum(drums, 47, "..xx x... .... ...."), drum(drums, 45, ".... .xxx X... ...."), steps(tom, ".... .... .... X.X.")].concat());
    // A minor: Am, F, C, G, an eighth-note bass.
    let eighths = |n: &str| format!("{n}/2 ").repeat(8);
    let low = s.pattern("Bass", ORANGE, 4, line(bass, 96, &["A2", "F2", "C3", "G2"].map(eighths).concat()));
    let sixteenths = |a: &str, b: &str, c: &str, d: &str| format!("{a}/1 {b}/1 {c}/1 {d}/1 ").repeat(4);
    let run = [sixteenths("A4", "C5", "E5", "A5"), sixteenths("F4", "A4", "C5", "F5"), sixteenths("G4", "C5", "E5", "G5"), sixteenths("G4", "B4", "D5", "G5")].concat();
    let arps = s.pattern("Arp", GREEN, 4, line(arp, 82, &run));
    let chords = s.pattern("Poly", BLUE, 4, line(poly, 80, "A3+E4+A4+C5/16 F3+C4+A4+C5/16 C4+G4+C5+E5/16 G3+D4+B4+D5/16"));
    let tune = s.pattern(
        "Lead",
        GREEN,
        8,
        line(lead, 92, "E6/6 D6/2 C6/4 A5/4 | C6/6 A5/2 F5/8 | G5/4 C6/4 E6/4 G6/4 | D6/12 r/4 | E6/6 D6/2 C6/4 E6/4 | F6/6 E6/2 C6/8 | E6/4 D6/4 C6/4 G5/4 | B5/12 r/4"),
    );
    let bed = s.pattern("Strings", VIOLET, 4, line(strings, 74, "A4+E5/16 A4+F5/16 G4+E5/16 G4+D5/16"));
    s.place(arps, 1, 1, 29);
    s.place(chords, 2, 5, 33);
    s.place(low, 3, 5, 29);
    s.place(beat, 4, 9, 16);
    s.place(fill, 4, 16, 17);
    s.place(beat, 4, 17, 29);
    s.place(tune, 5, 13, 29);
    s.place(bed, 6, 13, 33);
    s.song()
}

fn glass_runner(root: &Path) -> Project {
    let mut s = Song::new(root, "Glass Runner", "Drum and bass", 174.0);
    let [kick, snare, hat, ride, reese, sub_bass, keys, bell, pad, fx] = s.all(&[
        ("Kick", Shot("Kick Break"), 0.78, 0.0, &[], RED),
        ("Snare", Shot("Snare Break"), 0.74, 0.0, &[], RED),
        ("Hat", Shot("Hat Crisp"), 0.50, 0.1, &[], RED),
        ("Ride", Shot("Ride"), 0.44, -0.2, &[], RED),
        ("Reese", Preset("Kumquat/Bass/Reese Shadow"), 0.62, 0.0, &[EQ], ORANGE),
        ("Sub", Preset("Kumquat/Bass/Rubber Sub"), 0.66, 0.0, &[], ORANGE),
        ("Keys", Font("Tine Electric Piano"), 0.62, 0.0, &[DELAY, REVERB], BLUE),
        ("Bell", Preset("Smith/Bells/Frost Bell"), 0.50, 0.2, &[DELAY], GREEN),
        ("Pad", Preset("Kumquat/Pads/Halo"), 0.52, 0.0, &[], VIOLET),
        ("Riser", Shot("Riser 4 Bars"), 0.48, 0.0, &[], VIOLET),
    ]);
    let beat = s.pattern(
        "Beat",
        RED,
        2,
        [
            steps(kick, "X... .... ..x. .... X... .... ..x. ..o."),
            steps(snare, ".... X..o .o.. X... .... X..o .o.. X..o"),
            steps(hat, "x.o. x.o. x.o. x.o. x.o. x.o. x.o. x.oo"),
            steps(ride, "x... x... x... x... x... x... x... x..."),
        ]
        .concat(),
    );
    // E minor: Em9, Cmaj7, Am7, Bm7.
    let low = "E2/6 r/2 E2/2 G2/2 r/2 B2/2 | C2/6 r/2 C2/2 E2/2 r/2 G2/2 | A2/6 r/2 A2/2 G2/2 r/2 E2/2 | B2/6 r/2 B2/2 A2/2 r/2 F#2/2";
    let bass = s.pattern("Bass", ORANGE, 4, [up(line(reese, 92, low), 12), line(sub_bass, 100, low)].concat());
    let chords = s.pattern("Keys", BLUE, 4, line(keys, 76, "G4+B4+D5+F#5/10 G4+B4+D5/6? | G4+B4+E5/10 G4+B4+E5/6? | G4+C5+E5/10 G4+A4+C5/6? | F#4+A4+D5/10 F#4+A4+D5/6?"));
    let tune = s.pattern("Bell", GREEN, 4, line(bell, 84, "B5/6 F#6/6 E6/4 | r/4 D6/4 B5/8 | E6/6 G6/6 E6/4 | r/4 D6/4 F#5/8"));
    let wash = s.pattern("Pad", VIOLET, 4, line(pad, 74, "E4+B4+G5/16 C4+G4+E5/16 A3+E4+C5/16 B3+F#4+D5/16"));
    let rise = s.pattern("Riser", VIOLET, 4, line(fx, 92, "C5/64"));
    s.place(chords, 1, 1, 57);
    s.place(wash, 2, 1, 61);
    s.place(tune, 3, 9, 17);
    s.place(tune, 3, 25, 57);
    s.place(rise, 4, 13, 17);
    s.place(rise, 4, 37, 41);
    s.place(beat, 5, 17, 33);
    s.place(beat, 5, 41, 57);
    s.place(bass, 6, 17, 33);
    s.place(bass, 6, 41, 57);
    s.song()
}

fn winter_window(root: &Path) -> Project {
    let mut s = Song::new(root, "Winter Window", "Cinematic", 72.0);
    let [piano, left, strings, low, choir, chime] = s.all(&[
        ("Piano right", Font("Felt Piano"), 0.76, 0.08, &[REVERB], BLUE),
        ("Piano left", Font("Felt Piano"), 0.70, -0.08, &[REVERB], BLUE),
        ("Strings", Font("String Ensemble"), 0.62, 0.0, &[REVERB], VIOLET),
        ("Low strings", Font("String Ensemble"), 0.62, 0.0, &[], VIOLET),
        ("Choir", Font("Choir"), 0.54, 0.0, &[REVERB], VIOLET),
        ("Music box", Font("Music Box"), 0.52, 0.2, &[DELAY, REVERB], GREEN),
    ]);
    // D major: D, Bm, G, A.
    let arpeggio = "D3/2 A3/2 D4/2 F#4/2 A4/2 F#4/2 D4/2 A3/2 | B2/2 F#3/2 B3/2 D4/2 F#4/2 D4/2 B3/2 F#3/2 | G2/2 D3/2 G3/2 B3/2 D4/2 B3/2 G3/2 D3/2 | A2/2 E3/2 A3/2 C#4/2 E4/2 C#4/2 A3/2 E3/2";
    let hands = s.pattern("Piano left", BLUE, 4, line(left, 62, arpeggio));
    let tune = s.pattern(
        "Piano right",
        BLUE,
        8,
        line(piano, 80, "F#5/8 A5/4 D6/4 | C#6/8 B5/8 | B5/6 A5/2 G5/4 D5/4 | E5/12 r/4 | F#5/8 A5/4 F#6/4 | E6/6 D6/2 B5/8 | D6/6 C#6/2 B5/4 G5/4 | A5/14 r/2"),
    );
    let bed = s.pattern("Strings", VIOLET, 4, line(strings, 72, "F#4+A4+D5/16 F#4+B4+D5/16 G4+B4+D5/16 E4+A4+C#5/16"));
    let bass = s.pattern("Low strings", VIOLET, 4, line(low, 76, "D3/16 B2/16 G2/16 A2/16"));
    let voices = s.pattern("Choir", VIOLET, 4, line(choir, 70, "A4+D5+F#5/16 B4+D5+F#5/16 B4+D5+G5/16 A4+C#5+E5/16"));
    let box_tune = s.pattern("Music box", GREEN, 4, line(chime, 72, "D6/4 F#6/4 A6/8 | B6/4 F#6/4 D6/8 | G6/4 D6/4 B5/8 | A5/4 C#6/4 E6/8"));
    let end = s.pattern("End", BLUE, 2, [line(piano, 70, "D5+F#5+A5/32"), line(left, 60, "D3+A3/32"), line(strings, 60, "F#4+A4+D5/24"), line(low, 60, "D3/24")].concat());
    s.place(hands, 1, 1, 21);
    s.place(tune, 2, 5, 21);
    s.place(bed, 3, 9, 21);
    s.place(bass, 4, 9, 21);
    s.place(voices, 5, 13, 21);
    s.place(box_tune, 6, 1, 5);
    s.place(box_tune, 6, 17, 21);
    s.place(end, 7, 21, 23);
    s.song()
}

fn template(root: &Path, tempo: f64, parts: &[Part]) -> Project {
    let mut s = Song::new(root, "", "", tempo);
    s.project.info = ProjectInfo::default();
    for p in parts {
        s.add(p);
    }
    s.finish()
}

const HOUSE: &[Part] = &[
    ("Kick", Shot("Kick House"), 0.80, 0.0, &[EQ], RED),
    ("Clap", Shot("Clap House"), 0.68, 0.0, &[REVERB], RED),
    ("Hat", Shot("Hat House"), 0.56, 0.0, &[], RED),
    ("Open hat", Shot("Open Hat House"), 0.56, 0.0, &[], RED),
    ("Shaker", Shot("Shaker"), 0.50, 0.0, &[], RED),
    ("Bass", Preset("Kumquat/Bass/Round Fingers"), 0.72, 0.0, &[EQ], ORANGE),
    ("Piano", Font("Studio Piano"), 0.70, 0.0, &[EQ, REVERB], BLUE),
    ("Stab", Preset("Kumquat/Synths/Neon Stab"), 0.60, 0.0, &[DELAY], BLUE),
    ("Pad", Preset("Kumquat/Pads/Velvet Strings"), 0.56, 0.0, &[], VIOLET),
    ("Lead", Preset("Kumquat/Plucks/Festival Pluck"), 0.62, 0.0, &[DELAY], GREEN),
];
const TECHNO: &[Part] = &[
    ("Kick", Shot("Kick Techno"), 0.80, 0.0, &[EQ], RED),
    ("Rumble", Shot("Kick Warehouse"), 0.60, 0.0, &[REVERB], RED),
    ("Clap", Shot("Clap Dark"), 0.64, 0.0, &[REVERB], RED),
    ("Hat", Shot("Hat Techno"), 0.56, 0.0, &[], RED),
    ("Open hat", Shot("Open Hat Techno"), 0.56, 0.0, &[], RED),
    ("Ride", Shot("Ride Dark"), 0.50, 0.0, &[], RED),
    ("Bass", Preset("Kumquat/Bass/Acid Drop"), 0.66, 0.0, &[DELAY], ORANGE),
    ("Sequence", Preset("Kumquat/Synths/Data Stream"), 0.58, 0.0, &[DELAY], BLUE),
    ("Pad", Preset("Kumquat/Pads/Deep Space Hum"), 0.54, 0.0, &[], VIOLET),
];
const TRAP: &[Part] = &[
    ("Kick", Shot("Kick Trap"), 0.80, 0.0, &[], RED),
    ("Snare", Shot("Snare Trap"), 0.70, 0.0, &[REVERB], RED),
    ("Clap", Shot("Clap Trap"), 0.62, 0.0, &[], RED),
    ("Hat", Shot("Hat Trap"), 0.56, 0.0, &[], RED),
    ("Open hat", Shot("Open Hat Trap"), 0.54, 0.0, &[], RED),
    ("808", Shot("808 Warm"), 0.74, 0.0, &[CLIPPER], ORANGE),
    ("Bell", Preset("Kumquat/Bells/Ice Bell"), 0.62, 0.0, &[DELAY], GREEN),
    ("Keys", Font("Felt Piano"), 0.68, 0.0, &[REVERB], BLUE),
    ("Pad", Preset("Smith/Pads/Silver Choir"), 0.54, 0.0, &[], VIOLET),
];
const LOFI: &[Part] = &[
    ("Drums", Kit("Lo-Fi Kit"), 0.78, 0.0, &[EQ], RED),
    ("Shaker", Shot("Shaker Long"), 0.46, 0.0, &[], RED),
    ("Upright", Font("Upright Bass"), 0.76, 0.0, &[], ORANGE),
    ("Tines", Font("Tine Electric Piano"), 0.72, 0.0, &[CHORUS, REVERB], BLUE),
    ("Guitar", Font("Nylon Guitar"), 0.68, 0.0, &[REVERB], BLUE),
    ("Vibes", Font("Vibraphone"), 0.62, 0.0, &[DELAY], GREEN),
    ("Pad", Preset("Kumquat/Pads/Tape Clouds"), 0.52, 0.0, &[], VIOLET),
];
const DNB: &[Part] = &[
    ("Kick", Shot("Kick Break"), 0.78, 0.0, &[], RED),
    ("Snare", Shot("Snare Break"), 0.74, 0.0, &[], RED),
    ("Hat", Shot("Hat Crisp"), 0.54, 0.0, &[], RED),
    ("Ride", Shot("Ride"), 0.48, 0.0, &[], RED),
    ("Reese", Preset("Kumquat/Bass/Reese Shadow"), 0.66, 0.0, &[EQ], ORANGE),
    ("Sub", Preset("Kumquat/Bass/Rubber Sub"), 0.68, 0.0, &[], ORANGE),
    ("Keys", Font("Tine Electric Piano"), 0.66, 0.0, &[DELAY, REVERB], BLUE),
    ("Pad", Preset("Kumquat/Pads/Halo"), 0.54, 0.0, &[], VIOLET),
];
const SYNTHWAVE: &[Part] = &[
    ("Drums", Kit("Drum Machine Kit"), 0.78, 0.0, &[EQ], RED),
    ("Snare hall", Shot("Snare Hall"), 0.60, 0.0, &[], RED),
    ("Bass", Preset("Kumquat/Bass/Pump Eighths"), 0.70, 0.0, &[], ORANGE),
    ("Arp", Preset("Kumquat/Synths/Glass Sequence"), 0.58, 0.0, &[DELAY], GREEN),
    ("Poly", Preset("Kumquat/Synths/Seventies Poly"), 0.60, 0.0, &[REVERB], BLUE),
    ("Lead", Preset("Kumquat/Leads/Silver Thread"), 0.62, 0.0, &[], GREEN),
    ("Strings", Preset("Kumquat/Strings/Tape Strings"), 0.54, 0.0, &[], VIOLET),
];
const ROCK: &[Part] = &[
    ("Drums", Kit("Studio Kit"), 0.80, 0.0, &[EQ, REVERB], RED),
    ("Bass", Font("Pick Bass"), 0.74, 0.0, &[EQ], ORANGE),
    ("Guitar left", Font("Steel Guitar"), 0.68, -0.6, &[EQ], BLUE),
    ("Guitar right", Font("Steel Guitar"), 0.68, 0.6, &[EQ], BLUE),
    ("Organ", Font("Drawbar Organ"), 0.58, 0.0, &[], BLUE),
    ("Lead", Preset("Kumquat/Leads/Soft Reed"), 0.62, 0.0, &[DELAY], GREEN),
];
const ACOUSTIC: &[Part] = &[
    ("Percussion", Kit("World Percussion Kit"), 0.74, 0.0, &[REVERB], RED),
    ("Upright", Font("Upright Bass"), 0.76, 0.0, &[], ORANGE),
    ("Nylon guitar", Font("Nylon Guitar"), 0.74, -0.2, &[REVERB], BLUE),
    ("Piano", Font("Studio Piano"), 0.70, 0.2, &[EQ, REVERB], BLUE),
];
const SCORE: &[Part] = &[
    ("Piano", Font("Felt Piano"), 0.76, 0.0, &[REVERB], BLUE),
    ("High strings", Font("String Ensemble"), 0.66, -0.15, &[REVERB], VIOLET),
    ("Low strings", Font("String Ensemble"), 0.66, 0.15, &[REVERB], VIOLET),
    ("Choir", Font("Choir"), 0.60, 0.0, &[REVERB], VIOLET),
    ("Marimba", Font("Marimba"), 0.62, 0.2, &[REVERB], GREEN),
    ("Music box", Font("Music Box"), 0.58, -0.2, &[REVERB], GREEN),
    ("Taiko", Shot("Tom Taiko"), 0.74, 0.0, &[REVERB], RED),
];
const BASIC: &[Part] = &[
    ("Drums", Kit("Studio Kit"), 0.80, 0.0, &[], RED),
    ("Bass", Font("Finger Bass"), 0.76, 0.0, &[], ORANGE),
    ("Keys", Font("Studio Piano"), 0.72, 0.0, &[REVERB], BLUE),
];
