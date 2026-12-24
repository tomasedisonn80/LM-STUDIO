// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Twelve: the larger sister of [`crate::deep::six`]. Two oscillators that sync and modulate each other, a
//! ladder low pass whose frequency an oscillator can move, two envelopes, two LFOs, an arpeggiator, eight free
//! modulations, the two-button chorus and a row of effects.
//!
//! It plays the channels of FL's Kepler Exo, whose manual page its controls follow. The saved state's layout is not
//! public, so a file's bytes are kept and the sound starts from what the preset's name suggests. The chorus' speeds and
//! delays are published measurements of the hardware both follow. Themes, the oversampling switches and the choice
//! of anti-aliasing have no counterpart: the oscillators always run band limited.

use crate::deep::{
    arpeggio, count, division, echo_time, lfo_hz, patch_of, rate, room_time, sides, suit, table, times, Edged, Echoes,
    Echoing, Hall, Ladder, Pass, Run, Rung, DIVISIONS,
};
use crate::def::{hertz, line, mid, names, pct, sec, switch, tab, Def, Page, Unit};
use crate::instrument;
use crate::parts::{key_hz, sine, smooth, triangle, Env, Line, Noise, Phase, Pole, Svf, Tuned};
use crate::voices::{Beat, Ctx, Mode, Note, Sound, STEP};

const SHAPES: [&str; 4] = ["Sine", "Triangle", "Saw", "Square"];
const LFO_SHAPES: [&str; 7] = ["Sine", "Triangle", "Saw up", "Saw down", "Square", "Random", "Rnd glide"];
const SOURCES: [&str; 10] =
    ["None", "Env 1", "Env 2", "LFO 1", "LFO 2", "Velocity", "Key", "Mod wheel", "Pitch wheel", "Random"];
const GOALS: [&str; 24] = [
    "None",
    "Pitch",
    "DCO 1 pitch",
    "DCO 2 pitch",
    "DCO 1 width",
    "DCO 2 width",
    "Cross 1 > 2",
    "Cross 2 > 1",
    "DCO 1 level",
    "DCO 2 level",
    "Noise",
    "AM",
    "Cutoff",
    "Resonance",
    "Filter FM",
    "High pass",
    "Volume",
    "Pan",
    "LFO 1 rate",
    "LFO 2 rate",
    "Sub 1 level",
    "Sub 2 level",
    "Env to cutoff",
    "LFO to cutoff",
];

const fn listed(id: &'static str, name: &'static str, list: &'static [&'static str], start: i32) -> Def {
    crate::def::def(id, name, "", Unit::Listed(list), (0, list.len() as i32 - 1), start)
}
const fn steps(id: &'static str, name: &'static str, start: i32) -> Def {
    listed(id, name, &DIVISIONS, start)
}

