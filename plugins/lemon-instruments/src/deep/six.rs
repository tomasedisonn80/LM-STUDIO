// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Six: a six-voice synthesizer of the early eighties. One oscillator with pulse, saw and sub waves and noise, a
//! high pass, a four-pole low pass, one envelope, one LFO, an arpeggiator and the two-button chorus.
//!
//! It plays the channels of FL's Kepler. The controls are its manual page's, the saved state's layout is DawVert's. No
//! public source gives the values its choices are saved as, nor its scales: a choice is read as its number, or as its
//! share of the way when it lies between 0 and 1. The chorus' speeds and delays are published measurements of the
//! hardware both follow.

use super::{arpeggio, division, table, times, Edged, Ladder, Pass, Run, Rung};
use crate::def::{line, names, pct, sec, switch, Page};
use crate::instrument;
use crate::parts::{key_hz, sine, smooth, triangle, Adsr, Env, Line, Noise, Phase, Pole, Svf, Tuned};
use crate::state::int;
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

table! {
    ARP = switch("arpeggio", "Arpeggio", "ARP", false),
    ARP_MODE = names("arpeggio_mode", "Arpeggio mode", &["Down", "Up & down", "Up"], 2),
    ARP_RANGE = names("arpeggio_range", "Arpeggio range", &["1 octave", "2 octaves", "3 octaves"], 0),
    ARP_RATE = pct("arpeggio_rate", "Arpeggio rate", "RATE", 550),
    ARP_SYNC = switch("arpeggio_sync", "Arpeggio follows the tempo", "SYNC", true),
    LFO_RATE = pct("lfo_rate", "LFO rate", "RATE", 550),
    LFO_SYNC = switch("lfo_sync", "LFO follows the tempo", "SYNC", false),
    LFO_DELAY = times("lfo_delay", "LFO delay", "DELAY", delay, 0),
    LFO_TRIG = names("lfo_trigger_mode", "LFO trigger", &["Auto", "Manual"], 0),
    LFO_MAN = switch("lfo_trigger", "LFO started by hand", "MAN", false),
    DCO_LFO = pct("dco_lfo", "LFO to pitch", "LFO", 0),
    PWM = pct("dco_pwm", "Pulse width", "PWM", 300),
    PWM_FROM = names("dco_pwm_source", "Pulse width source", &["LFO", "Man", "Env"], 0),
    PULSE = switch("dco_pulse", "Pulse wave", "PULSE", false),
    SAW = switch("dco_saw", "Saw wave", "SAW", true),
    SUB = switch("dco_sub", "Sub wave", "SUB", false),
    SUB_LEVEL = pct("dco_sub_level", "Sub level", "SUB", 500),
    NOISE = pct("dco_noise", "Noise level", "NOISE", 0),
    HPF = pct("hpf", "High pass", "FREQ", 0),
    CUT = pct("vcf_cutoff", "Cutoff", "FREQ", 600),
    RES = pct("vcf_resonance", "Resonance", "RES", 150),
    POLARITY = names("vcf_polarity", "Envelope polarity", &["Positive", "Negative"], 0),
    F_ENV = pct("vcf_env", "Envelope to cutoff", "ENV", 250),
    F_LFO = pct("vcf_lfo", "LFO to cutoff", "LFO", 0),
    F_KEY = pct("vcf_key", "Key to cutoff", "KYBD", 500),
    VCA = names("vca_source", "Volume from", &["Env", "Gate"], 0),
    ATTACK = times("attack", "Attack", "A", attack, 50),
    DECAY = times("decay", "Decay", "D", fall, 500),
    SUSTAIN = pct("sustain", "Sustain", "S", 700),
    RELEASE = times("release", "Release", "R", fall, 350),
    CHORUS = names("chorus", "Chorus", &["Off", "I", "II", "I + II"], 1),
    HOLD = switch("hold", "Hold", "HOLD", false),
    OCTAVE = names("octave", "Octave", &["-1", "0", "+1"], 1),
    VOLUME = pct("volume", "Volume", "VOLUME", 700),
    // The menu's, after the count of the ones above in the file.
    QUANTIZE = switch("arpeggio_quantize", "Arpeggio starts on the step", "1ST STEP", false),
    VELOCITY = switch("velocity_to_volume", "Velocity to volume", "VELOCITY", true),
    ALIGN = switch("sub_aligned", "Sub in phase", "SUB 0", false),
    HISS_GATE = switch("chorus_noise_gate", "Chorus noise only with notes", "GATE", true),
    HISS = switch("chorus_noise", "Chorus noise", "HISS", false),
    HQ = switch("high_quality", "High quality", "HQ", false),
}

