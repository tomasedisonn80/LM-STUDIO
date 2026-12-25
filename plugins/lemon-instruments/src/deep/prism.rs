// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Prism: two parts of up to 512 partials each, shaped as a table of levels and pitches before any sound is made:
//! two timbres and their mix, sub partials, blur, prism, harmonizer, two filters, pluck and phaser. Each part has unison,
//! two envelopes and an LFO; a modulation matrix and the effects are shared.
//!
//! It plays the channels of FL's Harmor, whose manual page its controls follow. A part can play the partials of an
//! audio file named in the text line, or a picture; its units can be put in another order. The saved state's layout is not public: a file's bytes are kept, and only the
//! kind of patch is guessed from its name.

use std::sync::{Arc, LazyLock};

use super::drawn::{self, Curve, Table};
use super::partials::{Bank, Partials};
use super::waves::{CUSTOM, SHAPES};
use super::{
    adsr, echo_time, patch_of, room_time, sides, speed, spread, suit, Echoes, Echoing, Hall, Patch, Sway, LFO_SHAPES,
    SYNCS,
};
use crate::def::{line, made, sec, tab, Def, Page, Unit};
use crate::instrument;
use crate::parts::{cosine, drive, exp, exp2, wrap, key_hz, Chorus, Env, Noise, Phase, Pole};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound, Strum, Way, STEP};
use lemon_small_fx::Control;
use os_ui::Rect;

const WIDE: usize = 512;
const PARTS: usize = 2;

/// Names a part's settings by their place in it.
macro_rules! places {
    ($($name:ident)*) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms)]
        enum Place { $($name,)* COUNT }
        // The second filter's are reached from the first's.
        $(#[allow(dead_code)] const $name: usize = Place::$name as usize;)*
        const PART: usize = Place::COUNT as usize;
    };
}

places! {
    ON VOL PAN P_START P_RAND T1 T2 T_MIX T_MODE SUB1 SUB2 SUB3 SUB_BELOW PROTECT CLIP
    F_IN F_LEVEL F_START F_SPEED F_LOOP F_FORM F_SHARP
    B_MIX B_ATT B_DEC B_HARM R_AMT R_MODE R_VOL
    H_AMT H_WIDTH H_STR H_SHIFT H_GAP
    U_ORDER U_TYPE U_ALT U_PAN U_PITCH U_PHASE
    FREQ DETUNE T_DEPTH T_SPEED T_GAP
    F1 F1_FREQ F1_WIDTH F1_ENV F1_KEY F1_RES F1_SHAPE F1_RWIDTH F1_OFS F1_OSC
    F2 F2_FREQ F2_WIDTH F2_ENV F2_KEY F2_RES F2_SHAPE F2_RWIDTH F2_OFS F2_OSC F_MIX
    PLUCK PLUCK_BLUR
    X_MIX X_KIND X_SCALE X_WIDTH X_OFS X_SPEED X_KEY
    LOW MIDDLE HIGH
    A_ATT A_DEC A_SUS A_REL E_ATT E_DEC E_SUS E_REL E_PITCH
    L_SHAPE L_RATE L_SYNC L_FREE L_PITCH L_FILTER L_VOL
}
const FILTER: usize = F2 - F1;

const GLOBAL: usize = PARTS * PART;
const BALANCE: usize = GLOBAL;
const VEL: usize = GLOBAL + 1;
const LFO_ALL: usize = GLOBAL + 2;
const PRE: usize = GLOBAL + 3;
const POST: usize = GLOBAL + 4;
const PITCH: usize = GLOBAL + 5;
const BEND: usize = GLOBAL + 6;
const POLY: usize = GLOBAL + 7;
const SLIDE: usize = GLOBAL + 8;
const GLIDE: usize = GLOBAL + 9;
const D_AMT: usize = GLOBAL + 10;
const D_ASYM: usize = D_AMT + 1;
const D_TONE: usize = D_AMT + 2;
const D_WET: usize = D_AMT + 3;
const CHORUS: usize = D_AMT + 4;
const DELAY: usize = CHORUS + 4;
const REVERB: usize = DELAY + 6;
const COMP: usize = REVERB + 6;
const ROUTES: usize = COMP + 1;
const ROUTE_COUNT: usize = 8;
const PICTURE: usize = ROUTES + 3 * ROUTE_COUNT;
const P_LENGTH: usize = PICTURE + PARTS;
const P_PARTIALS: usize = P_LENGTH + 1;
// What the drawing page shows.
const E_PART: usize = P_LENGTH + 2;
const E_TARGET: usize = E_PART + 1;
const E_SOURCE: usize = E_PART + 2;
const E_POINT: usize = E_PART + 3;
const STRUM: usize = E_PART + 4;
const S_TIME: usize = STRUM + 1;
const S_BEND: usize = STRUM + 2;
const MOD: usize = STRUM + 3;
const FAST: usize = MOD + 3;
const UNITS: usize = FAST + 1;
const FX: usize = UNITS + PARTS;
const COUNT: usize = FX + 1;

const SOURCES: [&str; 12] = [
    "None",
    "Mod wheel",
    "Pitch wheel",
    "Velocity",
    "Key",
    "Envelope",
    "LFO",
    "Mod X",
    "Mod Y",
    "Mod Z",
    "Aftertouch",
    "Release speed",
];
/// What a part does to its row of partials, in its first order.
const UNIT_NAMES: [&str; 7] =
    ["Clip", "Harmonizer", "Blur across partials", "Filters, pluck, phaser", "EQ", "Blur", "Prism"];
const FX_NAMES: [&str; 5] = ["Distortion", "Chorus", "Delay", "Reverb", "Compression"];
const TARGETS: [&str; 20] = [
    "None",
    "Volume",
    "Pan",
    "Pitch",
    "Timbre mix",
    "Filter 1 freq",
    "Filter 1 res",
    "Filter 2 freq",
    "Filter 2 res",
    "Filter mix",
    "Pluck",
    "Prism",
    "Harmonizer",
    "Phaser mix",
    "Phaser offset",
    "Blur",
    "Unison pitch",
    "File start",
    "File speed",
    "Formant",
];
const FILTERS: [&str; 7] = ["Off", "Low pass", "Band pass", "Band stop", "High pass", "Phaser", "Drawn"];
const PEAKS: [&str; 7] = ["Classic", "Wide bump", "Double cone", "Wormhole", "Noise", "Low pass", "Drawn"];
const PHASERS: [&str; 7] = ["Classic", "Triangle", "Eggs", "Deep", "Twins", "Box", "Drawn"];
/// The last of those three: the shape is drawn.
const OWN: i32 = 6;

const PART_NAMES: [&str; PARTS] = ["A", "B"];
/// What a drawn curve moves: [`TARGETS`] but the first, then the shapes, over partials or frequencies.
const MOVES: usize = TARGETS.len() - 1;
const SHAPED: [&str; 11] = [
    "Timbre 1 levels",
    "Timbre 2 levels",
    "Partial phases",
    "Prism by partial",
    "Filter 1 shape",
    "Filter 2 shape",
    "Resonance 1 shape",
    "Resonance 2 shape",
    "Phaser shape",
    "Pluck by partial",
    "Equalizer",
];
const S_TIMBRE: usize = 0;
const S_PHASE: usize = 2;
const S_PRISM: usize = 3;
const S_FILTER: usize = 4;
const S_PEAK: usize = 6;
const S_PHASER: usize = 8;
const S_PLUCK: usize = 9;
const S_EQ: usize = 10;
const DRAWS: [&str; MOVES + SHAPED.len()] = {
    let mut to = [""; MOVES + SHAPED.len()];
    let mut k = 0;
    while k < to.len() {
        to[k] = if k < MOVES { TARGETS[k + 1] } else { SHAPED[k - MOVES] };
        k += 1;
    }
    to
};
/// What a curve that moves something is read by.
const BY: [&str; 9] = ["Time", "LFO", "Velocity", "Key", "Mod wheel", "Chance", "Mod X", "Mod Y", "Mod Z"];
const POINT_NAMES: [&str; drawn::POINTS] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19", "20",
    "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31", "32",
];

