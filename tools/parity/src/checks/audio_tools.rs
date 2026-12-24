// Copyright (C) 2026 Lemon Studio contributors
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Stem extraction, the clip menu's sample tools and the chord progression tool.

use os_app::chord_gen::{Do, Settings, Voicing};

use super::{Check, Outcome, behaves, exists};

/// The clip menu is built from a running app: its entries are read from the source.
const CLIP_MENU: [&str; 2] =
    [include_str!("../../../../crates/os-app/src/clip_audio.rs"), include_str!("../../../../crates/os-app/src/clip_chop.rs")];

pub fn checks() -> Vec<Check> {
    let stems = |wanted: usize| {
        exists(&format!("clips.stems-{wanted}"), "Audio editing", "playlist_stemseparation.htm",
            &format!("extracts {wanted} stems from an audio clip"), move |_| {
                let n = os_app::STEMS;
                Ok(Outcome { pass: n >= wanted, measured: format!("{n} stems") })
            })
    };
    vec![
        stems(4),
        stems(6),
        exists("clips.sample-tools", "Playlist", "playlist.htm", "a clip's menu corrects pitch, warps time, fits the tempo and slices at hits", |_| {
            let missing: Vec<&str> = ["\"Pitch correct sample...\"", "\"Time warp sample...\"", "\"Fit to song tempo\"", "\"Transients\""].into_iter()
                .filter(|label| !CLIP_MENU.iter().any(|source| source.contains(label))).collect();
            Ok(Outcome { pass: missing.is_empty(), measured: if missing.is_empty() { "all four".into() } else { format!("no {}", missing.join(", ")) } })
        }),
        behaves("piano.chord-progression", "Piano roll", "pianoroll_chordprogression.htm",
            "generates progressions, keeps locked chords and reads chords back from notes", |_| {
                const PPQ: u32 = 96;
                let mut set = Settings { voicing: Voicing::Block, ..Settings::default() };
                set.act(Do::Lock(1));
                let names = |s: &Settings| s.slots.iter().map(|c| c.name()).collect::<Vec<_>>();
                let first = names(&set);
                let mut others = 0;
                for _ in 0..20 {
                    set.act(Do::Generate);
                    if names(&set)[1] != first[1] {
                        return Ok(Outcome { pass: false, measured: "a locked chord changed".into() });
                    }
                    others += usize::from(names(&set) != first);
                }
                let mut read = Settings::default();
                read.analyze(&set.notes(0, 0, PPQ), PPQ);
                let same = names(&read) == names(&set);
                Ok(Outcome { pass: others > 10 && same, measured: format!("{others} of 20 differ, read back {}", if same { "the same" } else { "otherwise" }) })
            }),
    ]
}
