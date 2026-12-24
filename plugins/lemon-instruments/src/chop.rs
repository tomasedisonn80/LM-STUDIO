// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Chop: a loop cut into slices, one to a key, with level, filter, speed and start moved by an envelope, an LFO,
//! velocity, chance and two modulation knobs.
//!
//! It stands in for FL's Slicex. The start of that plugin's saved state is public (DawVert): it holds the loop's path
//! and, unless it was left on disk, the loop itself as a WAV file whose cue points are the slices. Those are played
//! from key 60 up. The rest (the keys given to slices, the articulators and their curves) has no public layout, and
//! the original's second deck and its layers are not here: one set of controls goes for every slice.

use std::sync::Arc;

use lemon_slicer::slicing;
use os_engine::sample::{from_bytes, load_shared, Sample};

use crate::bank::{resolve, Zone};
use crate::def::{def, line, mid, names, pct, sec, switch, time, Def, Line, Page, Unit};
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
const COUNT: usize = MATRIX + SOURCES * TARGETS;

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
    out
}

fn show(raw: &[u8]) -> (String, String) {
    let text = state::text(raw, COUNT);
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
        line("SLICES", 1, 9),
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
    ],
    picture: None,
    text: Some(Line { id: "loop", heading: "LOOP", show, edit: |raw, text| state::with_text(raw, COUNT, text) }),
};

/// A loop and where its slices start and end.
pub struct Loop {
    zone: Zone,
    slices: Vec<(usize, usize)>,
}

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

/// Cuts a loop: by its own markers (found beats where it has none), by the beats found, or into equal parts.
fn cut(sample: Arc<Sample>, info: &slicing::WavInfo, how: i32, sense: i32, pieces: i32) -> Loop {
    let frames = sample.frames();
    let markers = if how == 0 { slicing::builtin(info, frames) } else { Vec::new() };
    let mut starts: Vec<usize> = if how == 2 {
        (0..pieces.max(1) as usize).map(|k| k * frames / pieces.max(1) as usize).collect()
    } else if markers.is_empty() {
        let (l, r) = sample.to_stereo_f32();
        // The rise a slice needs, from 14 dB down to 2.
        os_dsp::transients::detect(&l, &r, sample.rate, 14.0 - 12.0 * sense as f32 / 1000.0)
    } else {
        markers.iter().map(|s| s.start as usize).collect()
    };
    starts.dedup();
    let slices = starts.iter().enumerate().map(|(k, &a)| (a, starts.get(k + 1).copied().unwrap_or(frames))).filter(|(a, b)| b > a).take(128).collect();
    Loop { zone: Zone::whole(sample), slices }
}

pub struct Chopper {
    now: Option<Arc<Loop>>,
    noise: Noise,
    /// Notes so far: a voice of an older one is cut.
    count: u32,
}

pub struct Voice {
    slice: usize,
    /// Frames into the loop.
    at: f64,
    amp: Env,
    env: Env,
    lfo: Phase,
    svf: [[Svf; 2]; 2],
    luck: [f32; TARGETS],
    number: u32,
    cut: f32,
    /// A few frames of fade at both ends of what is played.
    faded: f32,
}

/// What a setting's six sources add up to.
fn moved(c: &Ctx, v: &Voice, n: &Note, target: usize) -> f32 {
    let at = MATRIX + target * SOURCES;
    let lfo = sine(v.lfo.0) * c.n(LFO);
    // Velocity and the knobs pull down from their full value, as the amounts say.
    [v.env.level(), lfo, n.velocity, 2.0 * c.n(X) - 1.0, 2.0 * c.n(Y) - 1.0, v.luck[target] * c.n(CHANCE)].into_iter().enumerate().map(|(k, x)| c.n(at + k) * x).sum()
}

impl Sound for Chopper {
    type Voice = Voice;
    type Bank = Loop;

    fn new(_rate: f32) -> Chopper {
        Chopper { now: None, noise: Noise::new(13), count: 0 }
    }

    fn load(text: &str) -> Option<Loop> {
        Self::load_from(text, &[])
    }