static TABLE: LazyLock<Vec<Def>> = LazyLock::new(|| {
    let mut t: Vec<Def> = Vec::with_capacity(COUNT);
    let mut add = |id: String, name: String, cap: &'static str, (unit, range, start): (Unit, (i32, i32), i32)| {
        t.push(Def { id: made(id), name: made(name), cap, unit, range, start });
    };
    let pct = |v| (Unit::Percent(1000), (0, 1000), v);
    let mid = |v| (Unit::Signed(1000), (-1000, 1000), v);
    let on = |v| (Unit::Switch, (0, 1), v);
    let time = |v| (Unit::Time(crate::def::seconds), (0, 1000), v);
    let hertz = |v| (Unit::Hertz(crate::def::cutoff), (0, 1000), v);
    let rate = |v| (Unit::Hertz(super::lfo_hz), (0, 1000), v);
    let count = |a, b, v| (Unit::Count, (a, b), v);
    let list = |n: &'static [&'static str], v| (Unit::Named(n), (0, n.len() as i32 - 1), v);
    for part in ["a", "b"] {
        let up = part.to_uppercase();
        let mut put = |id: &str, name: &str, cap: &'static str, what| {
            add(format!("{part}_{id}"), format!("Part {up} {name}"), cap, what)
        };
        put("on", "on", "ON", on(i32::from(part == "a")));
        put("volume", "volume", "VOL", pct(700));
        put("pan", "panning", "PAN", mid(0));
        put("phase", "phase", "PHASE", pct(0));
        put("phase_random", "phases: random partials to free running", "RAND", mid(0));
        put("timbre1", "timbre 1", "", list(&SHAPES, 2));
        put("timbre2", "timbre 2", "", list(&SHAPES, 3));
        put("timbre_mix", "timbre mix", "MIX", pct(0));
        put("timbre_mode", "timbre blending", "", list(&["Fade", "Subtract", "Multiply", "Maximum", "Minimum"], 0));
        put("sub1", "sub partial an octave down", "SUB 1", pct(0));
        put("sub2", "sub partial 2", "SUB 2", pct(0));
        put("sub3", "sub partial 3", "SUB 3", pct(0));
        put("sub_below", "sub partials all below the note", "BELOW", on(0));
        put("protect", "low partials kept from the filters", "PROT", pct(0));
        put("clip", "clipping of loud partials", "CLIP", pct(0));
        put("file", "plays the file", "FILE", on(0));
        put("file_level", "file's own levels", "LEVEL", pct(1000));
        put("file_start", "file start", "TIME", pct(0));
        put("file_speed", "file speed", "SPEED", mid(500));
        put("file_loop", "file loop", "", list(&["One shot", "Loop", "Ping pong"], 0));
        put("file_formant", "file formants kept", "FORM", pct(0));
        put("file_sharp", "file sharpening", "SHARP", pct(0));
        put("blur", "blur", "BLUR", pct(0));
        put("blur_attack", "blur attack", "ATT", time(250));
        put("blur_decay", "blur decay", "DEC", time(450));
        put("blur_harmonics", "blur across partials", "HARM", pct(0));
        put("prism", "prism", "PRISM", mid(0));
        put("prism_mode", "prism mode", "", list(&["Multiply", "Add"], 0));
        put("prism_volume", "prism follows the levels", "FROM VOL", pct(0));
        put("harmonizer", "harmonizer", "AMT", pct(0));
        put("harmonizer_width", "harmonizer copies", "WIDTH", count(1, 8, 2));
        put("harmonizer_strength", "harmonizer strength", "STR", pct(600));
        put("harmonizer_shift", "harmonizer shift, octaves", "SHIFT", (Unit::Percent(1000), (0, 3000), 1000));
        put("harmonizer_gap", "harmonizer gap, partials", "GAP", count(0, 16, 0));
        put("unison", "unison voices", "ORDER", count(1, 8, 1));
        put("unison_type", "unison type", "", list(&["Classic", "Uniform", "Random"], 0));
        put("unison_alternate", "unison with every other voice inverted", "ALT", on(0));
        put("unison_pan", "unison panning", "PAN", pct(700));
        put("unison_pitch", "unison pitch", "PITCH", pct(250));
        put("unison_phase", "unison phase", "PHASE", pct(1000));
        put("coarse", "pitch", "FREQ", (Unit::Cents(100), (-36, 36), 0));
        put("detune", "detune", "DETUNE", (Unit::Cents(1), (-100, 100), 0));
        put("tremolo", "tremolo", "DEPTH", pct(0));
        put("tremolo_speed", "tremolo speed", "SPEED", rate(720));
        put("tremolo_gap", "tremolo across the sides", "GAP", pct(500));
        for f in 1..=2 {
            let id = |s: &str| format!("filter{f}_{s}");
            let name = |s: &str| format!("filter {f} {s}");
            put(&id("kind"), &name("kind"), "", list(&FILTERS, i32::from(f == 1)));
            put(&id("freq"), &name("frequency"), "FREQ", hertz(850));
            put(&id("width"), &name("width"), "WIDTH", pct(350));
            put(&id("env"), &name("envelope"), "ENV", mid(0));
            put(&id("key"), &name("key tracking"), "KB", mid(300));
            put(&id("res"), &name("resonance"), "RES", pct(100));
            put(&id("shape"), &name("resonance shape"), "", list(&PEAKS, 0));
            put(&id("res_width"), &name("resonance width"), "WIDTH", pct(300));
            put(&id("offset"), &name("resonance offset"), "OFS", (Unit::Cents(10), (-240, 240), 0));
            put(&id("osc"), &name("self-oscillation"), "OSC", pct(0));
        }
        put("filter_mix", "filters: 1, both side by side, 2 after 1", "MIX", mid(0));
        put("pluck", "pluck", "PLUCK", pct(0));
        put("pluck_blur", "pluck also shortens the blur", "BLUR", on(0));
        put("phaser", "phaser", "MIX", pct(0));
        put("phaser_kind", "phaser kind", "", list(&PHASERS, 0));
        put("phaser_scale", "phaser scale", "", list(&["Octaves", "Hz", "Partials"], 0));
        put("phaser_width", "phaser width", "WIDTH", pct(300));
        put("phaser_offset", "phaser offset", "OFS", pct(0));
        put("phaser_speed", "phaser speed", "SPEED", mid(100));
        put("phaser_key", "phaser key tracking", "KB.T", mid(0));
        put("eq_low", "low partials", "LOW", mid(0));
        put("eq_mid", "middle partials", "MID", mid(0));
        put("eq_high", "high partials", "HIGH", mid(0));
        put("attack", "attack", "A", time(0));
        put("decay", "decay", "D", time(500));
        put("sustain", "sustain", "S", pct(850));
        put("release", "release", "R", time(300));
        put("env_attack", "envelope attack", "A", time(0));
        put("env_decay", "envelope decay", "D", time(450));
        put("env_sustain", "envelope sustain", "S", pct(0));
        put("env_release", "envelope release", "R", time(300));
        put("env_pitch", "envelope to pitch", "PITCH", mid(0));
        put("lfo_shape", "LFO shape", "", list(&LFO_SHAPES, 0));
        put("lfo_rate", "LFO rate", "RATE", rate(700));
        put("lfo_sync", "LFO tempo sync", "", list(&SYNCS, 0));
        put("lfo_free", "LFO free running", "FREE", on(0));
        put("lfo_pitch", "LFO to pitch", "PITCH", pct(0));
        put("lfo_filter", "LFO to filters", "FILTER", mid(0));
        put("lfo_volume", "LFO to volume", "VOL", pct(0));
    }
    let s = |s: &str| s.to_string();
    add(s("balance"), s("Balance of parts A and B"), "A - B", pct(500));
    add(s("velocity"), s("Velocity to volume"), "VEL", pct(700));
    add(s("lfo_all"), s("Depth of all LFOs"), "LFO", mid(1000));
    add(s("pre_volume"), s("Volume into the effects"), "PRE FX", pct(700));
    add(s("post_volume"), s("Volume after the effects"), "POST FX", pct(700));
    add(s("pitch"), s("Pitch"), "PITCH", (Unit::Cents(100), (-12, 12), 0));
    add(s("bend_range"), s("Pitch bend range"), "BEND", count(0, 24, 2));
    add(s("polyphony"), s("Polyphony"), "POLY", count(1, 24, 10));
    add(s("slide"), s("Slides"), "", list(&["Off", "Porta", "Legato"], 0));
    add(s("slide_time"), s("Slide time"), "TIME", time(300));
    add(s("distortion"), s("Distortion"), "AMT", pct(0));
    add(s("distortion_asymmetry"), s("Distortion asymmetry"), "ASYM", pct(0));
    add(s("distortion_filter"), s("Distortion filter"), "FILTER", hertz(900));
    add(s("distortion_wet"), s("Distortion wet"), "WET", pct(1000));
    add(s("chorus_on"), s("Chorus"), "ON", on(0));
    add(s("chorus_depth"), s("Chorus depth"), "DEPTH", pct(400));
    add(s("chorus_speed"), s("Chorus speed"), "SPEED", rate(400));
    add(s("chorus_mix"), s("Chorus mix"), "MIX", pct(500));
    add(s("delay_on"), s("Delay"), "ON", on(0));
    add(s("delay_time"), s("Delay time"), "TIME", (Unit::Time(echo_time), (0, 1000), 850));
    add(s("delay_sync"), s("Delay tempo sync"), "", list(&SYNCS, 3));
    add(s("delay_feedback"), s("Delay feedback"), "FB", pct(400));
    add(s("delay_offset"), s("Delay stereo offset"), "S.OFS", mid(0));
    add(s("delay_volume"), s("Delay volume"), "VOL", pct(300));
    add(s("reverb_on"), s("Reverb"), "ON", on(0));
    add(s("reverb_size"), s("Reverb size"), "SIZE", pct(500));
    add(s("reverb_decay"), s("Reverb decay"), "DEC", (Unit::Time(room_time), (0, 1000), 550));
    add(s("reverb_filter"), s("Reverb low pass"), "FILTER", hertz(850));
    add(s("reverb_damping"), s("Reverb damping"), "DAMP", pct(400));
    add(s("reverb_volume"), s("Reverb volume"), "VOL", pct(250));
    add(s("compression"), s("Compression"), "COMP", pct(0));
    for n in 1..=ROUTE_COUNT {
        add(format!("route{n}_source"), format!("Route {n} source"), "", list(&SOURCES, i32::from(n == 1)));
        add(format!("route{n}_amount"), format!("Route {n} amount"), "AMNT", mid(if n == 1 { 400 } else { 0 }));
        add(
            format!("route{n}_dest"),
            format!("Route {n} destination, both parts"),
            "",
            list(&TARGETS, if n == 1 { 5 } else { 0 }),
        );
    }
    add(s("a_picture"), s("Part A plays the picture"), "PART A", on(0));
    add(s("b_picture"), s("Part B plays the picture"), "PART B", on(0));
    add(s("picture_length"), s("Time across the picture"), "LENGTH", time(600));
    add(s("picture_partials"), s("Partials up the picture"), "PARTIALS", count(8, WIDE as i32, 128));
    add(s("draw_part"), s("Part to draw"), "", list(&PART_NAMES, 0));
    add(s("draw_target"), s("What the curve is for"), "", list(&DRAWS, 0));
    add(s("draw_source"), s("What the curve is read by"), "", list(&BY, 0));
    add(s("draw_point"), s("Point of the curve"), "", list(&POINT_NAMES, 0));
    add(s("strum"), s("Strumming of chords"), "", list(&["Off", "Up", "Down", "Alternate", "Random"], 0));
    add(s("strum_time"), s("Time from a chord's first note to its last"), "TIME", time(250));
    add(s("strum_tension"), s("Strumming quicker or slower at its end"), "TENSION", mid(0));
    add(s("mod_x"), s("Modulation X"), "X", mid(0));
    add(s("mod_y"), s("Modulation Y"), "Y", mid(0));
    add(s("mod_z"), s("Modulation Z"), "Z", mid(0));
    add(s("release_velocity"), s("Release velocity to the length of the release"), "REL VEL", pct(0));
    for part in ["a", "b"] {
        let name = format!("Part {} order of units", part.to_uppercase());
        add(format!("{part}_units"), name, "", count(0, drawn::orders(7), 0));
    }
    add(s("fx_order"), s("Order of effects"), "", count(0, drawn::orders(5), 0));
    assert_eq!(t.len(), COUNT);
    t
});

