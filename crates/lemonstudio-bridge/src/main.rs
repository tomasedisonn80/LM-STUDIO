// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The bridge program for plugins Lemon Studio itself cannot load because they are built for another processor: built
//! for 32 bits, it runs 32-bit CLAP, VST 3 and VST 2 plugins (`os_bridge`). Plugins of Lemon Studio's own processor run
//! in a bridge process of Lemon Studio itself, which needs no second program.
//!
//! On Windows it also serves the older protocol 32-bit VST 2 plugins are carried by (`os_vst2_bridge`), so Lemon Studio
//! carries one program for both.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::Path;
use std::sync::Arc;

use os_bridge::server::Hooks;
use os_host::{guard, Format, Library};

fn load(path: &Path, format: Format) -> Result<Arc<dyn Library>, String> {
    let load = || -> Result<Arc<dyn Library>, String> {
        match format {
            Format::Clap => os_clap::Library::load(path).map(|l| l as Arc<dyn Library>),
            Format::Vst3 => os_vst3::Module::load(path).map(|l| l as Arc<dyn Library>),
            Format::Vst2 => os_vst2::Module::load(path).map(|l| l as Arc<dyn Library>),
            f => Err(format!("{}: this bridge has no {} plugins", path.display(), f.as_str())),
        }
    };
    guard::catch(load).unwrap_or_else(|c| Err(format!("{}: crashed while loading ({})", path.display(), guard::describe(c))))
}

/// The thread that processes must not wait behind the desktop's work, where the system allows it.
fn audio_thread() {
    #[cfg(target_os = "linux")]
    // SAFETY: changes this thread's scheduling only; refused without the permission.
    unsafe {
        let p = libc::sched_param { sched_priority: 20 };
        libc::sched_setscheduler(0, libc::SCHED_FIFO | libc::SCHED_RESET_ON_FORK, &p);
    }
    #[cfg(windows)]
    // SAFETY: as above.
    unsafe {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some(os_bridge::ARG) {
        #[cfg(windows)]
        std::process::exit(os_vst2_bridge::helper::main());
        #[cfg(not(windows))]
        eprintln!("Lemon Studio starts this program to run plugins built for another processor.");
        #[cfg(not(windows))]
        std::process::exit(2);
    }
    #[cfg(windows)]
    // SAFETY: process-wide settings, before anything else runs: no error boxes (the host reads the exit code), the
    // same window scaling and thread model as Lemon Studio's.
    unsafe {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX};
        use windows_sys::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }
    os_clap::set_main_thread();
    os_bridge::server::run(&args[1..], Hooks { load, audio_thread, pump: || {} })
}
