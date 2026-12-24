// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The voices of an instrument: which notes sound, their pitch, pan and slides, and what is told to the host.

use std::sync::Arc;

use crate::Instrument;

/// The longest stretch rendered with one set of control values.
pub const STEP: usize = 32;

/// A note as its voice hears it.
#[derive(Clone, Copy, Debug)]
pub struct Note {
    pub key: u8,
    pub velocity: f32,
    /// The pitch now, in keys: slides, the host's tuning and the pitch bend included.
    pub pitch: f32,
    /// Still held.
    pub on: bool,
}

impl Note {
    pub fn hz(&self) -> f32 {
        crate::parts::key_hz(self.pitch)
    }
}

/// What a stretch is rendered with.
pub struct Ctx<'a> {
    /// The settings, in the table's order.
    pub v: &'a [i32],
    pub rate: f32,
    pub tempo: f32,
    /// Frames since the instrument started, for sources that run on between notes.
    pub time: u64,
}

impl Ctx<'_> {
    /// Setting `k` as a share of a thousand.
    pub fn n(&self, k: usize) -> f32 {
        self.v[k] as f32 / 1000.0
    }
    pub fn on(&self, k: usize) -> bool {
        self.v[k] != 0
    }
    /// Setting `k`'s time in seconds ([`crate::def::seconds`]).
    pub fn secs(&self, k: usize) -> f32 {
        crate::def::seconds(self.v[k]) as f32
    }
    pub fn hz(&self, k: usize) -> f32 {
        crate::def::cutoff(self.v[k]) as f32
    }
    /// Seconds since the instrument started.
    pub fn now(&self) -> f64 {
        self.time as f64 / f64::from(self.rate)
    }
}

/// How notes share voices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    /// As many notes as this.
    Poly(usize),
    /// One note at a time; a new one starts its envelopes again.
    Mono,
    /// One note at a time; one played over another goes on with its envelopes.
    Legato,
}

struct Held {
    key: u8,
    id: Option<i32>,
    velocity: f32,
}

struct Slot<V> {
    voice: V,
    note: Note,
    id: Option<i32>,
    /// The key the pitch slides to, and where it is.
    glide: f32,
    tuning: f32,
    pan: f32,
    age: u64,
}

pub struct Voices<I: Instrument> {
    pub sound: I::Sound,
    slots: Vec<Slot<<I::Sound as Sound>::Voice>>,
    /// Notes held under a mono voice, the sounding one last.
    held: Vec<Held>,
    ended: Vec<(u8, Option<i32>)>,
    rate: f32,
    time: u64,
    count: u64,
    pub tempo: f32,
    /// Pitch bend in semitones.
    pub bend: f32,
    /// The last note's pitch, where a slide starts.
    last: Option<f32>,
}

/// The most voices an instrument plays.
pub const MOST: usize = 48;

/// The sound of an instrument: what its voices share, and how one of them is made and rendered.
pub trait Sound: Send + 'static {
    type Voice: Send;
    /// What the instrument's text names, loaded (samples); `()` for an instrument without any.
    type Bank: Send + Sync + 'static;

    fn new(rate: f32) -> Self;
    /// Loads what `text` names. Never on the audio thread.
    fn load(_text: &str) -> Option<Self::Bank> {
        None
    }
    /// Plays `bank` from now on; gives the one before back, to be dropped elsewhere.
    fn take(&mut self, _bank: Option<Arc<Self::Bank>>) -> Option<Arc<Self::Bank>> {
        None
    }
    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(32)
    }
    /// Seconds a slide between two notes takes (0: none).
    fn glide(&self, _c: &Ctx) -> f32 {
        0.0
    }
    fn start(&mut self, n: &Note, c: &Ctx) -> Self::Voice;
    /// A mono voice takes the next note; `legato`: its envelopes go on.
    fn follow(&mut self, _voice: &mut Self::Voice, _n: &Note, _c: &Ctx, _legato: bool) {}
    fn release(&mut self, _voice: &mut Self::Voice, _n: &Note) {}
    /// Adds at most [`STEP`] frames; `false` once the voice has ended.
    fn render(&mut self, voice: &mut Self::Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool;
    /// The effects after the voices.
    fn finish(&mut self, _c: &Ctx, _l: &mut [f32], _r: &mut [f32]) {}
    /// How long the effects ring on after the last voice, seconds.
    fn tail(&self, _c: &Ctx) -> f32 {
        0.0
    }
    fn reset(&mut self) {}
}