const PAGE: Page = Page {
    name: "Lemon Prism",
    word: "PRISM",
    about: "Lemon Studio's additive synthesizer of two shaped parts",
    secs: &[
        tab("A TIMBRE", "PART A", 1, 5),
        sec("TIMBRE", 1, 10),
        line("FILE", 1, 7),
        sec("BLUR", 1, 4),
        line("PRISM", 1, 3),
        sec("HARMONIZER", 1, 5),
        line("UNISON", 1, 6),
        sec("PITCH", 1, 2),
        sec("TREMOLO", 1, 3),
        tab("A SHAPE", "FILTER 1", 1, 10),
        line("FILTER 2", 1, 11),
        line("PLUCK", 1, 2),
        sec("PHASER", 1, 7),
        sec("EQ", 1, 3),
        line("VOLUME", 1, 4),
        sec("ENVELOPE", 1, 5),
        sec("LFO", 1, 7),
        tab("B TIMBRE", "PART B", 1, 5),
        sec("TIMBRE", 1, 10),
        line("FILE", 1, 7),
        sec("BLUR", 1, 4),
        line("PRISM", 1, 3),
        sec("HARMONIZER", 1, 5),
        line("UNISON", 1, 6),
        sec("PITCH", 1, 2),
        sec("TREMOLO", 1, 3),
        tab("B SHAPE", "FILTER 1", 1, 10),
        line("FILTER 2", 1, 11),
        line("PLUCK", 1, 2),
        sec("PHASER", 1, 7),
        sec("EQ", 1, 3),
        line("VOLUME", 1, 4),
        sec("ENVELOPE", 1, 5),
        sec("LFO", 1, 7),
        tab("GLOBAL & FX", "GLOBAL", 1, 10),
        line("DISTORTION", 1, 4),
        sec("CHORUS", 1, 4),
        line("DELAY", 1, 6),
        sec("REVERB", 1, 6),
        sec("COMP", 1, 1),
        line("ROUTES 1-4", 1, 12),
        line("ROUTES 5-8", 1, 12),
        tab("DRAWN & PICTURE", "PLAY A PICTURE", 1, 4),
        sec("PICTURE", 1, 0).panel(420.0, &PICTURED),
        line("CURVES", 4, 4).panel(WIDTH, &DRAWING),
        tab("PLAY & ORDER", "STRUM", 1, 3),
        sec("MODULATION X, Y, Z", 1, 3),
        sec("RELEASE", 1, 1),
        line("PART A", 2, 1).panel(200.0, &[order_of::<UNITS_A>("a_units")]),
        sec("PART B", 2, 1).panel(200.0, &[order_of::<UNITS_B>("b_units")]),
        sec("EFFECTS", 2, 1).panel(200.0, &[order_of::<FX>("fx_order")]),
        line("FILES FOR TIMBRES SET TO CUSTOM", 2, 0).panel(WIDTH, &OWN_WAVES),
    ],
    picture: None,
    text: Some(crate::def::Line {
        id: "file",
        heading: "SOUND FILE",
        show: |b| {
            let text = state::piece(state::text(b, COUNT), "");
            let status = if text.is_empty() {
                "The path of an audio file: a part with FILE on plays its partials"
            } else if std::path::Path::new(text).is_file() {
                "Played by the parts with FILE on"
            } else {
                "There is no such file"
            };
            (text.into(), status.into())
        },
        edit: |b, t| state::with_piece(b, COUNT, "", t),
    }),
};

const PICTURED: [Control; 1] = [Control::File {
    id: lemon_small_fx::PICTURE,
    x0: 0.0,
    y0: 8.0,
    x1: 420.0,
    y1: 28.0,
    show: |b| {
        let path = state::piece(state::text(b, COUNT), lemon_small_fx::PICTURE);
        let status = match path {
            "" => "A PNG, JPEG or BMP: time runs across it, partials go up, and light is loud",
            p if std::path::Path::new(p).is_file() => "Played by the parts switched on beside this",
            _ => "There is no such file",
        };
        (path.into(), status.into())
    },
    edit: |b, t| state::with_piece(b, COUNT, lemon_small_fx::PICTURE, t),
}];

const WIDTH: f32 = 760.0;
const UNITS_A: usize = UNITS;
const UNITS_B: usize = UNITS + 1;

/// The list of units or effects setting `K` puts in order.
const fn order_of<const K: usize>(id: &'static str) -> Control {
    Control::Graph {
        id,
        rect: Rect::new(0.0, 0.0, 200.0, 124.0),
        help: "Sound goes from the top to the bottom; click one to move it down, right-click to move it up",
        draw: |c, r, _, v, mouse| {
            if K == FX {
                drawn::paint_order(c, r, &FX_NAMES, v[K], mouse)
            } else {
                drawn::paint_order(c, r, &UNIT_NAMES, v[K], mouse)
            }
        },
        edit: |raw, v, s| {
            let new = if K == FX { drawn::edit_order::<5>(v[K], s) } else { drawn::edit_order::<7>(v[K], s) };
            drawn::with_values(raw, COUNT, &[(K, new?)])
        },
    }
}

macro_rules! wave {
    ($id:literal, $caption:literal, $x:literal, $y:literal) => {
        Control::File {
            id: $id,
            x0: $x,
            y0: $y,
            x1: $x + 370.0,
            y1: $y + 20.0,
            show: |b| {
                let path = state::piece(state::text(b, COUNT), $id);
                let missing = !path.is_empty() && !std::path::Path::new(path).is_file();
                (path.into(), if missing { "There is no such file" } else { $caption }.into())
            },
            edit: |b, t| state::with_piece(b, COUNT, $id, t),
        }
    };
}

const OWN_WAVES: [Control; 4] = [
    wave!("wave_a1", "Part A, timbre 1: the whole file is one cycle", 0.0, 8.0),
    wave!("wave_a2", "Part A, timbre 2", 390.0, 8.0),
    wave!("wave_b1", "Part B, timbre 1", 0.0, 68.0),
    wave!("wave_b2", "Part B, timbre 2", 390.0, 68.0),
];

macro_rules! button {
    ($at:literal, $id:literal, $caption:literal, $help:literal, $on:expr, $act:expr) => {
        Control::Button {
            id: $id,
            rect: Rect::new(100.0 * $at as f32, 240.0, 94.0, 20.0),
            caption: $caption,
            help: $help,
            on: $on,
            act: $act,
        }
    };
}

const DRAWING: [Control; 12] = [
    Control::List { id: "draw_part", rect: Rect::new(0.0, 0.0, 60.0, 20.0), names: &PART_NAMES },
    Control::List { id: "draw_target", rect: Rect::new(66.0, 0.0, 170.0, 20.0), names: &DRAWS },
    Control::Label { x: 256.0, y: 4.0, text: "BY" },
    Control::List { id: "draw_source", rect: Rect::new(276.0, 0.0, 110.0, 20.0), names: &BY },
    Control::List { id: "draw_point", rect: Rect::new(392.0, 0.0, 60.0, 20.0), names: &POINT_NAMES },
    Control::Graph {
        id: "curve",
        rect: Rect::new(0.0, 28.0, WIDTH, 204.0),
        help: "Drag a point, or a line to bend it; right-click adds or removes a point. The middle moves nothing, the bottom is silence for a volume",
        draw: |c, r, raw, v, _| {
            let (_, curve) = shown(raw, v);
            curve.paint(c, r, timed(v), v[E_POINT] as usize);
        },
        edit: |raw, v, s| {
            let (name, mut curve) = shown(raw, v);
            let (point, changed) = curve.draw_on(s, timed(v))?;
            let raw = if changed { state::with_piece(raw, COUNT, &name, &curve.write()) } else { raw.to_vec() };
            drawn::with_values(&raw, COUNT, &[(E_POINT, point as i32)])
        },
    },
    button!(
        0,
        "wait_here",
        "HOLD HERE",
        "The curve waits at the chosen point until the key is let go",
        |_| false,
        |b, v| { looped(b, v, |_, p| Some((p, p))) }
    ),
    button!(1, "loop_from", "LOOP FROM", "The loop of a held note starts at the chosen point", |_| false, |b, v| {
        looped(b, v, |a, p| Some((p, a.map_or(p, |a| a.1.max(p)))))
    }),
    button!(2, "loop_to", "LOOP TO", "The loop of a held note ends at the chosen point", |_| false, |b, v| {
        looped(b, v, |a, p| Some((a.map_or(p, |a| a.0.min(p)), p)))
    }),
    button!(
        3,
        "in_beats",
        "IN BEATS",
        "The ruler's seconds are beats of the song",
        |b| { state::Block::read(b, COUNT).is_some_and(|block| shown(b, &block.values).1.beats) },
        |b, v| {
            let (name, curve) = shown(b, v);
            Some(state::with_piece(b, COUNT, &name, &Curve { beats: !curve.beats, ..curve }.write()))
        }
    ),
    button!(4, "clear_curve", "CLEAR", "Forget this curve", |_| false, |b, v| {
        Some(state::with_piece(b, COUNT, &shown(b, v).0, ""))
    }),
    button!(
        5,
        "line_kind",
        "LINE TYPE",
        "Another kind of line to the chosen point; drag the line to bend it",
        |_| false,
        |b, v| {
            let (name, mut curve) = shown(b, v);
            let point = (v[E_POINT] as usize).min(curve.knees.len() - 1);
            // The first point has no line to it.
            let point = if point == 0 { 1 } else { point };
            let knee = curve.knees.get_mut(point)?;
            knee.kind = (knee.kind + 1) % drawn::LINES.len() as u8;
            drawn::with_values(&state::with_piece(b, COUNT, &name, &curve.write()), COUNT, &[(E_POINT, point as i32)])
        }
    ),
];

/// Whether the shown curve runs over seconds.
fn timed(v: &[i32]) -> bool {
    (v[E_TARGET] as usize) < MOVES && v[E_SOURCE] == 0
}

/// A curve's name in the text: the part, what it is for, and for one that moves something what it is read by.
fn name(part: usize, target: usize, source: usize) -> String {
    let part = ["a", "b"][part];
    if target < MOVES { format!("curve_{part}{target}_{source}") } else { format!("shape_{part}{}", target - MOVES) }
}

/// What a shape is before it is drawn.
fn plain(shape: usize) -> Curve {
    match shape {
        0 | 1 => Curve::of(&[(0.0, 1.0), (0.35, 0.45), (1.0, 0.0)]),
        S_PRISM => Curve::of(&[(0.0, 1.0), (1.0, 1.0)]),
        4 | 5 => Curve::of(&[(0.0, 1.0), (0.5, 1.0), (0.7, 0.0), (1.0, 0.0)]),
        6 | 7 => Curve::of(&[(0.0, 0.5), (0.4, 0.5), (0.5, 1.0), (0.6, 0.5), (1.0, 0.5)]),
        S_PHASER => Curve::of(&[(0.0, 1.0), (0.5, 0.0), (1.0, 1.0)]),
        _ => Curve::of(&[(0.0, 0.5), (1.0, 0.5)]),
    }
}