/// Up to 1.5 s.
fn delay(v: i32) -> f64 {
    1.5 * (f64::from(v) / 1000.0).powi(2)
}

/// 1.5 ms to 3 s, the hardware's published range.
fn attack(v: i32) -> f64 {
    0.0015 * 2000f64.powf(f64::from(v) / 1000.0)
}

/// 2 ms to 12 s.
fn fall(v: i32) -> f64 {
    0.002 * 6000f64.powf(f64::from(v) / 1000.0)
}

const PAGE: Page = Page {
    name: "Lemon Six",
    word: "SIX",
    about: "Lemon Studio's early eighties polyphonic synthesizer with chorus",
    secs: &[
        line("ARPEGGIO", 1, 5),
        sec("LFO", 1, 5),
        line("DCO", 1, 8),
        sec("HPF", 1, 1),
        sec("VCF", 1, 6),
        line("VCA", 1, 1),
        sec("ENV", 1, 4),
        sec("CHORUS", 1, 1),
        sec("KEYS", 1, 3),
        sec("OPTIONS", 2, 6),
    ],
    picture: None,
    text: None,
};

/// The oscillator's part between the two rates of the high quality setting: seven taps of a half band filter.
#[derive(Clone, Copy, Default)]
struct Half([f32; 7]);

impl Half {
    fn put(&mut self, x: f32) {
        self.0.rotate_right(1);
        self.0[0] = x;
    }
    fn get(&self) -> f32 {
        let z = &self.0;
        (16.0 * z[3] + 9.0 * (z[2] + z[4]) - z[0] - z[6]) / 32.0
    }
}

pub struct Synth {
    lfo: Phase,
    lfo_level: f32,
    /// Seconds since the LFO was started, and the last moment a key was down.
    since: f32,
    down: u64,
    man: bool,
    noise: Noise,
    hiss: Noise,
    hiss_tone: Pole,
    wobble: Phase,
    lines: [Line; 2],
    wet: f32,
}

pub struct Voice {
    pulse: Edged,
    saw: Edged,
    sub: Edged,
    ladder: Ladder,
    high: Svf,
    env: Env,
    gate: Env,
    half: Half,
}

/// The chorus' LFO speed and its delays' range in ms.
const CHORUSES: [(f32, f32, f32); 4] =
    [(0.513, 1.66, 5.35), (0.513, 1.66, 5.35), (0.863, 1.66, 5.35), (9.75, 3.3, 3.7)];

impl Synth {
    fn lfo_rate(c: &Ctx) -> f32 {
        if c.on(LFO_SYNC) {
            // Faster to the top, four bars to a 32nd.
            let k = 9 - (c.v[LFO_RATE] * 9 + 500) / 1000;
            1.0 / division(k, c.tempo)
        } else {
            0.3 * 66f32.powf(c.n(LFO_RATE))
        }
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth {
            lfo: Phase(0.0),
            lfo_level: 0.0,
            since: 0.0,
            down: 0,
            man: false,
            noise: Noise::new(11),
            hiss: Noise::new(12),
            hiss_tone: Pole::default(),
            wobble: Phase(0.0),
            lines: std::array::from_fn(|_| Line::new((rate * 0.02) as usize)),
            wet: 0.0,
        }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(12)
    }

