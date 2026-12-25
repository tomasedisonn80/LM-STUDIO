// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The plugin bridge: any plugin Lemon Studio can host, of any format, in a process of its own.
//!
//! The bridge sits at the format-neutral layer (`os_host::Library` / `os_host::Plugin`). The host's side ([`client`]) is
//! a library whose instances carry every call to a bridge process; the process's side ([`server`]) loads the file with
//! the ordinary format hosts and serves the calls. So one program bridges CLAP, VST 3, VST 2 and Audio Units alike, for
//! three uses: a plugin that crashes or hangs takes only its process with it, a 32-bit plugin runs in a 32-bit bridge,
//! and a plugin built for Intel Macs runs in an Intel bridge under Rosetta on Apple silicon ([`arch`] tells which a file
//! needs).
//!
//! One process holds one instance. Three links join it to the host ([`link`]): `control` (the host's calls, served on
//! the process's main thread, where plugins expect their windows and state calls), `audio` (processing, served on a
//! thread of its own) and `notify` (what the plugin does by itself: edits in its editor, resizes, menus). Notes and
//! automation are gathered and travel with the block they belong to, so a block costs one round trip and no added
//! latency.
//!
//! Everything sent is written byte by byte ([`wire`]), so both sides may be built for different processors.

pub mod arch;
pub mod client;
#[cfg_attr(windows, path = "link_win.rs")]
#[cfg_attr(unix, path = "link_unix.rs")]
pub mod link;
mod proto;
pub mod server;
pub mod studio;
mod wire;

pub use client::{BridgedLibrary, Program};

/// The switch that makes a program a bridge process; the link names follow it.
pub const ARG: &str = "--plugin-bridge";