/// The curve the page shows, with its name.
fn shown(raw: &[u8], v: &[i32]) -> (String, Curve) {
    let target = v[E_TARGET] as usize;
    let name = name(v[E_PART] as usize, target, v[E_SOURCE] as usize);
    let curve =
        Curve::read(state::piece(state::text(raw, COUNT), &name)).unwrap_or_else(|| match target.checked_sub(MOVES) {
            Some(shape) => plain(shape),
            // The volume is at its full until a curve lowers it; the middle moves nothing else.
            None => plain(if target == 0 { S_PRISM } else { S_EQ }),
        });
    (name, curve)
}

fn looped(raw: &[u8], v: &[i32], f: fn(Option<(usize, usize)>, usize) -> Option<(usize, usize)>) -> Option<Vec<u8>> {
    let (name, mut curve) = shown(raw, v);
    if !timed(v) {
        return None;
    }
    curve.around = f(curve.around, (v[E_POINT] as usize).min(curve.knees.len() - 1));
    Some(state::with_piece(raw, COUNT, &name, &curve.write()))
}

/// A part's curves, ready to play.
struct Drawn {
    /// What each moves (a place in [`TARGETS`]), and what it is read by.
    moves: Vec<(usize, usize, Curve)>,
    shapes: [Option<Table>; SHAPED.len()],
    timbres: [[f32; WIDE]; 2],
}

impl Drawn {
    fn read(text: &str, part: usize) -> Drawn {
        let get = |target, source| Curve::read(state::piece(text, &name(part, target, source)));
        let moves = (0..MOVES)
            .flat_map(|t| (0..BY.len()).map(move |b| (t, b)))
            .filter_map(|(t, b)| Some((t + 1, b, get(t, b)?)))
            .collect();
        // One that is only heard when it is chosen has its plain form; the others do nothing until they are drawn.
        let chosen = |s: usize| (S_FILTER..=S_PHASER).contains(&s);
        let shapes: [Option<Table>; SHAPED.len()] =
            std::array::from_fn(|s| get(MOVES + s, 0).or_else(|| chosen(s).then(|| plain(s))).map(|c| c.table()));
        let timbres = std::array::from_fn(|t| {
            let own = format!("wave_{}{}", ["a", "b"][part], t + 1);
            if let Some(row) = super::waves::file_partials(state::piece(text, &own)) {
                return row;
            }
            let table = shapes[S_TIMBRE + t].as_ref();
            let plain = plain(S_TIMBRE + t);
            // Nine octaves of partials.
            let place = |k: usize| ((k + 1) as f32).log2() / 9.0;
            let mut row: [f32; WIDE] =
                std::array::from_fn(|k| table.map_or_else(|| plain.at(place(k)), |t| t.at(place(k))).powi(2));
            let whole = row.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-6);
            row.iter_mut().for_each(|x| *x /= whole);
            row
        });
        Drawn { moves, shapes, timbres }
    }
}

/// What the text holds.
pub struct Loaded {
    file: Option<Partials>,
    picture: Option<Partials>,
    parts: [Drawn; PARTS],
}

/// The middle C a picture is made for.
const PICTURE_HZ: f32 = 261.63;

/// A picture as partials over one second: its columns are moments, its rows partials from the bottom up.
fn pictured(path: &str) -> Option<Partials> {
    if path.is_empty() {
        return None;
    }
    let image = crate::more::image::Image::read(path)?;
    let frames = image.w.clamp(2, 2048);
    let light = |x: usize, y: usize| {
        let p = image.px[y * image.w + x];
        let [r, g, b] = [p >> 16, p >> 8, p].map(|c| (c & 255) as f32 / 255.0);
        0.3 * r + 0.59 * g + 0.11 * b
    };
    let mut levels = vec![0.0f32; frames * WIDE];
    for (f, row) in levels.chunks_mut(WIDE).enumerate() {
        let x = f * image.w / frames;
        for (k, to) in row.iter_mut().enumerate() {
            // The brightest of the pixels a partial covers, so that thin lines are not lost.
            let (from, to_row) = (k * image.h / WIDE, ((k + 1) * image.h).div_ceil(WIDE).min(image.h));
            *to = (from..to_row).map(|y| light(x, image.h - 1 - y)).fold(0.0, f32::max).powi(2);
        }
    }
    let loudest = levels.chunks(WIDE).map(|r| r.iter().map(|x| x * x).sum::<f32>().sqrt()).fold(0.0, f32::max);
    if loudest <= 0.0 {
        return None;
    }
    levels.iter_mut().for_each(|x| *x *= 1.2 / loudest);
    Some(Partials {
        pitch: PICTURE_HZ,
        hop: 1.0 / (frames - 1) as f32,
        wide: WIDE,
        frames,
        levels,
        bend: vec![1.0; frames],
    })
}

/// The level of every partial of the timbres, and the octaves each partial lies above the note.
struct Timbres {
    levels: Vec<[f32; WIDE]>,
    octaves: [f32; WIDE],
    /// 1, 2, 3 and so on.
    numbers: [f32; WIDE],
}

static TIMBRES: LazyLock<Timbres> = LazyLock::new(|| Timbres {
    levels: (0..SHAPES.len()).map(super::waves::partials).collect(),
    octaves: std::array::from_fn(|k| ((k + 1) as f32).log2()),
    numbers: std::array::from_fn(|k| (k + 1) as f32),
});

/// The voices of one part's unison, and the blurred levels.
struct Layer {
    banks: Vec<Bank<WIDE>>,
    blurred: [f32; WIDE],
}

struct Stack {
    layers: [Layer; PARTS],
    seen: u64,
}

const MOST: usize = 8;
const STACKS: usize = 26;

pub struct Synth {
    stacks: Vec<Stack>,
    bank: Option<Arc<Loaded>>,
    noise: Noise,
    chorus: Chorus,
    echoes: Echoes,
    hall: Hall,
    tone: [Pole; 2],
    /// How loud it is, for the compressor.
    level: f32,
    work: Box<Work>,
}

/// Tables a stretch is worked out in.
struct Work {
    level: [f32; WIDE],
    ratio: [f32; WIDE],
    copy: [f32; WIDE],
    turn: [f32; WIDE],
    left: [f32; WIDE],
    right: [f32; WIDE],
}

#[derive(Clone, Copy)]
struct Half {
    amp: Env,
    env: Env,
    lfo: Sway,
    wobble: Phase,
    /// The file's place, seconds, and the phaser's, cycles.
    at: f32,
    phaser: f32,
    /// The filters' own sines.
    rings: [Phase; 2],
    /// Places of the unison's voices, -1..1, for the random kind.
    any: [f32; MOST],
    /// The sub partials' phases.
    subs: [f32; 3],
}

pub struct Voice {
    stack: usize,
    half: [Half; PARTS],
    t: f32,
    /// When its key was let go.
    gone: Option<f32>,
}

/// A filter's level `x` octaves above its frequency; `wide` octaves from full to nothing.
#[inline(always)]
fn passes(kind: i32, x: f32, wide: f32) -> f32 {
    // A slope that is straight in decibels past its knee: 1, then 24 dB for every width.
    let fall = |x: f32| if x <= 0.0 { 1.0 } else { exp2(-3.986_313_7 * x / wide) };
    match kind {
        1 => fall(x),
        2 => fall(x.abs() - wide * 0.5),
        3 => 1.0 - fall(x.abs() - wide * 0.5),
        4 => fall(-x),
        5 => 0.5 + 0.5 * cosine(0.5 * x / wide),
        _ => 1.0,
    }
}

/// What resonance adds or takes `x` octaves from its peak.
#[inline(always)]
fn peaks(kind: i32, x: f32, wide: f32, res: f32, chance: f32) -> f32 {
    let bell = |x: f32| exp(-(x / wide) * (x / wide));
    match kind {
        0 => 1.0 + 9.0 * res * bell(x),
        1 => 1.0 + 5.0 * res * bell(x * 0.35),
        2 => 1.0 + 7.0 * res * ((1.0 - (x / wide - 1.2).abs()).max(0.0) + (1.0 - (x / wide + 1.2).abs()).max(0.0)),
        3 => (1.0 + 6.0 * res * (bell(x - 1.5 * wide) + bell(x + 1.5 * wide))) * (1.0 - res * bell(x)),
        4 => 1.0 - res + res * chance,
        // A peak, then a dip above it.
        _ => (1.0 + 7.0 * res * bell(x)) * if x > wide { 1.0 - 0.95 * res } else { 1.0 },
    }
}

#[inline(always)]
fn phased(kind: i32, t: f32) -> f32 {
    let u = wrap(t);
    match kind {
        0 => 0.5 + 0.5 * cosine(u),
        1 => (2.0 * u - 1.0).abs(),
        2 => (1.0 - (2.0 * u - 1.0).powi(2)).sqrt(),
        3 => (0.5 + 0.5 * cosine(u)).powi(5),
        4 => (cosine(u) * cosine(2.0 * u)).abs(),
        _ => {
            if u < 0.5 {
                1.0
            } else {
                0.0
            }
        }
    }
}

/// Multiplies `row` by `f` of each partial's octave and number, from 1.
#[inline(always)]
fn times(row: &mut [f32], octaves: &[f32], f: impl Fn(f32, f32) -> f32) {
    for ((g, o), m) in row.iter_mut().zip(octaves).zip(&TIMBRES.numbers) {
        *g *= f(*o, *m);
    }
}

/// Runs `$each` with `$kind` as a constant where it is one of those listed: a loop for each kind goes over many
/// partials at once, one loop that asks for the kind each time can't.
macro_rules! for_kind {
    ($kind:expr, [$($n:literal)*], $k:ident => $each:expr) => {
        match $kind {
            $($n => { const $k: i32 = $n; $each })*
            _ => { const $k: i32 = i32::MAX; $each }
        }
    };
}

/// Modulation X, Y and Z of a note, -1..1: the knobs, and what the note has of its own.
fn free(n: &Note, c: &Ctx) -> [f32; 3] {
    let own = [n.x, n.y, 0.0];
    std::array::from_fn(|k| (own[k] + c.n(MOD + k)).clamp(-1.0, 1.0))
}

