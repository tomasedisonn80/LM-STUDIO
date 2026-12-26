// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes the factory presets of Press, Pulp Filter and Lemon Drop (their `Lemon` folder is written by hand) into
//! `factory-presets/`. They are Lemon Studio's own (CC0 1.0).
//!
//! ```text
//! cargo run --release -p os-session --example state_presets
//! ```

use std::path::Path;

use lemon_drop::state::{Mode, Paint, State as Drop};
use os_dsp::curve::{Curve, Point, ENVELOPE};
use os_engine::effects::love_philter::state as pf;
use os_engine::effects::maximus::state as mx;
use os_session::presets::{encode, Header};

fn write(plugin: &str, path: &str, state: &[u8]) {
    let id = format!("clap:org.lemonstudio.{}", plugin.to_lowercase().replace(' ', "-"));
    let header = Header { plugin: plugin.into(), id, format: "clap".into(), body: String::new() };
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("factory-presets").join(plugin).join(format!("{path}.ospreset"));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, encode(&header, state)).unwrap();
}

// ---------------------------------------------------------------------------------------------------------------
// Press

/// One band: gains in dB, times in ms, a compressor above `over` dB at `ratio`, a gate below `gate` dB (0: none).
#[derive(Clone, Copy)]
struct Band {
    mode: i32,
    pre: f64,
    post: f64,
    att: f64,
    rel: f64,
    over: f64,
    ratio: f64,
    gate: f64,
    sat: i32,
    sep: i32,
}

const FLAT: Band = Band {
    mode: mx::MODE_ON,
    pre: 0.0,
    post: 0.0,
    att: 2.0,
    rel: 85.0,
    over: 0.0,
    ratio: 20.0,
    gate: 0.0,
    sat: 0,
    sep: 0,
};
const OFF: Band = Band { mode: mx::MODE_OFF, ..FLAT };

const fn band(over: f64, ratio: f64, att: f64, rel: f64, post: f64) -> Band {
    Band { over, ratio, att, rel, post, ..FLAT }
}

fn knob(db: f64) -> i32 {
    ((6.0 * 10f64.powf(db / 20.0) + 1.0).ln() / 7f64.ln() * 1000.0).round() as i32
}

fn time(ms: f64) -> i32 {
    (((ms / 2.0 + 1.0).ln() / 501f64.ln()) * 10000.0).round() as i32
}

/// A level in dB on the map's scale, where 0 dB is 0.5 and +12 dB is 1.
fn place(db: f64) -> f64 {
    ((1.0 + 2.0 * 10f64.powf(db / 20.0)).ln() / 3f64.ln() / 2.0).min(1.0)
}

fn map(b: &Band) -> mx::Map {
    let top = 12.0;
    let mut at = vec![(0.0, 0.0)];
    if b.gate != 0.0 {
        at.push((place(b.gate - 4.0), place(b.gate - 30.0)));
        at.push((place(b.gate), place(b.gate)));
    }
    at.push((place(b.over), place(b.over)));
    at.push((1.0, place(b.over + (top - b.over) / b.ratio)));
    let mut m = mx::Map::default_map();
    let mut last = 0.0;
    m.points = at
        .into_iter()
        .map(|(x, y)| {
            let mut p = mx::MapPoint::new(x - last, y);
            last = x;
            p.rest[2] = 2;
            p
        })
        .collect();
    m.points[0].rest[2] = 0;
    m
}

/// The split (`None`: one band), then LOW, MID, HIGH and MASTER.
fn press(split: Option<(f64, f64)>, bands: [Band; 4]) -> Vec<u8> {
    let mut st = mx::State::new_default();
    let cross = |hz: f64| ((hz / 30.0).ln() / (16000.0f64 / 30.0).ln() * 65536.0).round() as i32;
    if let Some((low, high)) = split {
        st.set_param(mx::P_LOW_FREQ, cross(low));
        st.set_param(mx::P_HIGH_FREQ, cross(high));
    }
    for (i, b) in bands.iter().enumerate() {
        // One band: MID, not compressing, carries the whole sound to MASTER.
        let b = match split {
            None if i == mx::MID => Band { mode: mx::MODE_COMP_OFF, ..FLAT },
            None if i < mx::MASTER => OFF,
            _ => *b,
        };
        let mut set = |k: usize, v: i32| st.set_param(mx::band(i, k), v);
        set(mx::B_MODE, b.mode);
        set(mx::B_PRE, knob(b.pre));
        set(mx::B_POST, knob(b.post));
        set(mx::B_SEP, b.sep);
        set(mx::B_THRES, b.sat);
        set(mx::B_ATT, time(b.att));
        set(mx::B_REL, time(b.rel));
        *st.map_mut(i) = map(&b);
    }
    st.store_spare();
    press::plugin_state_from_fl(&st.to_bytes())
}

