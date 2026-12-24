// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Zones: a sampler that plays recordings spread over the keyboard and the velocities ([`crate::bank`]), with two
//! filters, two envelopes, an LFO and effects.
//!
//! It stands in for FL's DirectWave and its free player, and follows the manual page. The saved state of the original
//! has no public layout, but it names its program or its recordings: where those lie on this computer they are played,
//! with the ranges their names give. Where they don't, an instrument of the starter library with a like name plays.
//! One set of controls goes for every zone here; the original can have one for each.

use std::sync::Arc;

use crate::bank::{resolve, Bank, Hold, Play, Way, Zone, LAYERS};
use crate::def::{def, hertz, line, mid, names, pct, sec, semis, switch, synced, time, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, sine, sway, Adsr, Chorus, Crusher, Echo, Env, Noise, Phase, Room, Svf, Tuned};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const TUNE: usize = 0;
const FINE: usize = 1;
const START: usize = 2;
const PROGRAM: usize = 3;
const LOOP: usize = 4;
const REVERSE: usize = 5;
const FILTER: [usize; 2] = [6, 10];
const PARALLEL: usize = 14;
const AMP: usize = 15;
const ENV: usize = 19;
const LFO_RATE: usize = 23;
const LFO_DELAY: usize = 24;
const LFO_SHAPE: usize = 25;
const LFO_FREE: usize = 26;
const ENV_FILTER: usize = 27;
const ENV_PITCH: usize = 28;
const LFO_FILTER: usize = 29;
const LFO_PITCH: usize = 30;
const LFO_LEVEL: usize = 31;
const VEL_LEVEL: usize = 32;
const VEL_FILTER: usize = 33;
const KEY_FILTER: usize = 34;
const RING: usize = 35;
const CRUSH: usize = 37;
const DRIVE: usize = 38;
const MODE: usize = 39;
const GLIDE: usize = 40;
const DELAY: usize = 41;
const BOUNCE: usize = 44;
const CHORUS: usize = 45;
const REVERB: usize = 48;
const PAN: usize = 51;
const VOLUME: usize = 52;

const LOOPS: [&str; 6] = ["As the file", "Off", "Forward", "Sustained", "Bounce", "One shot"];
const FILTERS: [&str; 6] = ["Off", "Low", "High", "Band", "Notch", "Vowel"];

/// 0.02 to 40 Hz.
fn slow(v: i32) -> f64 {
    0.02 * 2000f64.powf(f64::from(v) / 1000.0)
}

/// 1 Hz to 5 kHz.
fn ring(v: i32) -> f64 {
    5000f64.powf(f64::from(v) / 1000.0)
}