table! {
    // DCO 1
    PULSE1 = switch("dco1_pulse", "DCO 1 pulse", "PULSE", false),
    SAW1 = switch("dco1_saw", "DCO 1 saw", "SAW", true),
    SUB1 = switch("dco1_sub", "DCO 1 sub", "SUB", false),
    ALIGN1 = switch("dco1_sub_aligned", "DCO 1 sub in phase", "SUB 0", false),
    SUBV1 = pct("dco1_sub_level", "DCO 1 sub level", "SUB", 500),
    LFOA1 = pct("dco1_lfo1", "LFO 1 to DCO 1 pitch", "LFO 1", 0),
    LFOB1 = pct("dco1_lfo2", "LFO 2 to DCO 1 pitch", "LFO 2", 0),
    ENV1 = mid("dco1_env", "Envelope 2 to DCO 1 pitch", "ENV", 0),
    PWM1 = pct("dco1_pwm", "DCO 1 pulse width", "PWM", 300),
    FROM1 = names("dco1_pwm_source", "DCO 1 pulse width source", &["LFO", "Man", "Env"], 0),
    // DCO 2
    PULSE2 = switch("dco2_pulse", "DCO 2 pulse", "PULSE", false),
    SAW2 = switch("dco2_saw", "DCO 2 saw", "SAW", true),
    SUB2 = switch("dco2_sub", "DCO 2 sub", "SUB", false),
    ALIGN2 = switch("dco2_sub_aligned", "DCO 2 sub in phase", "SUB 0", false),
    SUBV2 = pct("dco2_sub_level", "DCO 2 sub level", "SUB", 500),
    LFOA2 = pct("dco2_lfo1", "LFO 1 to DCO 2 pitch", "LFO 1", 0),
    LFOB2 = pct("dco2_lfo2", "LFO 2 to DCO 2 pitch", "LFO 2", 0),
    ENV2 = mid("dco2_env", "Envelope 2 to DCO 2 pitch", "ENV", 0),
    PWM2 = pct("dco2_pwm", "DCO 2 pulse width", "PWM", 300),
    FROM2 = names("dco2_pwm_source", "DCO 2 pulse width source", &["LFO", "Man", "Env"], 0),
    SEMI = count("dco2_semitones", "DCO 2 semitones", "SEMI", (-24, 24), 0),
    DETUNE = crate::deep::cents("dco2_detune", "DCO 2 detune", "DETUNE", (-100, 100), 8),
    SYNC = switch("dco2_sync", "DCO 2 hard sync", "SYNC", false),
    // Cross modulation and mixer
    CROSS1 = pct("cross_1_to_2", "DCO 1 modulates DCO 2", "1 > 2", 0),
    SHAPE1 = names("cross_1_shape", "Shape of 1 > 2", &SHAPES, 0),
    CROSS2 = pct("cross_2_to_1", "DCO 2 modulates DCO 1", "2 > 1", 0),
    SHAPE2 = names("cross_2_shape", "Shape of 2 > 1", &SHAPES, 0),
    LEVEL1 = pct("dco1_level", "DCO 1 level", "DCO 1", 800),
    LEVEL2 = pct("dco2_level", "DCO 2 level", "DCO 2", 600),
    NOISE = pct("noise", "Noise", "NOISE", 0),
    AM = pct("am", "DCO 2 modulates DCO 1's level", "AM", 0),
    // Filters
    CUT = pct("vcf_cutoff", "Cutoff", "FREQ", 560),
    RES = pct("vcf_resonance", "Resonance", "RES", 150),
    F_SHAPE = listed("vcf_fm_shape", "Filter FM shape", &["DCO 1", "Sine", "Triangle", "Saw", "Square"], 1),
    POLARITY = names("vcf_polarity", "Envelope polarity", &["Positive", "Negative"], 0),
    F_ENV = pct("vcf_env", "Envelope 1 to cutoff", "ENV", 300),
    F_LFO = pct("vcf_lfo", "LFO 1 to cutoff", "LFO", 0),
    F_KEY = pct("vcf_key", "Key to cutoff", "KYBD", 500),
    SLOPE = names("vcf_slope", "Slope", &["6 dB", "12 dB", "18 dB", "24 dB"], 3),
    F_FM = pct("vcf_fm", "Filter FM", "FM", 0),
    HP_ON = switch("hpf_on", "High pass", "HPF", false),
    HPF = pct("hpf", "High pass frequency", "FREQ", 200),
    // Volume
    VCA = names("vca_source", "Volume from", &["Env 1", "Gate", "Env 2"], 2),
    VELOCITY = pct("velocity_to_volume", "Velocity to volume", "VEL", 700),
    SMOOTH = pct("vca_smooth", "Smooth", "SMOOTH", 100),
    A1 = crate::def::time("env1_attack", "Envelope 1 attack", "A", 0),
    D1 = crate::def::time("env1_decay", "Envelope 1 decay", "D", 480),
    S1 = pct("env1_sustain", "Envelope 1 sustain", "S", 350),
    R1 = crate::def::time("env1_release", "Envelope 1 release", "R", 350),
    A2 = crate::def::time("env2_attack", "Envelope 2 attack", "A", 60),
    D2 = crate::def::time("env2_decay", "Envelope 2 decay", "D", 550),
    S2 = pct("env2_sustain", "Envelope 2 sustain", "S", 800),
    R2 = crate::def::time("env2_release", "Envelope 2 release", "R", 350),
    // LFOs
    RATE1 = rate("lfo1_rate", "LFO 1 rate", "RATE", 700),
    FORM1 = listed("lfo1_shape", "LFO 1 shape", &LFO_SHAPES, 1),
    TIED1 = switch("lfo1_sync", "LFO 1 follows the tempo", "SYNC", false),
    DELAY1 = times("lfo1_delay", "LFO 1 delay", "DELAY", delay, 0),
    TRIG1 = names("lfo1_trigger", "LFO 1 starts", &["Auto", "Manual"], 0),
    PHASE1 = pct("lfo1_phase", "LFO 1 phase", "PHASE", 0),
    RATE2 = rate("lfo2_rate", "LFO 2 rate", "RATE", 550),
    FORM2 = listed("lfo2_shape", "LFO 2 shape", &LFO_SHAPES, 0),
    TIED2 = switch("lfo2_sync", "LFO 2 follows the tempo", "SYNC", false),
    DELAY2 = times("lfo2_delay", "LFO 2 delay", "DELAY", delay, 0),
    TRIG2 = names("lfo2_trigger", "LFO 2 starts", &["Auto", "Manual"], 0),
    PHASE2 = pct("lfo2_phase", "LFO 2 phase", "PHASE", 0),
    MAN = switch("lfo_manual", "Start the manual LFOs", "START", false),
    RETRIG = switch("lfo_retrigger", "LFOs start with every note", "RETRIG", false),
    // Keys
    PLAY = listed("play_mode", "Play mode", &["Poly 1", "Poly 2", "Mono 1", "Mono 2", "Mono 1b", "Mono 2b"], 0),
    PORTA = times("portamento", "Portamento", "PORTA", glide, 0),
    PORTA_MODE = names("portamento_mode", "Portamento mode", &["Exp", "Linear"], 1),
    HOLD = switch("hold", "Hold", "HOLD", false),
    OCTAVE = names("octave", "Octave", &["-1", "0", "+1"], 1),
    ARP = switch("arpeggio", "Arpeggio", "ARP", false),
    ARP_WAIT = switch("arpeggio_quantize", "Arpeggio starts on the step", "1ST STEP", false),
    ARP_MODE = listed("arpeggio_mode", "Arpeggio mode", &["Up", "Up & down", "Down", "Random 1", "Random 2", "Random 3", "As played"], 0),
    ARP_RANGE = names("arpeggio_range", "Arpeggio range", &["1 octave", "2 octaves", "3 octaves"], 0),
    ARP_SYNC = switch("arpeggio_sync", "Arpeggio follows the tempo", "SYNC", true),
    ARP_STEP = steps("arpeggio_step", "Arpeggio step", 2),
    ARP_RATE = pct("arpeggio_rate", "Arpeggio rate", "RATE", 550),
    ARP_GATE = pct("arpeggio_gate", "Arpeggio gate", "GATE", 500),
    TUNE = crate::deep::cents("tune", "Master tune", "TUNE", (-100, 100), 0),
    PAN = mid("pan", "Pan", "PAN", 0),
    VOLUME = pct("volume", "Volume", "VOLUME", 700),
    // Modulations: a source, a destination and an amount each
    FROM = listed("mod1_source", "Modulation 1 source", &SOURCES, 0),
    GOAL = listed("mod1_destination", "Modulation 1 destination", &GOALS, 0),
    AMOUNT = mid("mod1_amount", "Modulation 1 amount", "AMOUNT", 0),
    FROM_2 = listed("mod2_source", "Modulation 2 source", &SOURCES, 0),
    GOAL_2 = listed("mod2_destination", "Modulation 2 destination", &GOALS, 0),
    AMOUNT_2 = mid("mod2_amount", "Modulation 2 amount", "AMOUNT", 0),
    FROM_3 = listed("mod3_source", "Modulation 3 source", &SOURCES, 0),
    GOAL_3 = listed("mod3_destination", "Modulation 3 destination", &GOALS, 0),
    AMOUNT_3 = mid("mod3_amount", "Modulation 3 amount", "AMOUNT", 0),
    FROM_4 = listed("mod4_source", "Modulation 4 source", &SOURCES, 0),
    GOAL_4 = listed("mod4_destination", "Modulation 4 destination", &GOALS, 0),
    AMOUNT_4 = mid("mod4_amount", "Modulation 4 amount", "AMOUNT", 0),
    FROM_5 = listed("mod5_source", "Modulation 5 source", &SOURCES, 0),
    GOAL_5 = listed("mod5_destination", "Modulation 5 destination", &GOALS, 0),
    AMOUNT_5 = mid("mod5_amount", "Modulation 5 amount", "AMOUNT", 0),
    FROM_6 = listed("mod6_source", "Modulation 6 source", &SOURCES, 0),
    GOAL_6 = listed("mod6_destination", "Modulation 6 destination", &GOALS, 0),
    AMOUNT_6 = mid("mod6_amount", "Modulation 6 amount", "AMOUNT", 0),
    FROM_7 = listed("mod7_source", "Modulation 7 source", &SOURCES, 0),
    GOAL_7 = listed("mod7_destination", "Modulation 7 destination", &GOALS, 0),
    AMOUNT_7 = mid("mod7_amount", "Modulation 7 amount", "AMOUNT", 0),
    FROM_8 = listed("mod8_source", "Modulation 8 source", &SOURCES, 0),
    GOAL_8 = listed("mod8_destination", "Modulation 8 destination", &GOALS, 0),
    AMOUNT_8 = mid("mod8_amount", "Modulation 8 amount", "AMOUNT", 0),
    // Effects
    CHORUS = names("chorus", "Chorus", &["Off", "I", "II", "I + II"], 1),
    HISS = pct("chorus_noise", "Chorus noise", "NOISE", 0),
    SAT_ON = switch("saturation_on", "Saturation", "ON", false),
    SAT = pct("saturation", "Saturation amount", "AMOUNT", 300),
    SAT_AT = names("saturation_place", "Saturation place", &["Pre", "Post"], 0),
    HY_ON = switch("hyper_on", "Hyper chorus", "ON", false),
    HY_EIGHT = switch("hyper_eight", "Eight lines", "8 LINES", false),
    HY_DELAY = pct("hyper_delay", "Hyper chorus delay", "DELAY", 400),
    HY_BACK = pct("hyper_feedback", "Hyper chorus feedback", "FEEDB", 0),
    HY_MOD = pct("hyper_mod", "Hyper chorus modulation", "MOD", 400),
    HY_RATE = rate("hyper_rate", "Hyper chorus rate", "RATE", 400),
    HY_MOVE = pct("hyper_movement", "Hyper chorus movement", "MOVE", 300),
    HY_MOVES = rate("hyper_move_rate", "Hyper chorus movement rate", "M RATE", 250),
    HY_HIGH = hertz("hyper_high_pass", "Hyper chorus high pass", "HP", 200),
    HY_LOW = hertz("hyper_low_pass", "Hyper chorus low pass", "LP", 950),
    HY_PHASE = pct("hyper_phase", "Hyper chorus phase difference", "PHASE", 1000),
    HY_MIX = pct("hyper_mix", "Hyper chorus mix", "MIX", 400),
    EQ_ON = switch("eq_on", "Equalizer", "ON", false),
    EQ_LG = mid("eq_low_gain", "Low gain (18 dB)", "GAIN", 0),
    EQ_LF = hertz("eq_low_freq", "Low frequency", "FREQ", 250),
    EQ_LQ = pct("eq_low_q", "Low Q", "Q", 200),
    EQ_MG = mid("eq_mid_gain", "Middle gain (18 dB)", "GAIN", 0),
    EQ_MF = hertz("eq_mid_freq", "Middle frequency", "FREQ", 560),
    EQ_MQ = pct("eq_mid_q", "Middle Q", "Q", 200),
    EQ_HG = mid("eq_high_gain", "High gain (18 dB)", "GAIN", 0),
    EQ_HF = hertz("eq_high_freq", "High frequency", "FREQ", 800),
    EQ_HQ = pct("eq_high_q", "High Q", "Q", 200),
    DL_ON = switch("delay_on", "Delay", "ON", false),
    DL_SYNC = switch("delay_sync", "Delay follows the tempo", "SYNC", true),
    DL_STEP = steps("delay_step", "Delay step", 5),
    DL_TIME = times("delay_time", "Delay time", "TIME", echo_time, 800),
    DL_RIGHT = mid("delay_right", "Right tap", "R TAP", 0),
    DL_BACK = pct("delay_feedback", "Delay feedback", "FEEDB", 400),
    DL_TONE = mid("delay_tone", "Delay tone, dark to thin", "TONE", 0),
    DL_WIDE = pct("delay_stereo", "Delay stereo", "STEREO", 700),
    DL_BLUR = pct("delay_blur", "Delay blur", "BLUR", 200),
    DL_MIX = pct("delay_amount", "Delay amount", "AMOUNT", 300),
    RV_ON = switch("reverb_on", "Reverb", "ON", false),
    RV_LOW = hertz("reverb_low_cut", "Reverb low cut", "LOW C", 250),
    RV_HIGH = hertz("reverb_high_cut", "Reverb high cut", "HIGH C", 850),
    RV_PRE = times("reverb_predelay", "Reverb predelay", "PRE", predelay, 200),
    RV_LOOP = pct("reverb_pre_feedback", "Predelay feedback", "PRE FB", 0),
    RV_SIZE = pct("reverb_size", "Reverb size", "SIZE", 600),
    RV_DIFF = pct("reverb_diffusion", "Reverb diffusion", "DIFF", 700),
    RV_TIME = times("reverb_decay", "Reverb decay", "DECAY", room_time, 500),
    RV_DAMP = hertz("reverb_damping", "Reverb damping", "DAMP", 700),
    RV_WIDE = pct("reverb_width", "Reverb width", "WIDTH", 1000),
    RV_EARLY = pct("reverb_early", "Early reflections", "ER", 200),
    RV_DRY = pct("reverb_dry", "Reverb dry", "DRY", 1000),
    RV_WET = pct("reverb_wet", "Reverb wet", "WET", 300),
}

