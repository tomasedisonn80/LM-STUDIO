// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! An effect's saved state: its settings as ints in their order, then the project slot's bytes they came from. A slot is
//! saved as those bytes with only the changed settings written over them, so what is not understood is kept and an
//! untouched slot stays as it is.

use lemon_small_fx::Spec;

/// Where a project slot's state has an effect's settings.
#[derive(Clone, Copy)]
pub struct Layout {
    /// The settings; `None` when the bytes cannot be read.
    pub read: fn(&[u8]) -> Option<Vec<i32>>,
    /// Writes setting `k` into readable bytes.
    pub write: fn(&mut Vec<u8>, usize, i32),
    /// Readable bytes for a slot that has none.
    pub blank: fn() -> Vec<u8>,
}

/// The slot's bytes behind the settings of a saved state.
pub fn slot<'a>(spec: &Spec, raw: &'a [u8]) -> &'a [u8] {
    raw.get(4 * spec.settings.len()..).unwrap_or(&[])
}

impl Layout {
    pub fn open(&self, spec: &Spec, fl: &[u8]) -> Vec<u8> {
        let v = (self.read)(fl).unwrap_or_else(|| spec.start());
        debug_assert_eq!(v.len(), spec.settings.len());
        v.iter().flat_map(|v| v.to_le_bytes()).chain(fl.iter().copied()).collect()
    }

    pub fn save(&self, spec: &Spec, raw: &[u8]) -> Vec<u8> {
        let kept = slot(spec, raw);
        let mut b = if kept.is_empty() { (self.blank)() } else { kept.to_vec() };
        // Twice, as writing a setting can make the place of one before it (a rack's added module).
        for _ in 0..2 {
            let Some(was) = (self.read)(&b) else { return b };
            for (k, was) in was.into_iter().enumerate() {
                let v = int(raw, 4 * k);
                if v != was {
                    (self.write)(&mut b, k, v);
                }
            }
        }
        b
    }
}

/// The int at byte `at`, 0 past the end.
pub fn int(b: &[u8], at: usize) -> i32 {
    b.get(at..at + 4).map_or(0, |s| i32::from_le_bytes(s.try_into().unwrap()))
}

pub fn ints(b: &[u8], at: usize, n: usize) -> Option<Vec<i32>> {
    b.get(at..at + 4 * n).map(|s| s.chunks_exact(4).map(|c| i32::from_le_bytes(c.try_into().unwrap())).collect())
}

pub fn put(b: &mut [u8], at: usize, v: i32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

/// The float at byte `at`, if it is a number.
pub fn float(b: &[u8], at: usize) -> Option<f32> {
    b.get(at..at + 4).map(|s| f32::from_le_bytes(s.try_into().unwrap())).filter(|v| v.is_finite())
}

pub fn put_float(b: &mut [u8], at: usize, v: f32) {
    if let Some(s) = b.get_mut(at..at + 4) {
        s.copy_from_slice(&v.to_le_bytes());
    }
}

/// A float from 0 to 1 as one of the values 0 to `most`, and back.
pub fn from_share(v: f32, most: i32) -> i32 {
    (v.clamp(0.0, 1.0) * most as f32).round() as i32
}

pub fn to_share(v: i32, most: i32) -> f32 {
    v as f32 / most as f32
}
