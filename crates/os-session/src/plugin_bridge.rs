// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Which plugins run in a bridge process (`os_bridge`), and in which program.
//!
//! - One the user chose ("Make bridged" in a plugin's menu, or all of them in Settings > Plugins) runs in a process of
//!   Lemon Studio itself: a crash or a hang silences that plugin and nothing else.
//! - One built for another processor always does, as it can run in no other way: a 32-bit plugin in the small bridge
//!   program built for 32 bits (`lemonstudio-bridge`), a plugin for Intel Macs, on Apple silicon, in the Intel build of
//!   Lemon Studio its app carries (`tools/bundle-app`), under Rosetta.
//!
//! Built-in plugins never do.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use os_bridge::arch;
pub use os_bridge::arch::Cpu;
use os_bridge::Program;
use os_host::{Descriptor, Format};

/// The switch that makes this program a bridge process.
pub use os_bridge::ARG;

/// The user's choices, as last saved (`configure`).
static CHOICES: RwLock<Choices> = RwLock::new(Choices { all: false, uids: Vec::new() });

struct Choices {
    all: bool,
    uids: Vec<String>,
}

/// Takes the user's choices: instances made from now on follow them.
pub fn configure(prefs: &crate::plugin_db::Prefs) {
    let mut c = CHOICES.write().unwrap_or_else(|e| e.into_inner());
    *c = Choices { all: prefs.bridge_all, uids: prefs.bridged.clone() };
}

/// Whether plugin `d` runs in a process of its own, and whether that is the user's to choose for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bridging {
    /// Never: part of Lemon Studio, or a kind the bridge does not take.
    No,
    /// As chosen for this plugin.
    Chosen(bool),
    /// Every installed plugin is bridged (Settings > Plugins).
    All,
    /// It is built for another processor.
    Foreign,
}

pub fn bridging(d: &Descriptor) -> Bridging {
    if d.format == Format::Native || crate::project_plugins::is_builtin(d) {
        return Bridging::No;
    }
    if foreign(&d.path, d.format).is_some() {
        return Bridging::Foreign;
    }
    let c = CHOICES.read().unwrap_or_else(|e| e.into_inner());
    if c.all { Bridging::All } else { Bridging::Chosen(c.uids.iter().any(|u| crate::plugins::same_uid(u, &d.uid()))) }
}

/// The program the bridge of plugin `d` runs in; `None` for a plugin that runs in this process.
pub fn program_of(d: &Descriptor) -> Option<Program> {
    match bridging(d) {
        Bridging::Foreign => program(foreign(&d.path, d.format)?).ok(),
        _ => chosen(d),
    }
}

/// The program that runs plugin `d` because the user chose so (`None`: it runs in this process, or `foreign` decides).
pub(crate) fn chosen(d: &Descriptor) -> Option<Program> {
    matches!(bridging(d), Bridging::All | Bridging::Chosen(true)).then(own).flatten()
}

/// The program for plugins of this processor: this one, or the one `OS_PLUGIN_BRIDGE` names (a test program is no
/// bridge).
fn own() -> Option<Program> {
    match named("OS_PLUGIN_BRIDGE") {
        Some(file) => Some(Program { file, args: Vec::new() }),
        None => Program::own(),
    }
}

fn named(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|p| !p.is_empty()).map(PathBuf::from)
}

/// The processor plugin file `path` needs a bridge for: `None` when this program can load it, or when the file does
/// not tell.
pub fn foreign(path: &Path, format: Format) -> Option<Cpu> {
    match format {
        Format::Clap => arch::foreign(&os_clap::module_file(path)),
        #[cfg(feature = "vst3")]
        Format::Vst3 => {
            let module = os_vst3::module_file(path);
            if cfg!(target_os = "macos") || !path.is_dir() || module.exists() {
                return arch::foreign(&module);
            }
            // A bundle with another processor's module only.
            let contents = path.join("Contents");
            let folders = if cfg!(windows) { [("x86-win", Cpu::X86), ("x86_64-win", Cpu::X64)] } else { [("i386-linux", Cpu::X86), ("x86_64-linux", Cpu::X64)] };
            folders.into_iter().find(|&(f, cpu)| Some(cpu) != Cpu::OWN && contents.join(f).is_dir()).map(|(_, cpu)| cpu)
        }
        #[cfg(feature = "vst2")]
        Format::Vst2 => {
            // On Windows `os_vst2` carries 32-bit VST 2 plugins itself (the same bridge program, an older protocol).
            arch::foreign(&os_vst2::module_file(path)).filter(|&cpu| !(cfg!(windows) && cpu == Cpu::X86 && helper32().is_some()))
        }
        Format::Au => arch::foreign(&os_au::module_file(path)),
        _ => None,
    }
}

/// The program that runs plugins built for `cpu`, or why there is none.
pub fn program(cpu: Cpu) -> Result<Program, String> {
    if Some(cpu) == Cpu::OWN {
        return own().ok_or_else(|| "no bridge program".into());
    }
    match cpu {
        Cpu::X86 if !cfg!(target_os = "macos") => match helper32() {
            Some(file) => Ok(Program { file, args: Vec::new() }),
            None => Err("a 32-bit plugin, which a 64-bit program cannot load (the 32-bit bridge is missing)".into()),
        },
        Cpu::X86 => Err("a 32-bit plugin, which this version of macOS cannot run".into()),
        Cpu::X64 if cfg!(target_os = "macos") => intel().ok_or_else(|| "built for Intel Macs only, and this copy of Lemon Studio does not carry the Intel program to run it in".into()),
        cpu => Err(format!("built for {} processors, which this one is not", cpu.name())),
    }
}