impl Synth {
    #[allow(clippy::too_many_arguments)]
    fn part(
        &mut self,
        p: usize,
        v: &mut Voice,
        n: &Note,
        c: &Ctx,
        add: &[f32; TARGETS.len()],
        share: f32,
        l: &mut [f32],
        r: &mut [f32],
    ) -> bool {
        let at = p * PART;
        let len = l.len();
        let dt = 1.0 / c.rate;
        let past = len as f32 * dt;
        let q = |k: usize| c.n(at + k);
        let h = &mut v.half[p];
        let (mut amp, mut env) = (adsr(c, at + A_ATT), adsr(c, at + E_ATT));
        // Let go quickly the release is up to four times shorter, slowly as much longer.
        let hurry = if n.on { 1.0 } else { 4f32.powf(c.n(FAST) * (1.0 - 2.0 * n.release)) };
        (amp.release, env.release) = (amp.release * hurry, env.release * hurry);
        let from = h.amp.level();
        for _ in 0..len {
            h.amp.step(&amp, dt);
            h.env.step(&env, dt);
        }
        let to = h.amp.level();
        if from + to <= 0.0 {
            return !h.amp.done();
        }
        let bank = self.bank.clone();
        let drawn = bank.as_deref().map(|b| &b.parts[p]);
        let shape = |s: usize| drawn.and_then(|d| d.shapes[s].as_ref());
        let e = h.env.level();
        let turn = h.lfo.phase.0.rem_euclid(1.0);
        // What the drawn curves add to the routes; the one for the volume is a level instead.
        let (mut add, mut drawn_level) = (*add, 1.0);
        for (target, by, curve) in drawn.iter().flat_map(|d| &d.moves) {
            let y = match by {
                0 => curve.over(v.t, v.gone, c.tempo),
                1 => 0.5 + (curve.at(turn) - 0.5) * c.n(LFO_ALL),
                2 => curve.at(n.velocity),
                3 => curve.at(f32::from(n.key) / 127.0),
                4 => curve.at(c.wheel),
                5 => curve.at(0.5 + 0.5 * h.any[0]),
                k => curve.at(0.5 + 0.5 * free(n, c)[k - 6]),
            };
            if *target == 1 {
                drawn_level *= y;
            } else {
                add[*target] += 2.0 * y - 1.0;
            }
        }
        let lfo =
            h.lfo.step(c.v[at + L_SHAPE], speed(c.v[at + L_RATE], c.v[at + L_SYNC], c.tempo) * past) * c.n(LFO_ALL);
        let pitch = n.pitch
            + (c.v[PITCH] + c.v[at + FREQ]) as f32
            + c.v[at + DETUNE] as f32 / 100.0
            + 24.0 * q(E_PITCH) * e
            + 2.0 * q(L_PITCH) * q(L_PITCH) * lfo
            + 24.0 * add[3];
        let hz = key_hz(pitch);
        let note = hz.log2();
        let order = (c.v[at + U_ORDER] as usize).clamp(1, MOST);
        // Half the rate ends the row; many unison voices share a budget.
        let most = ((c.rate * 0.47 / hz) as usize).clamp(1, WIDE).min(2048 / order);
        let table = &*TIMBRES;
        let Work { level, ratio, copy, turn, left, right } = &mut *self.work;

        // The timbre.
        let mix = (q(T_MIX) + add[4]).clamp(0.0, 1.0);
        let timbre = |t: usize| {
            let which = c.v[at + T1 + t] as usize;
            drawn.filter(|_| which == CUSTOM).map_or(&table.levels[which], |d| &d.timbres[t])
        };
        let (one, two) = (timbre(0), timbre(1));
        let mode = c.v[at + T_MODE];
        for k in 0..most {
            let (a, b) = (one[k], two[k]);
            level[k] = match mode {
                0 => a + (b - a) * mix,
                1 => (b * mix - a * (1.0 - 0.5 * mix)).abs(),
                2 => a * (1.0 - mix) + a * b * (k + 1) as f32 * mix,
                3 => a.max(b * mix),
                _ => a * (1.0 - mix) + a.min(b) * mix,
            };
        }
        // The file's partials take the timbre's place.
        let mut bend = 1.0;
        let picture = bank.as_deref().and_then(|b| b.picture.as_ref()).filter(|_| c.on(PICTURE + p));
        let file = bank.as_deref().and_then(|b| b.file.as_ref()).filter(|_| c.on(at + F_IN));
        if let Some(f) = picture.or(file) {
            let whole = f.seconds().max(1e-3);
            let start = (q(F_START) + add[17]).clamp(0.0, 1.0) * whole;
            let place = start + h.at;
            let place = match c.v[at + F_LOOP] {
                0 => place,
                1 => place.rem_euclid(whole),
                _ => whole - (place.rem_euclid(2.0 * whole) - whole).abs(),
            };
            // A picture is a second long until it is stretched, and as many partials high as asked for.
            let (long, high) = match picture {
                Some(_) => (c.secs(P_LENGTH).max(0.02), WIDE as f32 / c.v[P_PARTIALS] as f32),
                None => (1.0, 1.0),
            };
            h.at += past / long * 2.0 * (q(F_SPEED) + add[18]);
            bend = f.at(place, copy);
            let kept = q(F_LEVEL);
            let sharp = 1.0 + 1.5 * q(F_SHARP);
            // Formants kept: a partial takes the level the file has at that frequency, whatever the note.
            let form = (q(F_FORM) + add[19]).clamp(0.0, 1.0);
            let stretch = (hz / f.pitch).powf(form) * high;
            for k in 0..most {
                let x = if high > 1.0 { (k as f32 + 0.5) * stretch - 0.5 } else { (k + 1) as f32 * stretch - 1.0 };
                let (i, g) = (x.max(0.0) as usize, x.max(0.0).fract());
                let get = |i: usize| if i < WIDE { copy[i] } else { 0.0 };
                let a = get(i) + (get(i + 1) - get(i)) * g;
                level[k] = (a.powf(sharp) * kept + if a > 1e-3 { 0.25 * (1.0 - kept) } else { 0.0 }) * 0.8;
            }
        }
        // What the filters, the pluck and the phaser are set to.
        let sway = 2.0 * q(L_FILTER) * lfo;
        let key = (pitch - 60.0) / 12.0;
        #[derive(Clone, Copy)]
        struct Set {
            kind: i32,
            at: f32,
            wide: f32,
            res: f32,
            shape: i32,
            peak: f32,
            narrow: f32,
        }
        let set: [Set; 2] = std::array::from_fn(|f| {
            let k = f * FILTER;
            let at_octave = c.hz(at + F1_FREQ + k).log2()
                + 7.0 * q(F1_ENV + k) * e
                + q(F1_KEY + k) * key
                + sway
                + 6.0 * add[5 + 2 * f];
            Set {
                kind: c.v[at + F1 + k],
                at: at_octave - note,
                wide: 0.12 + 2.2 * q(F1_WIDTH + k),
                res: (q(F1_RES + k) + add[6 + 2 * f]).clamp(0.0, 1.0),
                shape: c.v[at + F1_SHAPE + k],
                peak: at_octave - note + c.v[at + F1_OFS + k] as f32 / 120.0,
                narrow: 0.05 + 0.9 * q(F1_RWIDTH + k),
            }
        });
        let chances = [self.noise.bits(), self.noise.bits()];
        let blend = (q(F_MIX) + add[9]).clamp(-1.0, 1.0);
        let pluck = (q(PLUCK) + add[10]).clamp(0.0, 1.0);
        let since = v.t;
        let dies = if pluck > 0.0 { 0.15 * 200f32.powf(pluck) } else { 0.0 };
        let phaser = (q(X_MIX) + add[13]).clamp(0.0, 1.0);
        let offset = q(X_OFS) + add[14] + h.phaser + q(X_KEY) * key;
        h.phaser = (h.phaser + 4.0 * q(X_SPEED).abs() * q(X_SPEED) * past).fract();
        let wave = 0.1 + 3.9 * q(X_WIDTH);
        let kept = q(PROTECT);
        let stack = &mut self.stacks[v.stack];
        let layer = &mut stack.layers[p];
        let blur = (q(B_MIX) + add[15]).clamp(0.0, 1.0);
        let near = |s: f32| 1.0 - (-past / s.max(1e-4)).exp();
        let (rise, fall) = (
            near(c.secs(at + B_ATT)),
            near(if c.on(at + PLUCK_BLUR) { c.secs(at + B_DEC) * (1.0 - 0.95 * pluck) } else { c.secs(at + B_DEC) }),
        );
        let prism = q(R_AMT) + add[11];
        let follow = q(R_VOL);
        for unit in drawn::order::<7>(c.v[UNITS + p]) {
            match unit {
                0 => {
                    let clip = q(CLIP);
                    if clip > 0.0 {
                        let top = (1.0 - clip).powi(2) * 0.6 + 0.004;
                        level[..most].iter_mut().for_each(|x| *x = x.min(top) * (1.0 + 1.5 * clip));
                    }
                }
                1 => {
                    // Copies of the row further up.
                    let amount = (q(H_AMT) + add[12]).clamp(0.0, 1.0);
                    if amount > 0.0 {
                        copy[..most].copy_from_slice(&level[..most]);
                        let (jump, gap) = (2f32.powf(q(H_SHIFT)), c.v[at + H_GAP] as f32);
                        let (mut times, mut more, mut gain) = (1.0, 0.0, amount);
                        for _ in 0..c.v[at + H_WIDTH] {
                            times *= jump;
                            more += gap;
                            for k in 0..most {
                                let to = ((k + 1) as f32 * times + more).round() as usize;
                                if to > most {
                                    break;
                                }
                                level[to - 1] += copy[k] * gain;
                            }
                            gain *= q(H_STR);
                        }
                    }
                }
                2 => {
                    // Blur across the row, both ways, and over time.
                    let across = q(B_HARM);
                    if across > 0.0 {
                        let keep = 0.97 * across.sqrt();
                        for up in [true, false] {
                            let mut run = 0.0;
                            for i in 0..most {
                                let k = if up { i } else { most - 1 - i };
                                run += (level[k] - run) * (1.0 - keep);
                                level[k] = run;
                            }
                        }
                    }
                }
                3 => {
                    let octaves = &table.octaves[..most];
                    let mut rows = [[1.0f32; WIDE]; 2];
                    for (f, row) in rows.iter_mut().enumerate() {
                        let (s, row) = (set[f], &mut row[..most]);
                        if s.kind == 0 {
                            continue;
                        }
                        match shape(S_FILTER + f).filter(|_| s.kind == OWN) {
                            Some(own) => times(row, octaves, |o, _| own.at(0.5 + (o - s.at) / (4.0 * s.wide)).powi(2)),
                            None => for_kind!(s.kind, [1 2 3 4 5], K => times(row, octaves, move |o, _| passes(K, o - s.at, s.wide))),
                        }
                        if let Some(own) = shape(S_PEAK + f).filter(|_| s.shape == OWN) {
                            times(row, octaves, |o, _| {
                                let y = 2.0 * own.at(0.5 + (o - s.peak) / (4.0 * s.narrow)) - 1.0;
                                1.0 + s.res * if y > 0.0 { 9.0 * y } else { y }
                            });
                        } else if s.res > 0.0 {
                            let seed = chances[f];
                            let chance = move |m: f32| {
                                let bits = (seed ^ (m as u32 - 1).wrapping_mul(0x9e37_79b9)).wrapping_mul(0x85eb_ca6b);
                                (bits >> 24) as f32 / 100.0
                            };
                            for_kind!(s.shape, [0 1 2 3 4], K => times(row, octaves, move |o, m| {
                                peaks(K, o - s.peak, s.narrow, s.res, if K == 4 { chance(m) } else { 0.0 })
                            }));
                        }
                    }
                    let [row, second] = &mut rows;
                    let row = &mut row[..most];
                    // To the left the two side by side, to the right the second one after the first.
                    let m = blend.abs();
                    if blend == 0.0 && set[1].kind == 0 {
                        // The first alone.
                    } else if blend <= 0.0 {
                        row.iter_mut().zip(&*second).for_each(|(a, b)| *a = *a * (1.0 - m) + b * m);
                    } else {
                        row.iter_mut().zip(&*second).for_each(|(a, b)| *a = *a * (1.0 - m) + *a * b * m);
                    }
                    if dies > 0.0 {
                        let fall = move |m: f32| -since * dies * (0.15 + 0.12 * (m - 1.0) * (hz / 220.0));
                        match shape(S_PLUCK) {
                            Some(t) => times(row, octaves, |o, m| {
                                exp((fall(m) * exp2(8.0 * t.at(o / 9.0) - 4.0)).max(-40.0))
                            }),
                            None => times(row, octaves, move |_, m| exp(fall(m).max(-40.0))),
                        }
                    }
                    if phaser > 0.0 {
                        let scale = c.v[at + X_SCALE];
                        // Where a partial is on the wave: its octave, or its number, times this.
                        let (by_octave, by_number) = match scale {
                            0 => (1.0 / wave, 0.0),
                            1 => (0.0, hz / (400.0 * wave)),
                            _ => (0.0, 0.125 * wave),
                        };
                        let place = move |o: f32, m: f32| (o + note) * by_octave + m * by_number - offset;
                        let kind = c.v[at + X_KIND];
                        match shape(S_PHASER).filter(|_| kind == OWN) {
                            Some(t) => times(row, octaves, |o, m| 1.0 - phaser + phaser * t.at(wrap(place(o, m)))),
                            None => for_kind!(kind, [0 1 2 3 4], K => times(row, octaves, move |o, m| {
                                1.0 - phaser + phaser * phased(K, place(o, m))
                            })),
                        }
                    }
                    // The lowest partials can be kept from all of it.
                    if kept > 0.0 {
                        for (k, g) in row.iter_mut().take(4).enumerate() {
                            *g = g.max(kept * (1.0 - 0.2 * k as f32));
                        }
                    }
                    level[..most].iter_mut().zip(row).for_each(|(x, g)| *x *= *g);
                }
                4 => {
                    let tilt = [q(LOW), q(MIDDLE), q(HIGH)].map(|x| 0.9 * std::f32::consts::LOG2_10 * x);
                    let flat = tilt == [0.0; 3];
                    for k in 0..most {
                        let (o, mut g) = (table.octaves[k], 1.0);
                        if !flat {
                            let f = o + note;
                            let (low, high) =
                                ((1.0 - (f - 7.3).max(0.0) / 1.5).clamp(0.0, 1.0), ((f - 10.8) / 1.5).clamp(0.0, 1.0));
                            g *= exp2(tilt[0] * low + tilt[2] * high + tilt[1] * (1.0 - low.max(high)));
                        }
                        // Ten octaves from 20 Hz, 18 dB up or down.
                        if let Some(eq) = shape(S_EQ) {
                            g *= exp2(std::f32::consts::LOG2_10 * (1.8 * eq.at((o + note - 4.32) / 10.0) - 0.9));
                        }
                        level[k] *= g;
                    }
                }
                5 => {
                    for (x, b) in level[..most].iter_mut().zip(&mut layer.blurred) {
                        *b += (*x - *b) * if *x > *b { rise } else { fall };
                        *x += (*b - *x) * blur;
                    }
                }
                // Where the partials are: the row, bent by the prism.
                _ => {
                    for k in 0..most {
                        let m = (k + 1) as f32;
                        let own = shape(S_PRISM).map_or(1.0, |t| 2.0 * t.at(table.octaves[k] / 9.0) - 1.0);
                        let much = own * prism * (1.0 - follow + follow * (level[k] * m).min(1.0));
                        ratio[k] = if much == 0.0 {
                            m
                        } else if c.v[at + R_MODE] == 0 {
                            m * (1.0 + 0.25 * much * much.abs() * (m - 1.0) / (1.0 + 0.1 * (m - 1.0)))
                        } else {
                            (m + 0.5 * much * (m - 1.0).min(24.0)).max(0.05)
                        };
                    }
                }
            }
        }

        // Out: every unison voice reads the same table.
        let tremble = std::f32::consts::TAU * h.wobble.step(super::lfo_hz(c.v[at + T_SPEED]) as f32 * past);
        let (depth, gap) = (q(T_DEPTH), q(T_GAP) * std::f32::consts::PI);
        let trem = [1.0 - depth * (0.5 + 0.5 * tremble.sin()), 1.0 - depth * (0.5 + 0.5 * (tremble + gap).sin())];
        let loud = share * drawn_level * (q(VOL) + add[1]).clamp(0.0, 1.5) * (1.0 - q(L_VOL) * (0.5 - 0.5 * lfo)) * 0.5
            / (order as f32).sqrt();
        let (pl, pr) = sides(q(PAN) + add[2]);
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        let apart = (q(U_PITCH) + add[16]).clamp(0.0, 1.0).powi(2);
        for u in 0..order {
            let s = match c.v[at + U_TYPE] {
                // Closer in the middle, evenly, or anywhere.
                0 => spread(u, order) * spread(u, order).abs().sqrt(),
                1 => spread(u, order),
                _ => {
                    if order > 1 {
                        h.any[u]
                    } else {
                        0.0
                    }
                }
            };
            let step = hz * bend * dt * crate::parts::semitones(s * apart);
            let (gl, gr) = sides(spread(u, order) * q(U_PAN));
            let turned = if c.on(at + U_ALT) && u % 2 == 1 { -loud } else { loud };
            let (gl, gr) = (gl * pl * turned, gr * pr * turned);
            for k in 0..most {
                turn[k] = ratio[k] * step;
                left[k] = level[k] * gl;
                right[k] = level[k] * gr;
            }
            turn[most..].fill(0.0);
            layer.banks[u].run(WIDE, turn, left, right, &mut a[..len], &mut b[..len]);
        }
        // Sub partials and the filters' own sines stand beside the row, once.
        let below = c.on(at + SUB_BELOW);
        let subs =
            [(q(SUB1), 0.5), (q(SUB2), if below { 0.25 } else { 1.5 }), (q(SUB3), if below { 0.125 } else { 2.5 })];
        let osc: [f32; 2] = std::array::from_fn(|f| if set[f].kind == 0 { 0.0 } else { q(F1_OSC + f * FILTER) });
        for (k, (gain, times)) in subs.into_iter().enumerate() {
            if gain > 0.0 {
                let step = hz * times * dt;
                let mut t = h.subs[k];
                for i in 0..len {
                    let x = crate::parts::sine(t) * gain * loud * 0.7;
                    a[i] += x * pl;
                    b[i] += x * pr;
                    t = (t + step).fract();
                }
                h.subs[k] = t;
            }
        }
        for f in 0..2 {
            if osc[f] > 0.0 {
                let step = (2f32.powf(note + set[f].peak) * dt).min(0.45);
                for i in 0..len {
                    let x = crate::parts::sine(h.rings[f].step(step)) * osc[f] * loud * 0.6;
                    a[i] += x * pl;
                    b[i] += x * pr;
                }
            }
        }
        for i in 0..len {
            let g = from + (to - from) * (i + 1) as f32 / len as f32;
            l[i] += a[i] * g * trem[0];
            r[i] += b[i] * g * trem[1];
        }
        !h.amp.done()
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = Loaded;
    const PLAYS_ON: bool = true;

    fn new(rate: f32) -> Synth {
        LazyLock::force(&TIMBRES);
        let layer = || Layer { banks: vec![Bank::new(); MOST], blurred: [0.0; WIDE] };
        Synth {
            stacks: (0..STACKS).map(|_| Stack { layers: [layer(), layer()], seen: 0 }).collect(),
            bank: None,
            noise: Noise::new(81),
            chorus: Chorus::new(rate),
            echoes: Echoes::new(rate),
            hall: Hall::new(rate),
            tone: Default::default(),
            level: 0.0,
            work: Box::new(Work {
                level: [0.0; WIDE],
                ratio: [0.0; WIDE],
                copy: [0.0; WIDE],
                turn: [0.0; WIDE],
                left: [0.0; WIDE],
                right: [0.0; WIDE],
            }),
        }
    }

    fn load(text: &str) -> Option<Loaded> {
        Some(Loaded {
            file: Partials::load(state::piece(text, ""), WIDE),
            picture: pictured(state::piece(text, lemon_small_fx::PICTURE)),
            parts: std::array::from_fn(|p| Drawn::read(text, p)),
        })
    }
    fn take(&mut self, bank: Option<Arc<Loaded>>) -> Option<Arc<Loaded>> {
        std::mem::replace(&mut self.bank, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        if c.v[SLIDE] == 2 { Mode::Legato } else { Mode::Poly(c.v[POLY] as usize) }
    }
    fn bend(&self, c: &Ctx) -> f32 {
        c.v[BEND] as f32
    }
    fn glide(&self, c: &Ctx) -> f32 {
        if c.v[SLIDE] == 0 { 0.0 } else { c.secs(GLIDE) }
    }
    fn strum(&self, c: &Ctx) -> Option<Strum> {
        let way = [None, Some(Way::Up), Some(Way::Down), Some(Way::Turns), Some(Way::Random)][c.v[STRUM] as usize]?;
        Some(Strum { time: c.secs(S_TIME), way, tension: c.n(S_BEND) })
    }
    fn slides_tied_only(&self, _c: &Ctx) -> bool {
        true
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        let stack = (0..STACKS).min_by_key(|&k| self.stacks[k].seen).unwrap_or(0);
        self.stacks[stack].seen = c.time + 1;
        let now = c.now();
        let half = std::array::from_fn(|p| {
            let at = p * PART;
            let layer = &mut self.stacks[stack].layers[p];
            layer.blurred = [0.0; WIDE];
            let random = c.n(at + P_RAND);
            let bent = self.bank.as_ref().and_then(|b| b.parts[p].shapes[S_PHASE].as_ref());
            let free = if random > 0.0 { random * self.noise.unit() } else { 0.0 };
            for u in 0..(c.v[at + U_ORDER] as usize).clamp(1, MOST) {
                let wave = c.n(at + P_START) + free + if u > 0 { c.n(at + U_PHASE) * self.noise.unit() } else { 0.0 };
                for k in 0..WIDE {
                    let own = if random < 0.0 { -random * self.noise.unit() } else { 0.0 };
                    let drawn = bent.map_or(0.0, |t| t.at(((k + 1) as f32).log2() / 9.0) - 0.5);
                    layer.banks[u].place(k, ((k + 1) as f32 * wave + own + drawn).rem_euclid(1.0));
                }
            }
            let speed = f64::from(speed(c.v[at + L_RATE], c.v[at + L_SYNC], c.tempo));
            Half {
                amp: Env::default(),
                env: Env::default(),
                lfo: Sway::new(self.noise.bits(), if c.on(at + L_FREE) { (now * speed).fract() as f32 } else { 0.0 }),
                wobble: Phase((now * super::lfo_hz(c.v[at + T_SPEED])).fract() as f32),
                at: 0.0,
                phaser: 0.0,
                rings: [Phase(0.0); 2],
                any: std::array::from_fn(|_| self.noise.next()),
                subs: [0.0; 3],
            }
        });
        Voice { stack, half, t: 0.0, gone: None }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.gone = Some(v.t);
        for h in &mut v.half {
            h.amp.release();
            h.env.release();
        }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        self.stacks[v.stack].seen = c.time + 1;
        let first = &v.half[0];
        let lfo = crate::parts::sine(first.lfo.phase.0);
        let [x, y, z] = free(n, c);
        let key = (n.pitch - 60.0) / 60.0;
        let sources = [0.0, c.wheel, c.pitch, n.velocity, key, first.env.level(), lfo, x, y, z, n.pressure, n.release];
        let mut add = [0.0f32; TARGETS.len()];
        for k in (ROUTES..PICTURE).step_by(3) {
            add[c.v[k + 2] as usize] += sources[c.v[k] as usize] * c.n(k + 1);
        }
        let feel = 1.0 - c.n(VEL) * (1.0 - n.velocity);
        let balance = c.n(BALANCE);
        let mut alive = false;
        for p in 0..PARTS {
            if c.on(p * PART + ON) {
                let share = (2.0 * if p == 0 { 1.0 - balance } else { balance }).min(1.0) * feel;
                alive |= self.part(p, v, n, c, &add, share, l, r);
            }
        }
        v.t += l.len() as f32 / c.rate;
        alive
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let pre = 1.4 * c.n(PRE);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= pre;
        }
        for effect in drawn::order::<5>(c.v[FX]) {
            match effect {
                0 => {
                    let amount = c.n(D_AMT);
                    if amount > 0.0 {
                        let (lean, wet, cut) =
                            (0.4 * c.n(D_ASYM), c.n(D_WET), crate::parts::smooth(c.hz(D_TONE), c.rate));
                        for (s, x) in [&mut *l, &mut *r].into_iter().enumerate() {
                            for x in x.iter_mut() {
                                // Off centre into the curve, and back.
                                let y = drive(*x + lean, amount) - drive(lean, amount);
                                *x += (self.tone[s].step(y, cut) - *x) * wet;
                            }
                        }
                    }
                }
                1 => {
                    if c.on(CHORUS) {
                        self.chorus.run(l, r, super::lfo_hz(c.v[CHORUS + 2]) as f32, c.n(CHORUS + 1), c.n(CHORUS + 3));
                    }
                }
                2 => {
                    if c.on(DELAY) {
                        let t = delay(c);
                        let side = c.n(DELAY + 4);
                        let time = [t * (1.0 - 0.5 * side.max(0.0)), t * (1.0 + 0.5 * side.min(0.0))];
                        self.echoes.run(
                            l,
                            r,
                            &Echoing {
                                time,
                                feedback: c.n(DELAY + 3),
                                depth: 0.0,
                                low_cut: 80.0,
                                high_cut: 9000.0,
                                mix: c.n(DELAY + 5),
                                cross: side != 0.0,
                            },
                        );
                    }
                }
                3 => {
                    if c.on(REVERB) {
                        let high = c.hz(REVERB + 3);
                        self.hall.run(
                            l,
                            r,
                            room_time(c.v[REVERB + 2]) as f32,
                            0.4 + 1.6 * c.n(REVERB + 1),
                            high,
                            high * (1.0 - 0.9 * c.n(REVERB + 4)),
                            1.0,
                            c.n(REVERB + 5),
                        );
                    }
                }
                _ => {
                    let press = c.n(COMP);
                    let (up, down) = (1.0 - (-1.0 / (0.003 * c.rate)).exp(), 1.0 - (-1.0 / (0.12 * c.rate)).exp());
                    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                        let peak = a.abs().max(b.abs());
                        self.level += (peak - self.level) * if peak > self.level { up } else { down };
                        let g = if press > 0.0 { (0.35 / self.level.max(0.03)).powf(0.75 * press) } else { 1.0 };
                        *a *= g;
                        *b *= g;
                    }
                }
            }
        }
        let post = 1.4 * c.n(POST);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= post;
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let echoes = if c.on(DELAY) { delay(c) * (2.0 + 6.9 / (1.02 - c.n(DELAY + 3))).min(60.0) } else { 0.05 };
        echoes + if c.on(REVERB) { room_time(c.v[REVERB + 2]) as f32 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echoes.clear();
        self.hall.clear();
        self.stacks.iter_mut().for_each(|s| s.seen = 0);
        self.level = 0.0;
    }
}

fn delay(c: &Ctx) -> f32 {
    match c.v[DELAY + 2] {
        0 => echo_time(c.v[DELAY + 1]) as f32,
        k => (1.0 / speed(0, k, c.tempo)).min(Echoes::LONGEST),
    }
}

fn defs() -> Vec<Def> {
    TABLE.iter().map(|d| Def { ..*d }).collect()
}

instrument!(
    Prism,
    Synth,
    PAGE,
    defs(),
    "lemon-prism",
    b"LemonStudioPrism",
    [Synthesizer],
    &["Harmor", "Harmor_x64"],
    const WAS: &'static [usize] = &[STRUM, PICTURE];,
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        let kind = patch_of(words);
        suit(kind, v, A_ATT);
        match kind {
            Patch::Bass => (v[SLIDE], v[F1_FREQ], v[F1_ENV], v[SUB1]) = (2, 450, 450, 400),
            Patch::Pad => (v[U_ORDER], v[F1_FREQ], v[REVERB]) = (5, 650, 1),
            Patch::Lead => (v[U_ORDER], v[U_PITCH]) = (6, 350),
            Patch::Pluck => (v[PLUCK], v[REVERB]) = (600, 1),
            Patch::Keys => (v[PLUCK], v[T_MIX]) = (350, 500),
            Patch::Unknown => {}
        }
    }
);

