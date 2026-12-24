// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Acid: a bass line machine. One oscillator between square and saw, a resonant ladder filter with its short
//! envelope, accents and slides, a sixteen-step sequence, a hard distortion, delay and reverb.
//!
//! It plays the channels of FL's Transistor Bass, whose manual page its controls follow: a velocity of 100 and more is
//! an accent, overlapping notes slide. Its 128 programs are not here: an instance holds one patch and one sequence, a
//! line of text. The saved state's layout is not public, so a file's bytes are kept and its sound is not read.

use std::sync::Arc;

use super::{count, room_time, table, times, Edged, Ladder, Pass, Rung};
use crate::def::{hertz, line, mid, names, pct, switch, tab, Page};
use crate::instrument;
use crate::parts::{key_hz, sine, smooth, Line, Phase, Pole, Room};
use crate::state;
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

table! {
    TUNE = mid("tuning", "Tuning", "TUNING", 0),
    P303 = switch("fixed_pulse", "Fixed pulse", "FIXED PW", true),
    WAVE = pct("waveform", "Square to saw", "WAVE", 1000),
    CUT = pct("cutoff", "Cutoff", "CUTOFF", 400),
    RES = pct("resonance", "Resonance", "RES", 700),
    ENV = pct("env_mod", "Envelope to cutoff", "ENV MOD", 500),
    DECAY = times("decay", "Decay", "DECAY", decay, 400),
    ACCENT = pct("accent", "Accent", "ACCENT", 600),
    VOLUME = pct("volume", "Volume", "VOLUME", 750),
    RANGE = names("cutoff_range", "Cutoff range", &["Extended", "Original"], 1),
    HP = hertz("high_pass", "High pass", "HP", 120),
    MIN_DECAY = times("min_decay", "Shortest decay, for accents", "MIN DEC", decay, 0),
    KEY = mid("key_follow", "Key to cutoff", "KEY", 0),
    LFO_PW = pct("lfo_to_width", "LFO to pulse width", "LFO-PW", 0),
    LFO_RATE = super::rate("lfo_rate", "LFO rate", "LFO RATE", 300),
    PW = pct("width", "Pulse width", "PW", 660),
    SMOOTH = pct("vca_smooth", "Volume smoothing", "SMOOTH", 0),
    X_ON = switch("dist_on", "Distortion", "ON", false),
    X_HP = hertz("dist_high_pass", "Distortion high pass", "HP", 250),
    X_DRIVE = pct("dist_drive", "Distortion drive", "DRIVE", 500),
    X_TONE = hertz("dist_tone", "Distortion tone", "TONE", 750),
    X_VOL = pct("dist_volume", "Distortion volume", "VOLUME", 600),
    D_ON = switch("delay_on", "Delay", "ON", false),
    D_SYNC = switch("delay_sync", "Delay follows the tempo", "BPM SYNC", true),
    D_AMOUNT = pct("delay_amount", "Delay amount", "AMOUNT", 300),
    D_TIME = pct("delay_time", "Delay time", "TIME", 400),
    D_TAP = pct("delay_right", "Right side's share of the time", "RIGHT TAP", 1000),
    D_FEED = pct("delay_feedback", "Delay feedback", "FDBACK", 450),
    D_TONE = hertz("delay_tone", "Delay tone", "TONE", 800),
    D_STEREO = pct("delay_stereo", "Delay width", "STEREO", 700),
    R_ON = switch("reverb_on", "Reverb", "ON", false),
    R_LOW = hertz("reverb_low_cut", "Reverb low cut", "L.CUT", 350),
    R_HIGH = hertz("reverb_high_cut", "Reverb high cut", "H.CUT", 850),
    R_PRE = pct("reverb_predelay", "Reverb predelay", "PREDEL", 150),
    R_PRE_FB = pct("reverb_predelay_feedback", "Predelay feedback", "PRE FB", 0),
    R_SIZE = pct("reverb_size", "Room size", "SIZE", 500),
    R_DIFF = pct("reverb_diffusion", "Reverb diffusion", "DIFF", 800),
    R_DECAY = times("reverb_decay", "Reverb decay", "DECAY", room_time, 500),
    R_DAMP = hertz("reverb_damping", "Reverb high damping", "DAMP", 800),
    R_DRY = pct("reverb_dry", "Dry level", "DRY", 1000),
    R_ER = pct("reverb_early", "Early reflections", "ER", 300),
    R_WET = pct("reverb_wet", "Wet level", "WET", 300),
    SEQ = switch("seq_on", "Sequencer", "ON", false),
    LENGTH = count("seq_length", "Steps", "LENGTH", (1, 16), 16),
    TRANSPOSE = count("seq_transpose", "Sequence transpose", "TRANSP", (-24, 24), 0),
    GATE = pct("seq_gate", "Gate length", "GATE", 500),
    SHUFFLE = pct("seq_shuffle", "Shuffle", "SHUFFLE", 0),
    OWN_BPM = switch("seq_own_tempo", "Own tempo", "INT BPM", false),
    BPM = count("seq_tempo", "Sequencer tempo", "BPM", (40, 250), 130),
}

