# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Akai MPK mini
# supportedDevices=MPK mini

"""Akai MPK mini with its factory program: knobs are the mixer's volumes, pads play the rack's channels, the keys play."""

import channels
import midi
from surface import Bank

KNOBS = (70, 71, 72, 73, 74, 75, 76, 77)
PADS = 9
FIRST_PAD = 36
bank = Bank(len(KNOBS))


def OnMidiMsg(event):
    if event.midiId == midi.MIDI_CONTROLCHANGE and event.data1 in KNOBS:
        event.handled = True
        bank.volume(KNOBS.index(event.data1), event.data2 / 127)
    elif event.midiChan == PADS and event.midiId in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF):
        # Pad 1 plays the group's first channel, pad 2 the next.
        channel = event.data1 - FIRST_PAD
        if 0 <= channel < channels.channelCount():
            event.handled = True
            velocity = event.data2 if event.midiId == midi.MIDI_NOTEON else 0
            channels.midiNoteOn(channels.getChannelIndex(channel), 60, velocity)