const DEFS: [Def; 53] = [
    semis("tune", "Tune", "TUNE", 48, 0),
    def("fine", "Fine tune", "FINE", Unit::Cents(1), (-100, 100), 0),
    pct("start", "Start", "START", 0),
    def("program", "Program", "PROGRAM", Unit::Count, (1, 512), 1),
    def("loop", "Loop", "", Unit::Listed(&LOOPS), (0, 5), 0),
    switch("reverse", "Reverse", "REVERSE", false),
    names("filter_1", "Filter 1 type", &FILTERS, 0),
    hertz("cutoff_1", "Filter 1 frequency", "FREQ", 800),
    pct("emphasis_1", "Filter 1 emphasis", "EMPH", 100),
    pct("shape_1", "Filter 1 shape", "SHAPE", 0),
    names("filter_2", "Filter 2 type", &FILTERS, 0),
    hertz("cutoff_2", "Filter 2 frequency", "FREQ", 200),
    pct("emphasis_2", "Filter 2 emphasis", "EMPH", 100),
    pct("shape_2", "Filter 2 shape", "SHAPE", 0),
    switch("parallel", "Filters side by side", "PARALLEL", false),
    time("attack", "Amp attack", "A", 0),
    time("decay", "Amp decay", "D", 400),
    pct("sustain", "Amp sustain", "S", 1000),
    time("release", "Amp release", "R", 340),
    time("env_attack", "Envelope attack", "A", 0),
    time("env_decay", "Envelope decay", "D", 400),
    pct("env_sustain", "Envelope sustain", "S", 0),
    time("env_release", "Envelope release", "R", 340),
    def("lfo_rate", "LFO rate", "RATE", Unit::Hertz(slow), (0, 1000), 720),
    time("lfo_attack", "LFO attack", "ATTACK", 0),
    names("lfo_shape", "LFO shape", &["Triangle", "Saw", "Square", "Sine", "Random"], 3),
    switch("lfo_free", "LFO runs on between notes", "FREE", false),
    mid("env_filter", "Envelope to filter", "ENV", 0),
    mid("env_pitch", "Envelope to pitch", "ENV PITCH", 0),
    mid("lfo_filter", "LFO to filter", "LFO", 0),
    mid("lfo_pitch", "LFO to pitch", "LFO PITCH", 0),
    mid("lfo_level", "LFO to level", "LFO AMP", 0),
    mid("velocity_level", "Velocity to level", "VEL AMP", 700),
    mid("velocity_filter", "Velocity to filter", "VEL", 0),
    mid("key_filter", "Key to filter", "KEY", 0),
    def("ring_rate", "Ring modulation rate", "RING", Unit::Hertz(ring), (0, 1000), 700),
    pct("ring_mix", "Ring modulation mix", "MIX", 0),
    pct("crush", "Decimator and quantizer", "CRUSH", 0),
    pct("drive", "Drive", "DRIVE", 0),
    names("mode", "Play mode", &["Poly", "Mono", "Legato"], 0),
    time("glide", "Glide", "GLIDE", 0),
    synced("delay_time", "Delay time", 6),
    pct("delay_feedback", "Delay feedback", "FEEDBK", 350),
    pct("delay_mix", "Delay mix", "MIX", 0),
    switch("delay_bounce", "Delay bounces", "BOUNCE", true),
    pct("chorus_rate", "Chorus rate", "RATE", 250),
    pct("chorus_depth", "Chorus depth", "DEPTH", 400),
    pct("chorus_mix", "Chorus mix", "MIX", 0),
    pct("reverb_room", "Reverb room", "ROOM", 500),
    time("reverb_decay", "Reverb decay", "DECAY", 600),
    pct("reverb_mix", "Reverb mix", "MIX", 0),
    mid("pan", "Pan", "PAN", 0),
    pct("volume", "Volume", "VOLUME", 700),
];

fn show(raw: &[u8]) -> (String, String) {
    let text = state::text(raw, DEFS.len());
    let status = if text.is_empty() {
        "A folder, SoundFont, SFZ or audio file. Until one is chosen a built-in sound plays"
    } else if resolve(text).is_none() && resolve(text.trim_end_matches(".dwp")).is_none() {
        "Not found on this computer: a built-in sound plays"
    } else {
        "A folder, SoundFont, SFZ or audio file"
    };
    (text.into(), status.into())
}

const PAGE: Page = Page {
    name: "Lemon Zones",
    word: "ZONES",
    about: "Lemon Studio's multisample player",
    secs: &[
        line("ZONES", 2, 6),
        sec("FILTER 1", 2, 4),
        sec("FILTER 2", 2, 5),
        line("AMP", 1, 4),
        sec("ENVELOPE", 1, 4),
        sec("LFO", 1, 4),
        line("TO FILTER, PITCH AND LEVEL", 1, 8),
        sec("COLOR", 1, 4),
        line("PLAY", 1, 2),
        sec("DELAY", 1, 4),
        sec("CHORUS", 1, 3),
        line("REVERB", 1, 3),
        sec("OUT", 1, 2),
    ],
    picture: None,
    text: Some(crate::def::Line { id: lemon_small_fx::PROGRAM_FILE, heading: "FILE OR FOLDER", show, edit: |raw, text| state::with_text(raw, DEFS.len(), text) }),
};

