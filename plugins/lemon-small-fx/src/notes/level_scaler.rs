// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Level Scaler: bends, scales, moves and loosens what notes carry (velocity, release, fine pitch, pan, mod X and
//! mod Y), in the manner of VFX Level Scaler.

use os_engine::effects::knob::{choice, knob, percent, Knob, PERCENT};
use os_theme::design::lemon as brand;
use os_ui::{Canvas, Color, Rect};

use super::{Block, Chance, Event, Events, Held, Note, Shape, Tool};
use crate::live::Live;
use crate::page::Part;
use crate::view;

/// Settings of each property.
const EACH: usize = 6;
#[rustfmt::skip]
static KNOBS: [Knob; 6 * EACH] = [
    knob("velocity_center", "Velocity center", "CENTER", (0, 1000), 0, PERCENT),
    knob("velocity_tension", "Velocity tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("velocity_multiply", "Velocity multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("velocity_offset", "Velocity offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("velocity_humanize", "Velocity humanize", "HUMANIZE", 0),
    choice("velocity_mode", "Velocity humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
    knob("release_center", "Release center", "CENTER", (0, 1000), 0, PERCENT),
    knob("release_tension", "Release tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("release_multiply", "Release multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("release_offset", "Release offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("release_humanize", "Release humanize", "HUMANIZE", 0),
    choice("release_mode", "Release humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
    knob("pitch_center", "Fine pitch center", "CENTER", (-1000, 1000), 0, PERCENT),
    knob("pitch_tension", "Fine pitch tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("pitch_multiply", "Fine pitch multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("pitch_offset", "Fine pitch offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("pitch_humanize", "Fine pitch humanize", "HUMANIZE", 0),
    choice("pitch_mode", "Fine pitch humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
    knob("pan_center", "Pan center", "CENTER", (-1000, 1000), 0, PERCENT),
    knob("pan_tension", "Pan tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("pan_multiply", "Pan multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("pan_offset", "Pan offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("pan_humanize", "Pan humanize", "HUMANIZE", 0),
    choice("pan_mode", "Pan humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
    knob("modx_center", "Mod X center", "CENTER", (-1000, 1000), 0, PERCENT),
    knob("modx_tension", "Mod X tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("modx_multiply", "Mod X multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("modx_offset", "Mod X offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("modx_humanize", "Mod X humanize", "HUMANIZE", 0),
    choice("modx_mode", "Mod X humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
    knob("mody_center", "Mod Y center", "CENTER", (-1000, 1000), 0, PERCENT),
    knob("mody_tension", "Mod Y tension", "TENSION", (-1000, 1000), 0, PERCENT),
    knob("mody_multiply", "Mod Y multiply", "MULTIPLY", (0, 2000), 1000, PERCENT),
    knob("mody_offset", "Mod Y offset", "OFFSET", (-1000, 1000), 0, PERCENT),
    percent("mody_humanize", "Mod Y humanize", "HUMANIZE", 0),
    choice("mody_mode", "Mod Y humanize mode", "RANDOM", &["Spread", "Add", "Subtract"], 0),
];

super::tool!(LemonLevelScaler, LevelScalerKind, "lemon-level-scaler", b"LemonStudioLvlSc", 1,
    "Lemon Level Scaler", "LEVEL SCALER", "Lemon Studio's scaler of what notes carry", KNOBS,
    page 640.0 [Part::Tabs(&["Velocity", "Release", "Pitch", "Pan", "Mod X", "Mod Y"]), Part::Tab, Part::Picture("VELOCITY", "velocity_curve", 200.0, 200.0, curve::<0>), Part::Knobs("VELOCITY MAPPING", 6), Part::Tab, Part::Picture("RELEASE", "release_curve", 200.0, 200.0, curve::<1>), Part::Knobs("RELEASE MAPPING", 6), Part::Tab, Part::Picture("FINE PITCH", "pitch_curve", 200.0, 200.0, curve::<2>), Part::Knobs("FINE PITCH MAPPING", 6), Part::Tab, Part::Picture("PAN", "pan_curve", 200.0, 200.0, curve::<3>), Part::Knobs("PAN MAPPING", 6), Part::Tab, Part::Picture("MOD X", "modx_curve", 200.0, 200.0, curve::<4>), Part::Knobs("MOD X MAPPING", 6), Part::Tab, Part::Picture("MOD Y", "mody_curve", 200.0, 200.0, curve::<5>), Part::Knobs("MOD Y MAPPING", 6)],
    tool LevelScaler::new()
);

/// The least value of property `k`; the greatest is 1. A pitch of 1 is a semitone.
fn least(k: usize) -> f32 {
    if k < 2 { 0.0 } else { -1.0 }
}

#[derive(Clone, Copy)]
struct Curve {
    low: f32,
    center: f32,
    power: f32,
    multiply: f32,
    offset: f32,
    humanize: f32,
    mode: i32,
}

impl Curve {
    fn of(k: usize, v: &[i32]) -> Curve {
        let v = &v[k * EACH..];
        let share = |i: usize| v[i] as f32 / 1000.0;
        Curve { low: least(k), center: share(0), power: 8f32.powf(-share(1)), multiply: share(2), offset: share(3), humanize: share(4), mode: v[5] }
    }

    /// Where `x` goes: each side of the centre bends away from the straight line, then the whole is scaled and moved.
    fn at(&self, x: f32) -> f32 {
        let d = x - self.center;
        let room = if d < 0.0 { self.center - self.low } else { 1.0 - self.center };
        let bent = if room > 1e-6 { self.center + d.signum() * room * (d.abs() / room).powf(self.power) } else { x };
        (bent * self.multiply + self.offset).clamp(self.low, 1.0)
    }

    /// The least and the greatest a random value moves it.
    fn spread(&self) -> (f32, f32) {
        match self.mode {
            0 => (-self.humanize, self.humanize),
            1 => (0.0, self.humanize),
            _ => (-self.humanize, 0.0),
        }
    }

    fn play(&self, x: f32, chance: &mut Chance) -> f32 {
        let (a, b) = self.spread();
        let y = self.at(x);
        if a == b { y } else { (y + a + (b - a) * chance.next()).clamp(self.low, 1.0) }
    }
}

fn curve<const K: usize>(c: &mut Canvas, r: Rect, v: &[i32], live: &Live) {
    let curve = Curve::of(K, v);
    let low = curve.low;
    let up = |y: f32| (y - low) / (1.0 - low);
    view::graph_grid(c, r, &[0.25, 0.5, 0.75], &[0.25, 0.5, 0.75]);
    let (a, b) = curve.spread();
    let at = |x: f32| curve.at(low + x * (1.0 - low));
    if a != b {
        for i in 0..r.w as usize {
            let y = at(i as f32 / r.w);
            let (top, foot) = (view::graph_xy(r, (0.0, up((y + b).min(1.0)))).1, view::graph_xy(r, (0.0, up((y + a).max(low)))).1);
            c.fill_rect(Rect::new(r.x + i as f32, top, 1.0, foot - top), brand::MAIN.with_alpha(40));
        }
    }
    view::graph_line(c, r, brand::MAIN, |x| up(at(x)));
    // The last note.
    let (x, y) = (live.values[2 * K], live.values[2 * K + 1]);
    if live.values[12] > 0.0 {
        let (x, y) = view::graph_xy(r, (up(x), up(y)));
        let ink: Color = brand::TEXT;
        c.fill_rect(Rect::new(x - 0.5, y, 1.0, r.bottom() - y), ink.with_alpha(110));
        c.fill_circle(x, y, 4.0, ink);
    }
}

pub struct LevelScaler {
    curves: [Curve; 6],
    held: Held,
    chance: Chance,
    /// What went in and came out last, for the picture.
    last: [[f32; 2]; 6],
    played: bool,
}

impl LevelScaler {
    fn new() -> LevelScaler {
        let start = SPEC.start();
        LevelScaler { curves: std::array::from_fn(|k| Curve::of(k, &start)), held: Held::default(), chance: Chance::new(), last: [[0.0; 2]; 6], played: false }
    }

    fn scale(&mut self, k: usize, x: f32) -> f32 {
        let y = self.curves[k].play(x, &mut self.chance);
        self.last[k] = [x, y];
        self.played = true;
        y
    }
}

fn place(shape: Shape) -> Option<usize> {
    match shape {
        Shape::Pitch => Some(2),
        Shape::Pan => Some(3),
        Shape::ModX => Some(4),
        Shape::ModY => Some(5),
        Shape::Gain => None,
    }
}

impl Tool for LevelScaler {
    fn set(&mut self, v: &[i32]) {
        self.curves = std::array::from_fn(|k| Curve::of(k, v));
    }

    fn reset(&mut self) {
        self.held.clear();
    }

    fn process(&mut self, _: &Block, events: &[(u32, Event)], out: &mut Events) {
        for &(at, event) in events {
            match event {
                Event::On(n) => {
                    // A slide past a semitone keeps its whole semitones.
                    let whole = n.pitch.trunc();
                    let new = Note {
                        // A velocity of 0 would end the note.
                        velocity: self.scale(0, n.velocity).max(1.0 / 127.0),
                        pitch: whole + self.scale(2, n.pitch - whole),
                        pan: self.scale(3, n.pan),
                        mod_x: self.scale(4, n.mod_x),
                        mod_y: self.scale(5, n.mod_y),
                        ..n
                    };
                    out.extend(self.held.start(&n, new).map(|n| (at, Event::On(n))));
                }
                Event::Off(n, velocity) => {
                    let velocity = self.scale(1, velocity);
                    self.held.end(at, &n, velocity, out);
                }
                Event::Shape(n, shape, x) => {
                    let whole = if shape == Shape::Pitch { x.trunc() } else { 0.0 };
                    let x = match place(shape) {
                        Some(k) => whole + self.scale(k, x - whole),
                        None => x,
                    };
                    super::pass_shape(&mut self.held, at, &n, shape, x, out);
                }
            }
        }
    }

    fn show(&self, values: &mut [f32; crate::live::VALUES]) {
        for (k, [x, y]) in self.last.into_iter().enumerate() {
            (values[2 * k], values[2 * k + 1]) = (x, y);
        }
        values[12] = f32::from(self.played);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::*;

    #[test]
    fn it_leaves_notes_alone_until_told() {
        let n = Note { pan: 0.25, mod_x: -0.5, pitch: 0.3, ..note(60, 3) };
        let out = starts(&play(&mut LevelScaler::new(), &[(0, Event::On(n))]))[0];
        assert!((out.pitch - 0.3).abs() < 1e-6);
        assert_eq!((out.velocity, out.pan, out.mod_x, out.mod_y, out.color), (0.5, 0.25, -0.5, 0.0, 3));
    }

    #[test]
    fn it_scales_moves_and_loosens() {
        let mut t = LevelScaler::new();
        let mut v = SPEC.start();
        let at = |id: &str| SPEC.index(id).unwrap();
        v[at("velocity_multiply")] = 500;
        v[at("velocity_offset")] = 100;
        v[at("pan_offset")] = -250;
        v[at("modx_humanize")] = 500;
        v[at("modx_mode")] = 1;
        t.set(&v);
        let mut random = Vec::new();
        for _ in 0..50 {
            let out = starts(&play(&mut t, &[(0, Event::On(note(60, 0)))]))[0];
            assert!((out.velocity - 0.35).abs() < 1e-6 && out.pan == -0.25);
            random.push(out.mod_x);
        }
        assert!(random.iter().all(|x| (0.0..=0.5).contains(x)));
        assert!(random.iter().any(|x| *x > 0.35) && random.iter().any(|x| *x < 0.15));
        // Tension lifts the middle and leaves the ends.
        v[at("release_tension")] = 500;
        t.set(&v);
        assert!(t.curves[1].at(0.5) > 0.6);
        assert_eq!((t.curves[1].at(0.0), t.curves[1].at(1.0)), (0.0, 1.0));
    }
}
