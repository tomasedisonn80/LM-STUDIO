// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! An Audio Unit (version 2) around a CLAP plugin that is in the same library: Logic Pro and GarageBand load no other
//! format. The library exports a factory function that calls [`make`]; the bundle's `Info.plist` names it
//! (tools/bundle-plugins). Instruments only: no audio inputs.
//!
//! `unit` is the interface itself and runs anywhere: `plugins/lemon-studio/tests/audio_unit.rs` tests it with a real plugin; `mac` has what only macOS has: saved
//! states as property lists, texts and the view.

// Elsewhere there is nobody to save for or to show a view to.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

// The numbers and structures are the host's (`os-au`), which this crate does not otherwise need.
#[path = "../../os-au/src/abi.rs"]
mod abi;
mod clap;
#[cfg(target_os = "macos")]
mod mac;
mod unit;

use std::ffi::{CStr, c_void};

pub use abi::{AudioComponentDescription, StreamDescription, prop, scope};
pub use unit::{MANUFACTURER, error, select};

/// A unit the library offers: its subtype and the CLAP plugin it is.
pub struct Offered {
    pub subtype: [u8; 4],
    pub plugin: &'static CStr,
}

/// A new instance of the unit `desc` asks for, as an `AudioComponentPlugInInterface`; null if it is none of `offered`.
///
/// # Safety
/// `desc` is null or valid, and `entry` is a `clap_plugin_entry` that lives as long as the library.
pub unsafe fn make(entry: *const c_void, offered: &[Offered], desc: *const AudioComponentDescription) -> *mut c_void {
    let Some(desc) = (unsafe { desc.as_ref() }) else { return std::ptr::null_mut() };
    let one = offered.iter().find(|o| u32::from_be_bytes(o.subtype) == desc.subtype);
    one.and_then(|o| unsafe { clap::Plugin::new(entry.cast(), o.plugin) }).map_or(std::ptr::null_mut(), |p| unit::Unit::boxed(p, *desc))
}
