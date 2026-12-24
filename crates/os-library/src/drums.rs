// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The drums, percussion and transition effects, one function per kind of sound and a table of settings per sound.

use crate::dsp::*;

/// How a one-shot is made: its folder, its name and its settings.
#[derive(Clone, Copy)]
pub struct Shot {
    pub folder: &'static str,
    pub name: &'static str,
    pub make: Make,
}

#[derive(Clone, Copy)]
pub enum Make {
    /// End frequency, sweep (times the end), sweep time, fall, click, drive.
    Kick(f32, f32, f32, f32, f32, f32),
    /// Body frequency, body fall, noise fall, noise centre, noise share, room.
    Snare(f32, f32, f32, f32, f32, f32),
    /// Centre, width (q), spacing of the hands (s), tail, room.
    Clap(f32, f32, f32, f32, f32),
    /// Metal frequency, high-pass, fall, metal share.
    Hat(f32, f32, f32, f32),
    /// Metal frequency, high-pass, fall, metal share, stick (a ride's ping).
    Cymbal(f32, f32, f32, f32, f32),
    /// Frequency, sweep, fall, skin noise.
    Tom(f32, f32, f32, f32),
    /// Frequency, fall, partial spread, hardness: struck wood, metal and skins.
    Struck(f32, f32, Body, f32),
    /// Centre, rise, fall, grains a second (0: smooth).
    Shaker(f32, f32, f32, f32),
    /// Seconds, from, to: noise and tone rising.
    Riser(f32, f32, f32),
    /// Seconds, from, to: falling.
    Fall(f32, f32, f32),
    /// Frequency, seconds, brightness.
    Impact(f32, f32, f32),
    /// Seconds: a reversed cymbal.
    Reverse(f32),
    /// Tone from, to, seconds: a laser or blip.
    Zap(f32, f32, f32),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Body {
    Wood,
    Metal,
    Skin,
    Bell,
}

const fn s(folder: &'static str, name: &'static str, make: Make) -> Shot {
    Shot { folder, name, make }
}

use Make::*;

pub const SHOTS: &[Shot] = &[
    s("Kicks", "Kick Round", Kick(48.0, 4.0, 0.035, 0.45, 0.2, 1.2)),
    s("Kicks", "Kick Deep", Kick(41.0, 4.5, 0.05, 0.8, 0.12, 1.2)),
    s("Kicks", "Kick Tight", Kick(55.0, 5.0, 0.02, 0.22, 0.35, 1.5)),
    s("Kicks", "Kick Punch", Kick(52.0, 7.0, 0.024, 0.34, 0.4, 2.2)),
    s("Kicks", "Kick House", Kick(50.0, 5.5, 0.03, 0.38, 0.3, 1.8)),
    s("Kicks", "Kick Deep House", Kick(46.0, 3.5, 0.03, 0.42, 0.14, 1.4)),
    s("Kicks", "Kick Techno", Kick(47.0, 6.5, 0.028, 0.5, 0.3, 3.2)),
    s("Kicks", "Kick Warehouse", Kick(44.0, 6.0, 0.04, 0.6, 0.25, 5.0)),
    s("Kicks", "Kick Hard", Kick(50.0, 9.0, 0.035, 0.45, 0.5, 9.0)),
    s("Kicks", "Kick Trance", Kick(51.0, 8.0, 0.022, 0.32, 0.5, 2.4)),
    s("Kicks", "Kick Trap", Kick(43.0, 5.0, 0.03, 0.9, 0.35, 2.0)),
    s("Kicks", "Kick Boom", Kick(38.0, 3.2, 0.06, 1.4, 0.1, 1.5)),
    s("Kicks", "Kick Hip Hop", Kick(57.0, 3.2, 0.03, 0.28, 0.45, 2.5)),
    s("Kicks", "Kick Dusty", Kick(60.0, 2.6, 0.03, 0.2, 0.6, 4.0)),
    s("Kicks", "Kick Acoustic", Kick(62.0, 2.2, 0.025, 0.24, 0.8, 1.3)),
    s("Kicks", "Kick Studio", Kick(58.0, 2.4, 0.022, 0.3, 0.65, 1.2)),
    s("Kicks", "Kick Felt", Kick(54.0, 2.0, 0.03, 0.26, 0.08, 1.1)),
    s("Kicks", "Kick Snap", Kick(64.0, 8.0, 0.012, 0.18, 0.7, 2.0)),
    s("Kicks", "Kick Garage", Kick(56.0, 4.2, 0.022, 0.26, 0.38, 1.7)),
    s("Kicks", "Kick Break", Kick(68.0, 2.4, 0.02, 0.2, 0.75, 2.2)),
    s("Kicks", "Kick Minimal", Kick(49.0, 3.0, 0.018, 0.2, 0.15, 1.1)),
    s("Kicks", "Kick Toy", Kick(82.0, 3.0, 0.025, 0.16, 0.2, 1.1)),
    s("808s", "808 Clean", Kick(43.65, 2.2, 0.03, 2.2, 0.05, 1.1)),
    s("808s", "808 Long", Kick(43.65, 2.0, 0.04, 3.6, 0.04, 1.3)),
    s("808s", "808 Short", Kick(43.65, 2.6, 0.025, 0.9, 0.1, 1.4)),
    s("808s", "808 Warm", Kick(43.65, 2.0, 0.035, 2.0, 0.05, 3.0)),
    s("808s", "808 Drive", Kick(43.65, 2.4, 0.03, 1.8, 0.12, 7.0)),
    s("808s", "808 Knock", Kick(43.65, 5.0, 0.03, 1.6, 0.4, 3.0)),
    s("Snares", "Snare Crisp", Snare(190.0, 0.12, 0.2, 3800.0, 0.6, 0.05)),
    s("Snares", "Snare Fat", Snare(160.0, 0.22, 0.28, 2400.0, 0.5, 0.08)),
    s("Snares", "Snare Tight", Snare(220.0, 0.08, 0.11, 4200.0, 0.55, 0.0)),
    s("Snares", "Snare Studio", Snare(185.0, 0.16, 0.24, 3200.0, 0.55, 0.18)),
    s("Snares", "Snare Room", Snare(175.0, 0.18, 0.26, 2800.0, 0.5, 0.4)),
    s("Snares", "Snare Deep", Snare(140.0, 0.26, 0.3, 2000.0, 0.45, 0.12)),
    s("Snares", "Snare Trap", Snare(210.0, 0.1, 0.22, 5200.0, 0.7, 0.06)),
    s("Snares", "Snare House", Snare(200.0, 0.11, 0.18, 3500.0, 0.65, 0.15)),
    s("Snares", "Snare Techno", Snare(180.0, 0.09, 0.16, 2600.0, 0.7, 0.1)),
    s("Snares", "Snare Break", Snare(230.0, 0.12, 0.2, 3000.0, 0.6, 0.22)),
    s("Snares", "Snare Drum Machine", Snare(182.0, 0.14, 0.17, 4600.0, 0.5, 0.0)),
    s("Snares", "Snare Noise", Snare(200.0, 0.04, 0.3, 4000.0, 0.9, 0.05)),
    s("Snares", "Snare Brush", Snare(190.0, 0.06, 0.24, 5600.0, 0.88, 0.1)),
    s("Snares", "Snare Picked Up", Snare(260.0, 0.1, 0.13, 3600.0, 0.4, 0.15)),
    s("Snares", "Snare Hall", Snare(170.0, 0.18, 0.3, 3000.0, 0.55, 0.7)),
    s("Snares", "Snare Lo-Fi", Snare(205.0, 0.13, 0.15, 1800.0, 0.6, 0.12)),
    s("Snares", "Rim Click", Struck(1650.0, 0.05, Body::Wood, 0.9)),
    s("Snares", "Rim Shot", Struck(480.0, 0.1, Body::Wood, 1.0)),
    s("Claps", "Clap Classic", Clap(1100.0, 1.2, 0.011, 0.22, 0.05)),
    s("Claps", "Clap Tight", Clap(1400.0, 1.4, 0.008, 0.1, 0.0)),
    s("Claps", "Clap Wide", Clap(1200.0, 0.9, 0.014, 0.28, 0.3)),
    s("Claps", "Clap House", Clap(1000.0, 1.6, 0.011, 0.3, 0.12)),
    s("Claps", "Clap Trap", Clap(1700.0, 1.1, 0.009, 0.18, 0.06)),
    s("Claps", "Clap Dark", Clap(720.0, 1.1, 0.012, 0.24, 0.15)),
    s("Claps", "Clap Crowd", Clap(1300.0, 0.7, 0.022, 0.35, 0.35)),
    s("Claps", "Clap Hall", Clap(1150.0, 1.0, 0.012, 0.3, 0.7)),
    s("Claps", "Finger Snap", Clap(2300.0, 3.2, 0.003, 0.07, 0.12)),
    s("Claps", "Finger Snap Room", Clap(2100.0, 3.0, 0.003, 0.09, 0.45)),
    s("Closed Hats", "Hat Closed", Hat(540.0, 7000.0, 0.07, 0.6)),
    s("Closed Hats", "Hat Tight", Hat(560.0, 8200.0, 0.035, 0.6)),
    s("Closed Hats", "Hat Crisp", Hat(620.0, 9000.0, 0.06, 0.35)),
    s("Closed Hats", "Hat Metal", Hat(410.0, 6000.0, 0.09, 0.95)),
    s("Closed Hats", "Hat Soft", Hat(500.0, 5200.0, 0.06, 0.25)),
    s("Closed Hats", "Hat Trap", Hat(700.0, 9500.0, 0.045, 0.5)),
    s("Closed Hats", "Hat House", Hat(520.0, 7600.0, 0.085, 0.45)),
    s("Closed Hats", "Hat Techno", Hat(460.0, 8500.0, 0.05, 0.8)),
    s("Closed Hats", "Hat Dusty", Hat(480.0, 4300.0, 0.07, 0.4)),
    s("Closed Hats", "Hat Pedal", Hat(390.0, 5000.0, 0.12, 0.5)),
    s("Closed Hats", "Hat Tick", Hat(800.0, 10500.0, 0.02, 0.4)),
    s("Closed Hats", "Hat Noise", Hat(500.0, 8000.0, 0.08, 0.0)),
    s("Open Hats", "Open Hat", Hat(540.0, 6800.0, 0.5, 0.6)),
    s("Open Hats", "Open Hat Short", Hat(560.0, 7400.0, 0.26, 0.55)),
    s("Open Hats", "Open Hat Long", Hat(520.0, 6400.0, 1.0, 0.6)),
    s("Open Hats", "Open Hat House", Hat(500.0, 7800.0, 0.4, 0.4)),
    s("Open Hats", "Open Hat Trap", Hat(690.0, 8800.0, 0.34, 0.5)),
    s("Open Hats", "Open Hat Metal", Hat(400.0, 5600.0, 0.6, 0.95)),
    s("Open Hats", "Open Hat Soft", Hat(480.0, 5000.0, 0.45, 0.25)),
    s("Open Hats", "Open Hat Techno", Hat(450.0, 8200.0, 0.3, 0.85)),
    s("Cymbals", "Crash Bright", Cymbal(330.0, 3400.0, 2.6, 0.5, 0.0)),
    s("Cymbals", "Crash Dark", Cymbal(250.0, 1800.0, 3.0, 0.55, 0.0)),
    s("Cymbals", "Crash Short", Cymbal(370.0, 4000.0, 1.2, 0.45, 0.0)),
    s("Cymbals", "Crash Wash", Cymbal(300.0, 2600.0, 4.0, 0.3, 0.0)),
    s("Cymbals", "Splash", Cymbal(480.0, 4600.0, 0.8, 0.5, 0.0)),
    s("Cymbals", "China", Cymbal(210.0, 2200.0, 1.7, 0.85, 0.0)),
    s("Cymbals", "Ride", Cymbal(420.0, 4200.0, 1.8, 0.7, 0.5)),
    s("Cymbals", "Ride Dark", Cymbal(340.0, 3000.0, 2.2, 0.7, 0.4)),
    s("Cymbals", "Ride Bell", Cymbal(610.0, 3200.0, 1.5, 0.9, 1.4)),
    s("Toms", "Tom Floor", Tom(78.0, 1.5, 0.7, 0.12)),
    s("Toms", "Tom Low", Tom(98.0, 1.5, 0.55, 0.12)),
    s("Toms", "Tom Mid", Tom(131.0, 1.5, 0.45, 0.12)),
    s("Toms", "Tom High", Tom(175.0, 1.5, 0.36, 0.12)),
    s("Toms", "Tom Machine Low", Tom(87.0, 2.0, 0.5, 0.02)),
    s("Toms", "Tom Machine Mid", Tom(123.0, 2.0, 0.42, 0.02)),
    s("Toms", "Tom Machine High", Tom(165.0, 2.0, 0.34, 0.02)),
    s("Toms", "Tom Taiko", Tom(62.0, 1.8, 1.3, 0.3)),
    s("Percussion", "Conga Low", Struck(165.0, 0.32, Body::Skin, 0.3)),
    s("Percussion", "Conga High", Struck(235.0, 0.24, Body::Skin, 0.35)),
    s("Percussion", "Conga Slap", Struck(310.0, 0.12, Body::Skin, 0.9)),
    s("Percussion", "Bongo Low", Struck(330.0, 0.16, Body::Skin, 0.4)),
    s("Percussion", "Bongo High", Struck(440.0, 0.12, Body::Skin, 0.45)),
    s("Percussion", "Djembe Bass", Struck(82.0, 0.5, Body::Skin, 0.15)),
    s("Percussion", "Djembe Tone", Struck(280.0, 0.2, Body::Skin, 0.55)),
    s("Percussion", "Frame Drum", Struck(110.0, 0.6, Body::Skin, 0.35)),
    s("Percussion", "Clave", Struck(2450.0, 0.09, Body::Wood, 0.5)),
    s("Percussion", "Wood Block Low", Struck(620.0, 0.09, Body::Wood, 0.6)),
    s("Percussion", "Wood Block High", Struck(930.0, 0.07, Body::Wood, 0.6)),
    s("Percussion", "Log Drum", Struck(196.0, 0.4, Body::Wood, 0.25)),
    s("Percussion", "Cowbell", Struck(560.0, 0.28, Body::Metal, 0.7)),
    s("Percussion", "Cowbell Low", Struck(410.0, 0.34, Body::Metal, 0.6)),
    s("Percussion", "Agogo Low", Struck(880.0, 0.4, Body::Metal, 0.4)),
    s("Percussion", "Agogo High", Struck(1318.0, 0.36, Body::Metal, 0.4)),
    s("Percussion", "Triangle", Struck(4200.0, 1.8, Body::Bell, 0.4)),
    s("Percussion", "Triangle Muted", Struck(4200.0, 0.14, Body::Bell, 0.5)),
    s("Percussion", "Finger Cymbal", Struck(3100.0, 1.3, Body::Bell, 0.3)),
    s("Percussion", "Bottle", Struck(1480.0, 0.2, Body::Bell, 0.2)),
    s("Percussion", "Shaker", Shaker(6500.0, 0.025, 0.08, 0.0)),
    s("Percussion", "Shaker Short", Shaker(7500.0, 0.01, 0.05, 0.0)),
    s("Percussion", "Shaker Long", Shaker(5600.0, 0.06, 0.18, 900.0)),
    s("Percussion", "Cabasa", Shaker(8200.0, 0.015, 0.12, 700.0)),
    s("Percussion", "Maraca", Shaker(5000.0, 0.008, 0.06, 1600.0)),
    s("Percussion", "Tambourine", Shaker(9000.0, 0.004, 0.22, 380.0)),
    s("Effects", "Riser 2 Beats", Riser(1.0, 300.0, 5000.0)),
    s("Effects", "Riser 1 Bar", Riser(2.0, 200.0, 7000.0)),
    s("Effects", "Riser 2 Bars", Riser(4.0, 150.0, 9000.0)),
    s("Effects", "Riser 4 Bars", Riser(8.0, 120.0, 10000.0)),
    s("Effects", "Downlifter 1 Bar", Fall(2.0, 7000.0, 150.0)),
    s("Effects", "Downlifter 2 Bars", Fall(4.0, 8000.0, 90.0)),
    s("Effects", "Impact Deep", Impact(36.0, 3.0, 0.15)),
    s("Effects", "Impact Bright", Impact(50.0, 2.4, 0.7)),
    s("Effects", "Impact Short", Impact(55.0, 1.0, 0.4)),
    s("Effects", "Sub Drop", Impact(44.0, 2.5, 0.0)),
    s("Effects", "Reverse Cymbal 1 Bar", Reverse(2.0)),
    s("Effects", "Reverse Cymbal 2 Beats", Reverse(1.0)),
    s("Effects", "Zap Down", Zap(6000.0, 80.0, 0.25)),
    s("Effects", "Zap Up", Zap(120.0, 5000.0, 0.25)),
    s("Effects", "Blip", Zap(1400.0, 1100.0, 0.06)),
    s("Effects", "Laser", Zap(9000.0, 200.0, 0.5)),
];

/// The one-shot called `name`.
pub fn shot(name: &str) -> Option<&'static Shot> {
    SHOTS.iter().find(|s| s.name == name)
}