/// Up to 4 s.
fn delay(v: i32) -> f64 {
    4.0 * (f64::from(v) / 1000.0).powi(2)
}
/// Up to 3 s.
fn glide(v: i32) -> f64 {
    3.0 * (f64::from(v) / 1000.0).powi(3)
}
/// Up to 200 ms.
fn predelay(v: i32) -> f64 {
    0.2 * (f64::from(v) / 1000.0).powi(2)
}

const PAGE: Page = Page {
    name: "Lemon Twelve",
    word: "TWELVE",
    about: "Lemon Studio's two-oscillator polyphonic synthesizer of the eighties",
    secs: &[
        tab("SOUND", "DCO 1", 1, 10),
        line("DCO 2", 1, 13),
        line("CROSS MOD", 1, 4),
        sec("MIXER", 1, 4),
        line("VCF", 2, 9),
        sec("HPF", 2, 2),
        line("VCA", 1, 3),
        sec("ENV 1", 1, 4),
        sec("ENV 2", 1, 4),
        tab("LFO AND KEYS", "LFO 1", 2, 6),
        sec("LFO 2", 2, 6),
        sec("LFOS", 2, 2),
        line("KEYS", 2, 5),
        sec("ARPEGGIO", 2, 8),
        sec("MASTER", 2, 3),
        tab("MODULATION", "1", 2, 3),
        sec("2", 2, 3),
        line("3", 2, 3),
        sec("4", 2, 3),
        line("5", 2, 3),
        sec("6", 2, 3),
        line("7", 2, 3),
        sec("8", 2, 3),
        tab("EFFECTS", "CHORUS", 1, 2),
        sec("SATURATION", 1, 3),
        line("HYPER CHORUS", 1, 12),
        line("EQUALIZER", 1, 10),
        line("DELAY", 2, 10),
        line("REVERB", 1, 13),
    ],
    picture: None,
    text: None,
};

