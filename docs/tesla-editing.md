# Timing, tuning and remixing in Tesla

Select a range in the waveform before opening a tool. With no selection, the tool uses the whole sample.

## Warp markers

Open **Tools → Time → Warp markers** and click the source waveform to pin a frame. Drag its destination marker to move the sound earlier or later. Right-click a destination marker to remove it. The selection edges stay fixed, and each interval stretches at its own rate while preserving pitch. Cues, loop positions, the first downbeat and envelope points follow the warp.

**Preview** plays the edited range. **Apply** bakes it into the sample as one Undo step. The saved plugin state contains the edited audio and mapped metadata. The open editor's draft pins are temporary.

**Mark hits** puts a marker at every hit and **Mark beats** at every beat of the detected tempo. **Quantize** then moves the markers toward the quarter-beat grid. The button beside it chooses the groove of that grid: straight, four amounts of swing, or one that **Keep groove** took from a sample's markers. Kept grooves are files named after their sample in the `Grooves` folder of Lemon Studio's user folder, where they can be renamed, deleted and shared. The piano roll's Quantize opens the same files, and Tesla offers the piano roll's grooves put there.

## Tune notes

Open **Tools → Time → Tune notes** on a monophonic recording. The editor shows regions of held pitch measured with YIN. Regular vibrato stays within a single region, so one drag can shift the whole held note. Drag a region up or down to choose a target note (hold Alt for any pitch between), or choose **Snap all** to target the nearest notes of the key and scale beside it. Drag a region sideways to move it in time, or its ends to change its length: the sound around it gives way. Shift+click cuts a region in two and **Join next** joins two. Right-click an individual region to reset it. The curve shows the pitch as it will sound.

The controls under the notes set the chosen note, or every note when none is chosen (click the background): fine tune or center, how much of the sung pitch variation stays, glides from and to the neighbouring notes, formant, volume, and added vibrato with its speed and its depth at the start and end. Drag a control, with Shift for fine steps, or right-click it to reset it. **Undo** or Ctrl+Z takes back the last change in the panel. The wheel zooms around the pointer, and with Shift it scrolls. **To piano roll** puts the notes as edited in the selected channel's piano roll, at the project's tempo.

**Preview** auditions your changes. **Apply** renders the edited regions with formant preservation and keeps the original sample length. Sections that are neither edited nor moved keep their original samples. With Variation at 100% the recorded movements within a note remain audible.

## Separate sources

Open **Tools → Spectral → Separate sources**. Tesla estimates four aligned layers called Voice estimate, Bass, Percussion and Other. **Preview** plays the selected layer. **Use selected** replaces the selected range with that layer, with one Undo step. **Export all** opens a save dialog for the set name and location. Tesla creates a new folder and writes four 32-bit floating-point WAV files with identical sample rates and frame counts. When hosted in Lemon Studio, **To Playlist** exports the same set and places all four clips at the current song position. A single Undo removes the clips, and the exported WAVs remain available.

The separator uses time-frequency median filters, a low-frequency harmonic mask, and a pitch-tracked spatial mask favoring a centered lead. Other holds the remaining signal, so the four WAVs reconstruct the input when played together at unity gain. Instruments sharing a pitch and stereo position can bleed between layers. The voice estimate is most useful when a single lead is centered and the accompaniment occupies distinct pitches or stereo positions.

The harmonic/percussive split follows Derry FitzGerald's *Harmonic/Percussive Separation using Median Filtering*, DAFx-10.
