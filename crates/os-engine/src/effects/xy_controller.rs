// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's controllers with two and three axes (Lemon XY Controller, Lemon XYZ Controller): a target follows the
//! position set with the mouse, and where it is drives whatever is linked. The sound goes by.
//!
//! The controls and what they do follow Image-Line's public manual pages of Fruity X-Y Controller and Fruity X-Y-Z
//! Controller. The speeds behind the knobs are Lemon Studio's own.

use super::knob::*;
use super::planar::Planar;

/// An axis's settings, from its first one.
pub const GOAL: usize = 0;
pub const MIN: usize = 1;
pub const MAX: usize = 2;
pub const TENSION_OF: usize = 3;
pub const PER_AXIS: usize = 4;

const SHARE: Unit = Unit::Linear(100.0 / 65536.0, 2, "%");
const TENSION: Unit = Unit::Linear(100.0 / 128.0, 1, "%");

const SPEED: Knob = knob("speed", "Speed", "SPD", (0, 1000), 1000, PERCENT);
const ACCELERATION: Knob = knob("acceleration", "Acceleration", "ACC", (0, 1000), 1000, PERCENT);

pub const KNOBS_2: [Knob; 2 * PER_AXIS + 2] = [
    knob("x", "X position", "X", (0, 65536), 32768, SHARE),
    knob("x-min", "X minimum", "MIN", (0, 65536), 0, SHARE),
    knob("x-max", "X maximum", "MAX", (0, 65536), 65536, SHARE),
    knob("x-tension", "X tension", "TNS", (-128, 128), 0, TENSION),
    knob("y", "Y position", "Y", (0, 65536), 32768, SHARE),
    knob("y-min", "Y minimum", "MIN", (0, 65536), 0, SHARE),
    knob("y-max", "Y maximum", "MAX", (0, 65536), 65536, SHARE),
    knob("y-tension", "Y tension", "TNS", (-128, 128), 0, TENSION),
    SPEED,
    ACCELERATION,
];

pub const KNOBS_3: [Knob; 3 * PER_AXIS + 2] = [
    knob("x", "X position", "X", (0, 65536), 32768, SHARE),
    knob("x-min", "X minimum", "MIN", (0, 65536), 0, SHARE),
    knob("x-max", "X maximum", "MAX", (0, 65536), 65536, SHARE),
    knob("x-tension", "X tension", "TNS", (-128, 128), 0, TENSION),
    knob("y", "Y position", "Y", (0, 65536), 32768, SHARE),
    knob("y-min", "Y minimum", "MIN", (0, 65536), 0, SHARE),
    knob("y-max", "Y maximum", "MAX", (0, 65536), 65536, SHARE),
    knob("y-tension", "Y tension", "TNS", (-128, 128), 0, TENSION),
    knob("z", "Z position", "Z", (0, 65536), 32768, SHARE),
    knob("z-min", "Z minimum", "MIN", (0, 65536), 0, SHARE),
    knob("z-max", "Z maximum", "MAX", (0, 65536), 65536, SHARE),
    knob("z-tension", "Z tension", "TNS", (-128, 128), 0, TENSION),
    SPEED,
    ACCELERATION,
];

/// A target on `AXES` axes, `N` being the number of settings.
pub struct XyController<const AXES: usize, const N: usize> {
    knobs: &'static [Knob; N],
    rate: f32,
    v: [f32; N],
    at: [f32; AXES],
    speed: [f32; AXES],
}

pub type Xy = XyController<2, { 2 * PER_AXIS + 2 }>;
pub type Xyz = XyController<3, { 3 * PER_AXIS + 2 }>;

impl<const AXES: usize, const N: usize> XyController<AXES, N> {
    pub fn new(rate: u32, knobs: &'static [Knob; N], v: &[i32]) -> Self {
        let mut c = XyController { knobs, rate: rate as f32, v: values(knobs, v), at: [0.0; AXES], speed: [0.0; AXES] };
        c.jump();
        c
    }

    fn goal(&self, axis: usize) -> f32 {
        self.v[axis * PER_AXIS + GOAL] / 100.0
    }

