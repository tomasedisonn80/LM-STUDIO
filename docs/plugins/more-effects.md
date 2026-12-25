# More effects like FL Studio's

These effects do what the rest of FL Studio's effect list does. They are built from Image-Line's public manual pages, and
from the saved layouts that the open-source project DawVert publishes. Nothing here has been compared with FL Studio's own
sound: the controls and what they do are the manual's, and the curves and times behind them are Lemon Studio's own.

| Lemon Studio | Works like | Opens FL settings | Not here |
| --- | --- | --- | --- |
| Lemon Transient Splitter | Transmitter | No | Muting a part when its output is routed is by hand. |
| Lemon Master Compressor | Pressure | No | The scrolling history; the meters show the present. |
| Lemon Voice Tuner | PitchHiker | No | The scrolling pitch display; port numbers (notes come from the track's MIDI input). |
| Lemon Loudness | Emphasis | No | The scrolling history and control locks. |
| Lemon Quick Loudness | Emphasizer | No | |
| Lemon Bass Harmonics | Low Lifter | No | |
| Lemon Pitch Shifter | Pitch Shifter | No | The X/Y pad and spectrogram. |
| Lemon Frequency Shifter | Frequency Shifter | Yes | The sidechain's track from an FL project. |
| Lemon Delay Bank | Fruity Delay Bank | Yes | Soloing a bank from its switch. |
| Lemon Multiband Delay | Multiband Delay | No | The wave behind the bands. |
| Lemon Analog Phaser | Vintage Phaser | Yes | **Engine**, **Drive** and **Inv FB** are not read from FL projects. |
| Lemon Unison Flanger | Fruity Flangus | Yes | |
| Lemon Stereo Spread | Spreader | Yes | The light theme. |
| Lemon Band Splitter | Frequency Splitter | No | Linking the two frequencies; the display's options. |
| Lemon Classic Vocoder | Fruity Vocoder | Yes | |
| Lemon XY Controller | Fruity X-Y Controller | No | Joysticks. |
| Lemon XYZ Controller | Fruity X-Y-Z Controller | No | Input mapping, relative mode, pinching for Z. |
| Lemon Tuner | Tuner | Yes | |
| Lemon Notebook | Fruity NoteBook 2 | Yes | Resizing the text. |
| Lemon Rich Notebook | Fruity NoteBook | Yes | Showing fonts and colors: a page keeps them until its text is changed. |
| Lemon Web Notebook | Fruity HTML NoteBook | Yes | Drawing the page: its text shows, and the page opens in the web browser. |
| Lemon Clock | Fruity Big Clock | Yes | |
| Lemon Level Meter | Fruity dB Meter | No | |
| Lemon Spectrum | Fruity Spectroman | Yes | Reading a frequency under the mouse. |
| Lemon Visualizer | ZGameEditor Visualizer | No | ZGameEditor's own scenes, layers and add-ons. |
| Lemon Keyboard Lights | Razer Chroma | Yes | Not tried on a real device. |
| Lemon MIDI Synth | Fruity LSD | No | DLS banks: it opens SoundFonts (.sf2) instead. |
| Lemon Video Player | Fruity Video Player | No | Formats other than MP4 and MOV with H.264 video; a window of its own size; the H, L and P keys. |
| Lemon Tone Filter | Fruity Free Filter | No | The ranges of the frequency, the Q and the gain are Lemon Studio's own. |
| Lemon Mute | Fruity Mute 2 | No | |
| Lemon Turntable | Fruity Scratcher | No | Timecode vinyl and CDs. |

"No" means that no public source gives the layout FL saves the effect in. Such a slot keeps its bytes when a project is
opened and saved, and passes the sound through.

## Notes

- **Lemon Transient Splitter** has a sidechain input and two extra outputs, Transient and Sustain. Its envelope can drive
  other controls: link them to its *Transient envelope* output.
- **Lemon Voice Tuner** follows one voice. **Range** sets how low it reaches and how late it is: 43 ms for Bass, 21 ms for
  Baritone/Tenor, 11 ms for Alto/Soprano. Turn **MIDI** on to sing the keys you hold.
- **Lemon Turntable** plays its sample on top of the track's sound. Automate or link **Platter** to scratch.
- **Lemon Delay Bank** scales every bank's feedback by **FB**. Whether FL Studio's global feedback does the same is a guess.
- **Lemon Multiband Delay**: click a square over a band to turn it off (its sound goes by undelayed), again to lock its
  value, and again to turn it back on. Draw banks **1** and **8**, press **Interpolate 1 to 8**, then automate **Morph**.
- **Lemon Band Splitter** has three extra outputs, Low, Mid and High. Its main output carries the bands too: mute them
  there to hear only what the outputs feed.
- **Lemon Classic Vocoder** takes the voice from the left side and the synth from the right. Pan them there, or press
  **Swap L and R**.
- **Lemon XY** and **XYZ Controller**: link a control to the controller's *X*, *Y* or *Z*, then drag in the field.
- **Lemon Clock** and **Lemon Spectrum** read FL Studio's settings, but the public layout does not say what each value of
  *color*, *amp* and *scale* looks like there. Those looks are guesses.
- **Lemon Notebook**: automate **Page** to turn the pages with the song. Click a line to write in it.
- **Lemon Visualizer** has nine scenes, six sets of colors and a line of text. To save a video with visuals, use FILE,
  *Export video...*.
- **Lemon Keyboard Lights** talks to Razer Synapse on the same computer, through Razer's public web interface. The keyboard
  gets a light for each key; the other devices get one color each. Without Synapse the editor shows a preview.
- **Lemon MIDI Synth** plays the notes of a virtual MIDI port. Open the slot's menu, *MIDI input port*, pick the port, and
  set a Lemon MIDI Out channel to the same one. Any CLAP or VST3 effect in the mixer can listen on a port this way. Without
  a SoundFont it plays a small set of instruments that Lemon Studio makes itself: each of the 128 programs gets one of its
  kind, seldom the very one, and all the kits sound the same.
- **Lemon Video Player** follows the song: *Start* is the song time the video begins at. With *Link* off it plays by its
  own *Play* switch. The video's sound is added to the track, so it is in an exported song. The picture is only shown, not
  exported. Moving to another place in a video takes longer the further apart its key pictures are.