/// The starter library's instrument whose sound a name suggests.
pub fn like(name: &str) -> &'static str {
    const WORDS: [(&str, &str); 34] = [
        ("rhodes", "Tine Electric Piano"), ("e-piano", "Tine Electric Piano"), ("epiano", "Tine Electric Piano"), ("electric piano", "Tine Electric Piano"),
        ("wurl", "Reed Electric Piano"), ("felt", "Felt Piano"), ("piano", "Studio Piano"), ("grand", "Studio Piano"), ("organ", "Drawbar Organ"),
        ("vibra", "Vibraphone"), ("vibes", "Vibraphone"), ("bell", "Music Box"), ("music box", "Music Box"), ("celest", "Music Box"),
        ("marimba", "Marimba"), ("xylo", "Marimba"), ("kalimba", "Marimba"), ("upright", "Upright Bass"), ("acoustic bass", "Upright Bass"), ("double bass", "Upright Bass"),
        ("pick", "Pick Bass"), ("slap", "Finger Bass"), ("808", "Analog Bass"), ("sub", "Analog Bass"), ("synth bass", "Analog Bass"), ("bass", "Finger Bass"),
        ("nylon", "Nylon Guitar"), ("classic", "Nylon Guitar"), ("guitar", "Steel Guitar"), ("harp", "Nylon Guitar"),
        ("choir", "Choir"), ("vox", "Choir"), ("voice", "Choir"), ("strin", "String Ensemble"),
    ];
    let name = name.to_lowercase();
    WORDS.iter().find(|w| name.contains(w.0)).map_or("Tine Electric Piano", |w| w.1)
}

pub struct Sampler {
    bank: Option<Arc<Arc<Bank>>>,
    noise: Noise,
    count: u32,
    last: [u16; 100],
    lfo: Phase,
    crusher: Crusher,
    chorus: Chorus,
    echo: Echo,
    room: Room,
}

pub struct Voice {
    plays: [Option<Play>; LAYERS],
    amp: Env,
    env: Env,
    svf: [[Svf; 4]; 2],
    lfo: Phase,
    ring: Phase,
    held: f32,
    t: f32,
    quiet: f32,
    release: f32,
}

impl Sampler {
    fn way(c: &Ctx) -> Way {
        Way {
            hold: match c.v[LOOP] {
                1 => Some(Hold::Off),
                2 | 4 => Some(Hold::Loop),
                3 => Some(Hold::Sustain),
                5 => Some(Hold::Shot),
                _ => None,
            },
            bounce: c.v[LOOP] == 4,
            backward: c.on(REVERSE),
            from: c.n(START),
        }
    }

    fn program(bank: &Bank, c: &Ctx) -> usize {
        // Past the last program the last one plays.
        (c.v[PROGRAM].max(1) as usize - 1).min(bank.programs.len().saturating_sub(1))
    }

    fn strike(&mut self, n: &Note, c: &Ctx) -> [Option<Play>; LAYERS] {
        let mut plays = [None; LAYERS];
        if let Some(bank) = &self.bank {
            let program = Self::program(bank, c);
            let (count, at) = bank.pick(program, n.key, n.velocity, self.count, &mut self.last, &mut self.noise);
            for (p, &z) in plays.iter_mut().zip(&at[..count]) {
                *p = Some(Play::new(z, &bank.programs[program].zones[z], &Self::way(c)));
            }
        }
        self.count = self.count.wrapping_add(1);
        plays
    }

