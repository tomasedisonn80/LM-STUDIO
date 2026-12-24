# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Akai APC mini
# supportedDevices=APC MINI

"""Akai APC mini: pads are the rack's steps, faders the mixer, the lower buttons move the grid and run the transport.

The buttons under the pads: up, down (channels), left, right (steps), play, record, song/pattern, metronome. Those on
the right select the row's channel, or mute it with Shift held.
"""

import device
import midi
from surface import Bank, Lights, StepGrid, Transport, press

COLOURS = (0, 1, 5)
RED = 3
SHIFT = 98
bank = Bank(8)
buttons = Transport(play=68, record=69, loop=70, metronome=71)
shift = False


def pad(row, col):
    return (7 - row) * 8 + col


grid = StepGrid(8, 8)
lights = Lights()
column = -1


def draw():
    for row, col, state in grid.cells(column):
        lights.set(pad(row, col), 0 if state is None else COLOURS[state])


def OnRefresh(flags):
    if device.isAssigned():
        draw()
        draw_buttons()


def OnIdle():
    global column
    now = grid.playing_column()
    if now != column:
        column = now
        if device.isAssigned():
            draw()


def OnDeInit():
    lights.clear()


def draw_buttons():
    for number, on in buttons.lit():
        lights.set(number, int(on))


def OnMidiMsg(event):
    global shift
    if event.midiId == midi.MIDI_CONTROLCHANGE and 48 <= event.data1 <= 56:
        event.handled = True
        if event.data1 == 56:
            import mixer
            mixer.setTrackVolume(0, event.data2 / 127, midi.PIM_FollowGlobal)
        else:
            bank.volume(event.data1 - 48, event.data2 / 127)
        return
    if event.midiId not in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF):
        return
    note, down = event.data1, press(event)
    if note == SHIFT:
        shift = down
    elif buttons.run(note, down) or not down:
        pass
    elif note < 64:
        grid.toggle(7 - note // 8, note % 8)
    elif note in (64, 65):
        grid.move(-1 if note == 64 else 1, 0) if not shift else bank.move(-8 if note == 64 else 8)
    elif note in (66, 67):
        grid.move(0, -8 if note == 66 else 8)
    elif 82 <= note <= 89:
        grid.mute(note - 82) if shift else grid.select(note - 82)