    fn clock(&self, c: &Ctx, _index: u32) -> f32 {
        if !c.on(ARP) {
            0.0
        } else if c.on(ARP_SYNC) {
            // Quarters to 32nds.
            division([6, 5, 4, 3, 2, 1, 0][((c.v[ARP_RATE] * 6 + 500) / 1000) as usize], c.tempo)
        } else {
            1.0 / (1.5 * 33f32.powf(c.n(ARP_RATE)))
        }
    }

    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let run = [Run::Down, Run::Both, Run::Up][c.v[ARP_MODE] as usize];
        let (key, velocity) = arpeggio(held, run, c.v[ARP_RANGE] as usize + 1, index, &mut self.noise);
        Beat::one(key, velocity, 0.5)
    }

    fn waits(&self, c: &Ctx) -> bool {
        c.on(QUANTIZE)
    }

    fn holds(&self, c: &Ctx) -> bool {
        c.on(HOLD)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        // The first key after none starts the LFO's delay.
        if c.v[LFO_TRIG] == 0 && c.time > self.down + 2 * STEP as u64 {
            self.since = 0.0;
        }
        let sub = Edged::at(if c.on(ALIGN) { 0.0 } else { 0.25 });
        Voice {
            pulse: Edged::default(),
            saw: Edged::default(),
            sub,
            ladder: Ladder::default(),
            high: Svf::default(),
            env: Env::default(),
            gate: Env::default(),
            half: Half::default(),
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        if n.on {
            self.down = c.time;
        } else if !c.on(HOLD) {
            v.env.release();
            v.gate.release();
        }
        let twice = if c.on(HQ) { 2 } else { 1 };
        let rate = c.rate * twice as f32;
        let lfo = self.lfo_level;
        let a = Adsr {
            attack: attack(c.v[ATTACK]) as f32,
            hold: 0.0,
            decay: fall(c.v[DECAY]) as f32,
            sustain: c.n(SUSTAIN),
            release: fall(c.v[RELEASE]) as f32,
        };
        let gate = Adsr { attack: 0.001, hold: 0.0, decay: 0.0, sustain: 1.0, release: 0.008 };
        let level = v.env.level();
        let pitch = n.pitch + 12.0 * (c.v[OCTAVE] - 1) as f32 + 3.0 * c.n(DCO_LFO).powi(2) * lfo;
        let step = key_hz(pitch) / rate;
        let deep = 0.45 * c.n(PWM);
        let width = match c.v[PWM_FROM] {
            0 => 0.5 + deep * (0.5 + 0.5 * lfo),
            // By hand the slider is the width itself: a square at 50 %.
            1 => c.n(PWM).clamp(0.04, 0.96),
            _ => 0.5 + deep * level,
        };
        let away = c.n(F_ENV) * 9.0 * level * if c.v[POLARITY] == 0 { 1.0 } else { -1.0 }
            + c.n(F_LFO) * 3.0 * lfo
            + c.n(F_KEY) * (pitch - 60.0) / 12.0;
        let rung = Rung::new((8.0 * 2300f32.powf(c.n(CUT)) * 2f32.powf(away)).min(20000.0), c.n(RES), rate);
        let high = (c.v[HPF] > 0).then(|| Tuned::new(30.0 * 40f32.powf(c.n(HPF)), 0.29, c.rate));
        let (pulse, saw, sub, noise) =
            (c.on(PULSE), c.on(SAW), if c.on(SUB) { c.n(SUB_LEVEL) } else { 0.0 }, c.n(NOISE));
        let gain = 1.3 * c.n(VOLUME) * if c.on(VELOCITY) { 0.2 + 0.8 * n.velocity } else { 0.8 };
        for (a_, b) in l.iter_mut().zip(r) {
            let mut y = 0.0;
            for _ in 0..twice {
                let mut x = 0.0;
                // All run on when switched off, in phase with each other.
                let (p, s, q) = (
                    v.pulse.step(step, Some(width), None),
                    v.saw.step(step, None, None),
                    v.sub.step(step * 0.5, Some(0.5), None),
                );
                if pulse {
                    x += p * 0.5;
                }
                if saw {
                    x += s * 0.5;
                }
                x += q * 0.6 * sub + self.noise.next() * 0.5 * noise;
                y = v.ladder.step(x * 0.7, &rung, Pass::Low24);
                if twice == 2 {
                    v.half.put(y);
                    y = v.half.get();
                }
            }
            if let Some(t) = &high {
                y = v.high.step(y, t).2;
            }
            let (e, g) = (v.env.step(&a, 1.0 / c.rate), v.gate.step(&gate, 1.0 / c.rate));
            y *= gain * if c.v[VCA] == 0 { e } else { g };
            *a_ += y;
            *b += y;
        }
        !if c.v[VCA] == 0 { v.env.done() } else { v.gate.done() }
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let dt = l.len() as f32 / c.rate;
        // The LFO runs on under all voices; its delay fades it in.
        let man = c.on(LFO_MAN);
        if c.v[LFO_TRIG] == 1 && man && !self.man {
            self.since = 0.0;
        }
        self.man = man;
        self.since += dt;
        let d = delay(c.v[LFO_DELAY]) as f32;
        let fade = if d > 0.0 { (self.since / d).min(1.0) } else { 1.0 };
        let on = c.v[LFO_TRIG] == 0 || man;
        self.lfo_level = triangle(self.lfo.step(Self::lfo_rate(c) * dt)) * if on { fade } else { 0.0 };

        let kind = c.v[CHORUS] as usize;
        let (hz, near, far) = CHORUSES[kind.min(3)];
        let slow = smooth(20.0, c.rate);
        let tone = smooth(9000.0, c.rate);
        let hiss = if c.on(HISS) && kind > 0 && (!c.on(HISS_GATE) || c.time < self.down + 4 * STEP as u64) {
            0.0012
        } else {
            0.0
        };
        for (a, b) in l.iter_mut().zip(r) {
            self.wet += (if kind > 0 { 1.0 } else { 0.0 } - self.wet) * slow;
            let dry = 0.5 * (*a + *b);
            let t = self.wobble.step(hz / c.rate);
            // The quick one moves as a sine, and both sides alike.
            let s = if kind == 3 { sine(t) } else { triangle(t) };
            let at = |s: f32| (near + (far - near) * (0.5 + 0.5 * s)) * 0.001 * c.rate;
            self.lines[0].write(dry);
            self.lines[1].write(dry);
            let x = self.lines[0].read(at(s));
            let y = self.lines[1].read(at(if kind == 3 { s } else { -s }));
            let h = self.hiss_tone.step(self.hiss.next(), tone) * hiss;
            *a += (x * 0.8 - *a * 0.2) * self.wet + h;
            *b += (y * 0.8 - *b * 0.2) * self.wet + h;
        }
    }

    fn tail(&self, _c: &Ctx) -> f32 {
        0.05
    }

    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
    }
}

