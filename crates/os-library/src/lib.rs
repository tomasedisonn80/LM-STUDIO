// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's starter sound library. Every sound is computed by the code in this crate from oscillators, noise and
//! filters: nothing is recorded and nothing comes from another library, so the sounds are the project's own. They are
//! dedicated to the public domain (CC0 1.0), for use in any music.
//!
//! The crate only makes audio and files' bytes; `os_session::library` puts them in the user's folder.

pub mod drums;
pub mod dsp;
pub mod instruments;
pub mod loops;

use dsp::{Audio, RATE};
pub use drums::{render, shot, Shot, SHOTS};
pub use instruments::{drum_kit, for_program, instrument, Instrument, INSTRUMENTS};
pub use loops::{Loop, LOOPS};

/// The licence of the sounds, as written into each file.
pub const LICENCE: &str = "Made by code for Lemon Studio. CC0 1.0 (public domain).";

/// Changes whenever a sound, a name or the set of them does, so an installed library is made again.
pub const VERSION: u32 = 1;

/// What a WAV file says about itself beside its audio.
#[derive(Clone, Copy, Default)]
pub struct Tags {
    /// A loop's length in beats and its tempo.
    pub beats: Option<(u32, f32)>,
}

/// `a` as a 16-bit WAV file, mono when both sides are the same.
pub fn wav(a: &Audio, tags: Tags) -> Vec<u8> {
    let mono = a.l == a.r;
    let channels: u16 = if mono { 1 } else { 2 };
    let mut data = Vec::with_capacity(a.len() * 2 * usize::from(channels));
    let word = |x: f32| ((x.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes();
    for (l, r) in a.l.iter().zip(&a.r) {
        data.extend(word(*l));
        if !mono {
            data.extend(word(*r));
        }
    }
    let mut body = b"WAVE".to_vec();
    let mut chunk = |id: &[u8; 4], b: &[u8]| {
        body.extend(id);
        body.extend((b.len() as u32).to_le_bytes());
        body.extend(b);
        if b.len() % 2 == 1 {
            body.push(0);
        }
    };
    let block = 2 * channels;
    let mut fmt = Vec::new();
    fmt.extend(1u16.to_le_bytes());
    fmt.extend(channels.to_le_bytes());
    fmt.extend(RATE.to_le_bytes());
    fmt.extend((RATE * u32::from(block)).to_le_bytes());
    fmt.extend(block.to_le_bytes());
    fmt.extend(16u16.to_le_bytes());
    chunk(b"fmt ", &fmt);
    if let Some((beats, bpm)) = tags.beats {
        // Flags: a loop, no root note; the meter is 4/4.
        let mut acid = Vec::new();
        acid.extend(0u32.to_le_bytes());
        acid.extend(60u16.to_le_bytes());
        acid.extend(0x8000u16.to_le_bytes());
        acid.extend(0f32.to_le_bytes());
        acid.extend(beats.to_le_bytes());
        acid.extend([4, 0, 4, 0]);
        acid.extend(bpm.to_le_bytes());
        chunk(b"acid", &acid);
    }
    chunk(b"data", &data);
    let mut info = b"INFO".to_vec();
    let text = format!("{LICENCE}\0");
    info.extend(b"ICOP");
    info.extend((text.len() as u32).to_le_bytes());
    info.extend(text.as_bytes());
    if text.len() % 2 == 1 {
        info.push(0);
    }
    chunk(b"LIST", &info);
    let mut out = b"RIFF".to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out
}