    fn jump(&mut self) {
        self.at = std::array::from_fn(|k| self.goal(k));
        self.speed = [0.0; AXES];
    }

    /// Moves the target on by `dt` seconds.
    fn go(&mut self, dt: f32) {
        // The whole way in from half a minute to a hundredth of a second; with full knobs at once.
        let (speed, push) = (self.v[N - 2] / 100.0, self.v[N - 1] / 100.0);
        if speed >= 1.0 && push >= 1.0 {
            self.jump();
            return;
        }
        let most = 0.03 * 3000f32.powf(speed);
        let push = 0.05 * 200_000f32.powf(push);
        for k in 0..AXES {
            let way = self.goal(k) - self.at[k];
            // As fast as it can still stop in time.
            let want = way.signum() * most.min((2.0 * push * way.abs()).sqrt());
            self.speed[k] += (want - self.speed[k]).clamp(-push * dt, push * dt);
            let step = self.speed[k] * dt;
            if step.abs() >= way.abs() && step * way >= 0.0 {
                (self.at[k], self.speed[k]) = (self.goal(k), 0.0);
            } else {
                self.at[k] = (self.at[k] + step).clamp(0.0, 1.0);
            }
        }
    }

    /// What an axis puts out.
    pub fn output(&self, axis: usize) -> f32 {
        let v = &self.v[axis * PER_AXIS..];
        // Positive tension holds the curve down at first, negative up.
        let x = self.at[axis].powf(8f32.powf(v[TENSION_OF] / 100.0));
        (v[MIN] + (v[MAX] - v[MIN]) * x) / 100.0
    }
}

impl<const AXES: usize, const N: usize> Planar for XyController<AXES, N> {
    fn set(&mut self, v: &[i32]) {
        self.v = values(self.knobs, v);
    }
    fn set_sample_rate(&mut self, rate: u32) {
        self.rate = rate as f32;
    }
    fn reset(&mut self) {
        self.jump();
    }
    fn hold(&self) -> f32 {
        // It moves without any sound.
        f32::INFINITY
    }
    fn outputs(&self, out: &mut [f64]) -> usize {
        for (k, o) in out.iter_mut().enumerate().take(AXES) {
            *o = f64::from(self.output(k));
        }
        AXES
    }
    fn show(&self, values: &mut [f32]) {
        for k in 0..AXES {
            (values[k], values[AXES + k]) = (self.at[k], self.output(k));
        }
    }
    fn process(&mut self, left: &mut [f32], _: &mut [f32]) {
        let mut n = left.len();
        while n > 0 {
            let part = n.min(64);
            self.go(part as f32 / self.rate);
            n -= part;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn after(speed: i32, push: i32, frames: usize) -> f64 {
        let mut v = starts(&KNOBS_2);
        (v[0], v[8], v[9]) = (0, speed, push);
        let mut c = Xy::new(RATE, &KNOBS_2, &v);
        v[0] = 65536;
        c.set(&v);
        run(&mut c, &vec![0.0; frames], &vec![0.0; frames]);
        let mut out = [0.0; 4];
        assert_eq!(c.outputs(&mut out), 2);
        assert_eq!(out[1], 0.5);
        out[0]
    }

    #[test]
    fn the_target_goes_to_its_goal_as_fast_as_the_knobs_let_it() {
        assert_eq!(after(1000, 1000, 64), 1.0);
        let (slow, soft) = (after(500, 1000, 9600), after(1000, 300, 9600));
        assert!(slow > 0.05 && slow < 0.95 && soft > 0.0 && soft < 0.95, "{slow} {soft}");
        assert_eq!(after(500, 500, 480_000), 1.0);
    }

    #[test]
    fn the_output_is_scaled_and_bent() {
        let mut v = starts(&KNOBS_3);
        (v[8 + MIN], v[8 + MAX]) = (65536, 0);
        v[TENSION_OF] = 128;
        let c = Xyz::new(RATE, &KNOBS_3, &v);
        assert_eq!(c.output(2), 0.5);
        assert!(c.output(0) < 0.01);
    }
}