/// How many of the settings are floats after the count, and how the ones after them are kept.
const FLOATS: usize = 34;

/// Where the floats start: after four numbers with a name between them, and two more.
fn floats(own: &[u8]) -> Option<usize> {
    let name = usize::try_from(int(own, 12)?).ok()?;
    let at = 16usize.checked_add(name)?.checked_add(8)?;
    (at <= own.len() && int(own, at - 4)? >= FLOATS as i32).then_some(at)
}

/// A setting after the floats: its place after them and whether it is a byte.
fn after(k: usize) -> (usize, bool) {
    [(0, true), (1, false), (5, false), (9, true), (10, true), (11, true)][k - FLOATS]
}

fn float(b: &[u8], at: usize) -> Option<f32> {
    b.get(at..at + 4).map(|s| f32::from_le_bytes(s.try_into().unwrap())).filter(|x| x.is_finite())
}

/// The setting for the file's number.
fn heard(k: usize, x: f32) -> i32 {
    let (low, high) = DEFS[k].range;
    if high == 1000 {
        return (x * 1000.0).round() as i32;
    }
    let most = (high - low) as f32;
    low + if x > 1.0 { x.min(most).round() } else { (x * most).round() } as i32
}

instrument!(
    Six,
    Synth,
    PAGE,
    self::DEFS,
    "lemon-six",
    b"LemonStudioSixPo",
    [Synthesizer],
    &["Kepler"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        let Some(at) = floats(own) else { return };
        for (k, v) in v.iter_mut().enumerate() {
            let x = if k < FLOATS {
                float(own, at + 4 * k)
            } else {
                let (place, byte) = after(k);
                let place = at + 4 * int(own, at - 4).unwrap_or(0) as usize + place;
                if byte { own.get(place).map(|&b| f32::from(u8::from(b != 0))) } else { float(own, place) }
            };
            *v = x.map_or(*v, |x| heard(k, x));
        }
    },
    fn fl_blank() -> Vec<u8> {
        let mut b = Vec::new();
        let name = b"Kepler-1";
        for x in [0i32, 169, 0, name.len() as i32] {
            b.extend(x.to_le_bytes());
        }
        b.extend(name);
        for x in [4i32, FLOATS as i32] {
            b.extend(x.to_le_bytes());
        }
        b.extend([0; 4 * FLOATS + 12]);
        b
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        let Some(at) = floats(own) else { return };
        let (low, high) = DEFS[k].range;
        let x = if high == 1000 { v as f32 / 1000.0 } else { (v - low) as f32 / (high - low) as f32 };
        let (place, byte) = if k < FLOATS {
            (at + 4 * k, false)
        } else {
            let (place, byte) = after(k);
            (at + 4 * int(own, at - 4).unwrap_or(0) as usize + place, byte)
        };
        if byte {
            if let Some(b) = own.get_mut(place) {
                *b = v as u8;
            }
        } else if let Some(s) = own.get_mut(place..place + 4) {
            s.copy_from_slice(&x.to_le_bytes());
        }
    }
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;
    use crate::Instrument;

    #[test]
    fn a_files_settings_are_read_and_written_in_place() {
        let mut own = Six::fl_blank();
        assert_eq!(own.len(), 16 + 8 + 8 + 4 * 34 + 12);
        let at = floats(&own).unwrap();
        own[at + 4 * CUT..at + 4 * CUT + 4].copy_from_slice(&0.25f32.to_le_bytes());
        own[at + 4 * CHORUS..at + 4 * CHORUS + 4].copy_from_slice(&2.0f32.to_le_bytes());
        let mut v = vec![0; COUNTED];
        Six::read(&own, &mut v);
        assert_eq!((v[CUT], v[CHORUS], v[HQ]), (250, 2, 0));
        for (k, d) in DEFS.iter().enumerate() {
            for x in [d.range.0, d.range.1] {
                Six::write(&mut own, k, x);
                Six::read(&own, &mut v);
                assert_eq!(v[k], x, "{}", d.id);
            }
        }
    }
    const COUNTED: usize = DEFS.len();

    #[test]
    fn every_setting_counts() {
        let on = [
            ("dco_pulse", 1),
            ("dco_sub", 1),
            ("vcf_lfo", 300),
            ("vcf_env", 400),
            ("lfo_delay", 200),
            ("lfo_rate", 800),
            ("chorus_noise", 1),
        ];
        check::every_setting_counts::<Six>(
            &on,
            &["arpeggio_mode", "arpeggio_range", "arpeggio_rate", "arpeggio_sync", "arpeggio_quantize", "lfo_trigger"],
            0.5,
        );
        let arp =
            [("arpeggio", 1), ("arpeggio_rate", 1000), ("lfo_trigger_mode", 1), ("lfo_trigger", 1), ("vcf_lfo", 300)];
        check::every_setting_counts::<Six>(
            &arp,
            &[
                "dco_pwm",
                "dco_pwm_source",
                "dco_sub_level",
                "arpeggio_quantize",
                "sub_aligned",
                "chorus_noise_gate",
                "lfo_trigger_mode",
            ],
            0.5,
        );
    }
}
