# The mixer

Every instrument plays through a mixer track ({key:Mixer}), and every track plays into the master unless you route it elsewhere.

## A track

- The fader sets the level. Drag, or right-click for reset, typing and automation.
- The meter shows the sound after the effects. If it goes over 0 dB on the master, the export can distort.
- The lamp mutes. Right-click it to hear the track alone ({key:Mixer/Solo}).
- Below are pan, stereo separation, polarity and swapping left and right.
- The arrow at the bottom sends the selected track into another one.

Set which track an instrument uses with the **TRACK** number in its window, or select it in the rack and use {key:Mixer/Route selected channels here}.

## Effects

The panel at the right shows the selected track's effects, from top to bottom in the order the sound passes them.

- Click the arrow of a slot to choose an effect or a preset. Click its name to open it.
- The knob is how much of the effect is heard, the lamp switches it off.
- Drag a slot, or use Shift and the wheel, to change the order.
- A track holds up to 25 slots. Scroll down for more.

Under the slots is a small equalizer that every track has.

## Sending to a shared effect

One reverb can serve many tracks:

1. Put the reverb on an empty track, with only its wet sound.
2. Select an instrument's track, and click the arrow at the bottom of the reverb's track.
3. The knob that appears sets how much is sent.

## Sidechain

To make a kick duck the bass, select the kick's track, right-click the arrow at the bottom of the bass's track and choose **Sidechain to this track**. Then right-click the slot of a compressor or limiter on the bass, and choose the kick under **Sidechain input**.

## Recording a track

Click the round button at a track's foot to record what it plays to a file while the song runs. Choose an audio input at the top right to record a microphone through the track. See [recording](recording).

## Shortcuts

{{keys:Mixer}}
