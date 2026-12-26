# Measuring the match with FL Studio

`tools/parity` answers "does Lemon Studio do what FL Studio does?" with numbers, from two kinds of evidence that its
report never mixes:

| Evidence | A pass means | Needs |
|---|---|---|
| **Reference exports.** A project exported by FL Studio, exported again by Lemon Studio, and the two compared | It is proven to sound the same, for that project | Exports made with FL Studio |
| **Documentation.** One statement of Image-Line's public manual, measured in Lemon Studio | It agrees with a description. Nobody has compared the sound | Nothing |

Among the documented checks, "behaves" ran the feature and measured it. "Exists" only found that a plugin, format or
function is there.

```bash
cargo run -p parity
```

This writes `target/parity/report.md`, with a line for every area and every check, and leaves the project files it
rendered beside it. `cargo test -p parity` runs the same and fails when something got worse.

## Known gaps

`tools/parity/data/known-gaps.txt` lists the checks that fail today and what was measured. A failing check outside that
list fails the build. When you close a gap the test says so and still passes. Shorten the list then:

```bash
cargo run -p parity -- --update-gaps
```

Read the change before you commit it: the command also adds checks that fail now and did not before.

Three gaps are disputed rather than simply missing. The code does something else on purpose and cites a specification
that is not in this repository, while the public manual says otherwise. Only a reference export can settle them, so do
not change the behaviour on the manual's word alone:

- `sequencer.eighth-meter`: the code makes the tempo count the bar's beats, so in 6/8 an eighth lasts a whole beat. The
  manual describes a speed that the time signature does not change.
- `sampler.declick-generic-in` and `sampler.declick-smooth-in`: the manual describes a fade in. Lemon Sampler applies
  one only to a voice that ends while the fade would still be running.

Two areas list what only somebody running a service can give, so that it is not mistaken for done: `cloud.*` (online
storage, a sound catalogue, a language model, distribution to streaming services) and `platform.signed`. Each says what
it needs. The `platform.*` checks read what the release workflow builds. They don't show that it was tried there.

## Adding a check