    /// One of the two filters over a block.
    fn filter(svf: &mut [Svf; 4], kind: i32, share: f32, emphasis: f32, shape: f32, rate: f32, l: &mut [f32], r: &mut [f32]) {
        if kind == 0 {
            return;
        }
        let share = share.clamp(0.0, 1.0);
        let t = Tuned::new(20.0 * 1000f32.powf(share), emphasis * 0.96, rate);
        // The vowels from "oo" over "ah" to "ee": two humps.
        let vowel = [(300.0, 800.0), (500.0, 900.0), (780.0, 1200.0), (480.0, 1900.0), (290.0, 2300.0)];
        let at = share * 3.999;
        let (i, f) = (at as usize, at.fract());
        let hump = |k: usize| {
            let of = |v: (f32, f32)| if k == 0 { v.0 } else { v.1 };
            Tuned::new(of(vowel[i]) + (of(vowel[i + 1]) - of(vowel[i])) * f, 0.75 + 0.2 * emphasis, rate)
        };
        let humps = (hump(0), hump(1));
        for (c, x) in [l, r].into_iter().enumerate() {
            for x in x {
                let y = if kind == 5 {
                    0.6 * svf[c].step(*x, &humps.0).1 + 0.45 * svf[c + 2].step(*x, &humps.1).1
                } else {
                    let (low, band, high) = svf[c].step(*x, &t);
                    match kind {
                        1 => low,
                        2 => high,
                        3 => band,
                        _ => low + high,
                    }
                };
                *x = if shape > 0.0 { (drive(y, shape) * 1.1).clamp(-0.95, 0.95) } else { y };
            }
        }
    }
}

impl Sound for Sampler {
    type Voice = Voice;
    type Bank = Arc<Bank>;

    fn new(rate: f32) -> Sampler {
        Sampler {
            bank: None,
            noise: Noise::new(3),
            count: 0,
            last: [0; 100],
            lfo: Phase(0.0),
            crusher: Crusher::default(),
            chorus: Chorus::new(rate),
            echo: Echo::new(rate),
            room: Room::new(rate),
        }
    }

    fn load(text: &str) -> Option<Arc<Bank>> {
        let own = || Bank::starter(like(text));
        if text.is_empty() { own() } else { Bank::open(text).ok().or_else(own) }
    }

