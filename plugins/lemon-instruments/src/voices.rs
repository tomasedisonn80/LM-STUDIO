// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The voices of an instrument: which notes sound, their pitch, pan and slides, and what is told to the host.

use std::sync::Arc;

use crate::Instrument;

/// The longest stretch rendered with one set of control values.
pub const STEP: usize = 32;

/// A note as its voice hears it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Note {
    pub key: u8,
    pub velocity: f32,
    /// The pitch now, in keys: slides, the host's tuning and the pitch bend included.
    pub pitch: f32,
    /// Still held.
    pub on: bool,
    /// How fast it was let go, 0..1; 0 while it is held.
    pub release: f32,
    /// How hard its key is pressed, 0..1, by itself or with the whole keyboard.
    pub pressure: f32,
    /// The note's own modulation X and Y, -1..1.
    pub x: f32,
    pub y: f32,
    /// The MIDI channel it came on, from 0: a note's colour.
    pub channel: u8,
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
    /// The modulation wheel, 0..1.
    pub wheel: f32,
    /// The pitch wheel, -1..1. A note's pitch has its bend already.
    pub pitch: f32,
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

/// How the notes of a chord come one after another ([`Sound::strum`]).
#[derive(Clone, Copy, Debug)]
pub struct Strum {
    /// From the first to the last, seconds.
    pub time: f32,
    pub way: Way,
    /// -1: quicker and quicker, 1: slower and slower.
    pub tension: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Up,
    Down,
    /// Up, then down with the next chord.
    Turns,
    Random,
}

/// Notes within this many seconds are one chord.
const CHORD: f32 = 0.03;

/// A note of the chord that is strummed.
struct Strummed {
    key: u8,
    id: Option<i32>,
    velocity: f32,
    /// Its place in a random order.
    chance: u32,
    played: bool,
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

/// What a step of an instrument's own clock plays.
#[derive(Clone, Copy, Debug)]
pub struct Beat {
    /// Keys and velocities, the first `count` of them.
    pub keys: [(u8, f32); 16],
    pub count: usize,
    /// How much of the step they are held; from 1 on they last into the next one.
    pub gate: f32,
}

impl Beat {
    pub const REST: Beat = Beat { keys: [(0, 0.0); 16], count: 0, gate: 0.0 };

    pub fn one(key: u8, velocity: f32, gate: f32) -> Beat {
        let mut b = Beat { count: 1, gate, ..Beat::REST };
        b.keys[0] = (key, velocity);
        b
    }
    pub fn add(&mut self, key: u8, velocity: f32) {
        if self.count < self.keys.len() {
            self.keys[self.count] = (key, velocity);
            self.count += 1;
        }
    }
}

/// The voice ids of notes the clock plays: this and the key. The host never hears of them.
const OWN: i32 = i32::MIN;

struct Held {
    key: u8,
    id: Option<i32>,
    velocity: f32,
    /// Let go, and played on by a clock that holds.
    gone: bool,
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
    /// Its own key's pressure.
    pressure: f32,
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
    /// The pitch wheel, -1..1.
    pub bend: f32,
    pub wheel: f32,
    /// Where the song is, beats.
    pub beat: f64,
    /// The last note's pitch, where a slide starts.
    last: Option<f32>,
    /// The notes held for the instrument's clock.
    chord: Vec<Held>,
    /// The clock's next step, the frames until it, and the frames until the last step's keys are let go.
    step: u32,
    due: f64,
    gate: Option<f64>,
    /// The keys the clock holds.
    own: Vec<u8>,
    /// The whole keyboard's pressure, 0..1.
    pub pressure: f32,
    /// The chord being strummed, when it began, and how many there were.
    strummed: Vec<Strummed>,
    began: u64,
    chords: u32,
    /// The MIDI channel of the newest note.
    channel: u8,
}

/// The most voices an instrument plays.
pub const MOST: usize = 48;

/// The sound of an instrument: what its voices share, and how one of them is made and rendered.
pub trait Sound: Send + 'static {
    type Voice: Send;
    /// What the instrument's text names, loaded (samples); `()` for an instrument without any.
    type Bank: Send + Sync + 'static;
    /// Whether voices play on when another bank comes (a drawn curve), instead of ending with the one before.
    const PLAYS_ON: bool = false;

