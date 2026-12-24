// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The loops: patterns played on the library's own drums and simple synth voices, whole bars long, their tails carried
//! round to the start so they repeat without a gap.

use crate::drums;
use crate::dsp::*;

/// One line of a drum loop: the sound, its level (dB), pan, and a step per character: `x` a hit, `X` an accent, `o` a
/// soft one, `.` none. A pattern shorter than the loop repeats.
type Line = (&'static str, f32, f32, &'static str);

pub struct Loop {
    pub folder: &'static str,
    pub name: &'static str,
    pub bpm: u32,
    pub bars: u32,
    /// How late every second sixteenth is, 0 straight to 1 a triplet feel.
    swing: f32,
    /// The key of a pitched loop, as in "Am".
    pub key: Option<&'static str>,
    part: Part,
}

enum Part {
    Drums(&'static [Line]),
    /// A voice, and its notes: a key, a step (sixteenths) and a length.
    Notes(Voice, &'static [(u8, u8, u8)]),
}

#[derive(Clone, Copy, PartialEq)]
enum Voice {
    Sub,
    Acid,
    Reese,
    Pluck,
    Chord,
    Keys,
    Arp,
}

const fn d(folder: &'static str, name: &'static str, bpm: u32, swing: f32, lines: &'static [Line]) -> Loop {
    Loop { folder, name, bpm, bars: 2, swing, key: None, part: Part::Drums(lines) }
}

const fn m(folder: &'static str, name: &'static str, bpm: u32, key: &'static str, voice: Voice, notes: &'static [(u8, u8, u8)]) -> Loop {
    Loop { folder, name, bpm, bars: 2, swing: 0.0, key: Some(key), part: Part::Notes(voice, notes) }
}

const DRUMS: &str = "Drum Loops";
const TOPS: &str = "Top Loops";
const PERC: &str = "Percussion Loops";
const BASS: &str = "Bass Loops";
const TUNE: &str = "Melodic Loops";

pub const LOOPS: &[Loop] = &[
    d(DRUMS, "House Classic", 124, 0.1, &[
        ("Kick House", 0.0, 0.0, "x...x...x...x..."),
        ("Clap House", -4.0, 0.0, "....x.......x..."),
        ("Hat House", -10.0, 0.15, "x.o.x.o.x.o.x.oo"),
        ("Open Hat House", -8.0, -0.1, "..x...x...x...x."),
    ]),
    d(DRUMS, "House Deep", 120, 0.35, &[
        ("Kick Deep House", 0.0, 0.0, "x...x...x...x...x...x...x...x..o"),
        ("Rim Click", -6.0, 0.2, "...x..x....x..x."),
        ("Clap Dark", -7.0, 0.0, "....x.......x..."),
        ("Shaker", -12.0, -0.25, "xoxoxoxoxoxoxoxo"),
        ("Open Hat Soft", -10.0, 0.1, "..x...x...x...x."),
    ]),
    d(DRUMS, "House Garage", 130, 0.6, &[
        ("Kick Garage", 0.0, 0.0, "x.........x.....x......x..x....."),
        ("Snare House", -5.0, 0.0, "....x.......x..."),
        ("Hat Tight", -9.0, 0.2, "..xx..x..xx...xo"),
        ("Open Hat Short", -10.0, -0.15, "..........x..... "),
        ("Rim Click", -10.0, -0.3, ".......x.....o.."),
    ]),
    d(DRUMS, "Techno Drive", 132, 0.0, &[
        ("Kick Techno", 0.0, 0.0, "x...x...x...x..."),
        ("Hat Techno", -10.0, 0.1, "oxxooxxooxxooxxo"),
        ("Open Hat Techno", -7.0, 0.0, "..x...x...x...x."),
        ("Clap Tight", -6.0, 0.0, "....x.......x..."),
        ("Tom Machine Low", -8.0, -0.2, "......x..x......"),
    ]),
    d(DRUMS, "Techno Warehouse", 138, 0.0, &[
        ("Kick Warehouse", 0.0, 0.0, "x...x...x...x..."),
        ("Ride", -13.0, 0.2, "..x...x...x...x."),
        ("Snare Techno", -9.0, 0.0, "......x.......x....x..x.......x."),
        ("Hat Tick", -12.0, -0.2, "x.xxx.xxx.xxx.xx"),
    ]),
    d(DRUMS, "Minimal Click", 126, 0.25, &[
        ("Kick Minimal", 0.0, 0.0, "x...x...x...x..."),
        ("Hat Tick", -8.0, 0.3, "..x..x....x..x.o"),
        ("Rim Click", -7.0, -0.25, "....x......x...."),
        ("Wood Block High", -14.0, 0.4, ".......x......o."),
        ("Finger Snap", -6.0, 0.0, "....x.......x..."),
    ]),
    d(DRUMS, "Trance Anthem", 138, 0.0, &[
        ("Kick Trance", 0.0, 0.0, "x...x...x...x..."),
        ("Clap Wide", -6.0, 0.0, "....x.......x..."),
        ("Open Hat", -7.0, 0.0, "..x...x...x...x."),
        ("Hat Crisp", -12.0, 0.1, "xxoxxxoxxxoxxxox"),
    ]),
    d(DRUMS, "Hip Hop Head Nod", 88, 0.5, &[
        ("Kick Hip Hop", 0.0, 0.0, "x..x......x.....x......x..x....."),
        ("Snare Fat", -3.0, 0.0, "....x.......x..."),
        ("Hat Dusty", -9.0, 0.15, "x.x.x.x.x.x.x.xo"),
    ]),
    d(DRUMS, "Hip Hop Dusty", 92, 0.65, &[
        ("Kick Dusty", 0.0, 0.0, "x.....x...x....."),
        ("Snare Lo-Fi", -2.0, 0.0, "....x.......x......x....x......."),
        ("Hat Dusty", -8.0, -0.1, "x.xox.x.x.xox.x."),
        ("Shaker Short", -14.0, 0.3, "..x...x...x...x."),
    ]),
    d(DRUMS, "Lo-Fi Study", 78, 0.55, &[
        ("Kick Felt", 0.0, 0.0, "x......x..x.....x.........x....."),
        ("Snare Brush", -6.0, 0.0, "....x.......x..."),
        ("Rim Click", -10.0, 0.2, "....x.......x..o"),
        ("Hat Soft", -11.0, -0.15, "x.x.x.x.x.x.x.x."),
    ]),
    d(DRUMS, "Trap Half Time", 140, 0.0, &[
        ("Kick Trap", 0.0, 0.0, "x.............x...x............."),
        ("Snare Trap", -3.0, 0.0, "........x......."),
        ("Clap Trap", -7.0, 0.0, "........x......."),
        ("Hat Trap", -9.0, 0.1, "x.x.x.x.x.xxx.x.x.x.x.x.xxxxx.x."),
        ("Open Hat Trap", -10.0, -0.1, "..............x................."),
    ]),
    d(DRUMS, "Trap Bounce", 150, 0.0, &[
        ("Kick Trap", 0.0, 0.0, "x.....x..........x....x....x...."),
        ("Snare Trap", -3.0, 0.0, "........x......."),
        ("Hat Trap", -8.0, 0.15, "x.x.xxx.x.x.x.x.x.xxx.x.x.x.xxxx"),
        ("Rim Click", -9.0, -0.3, "...x..........x."),
    ]),
    d(DRUMS, "Drill Slide", 142, 0.0, &[
        ("Kick Snap", 0.0, 0.0, "x.........x....x......x....x...."),
        ("Snare Tight", -3.0, 0.0, "........x.............x........."),
        ("Hat Trap", -9.0, 0.1, "x..x..x.x..x..x."),
        ("Clap Trap", -6.0, 0.0, "........x......."),
    ]),
    d(DRUMS, "Boom Bap", 94, 0.45, &[
        ("Kick Break", 0.0, 0.0, "x.x.......xx....x.x....x..x....."),
        ("Snare Break", -2.0, 0.0, "....x.......x.o."),
        ("Hat Pedal", -10.0, 0.15, "x.x.x.x.x.x.x.x."),
    ]),
    d(DRUMS, "Breakbeat Classic", 136, 0.15, &[
        ("Kick Break", 0.0, 0.0, "x.x.......xx....x.x.......x....."),
        ("Snare Break", -2.0, 0.0, "....x..o.o..x..o....x..o.o....x."),
        ("Ride Dark", -12.0, 0.2, "x.x.x.x.x.x.x.x."),
    ]),
    d(DRUMS, "Drum and Bass Roller", 174, 0.0, &[
        ("Kick Punch", 0.0, 0.0, "x.........x....."),
        ("Snare Crisp", -2.0, 0.0, "....x.......x..."),
        ("Hat Crisp", -9.0, 0.1, "x.xxx.xxx.xxx.xx"),
        ("Snare Brush", -13.0, -0.2, ".......o.o.....o"),
        ("Ride", -14.0, 0.2, "x...x...x...x..."),
    ]),
    d(DRUMS, "Jungle Chop", 168, 0.1, &[
        ("Kick Break", 0.0, 0.0, "x.x.......x.....x.x..x....x....."),
        ("Snare Break", -2.0, 0.0, "....x..x.x..x..x....x..x.xx...xx"),
        ("Hat Dusty", -10.0, 0.1, "x.x.x.x.x.x.x.x."),
    ]),
    d(DRUMS, "Dubstep Half Step", 140, 0.0, &[
        ("Kick Punch", 0.0, 0.0, "x.....x.........x.........x....."),
        ("Snare Fat", -1.0, 0.0, "........x......."),
        ("Clap Wide", -5.0, 0.0, "........x......."),
        ("Hat Metal", -12.0, 0.2, "..x..x....x..x.."),
    ]),
    d(DRUMS, "Pop Straight", 110, 0.0, &[
        ("Kick Studio", 0.0, 0.0, "x.......x.x.....x..x....x.x....."),
        ("Snare Studio", -3.0, 0.0, "....x.......x..."),
        ("Hat Closed", -9.0, 0.2, "x.x.x.x.x.x.x.x."),
        ("Tambourine", -16.0, -0.3, "..x...x...x...x."),
    ]),
    d(DRUMS, "Rock Steady", 118, 0.0, &[
        ("Kick Acoustic", 0.0, 0.0, "x......xx.......x......xx.x....."),
        ("Snare Room", -2.0, 0.0, "....x.......x..."),
        ("Hat Pedal", -9.0, 0.2, "x.x.x.x.x.x.x.x."),
        ("Crash Bright", -12.0, -0.3, "x..............................."),
    ]),
    d(DRUMS, "Disco Floor", 118, 0.1, &[
        ("Kick Studio", 0.0, 0.0, "x...x...x...x..."),
        ("Snare Studio", -5.0, 0.0, "....x.......x..."),
        ("Open Hat Short", -7.0, 0.1, "..x...x...x...x."),
        ("Hat Closed", -11.0, 0.1, "xx.xxx.xxx.xxx.x"),
        ("Conga High", -11.0, -0.35, "...x..x....x..xx"),
    ]),
    d(DRUMS, "Afro Pulse", 112, 0.2, &[
        ("Kick Round", 0.0, 0.0, "x...x...x...x..."),
        ("Snare Picked Up", -6.0, 0.0, "...x..x....x..x."),
        ("Shaker", -11.0, 0.25, "xoxxxoxxxoxxxoxx"),
        ("Log Drum", -6.0, -0.15, "......x...x..x........x..x.x...."),
    ]),
    d(DRUMS, "Latin Bounce", 96, 0.0, &[
        ("Kick Tight", 0.0, 0.0, "x...x...x...x..."),
        ("Snare Drum Machine", -4.0, 0.0, "...x..x....x..x."),
        ("Hat Closed", -11.0, 0.2, "x.x.x.x.x.x.x.x."),
        ("Bongo High", -11.0, -0.3, "x..x..x.x.x.x..."),
    ]),
    d(DRUMS, "Electro Machine", 128, 0.0, &[
        ("808 Short", 0.0, 0.0, "x.....x...x.....x.....x......x.."),
        ("Snare Drum Machine", -2.0, 0.0, "....x.......x..."),
        ("Hat Metal", -10.0, 0.1, "x.xxx.x.x.xxx.x."),
        ("Cowbell", -13.0, 0.3, "..x..x..x..x..x."),
    ]),
    d(TOPS, "Tops House Shaker", 124, 0.2, &[
        ("Shaker", -3.0, 0.2, "xoxoxoxoxoxoxoxo"),
        ("Open Hat House", -4.0, 0.0, "..x...x...x...x."),
        ("Tambourine", -6.0, -0.3, "....x.......x..."),
    ]),
    d(TOPS, "Tops Techno Hats", 134, 0.0, &[
        ("Hat Techno", -3.0, 0.15, "xoxxxoxxxoxxxoxx"),
        ("Open Hat Techno", -2.0, -0.1, "..x...x...x...x."),
    ]),
    d(TOPS, "Tops Trap Rolls", 140, 0.0, &[
        ("Hat Trap", -1.0, 0.1, "x.x.x.xxx.x.x.x.x.x.xxxxx.x.xxx."),
        ("Open Hat Trap", -4.0, -0.1, "......x...............x........."),
    ]),
    d(TOPS, "Tops Swing Ride", 98, 0.6, &[
        ("Ride", -2.0, 0.15, "x...x..xx...x..x"),
        ("Hat Pedal", -5.0, -0.2, "....x.......x..."),
    ]),
    d(TOPS, "Tops Break Hats", 172, 0.0, &[
        ("Hat Crisp", -1.0, 0.1, "x.xxx.xxx.xxx.xx"),
        ("Cabasa", -7.0, -0.25, "..x...x...x...x."),
        ("Open Hat Short", -5.0, 0.0, "..............x."),
    ]),
    d(TOPS, "Tops Lo-Fi Hats", 80, 0.55, &[
        ("Hat Dusty", -1.0, 0.1, "x.xox.x.x.xox.xo"),
        ("Maraca", -6.0, -0.3, "..x...x...x...x."),
    ]),
    d(PERC, "Congas Groove", 116, 0.15, &[
        ("Conga Low", -1.0, -0.2, "x.....x.x.....x."),
        ("Conga High", -2.0, 0.2, "...x..o....x.x.."),
        ("Conga Slap", -4.0, 0.25, "....x.......x..."),
    ]),
    d(PERC, "Bongos and Clave", 104, 0.0, &[
        ("Bongo High", -3.0, 0.2, "x.xxx.xxx.xxx.xx"),
        ("Bongo Low", -2.0, -0.2, "......x.......x."),
        ("Clave", -7.0, 0.0, "x..x..x...x.x..."),
    ]),
    d(PERC, "Djembe Circle", 108, 0.2, &[
        ("Djembe Bass", 0.0, 0.0, "x.......x.x....."),
        ("Djembe Tone", -3.0, 0.15, "...x.xx....x.xx."),
        ("Shaker Long", -9.0, -0.3, "x...x...x...x..."),
    ]),
    d(PERC, "Agogo Street", 126, 0.1, &[
        ("Agogo High", -5.0, 0.2, "x..x....x..x...."),
        ("Agogo Low", -4.0, -0.1, "......x.......xx"),
        ("Cabasa", -5.0, -0.3, "x.xxx.xxx.xxx.xx"),
        ("Frame Drum", -3.0, 0.0, "x.......x......."),
    ]),
    d(PERC, "Wood and Snaps", 100, 0.4, &[
        ("Finger Snap", -2.0, 0.0, "....x.......x..."),
        ("Wood Block Low", -5.0, -0.3, "x..x......x..x.."),
        ("Wood Block High", -6.0, 0.3, "......x..x.....x"),
    ]),
    d(PERC, "Taiko Pulse", 90, 0.0, &[
        ("Tom Taiko", 0.0, 0.0, "x.....x...x.....x.....x...x.x.x."),
        ("Rim Click", -6.0, 0.3, "..x.x...x.x...x."),
    ]),
    m(BASS, "Bass House Offbeat", 124, "Am", Voice::Acid, &[(33, 2, 2), (33, 6, 2), (33, 10, 2), (36, 14, 2), (33, 18, 2), (33, 22, 2), (31, 26, 2), (28, 30, 2)]),
    m(BASS, "Bass Deep Walk", 120, "Dm", Voice::Sub, &[(38, 0, 3), (38, 6, 2), (41, 10, 3), (36, 16, 3), (36, 22, 2), (33, 26, 5)]),
    m(BASS, "Bass Acid Line", 132, "Em", Voice::Acid, &[
        (28, 0, 1), (28, 2, 1), (40, 3, 1), (28, 4, 2), (31, 6, 1), (28, 8, 1), (40, 10, 1), (38, 11, 1), (28, 12, 1), (35, 14, 2),
        (28, 16, 1), (28, 18, 1), (40, 19, 1), (28, 20, 2), (31, 22, 1), (28, 24, 1), (43, 26, 1), (40, 27, 1), (28, 28, 1), (26, 30, 2),
    ]),
    m(BASS, "Bass Trap 808", 140, "Fm", Voice::Sub, &[(29, 0, 12), (29, 14, 2), (32, 18, 8), (27, 28, 4)]),
    m(BASS, "Bass Reese Roller", 174, "Fm", Voice::Reese, &[(29, 0, 10), (32, 10, 6), (27, 16, 10), (24, 26, 6)]),
    m(BASS, "Bass Funk Pluck", 110, "Gm", Voice::Pluck, &[(31, 0, 2), (43, 3, 1), (31, 6, 1), (34, 8, 2), (36, 11, 1), (38, 14, 2), (31, 16, 2), (43, 19, 1), (29, 22, 2), (30, 25, 1), (31, 28, 2)]),
    m(BASS, "Bass Wobble Half", 140, "Em", Voice::Reese, &[(28, 0, 8), (28, 8, 6), (31, 16, 8), (26, 24, 8)]),
    m(TUNE, "Keys Lo-Fi Sevenths", 78, "Dm", Voice::Keys, &[
        (50, 0, 7), (53, 0, 7), (57, 0, 7), (60, 0, 7), (55, 8, 7), (59, 8, 7), (62, 8, 7), (65, 8, 7),
        (48, 16, 7), (52, 16, 7), (55, 16, 7), (59, 16, 7), (57, 24, 7), (60, 24, 7), (64, 24, 7), (67, 24, 7),
    ]),
    m(TUNE, "Chords Deep Stab", 122, "Cm", Voice::Chord, &[
        (48, 3, 2), (51, 3, 2), (55, 3, 2), (58, 3, 2), (48, 10, 2), (51, 10, 2), (55, 10, 2), (58, 10, 2),
        (46, 19, 2), (50, 19, 2), (53, 19, 2), (57, 19, 2), (46, 26, 3), (50, 26, 3), (53, 26, 3), (57, 26, 3),
    ]),
    m(TUNE, "Arp Night Drive", 100, "Am", Voice::Arp, &[
        (57, 0, 1), (60, 2, 1), (64, 4, 1), (69, 6, 1), (72, 8, 1), (69, 10, 1), (64, 12, 1), (60, 14, 1),
        (53, 16, 1), (57, 18, 1), (60, 20, 1), (65, 22, 1), (55, 24, 1), (59, 26, 1), (62, 28, 1), (67, 30, 1),
    ]),
    m(TUNE, "Arp Trance Gate", 138, "Fm", Voice::Arp, &[
        (53, 0, 1), (65, 1, 1), (68, 2, 1), (72, 3, 1), (53, 4, 1), (65, 5, 1), (68, 6, 1), (72, 7, 1),
        (53, 8, 1), (65, 9, 1), (68, 10, 1), (72, 11, 1), (53, 12, 1), (65, 13, 1), (68, 14, 1), (72, 15, 1),
        (49, 16, 1), (61, 17, 1), (65, 18, 1), (68, 19, 1), (49, 20, 1), (61, 21, 1), (65, 22, 1), (68, 23, 1),
        (51, 24, 1), (63, 25, 1), (67, 26, 1), (70, 27, 1), (51, 28, 1), (63, 29, 1), (67, 30, 1), (70, 31, 1),
    ]),
    m(TUNE, "Pluck Island", 104, "C", Voice::Pluck, &[
        (72, 0, 1), (76, 3, 1), (79, 6, 2), (76, 10, 1), (74, 12, 1), (72, 14, 1), (69, 16, 1), (72, 19, 1), (76, 22, 2), (74, 26, 1), (72, 28, 1), (67, 30, 1),
    ]),
    m(TUNE, "Keys Drill Dark", 142, "C#m", Voice::Keys, &[(61, 0, 6), (64, 0, 6), (68, 0, 6), (73, 6, 4), (72, 11, 5), (60, 16, 6), (63, 16, 6), (68, 16, 6), (71, 22, 4), (68, 27, 5)]),
    m(TUNE, "Chords House Piano", 124, "F", Voice::Keys, &[
        (53, 0, 2), (60, 0, 2), (65, 0, 2), (69, 0, 2), (53, 3, 2), (60, 3, 2), (65, 3, 2), (69, 3, 2), (53, 6, 3), (60, 6, 3), (65, 6, 3), (69, 6, 3),
        (55, 11, 2), (62, 11, 2), (67, 11, 2), (70, 11, 2), (57, 16, 2), (60, 16, 2), (64, 16, 2), (69, 16, 2), (57, 19, 2), (60, 19, 2), (64, 19, 2), (69, 19, 2),
        (58, 22, 3), (62, 22, 3), (65, 22, 3), (70, 22, 3), (58, 27, 3), (62, 27, 3), (65, 27, 3), (70, 27, 3),
    ]),
    m(TUNE, "Pluck Garden", 90, "G", Voice::Pluck, &[
        (55, 0, 2), (62, 2, 2), (67, 4, 2), (71, 6, 2), (74, 8, 2), (71, 10, 2), (67, 12, 2), (62, 14, 2),
        (52, 16, 2), (59, 18, 2), (64, 20, 2), (67, 22, 2), (71, 24, 2), (67, 26, 2), (64, 28, 2), (59, 30, 2),
    ]),
];

impl Loop {
    pub fn beats(&self) -> u32 {
        self.bars * 4
    }

    /// The file's name without its extension: the tempo and key are part of it, as is usual for loops.
    pub fn title(&self) -> String {
        match self.key {
            Some(k) => format!("{} {} {k}", self.name, self.bpm),
            None => format!("{} {}", self.name, self.bpm),
        }
    }

    /// The loop's audio, exactly its bars long.
    pub fn render(&self) -> Audio {
        let step = 60.0 / self.bpm as f32 / 4.0 * SR;
        let steps = (self.bars * 16) as usize;
        let n = (f64::from(self.beats()) * 60.0 / f64::from(self.bpm) * f64::from(RATE)).round() as usize;
        let at = |s: usize| ((s as f32 + if s % 2 == 1 { self.swing / 3.0 } else { 0.0 }) * step) as usize;
        let mut out = Audio::silent(n);
        let mut rng = Rng::new(u64::from(self.bpm) * 977 + self.name.len() as u64);
        match &self.part {
            Part::Drums(lines) => {
                for &(sound, level, pan, pattern) in *lines {
                    let Some(shot) = drums::shot(sound) else { continue };
                    let hit = drums::render(shot);
                    let pattern: Vec<u8> = pattern.trim().bytes().collect();
                    for s in 0..steps {
                        let accent = match pattern[s % pattern.len()] {
                            b'X' => 1.5,
                            b'x' => 0.0,
                            b'o' => -8.0,
                            _ => continue,
                        };
                        // A player is never quite even.
                        let g = db(level + accent + rng.bi() * 0.8);
                        out.mix(&hit, at(s), g, pan, true);
                    }
                }
            }
            Part::Notes(voice, notes) => {
                for &(key, s, len) in *notes {
                    let held = f32::from(len) * step / SR * 0.92;
                    let a = note(*voice, f32::from(key), held, step / SR, &mut rng);
                    out.mix(&a, at(usize::from(s)), 0.5, 0.0, true);
                }
                if matches!(voice, Voice::Chord | Voice::Arp | Voice::Pluck | Voice::Keys) {
                    // The room rings over the seam too: it hears the loop twice and the second time is kept.
                    let mut twice = Audio::silent(2 * n);
                    twice.mix(&out, 0, 1.0, 0.0, false);
                    twice.mix(&out, n, 1.0, 0.0, false);
                    let wet = room(&twice, 1.3, 1.3, 4500.0, 0.2, 0.0);
                    out = Audio { l: wet.l[n..].to_vec(), r: wet.r[n..].to_vec() };
                }
            }
        }
        out.squeeze(1.25);
        out.normalize(db(-1.0));
        out
    }
}

fn note(voice: Voice, key: f32, held: f32, step: f32, rng: &mut Rng) -> Audio {
    let f = hz(key);
    if voice == Voice::Pluck {
        let mut a = Audio::mono(string(f, held + 0.5, 1.8, 0.55, 0.2, rng));
        a.normalize(0.9);
        a.fade_out(0.45);
        return a;
    }
    let tail = if matches!(voice, Voice::Keys | Voice::Chord) { 0.25 } else { 0.05 };
    let n = frames(held + tail);
    let mut a = Audio::silent(n);
    for (side, x) in [&mut a.l, &mut a.r].into_iter().enumerate() {
        let lean = 1.0 - 2.0 * side as f32;
        let mut o: Vec<Osc> = (0..4).map(|k| Osc(if voice == Voice::Keys { 0.0 } else { k as f32 * 0.23 } + if voice == Voice::Reese { 0.11 * side as f32 } else { 0.0 })).collect();
        let (mut f1, mut f2, mut e, mut slow) = (Svf::default(), Svf::default(), Decay::new(0.5), Decay::new(2.6));
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f32 / SR;
            let (env, body) = (e.next(), slow.next());
            let (dry, cut, q) = match voice {
                Voice::Sub => (((o[0].sine(f) * 1.7).tanh() + 0.15 * o[1].triangle(f * 2.0)), 900.0, 0.7),
                Voice::Acid => (o[0].saw(f) * 0.8, 180.0 + f + 2600.0 * env, 3.0),
                // The filter opens and closes twice a beat.
                Voice::Reese => (
                    (o[0].saw(f * (1.0 + 0.006 * lean)) + o[1].saw(f * (1.0 - 0.007 * lean)) + o[2].sine(f)) * 0.4,
                    260.0 + 900.0 * (0.5 - 0.5 * (std::f32::consts::TAU * t / (step * 4.0)).cos()),
                    1.3,
                ),
                Voice::Chord => ((o[0].saw(f * (1.0 + 0.003 * lean)) + o[1].saw(f * (1.0 - 0.003 * lean)) + 1.4 * o[2].saw(f)) * 0.2, 600.0 + 4200.0 * env, 1.1),
                Voice::Keys => (((o[0].0 * std::f32::consts::TAU + 1.1 * body * body * o[1].sine(f)).sin() * { o[0].sine(f); body }) * 0.4, 4200.0, 0.7),
                Voice::Arp | Voice::Pluck => ((o[0].saw(f * (1.0 + 0.002 * lean)) + o[1].pulse(f * 1.001, 0.4)) * 0.32, 500.0 + 4500.0 * env * env, 1.0),
            };
            if i % 8 == 0 {
                f1.set(cut, q);
                f2.set(cut * 1.4, 0.7);
            }
            let y = f2.low(f1.low(dry));
            let end = ((held + tail - t) / tail).clamp(0.0, 1.0);
            *v = y * attack(i, 0.003) * end * end;
        }
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loops_are_whole_bars_and_close() {
        let mut names = std::collections::HashSet::new();
        for l in LOOPS {
            assert!(names.insert(l.title()), "{}", l.name);
            if let Part::Drums(lines) = &l.part {
                for (sound, _, _, p) in *lines {
                    assert!(drums::shot(sound).is_some(), "{}: no {sound}", l.name);
                    assert!((l.bars as usize * 16).is_multiple_of(p.trim().len()), "{}: {sound}'s pattern", l.name);
                }
            }
            let a = l.render();
            assert_eq!(a.len(), (f64::from(l.beats()) * 60.0 / f64::from(l.bpm) * f64::from(RATE)).round() as usize, "{}", l.name);
            assert!(a.l.iter().chain(&a.r).all(|x| x.is_finite()), "{}", l.name);
            let rms = (a.l.iter().map(|x| x * x).sum::<f32>() / a.len() as f32).sqrt();
            assert!(rms > 0.05, "{}: {rms}", l.name);
        }
    }
}
