// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Speech: a text spoken or sung on the keys by a voice made of a buzz, a hiss and four resonances.
//!
//! It stands in for FL's Speech Synthesizer, which turns a text into a sample; here the text is played live. The
//! personalities, styles and modes are its manual page's kinds, the voices are Lemon Studio's own. The resonances of
//! the vowels are the averages Peterson and Barney measured (1952), the other sounds' are textbook values.

use std::sync::Arc;

use super::phonemes::{words, Ph, Word};
use crate::def::{def, line, names, sec, Def, Line, Page, Unit};
use crate::instrument;
use crate::parts::{key_hz, Noise, Phase, Pole, Svf, Tuned};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound};

const WHO: usize = 0;
const STYLE: usize = 1;
const MODE: usize = 2;
const RATE: usize = 3;
const PITCH: usize = 4;
const KEYS: usize = 5;
const VOLUME: usize = 6;
const SIZE: usize = 7;

/// How fast it speaks beside the usual 160 words a minute.
fn pace(v: i32) -> f32 {
    v as f32 / 160.0
}

const DEFS: [Def; SIZE] = [
    listed("personality", "Personality", &["Man", "Woman", "Child", "Giant", "Elder", "Robot", "Martian", "Choir"], 0),
    names("style", "Style", &["Sing", "Natural", "Random"], 1),
    names("mode", "Mode", &["Normal", "Breathy", "Whispered"], 0),
    def("rate", "Words a minute", "RATE", Unit::Count, (40, 400), 160),
    def("pitch", "Pitch", "PITCH", Unit::Cents(100), (-24, 24), 0),
    names("keys", "Keys", &["Say it all", "A word each"], 0),
    crate::def::pct("volume", "Volume", "VOLUME", 700),
];

const fn listed(id: &'static str, name: &'static str, list: &'static [&'static str], start: i32) -> Def {
    def(id, name, "", Unit::Listed(list), (0, list.len() as i32 - 1), start)
}

const FIRST: &str = "Welcome to lemon studio.";

const PAGE: Page = Page {
    name: "Lemon Speech",
    word: "SPEECH",
    about: "Lemon Studio's speech synthesizer",
    secs: &[line("VOICE", 2, 3), sec("SPEECH", 2, 3), sec("OUT", 2, 1)],
    picture: None,
    text: Some(Line {
        id: "text",
        heading: "TEXT",
        show: |b| {
            let text = state::text(b, SIZE);
            let text = if text.is_empty() { FIRST } else { text };
            let status = format!(
                "{} words. up(1) sings a word a semitone higher, down(-2) lower; this_way joins words",
                words(text).len()
            );
            (text.into(), status)
        },
        edit: |b, t| state::with_text(b, SIZE, t),
    }),
};

/// A personality: how much shorter its throat is, its pitch, breath and tremble, and how flat it speaks.
struct Person {
    throat: f32,
    key: f32,
    breath: f32,
    shake: f32,
    lively: f32,
}

const PEOPLE: [Person; 8] = [
    Person { throat: 1.0, key: -13.0, breath: 0.04, shake: 0.1, lively: 1.0 },
    Person { throat: 1.17, key: -3.0, breath: 0.07, shake: 0.1, lively: 1.2 },
    Person { throat: 1.38, key: 2.0, breath: 0.07, shake: 0.15, lively: 1.5 },
    Person { throat: 0.76, key: -22.0, breath: 0.05, shake: 0.12, lively: 0.7 },
    Person { throat: 0.95, key: -9.0, breath: 0.2, shake: 0.7, lively: 1.3 },
    Person { throat: 1.0, key: -12.0, breath: 0.0, shake: 0.0, lively: 0.0 },
    Person { throat: 1.55, key: -7.0, breath: 0.02, shake: 0.35, lively: 2.0 },
    Person { throat: 1.08, key: -5.0, breath: 0.12, shake: 0.25, lively: 0.3 },
];

/// How a moment of speech sounds: three resonances (Hz), the buzz' level, the hiss' level, and the hiss' middle (Hz).
#[derive(Clone, Copy, Debug)]
struct Shape {
    f: [f32; 3],
    buzz: f32,
    hiss: f32,
    at: f32,
}

