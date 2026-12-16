// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Embeds `os-app/assets/lemonstudio.ico` (a nightly's: `lemonstudio-nightly.ico`) as icon resource 1 and the version
//! (`LEMON_VERSION`, else the workspace's) as the version resource (Windows). Uses the Windows SDK's `rc.exe` (or `$RC`);
//! without it the build goes on and the exe just has no icon. Also sets `cfg(plugin_windows)` where plugin windows exist,
//! `cfg(lemon_nightly)` when `LEMON_CHANNEL` is `nightly` (the icon).

use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC") {
        return Some(rc.into());
    }
    let arch = match std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    };
    let pf = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let bin = PathBuf::from(pf).join(r"Windows Kits\10\bin");
    let mut vers: Vec<PathBuf> = std::fs::read_dir(&bin).ok()?.flatten().map(|e| e.path()).collect();
    vers.sort();
    vers.into_iter().rev().map(|v| v.join(arch).join("rc.exe")).find(|p| p.exists())
}

/// The program's version: the release workflow's `LEMON_VERSION`, else the workspace's (`crate::version`).
fn version() -> String {
    println!("cargo:rerun-if-env-changed=LEMON_VERSION");
    std::env::var("LEMON_VERSION").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap())
}

/// Whether this is a nightly build (the icon; `os_session::version::NIGHTLY` has its own).
fn nightly() -> bool {
    println!("cargo::rustc-check-cfg=cfg(lemon_nightly)");
    println!("cargo:rerun-if-env-changed=LEMON_CHANNEL");
    let nightly = std::env::var("LEMON_CHANNEL").is_ok_and(|c| c == "nightly");
    if nightly {
        println!("cargo::rustc-cfg=lemon_nightly");
    }
    nightly
}