/// A name as a seed, so a sound's noise is its own and never changes.
fn seed(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}

/// The one-shot's audio, its loudest sample at -1 dB.
pub fn render(shot: &Shot) -> Audio {
    let mut rng = Rng::new(seed(shot.name));
    let mut a = match shot.make {
        Kick(f, sweep, time, fall, click, drive) => kick(f, sweep, time, fall, click, drive, &mut rng),
        Snare(f, body, noise, centre, share, wet) => snare(f, body, noise, centre, share, wet, &mut rng),
        Clap(centre, q, gap, tail, wet) => clap(centre, q, gap, tail, wet, &mut rng),
        Hat(f, cut, fall, metal) => cymbal(f, cut, fall, metal, 0.0, 0.0, &mut rng),
        Cymbal(f, cut, fall, metal, stick) => cymbal(f, cut, fall, metal, stick, 0.35, &mut rng),
        Tom(f, sweep, fall, skin) => tom(f, sweep, fall, skin, &mut rng),
        Struck(f, fall, body, hard) => struck(f, fall, body, hard, &mut rng),
        Shaker(centre, rise, fall, grains) => shaker(centre, rise, fall, grains, &mut rng),
        Riser(secs, from, to) => sweep(secs, from, to, true, &mut rng),
        Fall(secs, from, to) => sweep(secs, from, to, false, &mut rng),
        Impact(f, secs, bright) => impact(f, secs, bright, &mut rng),
        Reverse(secs) => {
            let mut a = cymbal(320.0, 2600.0, secs * 1.3, 0.4, 0.0, 0.5, &mut rng);
            a.l.resize(frames(secs), 0.0);
            a.r.resize(frames(secs), 0.0);
            a.l.reverse();
            a.r.reverse();
            for i in 0..frames(0.05) {
                let g = i as f32 / frames(0.05) as f32;
                a.l[i] *= g;
                a.r[i] *= g;
            }
            a.fade_out(0.004);
            a
        }
        Zap(from, to, secs) => zap(from, to, secs),
    };
    a.low_cut(22.0);
    let (width, drive) = match shot.make {
        Snare(..) => (0.8, 2.6),
        Clap(..) => (0.5, 3.2),
        Hat(..) => (0.45, 2.2),
        Cymbal(..) => (0.65, 2.0),
        Shaker(..) => (0.5, 2.0),
        Struck(..) | Tom(..) => (1.0, 1.7),
        Riser(..) | Fall(..) | Reverse(..) => (0.75, 1.3),
        Kick(..) | Impact(..) | Zap(..) => (1.0, 1.0),
    };
    a.width(width);
    if drive > 1.0 {
        a.squeeze(drive);
    }
    a.normalize(db(-1.0));
    a
}