fn all_press() {
    let b = band;
    let w = |name: &str, split, bands| write("Press", name, &press(split, bands));
    write("Press", "Default", &press::plugin_state_from_fl(&mx::State::new_default().to_bytes()));
    let three = Some((180.0, 3200.0));
    let ess = |over, ratio| Band { over, ratio, att: 0.5, rel: 60.0, ..FLAT };
    w("De-essing/Soft S", Some((2000.0, 7500.0)), [FLAT, FLAT, ess(-14.0, 4.0), FLAT]);
    w("De-essing/Hard S", Some((2000.0, 6000.0)), [FLAT, FLAT, ess(-24.0, 12.0), FLAT]);
    w(
        "Enhancer/Air lift",
        Some((200.0, 6000.0)),
        [FLAT, FLAT, Band { pre: 4.0, ..b(-9.0, 3.0, 3.0, 90.0, 1.0) }, FLAT],
    );
    w(
        "Enhancer/Low weight",
        Some((140.0, 3000.0)),
        [Band { pre: 4.0, sat: 300, ..b(-7.0, 4.0, 15.0, 140.0, 0.0) }, FLAT, FLAT, FLAT],
    );
    w(
        "Enhancer/Presence",
        Some((600.0, 4500.0)),
        [FLAT, Band { pre: 3.5, ..b(-10.0, 2.5, 6.0, 110.0, 0.5) }, FLAT, FLAT],
    );
    w(
        "Enhancer/Loudness glue",
        three,
        [
            b(-12.0, 2.0, 20.0, 200.0, 2.0),
            b(-12.0, 2.0, 10.0, 160.0, 2.0),
            b(-12.0, 2.0, 4.0, 120.0, 2.5),
            b(-3.0, 8.0, 2.0, 80.0, 0.0),
        ],
    );
    w("Fancy/Wreckage", None, [OFF, OFF, OFF, Band { pre: 18.0, sat: 900, ..b(-18.0, 20.0, 0.1, 15.0, -6.0) }]);
    w(
        "Fancy/Grit under clean",
        three,
        [FLAT, Band { pre: 14.0, sat: 700, ..b(-14.0, 6.0, 1.0, 40.0, -9.0) }, FLAT, FLAT],
    );
    w(
        "Fancy/Zero-delay dirt",
        None,
        [OFF, OFF, OFF, Band { pre: 10.0, sat: -650, att: 0.0, ..b(-4.0, 10.0, 0.0, 30.0, -4.0) }],
    );
    w("Fancy/Hard gate", None, [OFF, OFF, OFF, Band { gate: -24.0, att: 0.5, rel: 40.0, ..FLAT }]);
    w("Fancy/Middle gate", Some((300.0, 3500.0)), [FLAT, Band { gate: -20.0, rel: 70.0, ..FLAT }, FLAT, FLAT]);
    w(
        "Fancy/Dusty tape",
        Some((120.0, 5000.0)),
        [
            b(-8.0, 3.0, 20.0, 150.0, 0.0),
            Band { sat: 550, pre: 6.0, post: -5.0, ..FLAT },
            Band { post: -7.0, ..FLAT },
            Band { sep: 500, ..FLAT },
        ],
    );
    w(
        "Fancy/Middle opens",
        Some((250.0, 2800.0)),
        [
            Band { post: -4.0, ..FLAT },
            Band { gate: -14.0, pre: 3.0, rel: 220.0, ..FLAT },
            Band { post: -4.0, ..FLAT },
            FLAT,
        ],
    );
    w(
        "Fancy/Odd pumping",
        Some((90.0, 900.0)),
        [b(-20.0, 16.0, 30.0, 400.0, 5.0), b(-6.0, 2.0, 1.0, 20.0, -2.0), b(-22.0, 10.0, 60.0, 600.0, 4.0), FLAT],
    );
    w("Insert/Solo limiter", None, [OFF, OFF, OFF, b(-5.0, 20.0, 1.0, 90.0, 1.5)]);
    w("Insert/Loop squash", None, [OFF, OFF, OFF, Band { pre: 6.0, ..b(-16.0, 8.0, 8.0, 55.0, 2.0) }]);
    w(
        "Insert/Kick breathe",
        Some((110.0, 4000.0)),
        [b(-12.0, 6.0, 25.0, 190.0, 3.0), FLAT, FLAT, b(-4.0, 4.0, 10.0, 250.0, 0.0)],
    );
    w("Insert/Parallel squash", None, [OFF, OFF, OFF, b(-28.0, 3.0, 3.0, 130.0, 7.0)]);
    w("Insert/Drum bite", None, [OFF, OFF, OFF, b(-10.0, 4.0, 18.0, 70.0, 3.0)]);
    w("Insert/Drum snap", None, [OFF, OFF, OFF, b(-14.0, 3.0, 35.0, 50.0, 3.5)]);
    w(
        "Insert/Drum thud",
        Some((160.0, 5000.0)),
        [b(-14.0, 4.0, 40.0, 180.0, 4.0), b(-8.0, 2.0, 10.0, 90.0, 0.0), FLAT, b(-4.0, 6.0, 5.0, 90.0, 0.0)],
    );
    w(
        "Insert/Drum crack",
        Some((220.0, 2500.0)),
        [FLAT, b(-13.0, 4.0, 22.0, 60.0, 3.5), b(-13.0, 3.0, 12.0, 45.0, 2.0), b(-4.0, 6.0, 4.0, 80.0, 0.0)],
    );
    w(
        "Insert/Drum body",
        Some((130.0, 1800.0)),
        [b(-10.0, 3.0, 30.0, 160.0, 2.0), b(-12.0, 3.0, 20.0, 120.0, 2.5), FLAT, b(-5.0, 5.0, 6.0, 100.0, 0.0)],
    );
    w("Insert/Warm glue", None, [OFF, OFF, OFF, Band { sat: 250, att: 0.0, ..b(-9.0, 2.0, 0.0, 180.0, 1.5) }]);
    w(
        "Insert/Warm glue hotter",
        None,
        [OFF, OFF, OFF, Band { sat: 480, att: 0.0, pre: 4.0, ..b(-11.0, 3.0, 0.0, 160.0, 0.5) }],
    );
    let master = |over, ratio, post| Band { att: 3.0, ..b(over, ratio, 3.0, 110.0, post) };
    let m = |lo: f64, mid: f64, hi: f64, out: Band| {
        [b(lo, 2.5, 18.0, 180.0, 1.0), b(mid, 2.0, 9.0, 140.0, 1.0), b(hi, 2.0, 4.0, 100.0, 1.0), out]
    };
    w("Mastering/Open loud", three, m(-10.0, -11.0, -13.0, master(-3.0, 8.0, 0.0)));
    w("Mastering/Even loud", Some((150.0, 4200.0)), m(-14.0, -14.0, -15.0, master(-4.0, 6.0, 0.0)));
    w("Mastering/Gentle assist", three, m(-7.0, -8.0, -9.0, master(-2.0, 4.0, 0.0)));
    w("Mastering/Louder still", three, m(-12.0, -13.0, -14.0, Band { pre: 6.0, ..master(-1.5, 20.0, 0.0) }));
    w(
        "Mastering/Louder clean",
        Some((200.0, 2500.0)),
        m(-11.0, -12.0, -12.0, Band { pre: 4.0, ..master(-1.0, 20.0, 0.0) }),
    );
    w("Mastering/Loudest", three, m(-16.0, -17.0, -18.0, Band { pre: 9.0, sat: 200, ..master(-1.0, 20.0, 0.0) }));
    w(
        "Mastering/Smooth top",
        Some((200.0, 5200.0)),
        [FLAT, FLAT, b(-18.0, 3.0, 2.0, 90.0, 0.0), master(-2.0, 10.0, 0.0)],
    );
    w("Mastering/Pressed", three, m(-18.0, -18.0, -20.0, master(-6.0, 4.0, 2.0)));
    w("Mastering/One band ceiling", None, [OFF, OFF, OFF, master(-2.0, 20.0, 0.5)]);
    w(
        "Mastering/Big glue",
        Some((100.0, 2000.0)),
        m(-12.0, -10.0, -10.0, Band { att: 30.0, rel: 300.0, ..master(-6.0, 2.0, 1.0) }),
    );
    w(
        "Mastering/Warm lean",
        three,
        [
            Band { sat: 220, ..b(-9.0, 2.0, 20.0, 190.0, 1.5) },
            FLAT,
            b(-14.0, 2.0, 5.0, 100.0, -0.5),
            master(-3.0, 8.0, 0.0),
        ],
    );
    w(
        "Mastering/Warm lean more",
        three,
        [
            Band { sat: 420, ..b(-11.0, 3.0, 20.0, 200.0, 2.0) },
            Band { sat: 150, ..FLAT },
            b(-18.0, 2.5, 5.0, 100.0, -1.0),
            master(-4.0, 8.0, 0.0),
        ],
    );
    w("Mastering/Tape ceiling", None, [OFF, OFF, OFF, Band { sat: 600, pre: 3.0, ..master(-3.0, 6.0, 0.0) }]);
    w("Mastering/Clear glass", Some((250.0, 3800.0)), m(-6.0, -6.0, -7.0, master(-1.0, 20.0, 0.0)));
    w(
        "Vocals/Duck under speech",
        Some((250.0, 4000.0)),
        [FLAT, Band { over: -26.0, ratio: 8.0, att: 40.0, rel: 450.0, ..FLAT }, FLAT, FLAT],
    );
}

