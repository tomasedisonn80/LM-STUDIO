# MIDI controller scripts

A controller script decides what the pads, knobs and buttons of a MIDI device do, and drives its lights and displays. Scripts are written in Python and use the modules and callbacks that [FL Studio's manual](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/midi_scripting.htm) documents. The interpreter is part of Lemon Studio, so you do not need to install Python.

## Choosing a script

1. Open **Options > MIDI settings**, and turn on **Enable MIDI remote control** and MIDI output in **Options**.
2. Select your device under **Input**, and give it and its output the same port number. Without port numbers, the output with the device's name is used.
3. Choose the script under **Controller type**.

Each device can have its own script, and all of them run at the same time. Lemon Studio remembers the choice for each device. It tells you when a connected device has a matching script, and never starts one that you did not choose. **View > Script output** shows what scripts print, and their errors.

## Scripts that come with Lemon Studio

These were written from the devices' public documentation and tested with simulated messages. **They have not been tried on the real hardware yet.** Please report what does not work.

| Script | What it does |
| --- | --- |
| Akai APC mini | Pads edit steps, faders set mixer volumes, buttons run the transport |
| Akai APC Key 25 | Pads edit steps, knobs set volumes, or pans with Shift |
| Akai MPD218 | Pads play the rack's channels, knobs set volumes |
| Akai MPK mini | Pads play the rack's channels, knobs set volumes |
| Arturia MiniLab | Pads play the rack's channels, knobs set volumes |
| Korg nanoKONTROL2 | Eight mixer strips with solo, mute and record arm, and the transport |
| Mackie Control | Motor faders, lights, display and meters |
| Novation Launchkey Mini | Pads are the selected channel's 16 steps, knobs set volumes |
| Novation Launchpad Mini / X | Pads edit steps |
| Any keyboard with transport buttons | MIDI Machine Control, and controllers 7 and 10 on each MIDI channel for volume and pan |

The comment at the top of each file in `crates/os-app/src/midi_script/devices` describes its buttons.

## Adding your own

Choose **Scripts folder** to open the folder, and make a folder in it for your script: `Hardware/My pad/device_My pad.py`. It then appears in the **Controller type** menu. You can also pick any file with **Load script file...**. After an edit, choose **Reload the scripts**.

Comments at the top of the file describe it:

```python
# name=My pad
# supportedDevices=My Pad,My Pad Pro
# receiveFrom=Another script's name
```

A script can import the `.py` files and packages beside it, and the parts of Python's standard library that are built into Lemon Studio. It cannot read or write files, start programs or use the network.

```python
# name=Play button
import device
import midi
import transport

presses = 0

def OnMidiMsg(event):
    global presses
    if event.midiId == midi.MIDI_CONTROLCHANGE and event.data1 == 20:
        event.handled = True
        if event.data2:
            presses += 1
            transport.start()
            print("Pressed", presses, "times")

def OnRefresh(flags):
    if device.isAssigned() and flags & midi.HW_Dirty_LEDs:
        device.midiOutMsg(midi.MIDI_CONTROLCHANGE, 0, 20, 127 if transport.isPlaying() else 0)
```

## How scripts run

- A script stays loaded until you choose another, the device goes, or you reload. Its variables keep their values.
- A message goes to its device's script first. If the script sets `event.handled = True`, nothing else sees it. Otherwise the message plays as usual, with any changes the script made to it.
- Functions act on the open project at once, and what they return is current. Edits can be undone.
- `OnIdle` runs about every 20 milliseconds. `OnRefresh` tells the script what changed in the project, also when you changed it with the mouse.
- System Exclusive messages arrive in `OnSysEx`, or in `OnMidiIn` as `event.sysex`. `device.midiOutSysex` sends them.
- `device.dispatch` sends a message to a script whose `receiveFrom` names the sender.
- An error in a callback is shown, and the script goes on. An error while loading stops the script. A callback that runs for more than 10 seconds also stops it. The device then works without a script.

`on_midi(event, daw)`, the short form from earlier versions, still works.

## Differences from FL Studio

You can call every function in the manual. These accept their arguments and do nothing, because Lemon Studio has nothing they could act on:

- `ui.showNotification`, which shows FL Studio's own news
- `device.baseTrackSelect`
- `general.saveUndo`: each edit is its own undo step already

These work, with a difference or a choice of ours where the manual says little:

- `transport.setPlaybackSpeed` takes 0.25 to 4. The speed goes back to 1 when the script stops, and exports ignore it.
- `playlist.muteTrackLock` is also in the track's menu as **Lock mute state**. A solo of another track leaves a locked track as it is.
- `playlist.selectTrack` and `patterns.selectPattern` can select several. Clicking another track or pattern selects only that one.
- `channels.getPlayingNotes` answers only after `channels.setNoteFeedback`, with pairs of a note and its velocity. It covers playback and the notes you hold on a keyboard, but not notes that a script plays with `channels.midiNoteOn` while the song is stopped.
- `general.dumpScoreLog` counts in seconds and adds the notes to those in the pattern.
- `general.setUndoHistoryCount` drops the oldest steps. The most steps there can be stays your setting.
- `patterns.ensureValidNoteRecord` makes the pattern if it does not exist. With `playNow` it also plays it.
- `device.createRefreshThread` sends the script a full `OnRefresh`, and `device.destroyRefreshThread` cancels one that has not started.
- `plugins.getPadInfo` knows the pads of the Lemon Drum Sampler. Every other plugin answers that it has none.
- `ui.miDisplayRect` and `ui.miDisplayDockRect` draw a frame in the mixer. `ui.crDisplayRect` and `playlist.liveDisplayZone` keep their time but draw nothing.

- `channels.rerollLoopStarterLoop` replaces an audio clip's loop with another of the same length from the same folder. The length comes from the file's own loop tag; other channels raise an error.
- `launchMapPages` reads your own pages, as below. No pages come with Lemon Studio.

### Launch map pages

A page says what each pad of a controller plays. Put the files `Page1.scr`, `Page2.scr` and so on in `Hardware/<device name>` in Lemon Studio's user folder, with the name that the script gives to `launchMapPages.init`. Each line is one pad:

```
' pad, channel, number, value, off colour, on colour
0, 0, 60, 100, 1, 3
1, -1, 10, 0, 48, 16
2, 16, 20, 32, 17, 51
3, 32, 20, -10, 17, 51
```

- Channels 0 to 15 play note `number`, until the pad is let go.
- Channel -1 runs the transport command `number` (`midi.FPT_*`).
- Channels 16 to 31 set controller `number` to `value`, and 32 to 47 change it by `value`.

The format is FL Studio's own, but the manual says little about the functions. These are our choices: a note is as loud as the velocity that the script passes, or as the page says when that is 0; `createOverlayMap` adds a page after the others whose pads do nothing until `setMapItemTarget` gives them a channel; `checkMapForHiddenItem` lets go of held pads that their page no longer has; `getMapItemAftertouch` is always 0.

The manual does not give the exact numbers or timing of some functions. Those follow its description, and have not been compared with FL Studio itself.