#[cfg(test)]
mod tests {
    use super::super::check;
    use super::*;

    const FIRST: [(&str, i32); 35] = [
        ("a_timbre_mix", 400),
        ("a_sub2", 200),
        ("a_harmonizer", 300),
        ("a_blur", 300),
        ("a_blur_harmonics", 100),
        ("a_prism", 100),
        ("a_prism_volume", 200),
        ("a_unison", 3),
        ("a_unison_type", 1),
        ("a_tremolo", 300),
        ("a_filter1_env", 200),
        ("a_filter1_freq", 700),
        ("a_filter1_osc", 100),
        ("a_filter2_kind", 5),
        ("a_filter2_freq", 700),
        ("a_filter2_osc", 100),
        ("a_filter_mix", 300),
        ("a_pluck", 200),
        ("a_phaser", 300),
        ("a_env_pitch", 50),
        ("a_lfo_pitch", 200),
        ("a_lfo_filter", 100),
        ("a_env_sustain", 200),
        ("slide", 1),
        ("distortion", 200),
        ("chorus_on", 1),
        ("delay_on", 1),
        ("delay_sync", 0),
        ("delay_time", 600),
        ("reverb_on", 1),
        ("compression", 300),
        ("route2_source", 5),
        ("route2_amount", 200),
        ("route2_dest", 7),
        ("b_on", 1),
    ];

