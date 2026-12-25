# Drums, samples, pictures and speech: more instruments that play FL Studio's

These instruments do what the FL Studio plugin beside them does, with Lemon Studio's own names, look and sound. A channel
of an FL Studio project that holds one of them opens as the Lemon instrument.

| Instrument | Plays | What it is |
|---|---|---|
| Lemon FM | Fruity DX10 | One sine with two modulators |
| Lemon Pluck | Plucked! | A plucked string |
| Lemon Bass Drum | BassDrum | A kick from two falling sines, a click, a sub-bass and a sample |
| Lemon Drumpad | Drumpad | One modelled drum, tuned over the keys |
| Lemon Grains | Fruity Granulizer | A sample in overlapping grains, so pitch and time move apart |
| Lemon Loop Cutter | Fruity Slicer 2 | A loop in slices, one to a key, with a filter, an envelope and a pitch for each |
| Lemon Traveler | Wave Traveller | Keys that move over a sample as a hand moves a record |
| Lemon Image Synth | BeepMap | A picture played from left to right |
| Lemon Speech | Speech Synthesizer | A text spoken or sung on the keys |
| Lemon Roulette | Autogun | A number from 1 to 4,294,967,296 is a sound |
| Lemon Twelve | Kepler Exo | A two-oscillator polysynth with sync, cross modulation, eight free modulations and effects |

## What loads from an FL Studio project

| Instrument | Settings | Sample |
|---|---|---|
| Lemon FM, Lemon Pluck | Read and written back | None |
| Lemon Grains | Read and written back; what each number means in milliseconds is a guess | The channel's |
| Lemon Loop Cutter, Lemon Traveler | Not read | The one the settings name, or the channel's |
| Lemon Bass Drum | Not read | The one the settings name |
| Lemon Image Synth | Not read. The picture is inside the project in a form that isn't public: choose it again | None |
| Lemon Drumpad, Lemon Roulette, Lemon Twelve | Not read | None |

How FL Studio stores the settings marked "not read" isn't public. Those channels open with the instrument's first sound,
and **they won't sound like the original until you set them by hand**. The original settings stay in the project and are
written back when you save it as an FL Studio project.

FL Studio's Speech Synthesizer isn't a channel plugin: it turns a text into a sample. Such a sample opens as any other
does, and Lemon Speech is there for new texts.

## Files, texts and numbers

Click the line at the bottom of the window to change it, or drop a file on the window.

- **Lemon Grains, Lemon Loop Cutter, Lemon Traveler and Lemon Bass Drum** take an audio file. Until you choose one, each
  plays a sound of its own.
- **Lemon Image Synth** takes a PNG, JPEG or BMP picture. Red is the left side, green the right one, and a row's height is
  its pitch.
- **Lemon Speech** takes English text. `up(1)` says a word a semitone higher, `down(-2)` two lower, and `this_way`
  joins words. Set **Keys** to **A word each** to play the words from C5 (60) up.
- **Lemon Roulette** takes a number, or press **Prev**, **Next** or **Random**.

A project keeps the path of a file, not the file. The exception is **Lemon Image Synth**: the project keeps the picture
itself, unless it is very large.

## Lemon Traveler's patches

Every key has a patch of its own. Click a key on the small keyboard to hear and edit it; a dot marks the keys you have changed.

- **The curve** is where the hand is in the sample, from the start of the phrase to its end. Click to add a point and drag
  it. Right-click a point to delete it, or the curve between two points to change its kind: half cosine, line, Bezier,
  Bezier with locked handles, tension, quarter sine or quarter cosine. Set **Volume** under **Edit** to draw how loud the
  phrase is instead.
- **The bar under the curve** mutes parts of the phrase: drag to mute, right-drag to hear them again.
- **Start** and **End** choose the part of the sample. Right-click a slider to reset it.
- **Tempo** makes the phrase last a number of steps. Without it the phrase plays at a speed beside the sample's own.
- **Files** saves the key's patch as a file, and lists the saved ones to give to a key. They lie in **Presets/Traveler
  patches** in Lemon Studio's user folder, so you can rename them or pass them on.
- **Preset** steps through the twelve patches Lemon Studio comes with. **Copy** and **Paste** move a patch to another key,
  and **100 %** and **50 %** stretch the curve to its whole height or half of it.

## Lemon Image Synth's picture

The window shows the picture as it plays, with a line where the newest note is. **Copy** puts it on the clipboard so you can
change it in a paint program, and **Paste** takes it back.

## Moving slices in Lemon Loop Cutter

The **Slices** picture shows the loop with a marker where each slice starts.

- Drag a marker to move it.
- Ctrl-click or double-click to add a marker. Right-click a marker to remove it.
- Click a slice to hear it.
- Turn the wheel to zoom, and drag the bar below the picture to move along the loop.

Your markers belong to the slicing you chose. Choose another slicing and Lemon Loop Cutter finds the slices again.

**To piano roll** beside the picture replaces the channel's notes in the current pattern with one note for each slice. Its menu can
also change them on the way: reverse or shuffle the slices, quantize or swing them, add accents, stutters and more, as Lemon Slicer
does. **Original length** keeps the loop's own speed at the song's tempo.

A loop you choose in the window is sent by itself once it has loaded. Untick **Dump when a loop is loaded** in the menu to stop that.

## Controllers that notes play

**Lemon Key Envelopes** (Fruity Envelope Controller) and **Lemon Key Values** (Fruity Keyboard Controller) are channels that make
no sound. Right-click any control, choose **Link internal controller**, and pick one of their outputs. A link in an FL project
to one of them is kept and works. FL Studio's own settings for both have no public layout: Key Values starts with values that
rise with the keys, and Key Envelopes leaves the linked controls alone until you set it up.

A link reads its controller once per tick of the song, so a value acts one tick later. A controller inside a container can't be
linked. When only some clips are played by themselves, a controller in another clip doesn't play.

## What is missing

| Instrument | Missing |
|---|---|
| Lemon Speech | Languages other than English. FL Studio's manual names no others either |
| Lemon Roulette | Ogun's sounds: what sound a number is isn't public, so a number sounds different here |

## Where this comes from

The controls and signal paths follow Image-Line's public manual. The order of the settings in a project file comes from
the open-source readers [DawVert](https://github.com/SatyrDiamond/DawVert) and
[PyFLP](https://github.com/demberto/PyFLP), and Lemon FM's sound from the open-source mda DX10. Where none gives a number,
Lemon Studio uses its own; the source of each instrument in `plugins/lemon-instruments/src/more` says so. None of the
instruments has been compared with FL Studio's own sound.