Checks are in `tools/parity/src/checks`. Each needs the page of the manual that says what FL Studio does. Behaviour
without a public source is not a documented check: it needs a reference export. The clean-room rule in the
[README](../README.md#community-and-contributing) applies.

An instrument or effect is easiest to measure by itself: `tools/parity/src/player.rs` holds it, sets its controls by
name, and plays notes or sound through it at 120 BPM without a project. `checks/instruments.rs` and
`checks/newer_effects.rs` are full of examples.

What a window does is measured by using it: `tools/parity/src/desk.rs` opens a project in the app without showing it,
presses keys, clicks, drags and picks menu entries, and the check looks at what changed. `checks/windows/` has a file
for each window, and one for the transport, recording and the keys that work everywhere.

To run only some checks, give the start of their names:

```bash
cargo run -p parity -- --only transport.
```

A new plugin with a counterpart in FL Studio passes its "exists" check once `project_plugins::has_recreation` knows the
name that project files store. Its sound still needs behaviour checks and references.

## Making reference exports

This is the only way to prove a match, and it needs somebody with FL Studio.

1. Run `cargo run -p parity`. `target/parity` now holds one small project per behaviour check (`*.flp`) and the samples
   they play. Any other project works too.
2. Open each project in FL Studio. Where it cannot find a sample, point it to `target/parity/samples`.
3. Export it with `File > Export > Wave file`: 32-bit float, tail "Leave remainder", dithering off, everything else as it
   is. Save it beside the project under the project's own name: `sequencer.beat.flp` and `sequencer.beat.wav`.
4. Compare:

```bash
cargo run -p parity -- --references path/to/folder
```

Setting `OPENSTUDIO_FL_REFERENCES` to the folder does the same, also for `cargo test -p parity`. Project files and audio
are never committed to this repository.

The comparison reports, for each project, how far the two cancel out when one is subtracted from the other ("null"),
the same after taking out a difference in level or delay, that level and delay, and how far apart the spectra are. A text
file `<name>.parity` beside the pair sets what it needs to pass:

| Word | Needs |
|---|---|
| `exact` | A null of -90 dB or better |
| `null` | A null of -60 dB or better (used when there is no file) |
| `spectrum` | Third-octave bands within 1 dB on average and the level within 0.5 dB. For sounds with a random part, which never null |

## Automatic checks

`.github/workflows/ci.yml` builds and tests every push to `main` and `codex-dex` and every pull request, on Windows and
Linux, and `.github/workflows/macos.yml` tests the same on an Intel Mac. Apple silicon is tested when CI is started by hand.
`.github/workflows/parity.yml` runs the parity checks on their own, which is quicker, and puts the
report on the run's page. The hosted machines have no reference exports, so they check the documented part only.

## Under load

`cargo run -p parity -- --load` puts every built-in instrument and effect in one project, saves it, opens it again and
plays it as playing live does. It says what was lost, whether the sound broke and how much of the time the plugins take.
`--load 0` has the plugins as they come, `--load 5,6` turns every setting to a random place, another one for each number.
How long things take depends on the computer, so it does not run by itself.

## Presets and demos

`cargo run -p parity -- --presets` plays all 702 factory presets (an instrument's with a note, an effect's with a short
piece of music), the demo projects and the templates, and lists for each its loudness, its peak, what is left ten seconds
later, how far off the key it is and which presets sound the same. The checks `presets.*` hold them to limits: heard,
about equally loud, under full scale, silent after the note, in tune, no copies. This is not taken from FL Studio's manual.
What is off on purpose is listed with its reason in `tools/parity/src/checks/presets.rs`. Nobody has judged them by ear.

Lemon Trio's **Level** is Lemon Studio's own: FL's 3x Osc has no output level, and its presets differ by up to 40 dB
without one. A project's 3x Osc state holds it after FL's own fields, and only when it is not 0 dB.

`cargo run -p parity -- --preset-map` places the instruments' presets for VIEW > Preset map, those that sound alike near
each other, and writes `crates/os-app/src/preset_map.txt`. Run it after adding, renaming or removing an instrument preset:
a test in os-app fails until every preset has a place.

`cargo run -p parity -- --live` plays the first seconds of the demos through the app's own playback on a simulated sound
device and compares them with their exported files; `--live a.lemon,b.flp` does it with other projects. They have to be the
same samples (what differs is under -60 dB). Only Smith differs on purpose: played live, the later notes of a big chord start
a few milliseconds after the first, so that playback does not break up, and an export starts them together at the top
quality; songs with it have to have the same spectrum and level. The check `presets.songs-live` keeps this.

## Random editing

`crates/os-app/src/equiv.rs` uses the app as a person at random would: clicks, drags, the wheel and keys on whatever the
window shows. After some hundreds of these it undoes everything and expects the project as it was opened, redoes
everything and expects it as it was, and saves and opens it, both as edited and as undone. What may differ, with the reason, is in
`equiv_accepted.txt` beside it. GitHub does two runs with every demo and template on each push; more of them:

```text
OS_EQUIV_DIR=/tmp/equiv OS_EQUIV_CORPUS=/tmp/equiv-corpus OS_EQUIV_SEED_FROM=100 OS_EQUIV_SEEDS=120 \
  cargo test -p os-app --lib -- equiv::equiv_random --exact --ignored --nocapture
```

A run that finds something is named with its project and number (seed); `equiv_shrink` and `equiv_show` in the same file
cut it down to the steps that matter.

## A heavy song

`cargo run -p parity -- --song` makes a song as people make them: drums, twelve synths with factory presets and eight
audio clips on 26 mixer tracks, with effects, a reverb and a delay to send to, a mastering chain and automation. It
plays through the app's own playback on a simulated sound device, at buffers of 64 to 1024 samples, first on one thread
and then with the mixing threads, and tells the dropouts, the load and what each thread did. `--edit 1200` plays it for
that many seconds while it adds notes, turns faders, moves clips, adds and removes effects, jumps, undoes and saves, and
tells the memory in use every half minute. Let nothing else run meanwhile: every other program can cause dropouts.
