# Synthesizers that play FL Studio's

These nine instruments do what the FL Studio instrument beside them does, with Lemon Studio's own names, look and
presets. A channel of an FL Studio project that holds one of them opens as the Lemon instrument.

| Instrument | Plays | What it is |
|---|---|---|
| Lemon Prism | Harmor | Two additive parts of up to 512 partials: timbres, blur, prism, harmonizer, unison, two filters, pluck, phaser, drawn envelopes and shapes, and the partials of an audio file or a picture |
| Lemon String | Sakura | Two modelled strings struck, plucked or bowed, with a body of eight resonances |
| Lemon Saw | Sawer | A vintage saw with sync, sub oscillator, unison, arpeggiator and four effects |
| Lemon Matrix | Toxic Biohazard | Six operators that modulate each other, a filter, a 64-step sequencer and two effects |
| Lemon Morph | Morphine | Four additive generators mixed by a moving path, with drawn partials, breakpoints and key zones |
| Lemon Duo | PoiZone | Two oscillators, unison, arpeggiator, trance gate, delay and chorus |
| Lemon Drumhead | Drumaxx | Sixteen modelled drums, each with 16 patterns and its choice of 11 outputs |
| Lemon Acid | Transistor Bass | A bass line machine with accents, slides, sequence, 128 programs, distortion, delay and reverb |
| Lemon Six | Kepler | A six-voice analog polysynth with a chorus |

## What loads from an FL Studio project

**Lemon Six** loads Kepler's settings and saves them back. The order of the settings is public; what each number means
on its knob is Lemon Studio's reading of the manual.

How FL Studio stores the settings of the other eight is not public. Their channels open with a sound that suits the
preset's name when the file holds one, such as a bass or a pad, and with the instrument's first sound otherwise. **They
will not sound like the original until you set them by hand.** The original settings stay in the project and are
written back when you save it as an FL Studio project.

## Sequences and files

Five of the instruments have a line of text at the bottom of the window. Click it to edit it.

- **Lemon Acid**: up to 16 steps, such as `C3 C3! - G2~`. `!` accents a step, `~` slides into the next one and `-`
  rests. Turn on **SEQ**, and hold a key to play it.
- **Lemon Matrix**: up to 64 steps that play the chord you hold.
- **Lemon Drumhead**: pads and their sixteenths, such as `1:x---x--- 2:----X---`. `x` plays, `X` plays loud, `o` plays
  soft and `-` rests. One key plays the sequence, C7 (84) at first; the pads start at C3 (36).
- **Lemon Prism** and **Lemon Morph**: the path of an audio file. Turn on **FILE** in a part of Lemon Prism, or choose the
  **File** spectrum in Lemon Morph, to play its partials at any pitch and speed. A project keeps the path, not the sound.

## Drawing and programs

- **Lemon Matrix**, page **CUSTOM WAVES**: a file for each oscillator. Set the oscillator's wave to **Custom**; the whole
  file is one cycle.
- **Lemon Acid**, page **PROGRAMS**: 128 programs, one for each key. A program is a patch, a sequence and a transpose;
  there are 128 patches and 128 sequences to share. **WRITE ALL** stores the knobs and the line of steps, **READ ALL**
  brings them back. With **SEQ** and **AUTO FOLLOW** on, the key you hold chooses the program.
- **Lemon Drumhead**, page **MASTER**: click the grid to set steps, right-click for their loudness. **PATTERN** on a
  pad's page chooses which of its 16 patterns is shown and played. In the line of text `1.2@60:x---` is pad 1's pattern
  2, and holding key 60 plays it alone. **OUTPUT** sends a pad to one of ten outputs beside the main one.
- **Lemon Morph**, page **DRAWN**: set a generator's spectrum to **Drawn**. The strip on top holds its key zones, the
  one below the breakpoints over time, and the large one the levels, detuning and panning of 128 partials. Right-click
  adds and removes zones and breakpoints.
- **Lemon Prism**, page **DRAWN & PICTURE**: a curve for each of 19 controls of each part, over time, the LFO, velocity,
  key, mod wheel or chance, and 11 shapes over the partials. Right-click adds and removes points; drag a line to bend
  it. The timbres, filters, resonances and phaser play their drawn shape when set to **Custom** or **Drawn**. A PNG,
  JPEG or BMP plays as sound: time runs across it, partials go up, and light is loud.

- **Lemon Prism**, page **PLAY & ORDER**: strum chords up, down, in turns or at random; notes of colour 13 are left out.
  Modulation X, Y and Z move what you route them to, and a note's own modulation X and Y are added to them. Click a unit
  or an effect in the lists to move it down, right-click to move it up. A file can be a timbre set to **Custom**. **LINE
  TYPE** on the drawing page goes through ten kinds of line: curves, sines, hold, stairs, pulse, wave and triangle.
- **Lemon Morph**: **Velocity** on the **DRAWN** page draws how much each partial answers to velocity, and **Window** how
  much of it is left, for the whole zone. **COPY TO ALL** gives every breakpoint what is shown of the chosen one. The tools **Narrow** to **Widest** lift the partials around the one you
  draw. Page **MORPH** takes a sample in place of the noise.
- **Lemon Acid**: with **SEQ** on, notes of colour 13 (MIDI channel 13) move the sequence up or down from C5.

## What is missing

Lemon Prism has no unit order inside its filter, pluck and phaser, which give the same sound in any order. Files dropped
on its window go to the sound file or the picture; click a timbre's field to choose its file.

## Where this comes from

The controls and signal paths follow Image-Line's public manual. The order of Kepler's settings comes from the
open-source reader [DawVert](https://github.com/SatyrDiamond/DawVert). Where the manual gives no number (the curve behind
a knob, a filter's scale), Lemon Studio uses its own. None of the instruments has been compared with FL Studio's own
sound. The presets are Lemon Studio's; `crates/os-session/examples/deep_presets.txt` lists them.
