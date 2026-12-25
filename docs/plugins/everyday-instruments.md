# Everyday instruments that open FL Studio's

These instruments play the channels of an FL Studio project that hold the plugin beside them. All of them can also be
added from the channel rack's plugin picker.

| Instrument | Opens | Settings from FL projects |
|---|---|---|
| Lemon Kick | Fruit Kick | Read and written back |
| Lemon Bass | BooBass | Read and written back |
| Lemon Keys | FL Keys | Read and written back, the choice of piano, Rhodes or organ included |
| Lemon Analog | SimSynth | Read and written back, but for ring modulation, whose place in the file isn't known |
| Lemon Mini | MiniSynth | Not read: plays its own starting sound |
| Lemon Groove | GMS | Not read: plays its own starting sound |
| Lemon Harmonics | Harmless | Not read: plays its own starting sound. The first hundred settings have the numbers of Harmless' automatable controls |
| Lemon Drum Synth | DrumSynth Live | Not read: plays its own kit of sixteen drums, repeated along the keyboard |
| Lemon Zones | DirectWave, DirectWave Player | Not read, but the recordings the channel names are played where they are on this computer |
| Lemon Flow | FLEX | Not read: picks one of its own forty sounds by the names in the channel's data |
| Lemon Chop | Slicex | The loop and its slice markers are read; the other settings are not |

## What to expect

- **The sounds are Lemon Studio's own.** They are computed, not sampled, and nothing of FL Studio's is included. None of
  them has been compared with FL Studio's own sound.
- **Settings that are read and written back** keep the file's channel under FL Studio's name. Bytes the instrument does
  not know stay as they were.
- **Settings that are not read** have no public description of how FL Studio saves them. The notes play, with the
  instrument's own starting sound, and the bytes from the file are kept: saved without a change to its settings, the
  channel goes back to FL Studio as it came. Changed settings are added after those bytes, where only Lemon Studio reads
  them; whether FL Studio passes over them is not tested.

- **Not here yet:** Harmless' custom timbres and the effect of a note's release velocity; DrumSynth Live's samples, its
  120 separate patches (sixteen drums repeat along the keyboard), its morphing between drums and its sends.

## Lemon Zones and DirectWave

Lemon Zones plays a folder of recordings, an SFZ file, a SoundFont or one audio file: click the field at the bottom of
its editor, or drop a file on it.

- **DirectWave programs (`.dwp`)** can't be read themselves: their layout is not public. Their recordings can, when they
  lie in the folder with the program's name beside it, as DirectWave saves them.
- **File names** can carry the rules DirectWave's manual gives, such as `strings_C4+KA3-F#4+V64-95+TG1+TY1.wav`: the key
  it was recorded at, the keys and velocities it plays, and its trigger group. C5 is middle C, as in FL Studio.
  Recordings without a key lie side by side from key 36, like a drum kit.
- **When nothing is found**, an instrument of the starter library with a like name plays instead (a piano for a program
  called "Grand Piano").
- **SFZ files** give their recordings, ranges, tuning, levels, loops and round robins. Their filters, envelopes,
  controllers and macros are not read.
- **Not here yet:** settings for each zone, time stretching, sixteen programs at once, and recordings bundled in the
  project itself.

## Lemon Flow and FLEX

Lemon Flow has forty finished sounds, eight macros that work on all of them (tone, motion, spread, body, punch, grit,
space and air), and an edit page with FLEX's panels: pitch, filter, envelopes, master filter, delay, reverb and limiter.

FLEX's packs are Image-Line's and can't be read, so a FLEX channel does not sound as it did. If its data names a preset
such as "Deep Reese", a sound of that kind plays; otherwise the piano does. The macros
are not the ones the FLEX preset had. There is no pack store, no search and no arpeggiator.

## Lemon Chop and Slicex

Lemon Chop cuts a loop into slices, one to a key from C5 up, and moves their level, filter, speed, pan and start with an
envelope, an LFO, velocity, chance and two modulation knobs. Slices come from the file's own markers, from the beats
found in it, or from equal parts.

- **A Slicex channel** plays the loop Slicex keeps in the project, or the file it names where that is on this computer.
  The file's markers are its slices; without markers Lemon Chop finds the beats. This follows the public description of
  the start of Slicex's data and has not been tried on a project saved by FL Studio.
- **When the loop is nowhere to be found**, the channel stays silent and is listed as missing. **Recover Slicex...** in
  that message still copies its notes to Lemon Slicer with a loop you choose.
- **Not read:** Slicex's master knobs (their place is known, their scale is not), its articulators and curves, and the
  keys given to slices.
- **Not here yet:** the second deck and its layers and crossfades, settings for each slice, drawn envelopes, time
  stretching, and sending the slices to the piano roll (Lemon Slicer does that).

## Where this comes from

The controls follow Image-Line's public manual. The order of the settings in a project file comes from the open-source
readers [DawVert](https://github.com/SatyrDiamond/DawVert) and [PyFLP](https://github.com/demberto/PyFLP). Where neither
gives a number (the length behind a knob, a filter's range), Lemon Studio uses its own, and the source of each instrument
in `plugins/lemon-instruments/src` says so.

## Adding an instrument

An instrument is a table of settings (`def::Def`), a page that lays them out in cards (`def::Page`) and a sound
(`voices::Sound`). The `instrument!` macro makes a plugin of them, and a line in `ALL` adds it to the app: the picker,
project import and saving go through that list. `cargo test -p lemon-instruments` checks each one: its levels, that its
notes end, that every setting stays finite at both ends, and that a file's state comes back unchanged.
`LEMON_PICTURES=1` makes that test write the editors to `target/instruments`.