fn kick(f: f32, sweep: f32, time: f32, fall: f32, click: f32, drive: f32, rng: &mut Rng) -> Audio {
    let n = frames(fall * 1.15 + 0.03);
    let mut osc = Osc(0.0);
    let (mut amp, mut bend, mut fast) = (Decay::new(fall * 1.6), Decay::new(time * 3.2), Decay::new(0.012));
    let mut hp = Svf::new(1800.0, 0.7);
    let mut lp = Svf::new(7500.0, 0.7);
    let x = (0..n)
        .map(|i| {
            // The body holds for a moment before it falls, which is what makes a kick feel solid.
            let hold = (i as f32 / (fall * 0.18 * SR)).min(1.0);
            let env = if hold < 1.0 { 1.0 } else { amp.next() };
            let body = osc.sine(f * (1.0 + (sweep - 1.0) * bend.next())) * env * attack(i, 0.0008);
            let tick = lp.low(hp.high(rng.bi())) * fast.next() * click * 1.3;
            (body * drive).tanh() / drive.min(1.4).tanh() + tick
        })
        .collect();
    let mut a = Audio::mono(x);
    a.fade_out(fall * 0.3);
    a
}

fn snare(f: f32, body: f32, noise: f32, centre: f32, share: f32, wet: f32, rng: &mut Rng) -> Audio {
    let n = frames(noise.max(body) * 1.4 + 0.02);
    let mut a = Audio::silent(n);
    let (mut o1, mut o2) = (Osc(0.0), Osc(0.1));
    let (mut e1, mut e2, mut bend) = (Decay::new(body * 1.5), Decay::new(body), Decay::new(0.03));
    let tone: Vec<f32> = (0..n)
        .map(|_| {
            let b = 1.0 + 0.55 * bend.next();
            o1.sine(f * b) * e1.next() + 0.6 * o2.sine(f * 1.78 * b) * e2.next()
        })
        .collect();
    for (side, x) in [&mut a.l, &mut a.r].into_iter().enumerate() {
        let mut own = Rng::new(side as u64 + 7);
        let (mut bp, mut hp, mut wires) = (Svf::new(centre, 0.5), Svf::new(900.0, 0.6), Decay::new(noise * 1.5));
        let mut snap = Decay::new(0.02);
        for (i, v) in x.iter_mut().enumerate() {
            // Mostly the same noise on both sides, a little of each side's own: wide, and still solid in mono.
            let white = if side == 0 { rng.bi() } else { own.bi() * 0.5 + rng.bi() * 0.8 };
            let hiss = hp.high(bp.band(white) + 0.25 * white) * (wires.next() + 0.8 * snap.next());
            *v = (1.0 - share) * 0.9 * tone[i] + share * 1.9 * hiss;
        }
    }
    a.saturate(1.6);
    a.fade_out(noise * 0.25);
    if wet > 0.0 { finish_room(a, wet) } else { a }
}

