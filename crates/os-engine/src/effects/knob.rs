// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! A setting of an effect described once: its stored range and what a stored value means, for the sound, the texts of
//! the editor and the typed values alike.

/// What a stored value means.
#[derive(Clone, Copy)]
pub enum Unit {
    /// The stored value times a scale, shown with so many decimals and a suffix.
    Linear(f64, usize, &'static str),
    /// From one value to another, each step the same ratio; "Hz" or "ms".
    Log(f64, f64, &'static str),
    /// Any rising curve over 0 to 1, the place in the range.
    Curve(fn(f64) -> f64, &'static str),
    /// A choice.
    Names(&'static [&'static str]),
}

/// One setting.
#[derive(Clone, Copy)]
pub struct Knob {
    /// The parameter's id.
    pub id: &'static str,
    /// The name hosts and hints show.
    pub name: &'static str,
    /// The short caption under the control.
    pub cap: &'static str,
    pub range: (i32, i32),
    pub start: i32,
    pub unit: Unit,
}

pub const PERCENT: Unit = Unit::Linear(0.1, 1, "%");
pub const DB: Unit = Unit::Linear(0.1, 1, " dB");
pub const SWITCH: Unit = Unit::Names(&["Off", "On"]);

pub const fn knob(id: &'static str, name: &'static str, cap: &'static str, range: (i32, i32), start: i32, unit: Unit) -> Knob {
    Knob { id, name, cap, range, start, unit }
}

/// 0 to 100 %, in tenths.
pub const fn percent(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Knob {
    knob(id, name, cap, (0, 1000), start, PERCENT)
}

pub const fn switch(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Knob {
    knob(id, name, cap, (0, 1), start, SWITCH)
}

/// A choice of names.
pub const fn choice(id: &'static str, name: &'static str, cap: &'static str, names: &'static [&'static str], start: i32) -> Knob {
    knob(id, name, cap, (0, names.len() as i32 - 1), start, Unit::Names(names))
}

/// The number a text starts with, its sign and decimals included.
fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    let end = s.char_indices().find(|&(i, c)| !(c.is_ascii_digit() || c == '.' || (i == 0 && (c == '-' || c == '+')))).map_or(s.len(), |(i, _)| i);
    s[..end].parse().ok()
}

fn shown(x: f64, unit: &str) -> String {
    match unit {
        "Hz" if x >= 999.5 => format!("{:.2} kHz", x / 1000.0),
        "Hz" if x >= 99.95 => format!("{x:.0} Hz"),
        "Hz" if x >= 9.995 => format!("{x:.1} Hz"),
        "Hz" => format!("{x:.2} Hz"),
        _ if x >= 99.95 => format!("{x:.0} {unit}"),
        _ if x >= 9.995 => format!("{x:.1} {unit}"),
        _ => format!("{x:.2} {unit}"),
    }
}

impl Knob {
    /// The value in its unit (dB, Hz, ms, percent, a choice's number).
    pub fn value(&self, v: i32) -> f64 {
        let v = v.clamp(self.range.0, self.range.1);
        let place = f64::from(v - self.range.0) / f64::from((self.range.1 - self.range.0).max(1));
        match self.unit {
            Unit::Linear(scale, ..) => f64::from(v) * scale,
            Unit::Log(lo, hi, _) => lo * (hi / lo).powf(place),
            Unit::Curve(f, _) => f(place),
            Unit::Names(_) => f64::from(v),
        }
    }

    pub fn text(&self, v: i32) -> String {
        match self.unit {
            Unit::Linear(_, decimals, suffix) => format!("{:.decimals$}{suffix}", self.value(v)),
            Unit::Log(_, _, unit) | Unit::Curve(_, unit) => shown(self.value(v), unit),
            Unit::Names(names) => names[(v - self.range.0).clamp(0, names.len() as i32 - 1) as usize].into(),
        }
    }

    pub fn parse(&self, s: &str) -> Option<i32> {
        let (lo, hi) = self.range;
        if let Unit::Names(names) = self.unit {
            let s = s.trim();
            return names.iter().position(|n| n.eq_ignore_ascii_case(s)).map(|i| lo + i as i32);
        }
        let mut x = number(s)?;
        if let Unit::Linear(scale, ..) = self.unit {
            return Some((x / scale).round().clamp(f64::from(lo), f64::from(hi)) as i32);
        }
        if s.to_ascii_lowercase().contains("khz") {
            x *= 1000.0;
        }
        // The value nearest to it, as they rise.
        let (mut a, mut b) = (lo, hi);
        while a < b {
            let mid = a + (b - a) / 2;
            if self.value(mid) < x { a = mid + 1 } else { b = mid }
        }
        // Several values may show the same number: one that shows the typed text is meant before the nearest.
        if let Some(v) = (a - 1..=a + 1).find(|v| (lo..=hi).contains(v) && self.text(*v) == s.trim()) {
            return Some(v);
        }
        Some(if a > lo && (self.value(a - 1) - x).abs() <= (self.value(a) - x).abs() { a - 1 } else { a })
    }
}

/// Every setting's start.
pub fn starts<const N: usize>(knobs: &[Knob; N]) -> [i32; N] {
    std::array::from_fn(|k| knobs[k].start)
}

/// Every setting's value in its unit.
pub fn values<const N: usize>(knobs: &[Knob; N], v: &[i32]) -> [f32; N] {
    std::array::from_fn(|k| knobs[k].value(v[k]) as f32)
}

pub(crate) fn gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_reads_back_as_itself() {
        let all = [
            percent("a", "A", "A", 0),
            knob("b", "B", "B", (-240, 240), 0, DB),
            knob("c", "C", "C", (0, 1000), 0, Unit::Log(20.0, 20000.0, "Hz")),
            knob("d", "D", "D", (0, 777), 0, Unit::Log(0.05, 5000.0, "ms")),
            knob("e", "E", "E", (0, 500), 0, Unit::Curve(|x| x * x * 4000.0, "ms")),
            switch("f", "F", "F", 0),
        ];
        for k in all {
            for v in k.range.0..=k.range.1 {
                let t = k.text(v);
                assert_eq!(k.text(k.parse(&t).unwrap()), t, "{} {v}", k.id);
            }
        }
        assert_eq!(all[2].parse("20 kHz"), Some(1000));
        assert_eq!(all[1].parse("-3 dB"), Some(-30));
        assert!((all[2].value(500) - 632.4555).abs() < 0.001);
    }
}