    #[test]
    fn every_setting_counts() {
        let mut on = FIRST.to_vec();
        for (n, [source, dest]) in [[3, 1], [4, 2], [6, 13], [1, 4], [3, 10], [5, 11]].into_iter().enumerate() {
            const IDS: [[&str; 3]; 6] = [
                ["route3_source", "route3_amount", "route3_dest"],
                ["route4_source", "route4_amount", "route4_dest"],
                ["route5_source", "route5_amount", "route5_dest"],
                ["route6_source", "route6_amount", "route6_dest"],
                ["route7_source", "route7_amount", "route7_dest"],
                ["route8_source", "route8_amount", "route8_dest"],
            ];
            on.extend([(IDS[n][0], source), (IDS[n][1], 200), (IDS[n][2], dest)]);
        }
        // Part B is part A again; its settings are tried switched on alone, below.
        let mut silent: Vec<&str> = TABLE[PART..GLOBAL].iter().map(|d| d.id).collect();
        silent.extend(["bend_range", "polyphony"]);
        silent.extend(TABLE[PICTURE..].iter().map(|d| d.id));
        silent.extend(TABLE[F_IN..=F_SHARP].iter().map(|d| d.id));
        check::every_setting_counts::<Prism>(&on, &silent, 0.4);
    }

    const BARE: [(&str, i32); 4] =
        [("a_filter1_kind", 0), ("a_timbre1", CUSTOM as i32), ("velocity", 0), ("a_release", 700)];

    fn heard(set: &[(&str, i32)], text: &str, notes: &[check::Played]) -> check::Heard {
        check::play::<Prism>(&[&BARE[..], set].concat(), text, notes, 1.0, 0.0)
    }