// ---------------------------------------------------------------------------------------------------------------
// Pulp Filter

fn filter(st: &mut pf::State, i: usize, kind: i32, cut: i32, res: i32) {
    let f = &mut st.filters[i];
    (f.enabled, f.kind, f.order) = (true, kind, 1);
    f.controls[pf::C_CUT] = cut;
    f.controls[pf::C_RES] = res;
}

/// Feeds filter `i + 1` from filter `i` and not from the input.
fn chain(st: &mut pf::State, i: usize) {
    st.filters[i].controls[pf::C_NEXT] = 128;
    st.filters[i].controls[pf::C_VOL] = 0;
    st.filters[i + 1].controls[pf::C_IN] = 0;
}

fn lfo(st: &mut pf::State, i: usize, target: usize, speed: i32, amount: f32) {
    let a = &mut st.filters[i].arts[target];
    a.lfo.enabled = true;
    a.lfo.lfo[0] = speed;
    a.lfo.keep_love_philter();
    a.lfo_amount = amount;
}

/// A looping pattern of equal steps of `beats` beats.
fn steps(st: &mut pf::State, i: usize, target: usize, beats: f32, levels: &[f32]) {
    let c: &mut Curve = &mut st.filters[i].arts[target].patterns[0];
    assert_eq!(c.kind, ENVELOPE);
    c.points = vec![Point { dist: 0.0, level: levels[0], ..Point::default() }];
    for (k, &level) in levels.iter().enumerate() {
        if k > 0 {
            c.points.push(Point { dist: 0.004, level, ..Point::default() });
        }
        c.points.push(Point { dist: beats - if k > 0 { 0.004 } else { 0.0 }, level, ..Point::default() });
    }
    c.enabled = true;
    c.loop_start = 0;
    c.sustain = c.points.len() as i32 - 1;
    c.keep_love_philter();
}

