// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! `lemonstudio --check-install [--online] [PLUGIN...]`: whether this copy of Lemon Studio has everything it runs
//! with, one line per part. The installers' tests run it in the installed copy (docs/installers.md), and a user whose
//! 32-bit plugins or stems don't work can.
//!
//! `--online` also asks the stem model's server for the start of a file. Each `PLUGIN` is loaded as the app would load
//! it (one built for another processor in its bridge program) and plays a moment.

use std::io::Read;
use std::path::Path;

use os_session::plugin_bridge::Cpu;
use os_host::Format;

/// Tells of each part; the process's exit code: 0, or 1 when something this build should have is missing.
pub fn run(args: &[String]) -> i32 {
    let mut failed = 0;
    let mut say = |part: &str, r: Result<String, String>| match r {
        Ok(m) => println!("ok    {part}: {m}"),
        Err(m) => {
            println!("FAIL  {part}: {m}");
            failed += 1;
        }
    };
    say("version", Ok(format!("{} {}", crate::version::NAME, crate::version::staged())));
    say("user folder", user_folder());
    say("built-in plugins", builtin());
    say("updater", Ok(if crate::update::enabled() { "carried" } else { "none (this build doesn't update itself)" }.into()));
    if !cfg!(target_os = "macos") {
        say("32-bit plugins", bridge(Cpu::X86));
    } else if cfg!(target_arch = "aarch64") {
        say("Intel plugins", bridge(Cpu::X64));
    }
    for a in args {
        if a == "--online" {
            say("stem model", stem_model());
        } else {
            say(a, plugin(Path::new(a)));
        }
    }
    i32::from(failed > 0)
}

fn user_folder() -> Result<String, String> {
    let dir = os_paths::user_dir().ok_or("this system has none")?;
    let probe = dir.join(format!(".check-{}", std::process::id()));
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&probe, b"")).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::remove_file(probe);
    Ok(dir.display().to_string())
}

fn builtin() -> Result<String, String> {
    let n = crate::plugins::builtin().len() + crate::plugins::builtin_effects().len();
    if n == 0 { Err("none".into()) } else { Ok(n.to_string()) }
}

fn bridge(cpu: Cpu) -> Result<String, String> {
    os_session::plugin_bridge::program(cpu).map(|p| p.file.display().to_string())
}

/// The first bytes of a model file, over the connection the stem separation downloads it with.
fn stem_model() -> Result<String, String> {
    let f = &os_stems::Kind::Four.files()[0];
    let mut response = crate::suno_mcp::web_agent(f.url, 60, 3)?.get(f.url).call().map_err(|e| e.to_string())?;
    let mut start = [0u8; 4096];
    response.body_mut().as_reader().read_exact(&mut start).map_err(|e| e.to_string())?;
    Ok(format!("{} answers", f.url))
}

fn plugin(path: &Path) -> Result<String, String> {
    let format = match path.extension().and_then(|x| x.to_str()) {
        Some("vst3") => Format::Vst3,
        Some("component") => Format::Au,
        Some("clap") => Format::Clap,
        _ => Format::Vst2,
    };
    let foreign = os_session::plugin_bridge::foreign(path, format);
    let lib = crate::plugins::load_file(path, format)?;
    let d = lib.plugins().first().ok_or("holds no plugin")?.clone();
    let p = lib.create(&d.id)?;
    let mut p = p.lock().map_err(|_| "crashed")?;
    if !p.activate(48000) {
        return Err("did not start".into());
    }
    let (mut l, mut r) = ([0.5f32; 256], [-0.5f32; 256]);
    for _ in 0..8 {
        p.process_fx(48000, &mut l, &mut r);
    }
    if let Some(why) = p.stopped() {
        return Err(format!("stopped: {why:?}"));
    }
    Ok(match foreign {
        Some(cpu) => format!("{} plays, bridged ({})", d.name, cpu.name()),
        None => format!("{} plays", d.name),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_parts_every_build_has() {
        assert!(builtin().is_ok());
        assert!(plugin(Path::new("/nowhere/Missing.clap")).is_err());
    }
}
