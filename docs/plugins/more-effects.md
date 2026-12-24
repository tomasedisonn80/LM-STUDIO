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