fn shaper(st: &mut pf::State, i: usize, mix: i32, drive: i32, points: &[(f32, f32)]) {
    let f = &mut st.filters[i];
    f.ws = true;
    f.controls[pf::C_WSMIX] = mix;
    f.controls[pf::C_PRE] = drive;
    let mut last = 0.0;
    f.ws_curve.points = points
        .iter()
        .map(|&(x, level)| {
            let p = Point { dist: x - last, level, ..Point::default() };
            last = x;
            p
        })
        .collect();
    f.ws_curve.keep_love_philter();
}

fn pulp(name: &str, build: impl FnOnce(&mut pf::State)) {
    let mut st = pf::State::new_default();
    build(&mut st);
    write("Pulp Filter", name, &pulp_filter::plugin_state_from_fl(&st.to_bytes()));
}

fn all_pulp() {
    use pf::*;
    pulp("Default", |_| {});
    pulp("Filter/Dark low pass", |s| filter(s, 0, VANILLA_LP, 84, 90));
    pulp("Filter/Open low pass", |s| filter(s, 0, LIME_LP, 170, 60));
    pulp("Filter/Rumble cut", |s| filter(s, 0, VANILLA_HP, 46, 70));
    pulp("Filter/Radio high pass", |s| filter(s, 0, LIME_HP, 130, 110));
    pulp("Filter/Nasal band", |s| filter(s, 0, BAND_PASS, 128, 180));
    pulp("Filter/Ringing edge", |s| filter(s, 0, CHOCOLATE, 120, 232));
    pulp("Filter/Notch sweep", |s| {
        filter(s, 0, BAND_STOP, 128, 120);
        lfo(s, 0, T_CUT, 24000, 0.7);
    });
    pulp("Filter/Telephone", |s| {
        filter(s, 0, VANILLA_HP, 100, 60);
        filter(s, 1, VANILLA_LP, 165, 60);
        chain(s, 0);
    });
    pulp("Filter/Dirty low pass", |s| {
        filter(s, 0, VANILLA_LP, 118, 160);
        shaper(s, 0, 100, 170, &[(0.0, 0.0), (0.35, 0.8), (1.0, 0.95)]);
    });
    pulp("Filter/Slow opening", |s| {
        filter(s, 0, CHOCOLATE, 110, 100);
        lfo(s, 0, T_CUT, 16000, 0.9);
    });
    pulp("Filter/Quick triangle low", |s| {
        filter(s, 0, VANILLA_LP, 130, 140);
        lfo(s, 0, T_CUT, 46000, 0.5);
    });
    pulp("Filter/Quick triangle high", |s| {
        filter(s, 0, VANILLA_HP, 90, 140);
        lfo(s, 0, T_CUT, 46000, 0.5);
    });
    pulp("Filter/Low shelf lift", |s| {
        filter(s, 0, LOW_SHELF, 80, 40);
        filter(s, 1, HIGH_SHELF, 190, 40);
        chain(s, 0);
        s.filters[1].controls[C_VOL] = 48;
    });
    let gate = |name: &str, beats: f32, levels: &[f32], cut: i32| {
        pulp(name, |s| {
            filter(s, 0, VANILLA_LP, cut, 40);
            steps(s, 0, T_VOL, beats, levels);
        })
    };
    gate("Gate/Eighths", 0.5, &[1.0, 0.0], 256);
    gate("Gate/Sixteenths", 0.25, &[1.0, 0.05], 240);
    gate("Gate/Gallop", 0.25, &[1.0, 0.0, 0.8, 1.0], 256);
    gate("Gate/Off beat", 0.5, &[0.0, 1.0], 220);
    gate("Gate/Three against four", 0.25, &[1.0, 0.6, 0.0], 256);
    gate("Gate/Fading steps", 0.25, &[1.0, 0.7, 0.45, 0.2], 200);
    gate("Gate/Stutter", 0.125, &[1.0, 0.0], 256);
    pulp("Gate/Panned chop", |s| {
        filter(s, 0, VANILLA_LP, 250, 30);
        steps(s, 0, T_VOL, 0.25, &[1.0, 0.0]);
        steps(s, 0, T_PAN, 0.5, &[0.1, 0.9]);
    });
    pulp("Gate/Low into high", |s| {
        filter(s, 0, VANILLA_LP, 180, 90);
        filter(s, 1, VANILLA_HP, 60, 90);
        chain(s, 0);
        steps(s, 0, T_VOL, 0.25, &[1.0, 0.0, 0.0, 1.0, 0.0, 1.0]);
    });
    pulp("Gate/Filter steps", |s| {
        filter(s, 0, CHOCOLATE, 128, 150);
        steps(s, 0, T_VOL, 0.25, &[1.0, 0.1]);
        steps(s, 0, T_CUT, 0.5, &[0.3, 0.7, 0.45, 0.85]);
    });
    let phaser = |name: &str, n: usize, speed: i32, res: i32| {
        pulp(name, move |s| {
            for i in 0..n {
                filter(s, i, ALL_PASS, 90 + 22 * i as i32, res);
                lfo(s, i, T_CUT, speed, 0.6);
                if i > 0 {
                    s.filters[i - 1].controls[C_NEXT] = 128;
                    s.filters[i].controls[C_IN] = 0;
                }
                s.filters[i].controls[C_VOL] = 80;
            }
        })
    };
    phaser("Phaser/Slow phaser", 3, 18000, 90);
    phaser("Phaser/Deep phaser", 6, 22000, 150);
    phaser("Phaser/Wide shimmer", 4, 38000, 60);
    let seq = |name: &str, kind: i32, res: i32, beats: f32, levels: &[f32]| {
        pulp(name, |s| {
            filter(s, 0, kind, 128, res);
            if kind == PEAKING || kind == MANGO {
                s.filters[0].controls[C_VOL] = 36;
            }
            steps(s, 0, T_CUT, beats, levels);
        })
    };
    seq("Sequence/Low walk", VANILLA_LP, 160, 0.25, &[0.25, 0.5, 0.35, 0.7, 0.3, 0.6]);
    seq("Sequence/High walk", VANILLA_HP, 150, 0.25, &[0.3, 0.55, 0.4, 0.65]);
    seq("Sequence/Talking band", BAND_PASS, 200, 0.5, &[0.35, 0.65, 0.5]);
    seq("Sequence/Acid ladder", CHOCOLATE, 215, 0.25, &[0.2, 0.3, 0.4, 0.55, 0.7, 0.85]);
    seq("Sequence/Falling drops", LIME_LP, 180, 0.25, &[0.85, 0.65, 0.45, 0.25]);
    seq("Sequence/Question and answer", MANGO, 120, 1.0, &[0.3, 0.75]);
    seq("Sequence/Jumpy", PEAKING, 200, 0.125, &[0.2, 0.8, 0.45, 0.9, 0.3]);
    pulp("Sequence/Two layers", |s| {
        filter(s, 0, VANILLA_LP, 100, 130);
        filter(s, 1, VANILLA_HP, 150, 130);
        steps(s, 0, T_CUT, 0.25, &[0.3, 0.7, 0.5]);
        steps(s, 1, T_CUT, 0.5, &[0.6, 0.4]);
    });
    pulp("Special/Three band dirt", |s| {
        filter(s, 0, VANILLA_LP, 80, 40);
        filter(s, 1, BAND_PASS, 128, 40);
        filter(s, 2, VANILLA_HP, 180, 40);
        for i in 0..3 {
            shaper(s, i, 128, 150 + 12 * i as i32, &[(0.0, 0.0), (0.3, 0.7), (1.0, 0.8)]);
            s.filters[i].controls[C_VOL] = 96;
        }
    });
    pulp("Special/Coarse steps", |s| {
        filter(s, 0, VANILLA_LP, 250, 20);
        shaper(
            s,
            0,
            128,
            128,
            &[(0.0, 0.0), (0.24, 0.0), (0.25, 0.33), (0.49, 0.33), (0.5, 0.66), (0.74, 0.66), (0.75, 1.0), (1.0, 1.0)],
        );
    });
    pulp("Special/All pass comb", |s| {
        filter(s, 0, ALL_PASS, 140, 200);
        s.filters[0].order = 4;
    });
    pulp("Special/Peak comb", |s| {
        for i in 0..4 {
            filter(s, i, PEAKING, 70 + 40 * i as i32, 210);
            s.filters[i].controls[C_VOL] = 24;
        }
    });
    pulp("Special/Flattened", |s| {
        filter(s, 0, VANILLA_LP, 245, 20);
        shaper(s, 0, 128, 160, &[(0.0, 0.0), (0.15, 0.65), (1.0, 0.75)]);
    });
    pulp("Special/Soft knee", |s| {
        filter(s, 0, VANILLA_LP, 245, 20);
        shaper(s, 0, 128, 140, &[(0.0, 0.0), (0.5, 0.55), (1.0, 0.7)]);
    });
    pulp("Special/Vowel pair", |s| {
        filter(s, 0, BAND_PASS, 105, 205);
        filter(s, 1, BAND_PASS, 162, 205);
        lfo(s, 0, T_CUT, 30000, 0.3);
        lfo(s, 1, T_CUT, 36000, 0.3);
    });
    pulp("Special/Step pad", |s| {
        filter(s, 0, VANILLA_LP, 200, 60);
        steps(s, 0, T_VOL, 0.25, &[1.0, 1.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0]);
    });
    pulp("Special/Split ends", |s| {
        filter(s, 0, VANILLA_LP, 70, 60);
        filter(s, 1, VANILLA_HP, 190, 60);
    });
    pulp("Special/Sub shape", |s| {
        filter(s, 0, VANILLA_LP, 62, 150);
        s.filters[0].order = 2;
    });
    pulp("Special/Level and place", |s| {
        filter(s, 0, VANILLA_LP, 256, 0);
        lfo(s, 0, T_PAN, 34000, 0.8);
    });
    pulp("Special/Wobble", |s| {
        filter(s, 0, CHOCOLATE, 100, 190);
        lfo(s, 0, T_CUT, 52000, 1.0);
    });
}