    #[test]
    fn drawn_curves_move_their_targets() {
        let note = [(57, 0.8, 0.0, 0.5)];
        let curve = |target: &str, by: usize, line: &str| {
            let t = DRAWS.iter().position(|d| *d == target).unwrap();
            state::put_piece("", &name(0, t, by), line)
        };
        // A sine that comes up over half a second and waits there; let go, it falls to nothing.
        let sine = "shape_a0=|0 1|0.05 0";
        let volume = curve("Volume", 0, "loop 1 1|0 0|0.4 1|0.6 0");
        let h = heard(&[], &format!("{volume}\n{sine}"), &note);
        assert!(h.rms(0.0, 0.05) < 0.25 * h.rms(0.42, 0.5) && h.rms(0.8, 0.9) < 0.01 * h.rms(0.42, 0.5));
        // An octave up is half of the pitch's two octaves.
        let pitch = curve("Pitch", 2, "|0 0.75|1 0.75");
        let h = heard(&[], &format!("{pitch}\n{sine}"), &note);
        assert!(h.tone(440.0, 0.1, 0.5) > 20.0 * h.tone(220.0, 0.1, 0.5));
        // Without one, nothing moves.
        let h = heard(&[], &format!("\n{sine}"), &note);
        assert!(h.tone(220.0, 0.1, 0.5) > 20.0 * h.tone(440.0, 0.1, 0.5));
    }

    #[test]
    fn drawn_shapes_are_heard() {
        let note = [(57, 0.8, 0.0, 0.9)];
        let play = |set: &[(&str, i32)], text: &str| heard(set, text, &note);
        let ratio = |h: &check::Heard| h.tone(880.0, 0.1, 0.9) / h.tone(220.0, 0.1, 0.9);
        let flat = "\nshape_a0=|0 1|1 1";
        assert!((ratio(&play(&[], flat)) - 1.0).abs() < 0.05);
        // A filter that lets only what lies above it through, and an equalizer that takes the top away.
        let high = format!("{flat}\nshape_a4=|0 0|0.45 0|0.55 1");
        let set = [("a_filter1_kind", OWN), ("a_filter1_freq", 480), ("a_filter1_key", 0)];
        assert!(ratio(&play(&set, &high)) > 5.0, "{}", ratio(&play(&set, &high)));
        assert!(ratio(&play(&[], &format!("{flat}\nshape_a10=|0 1|0.6 0"))) < 0.5);
        let plain = play(&[], flat);
        for (set, shape) in [
            (vec![], "shape_a2=|0 0|1 1"),
            (vec![("a_prism", 300)], "shape_a3=|0 0|1 1"),
            (vec![("a_filter1_kind", 1), ("a_filter1_shape", OWN), ("a_filter1_res", 800)], "shape_a6=|0 1|1 0"),
            (vec![("a_phaser", 800), ("a_phaser_kind", OWN)], "shape_a8=|0 0|1 1"),
            (vec![("a_pluck", 500)], "shape_a9=|0 0|1 1"),
        ] {
            let (own, other) = (play(&set, &format!("{flat}\n{shape}")), play(&set, flat));
            let far = own.l.iter().zip(&other.l).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
            assert!(far > 1e-3 && own.peak() < 4.0 && plain.peak() > 0.0, "{shape}: {far} {}", own.peak());
        }
    }

    #[test]
    fn units_and_effects_can_change_places() {
        let note = [(57, 0.8, 0.0, 0.9)];
        let far = |set: &[(&str, i32)], id: &'static str, order: i32| {
            let (one, two) = (heard(set, "", &note), heard(&[set, &[(id, order)]].concat(), "", &note));
            assert!(two.peak() < 4.0);
            one.l.iter().zip(&two.l).fold(0.0f32, |m, (a, b)| m.max((a - b).abs()))
        };
        // The low pass after the harmonizer takes away what the harmonizer adds after it.
        let first = drawn::order_index(&[3, 0, 1, 2, 4, 5, 6]);
        let set = [("a_harmonizer", 800), ("a_filter1_kind", 1), ("a_filter1_freq", 500)];
        assert!(far(&set, "a_units", first) > 0.01);
        assert_eq!(far(&set, "b_units", first), 0.0);
        let last = drawn::order_index(&[1, 2, 3, 4, 0]);
        assert!(far(&[("distortion", 800), ("delay_on", 1), ("delay_time", 500)], "fx_order", last) > 0.01);
    }

    #[test]
    fn chords_are_strummed() {
        let chord = [(48, 0.8, 0.0, 0.9), (55, 0.8, 0.0, 0.9), (64, 0.8, 0.0, 0.9)];
        let time = (0..=1000).find(|v| crate::def::seconds(*v) >= 0.4).unwrap();
        let sine = "\nshape_a0=|0 1|0.05 0";
        let starts = |way: i32| {
            let h = heard(&[("strum", way), ("strum_time", time)], sine, &chord);
            [130.8, 196.0, 329.6]
                .map(|hz| (0..9).find(|k| h.tone(hz, *k as f32 * 0.1, *k as f32 * 0.1 + 0.1) > 0.02).unwrap_or(9))
        };
        assert_eq!((starts(0), starts(1)), ([0; 3], [0, 2, 4]));
        assert_eq!(starts(2), [4, 2, 0]);
        // A chord's first note after another is down, then.
        assert_eq!(starts(3), starts(1));
    }

    #[test]
    fn notes_have_modulation_of_their_own() {
        let mut v = starts();
        let set = |v: &mut Vec<i32>, id: &str, x: i32| v[check::place::<Prism>(id)] = x;
        for (id, x) in [("route1_source", 7), ("route1_amount", 1000), ("route1_dest", 3), ("a_filter1_kind", 0)] {
            set(&mut v, id, x);
        }
        let mut voices = crate::voices::Voices::<Prism>::new(44100.0);
        voices.sound.take(Synth::load("\nshape_a0=|0 1|0.05 0").map(Arc::new));
        v[check::place::<Prism>("a_timbre1")] = CUSTOM as i32;
        voices.note_on(45, 1.0, Some(1), &v);
        voices.modulate(45, Some(1), 0, 0.5);
        let (mut l, mut r) = (vec![0.0; 22050], vec![0.0; 22050]);
        voices.render(&mut l, &mut r, &v);
        let h = check::Heard { l, r, rings: true };
        // Half of two octaves.
        assert!(h.tone(220.0, 0.1, 0.5) > 10.0 * h.tone(110.0, 0.1, 0.5));
    }

    fn starts() -> Vec<i32> {
        TABLE.iter().map(|d| d.start).collect()
    }

    #[test]
    fn a_file_is_a_timbre() {
        let file = check::wav(
            &(0..600).map(|i| 0.8 * (std::f32::consts::TAU * 3.0 * i as f32 / 600.0).sin()).collect::<Vec<_>>(),
        );
        let text = state::put_piece("", "wave_a1", file.path().to_str().unwrap());
        let h = heard(&[("a_filter1_kind", 0)], &text, &[(57, 0.8, 0.0, 0.9)]);
        assert!(h.tone(660.0, 0.1, 0.8) > 20.0 * h.tone(220.0, 0.1, 0.8));
    }

    #[test]
    fn a_picture_is_played() {
        // Its lowest quarter is lit in the first half, the one above it in the second.
        let (w, h) = (64usize, 64usize);
        let px: Vec<u32> = (0..w * h)
            .map(|i| (i % w, h - 1 - i / w))
            .map(|(x, y)| if (y / 16 == 0 && x < 32) || (y / 16 == 1 && x >= 32) { 0xffffff } else { 0 })
            .collect();
        let mut bmp = b"BM".to_vec();
        bmp.extend([54 + 4 * (w * h) as u32, 0, 54, 40, w as u32, h as u32].into_iter().flat_map(u32::to_le_bytes));
        bmp.extend([1u16, 32].into_iter().flat_map(u16::to_le_bytes));
        bmp.extend([0u32; 6].into_iter().flat_map(u32::to_le_bytes));
        for y in (0..h).rev() {
            bmp.extend(px[y * w..(y + 1) * w].iter().flat_map(|p| p.to_le_bytes()));
        }
        let file = tempfile::Builder::new().suffix(".bmp").tempfile().unwrap();
        std::fs::write(file.path(), bmp).unwrap();
        let text = state::put_piece("", "picture", file.path().to_str().unwrap());
        let seconds = TABLE[P_LENGTH].range.1;
        let length = (0..=seconds).find(|v| crate::def::seconds(*v) >= 0.8).unwrap();
        let set = [("a_picture", 1), ("picture_length", length), ("picture_partials", 8)];
        let h = heard(&set, &text, &[(57, 0.8, 0.0, 0.9)]);
        // Of eight partials the first two are in the lowest quarter, the third and fourth in the next.
        let tones = |a, b| [220.0, 440.0, 660.0, 880.0, 1100.0].map(|hz| h.tone(hz, a, b));
        let (one, two) = (tones(0.05, 0.3), tones(0.5, 0.75));
        assert!(one[0] > 0.02 && one[1] > 0.02 && one[2] < 0.1 * one[0] && one[4] < 1e-3, "{one:?}");
        assert!(two[2] > 0.02 && two[3] > 0.02 && two[0] < 0.1 * two[2], "{two:?}");
    }

    #[test]
    fn part_b_is_like_part_a() {
        let note = [(57, 0.8, 0.0, 0.3)];
        let a = check::play::<Prism>(&[("a_prism", 200), ("balance", 500)], "", &note, 0.4, 0.0);
        let b = check::play::<Prism>(&[("a_on", 0), ("b_on", 1), ("b_prism", 200)], "", &note, 0.4, 0.0);
        assert!((a.rms(0.1, 0.3) / b.rms(0.1, 0.3) - 1.0).abs() < 0.02);
        assert_eq!(
            TABLE[..PART].iter().map(|d| &d.id[1..]).collect::<Vec<_>>(),
            TABLE[PART..GLOBAL].iter().map(|d| &d.id[1..]).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_files_partials_take_the_timbres_place() {
        // A sound with partials 1 and 3 only.
        let x: Vec<f32> = (0..44100)
            .map(|i| i as f32 / 44100.0)
            .map(|t| 0.5 * (std::f32::consts::TAU * 220.0 * t).sin() + 0.25 * (std::f32::consts::TAU * 660.0 * t).sin())
            .collect();
        let mut bank = Synth::load("").unwrap();
        bank.file = Partials::of(&x, 44100.0, WIDE);
        let mut v: Vec<i32> = TABLE.iter().map(|d| d.start).collect();
        (v[F_IN], v[F1]) = (1, 0);
        let mut voices = crate::voices::Voices::<Prism>::new(44100.0);
        voices.sound.take(Some(Arc::new(bank)));
        voices.note_on(69, 1.0, None, &v);
        let (mut l, mut r) = (vec![0.0; 22050], vec![0.0; 22050]);
        voices.render(&mut l, &mut r, &v);
        let h = check::Heard { l, r, rings: true };
        let [one, two, three] = [440.0, 880.0, 1320.0].map(|hz| h.tone(hz, 0.1, 0.5));
        assert!((three / one - 0.5).abs() < 0.05 && two < 0.02 * one, "{one} {two} {three}");
    }
}