/// 0.03 to 3 s.
fn decay(v: i32) -> f64 {
    0.03 * 100f64.powf(f64::from(v) / 1000.0)
}

const PAGE: Page = Page {
    name: "Lemon Acid",
    word: "ACID",
    about: "Lemon Studio's bass line synthesizer with sequencer and distortion",
    secs: &[
        tab("SOUND", "BASS LINE", 1, 10),
        line("TWEAKS", 1, 7),
        line("DISTORTION", 1, 5),
        tab("FX & SEQUENCER", "DELAY", 1, 8),
        line("REVERB", 1, 12),
        line("SEQUENCER", 1, 7),
    ],
    picture: None,
    text: Some(crate::def::Line {
        id: "sequence",
        heading: "SEQUENCE",
        show: |b| {
            let text = state::text(b, DEFS.len());
            let steps = parse(text);
            let line = if text.is_empty() { STARTING } else { text };
            (line.into(), match steps {
                Some(s) => format!("{} steps. A step is a note (C4), ! after it an accent, ~ a slide into the next, - a rest", s.len()),
                None => "Not a sequence: write notes like C3, C3! (accent), C3~ (slide) and - (rest), with spaces between".into(),
            })
        },
        edit: |b, t| state::with_text(b, DEFS.len(), t),
    }),
};

const STARTING: &str = "C3 C3 D#3! C3~ C4 - C3 A#2! C3 C3~ G3 C3 - F3! D#3 C4~";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Play {
    key: Option<u8>,
    accent: bool,
    slide: bool,
}

/// The steps of a line of text, sixteen at most; C5 is key 60, as in the piano roll.
fn parse(text: &str) -> Option<Vec<Play>> {
    let text = if text.trim().is_empty() { STARTING } else { text };
    text.split_whitespace()
        .take(16)
        .map(|w| {
            let name = w.trim_end_matches(['!', '~']);
            let marks = &w[name.len()..];
            let key = match name {
                "-" | "." => None,
                _ => {
                    let mut c = name.chars();
                    let at = "C D EF G A B".find(c.next()?.to_ascii_uppercase())? as i32;
                    let rest = c.as_str();
                    let (at, rest) = match rest.strip_prefix('#') {
                        Some(r) => (at + 1, r),
                        None => rest.strip_prefix('b').map_or((at, rest), |r| (at - 1, r)),
                    };
                    let key = at + 12 * rest.parse::<i32>().ok()?;
                    Some(u8::try_from(key).ok().filter(|k| *k < 128)?)
                }
            };
            Some(Play { key, accent: marks.contains('!'), slide: marks.contains('~') })
        })
        .collect()
}