// ---------------------------------------------------------------------------------------------------------------
// Lemon Drop

/// A display in `mode` on a background of `back` (hue, lightness) drawn in `ink` (hue, lightness, saturation).
fn look(mode: Mode, back: (i32, i32), ink: (i32, i32, i32), more: impl FnOnce(&mut Drop)) -> Drop {
    use lemon_drop::state::*;
    let mut s = Drop::lemon_default();
    s.mode = mode;
    s.paints[BACKGROUND] = Paint::new(256, 256, back.0, back.1, 96);
    s.paints[WAVEFORM] = Paint::new(256, 256, ink.0, ink.1, ink.2);
    s.paints[LISSAJOU] = Paint::new(256, 256, ink.0, ink.1, ink.2);
    for k in 0..5 {
        let hue = (ink.0 + 14 * k) % 256;
        s.paints[SPECTRUM + k as usize] = Paint::new(64 + 48 * k, 256, hue, ink.1 + 10 * k, ink.2);
        s.paints[METER + k as usize] = Paint::new(256, 256, hue, ink.1 + 8 * k, ink.2);
    }
    more(&mut s);
    for (i, p) in s.paints.iter().enumerate() {
        s.words[i] = p.word(is_gradient(i));
    }
    s
}

fn drop_preset(name: &str, s: Drop) {
    write("Lemon Drop", name, &lemon_drop::plugin_state_from_fl(&s.to_bytes()));
}