/// This program built for Intel, which macOS runs under Rosetta: the copy the app carries, else this program's own Intel
/// half, when it is a universal one (`arch` picks that half).
fn intel() -> Option<Program> {
    let exe = std::env::current_exe().ok()?;
    let carried = named("OS_PLUGIN_BRIDGE_INTEL").unwrap_or_else(|| exe.with_file_name("lemonstudio-intel"));
    if arch::cpus(&carried) == [Cpu::X64] {
        return Some(Program { file: carried, args: Vec::new() });
    }
    let file = exe;
    arch::cpus(&file).contains(&Cpu::X64).then(|| Program { file: "/usr/bin/arch".into(), args: vec!["-x86_64".into(), file.into()] })
}

/// The 32-bit bridge program: `OS_PLUGIN_BRIDGE32`, else on Windows the one this program carries or finds
/// (`os_vst2::bridged::helper`), elsewhere the one beside it. Only a 32-bit program is taken.
fn helper32() -> Option<PathBuf> {
    static FOUND: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    FOUND
        .get_or_init(|| {
            let x86 = |p: &PathBuf| arch::cpus(p) == [Cpu::X86];
            if let Some(p) = named("OS_PLUGIN_BRIDGE32") {
                return Some(p).filter(x86);
            }
            #[cfg(all(windows, feature = "vst2"))]
            if let Some(p) = os_vst2::bridged::helper() {
                return Some(p);
            }
            let exe = std::env::current_exe().ok()?;
            let name = |n: &str| exe.with_file_name(format!("{n}{}", std::env::consts::EXE_SUFFIX));
            [name("lemonstudio-bridge32"), name("lemonstudio-bridge")].into_iter().find(x86)
        })
        .clone()
}

/// A bridge process of this program (`os_bridge::ARG`): serves one plugin instance until the host lets it go.
pub fn child_main(args: &[String]) -> ! {
    #[cfg(windows)]
    // SAFETY: process-wide settings, before anything else runs: no error boxes (the host reads the exit code), and the
    // thread model of the app's UI thread, where plugins otherwise live.
    unsafe {
        use windows_sys::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX};
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    }
    os_clap::set_main_thread();
    os_bridge::server::run(args, os_bridge::server::Hooks { load: crate::plugins::load_file, audio_thread: crate::transport::raise_bridge_priority, pump })
}

/// macOS plugins do much of their work (timers, answers of other threads) on the main thread's run loop.
fn pump() {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::c_void;
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            static kCFRunLoopDefaultMode: *const c_void;
            fn CFRunLoopRunInMode(mode: *const c_void, seconds: f64, return_after_source: u8) -> i32;
        }
        // SAFETY: runs what is ready on this thread's run loop and returns.
        unsafe {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.0, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elf(machine: u8) -> Vec<u8> {
        let mut b = b"\x7FELF".to_vec();
        b.resize(64, 0);
        b[18] = machine;
        b
    }

    fn desc(path: &Path) -> Descriptor {
        Descriptor { format: Format::Clap, id: "test.bridge".into(), name: "T".into(), vendor: String::new(), version: String::new(), kind: os_host::Kind::Effect, features: Vec::new(), path: path.into() }
    }

    /// A 32-bit plugin is always bridged; one for this processor as chosen; the built-in ones never.
    #[test]
    fn who_is_bridged() {
        let d = std::env::temp_dir().join(format!("os_plugin_bridge_{}", std::process::id()));
        std::fs::create_dir_all(d.join("Old.vst3/Contents/i386-linux")).unwrap();
        std::fs::create_dir_all(d.join("Old.vst3/Contents/x86-win")).unwrap();
        let (old, new) = (d.join("Old.clap"), d.join("New.clap"));
        std::fs::write(&old, elf(3)).unwrap();
        std::fs::write(&new, elf(if cfg!(target_arch = "aarch64") { 183 } else { 62 })).unwrap();
        if !cfg!(target_os = "macos") {
            assert_eq!(foreign(&old, Format::Clap), Some(Cpu::X86));
            assert_eq!(bridging(&desc(&old)), Bridging::Foreign);
            #[cfg(feature = "vst3")]
            assert_eq!(foreign(&d.join("Old.vst3"), Format::Vst3), Some(Cpu::X86));
        }
        let new = desc(&new);
        assert_eq!(bridging(&new), Bridging::Chosen(false));
        let mut prefs = crate::plugin_db::Prefs::default();
        prefs.toggle_bridged(&new.uid());
        assert!(prefs.is_bridged(&new.uid()));
        configure(&prefs);
        assert_eq!(bridging(&new), Bridging::Chosen(true));
        assert!(chosen(&new).is_some());
        prefs.toggle_bridged(&new.uid());
        prefs.bridge_all = true;
        configure(&prefs);
        assert_eq!(bridging(&new), Bridging::All);
        for a in crate::plugins::builtin() {
            assert_eq!(bridging(&a.desc), Bridging::No);
        }
        configure(&crate::plugin_db::Prefs::default());
        assert_eq!(bridging(&new), Bridging::Chosen(false));
        let _ = std::fs::remove_dir_all(d);
    }
}
