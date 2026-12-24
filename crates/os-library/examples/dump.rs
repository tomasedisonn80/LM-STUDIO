// Copyright (C) 2026 ItsAlphaNeon
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Writes every sound of the library to a folder, to listen to: `cargo run -p os-library --release --example dump -- DIR`.

use os_library::{Tags, drums, instruments, loops, wav};

fn main() -> std::io::Result<()> {
    let root = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder to write to"));
    let write = |folder: &str, file: String, bytes: Vec<u8>| {
        std::fs::create_dir_all(root.join(folder))?;
        std::fs::write(root.join(folder).join(file), bytes)
    };
    for s in drums::SHOTS {
        write(s.folder, format!("{}.wav", s.name), wav(&drums::render(s), Tags::default()))?;
    }
    for l in loops::LOOPS {
        write(l.folder, format!("{}.wav", l.title()), wav(&l.render(), Tags { beats: Some((l.beats(), l.bpm as f32)) }))?;
    }
    for i in instruments::INSTRUMENTS {
        let start = std::time::Instant::now();
        write("Instruments", format!("{}.sf2", i.name), i.soundfont())?;
        println!("{}: {:?}", i.name, start.elapsed());
    }
    Ok(())
}
