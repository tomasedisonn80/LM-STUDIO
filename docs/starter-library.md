# The starter library

A new install comes with sounds to browse: 145 drum sounds and effects, 50 loops, 16 multisampled instruments
(SoundFonts), 8 drum kits, 6 demo projects and 10 templates, beside the factory presets of the built-in plugins.

## Where it is

The library is made on the first launch, in the background, and takes a few seconds and about 150 MB of disk. It is the
**Starter library** folder in the user data folder and a root of its own in the browser. The templates go to the
`Templates` folder there, where **File ▸ New from template** finds them. `starter-library.txt` in the user data folder
holds the version that was made; a newer version is made again on the next launch. A project (`.lemon`) that is already
there is never written over.

`lemonstudio --make-library` makes it without opening a window. `OPENSTUDIO_USER_DIR` sets another user data folder.

## Where the sounds come from

Every sound is computed by the code in [`os-library`](../crates/os-library). There are no recordings, no samples from
other products and no downloaded material, so this repository holds no audio files. The same code gives the same
sounds on every machine.

| Part | Made by | Licence of the result |
|---|---|---|
| Drum sounds and effects | `os-library/src/drums.rs` | CC0 1.0 |
| Loops | `os-library/src/loops.rs` | CC0 1.0 |
| Instruments | `os-library/src/instruments.rs` | CC0 1.0 |
| Drum kits, demo projects, templates | `os-session/src/library.rs`, `library/songs.rs` | CC0 1.0 |
| Kumquat, Smith and Lemon Sampler presets | `os-session/examples/factory_presets.txt` | CC0 1.0 |

The code itself is under the GPL like the rest of the program. `Read me.txt` in the library says the same to the user
and lists every sound.

## Adding to it

- **A drum sound**: a row in `SHOTS` (`drums.rs`) with its recipe. A **loop**: a row in `LOOPS` (`loops.rs`).
  An **instrument**: a row in `INSTRUMENTS` (`instruments.rs`). `cargo run -p os-library --release --example dump -- DIR` writes the
  sounds to the folder `DIR` to listen to.
- **A preset**: a line in `factory_presets.txt`, then `cargo run --release -p os-session --example factory_presets`.
  It plays each preset, matches the levels and writes the `.ospreset` files; `--check` only prints the levels.
- **A demo or a template**: `library/songs.rs`.

Raise `VERSION` in `os-library/src/lib.rs` after a change, so that existing installs get it. Names must not use the names of
other products or of artists, and nothing may be added that was sampled or converted from another product's library.

`cargo test -p os-library` checks that every sound is audible, free of clipping, in tune and the same each time;
`cargo test -p os-session --lib library` makes the whole library and opens every project in it.