const fn hum(a: f32, b: f32, c: f32, buzz: f32) -> Shape {
    Shape { f: [a, b, c], buzz, hiss: 0.0, at: 3000.0 }
}

const fn hiss(a: f32, b: f32, c: f32, buzz: f32, hiss: f32, at: f32) -> Shape {
    Shape { f: [a, b, c], buzz, hiss, at }
}

/// A sound's shapes with the milliseconds each lasts.
fn shapes(p: Ph) -> ([(Shape, f32); 2], usize) {
    use Ph::*;
    let one = |s: Shape, ms: f32| ([(s, ms), (s, 0.0)], 1);
    let two = |a: Shape, x: f32, b: Shape, y: f32| ([(a, x), (b, y)], 2);
    let vowel = |a: f32, b: f32, c: f32| hum(a, b, c, 1.0);
    let (iy, ih, uh) = (vowel(270.0, 2290.0, 3010.0), vowel(390.0, 1990.0, 2550.0), vowel(440.0, 1020.0, 2240.0));
    let (eh, aa, ao) = (vowel(530.0, 1840.0, 2480.0), vowel(730.0, 1090.0, 2440.0), vowel(570.0, 840.0, 2410.0));
    // A stop: silence, with a murmur when it is voiced, and a burst.
    let stop = |murmur: f32, burst: f32, at: f32, ms: f32| {
        let f = [250.0, at.clamp(900.0, 2200.0), 2500.0];
        two(hum(f[0], f[1], f[2], murmur), 55.0, hiss(f[0], f[1], f[2], murmur, burst, at), ms)
    };
    match p {
        Iy => one(iy, 130.0),
        Ih => one(ih, 100.0),
        Eh => one(eh, 115.0),
        Ae => one(vowel(660.0, 1720.0, 2410.0), 150.0),
        Aa => one(aa, 150.0),
        Ao => one(ao, 155.0),
        Uh => one(uh, 105.0),
        Uw => one(vowel(300.0, 870.0, 2240.0), 140.0),
        Ah => one(vowel(640.0, 1190.0, 2390.0), 95.0),
        Er => one(vowel(490.0, 1350.0, 1690.0), 140.0),
        Ey => two(vowel(480.0, 1950.0, 2550.0), 85.0, vowel(330.0, 2200.0, 2800.0), 80.0),
        Ay => two(aa, 105.0, ih, 85.0),
        Oy => two(ao, 105.0, ih, 90.0),
        Aw => two(vowel(720.0, 1250.0, 2440.0), 105.0, uh, 85.0),
        Ow => two(vowel(540.0, 950.0, 2400.0), 90.0, vowel(380.0, 850.0, 2250.0), 80.0),
        W => one(hum(300.0, 650.0, 2200.0, 0.55), 65.0),
        Y => one(hum(270.0, 2250.0, 3000.0, 0.55), 55.0),
        R => one(hum(330.0, 1080.0, 1500.0, 0.6), 70.0),
        L => one(hum(360.0, 1150.0, 2700.0, 0.6), 65.0),
        M => one(hum(260.0, 1000.0, 2200.0, 0.4), 75.0),
        N => one(hum(260.0, 1550.0, 2500.0, 0.4), 70.0),
        Ng => one(hum(260.0, 2050.0, 2700.0, 0.4), 85.0),
        F => one(hiss(340.0, 1100.0, 2100.0, 0.0, 0.16, 7000.0), 95.0),
        Th => one(hiss(320.0, 1290.0, 2540.0, 0.0, 0.14, 6000.0), 90.0),
        S => one(hiss(320.0, 1390.0, 2530.0, 0.0, 0.42, 6800.0), 105.0),
        Sh => one(hiss(300.0, 1840.0, 2750.0, 0.0, 0.5, 3000.0), 110.0),
        Hh => one(hiss(500.0, 1500.0, 2500.0, 0.0, 0.3, 1500.0), 60.0),
        V => one(hiss(220.0, 1100.0, 2080.0, 0.4, 0.08, 6000.0), 60.0),
        Dh => one(hiss(270.0, 1290.0, 2540.0, 0.45, 0.06, 5500.0), 50.0),
        Z => one(hiss(240.0, 1390.0, 2530.0, 0.35, 0.25, 6800.0), 80.0),
        Zh => one(hiss(300.0, 1840.0, 2750.0, 0.35, 0.3, 3000.0), 80.0),
        P => stop(0.0, 0.35, 900.0, 22.0),
        T => stop(0.0, 0.6, 5000.0, 28.0),
        K => stop(0.0, 0.55, 1900.0, 32.0),
        B => stop(0.22, 0.25, 800.0, 10.0),
        D => stop(0.22, 0.35, 4000.0, 12.0),
        G => stop(0.22, 0.35, 1700.0, 16.0),
        Ch => stop(0.0, 0.55, 3000.0, 75.0),
        Jh => stop(0.22, 0.4, 3000.0, 50.0),
    }
}