    fn new(rate: f32) -> Self;
    /// Loads what `text` names. Never on the audio thread.
    fn load(_text: &str) -> Option<Self::Bank> {
        None
    }
    /// As [`Self::load`], with the bytes the project file holds for the plugin ([`Instrument::READS_FILE`]).
    fn load_from(text: &str, _file: &[u8]) -> Option<Self::Bank> {
        Self::load(text)
    }
    /// Plays `bank` from now on; gives the one before back, to be dropped elsewhere.
    fn take(&mut self, _bank: Option<Arc<Self::Bank>>) -> Option<Arc<Self::Bank>> {
        None
    }
    /// How far (0..1) the newest sound is through what the editor pictures.
    fn place(&self) -> f32 {
        0.0
    }
    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(32)
    }
    /// The pitch wheel's range, semitones.
    fn bend(&self, _c: &Ctx) -> f32 {
        2.0
    }
    /// The seconds step `index` of the instrument's own clock lasts (an arpeggiator, a sequencer); 0: it is off and
    /// notes play as they come.
    fn clock(&self, _c: &Ctx, _index: u32) -> f32 {
        0.0
    }
    /// What step `index` plays while `held` (keys and velocities, the newest last) are held.
    fn beat(&mut self, _c: &Ctx, _held: &[(u8, f32)], _index: u32) -> Beat {
        Beat::REST
    }
    /// The clock starts on the song's next step, not with the first note.
    fn waits(&self, _c: &Ctx) -> bool {
        false
    }
    /// The clock goes on with notes that are let go, until the next ones.
    fn holds(&self, _c: &Ctx) -> bool {
        false
    }
    /// Only a note played while another is held slides.
    fn slides_tied_only(&self, _c: &Ctx) -> bool {
        false
    }
    /// Slides run at an even speed: [`Sound::glide`] is the time of an octave.
    fn slides_evenly(&self, _c: &Ctx) -> bool {
        false
    }
    /// Seconds a slide between two notes takes (0: none).
    fn glide(&self, _c: &Ctx) -> f32 {
        0.0
    }
    /// A key pressed on MIDI channel 13 (a note of colour 13): `true` when it is not a note but steers the instrument.
    fn steer(&mut self, _key: u8, _c: &Ctx) -> bool {
        false
    }
    /// How a chord is spread; `None`: its notes come together.
    fn strum(&self, _c: &Ctx) -> Option<Strum> {
        None
    }
    fn start(&mut self, n: &Note, c: &Ctx) -> Self::Voice;
    /// A mono voice takes the next note; `legato`: its envelopes go on.
    fn follow(&mut self, _voice: &mut Self::Voice, _n: &Note, _c: &Ctx, _legato: bool) {}
    fn release(&mut self, _voice: &mut Self::Voice, _n: &Note) {}
    /// Adds at most [`STEP`] frames; `false` once the voice has ended.
    fn render(&mut self, voice: &mut Self::Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool;
    /// The effects after the voices.
    fn finish(&mut self, _c: &Ctx, _l: &mut [f32], _r: &mut [f32]) {}
    /// Gives `to` what the last stretch put on outputs beside the main one, after [`Sound::finish`]: the output, from
    /// 0, and its first `n` frames. One the host does not have goes into the main output.
    fn outputs(&mut self, _n: usize, _to: &mut dyn FnMut(usize, &[f32], &[f32])) {}
    /// The values from 0 to 1 it has for controller links ([`Instrument::CONTROLS`]); `None` leaves a link's target alone.
    fn controls(&self) -> &[Option<f32>] {
        &[]
    }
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
            channel: 0,
            wheel: 0.0,
            beat: 0.0,
            last: None,
            chord: Vec::with_capacity(128),
            step: 0,
            due: 0.0,
            gate: None,
            own: Vec::with_capacity(16),
            pressure: 0.0,
            strummed: Vec::with_capacity(128),
            began: 0,
            chords: 0,
        }
    }

    pub fn reset(&mut self) {
        self.slots.clear();
        self.held.clear();
        self.ended.clear();
        self.last = None;
        self.chord.clear();
        self.own.clear();
        self.strummed.clear();
        self.pressure = 0.0;
        (self.step, self.due, self.gate) = (0, 0.0, None);
        self.sound.reset();
    }

    pub fn has_voices(&self) -> bool {
        !self.slots.is_empty() || !self.chord.is_empty() || self.strummed.iter().any(|s| !s.played)
    }

    pub fn sounding(&self) -> impl Iterator<Item = u8> + '_ {
        self.slots.iter().filter(|s| s.note.on).map(|s| s.note.key)
    }

    pub fn take_ended(&mut self) -> std::vec::Drain<'_, (u8, Option<i32>)> {
        self.ended.drain(..)
    }

    fn end(ended: &mut Vec<(u8, Option<i32>)>, key: u8, id: Option<i32>) {
        if ended.len() < ended.capacity() && id.is_none_or(|i| i >= OWN + 128) {
            ended.push((key, id));
        }
    }

    fn ctx<'a>(&self, v: &'a [i32]) -> Ctx<'a> {
        Ctx { v, rate: self.rate, tempo: self.tempo, time: self.time, wheel: self.wheel, pitch: self.bend }
    }

    /// As [`Voices::note_on`], for a note on MIDI channel `channel` (from 0).
    pub fn note_from(&mut self, channel: u8, key: u8, velocity: f32, id: Option<i32>, v: &[i32]) {
        self.channel = channel;
        if channel != 12 {
            return self.note_on(key, velocity, id, v);
        }
        let c = Ctx { v, rate: self.rate, tempo: self.tempo, time: self.time, wheel: self.wheel, pitch: self.bend };
        if self.sound.steer(key, &c) {
            Self::end(&mut self.ended, key, id);
        } else if self.sound.strum(&c).is_some() {
            // A note of this colour is not part of the chord that is strummed.
            self.start(key, velocity, id, v);
        } else {
            self.note_on(key, velocity, id, v);
        }
    }

    pub fn note_on(&mut self, key: u8, velocity: f32, id: Option<i32>, v: &[i32]) {
        if self.sound.clock(&self.ctx(v), 0) > 0.0 {
            // New notes after all are let go take a held chord's place.
            if self.chord.iter().all(|h| h.gone) {
                let first = self.chord.is_empty();
                self.chord.clear();
                if first {
                    let c = self.ctx(v);
                    let step = f64::from(self.sound.clock(&c, 0));
                    let frames = step * f64::from(self.rate);
                    let steps = self.beat * 60.0 / f64::from(self.tempo) / step;
                    (self.step, self.due) = (0, if self.sound.waits(&c) { (steps.ceil() - steps) * frames } else { 0.0 });
                }
            }
            if self.chord.len() == self.chord.capacity() {
                let h = self.chord.remove(0);
                if !h.gone {
                    Self::end(&mut self.ended, h.key, h.id);
                }
            }
            self.chord.push(Held { key, id, velocity, gone: false });
            return;
        }
        if self.sound.strum(&self.ctx(v)).is_some() {
            if self.strummed.is_empty() || self.time - self.began > (CHORD * self.rate) as u64 {
                // What is left of the chord before is played now.
                self.strike(v, |_, _| true);
                self.strummed.clear();
                (self.began, self.chords) = (self.time, self.chords.wrapping_add(1));
            }
            if self.strummed.len() < self.strummed.capacity() {
                let chance = (u32::from(key) + 1).wrapping_mul(self.chords.wrapping_mul(0x9e37_79b9) | 1).rotate_left(13);
                let chance = chance.wrapping_mul(0x85eb_ca6b);
                self.strummed.push(Strummed { key, id, velocity, chance, played: false });
                return;
            }
        }
        self.start(key, velocity, id, v);
    }

    /// Starts the notes of the chord whose turn it is, by their place in it and how many there are.
    fn strike(&mut self, v: &[i32], due: impl Fn(usize, &[Strummed]) -> bool) {
        for k in 0..self.strummed.len() {
            if !self.strummed[k].played && due(k, &self.strummed) {
                self.strummed[k].played = true;
                let Strummed { key, id, velocity, .. } = self.strummed[k];
                self.start(key, velocity, id, v);
            }
        }
    }

    /// Goes on with the chord that is strummed.
    fn strum(&mut self, v: &[i32]) {
        if self.strummed.iter().all(|s| s.played) {
            return;
        }
        let Some(how) = self.sound.strum(&self.ctx(v)) else { return self.strike(v, |_, _| true) };
        let since = (self.time - self.began) as f32 / self.rate;
        let down = how.way == Way::Down || how.way == Way::Turns && self.chords % 2 == 0;
        self.strike(v, |k, all| {
            let place = |s: &Strummed| match how.way {
                Way::Random => s.chance,
                _ if down => 127 - u32::from(s.key.min(127)),
                _ => u32::from(s.key),
            };
            let before = all.iter().filter(|s| place(s) < place(&all[k])).count();
            let x = before as f32 / (all.len() - 1).max(1) as f32;
            since >= how.time * x.powf(4f32.powf(-how.tension))
        });
    }

    fn start(&mut self, key: u8, velocity: f32, id: Option<i32>, v: &[i32]) {
        let c = self.ctx(v);
        let bend = self.bend * self.sound.bend(&c);
        let mode = self.sound.mode(&c);
        let slide = self.sound.glide(&c) > 0.0;
        self.count += 1;
        let note = Note { key, velocity, pitch: f32::from(key) + bend, on: true, pressure: self.pressure, channel: self.channel, ..Note::default() };
        let tied = self.slots.iter().any(|s| s.note.on);
        let slide = slide && (tied || !self.sound.slides_tied_only(&c));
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
            self.held.push(Held { key, id, velocity, gone: false });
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
                (s.note, s.id, s.tuning, s.pan, s.pressure) = (note, id, 0.0, 0.0, 0.0);
                self.sound.follow(&mut s.voice, &note, &c, legato);
                return;
            }
        }
        let voice = self.sound.start(&note, &c);
        self.slots.push(Slot { voice, note, id, glide: from, tuning: 0.0, pan: 0.0, age: self.count, pressure: 0.0 });
    }

    fn matches(key: u8, id: Option<i32>, k: u8, i: Option<i32>) -> bool {
        match (id, i) {
            (Some(a), Some(b)) => a == b,
            _ => key == k,
        }
    }

    /// As [`Voices::note_off`], let go as fast as `release` (0..1).
    pub fn note_up(&mut self, key: u8, id: Option<i32>, release: f32, v: &[i32]) {
        for s in self.slots.iter_mut().filter(|s| s.note.on && Self::matches(key, id, s.note.key, s.id)) {
            s.note.release = release;
        }
        self.note_off(key, id, v);
    }

    pub fn note_off(&mut self, key: u8, id: Option<i32>, v: &[i32]) {
        // A note let go before its turn in the chord is not heard.
        if let Some(at) = self.strummed.iter().position(|s| !s.played && Self::matches(key, id, s.key, s.id)) {
            let s = self.strummed.remove(at);
            Self::end(&mut self.ended, s.key, s.id);
            return;
        }
        if let Some(at) = self.chord.iter().rposition(|h| !h.gone && Self::matches(key, id, h.key, h.id)) {
            Self::end(&mut self.ended, self.chord[at].key, self.chord[at].id);
            if self.sound.holds(&self.ctx(v)) {
                self.chord[at].gone = true;
            } else {
                self.chord.remove(at);
            }
            if self.chord.is_empty() {
                self.let_go(v);
            }
            return;
        }
        self.stop(key, id, v);
    }

    /// The clock's keys are let go.
    fn let_go(&mut self, v: &[i32]) {
        self.gate = None;
        while let Some(key) = self.own.pop() {
            self.stop(key, Some(OWN + i32::from(key)), v);
        }
    }

    /// Runs the clock to the present; the frames until it wants to be asked again.
    fn tick(&mut self, v: &[i32]) -> usize {
        if !self.sound.holds(&self.ctx(v)) && self.chord.iter().any(|h| h.gone) {
            self.chord.retain(|h| !h.gone);
            if self.chord.is_empty() {
                self.let_go(v);
            }
        }
        if self.chord.is_empty() {
            return STEP;
        }
        if self.sound.clock(&self.ctx(v), self.step) <= 0.0 {
            self.let_go(v);
            return STEP;
        }
        if self.gate.is_some_and(|g| g < 0.5) {
            self.let_go(v);
        }
        if self.due < 0.5 {
            let mut held = [(0u8, 0.0f32); 32];
            let n = self.chord.len().min(32);
            for (to, h) in held.iter_mut().zip(&self.chord[self.chord.len() - n..]) {
                *to = (h.key, h.velocity);
            }
            let c = self.ctx(v);
            let frames = (f64::from(self.sound.clock(&c, self.step)) * f64::from(self.rate)).max(16.0);
            let beat = self.sound.beat(&c, &held[..n], self.step);
            // Keys of a step that lasts into this one are let go after the new ones start, so a mono voice ties them.
            let before = std::mem::take(&mut self.own);
            let mut own = [255u8; 16];
            for (to, k) in own.iter_mut().zip(&before) {
                *to = *k;
            }
            self.own = before;
            self.own.clear();
            let same = |k: u8| own.contains(&k) && beat.keys[..beat.count].iter().any(|b| b.0 == k);
            for &(key, velocity) in &beat.keys[..beat.count] {
                // A key that goes on in the next step is one long note.
                if !same(key) {
                    self.start(key, velocity, Some(OWN + i32::from(key)), v);
                }
                if !self.own.contains(&key) {
                    self.own.push(key);
                }
            }
            for key in own.into_iter().filter(|&k| k != 255 && !same(k)) {
                self.stop(key, Some(OWN + i32::from(key)), v);
            }
            self.gate = (beat.count > 0 && beat.gate < 1.0).then_some((frames * f64::from(beat.gate)).max(16.0));
            self.due += frames;
            self.step = self.step.wrapping_add(1);
        }
        let next = self.gate.map_or(self.due, |g| g.min(self.due));
        (next.round() as usize).clamp(1, STEP)
    }

    fn stop(&mut self, key: u8, id: Option<i32>, v: &[i32]) {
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
                        s.note = Note { key: h.key, velocity: h.velocity, pitch: f32::from(h.key), on: true, release: 0.0, ..s.note };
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
        self.strummed.retain(|s| {
            if s.key == key && !s.played {
                Self::end(ended, s.key, s.id);
            }
            s.key != key
        });
        self.chord.retain(|h| {
            if h.key == key && !h.gone {
                Self::end(ended, h.key, h.id);
            }
            h.key != key
        });
        self.slots.retain(|s| {
            if s.note.key == key {
                Self::end(ended, s.note.key, s.id);
            }
            s.note.key != key
        });
    }

    /// Every note is let go.
    pub fn all_off(&mut self) {
        for h in self.chord.drain(..).filter(|h| !h.gone) {
            Self::end(&mut self.ended, h.key, h.id);
        }
        for s in self.strummed.drain(..).filter(|s| !s.played) {
            Self::end(&mut self.ended, s.key, s.id);
        }
        self.own.clear();
        self.gate = None;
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

    /// How hard one key is pressed.
    pub fn press(&mut self, key: u8, id: Option<i32>, pressure: f32) {
        for s in self.slots.iter_mut().filter(|s| Self::matches(key, id, s.note.key, s.id)) {
            s.pressure = pressure;
        }
    }

    /// A note's own modulation X (0) or Y (1), -1..1.
    pub fn modulate(&mut self, key: u8, id: Option<i32>, which: usize, value: f32) {
        for s in self.slots.iter_mut().filter(|s| Self::matches(key, id, s.note.key, s.id)) {
            *[&mut s.note.x, &mut s.note.y][which] = value.clamp(-1.0, 1.0);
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
        self.render_ports(l, r, v, &mut |_, _, _, _| false);
    }

    /// As [`Voices::render`]; `port` takes what goes to another output, at a frame of the block, or says it can't.
    pub fn render_ports(&mut self, l: &mut [f32], r: &mut [f32], v: &[i32], port: &mut dyn FnMut(usize, usize, &[f32], &[f32]) -> bool) {
        let mut at = 0;
        while at < l.len() {
            self.strum(v);
            let n = self.tick(v).min(l.len() - at);
            let c = self.ctx(v);
            let bend = self.bend * self.sound.bend(&c);
            let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
            let glide = self.sound.glide(&c);
            // Two thirds of the way in a third of the time.
            let near = if glide > 0.0 { 1.0 - (-3.0 * n as f32 / (glide * self.rate)).exp() } else { 1.0 };
            let even = if glide > 0.0 && self.sound.slides_evenly(&c) { 12.0 * n as f32 / (glide * self.rate) } else { 0.0 };
            let mut k = 0;
            while k < self.slots.len() {
                let s = &mut self.slots[k];
                let way = f32::from(s.note.key) - s.glide;
                s.glide += if even > 0.0 { way.clamp(-even, even) } else { way * near };
                s.note.pitch = s.glide + s.tuning + bend;
                s.note.pressure = s.pressure.max(self.pressure);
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
            self.sound.outputs(n, &mut |k, x, y| {
                if !port(k, at, x, y) {
                    for i in 0..n {
                        a[i] += x[i];
                        b[i] += y[i];
                    }
                }
            });
            for i in 0..n {
                l[at + i] += a[i];
                r[at + i] += b[i];
            }
            self.due -= n as f64;
            if let Some(g) = &mut self.gate {
                *g -= n as f64;
            }
            self.beat += n as f64 / f64::from(self.rate) * f64::from(self.tempo) / 60.0;
            self.time += n as u64;
            at += n;
        }
    }
}
