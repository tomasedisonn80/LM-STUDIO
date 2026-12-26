# Note tools

Seven tools that change notes on their way to an instrument. They do what FL Studio's VFX plugins do in Patcher. Put one in a Lemon Container on a channel and wire its note output to an instrument.

| Lemon Studio | Works like | Outputs | Not here |
| --- | --- | --- | --- |
| Lemon Color Mapper | VFX Color Mapper | 16 | |
| Lemon Note Envelope | VFX Envelope | 1 | |
| Lemon Key Mapper | VFX Key Mapper | 1 | |
| Lemon Keyboard Splitter | VFX Keyboard Splitter | 16 | Manual mapping |
| Lemon Level Scaler | VFX Level Scaler | 1 | |
| Lemon Note Script | VFX Script | 16 | Control surfaces, text fields, links from output controllers |
| Lemon Note Sequencer | VFX Sequencer | 1 | FL's pattern presets |

FL Studio has not published how these plugins save their settings, so an FL project's own ones are not opened. Everything here follows the public manual. Where it gives no numbers they are Lemon Studio's own, and nothing was compared with FL Studio.

## What a note carries

A note goes from tool to tool with its color, velocity, fine pitch, pan, mod X and mod Y. The pitch and pan reach any CLAP instrument that takes note expressions. Mod X and mod Y reach the instruments that have settings for them, such as Kumquat and Lemon Trio. A velocity that changes while the note sounds goes out as its volume expression, and an instrument without that keeps the velocity it started with. The pitch wheel and MIDI controllers pass every tool unchanged and leave a tool with 16 outputs by the first one.

## Color Mapper

The left fields say which output each color goes to, the right ones which color it has there. Both can be automated.

## Note Envelope

Each of the 16 articulators takes the notes of one color (or any) between two keys. For each of velocity, pitch, pan, mod X and mod Y it has a base, an envelope and an LFO, both drawn with the mouse. The envelope runs once over its length and keeps its last value. The LFO starts with the note. Pitch moves up to 48 semitones. When several articulators take a note, they add up.

## Key Mapper

The rows are the keys that come in, the columns the keys that play. Click to add or remove a key, right-click to play only that one. The buttons fill in scales, and Triads puts a chord on each key. Offset moves what comes out. Slide goes from the key played to the one heard in steps of 5 ms.

## Keyboard Splitter

Draw how loud each key and each velocity plays in a zone. Overlapping curves fade zones into each other. To split the keyboard quickly, type the keys where the next zones start in the Splits field, such as `C4 C5`. With Random on, the curves say how often a note plays instead of how loud. With Absolute velocity on, the velocity curve replaces the velocity played.

## Level Scaler

Each page has a curve from what comes in to what goes out. Tension bends it on both sides of the center, multiply and offset change the result, and humanize adds a random amount.

## Note Sequencer

Hold a chord and the pattern plays its notes, N1 being the lowest. Under the pattern are the arpeggiator's settings, what it takes in, the scale and what goes out.

- Clicking the upper half of a gate or type steps it up, the lower half down.
- A rest makes the step before it longer. A tie starts while the step before it still sounds, so a mono instrument plays legato or slides.
- With the song playing, steps follow the song's grid. A chord played a little late still gets its first step.
- "2 notes on/thru" and "3 notes on/thru" pass notes on until enough are held.

## Note Script

Scripts are written in Python with the `flvfx` module of FL Studio's public API reference, so many VFX Script scripts work as they are. Write or open a script on the Script page, then press Compile. This runs it once with a test note, so errors of its first note show on the Log page too. The last script that compiled goes on playing until then.

- The first 32 controls a script adds show as dials and can be automated as Input 1 to 32.
- `vfx.context.PPQ` is 96. `Voice.output` chooses one of the 16 outputs.
- Output controllers go to the next instrument as MIDI controllers 20 to 31. They cannot be linked to other settings yet.
- A script runs in its own thread. A block waits for it for half its length. If the script is slower, its notes come late, and ticks are left out. When a file is exported nothing is left out.
- Scripts cannot reach files, other programs or the network.