/// A stretch of speech.
#[derive(Clone, Copy, Debug)]
struct Moment {
    shape: Shape,
    seconds: f32,
    /// Semitones the word is moved, and its place in the sentence and in the text (for the melody).
    offset: f32,
    place: f32,
    word: u32,
    asks: bool,
    /// A stop begins at once, the rest glides.
    sharp: bool,
}

pub struct Speech {
    moments: Vec<Moment>,
    /// Where each word starts in them.
    starts: Vec<usize>,
}

fn speech(text: &str) -> Speech {
    let text = if text.trim().is_empty() { FIRST } else { text };
    let list = words(text);
    let (mut moments, mut starts) = (Vec::new(), Vec::new());
    let mut sentence = 0;
    for (n, w) in list.iter().enumerate() {
        starts.push(moments.len());
        if n > 0 && list[n - 1].pause > 1.0 {
            sentence = n;
        }
        let ends = list[n..].iter().position(|w: &Word| w.pause > 1.0).map_or(list.len(), |k| n + k + 1);
        let last = w.sounds.len();
        for (k, &p) in w.sounds.iter().enumerate() {
            let (parts, count) = shapes(p);
            // The last vowel of a phrase is drawn out.
            let long = if p.vowel() && w.pause > 0.0 && !w.sounds[k + 1..].iter().any(|p| p.vowel()) { 1.4 } else { 1.0 };
            for (j, &(shape, ms)) in parts[..count].iter().enumerate() {
                let place = (n - sentence) as f32 + (k as f32 + 0.5 * j as f32) / last as f32;
                moments.push(Moment {
                    shape,
                    seconds: ms * 0.001 * long,
                    offset: w.offset,
                    place: place / (ends - sentence) as f32,
                    word: n as u32,
                    asks: list[ends - 1].asks,
                    sharp: j == 1 && !p.vowel(),
                });
            }
        }
        let quiet = Shape { buzz: 0.0, hiss: 0.0, ..moments.last().map_or(hum(500.0, 1500.0, 2500.0, 0.0), |m: &Moment| m.shape) };
        let gap = 0.03 + 0.17 * w.pause;
        let before = *moments.last().expect("a word has sounds");
        moments.push(Moment { shape: quiet, seconds: gap, sharp: false, ..before });
    }
    Speech { moments, starts }
}

pub struct Mouth {
    speech: Option<Arc<Speech>>,
    first: Arc<Speech>,
    noise: Noise,
}

pub struct Voice {
    at: usize,
    /// The word it stops after, if it says only one.
    only: Option<u32>,
    /// Seconds into the moment.
    t: f32,
    now: Shape,
    pitch: f32,
    phase: [Phase; 3],
    tilt: [Pole; 2],
    low: Pole,
    throat: [Svf; 4],
    teeth: Svf,
    shake: Phase,
    gate: f32,
}

/// The melody: a word's own random or natural height, semitones.
fn melody(style: i32, m: &Moment, lively: f32) -> f32 {
    match style {
        0 => 0.0,
        1 => {
            // It falls over a sentence, with a small rise on every word; a question ends high.
            let bounce = (m.place * 37.0 + m.word as f32 * 1.7).sin() * 0.8;
            let end = if m.asks && m.place > 0.75 { (m.place - 0.75) * 24.0 } else { 0.0 };
            (3.0 - 5.5 * m.place + bounce + end) * lively
        }
        _ => {
            let mut n = Noise::new(m.word.wrapping_mul(7919) + 3);
            n.bits();
            (n.next() * 7.0).round()
        }
    }
}

