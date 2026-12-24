# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Novation Launchkey Mini
# supportedDevices=Launchkey Mini MK3

"""Novation Launchkey Mini [MK3], its DAW port: pads are 16 steps of the selected channel, knobs the mixer's volumes.

The device has two ports. This script is for the one named DAW (on Windows the second); the other plays the keys.
"""

import channels
import device
import midi
from surface import Bank, Lights, Transport, press

COLOURS = (0, 21)
bank = Bank(8)
buttons = Transport(play=115, record=117)
lights = Lights()


def daw_mode(on):
    device.midiOutMsg(0x9F | 0x0C << 8 | (0x7F if on else 0) << 16)


def OnInit():
    daw_mode(True)


def OnDeInit():
    lights.clear()
    daw_mode(False)


def pad(step):
    return (96 if step < 8 else 112) + step % 8


def OnRefresh(flags):
    if device.isAssigned():
        channel = channels.selectedChannel()
        for step in range(16):
            lights.set(pad(step), COLOURS[bool(channels.getGridBit(channel, step))] if channel >= 0 else 0)


def OnMidiMsg(event):
    if event.midiId in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF) and event.midiChan == 0:
        step = {6: event.data1 - 96, 7: event.data1 - 112 + 8}.get(event.data1 >> 4)
        if step is None or event.data1 & 15 > 7:
            return
        channel = channels.selectedChannel()
        if press(event) and channel >= 0:
            channels.setGridBit(channel, step, not channels.getGridBit(channel, step))
    elif event.midiId == midi.MIDI_CONTROLCHANGE:
        if event.midiChan == 15 and 21 <= event.data1 <= 28:
            event.handled = True
            bank.volume(event.data1 - 21, event.data2 / 127)
        elif buttons.run(event.data1, event.data2 > 0):
            event.handled = True