/// A wave for modulating: no care for its edges.
fn wave(shape: i32, t: f32) -> f32 {
    match shape {
        0 => sine(t),
        1 => triangle(t),
        2 => 2.0 * t - 1.0,
        _ => {
            if t < 0.5 {
                1.0
            } else {
                -1.0
            }
        }
    }
}

/// An LFO: its place, its random levels and the seconds since it was started.
struct Lfo {
    phase: f32,
    held: [f32; 2],
    since: f32,
    level: f32,
    noise: Noise,
}

impl Lfo {
    fn new(seed: u32) -> Lfo {
        let mut noise = Noise::new(seed);
        noise.bits();
        Lfo { phase: 0.0, held: [noise.next(), noise.next()], since: 0.0, level: 0.0, noise }
    }
    fn start(&mut self, phase: f32) {
        (self.since, self.phase) = (0.0, phase);
    }
    fn step(&mut self, shape: i32, turn: f32, dt: f32, fade: f32) {
        let t = self.phase;
        let level = match shape {
            0 | 1 => wave(shape, t),
            2 => 2.0 * t - 1.0,
            3 => 1.0 - 2.0 * t,
            4 => wave(3, t),
            5 => self.held[1],
            _ => self.held[0] + (self.held[1] - self.held[0]) * (0.5 - 0.5 * sine((t * 0.5 + 0.25).fract())),
        };
        self.phase += turn;
        if self.phase >= 1.0 {
            self.phase = self.phase.fract();
            self.held = [self.held[1], self.noise.next()];
        }
        self.since += dt;
        self.level = level * if fade > 0.0 { (self.since / fade).min(1.0) } else { 1.0 };
    }
}

pub struct Synth {
    lfos: [Lfo; 2],
    /// Moves the LFOs' speeds, from the last voice that has such a modulation.
    faster: [f32; 2],
    down: u64,
    man: bool,
    noise: Noise,
    fx: Fx,
}

pub struct Voice {
    waves: [[Edged; 3]; 2],
    /// The oscillators' last outputs, for what they modulate, and their plain phases.
    last: f32,
    turn: [f32; 2],
    ladder: Ladder,
    slopes: [Pole; 3],
    high: Svf,
    envs: [Env; 2],
    gate: Env,
    vca: f32,
    random: f32,
}

