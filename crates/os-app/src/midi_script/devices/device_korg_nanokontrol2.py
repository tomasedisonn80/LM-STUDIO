# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Korg nanoKONTROL2
# supportedDevices=nanoKONTROL2

"""Korg nanoKONTROL2 with its factory settings (CC mode): eight mixer strips and the transport.

The buttons light when the Korg Kontrol Editor has the LED mode at External.
"""

import device
import midi
import mixer
from surface import Bank, Lights, Transport, press

bank = Bank(8)
buttons = Transport(play=41, stop=42, rewind=43, forward=44, record=45, loop=46, marker=60, marker_back=61, marker_next=62)
lights = Lights(0xB0)


def OnMidiMsg(event):
    if event.midiId != midi.MIDI_CONTROLCHANGE:
        return
    number, strip = event.data1, event.data1 & 15
    if number < 8:
        event.handled = True
        bank.volume(strip, event.data2 / 127)
    elif 16 <= number < 24:
        event.handled = True
        bank.pan(strip, event.data2 / 127)
    elif buttons.run(number, event.data2 > 0):
        event.handled = True
    elif number in (58, 59):
        if press(event):
            bank.move(-8 if number == 58 else 8)
    elif 32 <= number < 72 and strip < 8:
        if press(event):
            {32: bank.solo, 48: bank.mute, 64: bank.arm}[number & 0xF0](strip)


def OnRefresh(flags):
    if not device.isAssigned():
        return
    for strip in range(8):
        track = bank.track(strip)
        for first, state in ((32, mixer.isTrackSolo), (48, mixer.isTrackMuted), (64, mixer.isTrackArmed)):
            lights.set(first + strip, 127 if track is not None and state(track) else 0)
    for number, on in buttons.lit():
        lights.set(number, 127 if on else 0)


def OnDeInit():
    lights.clear()