impl Sound for Mouth {
    type Voice = Voice;
    type Bank = Speech;

    fn new(_rate: f32) -> Mouth {
        Mouth { speech: None, first: Arc::new(speech("")), noise: Noise::new(41) }
    }
    fn load(text: &str) -> Option<Speech> {
        Some(speech(text))
    }
    fn take(&mut self, bank: Option<Arc<Speech>>) -> Option<Arc<Speech>> {
        std::mem::replace(&mut self.speech, bank)
    }
    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(16)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let s = self.speech.as_ref().unwrap_or(&self.first);
        let only = (c.v[KEYS] == 1).then(|| (i32::from(n.key) - 60).max(0) as u32);
        let at = only.map_or(0, |w| s.starts.get(w as usize).copied().unwrap_or(s.moments.len()));
        let quiet = |s: Shape| Shape { buzz: 0.0, hiss: 0.0, ..s };
        Voice {
            at,
            only,
            t: 0.0,
            now: s.moments.get(at).map_or(hum(500.0, 1500.0, 2500.0, 0.0), |m| quiet(m.shape)),
            pitch: f32::NAN,
            phase: [Phase(0.0), Phase(0.33), Phase(0.71)],
            tilt: Default::default(),
            low: Pole::default(),
            throat: Default::default(),
            teeth: Svf::default(),
            shake: Phase(0.0),
            gate: 1.0,
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let s = self.speech.as_ref().unwrap_or(&self.first);
        let who = &PEOPLE[c.v[WHO] as usize];
        let dt = 1.0 / c.rate;
        let len = l.len() as f32;
        let m = loop {
            let Some(m) = s.moments.get(v.at).filter(|m| v.only.is_none_or(|w| w == m.word)) else { return false };
            if v.t < m.seconds / pace(c.v[RATE]) {
                break m;
            }
            v.t -= m.seconds / pace(c.v[RATE]);
            v.at += 1;
            if s.moments.get(v.at).is_some_and(|m| m.sharp) {
                // The burst of a stop comes at once.
                (v.now.hiss, v.now.at) = (s.moments[v.at].shape.hiss, s.moments[v.at].shape.at);
            }
        };
        v.t += len * dt;
        let near = |ms: f32| 1.0 - (-len * dt / (ms * 0.001)).exp();
        let (slide, swell) = (near(22.0 / pace(c.v[RATE]).max(0.6)), near(7.0));
        for (a, b) in v.now.f.iter_mut().zip(m.shape.f) {
            *a += (b - *a) * slide;
        }
        let was = v.now;
        v.now.buzz += (m.shape.buzz - v.now.buzz) * swell;
        v.now.hiss += (m.shape.hiss - v.now.hiss) * swell;
        if m.shape.hiss > 0.0 {
            v.now.at += (m.shape.at - v.now.at) * swell;
        }

        // A word each: the keys choose the word, the pitch setting its height.
        let key = if v.only.is_some() { 60.0 + n.pitch - f32::from(n.key) } else { n.pitch };
        let singing = c.v[STYLE] == 0;
        // Sung, a key gives its own note; spoken, a voice has a height of its own at middle C.
        let base = if singing { key } else { key + who.key } + c.v[PITCH] as f32 + m.offset;
        let want = base + melody(c.v[STYLE], m, who.lively);
        v.pitch = if v.pitch.is_nan() { want } else { v.pitch + (want - v.pitch) * near(if singing { 12.0 } else { 45.0 }) };
        let shake = crate::parts::sine(v.shake.step(5.3 * len * dt)) * who.shake + self.noise.next() * who.shake * 0.1;
        let step = key_hz(v.pitch + shake) * dt;
        let tone = |hz: f32, wide: f32| {
            let hz = (hz * who.throat).min(c.rate * 0.4);
            // The filters' resonance for a bandwidth in Hz.
            Tuned::new(hz, 1.0 - (wide / hz).min(0.7), c.rate)
        };
        let set = [tone(v.now.f[0], 70.0), tone(v.now.f[1], 100.0), tone(v.now.f[2], 150.0), tone(3600.0, 260.0)];
        let teeth = Tuned::new(v.now.at.min(c.rate * 0.4), 0.5, c.rate);
        let (breath, buzzing) = match c.v[MODE] {
            0 => (who.breath, 1.0),
            1 => (who.breath + 0.35, 0.6),
            _ => (1.0, 0.0),
        };
        let choir = c.v[WHO] == 7;
        let round = crate::parts::smooth(1100.0, c.rate);
        let dc = crate::parts::smooth(60.0, c.rate);
        let gain = n.velocity * c.n(VOLUME) * 0.42;
        let shut = 1.0 / (0.03 * c.rate);
        for (i, (a, b)) in l.iter_mut().zip(r).enumerate() {
            let t = i as f32 / len;
            let (buzz, hiss) = (was.buzz + (v.now.buzz - was.buzz) * t, was.hiss + (v.now.hiss - was.hiss) * t);
            let mut x = crate::parts::saw(v.phase[0].step(step), step);
            if choir {
                x += crate::parts::saw(v.phase[1].step(step * 1.007), step) + crate::parts::saw(v.phase[2].step(step * 0.992), step);
                x *= 0.55;
            }
            // The throat's buzz falls 12 dB an octave above its corner.
            let x = v.tilt[0].step(x, round);
            let x = v.tilt[1].step(x, round) * 2.2;
            let noise = self.noise.next();
            let x = (x * buzzing + noise * breath * 0.5) * buzz;
            let y: f32 = v.throat.iter_mut().zip(&set).zip([1.0, -0.75, 0.5, -0.25]).map(|((f, t), g)| f.step(x, t).1 * g).sum();
            let y = y + v.teeth.step(noise, &teeth).1 * hiss * 0.7;
            let y = y - v.low.step(y, dc);
            if !n.on {
                v.gate -= shut;
            }
            let y = y * gain * v.gate.max(0.0);
            *a += y;
            *b += y;
        }
        v.gate > 0.0
    }
}