/// The room a drum stands in: more of it is also longer.
fn finish_room(a: Audio, wet: f32) -> Audio {
    let t = 0.35 + 1.4 * wet;
    let mut a = room(&a, 0.7 + 0.5 * wet, t, 5200.0, wet * 0.45, t * 0.8);
    a.fade_out(t * 0.4);
    a
}

fn clap(centre: f32, q: f32, gap: f32, tail: f32, wet: f32, rng: &mut Rng) -> Audio {
    let n = frames(gap * 4.0 + tail * 1.4 + 0.02);
    let mut a = Audio::silent(n);
    for x in [&mut a.l, &mut a.r] {
        let hands: Vec<usize> = (0..4).map(|k| frames(gap * k as f32 * rng.range(0.85, 1.15) + 0.0005)).collect();
        let (mut bp, mut hp) = (Svf::new(centre * rng.range(0.96, 1.04), q), Svf::new(centre * 0.55, 0.7));
        for (i, v) in x.iter_mut().enumerate() {
            let mut env = 0.0;
            for (k, &h) in hands.iter().enumerate() {
                if i >= h {
                    let t = (i - h) as f32 / SR;
                    // The first hands are short, the last one rings.
                    let fall = if k == 3 { tail } else { gap * 0.8 };
                    env = f32::max(env, (-6.9 * t / (fall * 1.5)).exp() * (t / 0.0004).min(1.0));
                }
            }
            let white = rng.bi();
            *v = hp.high(bp.band(white) * 1.4 + 0.12 * white) * env;
        }
    }
    a.saturate(1.4);
    a.fade_out(tail * 0.3);
    if wet > 0.0 { finish_room(a, wet) } else { a }
}

