# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Akai APC Key 25
# supportedDevices=APC Key 25

"""Akai APC Key 25: pads are the rack's steps, knobs the mixer's volumes (pans with Shift), the keys play."""

import device
import midi
from surface import Bank, Lights, StepGrid, Transport, press

COLOURS = (0, 1, 5)
KEYS = 1
SHIFT = 98
bank = Bank(8)
buttons = Transport(play=91, record=93, stop=81)
shift = False


def pad(row, col):
    return (4 - row) * 8 + col


grid = StepGrid(5, 8)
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
    pass


def OnMidiMsg(event):
    global shift
    if event.midiChan == KEYS:
        return
    if event.midiId == midi.MIDI_CONTROLCHANGE and 48 <= event.data1 <= 55:
        event.handled = True
        turn = bank.pan if shift else bank.volume
        turn(event.data1 - 48, event.data2 / 127)
        return
    if event.midiId not in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF):
        return
    note, down = event.data1, press(event)
    if note == SHIFT:
        shift = down
    elif buttons.run(note, down) or not down:
        pass
    elif note < 40:
        grid.toggle(4 - note // 8, note % 8)
    elif note in (64, 65):
        grid.move(-1 if note == 64 else 1, 0)
    elif note in (66, 67):
        grid.move(0, -8 if note == 66 else 8)
    elif 82 <= note <= 86:
        grid.mute(note - 82) if shift else grid.select(note - 82)