instrument!(Speaker, Mouth, PAGE, self::DEFS, "lemon-speech", b"LemonStudioSpeak", [Synthesizer], &["Speech Synthesizer"]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        check::every_setting_counts::<Speaker>(&[], &[], 1.2);
    }

    #[test]
    fn it_says_the_whole_text_or_one_word_and_sings_in_tune() {
        let play = |set: &[(&str, i32)], text: &str, key: u8| {
            check::play::<Speaker>(set, text, &[(key, 0.8, 0.0, 5.0)], 5.0, 0.0)
        };
        let end = |h: &check::Heard| h.l.iter().rposition(|x| x.abs() > 1e-3).unwrap_or(0) as f32 / 44100.0;
        let all = play(&[], "", 60);
        assert!((0.1..1.0).contains(&all.peak()) && !all.rings, "{}", all.peak());
        let slow = play(&[("rate", 80)], "", 60);
        assert!((1.0..2.5).contains(&end(&all)) && end(&slow) > 1.7 * end(&all), "{} {}", end(&all), end(&slow));
        let word = play(&[("keys", 1)], "", 62);
        assert!(end(&word) < 0.6 * end(&all) && word.peak() > 0.05);
        assert_eq!(play(&[("keys", 1)], "", 90).peak(), 0.0);
        // Sung, an a is at the key's pitch, and an offset moves it.
        let sing = |text| play(&[("style", 0), ("personality", 5), ("rate", 40)], text, 57);
        let (a, b) = (sing("aah"), sing("aah(3)"));
        assert!(a.tone(220.0, 0.2, 0.4) > 5.0 * a.tone(235.0, 0.2, 0.4));
        let up = key_hz(60.0);
        assert!(b.tone(up, 0.2, 0.4) > 5.0 * b.tone(up * 1.07, 0.2, 0.4));
    }

    #[test]
    fn vowels_have_their_resonances() {
        // Whispered, an ee is bright and an oo dark.
        let bright = |text: &str| {
            let h = check::play::<Speaker>(&[("mode", 2), ("rate", 40)], text, &[(60, 0.8, 0.0, 1.0)], 0.45, 0.0);
            let band = |from: usize, to: usize| (from..to).step_by(25).map(|hz| h.tone(hz as f32, 0.15, 0.4).powi(2)).sum::<f32>();
            band(1900, 2700) / band(700, 1100)
        };
        assert!(bright("eee") > 6.0 * bright("ooo"), "{} {}", bright("eee"), bright("ooo"));
    }
}