impl Synth {
    fn mono(c: &Ctx) -> bool {
        c.v[PLAY] >= 2
    }
    fn lfo_turn(&self, c: &Ctx, k: usize, dt: f32) -> f32 {
        let (at, tied) = [(RATE1, TIED1), (RATE2, TIED2)][k];
        let hz = if c.on(tied) {
            // Faster to the top, four beats to a 32nd.
            1.0 / division(9 - (c.v[at] * 9 + 500) / 1000, c.tempo)
        } else {
            lfo_hz(c.v[at]) as f32
        };
        (hz * 2f32.powf(4.0 * self.faster[k]) * dt).min(0.5)
    }
    fn starts(&mut self, c: &Ctx) {
        let first = self.down == 0 || c.time > self.down + 2 * STEP as u64;
        for (k, (trig, phase, tied)) in [(TRIG1, PHASE1, TIED1), (TRIG2, PHASE2, TIED2)].into_iter().enumerate() {
            if c.v[trig] == 0 && (first || c.on(RETRIG)) {
                // The phase counts while the LFO follows the tempo, up to half a cycle.
                let to = if c.on(tied) { 0.5 * c.n(phase) } else if c.on(RETRIG) { 0.0 } else { self.lfos[k].phase };
                self.lfos[k].start(to);
            }
        }
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Synth {
        Synth {
            lfos: [Lfo::new(3), Lfo::new(4)],
            faster: [0.0; 2],
            down: 0,
            man: false,
            noise: Noise::new(17),
            fx: Fx::new(rate),
        }
    }

    fn mode(&self, c: &Ctx) -> Mode {
        match c.v[PLAY] {
            0 | 1 => Mode::Poly(16),
            2 | 4 => Mode::Legato,
            _ => Mode::Mono,
        }
    }
    fn glide(&self, c: &Ctx) -> f32 {
        glide(c.v[PORTA]) as f32
    }
    fn slides_tied_only(&self, c: &Ctx) -> bool {
        matches!(c.v[PLAY], 0 | 2 | 3)
    }
    /// "Linear will take the same time regardless of distance."
    fn slides_evenly(&self, c: &Ctx) -> bool {
        c.v[PORTA_MODE] == 0
    }

    fn clock(&self, c: &Ctx, _index: u32) -> f32 {
        if !c.on(ARP) {
            0.0
        } else if c.on(ARP_SYNC) {
            division(c.v[ARP_STEP], c.tempo)
        } else {
            1.0 / (1.5 * 33f32.powf(c.n(ARP_RATE)))
        }
    }
    fn beat(&mut self, c: &Ctx, held: &[(u8, f32)], index: u32) -> Beat {
        let octaves = c.v[ARP_RANGE] as usize + 1;
        let (key, velocity) = match c.v[ARP_MODE] {
            0 => arpeggio(held, Run::Up, octaves, index, &mut self.noise),
            1 => arpeggio(held, Run::Both, octaves, index, &mut self.noise),
            2 => arpeggio(held, Run::Down, octaves, index, &mut self.noise),
            // Three sequences of their own, the same every time.
            k @ 3..=5 => {
                let mut dice = Noise::new((index % 16 + 1) * 1009 + k as u32 * 77);
                dice.bits();
                arpeggio(held, Run::Random, octaves, index, &mut dice)
            }
            _ => {
                let i = index as usize % (held.len() * octaves).max(1);
                let (key, velocity) = held[i % held.len().max(1)];
                ((usize::from(key) + 12 * (i / held.len())).min(127) as u8, velocity)
            }
        };
        Beat::one(key, velocity, 0.05 + 0.95 * c.n(ARP_GATE))
    }
    fn waits(&self, c: &Ctx) -> bool {
        c.on(ARP_WAIT)
    }
    fn holds(&self, c: &Ctx) -> bool {
        c.on(HOLD)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        self.starts(c);
        let wave = |align: usize| [Edged::default(), Edged::default(), Edged::at(if c.on(align) { 0.0 } else { 0.25 })];
        Voice {
            waves: [wave(ALIGN1), wave(ALIGN2)],
            last: 0.0,
            turn: [0.0; 2],
            ladder: Ladder::default(),
            slopes: Default::default(),
            high: Svf::default(),
            envs: Default::default(),
            gate: Env::default(),
            vca: 0.0,
            random: self.noise.next(),
        }
    }

    fn follow(&mut self, v: &mut Voice, _n: &Note, c: &Ctx, legato: bool) {
        self.starts(c);
        if !legato {
            v.envs.iter_mut().for_each(Env::retrigger);
            v.gate.retrigger();
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        if n.on {
            self.down = c.time;
        } else if !c.on(HOLD) || Self::mono(c) {
            v.envs.iter_mut().for_each(Env::release);
            v.gate.release();
        }
        let adsr = [crate::deep::adsr(c, A1), crate::deep::adsr(c, A2)];
        let gate = crate::parts::Adsr { attack: 0.001, hold: 0.0, decay: 0.0, sustain: 1.0, release: 0.008 };
        let [lfo1, lfo2] = [self.lfos[0].level, self.lfos[1].level];
        let [env1, env2] = [v.envs[0].level(), v.envs[1].level()];

        let mut goal = [0.0f32; GOALS.len()];
        for k in 0..8 {
            let at = FROM + 3 * k;
            let x = match c.v[at] {
                0 => continue,
                1 => env1,
                2 => env2,
                3 => lfo1,
                4 => lfo2,
                5 => n.velocity,
                6 => (n.pitch - 60.0) / 60.0,
                7 => c.wheel,
                8 => c.pitch,
                _ => v.random,
            };
            goal[c.v[at + 1] as usize] += x * c.n(at + 2);
        }
        self.faster = [goal[18], goal[19]];

        let part = |k: usize, by: f32| (c.n(k) + by).clamp(0.0, 1.0);
        let pitch = n.pitch + 12.0 * (c.v[OCTAVE] - 1) as f32 + c.v[TUNE] as f32 / 100.0 + 24.0 * goal[1];
        let moved = |a: usize, b: usize, e: usize, by: f32| {
            3.0 * c.n(a).powi(2) * lfo1 + 3.0 * c.n(b).powi(2) * lfo2 + 36.0 * c.n(e) * c.n(e).abs() * env2 + 24.0 * by
        };
        let steps = [
            key_hz(pitch + moved(LFOA1, LFOB1, ENV1, goal[2])) / c.rate,
            key_hz(pitch + moved(LFOA2, LFOB2, ENV2, goal[3]) + c.v[SEMI] as f32 + c.v[DETUNE] as f32 / 100.0) / c.rate,
        ];
        let width = |amount: usize, from: usize, by: f32| {
            let deep = 0.45 * c.n(amount);
            let x = match c.v[from] {
                0 => 0.5 + deep * (0.5 + 0.5 * lfo1),
                // By hand the slider is the width itself: a square at 50 %.
                1 => c.n(amount),
                _ => 0.5 + deep * env1,
            };
            (x + 0.45 * by).clamp(0.04, 0.96)
        };
        let widths = [width(PWM1, FROM1, goal[4]), width(PWM2, FROM2, goal[5])];
        let on = [[c.on(PULSE1), c.on(SAW1)], [c.on(PULSE2), c.on(SAW2)]];
        let subs = [
            if c.on(SUB1) { part(SUBV1, goal[20]) } else { 0.0 },
            if c.on(SUB2) { part(SUBV2, goal[21]) } else { 0.0 },
        ];
        // Up to four times the modulated frequency either way.
        let cross = [4.0 * part(CROSS1, goal[6]).powi(2), 4.0 * part(CROSS2, goal[7]).powi(2)];
        let levels = [part(LEVEL1, goal[8]), part(LEVEL2, goal[9])];
        let (noise, am) = (part(NOISE, goal[10]), part(AM, goal[11]));
        let sync = c.on(SYNC);

        let env = env1 * if c.v[POLARITY] == 0 { 1.0 } else { -1.0 };
        let away = (c.n(F_ENV) + goal[22]) * 9.0 * env
            + (c.n(F_LFO) + goal[23]) * 3.0 * lfo1
            + c.n(F_KEY) * (pitch - 60.0) / 12.0
            + 6.0 * goal[12];
        let cutoff = (8.0 * 2300f32.powf(c.n(CUT)) * 2f32.powf(away)).clamp(12.0, 20000.0);
        let res = part(RES, goal[13]);
        let fm = 3.0 * part(F_FM, goal[14]);
        let still = Rung::new(cutoff, res, c.rate);
        let high = c.on(HP_ON).then(|| Tuned::new(20.0 * 300f32.powf(part(HPF, goal[15])), 0.29, c.rate));
        let slope = c.v[SLOPE];
        let gain = 1.3
            * c.n(VOLUME)
            * (1.0 - c.n(VELOCITY) * (1.0 - n.velocity))
            * (1.0 + goal[16]).clamp(0.0, 2.0);
        let (pl, pr) = sides(c.n(PAN) + goal[17]);
        let soft = smooth(2000.0 * 0.004f32.powf(c.n(SMOOTH)), c.rate);
        let dt = 1.0 / c.rate;
        for (a, b) in l.iter_mut().zip(r) {
            let step1 = steps[0] * (1.0 + cross[1] * wave(c.v[SHAPE2], v.turn[1]));
            let step2 = steps[1] * (1.0 + cross[0] * wave(c.v[SHAPE1], v.turn[0]));
            // Turned back, a wave stands still: frequencies do not go below 0.
            let step = [step1.clamp(1e-6, 0.45), step2.clamp(1e-6, 0.45)];
            v.turn[0] = (v.turn[0] + step[0]).fract();
            v.turn[1] = (v.turn[1] + step[1]).fract();
            let mut out = [0.0f32; 2];
            for k in 0..2 {
                let master = (sync && k == 1).then_some(step[0]);
                let [pulse, saw, sub] = &mut v.waves[k];
                // All run on when switched off, in phase with each other.
                let p = pulse.step(step[k], Some(widths[k]), master);
                let s = saw.step(step[k], None, master);
                let q = sub.step(step[k] * 0.5, Some(0.5), None);
                out[k] = if on[k][0] { p * 0.5 } else { 0.0 } + if on[k][1] { s * 0.5 } else { 0.0 } + q * 0.6 * subs[k];
            }
            let one = out[0] * (1.0 - am + am * out[1] * 2.0);
            let x = one * levels[0] + out[1] * levels[1] + self.noise.next() * 0.5 * noise;
            let rung = if fm > 0.0 {
                let w = if c.v[F_SHAPE] == 0 { v.last } else { wave(c.v[F_SHAPE] - 1, v.turn[0]) };
                Rung::new(cutoff * (1.0 + fm * w).max(0.02), res, c.rate)
            } else {
                still
            };
            v.last = 2.0 * out[0];
            let x = x * 0.7;
            let mut y = match slope {
                3 => v.ladder.step(x, &rung, Pass::Low24),
                1 => v.ladder.step(x, &rung, Pass::Low12),
                // One pole, and one behind two.
                k => {
                    let one = smooth(cutoff, c.rate);
                    if k == 0 {
                        // The ladder adds its resonance's peak alone.
                        let peak = v.ladder.step(x, &rung, Pass::Band);
                        v.slopes[0].step(x, one) + peak * res
                    } else {
                        let y = v.ladder.step(x, &rung, Pass::Low12);
                        v.slopes[1].step(y, one)
                    }
                }
            };
            if let Some(t) = &high {
                y = v.high.step(y, t).2;
            }
            let e = [v.envs[0].step(&adsr[0], dt), v.gate.step(&gate, dt), v.envs[1].step(&adsr[1], dt)];
            v.vca += (e[c.v[VCA] as usize] - v.vca) * soft;
            y *= gain * v.vca;
            *a += y * pl;
            *b += y * pr;
        }
        let done = [v.envs[0].done(), v.gate.done(), v.envs[1].done()][c.v[VCA] as usize];
        !done || v.vca > 1e-4
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let dt = l.len() as f32 / c.rate;
        let man = c.on(MAN);
        for (k, (trig, form, wait, phase)) in
            [(TRIG1, FORM1, DELAY1, PHASE1), (TRIG2, FORM2, DELAY2, PHASE2)].into_iter().enumerate()
        {
            if c.v[trig] == 1 && man && !self.man {
                self.lfos[k].start(0.5 * c.n(phase));
            }
            let turn = self.lfo_turn(c, k, dt);
            self.lfos[k].step(c.v[form], turn, dt, delay(c.v[wait]) as f32);
        }
        self.man = man;
        let playing = c.time < self.down + 4 * STEP as u64;
        self.fx.run(c, l, r, playing);
    }

    fn tail(&self, c: &Ctx) -> f32 {
        0.1 + if c.on(HY_ON) { 0.2 + c.n(HY_BACK) } else { 0.0 }
            + if c.on(DL_ON) { 1.0 + 12.0 * c.n(DL_BACK) } else { 0.0 }
            + if c.on(RV_ON) { room_time(c.v[RV_TIME]) as f32 + 0.5 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.fx.clear();
    }
}

/// The two-button chorus' LFO speed and its delays' range in ms.
const CHORUSES: [(f32, f32, f32); 3] = [(0.513, 1.66, 5.35), (0.863, 1.66, 5.35), (9.75, 3.3, 3.7)];

/// The effects behind the voices.
struct Fx {
    wobble: Phase,
    lines: [Line; 2],
    wet: f32,
    kind: usize,
    hiss: Noise,
    hyper: [Line; 8],
    sway: Phase,
    travel: Phase,
    thin: [[Pole; 2]; 2],
    eq: [[Svf; 3]; 2],
    echoes: Echoes,
    blur: [Line; 4],
    hall: Hall,
    pre: [Line; 2],
    low: [Pole; 2],
}

/// The delays the echoes' blur and the reverb's diffusion smear with, seconds.
const SMEARS: [f32; 4] = [0.0127, 0.0191, 0.0143, 0.0217];

fn saturate(x: f32, amount: f32) -> f32 {
    let push = 1.0 + 9.0 * amount * amount;
    (x * push).tanh() / push.powf(0.6)
}

impl Fx {
    fn new(rate: f32) -> Fx {
        let line = |seconds: f32| Line::new((rate * seconds) as usize + 8);
        Fx {
            wobble: Phase(0.0),
            lines: std::array::from_fn(|_| line(0.02)),
            wet: 0.0,
            kind: 0,
            hiss: Noise::new(12),
            hyper: std::array::from_fn(|_| line(0.1)),
            sway: Phase(0.0),
            travel: Phase(0.0),
            thin: Default::default(),
            eq: Default::default(),
            echoes: Echoes::new(rate),
            blur: std::array::from_fn(|k| line(SMEARS[k] + 0.001)),
            hall: Hall::new(rate),
            pre: std::array::from_fn(|_| line(0.26)),
            low: Default::default(),
        }
    }

    fn clear(&mut self) {
        self.lines.iter_mut().chain(&mut self.hyper).chain(&mut self.blur).chain(&mut self.pre).for_each(Line::clear);
        (self.thin, self.eq, self.low) = Default::default();
        self.echoes.clear();
        self.hall.clear();
    }

    fn run(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32], playing: bool) {
        let sat = |l: &mut [f32], r: &mut [f32]| {
            for x in l.iter_mut().chain(r.iter_mut()) {
                *x = saturate(*x, c.n(SAT));
            }
        };
        if c.on(SAT_ON) && c.v[SAT_AT] == 0 {
            sat(l, r);
        }
        self.chorus(c, l, r, playing);
        if c.on(HY_ON) {
            self.hyper(c, l, r);
        }
        if c.on(EQ_ON) {
            self.eq(c, l, r);
        }
        if c.on(DL_ON) {
            self.delay(c, l, r);
        }
        if c.on(RV_ON) {
            self.reverb(c, l, r);
        }
        if c.on(SAT_ON) && c.v[SAT_AT] == 1 {
            sat(l, r);
        }
    }

    fn chorus(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32], playing: bool) {
        let kind = c.v[CHORUS] as usize;
        if kind > 0 {
            self.kind = kind - 1;
        }
        let (hz, near, far) = CHORUSES[self.kind];
        let slow = smooth(20.0, c.rate);
        let hiss = if kind > 0 && playing { 0.01 * c.n(HISS).powi(2) } else { 0.0 };
        for (a, b) in l.iter_mut().zip(r) {
            self.wet += (if kind > 0 { 1.0 } else { 0.0 } - self.wet) * slow;
            let dry = 0.5 * (*a + *b);
            let t = self.wobble.step(hz / c.rate);
            // The quick one moves as a sine, and both sides alike.
            let quick = self.kind == 2;
            let s = if quick { sine(t) } else { triangle(t) };
            let at = |s: f32| (near + (far - near) * (0.5 + 0.5 * s)) * 0.001 * c.rate;
            self.lines[0].write(dry);
            self.lines[1].write(dry);
            let x = self.lines[0].read(at(s));
            let y = self.lines[1].read(at(if quick { s } else { -s }));
            let h = self.hiss.next() * hiss;
            *a += (x * 0.8 - *a * 0.2) * self.wet + h;
            *b += (y * 0.8 - *b * 0.2) * self.wet + h;
        }
    }

    /// Four or eight moving delays that wander between the sides.
    fn hyper(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let n = if c.on(HY_EIGHT) { 8 } else { 4 };
        let base = (0.002 + 0.028 * c.n(HY_DELAY)) * c.rate;
        let deep = 0.9 * base.min(0.008 * c.rate) * c.n(HY_MOD).powi(2);
        let (turn, walk) = (lfo_hz(c.v[HY_RATE]) as f32 / c.rate, lfo_hz(c.v[HY_MOVES]) as f32 / c.rate);
        let back = 0.9 * c.n(HY_BACK);
        let (hp, lp) = (smooth(c.hz(HY_HIGH), c.rate), smooth(c.hz(HY_LOW), c.rate));
        let level = 1.6 / (n as f32).sqrt();
        let mix = c.n(HY_MIX);
        for (a, b) in l.iter_mut().zip(r) {
            let (t, w) = (self.sway.step(turn), self.travel.step(walk));
            let mut wet = [0.0f32; 2];
            for k in 0..n {
                let part = k as f32 / n as f32;
                let s = sine((t + part * c.n(HY_PHASE)).fract());
                // Each line has a length of its own, so that they never are one.
                let x = self.hyper[k].read(base * (1.0 + 0.61 * part) + deep * (1.0 + s) + 1.0);
                let input = if k % 2 == 0 { *a } else { *b };
                self.hyper[k].write(input + x * back);
                let side = (if k % 2 == 0 { -0.7 } else { 0.7 }) * (1.0 - c.n(HY_MOVE))
                    + c.n(HY_MOVE) * sine((w + part).fract());
                wet[0] += x * (0.5 - 0.5 * side);
                wet[1] += x * (0.5 + 0.5 * side);
            }
            for ((x, wet), [low, high]) in [a, b].into_iter().zip(wet).zip(&mut self.thin) {
                let y = high.step(wet * level, lp);
                let y = y - low.step(y, hp);
                *x += (y - *x) * mix;
            }
        }
    }

    fn eq(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let bands = [(EQ_LF, EQ_LQ, EQ_LG), (EQ_MF, EQ_MQ, EQ_MG), (EQ_HF, EQ_HQ, EQ_HG)]
            .map(|(f, q, g)| (Tuned::new(c.hz(f), 0.2 + 0.7 * c.n(q), c.rate), 10f32.powf(0.9 * c.n(g)) - 1.0));
        for (x, f) in l.iter_mut().zip(r).flat_map(|(a, b)| [(a, 0), (b, 1)]) {
            let low = self.eq[f][0].step(*x, &bands[0].0).0;
            let y = *x + low * bands[0].1;
            let y = y + self.eq[f][1].step(y, &bands[1].0).1 * bands[1].1;
            *x = y + self.eq[f][2].step(y, &bands[2].0).2 * bands[2].1;
        }
    }

    fn delay(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let time = if c.on(DL_SYNC) { division(c.v[DL_STEP], c.tempo) } else { echo_time(c.v[DL_TIME]) as f32 };
        let tone = c.n(DL_TONE);
        let e = Echoing {
            time: [time, time * 2f32.powf(c.n(DL_RIGHT))],
            feedback: c.n(DL_BACK),
            depth: 0.0,
            low_cut: if tone > 0.0 { 20.0 * 100f32.powf(tone) } else { 10.0 },
            high_cut: if tone < 0.0 { 18000.0 * 0.02f32.powf(-tone) } else { 18000.0 },
            mix: 1.0,
            cross: false,
        };
        let n = l.len();
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        x[..n].copy_from_slice(l);
        y[..n].copy_from_slice(r);
        self.echoes.run(&mut x[..n], &mut y[..n], &e);
        let (wide, blur, mix) = (c.n(DL_WIDE), 0.7 * c.n(DL_BLUR), c.n(DL_MIX));
        for i in 0..n {
            let mut wet = [x[i] - l[i], y[i] - r[i]];
            // Two short all-passes a side smear the echoes.
            for (s, w) in wet.iter_mut().enumerate() {
                for k in [2 * s, 2 * s + 1] {
                    let old = self.blur[k].read(SMEARS[k] * c.rate);
                    let new = *w + old * blur;
                    self.blur[k].write(new);
                    *w = old - new * blur;
                }
            }
            let m = 0.5 * (wet[0] + wet[1]);
            // Wide, the left tap is on the left and the right one on the right.
            l[i] += (m + (wet[0] - m) * wide) * mix;
            r[i] += (m + (wet[1] - m) * wide) * mix;
        }
    }

    fn reverb(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let n = l.len();
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        let cut = smooth(c.hz(RV_LOW), c.rate);
        let wait = predelay(c.v[RV_PRE]) as f32 * c.rate + 1.0;
        let (back, early, smear) = (0.85 * c.n(RV_LOOP), c.n(RV_EARLY), 0.65 * (1.0 - c.n(RV_DIFF)));
        let mut first = [[0.0f32; STEP]; 2];
        for i in 0..n {
            for (s, (x, input)) in [(&mut x[i], l[i]), (&mut y[i], r[i])].into_iter().enumerate() {
                let z = input - self.low[s].step(input, cut);
                let late = self.pre[s].read(wait);
                self.pre[s].write(z + late * back);
                // Less diffusion leaves single echoes of the start beside the smooth tail.
                let echo = self.pre[s].read(wait + (0.023 + 0.008 * s as f32) * c.rate);
                *x = late * (1.0 - 0.5 * smear) + echo * smear;
                first[s][i] = 0.5 * echo + 0.35 * self.pre[s].read(wait + (0.011 + 0.006 * s as f32) * c.rate);
            }
        }
        let (decay, size) = (room_time(c.v[RV_TIME]) as f32, c.n(RV_SIZE));
        self.hall.run(&mut x[..n], &mut y[..n], decay, size, c.hz(RV_HIGH), c.hz(RV_DAMP), 0.0, 1.0);
        let (dry, wet, wide) = (c.n(RV_DRY), c.n(RV_WET), c.n(RV_WIDE));
        for i in 0..n {
            let (m, s) = (0.5 * (x[i] + y[i]), 0.5 * (x[i] - y[i]) * wide);
            l[i] = l[i] * dry + (m + s + first[0][i] * early) * wet;
            r[i] = r[i] * dry + (m - s + first[1][i] * early) * wet;
        }
    }
}

instrument!(Twelve, Synth, PAGE, self::DEFS, "lemon-twelve", b"LemonStudioTwelv", [Synthesizer], &["Kepler Exo"],
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        suit(patch_of(words), v, A2);
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn a_voices_settings_count() {
        let on = [
            ("dco1_pulse", 1),
            ("dco2_pulse", 1),
            ("dco1_sub", 1),
            ("dco2_sub", 1),
            ("cross_1_to_2", 200),
            ("cross_2_to_1", 200),
            ("vcf_fm", 200),
            ("vcf_lfo", 300),
            ("hpf_on", 1),
            ("dco1_lfo2", 300),
            ("lfo1_rate", 900),
            ("lfo2_rate", 900),
            ("lfo1_delay", 200),
            ("lfo2_delay", 200),
            ("chorus_noise", 500),
            ("arpeggio_gate", 300),
        ];
        // Heard only while something else is switched on: the tests below.
        let mut silent = vec!["lfo_manual", "lfo1_phase", "lfo2_phase", "portamento_mode", "play_mode", "portamento"];
        silent.extend(DEFS.iter().map(|d| d.id).filter(|id| {
            ["mod", "arpeggio_", "hyper", "eq_", "delay", "reverb", "saturation"].iter().any(|p| id.starts_with(p))
        }));
        check::every_setting_counts::<Twelve>(&on, &silent, 0.4);
    }

    /// The settings from `ids`' first letters on, each at its ends against `base`.
    fn all_count(base: &[(&str, i32)], starts: &[&str], but: &[&str], notes: &[(u8, f32, f32, f32)], seconds: f32) {
        let plain = check::play::<Twelve>(base, "", notes, seconds, 0.5);
        for d in DEFS.iter().filter(|d| starts.iter().any(|s| d.id.starts_with(s)) && !but.contains(&d.id)) {
            let most = [d.range.0, d.range.1]
                .iter()
                .map(|&x| {
                    let mut set = base.to_vec();
                    set.push((d.id, x));
                    let h = check::play::<Twelve>(&set, "", notes, seconds, 0.5);
                    assert!(h.peak() < 8.0 && h.l.iter().all(|x| x.is_finite()), "{} at {x}: {}", d.id, h.peak());
                    h.l.iter().zip(&plain.l).chain(h.r.iter().zip(&plain.r)).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
                })
                .fold(0.0, f32::max);
            assert!(most > 1e-5, "{}", d.id);
        }
    }

    #[test]
    fn effects_count() {
        let base = [
            ("saturation_on", 1),
            ("hyper_on", 1),
            ("eq_on", 1),
            ("eq_low_gain", 400),
            ("eq_mid_gain", -400),
            ("eq_high_gain", 400),
            ("delay_on", 1),
            ("delay_step", 0),
            ("reverb_on", 1),
        ];
        let notes = [(57, 0.8, 0.0, 0.1), (64, 0.8, 0.3, 0.4)];
        all_count(&base, &["hyper", "eq_", "delay", "reverb", "saturation"], &["delay_time"], &notes, 0.6);
        all_count(&[("delay_on", 1), ("delay_sync", 0), ("delay_time", 600)], &["delay_time"], &[], &notes, 0.6);
    }

    #[test]
    fn keys_and_arpeggios_count() {
        let arp = [("arpeggio", 1), ("arpeggio_step", 0), ("arpeggio_mode", 1), ("arpeggio_range", 1)];
        let chord = [(57, 0.8, 0.0, 0.6), (64, 0.8, 0.01, 0.6)];
        // The first step waits for the song only when that is between steps.
        all_count(&arp, &["arpeggio"], &["arpeggio_rate", "arpeggio_quantize"], &chord, 0.7);
        all_count(&[("arpeggio", 1), ("arpeggio_sync", 0), ("arpeggio_rate", 900)], &["arpeggio_rate"], &[], &chord, 0.7);
        let tied = [(50, 0.8, 0.0, 0.3), (69, 0.8, 0.2, 0.5)];
        all_count(&[("portamento", 400)], &["portamento", "play_mode"], &[], &tied, 0.6);
        let lfo = [("lfo1_sync", 1), ("lfo1_rate", 800), ("dco1_lfo1", 600), ("lfo2_sync", 1), ("lfo2_rate", 800), ("dco1_lfo2", 600)];
        all_count(&lfo, &["lfo1_phase", "lfo2_phase"], &[], &tied, 0.4);
    }

    #[test]
    fn every_modulation_reaches_its_goal() {
        let notes = [(60, 0.9, 0.0, 0.3)];
        let base = [("cross_1_to_2", 100), ("cross_2_to_1", 100), ("dco1_pulse", 1), ("dco2_pulse", 1), ("dco1_sub", 1), ("dco2_sub", 1), ("hpf_on", 1), ("vcf_lfo", 200), ("dco1_lfo2", 300), ("lfo1_rate", 900), ("lfo2_rate", 900)];
        let play = |set: &[(&str, i32)]| {
            let mut all = base.to_vec();
            all.extend(set);
            check::play::<Twelve>(&all, "", &notes, 0.3, 0.6)
        };
        let plain = play(&[]);
        let apart = |h: &check::Heard| h.l.iter().zip(&plain.l).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        for (k, name) in GOALS.iter().enumerate().skip(1) {
            let slot = 1 + k % 8;
            let ids = ["source", "destination", "amount"].map(|x| format!("mod{slot}_{x}"));
            let h = play(&[(&ids[0], 5), (&ids[1], k as i32), (&ids[2], 700)]);
            assert!(apart(&h) > 1e-4 && h.peak() < 8.0, "{name}");
        }
        // Every source but the pitch wheel, which the test does not move, and the key, which is the middle one.
        for k in (1..SOURCES.len() as i32).filter(|k| ![6, 8].contains(k)) {
            assert!(apart(&play(&[("mod1_source", k), ("mod1_destination", 12), ("mod1_amount", -900)])) > 1e-4, "{k}");
        }
    }

    #[test]
    fn hard_sync_keeps_the_first_oscillators_pitch() {
        let set = [("dco1_level", 0), ("dco2_level", 1000), ("dco2_semitones", 7), ("dco2_sync", 1), ("vcf_cutoff", 1000), ("chorus", 0)];
        let h = check::play::<Twelve>(&set, "", &[(57, 0.8, 0.0, 1.0)], 1.0, 0.0);
        let own = 220.0 * 2f32.powf(7.08 / 12.0);
        assert!(h.tone(220.0, 0.2, 0.9) > 5.0 * h.tone(own, 0.2, 0.9));
    }
}