    fn take(&mut self, bank: Option<Arc<Arc<Bank>>>) -> Option<Arc<Arc<Bank>>> {
        std::mem::replace(&mut self.bank, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        [Mode::Poly(48), Mode::Mono, Mode::Legato][c.v[MODE].clamp(0, 2) as usize]
    }

    fn glide(&self, c: &Ctx) -> f32 {
        c.secs(GLIDE)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        let plays = self.strike(n, c);
        let release = self.bank.as_ref().map_or(0.0, |b| {
            let zones = &b.programs.get(Self::program(b, c)).map_or(&[][..], |p| &p.zones);
            plays.iter().flatten().map(|p| zones[p.zone].release).fold(0.0, f32::max)
        });
        Voice {
            plays,
            amp: Env::default(),
            env: Env::default(),
            svf: Default::default(),
            lfo: Phase(0.0),
            ring: Phase(0.0),
            held: self.noise.next(),
            t: 0.0,
            quiet: 0.0,
            release,
        }
    }

    fn follow(&mut self, v: &mut Voice, n: &Note, c: &Ctx, legato: bool) {
        // Legato goes on in the recording that sounds, while one does.
        if !legato || v.plays.iter().flatten().all(Play::done) {
            v.plays = self.strike(n, c);
            v.amp = Env::default();
            v.env.retrigger();
            v.t = 0.0;
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let Some(bank) = self.bank.clone() else { return false };
        let Some(program) = bank.programs.get(Self::program(&bank, c)) else { return false };
        let len = l.len();
        let dt = 1.0 / c.rate;
        let span = len as f32 * dt;
        let step = slow(c.v[LFO_RATE]) as f32 * span;
        let t = if c.on(LFO_FREE) { self.lfo.0 } else { v.lfo.0 };
        if v.lfo.0 + step >= 1.0 {
            v.held = self.noise.next();
        }
        v.lfo.step(step);
        let lfo = sway(c.v[LFO_SHAPE], t, v.held) * (v.t / c.secs(LFO_DELAY).max(1e-3)).min(1.0);
        let env = Adsr { attack: c.secs(ENV), hold: 0.0, decay: c.secs(ENV + 1), sustain: c.n(ENV + 2), release: c.secs(ENV + 3) };
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        let env = v.env.level();
        let pitch = n.pitch + c.v[TUNE] as f32 + c.v[FINE] as f32 / 100.0 + 24.0 * c.n(ENV_PITCH) * env + 4.0 * c.n(LFO_PITCH) * lfo;
        let way = Self::way(c);
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        let (mut alive, mut shot) = (false, false);
        for p in v.plays.iter_mut().flatten() {
            // Another program or file since the note began: its zones are gone.
            let Some(z) = program.zones.get(p.zone).filter(|_| !p.done()) else { continue };
            p.add(z, &way, pitch, n.on, c.rate, &mut a[..len], &mut b[..len]);
            alive |= !p.done();
            shot |= Self::shot(z, &way);
        }
        let to_filter = c.n(ENV_FILTER) * env * 0.7 + c.n(LFO_FILTER) * lfo * 0.3 + c.n(VEL_FILTER) * (n.velocity - 0.5) * 0.6 + c.n(KEY_FILTER) * (n.pitch - 60.0) / 120.0;
        let (a, b) = (&mut a[..len], &mut b[..len]);
        let mut second = None;
        if c.on(PARALLEL) && c.v[FILTER[1]] != 0 {
            let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
            x[..len].copy_from_slice(a);
            y[..len].copy_from_slice(b);
            second = Some((x, y));
        }
        for (k, at) in FILTER.into_iter().enumerate() {
            let (x, y) = match &mut second {
                Some((x, y)) if k == 1 => (&mut x[..len], &mut y[..len]),
                _ => (&mut *a, &mut *b),
            };
            Self::filter(&mut v.svf[k], c.v[at], c.n(at + 1) + to_filter, c.n(at + 2), c.n(at + 3), c.rate, x, y);
        }
        if let Some((x, y)) = second {
            for i in 0..len {
                a[i] = 0.5 * (a[i] + x[i]);
                b[i] = 0.5 * (b[i] + y[i]);
            }
        }
        // A file's own release is heard where it is the longer one.
        let amp = Adsr { attack: c.secs(AMP), hold: 0.0, decay: c.secs(AMP + 1), sustain: c.n(AMP + 2), release: c.secs(AMP + 3).max(v.release) };
        let velocity = c.n(VEL_LEVEL);
        let gain = if velocity >= 0.0 { 1.0 - velocity * (1.0 - n.velocity) } else { 1.0 + velocity * n.velocity } * (1.0 + 0.5 * c.n(LFO_LEVEL) * (lfo - c.n(LFO_LEVEL).signum()));
        let (mix, ring_step) = (c.n(RING + 1), ring(c.v[RING]) as f32 * dt);
        let mut loud = 0.0f32;
        for i in 0..len {
            let e = if shot { v.amp.level().max((v.t * 2000.0).min(1.0)) } else { v.amp.step(&amp, dt) } * gain;
            let m = 1.0 - mix + mix * sine(v.ring.step(ring_step));
            l[i] += a[i] * e * m;
            r[i] += b[i] * e * m;
            loud = loud.max((a[i] * e).abs()).max((b[i] * e).abs());
            v.t += dt;
        }
        v.quiet = if loud > 1e-5 { 0.0 } else { v.quiet + span };
        // A filter's ring after the recording's end is heard out.
        (alive || v.quiet < 0.05) && (shot || !v.amp.done())
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        self.lfo.step(slow(c.v[LFO_RATE]) as f32 * l.len() as f32 / c.rate);
        self.crusher.run(l, r, c.n(CRUSH));
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x = drive(*x, c.n(DRIVE));
        }
        if c.v[CHORUS + 2] > 0 {
            self.chorus.run(l, r, 0.05 + 5.0 * c.n(CHORUS), c.n(CHORUS + 1), c.n(CHORUS + 2));
        }
        if c.v[DELAY + 2] > 0 {
            self.echo.run(l, r, crate::def::length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1), 8000.0, c.n(DELAY + 2), c.on(BOUNCE));
        }
        if c.v[REVERB + 2] > 0 {
            self.room.run(l, r, c.secs(REVERB + 1).max(0.1), 0.3 + 1.7 * c.n(REVERB), 7000.0, c.n(REVERB + 2));
        }
        let pan = c.n(PAN);
        let g = c.n(VOLUME) * 1.4;
        for (x, y) in l.iter_mut().zip(r) {
            *x *= g * (1.0 - pan).min(1.0);
            *y *= g * (1.0 + pan).min(1.0);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let echo = if c.v[DELAY + 2] > 0 { crate::mini::echo_tail(crate::def::length(c.v[DELAY], c.tempo), 0.95 * c.n(DELAY + 1)) } else { 0.0 };
        let room = if c.v[REVERB + 2] > 0 { c.secs(REVERB + 1) * 1.2 } else { 0.0 };
        echo.max(room) + 0.1
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echo.clear();
        self.room.clear();
    }
}

impl Sampler {
    fn shot(z: &Zone, way: &Way) -> bool {
        way.hold.unwrap_or(z.hold) == Hold::Shot
    }
}

/// The path among a state's words that says most: a program, a bank of sounds, or the folder of its recordings.
fn path_in(words: &[String]) -> Option<String> {
    let ends = |w: &str, kinds: &[&str]| kinds.iter().any(|k| w.to_ascii_lowercase().ends_with(k));
    let looks = |w: &&String| w.contains(['\\', '/']);
    if let Some(w) = words.iter().filter(looks).find(|w| ends(w, &[".dwp", ".sf2", ".sfz"])) {
        return Some(w.clone());
    }
    let files: Vec<&String> = words.iter().filter(looks).filter(|w| ends(w, &[".wav", ".flac", ".wv", ".ogg", ".aif", ".aiff", ".mp3"])).collect();
    let first = files.first()?;
    // Several recordings of one folder are its zones.
    let folder = |w: &str| w.rfind(['\\', '/']).map(|i| w[..i].to_string());
    let own = folder(first)?;
    Some(if files.iter().any(|w| w != first) && files.iter().all(|w| folder(w).as_ref() == Some(&own)) { own } else { (*first).clone() })
}

instrument!(Zones, Sampler, PAGE, DEFS, "lemon-zones", b"LemonStudioZones", [Sampler], &["DirectWave", "DirectWave Player"],
    fn guess(words: &[String], _v: &mut [i32], text: &mut String) {
        *text = path_in(words).unwrap_or_default();
    }
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_names_its_recordings() {
        let find = |w: &[&str]| path_in(&w.iter().map(|w| w.to_string()).collect::<Vec<_>>());
        assert_eq!(find(&["noise", r"C:\Sounds\Strings.dwp", r"C:\Sounds\a_C5.wav"]).as_deref(), Some(r"C:\Sounds\Strings.dwp"));
        assert_eq!(find(&[r"C:\Sounds\a_C5.wav", r"C:\Sounds\a_C6.wav"]).as_deref(), Some(r"C:\Sounds"));
        assert_eq!(find(&[r"C:\Sounds\a_C5.wav"]).as_deref(), Some(r"C:\Sounds\a_C5.wav"));
        assert_eq!(find(&["DirectWave", "Zone 1"]), None);
    }

    #[test]
    fn a_name_finds_a_like_instrument() {
        assert_eq!(like(r"C:\DirectWave\Grand Piano.dwp"), "Studio Piano");
        assert_eq!(like("Solo Strings"), "String Ensemble");
        assert!(like("") == "Tine Electric Piano" && os_library::instruments::instrument(like("")).is_some());
    }
}