    fn load_from(text: &str, file: &[u8]) -> Option<Loop> {
        let (choice, path) = text.split_once('\n').unwrap_or(("", text));
        let choice: i32 = choice.parse().unwrap_or(0);
        let (how, by) = (choice % 4 - 1, choice / 4);
        let how = how.max(0);
        let make = |s: Arc<Sample>, info: &slicing::WavInfo| cut(s, info, how, by, by);
        if let Some((s, b)) = kept(file, path).and_then(|b| Some((from_bytes(b.to_vec(), Some("wav")).ok()?, b))) {
            return Some(make(Arc::new(s), &slicing::wav_info(b)));
        }
        let path = resolve(path).filter(|p| p.is_file());
        if let Some(l) = path.and_then(|p| Some((load_shared(&p).ok()?, std::fs::read(&p).ok()?))) {
            return Some(make(l.0, &slicing::wav_info(&l.1)));
        }
        // The starter library's first drum loop, a marker on every eighth note.
        let own = os_library::loops::LOOPS.first()?;
        let audio = own.render();
        let step = audio.len() / (2 * own.beats().max(1) as usize);
        let info = slicing::WavInfo { cues: (0..2 * own.beats()).map(|k| (k * step as u32, String::new())).collect(), ..Default::default() };
        Some(make(Arc::new(Sample::new(48000, audio.l, audio.r)), &info))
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
            slice: usize::MAX,
            at: 0.0,
            amp: Env::default(),
            env: Env::default(),
            lfo: Phase(0.0),
            svf: Default::default(),
            luck: std::array::from_fn(|_| self.noise.next()),
            number: self.count,
            cut: 1.0,
            faded: 0.0,
        };
        if let Some(l) = &self.now
            && let Some(&(a, b)) = usize::try_from(i32::from(n.key) - c.v[FIRST]).ok().and_then(|k| l.slices.get(k))
        {
            v.slice = (i32::from(n.key) - c.v[FIRST]) as usize;
            // A tenth of a second, unless the start may go anywhere in the slice.
            let reach = if c.on(FREE_START) { (b - a) as f32 } else { ((b - a) as f32).min(0.1 * l.zone.rate) };
            let from = ((c.n(START) + moved(c, &v, n, 4)).clamp(0.0, 0.99) * reach) as f64;
            v.at = if c.on(REVERSE) { b as f64 - 1.0 - from } else { a as f64 + from };
        }
        v
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let Some(now) = &self.now else { return false };
        let Some(&(a, b)) = now.slices.get(v.slice) else { return false };
        let (len, dt) = (l.len(), 1.0 / c.rate);
        let env = Adsr { attack: c.secs(ENV), hold: 0.0, decay: c.secs(ENV + 1), sustain: 0.0, release: c.secs(ENV + 1) };
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        v.lfo.step(slow(c.v[RATE]) as f32 * len as f32 * dt);
        let bend = n.pitch - f32::from(n.key) + c.v[PITCH] as f32 / 100.0;
        let speed = c.v[SPEED] as f32 / 1000.0 * crate::parts::semitones(bend) + 2.0 * moved(c, v, n, 2);
        let step = f64::from(speed.clamp(-8.0, 8.0) * now.zone.rate * dt) * if c.on(REVERSE) { -1.0 } else { 1.0 };
        let velocity = c.n(MATRIX + 2);
        // Velocity's share comes off the level instead of adding to it.
        let volume = (1.0 + moved(c, v, n, 0) - velocity.max(0.0)).clamp(0.0, 2.0) * c.n(LEVEL) * 1.4;
        let pan = (c.n(PAN) + moved(c, v, n, 3)).clamp(-1.0, 1.0);
        let (from, end) = (if c.on(HALF) { (a + b) / 2 } else { a } as f64, if c.on(WHOLE) { now.zone.end } else { b } as f64);
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        let mut over = false;
        for i in 0..len {
            let inside = v.at >= a as f64 && v.at < end;
            if !inside && c.on(HALF) {
                v.at = from + (v.at - from).rem_euclid(end - from);
            } else if !inside {
                over = true;
            }
            // Two milliseconds in and out, so a cut never clicks.
            let edge = if c.on(HALF) { f64::MAX } else if step < 0.0 { v.at - a as f64 } else { end - v.at };
            v.faded = (v.faded + 500.0 * dt).min(1.0).min((edge as f32 * 0.01).max(0.0));
            if !over {
                let (p, q) = now.zone.at(v.at);
                (x[i], y[i]) = (p * v.faded, q * v.faded);
            }
            v.at += step;
        }
        let kind = c.v[FILTER];
        if kind > 0 {
            let share = (c.n(CUTOFF) + 0.7 * moved(c, v, n, 1)).clamp(0.0, 1.0);
            let t = Tuned::new(20.0 * 1000f32.powf(share), c.n(RES) * 0.95, c.rate);
            for (svf, x) in v.svf.iter_mut().zip([&mut x[..len], &mut y[..len]]) {
                for x in x {
                    let (low, band, high) = svf[0].step(*x, &t);
                    *x = match kind {
                        1 => low,
                        2 => svf[1].step(low, &t).0,
                        3 => band,
                        4 => low + high,
                        5 => high,
                        _ => svf[1].step(high, &t).2,
                    };
                }
            }
        }
        let amp = Adsr { attack: c.secs(AMP), hold: 0.0, decay: c.secs(AMP + 1), sustain: c.n(AMP + 2), release: c.secs(AMP + 3) };
        let cut = c.on(ALONE) && v.number != self.count;
        for i in 0..len {
            if cut {
                v.cut = (v.cut - 300.0 * dt).max(0.0);
            }
            let g = v.amp.step(&amp, dt) * volume * v.cut;
            l[i] += x[i] * g * (1.0 - pan).min(1.0);
            r[i] += y[i] * g * (1.0 + pan).min(1.0);
        }
        !over && !v.amp.done() && v.cut > 0.0
    }
}

instrument!(Chop, Chopper, PAGE, defs(), "lemon-chop", b"LemonStudioChopS", [Sampler], &["Slicex"],
    const READS_FILE: bool = true;,
    fn plays(raw: &[u8]) -> bool {
        // Without its loop there is nothing of the channel to play.
        let path = state::text(raw, COUNT);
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
        assert_eq!(bank.slices, [(0, 16000), (16000, 32000), (32000, 48000)]);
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
        let cuts = |choice: i32| Chopper::load_from(&format!("{choice}\n"), &wav).unwrap().slices.len();
        let mut v: Vec<i32> = Chop::defs().iter().map(|d| d.start).collect();
        assert_eq!(cuts(Chop::choice(&v)), 3);
        v[CUT_BY] = 2;
        v[PIECES] = 7;
        assert_eq!(cuts(Chop::choice(&v)), 7);
        assert!(Chopper::load("").unwrap().slices.len() >= 8);
    }
}
