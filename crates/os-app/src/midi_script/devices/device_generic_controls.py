# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Any keyboard with transport buttons

"""For keyboards and controllers without a script of their own: MIDI Machine Control and the common mixer controllers.

Transport buttons that send MMC work. On MIDI channels 1 to 16, controllers 7 (volume) and 10 (pan) set the mixer
track with the channel's number, as most mixer templates send them.
"""

import midi
import mixer
import transport
from surface import Bank

bank = Bank(16)


def OnSysEx(event):
    # F0 7F <device> 06 <command> F7
    data = event.sysex
    if len(data) != 6 or data[1] != 0x7F or data[3] != 0x06:
        return
    event.handled = True
    command = data[4]
    if command == 1:
        transport.stop()
    elif command in (2, 3):
        if not transport.isPlaying():
            transport.start()
    elif command == 9:
        if transport.isPlaying():
            transport.start()
    elif command in (6, 7):
        if transport.isRecording() != (command == 6):
            transport.record()
    elif command == 4:
        transport.markerJumpJog(1)
    elif command == 5:
        transport.markerJumpJog(-1)


def OnControlChange(event):
    if event.controlNum == 7:
        event.handled = True
        bank.volume(event.midiChan, event.controlVal / 127)
    elif event.controlNum == 10:
        event.handled = True
        bank.pan(event.midiChan, event.controlVal / 127)