impl<I: Instrument> Voices<I> {
    pub fn new(rate: f32) -> Self {
        Voices {
            sound: I::Sound::new(rate),
            slots: Vec::with_capacity(MOST + 1),
            held: Vec::with_capacity(128),
            ended: Vec::with_capacity(256),
            rate,
            time: 0,
            count: 0,
            tempo: 140.0,
            bend: 0.0,
            last: None,
        }
    }

    pub fn reset(&mut self) {
        self.slots.clear();
        self.held.clear();
        self.ended.clear();
        self.last = None;
        self.sound.reset();
    }

    pub fn has_voices(&self) -> bool {
        !self.slots.is_empty()
    }

    pub fn sounding(&self) -> impl Iterator<Item = u8> + '_ {
        self.slots.iter().filter(|s| s.note.on).map(|s| s.note.key)
    }

    pub fn take_ended(&mut self) -> std::vec::Drain<'_, (u8, Option<i32>)> {
        self.ended.drain(..)
    }

    fn end(ended: &mut Vec<(u8, Option<i32>)>, key: u8, id: Option<i32>) {
        if ended.len() < ended.capacity() {
            ended.push((key, id));
        }
    }

    fn ctx<'a>(&self, v: &'a [i32]) -> Ctx<'a> {
        Ctx { v, rate: self.rate, tempo: self.tempo, time: self.time }
    }

    pub fn note_on(&mut self, key: u8, velocity: f32, id: Option<i32>, v: &[i32]) {
        let c = self.ctx(v);
        let mode = self.sound.mode(&c);
        let slide = self.sound.glide(&c) > 0.0;
        self.count += 1;
        let note = Note { key, velocity, pitch: f32::from(key) + self.bend, on: true };
        let from = if slide { self.last.unwrap_or(f32::from(key)) } else { f32::from(key) };
        self.last = Some(f32::from(key));
        if let Mode::Poly(most) = mode {
            // The oldest voice makes room, one that is let go first.
            while self.slots.len() >= most.clamp(1, MOST) {
                let k = (0..self.slots.len()).min_by_key(|&k| (self.slots[k].note.on, self.slots[k].age)).unwrap();
                let s = self.slots.swap_remove(k);
                Self::end(&mut self.ended, s.note.key, s.id);
            }
        } else {
            if self.held.len() == self.held.capacity() {
                let h = self.held.remove(0);
                Self::end(&mut self.ended, h.key, h.id);
            }
            self.held.push(Held { key, id, velocity });
            // Voices of an earlier poly setting end.
            while self.slots.len() > 1 {
                let s = self.slots.remove(0);
                Self::end(&mut self.ended, s.note.key, s.id);
            }
            if let Some(s) = self.slots.first_mut() {
                // A note let go but still sounding has left the held ones: the host hears its end now.
                if !s.note.on {
                    Self::end(&mut self.ended, s.note.key, s.id);
                }
                let legato = mode == Mode::Legato && s.note.on;
                if !slide || !s.note.on {
                    s.glide = if slide { from } else { f32::from(key) };
                }
                (s.note, s.id, s.tuning, s.pan) = (note, id, 0.0, 0.0);
                self.sound.follow(&mut s.voice, &note, &c, legato);
                return;
            }
        }
        let voice = self.sound.start(&note, &c);
        self.slots.push(Slot { voice, note, id, glide: from, tuning: 0.0, pan: 0.0, age: self.count });
    }

    fn matches(key: u8, id: Option<i32>, k: u8, i: Option<i32>) -> bool {
        match (id, i) {
            (Some(a), Some(b)) => a == b,
            _ => key == k,
        }
    }

    pub fn note_off(&mut self, key: u8, id: Option<i32>, v: &[i32]) {
        let c = self.ctx(v);
        if !self.held.is_empty() {
            let Some(at) = self.held.iter().rposition(|h| Self::matches(key, id, h.key, h.id)) else { return };
            let top = at + 1 == self.held.len();
            let gone = self.held.remove(at);
            match (top, self.held.last()) {
                // A note under the sounding one is let go.
                (false, _) => Self::end(&mut self.ended, gone.key, gone.id),
                // The one before it comes back.
                (true, Some(h)) => {
                    if let Some(s) = self.slots.first_mut() {
                        Self::end(&mut self.ended, gone.key, gone.id);
                        s.note = Note { key: h.key, velocity: h.velocity, pitch: f32::from(h.key), on: true };
                        s.id = h.id;
                        self.last = Some(f32::from(h.key));
                        if self.sound.glide(&c) <= 0.0 {
                            s.glide = f32::from(h.key);
                        }
                        self.sound.follow(&mut s.voice, &s.note, &c, true);
                    }
                    return;
                }
                (true, None) => {}
            }
            if !top {
                return;
            }
        }
        for s in self.slots.iter_mut().filter(|s| s.note.on && Self::matches(key, id, s.note.key, s.id)) {
            s.note.on = false;
            self.sound.release(&mut s.voice, &s.note);
        }
    }

    pub fn choke(&mut self, key: u8) {
        self.held.retain(|h| h.key != key);
        let ended = &mut self.ended;
        self.slots.retain(|s| {
            if s.note.key == key {
                Self::end(ended, s.note.key, s.id);
            }
            s.note.key != key
        });
    }

    /// Every note is let go.
    pub fn all_off(&mut self) {
        for h in self.held.drain(..) {
            // The sounding one ends with its voice.
            if !self.slots.iter().any(|s| s.id == h.id && s.note.key == h.key) {
                Self::end(&mut self.ended, h.key, h.id);
            }
        }
        for s in self.slots.iter_mut().filter(|s| s.note.on) {
            s.note.on = false;
            self.sound.release(&mut s.voice, &s.note);
        }
    }

    pub fn tune(&mut self, key: u8, id: Option<i32>, semitones: f32) {
        for s in self.slots.iter_mut().filter(|s| Self::matches(key, id, s.note.key, s.id)) {
            s.tuning = semitones;
        }
    }

    pub fn pan(&mut self, key: u8, id: Option<i32>, pan: f32) {
        for s in self.slots.iter_mut().filter(|s| Self::matches(key, id, s.note.key, s.id)) {
            s.pan = pan.clamp(-1.0, 1.0);
        }
    }

    /// How long the effects ring on, seconds.
    pub fn tail(&self, v: &[i32]) -> f32 {
        self.sound.tail(&self.ctx(v))
    }

    /// Adds the sound of the notes to `l` and `r`.
    pub fn render(&mut self, l: &mut [f32], r: &mut [f32], v: &[i32]) {
        let mut at = 0;
        while at < l.len() {
            let n = STEP.min(l.len() - at);
            let c = self.ctx(v);
            let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
            let glide = self.sound.glide(&c);
            // Two thirds of the way in a third of the time.
            let near = if glide > 0.0 { 1.0 - (-3.0 * n as f32 / (glide * self.rate)).exp() } else { 1.0 };
            let mut k = 0;
            while k < self.slots.len() {
                let s = &mut self.slots[k];
                s.glide += (f32::from(s.note.key) - s.glide) * near;
                s.note.pitch = s.glide + s.tuning + self.bend;
                let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
                let alive = self.sound.render(&mut s.voice, &s.note, &c, &mut x[..n], &mut y[..n]);
                let (gl, gr) = ((1.0 - s.pan).min(1.0), (1.0 + s.pan).min(1.0));
                for i in 0..n {
                    a[i] += x[i] * gl;
                    b[i] += y[i] * gr;
                }
                if alive {
                    k += 1;
                } else {
                    let s = self.slots.swap_remove(k);
                    // A mono voice whose sound is over while its note is held: the note is done too.
                    if let Some(h) = self.held.iter().rposition(|h| h.key == s.note.key && h.id == s.id) {
                        self.held.remove(h);
                    }
                    Self::end(&mut self.ended, s.note.key, s.id);
                }
            }
            self.sound.finish(&c, &mut a[..n], &mut b[..n]);
            for i in 0..n {
                l[at + i] += a[i];
                r[at + i] += b[i];
            }
            self.time += n as u64;
            at += n;
        }
    }
}