/// Hats and cymbals: six pulse waves that share no harmonics, through a high-pass, with noise beside them.
fn cymbal(f: f32, cut: f32, fall: f32, metal: f32, stick: f32, bloom: f32, rng: &mut Rng) -> Audio {
    const RATIOS: [f32; 6] = [1.0, 1.342, 1.2312, 1.6532, 1.9523, 2.1523];
    let n = frames(fall * 1.3 + 0.01);
    let mut a = Audio::silent(n);
    let long = fall > 0.7;
    for (side, x) in [&mut a.l, &mut a.r].into_iter().enumerate() {
        let spread = if side == 0 { 1.0 } else { 1.0 + 0.004 * fall.min(1.5) };
        let mut oscs: Vec<Osc> = (0..6).map(|_| Osc(rng.unit())).collect();
        let (mut h1, mut h2, mut bp) = (Svf::new(cut, 0.8), Svf::new(cut * 0.8, 0.7), Svf::new(cut * 1.35, 0.7));
        let (mut env, mut hit, mut ping) = (Decay::new(fall * 1.5), Decay::new(0.03), Decay::new(fall * 0.8));
        let mut tone = [Osc(0.0), Osc(0.3), Osc(0.6)];
        let mut air = Svf::new((cut * 1.5).clamp(7500.0, 12500.0), 0.6);
        for (i, v) in x.iter_mut().enumerate() {
            let m: f32 = oscs.iter_mut().zip(RATIOS).map(|(o, r)| o.pulse(f * r * spread * 2.0, 0.5)).sum::<f32>() / 6.0;
            // A second layer an octave and a bit up fills the top of the larger cymbals.
            let mix = m * metal * 1.6 + rng.bi() * (1.0 - metal * 0.75);
            let y = air.low(h2.high(h1.high(mix)) + 0.4 * bp.band(mix));
            let swell = if bloom > 0.0 { 1.0 - bloom * (-(i as f32) / (0.05 * SR)).exp() } else { 1.0 };
            let e = env.next() * swell + hit.next() * if long { 0.9 } else { 0.25 };
            let p = ping.next();
            let bell = tone.iter_mut().zip([5.4, 8.13, 12.9]).map(|(o, r)| o.sine(f * r)).sum::<f32>() * p * stick * 0.12;
            *v = y * e * attack(i, 0.0003) + bell;
        }
    }
    a.fade_out(fall * 0.35);
    a
}

