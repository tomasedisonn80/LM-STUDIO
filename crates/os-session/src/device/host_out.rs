// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The output device of a Lemon Studio that runs as a plugin: the program it runs in. It opens in place of the audio
//! settings' device once `set`, and has no clock of its own: a block is played when that program asks for one
//! (`render`), as fast as it asks.

use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};

use super::{queues, DeviceInfo, Mix, Open, Stream};

/// `DeviceInfo::host` of this device.
pub const HOST: &str = "Plugin";

/// The stereo outputs FL Studio's plugin has in its multiple-output version.
pub const PAIRS: usize = 16;

/// The rate, the longest block and the stereo outputs the other program plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub rate: u32,
    pub block: u32,
    pub pairs: usize,
}

static CONFIG: Mutex<Option<Config>> = Mutex::new(None);
/// The open stream's mix, for whoever asks for the blocks.
static MIX: Mutex<Option<Mix>> = Mutex::new(None);

pub fn config() -> Option<Config> {
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner())
}

/// Plays into the other program from the next opening on (`Transport::reopen`).
pub fn set(c: Config) {
    *CONFIG.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
}

/// The next `frames` frames, handed to `take` interleaved with their channels; false when nothing is open (silence).
pub fn render(frames: usize, take: impl FnOnce(&[f32], usize)) -> bool {
    let mut mix = MIX.lock().unwrap_or_else(|e| e.into_inner());
    let Some(m) = mix.as_mut() else { return false };
    let w = m.width;
    take(m.block(frames), w);
    true
}

pub(super) struct HostOut;

impl Drop for HostOut {
    fn drop(&mut self) {
        let mix = MIX.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(mix);
    }
}

pub(super) fn open(c: Config, xruns: &Arc<AtomicU64>) -> Result<Open, String> {
    let (inbox, outbox, errors) = queues(xruns);
    let mut mix = Mix::new(inbox.clone(), outbox.clone());
    mix.set_width_for_device(c.pairs, c.block as usize);
    *MIX.lock().unwrap_or_else(|e| e.into_inner()) = Some(mix);
    let info = DeviceInfo {
        host: HOST,
        name: "The host program".into(),
        rate: c.rate,
        fixed: Some(c.block),
        buffers: Some((c.block, c.block)),
        channels: 2 * c.pairs.max(1) as u16,
        inputs: 0,
        out_names: Vec::new(),
        in_names: Vec::new(),
        input_latency: None,
        rates: Vec::new(),
        sizes: Vec::new(),
        latency: None,
        instead: None,
    };
    Ok(Open { _stream: Stream::Host(HostOut), inbox, outbox, info, note: None, failed: errors.failed, fault: errors.fault, input: None, input_retry: None })
}