fn all_drop() {
    use lemon_drop::state::*;
    let d = drop_preset;
    write("Lemon Drop", "Default", &lemon_drop::plugin_state_from_fl(&Drop::lemon_default().to_bytes()));
    d("Modes/Oscilloscope", look(Mode::Oscilloscope, (150, 30), (90, 150, 200), |_| {}));
    d("Modes/Spectrum", look(Mode::Spectrum, (150, 30), (20, 130, 210), |_| {}));
    d("Modes/Peak meter", look(Mode::Meter, (150, 30), (70, 120, 200), |_| {}));
    d("Modes/Vectorscope", look(Mode::Vectorscope, (150, 30), (120, 160, 190), |_| {}));
    let t =
        |name: &str, mode, back, ink, more: fn(&mut Drop)| d(&format!("Themes/{name}"), look(mode, back, ink, more));
    use Mode::{Meter, Oscilloscope as Scope, Spectrum, Vectorscope as Vector};
    t("Harbour", Scope, (20, 34), (8, 150, 210), |s| s.corners = 128);
    t("Ember", Spectrum, (168, 20), (160, 130, 240), |s| s.bevel = -64);
    t("Fern", Meter, (78, 26), (84, 130, 190), |s| s.meter_mode = 2);
    t("Orchard", Vector, (90, 22), (132, 140, 210), |s| s.vector_mode = 0);
    t("Ink wash", Scope, (0, 236), (0, 40, 40), |s| s.glow = false);
    t("Night bus", Spectrum, (4, 18), (118, 140, 220), |s| s.spectrum_curve = 128);
    t("Copper wire", Scope, (140, 24), (150, 130, 190), |s| s.scope_length = 2500);
    t("Signal tall", Meter, (0, 16), (110, 140, 200), |s| s.window = [600, 200, 701, 521]);
    t("Signal wide", Meter, (8, 24), (30, 140, 200), |s| s.window = [500, 200, 981, 281]);
    t("Slate", Meter, (12, 80), (0, 200, 30), |s| s.bevel = 0);
    t("Snowfield", Spectrum, (14, 222), (4, 100, 200), |s| s.glow = false);
    t("Plum", Scope, (200, 34), (190, 165, 200), |s| s.punches = -8);
    t("Saffron", Spectrum, (130, 28), (128, 140, 250), |s| s.punches = 6);
    t("Lagoon light", Vector, (34, 190), (10, 70, 200), |s| s.glow = false);
    t("Neon tube", Vector, (0, 10), (206, 160, 250), |s| {
        s.glow = true;
        s.vector_mode = 2;
        s.vector_thickness = 500;
    });
    t("Fine thread", Vector, (10, 18), (70, 190, 120), |s| {
        s.vector_mode = 0;
        s.vector_thickness = 120;
    });
    t("Noodles", Vector, (176, 22), (116, 160, 220), |s| s.vector_mode = 1);
    t("Glow rod", Vector, (150, 12), (40, 170, 240), |s| s.vector_mode = 3);
    t("Slow tide", Scope, (10, 20), (44, 150, 180), |s| {
        s.scope_length = 5000;
        s.scope_repeat = 10000;
    });
    t("Quick tick", Scope, (100, 20), (100, 165, 230), |s| s.scope_length = 500);
    t("Two lanes", Scope, (156, 26), (16, 150, 220), |s| s.separation = 800);
    t("Fine comb", Spectrum, (0, 22), (64, 150, 180), |s| {
        s.spectrum_res = 8;
        s.spectrum_range = 120;
    });
    t("Fat bars", Spectrum, (184, 26), (176, 140, 230), |s| s.spectrum_res = 1);
    t("Piano view", Spectrum, (16, 26), (96, 140, 180), |s| s.spectrum_curve = 256);
    t("Keeper meter", Meter, (160, 18), (140, 140, 220), |s| s.meter_hold = NEVER);
    t("Loudness watch", Meter, (24, 20), (56, 140, 190), |s| s.meter_mode = 5);
    t("Needle pace", Meter, (138, 34), (146, 130, 160), |s| s.meter_mode = 3);
    t("Desk corner", Scope, (30, 30), (6, 170, 200), |s| {
        s.on_desktop = true;
        s.window = [40, 40, 261, 131];
    });
    t("Floating bands", Spectrum, (30, 30), (132, 150, 220), |s| {
        s.on_desktop = true;
        s.window = [40, 160, 401, 271];
    });
    t("Floating halo", Vector, (30, 30), (196, 170, 200), |s| {
        s.on_desktop = true;
        s.window = [40, 300, 221, 481];
    });
    t("Floating levels", Meter, (30, 30), (78, 150, 200), |s| {
        s.on_desktop = true;
        s.window = [240, 40, 301, 281];
    });
    t("Clear pane", Scope, (0, 0), (0, 250, 0), |s| {
        s.background = false;
        s.solid = false;
    });
    t("Tiny badge", Meter, (182, 40), (60, 170, 220), |s| {
        s.window = [600, 200, 681, 261];
        s.corners = 512;
    });
}

fn main() {
    all_press();
    all_pulp();
    all_drop();
}