fn tom(f: f32, sweep: f32, fall: f32, skin: f32, rng: &mut Rng) -> Audio {
    let n = frames(fall * 1.3 + 0.02);
    let (mut o1, mut o2) = (Osc(0.0), Osc(0.0));
    let (mut e1, mut e2, mut bend, mut hit) = (Decay::new(fall * 1.5), Decay::new(fall * 0.5), Decay::new(0.12), Decay::new(0.03));
    let mut bp = Svf::new(f * 9.0, 0.6);
    let x = (0..n)
        .map(|i| {
            let b = 1.0 + (sweep - 1.0) * bend.next();
            let body = o1.sine(f * b) * e1.next() + 0.35 * o2.sine(f * 1.593 * b) * e2.next();
            (body * 1.4).tanh() * attack(i, 0.0008) + bp.band(rng.bi()) * hit.next() * (0.1 + skin * 3.0)
        })
        .collect();
    let mut a = Audio::mono(x);
    a.fade_out(fall * 0.4);
    if skin > 0.05 { finish_room(a, 0.12) } else { a }
}

fn struck(f: f32, fall: f32, body: Body, hard: f32, rng: &mut Rng) -> Audio {
    // Frequency, level and fall of the partials: a bar, a bell plate, a clamped skin and a free rod.
    let partials: &[(f32, f32, f32)] = match body {
        Body::Wood => &[(1.0, 1.0, 1.0), (2.76, 0.45, 0.45), (5.4, 0.2, 0.25)],
        Body::Metal => &[(1.0, 0.8, 1.0), (1.48, 0.9, 0.9), (2.55, 0.35, 0.6), (3.9, 0.3, 0.45), (5.2, 0.2, 0.3)],
        Body::Skin => &[(1.0, 1.0, 1.0), (1.593, 0.4, 0.5), (2.135, 0.28, 0.4), (2.295, 0.18, 0.35), (2.917, 0.12, 0.3)],
        Body::Bell => &[(1.0, 1.0, 1.0), (1.71, 0.5, 0.8), (2.43, 0.45, 0.7), (3.27, 0.3, 0.5), (4.1, 0.2, 0.4)],
    };
    let n = frames(fall * 1.5 + 0.02);
    let mut x = vec![0f32; n];
    for &(r, level, t) in partials {
        if f * r < 17000.0 {
            let level = if r > 1.0 { level * (0.35 + hard) } else { level };
            Partial::new(f * r, fall * t * 1.5, level, 0.0).add(&mut x);
        }
    }
    let (mut bp, mut hit) = (Svf::new((f * 3.5).clamp(900.0, 9000.0), 0.7), Decay::new(0.008 + 0.02 * hard));
    let mut bend = Decay::new(0.02);
    for (i, v) in x.iter_mut().enumerate() {
        *v = *v * attack(i, 0.0004) + bp.band(rng.bi()) * hit.next() * hard * 1.3;
        if body == Body::Skin {
            // A hand pushes the skin down as it lands.
            *v *= 1.0 + 0.5 * bend.next();
        }
    }
    let mut a = Audio::mono(x);
    a.saturate(1.2);
    a.fade_out(fall * 0.4);
    if fall < 1.0 { finish_room(a, 0.06) } else { a }
}