/// Windows: the resource script, the icon and the version resource (four numbers: a nightly's `YEAR.MONTH.DAY.N`
/// fits as it is, a semantic version gets a 0 at the end). `name` is the program's (`crate::version::NAME`).
fn resource_script(ico: &std::path::Path, version: &str, name: &str) -> String {
    let mut n: Vec<u16> = version.split(['-', '+']).next().unwrap_or("").split('.').map(|p| p.parse().unwrap_or(0)).collect();
    n.resize(4, 0);
    let nums = format!("{},{},{},{}", n[0], n[1], n[2], n[3]);
    let ico = ico.display().to_string().replace('\\', "\\\\");
    let text = version.replace('"', "");
    format!(
        r#"1 ICON "{ico}"

1 VERSIONINFO
FILEVERSION {nums}
PRODUCTVERSION {nums}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "The Lemon Studio contributors"
      VALUE "FileDescription", "{name}"
      VALUE "FileVersion", "{text}"
      VALUE "InternalName", "lemonstudio"
      VALUE "LegalCopyright", "Copyright (C) 2026 ItsAlphaNeon and the Lemon Studio contributors. GPL-3.0-or-later."
      VALUE "OriginalFilename", "lemonstudio.exe"
      VALUE "ProductName", "{name}"
      VALUE "ProductVersion", "{text}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}

fn main() {
    let version = version();
    let nightly = nightly();
    // `plugin_windows`: plugin editors open in Lemon Studio's frame windows (Win32 on Windows, X11 on Linux, AppKit on
    // macOS), with the `plugin-windows` feature.
    println!("cargo::rustc-check-cfg=cfg(plugin_windows)");
    let os = matches!(std::env::var("CARGO_CFG_TARGET_OS").as_deref(), Ok("windows" | "linux" | "macos"));
    if os && std::env::var_os("CARGO_FEATURE_PLUGIN_WINDOWS").is_some() {
        println!("cargo::rustc-cfg=plugin_windows");
    }
    println!("cargo:rerun-if-changed=../os-app/assets/lemonstudio.rc");
    println!("cargo:rerun-if-changed=../os-app/assets/lemonstudio.ico");
    println!("cargo:rerun-if-changed=../os-app/assets/lemonstudio-nightly.ico");
    // Linux x86_64: link the main binary non-PIE so static pointer tables (.data.rel.ro) resolve at link time
    // instead of triggering ~95k runtime R_X86_64_RELATIVE COW writes (~1.4 MB Private_Dirty per process), and
    // place relocation-free .data.rel.ro directly into a read-only segment outside PT_GNU_RELRO (~1.0 MB clean RSS).
    // Shared library plugins (.clap/.so) and other platforms remain unaffected.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64")
    {
        println!("cargo:rustc-link-arg-bin=lemonstudio=-no-pie");
        if let Ok(out_dir) = std::env::var("OUT_DIR") {
            let ld = PathBuf::from(out_dir).join("nopie_ro.ld");
            let script = "\
SECTIONS {
  .rodata.rel ALIGN(4096) : {
    __rodata_rel_start = .;
    *(.data.rel.ro .data.rel.ro.*)
    . = ALIGN(4096);
    __rodata_rel_end = .;
  }
} INSERT AFTER .rodata;
SECTIONS {
  .text.hot_render_loop ALIGN(65536) : {
    *(.text.*_9os_engine6engine*6Engine12render_ticks*)
    *(.text.*_9os_engine6engine*6Engine11render_tick*)
    *(.text.*_9os_engine6engine*6Engine15render_tick_now*)
    *(.text.*_9os_engine6engine*6Engine17render_generators*)
    *(.text.*_9os_engine6engine*6Engine15run_controllers*)
    *(.text.*_9os_engine6engine*6Engine13release_notes*)
    *(.text.*_9os_engine6engine*6Engine13start_trigger*)
    *(.text.*_9os_engine6engine*6Engine10pad_voices*)
    *(.text.*_9os_engine6engine*6Engine15instruments_out*)
    *(.text.*_9os_engine6engine*6Engine8hand_out*)
    *(.text.*_9os_engine6engine*6Engine9route_out*)
    *(.text.*_9os_engine6engine*6Engine8finished*)
    *(.text.*_9os_engine6engine*6Engine14send_held_offs*)
    *(.text.*_9os_engine6engine*6Engine3mix*)
    *(.text.*_9os_engine6engine*6Engine4step*)
    *(.text.*_9os_engine6engine*6Engine4tick*)
    *(.text.*_9os_engine6engine*6Engine13song_end_frame*)
    *(.text.*_9os_engine6engine*6Engine8past_end*)
    *(.text.*_9os_engine6engine*6Engine8position*)
    *(.text.*_9os_engine6engine*6Engine11frames_left*)
    *(.text.*_9os_engine6engine*14instrument_job*)
    *(.text.*_9os_engine6engine*9mix_track*)
    *(.text.*_9os_engine6engine*8run_slot*)
    *(.text.*_9os_engine6engine*9send_note*)
    *(.text.*_9os_engine6engine*9lock_busy*)
    *(.text.*_9os_engine6engine*10add_to_bus*)
    *(.text.*_9os_engine6engine*14add_slice_avx2*)
    *(.text.*_9os_engine6engine*20advance_silent_track*)
    *(.text.*_9os_engine6engine*16stereo_peak_avx2*)
    *(.text.*_9os_engine6engine*10param_auto*)
    *(.text.*_9os_engine6engine*5notes*)
    *(.text.*_9os_engine6engine*9multicore*)
    *(.text.*_9os_engine6engine*11auto_bypass*)
    *(.text.*_9os_engine6engine*3pdc*3Pad*)
    *(.text.*_9os_engine8parallel*)
    *(.text.*_9os_engine10instrument*13TransportInfo*)
    *(.text.*_9os_engine6voices*)
    *(.text.*_9os_engine13channel_notes*)
    *(.text.*_9os_engine6sample*6Sample5frame*)
    *(.text.*_9os_engine6sample*6Sample*copy_range*)
    *(.text.*_9os_engine6sample*decode_*)
    *(.text.*_9os_engine3wav*write_f32*)
    *(.text.*_9os_engine4mmap*)
    *(.text.*_9os_engine5clock*)
    *(.text.*_9os_engine8envelope*)
    *(.text.*_9os_engine4laws*)
    *(.text.*_9os_engine7effects6reverb*)
    *(.text.*18extend_from_within*9os_engine*)
    *(.text.*_6os_dsp8resample*)
    *(.text.*_6os_dsp11articulator*)
    *(.text.*_6os_dsp5glide*)
    *(.text.*_6os_dsp5mixer*)
    *(.text.*_7os_clap*6Plugin7process*)
    *(.text.*_7os_clap*6Plugin16process_chunk*)
    *(.text.*_7os_clap*6Plugin14render_checked*)
    *(.text.*_7os_clap*6Plugin6effect*)
    *(.text.*_7os_clap*14channel_levels*)
    *(.text.*_7os_clap*6Plugin14take_note_ends*)
    *(.text.*_7os_clap*6Plugin5flush*)
    *(.text.*_7os_clap*11events_size*)
    *(.text.*_7os_clap10events_get*)
    *(.text.*_7os_clap*8push_out*)
    *(.text.*_7os_clap*10FX_IN_POOL*)
    *(.text.*_7os_clap*5event*)
    *(.text.*_7os_host5guard12catch_erased*)
    *(.text.*_7os_host5guard17erased_trampoline*)
    *(.text.*_7os_host5guard*6Module7crashed*)
    *(.text.*_7os_host5guard9catch_for*7os_clap*)
    *(.text.*_7os_host5meter*)
    *(.text.*_7os_host7guarded*7os_clap*)
    *(.text.*9drop_glue*3Any*7os_host*)
    *(.text.*os_host_guard*)
    *(.text.*_13lemon_sampler3dsp*)
    *(.text.*_13lemon_sampler6stream*)
    *(.text.*_13lemon_sampler5block*)
    *(.text.*_13lemon_sampler6params*fx_*)
    *(.text.*_13lemon_sampler6params*7file_fx*)
    *(.text.*_13lemon_sampler6params*5FxKey*)
    *(.text.*_13lemon_sampler6params*9EnvParams6record*)
    *(.text.*_13lemon_sampler*12LemonSampler*7process*)
    *(.text.*_13lemon_sampler*12LemonSampler5event*)
    *(.text.*_12lemon_reverb*11LemonReverb*7process*)
    *(.text.*_12lemon_reverb*11LemonReverb*8settings*)
    *(.text.*_12lemon_reverb6params*12ReverbParams8settings*)
    *(.text.*_8nih_plug7wrapper4util15process_wrapper*13lemon_sampler*)
    *(.text.*_8nih_plug7wrapper4util15process_wrapper*12lemon_reverb*)
    *(.text.*_8nih_plug7wrapper4util17buffer_management*13lemon_sampler*)
    *(.text.*_8nih_plug7wrapper4util17buffer_management*12lemon_reverb*)
    *(.text.*_8nih_plug6buffer6Buffer10set_slices*13lemon_sampler*)
    *(.text.*_8nih_plug6buffer6Buffer10set_slices*12lemon_reverb*)
    *(.text.*_8nih_plug7wrapper4util9ScopedFtz*)
    *(.text.*_8nih_plug7wrapper4clap7wrapper*13lemon_sampler*7process*)
    *(.text.*_8nih_plug7wrapper4clap7wrapper*13lemon_sampler*handle_*)
    *(.text.*_8nih_plug7wrapper4clap7wrapper*12lemon_reverb*7process*)
    *(.text.*_8nih_plug7wrapper4clap7wrapper*12lemon_reverb*handle_*)
    *(.text.*_17crossbeam_channel*8try_recv*)
    *(.text.*_17crossbeam_channel*10try_select*)
    *(.text.*_6os_app6render6render*)
    *(.text.*_6os_app6render19render_audio_stream*)
    *(.text.*_6os_app6render19render_audio_to_wav*)
    *(.text.*9drop_glue*9os_engine*6os_app*)
    *(.text.*_10os_session3mem*)
    *(.text.*_11parking_lot*)
    *(.text.*_5alloc2io8buffered*9BufWriter*4File*)
    *(.text.*4File*9write_all*)
    *(.text.*_3std3sys2fd4unix8FileDesc5write*)
    *(.text.*_3std3sys4time*)
    *(.text.*_3std3sys3pal4unix4time*)
    *(.text.*_3std2io5stdio7__eprint*)
    *(.text.*_3std2io5stdio*6Stderr*write_fmt*)
    *(.text.*10StderrLock*9write_str*)
    *(.text.*_4core3fmt5write*)
    *(.text.*_4core5slice6memchr*)
    *(.text.*_4core3str*12trim_matches*13lemon_sampler*)
    *(.text.*_4core3str7pattern*13lemon_sampler*)
    *(.text.*_5alloc7raw_vec*11RawVecInner*)
    *(.text.*_5alloc7raw_vec*8grow_one*13lemon_sampler*)
    *(.text.*_5alloc7raw_vec*8grow_one*7os_clap*)
    *(.text.*_5alloc7raw_vec*8grow_one*9os_engine*)
    *(.text.*_5alloc11collections9vec_deque*9NoteEvent*)
    *(.text.*_17compiler_builtins*)
    *(.text.rint)
    . = ALIGN(65536);
  }
  .text.hot_idle ALIGN(65536) : {
    *(.text.*_11lemonstudio*)
    *(.text.*_5winit*x11*)
    *(.text.*_5x11rb*)
    *(.text.*_10softbuffer*)
    *(.text.*_6os_app3app*tick*)
    *(.text.*_6os_app3app*take_damage*)
    . = ALIGN(65536);
  }
  .text.hot_ui ALIGN(65536) : {
    *(.text.*_5os_ui*)
    *(.text.*_8os_theme*)
    *(.text.*_6os_app5views*)
    *(.text.*_6os_app8playlist*)
    *(.text.*_6os_app4rack*)
    . = ALIGN(65536);
  }
} INSERT BEFORE .text;
";
            if std::fs::write(&ld, script).is_ok() {
                println!("cargo:rustc-link-arg-bin=lemonstudio=-Wl,-T,{}", ld.display());
            }
        }
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found (Windows SDK); building without the app icon");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let out = out_dir.join("lemonstudio.res");
    let (ico, name) = if nightly { ("../os-app/assets/lemonstudio-nightly.ico", "Lemon Studio Nightly") } else { ("../os-app/assets/lemonstudio.ico", "Lemon Studio") };
    let ico = std::path::absolute(ico).expect("icon path");
    let script = out_dir.join("lemonstudio.rc");
    std::fs::write(&script, resource_script(&ico, &version, name)).expect("resource script");
    let ok = Command::new(&rc)
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg(&script)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        println!("cargo:rustc-link-arg-bins={}", out.display());
    } else {
        println!("cargo:warning=rc.exe failed; building without the app icon");
    }
}
