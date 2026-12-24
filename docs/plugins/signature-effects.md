# Signature effects that open FL Studio's

These effects play the slots of an FL Studio project that hold the effect beside them. They load its settings, and a
project keeps the slot under FL Studio's name with the changes made here. A slot you do not change is saved byte for
byte as it came.

| Effect | Opens | What to know |
|---|---|---|
| Lemon Time Bender | Gross Beat | 36 time and 36 volume envelopes, edited with the mouse. A project's own envelopes are loaded. |
| Lemon Vocal Tuner | Pitcher | Pitch correction, and up to four voices from notes. |
| Lemon Vintage Chorus | Vintage Chorus | |
| Lemon Super Chorus | Hyper Chorus | |
| Lemon Distortion Rack | Distructor | Four places for a distortion, filter, chorus or cabinet. The cabinets are 10 of Lemon Studio's own, which FL Studio's 59 numbers go round. |
| Lemon Performance FX | Effector | Twelve effects on one X/Y pad. |
| Lemon Relooper | Transporter | Its sidechain input is loaded. |
| Lemon Grand Reverb | LuxeVerb | Its sidechain input is loaded. |
| Lemon Guitar Rack | Hardcore | Five pedals, an equalizer and a cabinet. The cabinets are Lemon Studio's own. |

## How close they are

None of them has been compared with FL Studio, and they do not sound the same as the originals. The controls and what
they do follow Image-Line's public manual. Where the manual gives no number, Lemon Studio uses its own. Among those are:

- the curves of the distortions, and every speaker cabinet
- the ranges of the guitar pedals' and the X/Y pad's controls
- the list of loop ratios in Lemon Relooper
- how far one step of a synced delay goes, and how strongly the envelope acts, in Lemon Grand Reverb
- how fast each correction speed is, and the six lowest pitches, in Lemon Vocal Tuner

Where each setting is in a project file comes from the open-source project converter Gridline (GPL-3.0). Only its
description of the file was used, not its sound code. No FL Studio project with these effects was available to check it.

## Playing Lemon Vocal Tuner from notes

1. Add a Lemon MIDI Out channel and set its port.
2. In Lemon Vocal Tuner turn on **MIDI** and set **Port** to the same number.
3. Play notes in the Lemon MIDI Out channel. The voice goes to the note in the octave that was sung.
4. Turn on **Octaves** to go to the octave played as well, or **Harmonize** to play up to four voices at once.

It adds a delay of two periods of **Lowest pitch**, which the mixer compensates. Choose the highest one that fits the
voice.

## What is missing

- Lemon Time Bender's slots can be chosen by notes in other hosts, but not yet in Lemon Studio's mixer. Automate
  **Time slot** and **Volume slot** instead.
- Loading an audio file as an envelope in Lemon Time Bender.