fn shaker(centre: f32, rise: f32, fall: f32, grains: f32, rng: &mut Rng) -> Audio {
    let n = frames(rise + fall * 1.5);
    let mut a = Audio::silent(n);
    for x in [&mut a.l, &mut a.r] {
        let (mut bp, mut hp, mut env, mut grain) = (Svf::new(centre, 0.9), Svf::new(centre * 0.6, 0.7), Decay::new(fall * 1.5), 0f32);
        for (i, v) in x.iter_mut().enumerate() {
            if grains > 0.0 && rng.unit() < grains / SR {
                grain = rng.range(0.4, 1.0);
            }
            grain *= 0.996;
            let up = i as f32 / (rise * SR);
            let e = if up < 1.0 { up * up } else { env.next() };
            let white = rng.bi() * if grains > 0.0 { 0.2 + grain * 1.6 } else { 1.0 };
            *v = hp.high(bp.band(white)) * e;
        }
    }
    a.fade_out(fall * 0.3);
    a
}

fn sweep(secs: f32, from: f32, to: f32, up: bool, rng: &mut Rng) -> Audio {
    let n = frames(secs);
    let mut a = Audio::silent(n);
    for (side, x) in [&mut a.l, &mut a.r].into_iter().enumerate() {
        let mut f = Svf::default();
        let mut oscs: Vec<Osc> = (0..5).map(|_| Osc(rng.unit())).collect();
        for (i, v) in x.iter_mut().enumerate() {
            let t = i as f32 / n as f32;
            let freq = from * (to / from).powf(t);
            if i % 16 == 0 {
                f.set(freq, 2.2);
            }
            let tone: f32 = oscs.iter_mut().enumerate().map(|(k, o)| o.saw(freq * 0.25 * (1.0 + (k as f32 - 2.0) * 0.007 * (1.0 - 2.0 * side as f32)))).sum::<f32>() / 5.0;
            let e = if up { t * t * 0.9 + 0.1 * t } else { (1.0 - t).powf(1.4) };
            *v = f.band(rng.bi() + 0.5 * tone) * e;
        }
    }
    a.fade_out(0.01);
    let mut a = room(&a, 1.3, 1.6, 6000.0, 0.35, 0.0);
    a.fade_out(0.01);
    a
}