pub struct Machine {
    steps: Option<Arc<Vec<Play>>>,
    starting: Vec<Play>,
    lfo: Phase,
    lfo_level: f32,
    pre: [Pole; 2],
    tone: [Pole; 2],
    lines: [Line; 2],
    delay_tone: [Pole; 2],
    delay_time: [f32; 2],
    before: [Line; 2],
    diffuse: [[Line; 2]; 2],
    room: Room,
    cuts: [[Pole; 2]; 2],
}

pub struct Voice {
    saw: Edged,
    square: Edged,
    filter: Ladder,
    high: Pole,
    /// The filter's envelope, the volume's, and the charge accents leave behind.
    env: f32,
    amp: f32,
    fall: f32,
    charge: f32,
    accent: bool,
    done: bool,
}

/// The velocity from which a note is an accent.
const LOUD: f32 = 100.0 / 127.0 - 1e-3;

impl Machine {
    fn steps(&self) -> &[Play] {
        self.steps.as_ref().map_or(&self.starting, |s| s.as_slice())
    }
    fn tempo(c: &Ctx) -> f32 {
        if c.on(OWN_BPM) { c.v[BPM] as f32 } else { c.tempo }
    }
}

impl Sound for Machine {
    type Voice = Voice;
    type Bank = Vec<Play>;

    fn new(rate: f32) -> Machine {
        let short = |s: f32| Line::new((rate * s) as usize);
        Machine {
            steps: None,
            starting: parse("").unwrap_or_default(),
            lfo: Phase(0.0),
            lfo_level: 0.0,
            pre: Default::default(),
            tone: Default::default(),
            lines: std::array::from_fn(|_| short(4.1)),
            delay_tone: Default::default(),
            delay_time: [0.0; 2],
            before: std::array::from_fn(|_| short(0.3)),
            diffuse: std::array::from_fn(|_| std::array::from_fn(|_| short(0.02))),
            room: Room::new(rate),
            cuts: Default::default(),
        }
    }

    fn load(text: &str) -> Option<Vec<Play>> {
        parse(text)
    }
    fn take(&mut self, bank: Option<Arc<Vec<Play>>>) -> Option<Arc<Vec<Play>>> {
        std::mem::replace(&mut self.steps, bank)
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Legato
    }
    fn glide(&self, _c: &Ctx) -> f32 {
        // The machine's slide: a fixed 60 ms, whatever the distance.
        0.18
    }
    fn slides_tied_only(&self, _c: &Ctx) -> bool {
        true
    }

