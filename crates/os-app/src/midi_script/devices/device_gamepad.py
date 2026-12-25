# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Notes, sticks and transport

"""Plays the four face buttons and the shoulder buttons as notes, sends the sticks and triggers as controllers 1, 2 and
16 to 19 to link with "Link to controller...", and works the transport with Start and Select (Back). The direction pad
moves the notes by an octave (up, down) or a semitone (left, right).
"""

import gamepad
import transport

CHANNEL = 1
STEPS = [0, 2, 4, 7, 9, 12]
CONTROLLERS = [16, 17, 18, 19, 1, 2]

base = 60
held = {}


def OnInit(name):
    for axis in range(4):
        gamepad.setDeadZone(axis, 0.12)


def buttons():
    if gamepad.getControllerType() == gamepad.GAMEPAD_TYPE_PLAYSTATION:
        g = gamepad
        notes = [g.PS_BUTTON_CROSS, g.PS_BUTTON_CIRCLE, g.PS_BUTTON_SQUARE, g.PS_BUTTON_TRIANGLE, g.PS_BUTTON_L1, g.PS_BUTTON_R1]
        return notes, g.PS_BUTTON_START, g.PS_BUTTON_SELECT
    g = gamepad
    notes = [g.XBOX_BUTTON_A, g.XBOX_BUTTON_B, g.XBOX_BUTTON_X, g.XBOX_BUTTON_Y, g.XBOX_BUTTON_LB, g.XBOX_BUTTON_RB]
    return notes, g.XBOX_BUTTON_START, g.XBOX_BUTTON_BACK


def OnButtonDown(index):
    notes, start, select = buttons()
    if index == start:
        transport.start()
    elif index == select:
        transport.stop()
    elif index in notes:
        held[index] = max(0, min(127, base + STEPS[notes.index(index)]))
        gamepad.makeMidiNote(CHANNEL, held[index], 100)
    else:
        return 0
    return 1


def OnButtonUp(index):
    if index not in held:
        return 0
    gamepad.makeMidiNote(CHANNEL, held.pop(index), 0)
    return 1


def OnAxisChange(index, value):
    gamepad.axisValueAsCC(CHANNEL, CONTROLLERS[index], value, index < 4)
    return 1


def OnHatChange(direction, previous):
    global base
    step = {gamepad.PS_POV_UP: 12, gamepad.PS_POV_DOWN: -12, gamepad.PS_POV_RIGHT: 1, gamepad.PS_POV_LEFT: -1}.get(direction, 0)
    base = max(0, min(115, base + step))
    return 1