fn impact(f: f32, secs: f32, bright: f32, rng: &mut Rng) -> Audio {
    let n = frames(secs);
    let mut osc = Osc(0.0);
    let (mut amp, mut bend) = (Decay::new(secs * 1.1), Decay::new(secs * 0.7));
    let low: Vec<f32> = (0..n).map(|i| (osc.sine(f * (1.0 + 2.2 * bend.next())) * 1.8 * amp.next()).tanh() * attack(i, 0.002)).collect();
    let mut a = Audio::mono(low);
    if bright > 0.0 {
        for x in [&mut a.l, &mut a.r] {
            let (mut lp, mut burst) = (Svf::default(), Decay::new(secs * 0.5));
            for (i, v) in x.iter_mut().enumerate() {
                let b = burst.next();
                if i % 16 == 0 {
                    lp.set(200.0 + 9000.0 * bright * b, 0.7);
                }
                *v = *v * 0.8 + lp.low(rng.bi()) * b * (0.3 + bright);
            }
        }
        a = room(&a, 1.8, secs, 3500.0, 0.3, 0.0);
    }
    a.fade_out(secs * 0.4);
    a
}

fn zap(from: f32, to: f32, secs: f32) -> Audio {
    let n = frames(secs);
    let mut osc = Osc(0.0);
    let x = (0..n)
        .map(|i| {
            let t = i as f32 / n as f32;
            let f = to + (from - to) * (1.0 - t).powi(if from > to { 5 } else { 2 });
            (osc.sine(f) * 1.5).tanh() * (1.0 - t).powf(1.5) * attack(i, 0.0006)
        })
        .collect();
    Audio::mono(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shot_is_named_once_and_sounds() {
        let mut names = std::collections::HashSet::new();
        for shot in SHOTS {
            assert!(names.insert(shot.name), "{} is there twice", shot.name);
            let a = render(shot);
            let (n, p) = (a.len(), a.peak());
            assert!(a.l.iter().chain(&a.r).all(|x| x.is_finite()), "{}", shot.name);
            assert!((p - db(-1.0)).abs() < 1e-3, "{}: peak {p}", shot.name);
            assert!(a.l[n - 1].abs() < 0.01 && a.r[n - 1].abs() < 0.01, "{} ends in a click", shot.name);
            let rms = (a.l.iter().map(|x| x * x).sum::<f32>() / n as f32).sqrt();
            assert!(rms > 0.01, "{} is nearly silent: {rms}", shot.name);
            // A drum answers at once: it is near its loudest within its first 50 ms.
            if !matches!(shot.folder, "Effects") {
                let early = a.l[..frames(0.07).min(n)].iter().fold(0f32, |m, x| m.max(x.abs()));
                assert!(early > 0.4 * p, "{} starts late: {early}", shot.name);
            }
        }
    }

    #[test]
    fn a_shot_comes_out_the_same_every_time() {
        let s = shot("Snare Room").unwrap();
        assert_eq!(render(s).l, render(s).l);
    }
}