    fn clock(&self, c: &Ctx, index: u32) -> f32 {
        let swing = 0.33 * c.n(SHUFFLE) * if index % 2 == 0 { 1.0 } else { -1.0 };
        if c.on(SEQ) { 15.0 / Self::tempo(c) * (1.0 + swing) } else { 0.0 }
    }
    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let steps = self.steps();
        let n = steps.len().min(c.v[LENGTH] as usize).max(1);
        let Some(s) = steps.get(index as usize % n) else { return Beat::REST };
        let (Some(key), Some(last)) = (s.key, held.last()) else { return Beat::REST };
        // The key played moves the sequence, C5 leaving it as written.
        let key = (i32::from(key) + i32::from(last.0) - 60 + c.v[TRANSPOSE]).clamp(0, 127) as u8;
        Beat::one(key, if s.accent { 1.0 } else { 0.6 }, if s.slide { 1.0 } else { (0.05 + 0.9 * c.n(GATE)).min(0.95) })
    }

    fn start(&mut self, n: &Note, _c: &Ctx) -> Voice {
        Voice {
            saw: Edged::default(),
            square: Edged::default(),
            filter: Ladder::default(),
            high: Pole::default(),
            env: 1.0,
            amp: 0.0,
            fall: 1.0,
            charge: 0.0,
            accent: n.velocity >= LOUD,
            done: false,
        }
    }

    fn follow(&mut self, v: &mut Voice, n: &Note, _c: &Ctx, legato: bool) {
        v.accent = n.velocity >= LOUD;
        if !legato {
            (v.env, v.fall, v.done) = (1.0, 1.0, false);
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let dt = 1.0 / c.rate;
        let step = key_hz(n.pitch + 12.0 * c.n(TUNE)) * dt;
        let width = if c.on(P303) { 0.5 } else { (c.n(PW) + 0.45 * c.n(LFO_PW) * self.lfo_level).clamp(0.03, 0.97) };
        let wave = c.n(WAVE);
        // An accent's envelope is the shortest one, whatever the knob says.
        let long = decay(c.v[if v.accent { MIN_DECAY } else { DECAY }]) as f32
            + if v.accent { 0.17 } else { 0.17 * (1.0 - c.n(DECAY)) };
        let env_fall = (-3.0 * dt / long).exp();
        let amp_fall = (-dt / 1.2).exp();
        let smooth_time = 0.0005 + 0.02 * c.n(SMOOTH);
        let up = 1.0 - (-dt / (smooth_time + 0.0005)).exp();
        let down = 1.0 - (-dt / (smooth_time + 0.0015)).exp();
        let force = if v.accent { c.n(ACCENT) } else { 0.0 };
        // Repeated accents charge up: each one opens the filter a little more than the last.
        let lag = 1.0 - (-dt / 0.06).exp();
        let base = if c.v[RANGE] == 1 { 300.0 * 8f32.powf(c.n(CUT)) } else { 60.0 * 200f32.powf(c.n(CUT)) };
        let key = c.n(KEY) * (n.pitch - 48.0) / 12.0;
        let res = (c.n(RES) * (0.93 + 0.05 * force)).min(0.97);
        let deep = 0.6 + 3.8 * c.n(ENV);
        // The wave lost its lows on the way in.
        let hp = smooth(c.hz(HP), c.rate);
        let gain = 1.1 * c.n(VOLUME).powi(2) * (1.0 + 0.9 * force);
        let mut rung = Rung::new(base, res, c.rate);
        for (i, (a, b)) in l.iter_mut().zip(r).enumerate() {
            v.env *= env_fall;
            v.charge += (v.env * force - v.charge) * lag;
            if i % 8 == 0 {
                let away = deep * (v.env - 0.31) + 1.8 * v.charge + key;
                rung = Rung::new((base * 2f32.powf(away)).min(18000.0), res, c.rate);
            }
            let s = v.saw.step(step, None, None);
            let q = v.square.step(step, Some(width), None);
            // The machine's own square is a saw bent over: rounded, and not quite even.
            let q = if c.on(P303) { (2.6 * q + 0.9 * s).tanh() * 0.8 } else { q * 0.8 };
            let x = (q * (1.0 - wave) - s * wave) * 0.6;
            let x = x - v.high.step(x, hp);
            let y = v.filter.step(x, &rung, Pass::Low24);
            v.fall *= amp_fall;
            let (want, near) = if n.on { (v.fall, up) } else { (0.0, down) };
            v.amp += (want - v.amp) * near;
            let y = y * v.amp * gain;
            *a += y;
            *b += y;
        }
        v.done = !n.on && v.amp < 1e-4 || v.fall < 1e-4;
        !v.done
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let rate = c.rate;
        self.lfo_level = sine(self.lfo.step(super::lfo_hz(c.v[LFO_RATE]) as f32 * l.len() as f32 / rate));
        if c.on(X_ON) {
            // Gain into two diodes, then a low pass: the loop of a hard clipping pedal. More gain leaves less treble.
            let d = c.n(X_DRIVE);
            let gain = 2.0 * 400f32.powf(d);
            let (hp, lp) = (smooth(c.hz(X_HP), rate), smooth(c.hz(X_TONE).min(9000.0 - 5000.0 * d), rate));
            let out = 0.9 * c.n(X_VOL);
            for (s, x) in [&mut *l, &mut *r].into_iter().enumerate() {
                for x in x.iter_mut() {
                    let y = (*x - self.pre[s].step(*x, hp)) * gain;
                    let y = y / (1.0 + y.abs().powf(2.5)).powf(0.4);
                    *x = self.tone[s].step(y, lp) * out;
                }
            }
        }
        if c.on(D_ON) {
            let t = c.n(D_TIME);
            let time = if c.on(D_SYNC) { (t * 15.0).round().max(0.0) + 1.0 } else { 0.0 } * 15.0 / c.tempo
                + if c.on(D_SYNC) { 0.0 } else { super::echo_time(c.v[D_TIME]) as f32 };
            let want = [time, time * c.n(D_TAP)].map(|t| (t.clamp(0.001, 4.0) * rate).max(1.0));
            let (slow, cut) = (smooth(3.0, rate), smooth(c.hz(D_TONE), rate));
            let (feed, wet, wide) = (0.95 * c.n(D_FEED), c.n(D_AMOUNT), c.n(D_STEREO));
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let mut e = [0.0; 2];
                for s in 0..2 {
                    if self.delay_time[s] == 0.0 {
                        self.delay_time[s] = want[s];
                    }
                    self.delay_time[s] += (want[s] - self.delay_time[s]) * slow;
                    e[s] = self.delay_tone[s].step(self.lines[s].read(self.delay_time[s]), cut);
                }
                let (x, y) = ((*a + *b) * 0.5, wide);
                self.lines[0].write(x + e[1] * feed * y + e[0] * feed * (1.0 - y));
                self.lines[1].write(x * (1.0 - y) + e[0] * feed * y + e[1] * feed * (1.0 - y));
                let (m, s) = ((e[0] + e[1]) * 0.5, (e[0] - e[1]) * 0.5 * (0.2 + 0.8 * wide));
                *a += (m + s) * wet;
                *b += (m - s) * wet;
            }
        }
        if c.on(R_ON) {
            let n = l.len();
            let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
            let (low, high) = (smooth(c.hz(R_LOW), rate), smooth(c.hz(R_HIGH), rate));
            let pre = (0.001 + 0.2 * c.n(R_PRE)) * rate;
            let (feed, diffusion, early) = (0.9 * c.n(R_PRE_FB), 0.7 * c.n(R_DIFF), c.n(R_ER));
            let mut first = ([0.0f32; STEP], [0.0f32; STEP]);
            for i in 0..n {
                for (s, (dry, to, er)) in
                    [(l[i], &mut x[i], &mut first.0[i]), (r[i], &mut y[i], &mut first.1[i])].into_iter().enumerate()
                {
                    let z = self.cuts[s][0].step(dry, high);
                    let z = z - self.cuts[s][1].step(z, low);
                    let line = &mut self.before[s];
                    let late = line.read(pre);
                    line.write(z + late * feed);
                    // A few walls close by.
                    let walls = [(0.0043, 0.8), (0.0117, -0.6), (0.0191, 0.5), (0.0293, -0.4)];
                    *er = walls
                        .iter()
                        .map(|&(t, g)| g * line.read(pre + (t + 0.0013 * s as f32) * rate * (0.5 + c.n(R_SIZE))))
                        .sum::<f32>()
                        * early;
                    let mut z = late;
                    for (k, line) in self.diffuse[s].iter_mut().enumerate() {
                        let old = line.read([0.0047, 0.0083][k] * rate);
                        let put = z + old * diffusion;
                        line.write(put);
                        z = old - put * diffusion;
                    }
                    *to = z;
                }
            }
            let dry = (x, y);
            self.room.run(
                &mut x[..n],
                &mut y[..n],
                room_time(c.v[R_DECAY]) as f32,
                0.4 + 1.6 * c.n(R_SIZE),
                c.hz(R_DAMP),
                1.0,
            );
            let (d, wet) = (c.n(R_DRY), c.n(R_WET));
            for i in 0..n {
                l[i] = l[i] * d + first.0[i] + (x[i] - dry.0[i]) * wet;
                r[i] = r[i] * d + first.1[i] + (y[i] - dry.1[i]) * wet;
            }
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let delay = if c.on(D_ON) { 1.0 + 20.0 * c.n(D_FEED) } else { 0.0 };
        delay + if c.on(R_ON) { 0.2 + room_time(c.v[R_DECAY]) as f32 * 1.2 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.lines.iter_mut().chain(&mut self.before).chain(self.diffuse.iter_mut().flatten()).for_each(Line::clear);
        self.room.clear();
    }
}

instrument!(Acid, Machine, PAGE, self::DEFS, "lemon-acid", b"LemonStudioAcidB", [Synthesizer], &["Transistor Bass"]);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    #[test]
    fn a_sequence_is_read_from_its_line() {
        assert_eq!(parse("").unwrap().len(), 16);
        let s = parse("c5 F#4! - Bb3!~").unwrap();
        let play = |key, accent, slide| Play { key, accent, slide };
        assert_eq!(
            s,
            [
                play(Some(60), false, false),
                play(Some(54), true, false),
                play(None, false, false),
                play(Some(46), true, true)
            ]
        );
        assert!(parse("H2").is_none() && parse("C").is_none() && parse("C99").is_none());
    }

    #[test]
    fn every_setting_counts() {
        let on = [
            ("fixed_pulse", 0),
            ("waveform", 400),
            ("lfo_to_width", 300),
            ("dist_on", 1),
            ("delay_on", 1),
            ("delay_sync", 0),
            ("reverb_on", 1),
        ];
        let seq = ["seq_length", "seq_transpose", "seq_gate", "seq_shuffle", "seq_own_tempo", "seq_tempo"];
        check::every_setting_counts::<Acid>(&on, &seq, 1.0);
        let on = [("waveform", 400), ("seq_on", 1), ("seq_own_tempo", 1), ("seq_tempo", 250)];
        let quiet = [
            "lfo_to_width",
            "lfo_rate",
            "width",
            "dist_high_pass",
            "dist_drive",
            "dist_tone",
            "dist_volume",
            "delay_sync",
            "delay_amount",
            "delay_time",
            "delay_right",
            "delay_feedback",
            "delay_tone",
            "delay_stereo",
            "reverb_low_cut",
            "reverb_high_cut",
            "reverb_predelay",
            "reverb_predelay_feedback",
            "reverb_size",
            "reverb_diffusion",
            "reverb_decay",
            "reverb_damping",
            "reverb_dry",
            "reverb_early",
            "reverb_wet",
        ];
        check::every_setting_counts::<Acid>(&on, &quiet, 1.0);
    }

    #[test]
    fn accents_are_louder_and_brighter_and_ties_slide() {
        let hit = |velocity| check::play::<Acid>(&[], "", &[(36, velocity, 0.0, 0.2)], 0.3, 0.0);
        let (soft, hard) = (hit(0.7), hit(0.9));
        assert!(hard.rms(0.0, 0.2) > 1.2 * soft.rms(0.0, 0.2));
        // Overlapped, the second note starts on the first one's pitch.
        let tied = check::play::<Acid>(&[], "", &[(45, 0.7, 0.0, 0.3), (57, 0.7, 0.28, 0.8)], 0.8, 0.0);
        let apart = check::play::<Acid>(&[], "", &[(45, 0.7, 0.0, 0.2), (57, 0.7, 0.28, 0.8)], 0.8, 0.0);
        let early = |h: &check::Heard| h.tone(220.0, 0.28, 0.33) / h.rms(0.28, 0.33);
        assert!(early(&apart) > 1.1 * early(&tied), "{} {}", early(&apart), early(&tied));
    }
}
