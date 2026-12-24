# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Novation Launchpad Mini / X
# supportedDevices=Launchpad Mini MK3,LPMiniMK3,Launchpad X,LPX

"""Novation Launchpad Mini [MK3] and Launchpad X in programmer mode: pads are the rack's steps.

The upper buttons: up, down (channels), left, right (steps), previous and next pattern, play, record. Those on the
right select the row's channel.
"""

import device
import midi
from surface import Lights, StepGrid, Transport, press

COLOURS = (0, 21, 13)
buttons = Transport(play=97, record=98)
# The model byte of the two devices' System Exclusive messages.
MODEL = 0x0C if "X" in device.getName().upper().replace("MIDI", "").split("LAUNCHPAD")[-1] else 0x0D


def pad(row, col):
    return (8 - row) * 10 + col + 1


def mode(programmer):
    device.midiOutSysex(bytes([0xF0, 0x00, 0x20, 0x29, 0x02, MODEL, 0x0E, programmer, 0xF7]))


def OnInit():
    mode(1)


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
    mode(0)


def draw_buttons():
    for number, on in buttons.lit():
        lights.set(number, 21 if on else 1, 0xB0)


def OnMidiMsg(event):
    if event.midiId in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF):
        row, col = 8 - event.data1 // 10, event.data1 % 10 - 1
        if press(event) and 0 <= row < 8 and 0 <= col < 8:
            grid.toggle(row, col)
    elif event.midiId == midi.MIDI_CONTROLCHANGE:
        number, down = event.data1, press(event)
        if buttons.run(number, down) or not down:
            pass
        elif number in (91, 92):
            grid.move(-1 if number == 91 else 1, 0)
        elif number in (93, 94):
            grid.move(0, -8 if number == 93 else 8)
        elif number in (95, 96):
            grid.pattern(-1 if number == 95 else 1)
        elif number % 10 == 9 and number < 90:
            grid.select(8 - number // 10)
