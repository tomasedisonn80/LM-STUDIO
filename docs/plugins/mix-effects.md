# Mix effects that open FL Studio's

These effects play the slots of an FL Studio project that hold the effect beside them. They load its settings, and a
project keeps the slot under FL Studio's name with the changes made here.

| Effect | Opens | What to know |
|---|---|---|
| Lemon Compressor | Fruity Compressor | Its sidechain switch is not read from FL projects. |
| Lemon Tempo Delay | Fruity Delay 2 | |
| Lemon Send | Fruity Send | Sends only to a track that its own track is linked to. |
| Lemon Wave Shaper | Fruity WaveShaper | Oversampling is not read from or written to FL projects. |
| Lemon Overdrive | Fruity Blood Overdrive | |
| Lemon Auto Pan | Fruity PanOMatic | The order of the LFO's targets and its speed scale are inferred. |
| Lemon Multiband Compressor | Fruity Multiband Compressor | The linear-phase filters add 2047 samples of delay, which the mixer compensates. |
| Lemon Seven-Band EQ | Fruity Parametric EQ | |
| Lemon Sweetener | Soundgoodizer | The four settings are Lemon Studio's own and sound different from FL Studio's. |

## Effects without FL Studio's settings

These do what the FL Studio effect beside them does, but how FL Studio stores its settings is not public. A slot of an
FL Studio project that holds one of them passes the sound through unchanged and is saved as it came. Add the Lemon
effect in its place and set it by hand.

| Effect | Like | What is missing |
|---|---|---|
| Lemon Squeeze | Fruity Squeeze | |
| Lemon Convolver | Fruity Convolver | Nothing we know of. |
| Lemon Morph EQ | EQUO | |

## Where this comes from

The controls, ranges and signal paths follow Image-Line's public manual. The order of the settings in a project file
comes from the open-source readers [DawVert](https://github.com/SatyrDiamond/DawVert) and
[PyFLP](https://github.com/demberto/PyFLP). Where neither gives a number (the curve behind a knob, a filter's scale,
the shape of the compressor's release), Lemon Studio uses its own, and the source of each effect in
`crates/os-engine/src/effects` says so. None of them has been compared with FL Studio's own sound.

## Drawing Lemon Wave Shaper's curve

Drag a point to move it, or drag a line between two points to bend it. Right-click an empty place to add a point and a
point to delete it. In **Unipolar** the graph shapes both halves of the wave alike, from silence at the left to full
scale at the right. In **Bipolar** silence is in the middle.

## Sending with Lemon Send

1. In the Mixer, link Lemon Send's track to the target track. Turn the link's level down to hear only the send.
2. Set **Send to** to the target track's number.
3. Turn up **Dry** to hear the sound on its own track as well.

## Impulses in Lemon Convolver

Click the field under **Source** to open an audio file, or right-click it to type a path. In
Windows and macOS you can also drop a file on the window. **Room**, **Hall** and **Plate** are made by Lemon Studio. A
project keeps the file's path, not its sound. Impulses are cut after 20 seconds.

To record an impulse of other effects:

1. Put a Lemon Convolver before them and another after them. Turn **Wet** down and **Dry** up on the first.
2. Press **Record** on the one after them. It waits for a sound.
3. Press **Trigger** on the first, which sends a single click through the effects.

The recording ends by itself after half a second of silence, or after 20 seconds. Press **Record** again to end it sooner. It becomes
the impulse, and is saved as a WAV file in `Recorded/Impulses` in Lemon Studio's user folder. Any other sound that comes in is recorded
the same way, such as a sweep or a clap.

**Impulse editor** shows the impulse's waveform. The edits belong to the project, and the audio file stays as it is.

- Drag the flags at the ends to choose the part that plays, or click **Trim** to leave out the silence at both ends.
- Choose the volume, pan or stereo separation envelope. Right-click to add or remove a point, drag a point to move it,
  and drag a line between two points to bend it.
- **Fade in** and **Fade out** draw the envelope's ends for you. **Reset** clears the envelope, and a second click clears
  every edit.
- Turn the wheel to zoom.

**EQ only** turns the drawn curve into a linear-phase equalizer. It adds 2048 samples of delay, which the mixer
compensates. Turn **Dry** down to 0% to hear the equalizer alone.

## Morphing in Lemon Morph EQ

1. Choose bank **1**, and draw a curve. Do the same in bank **8**.
2. Click **Interpolate 1 to 8** to fill the banks between them, or draw those too.
3. Turn or automate **Morph**. The thin line shows what plays.

To level a sound, hold **Analyze** while the song plays and let go. The bank shown becomes the opposite of what was heard,
and a negative **Mix** turns it over. How strongly FL Studio's Analyze corrects isn't public, so the amount is our guess.

Click the switch above a band to turn the band off, click again to lock it, and once more to turn it back on. A locked
band keeps its level when you draw, reset, randomize or analyze.

The **Master** bank is applied on top and does not morph. **Send** draws how much of each band goes to the effect's
second output.
