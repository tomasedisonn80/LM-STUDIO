# Copyright (C) 2026 OpenAI
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

import flvfx as vfx

# Every note that comes in starts one of its own, which follows it until it ends.
class Copy(vfx.Voice):
    source = None

def onTriggerVoice(incomingVoice):
    v = Copy(incomingVoice)
    v.source = incomingVoice
    v.note += vfx.context.form.getInputValue('Transpose')
    v.trigger()

def onTick():
    for v in vfx.context.voices:
        v.copyFrom(v.source)
        v.note += vfx.context.form.getInputValue('Transpose')

def onReleaseVoice(incomingVoice):
    for v in vfx.context.voices:
        if v.source == incomingVoice:
            v.release()

def createDialog():
    form = vfx.ScriptDialog('', 'Passes notes on, some keys higher or lower.')
    form.addInputKnobInt('Transpose', 0, -24, 24, hint='Semitones')
    return form
