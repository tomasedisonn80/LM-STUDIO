# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# name=Mackie Control
# supportedDevices=Mackie,X-Touch,FaderPort,MCU

"""Surfaces that speak the Mackie Control protocol: eight strips with motor faders, a master, lights and a display."""

import device
import midi
import mixer
import transport
import ui
from surface import Bank, Lights, Transport, press

ARM, SOLO, MUTE, SELECT, KNOB = 0, 8, 16, 24, 32
TOUCH = 104
bank = Bank(8)
buttons = Transport(loop=86, metronome=89, rewind=91, forward=92, stop=93, play=94, record=95)
lights = Lights()
touched = set()
lines = {}


def fader(strip):
    return 0 if strip == 8 else bank.track(strip)


def OnMidiMsg(event):
    kind = event.midiId
    if kind == midi.MIDI_PITCHBEND and event.midiChan <= 8:
        event.handled = True
        track = fader(event.midiChan)
        if track is not None:
            # Motor faders stand where the track's do: nothing to pick up.
            mixer.setTrackVolume(track, event.pitchBend / 16383)
    elif kind == midi.MIDI_CONTROLCHANGE and 16 <= event.data1 < 24:
        event.handled = True
        track = bank.track(event.data1 - 16)
        if track is not None:
            turn = (event.data2 & 63) * (-1 if event.data2 & 64 else 1)
            mixer.setTrackPan(track, max(-1, min(1, mixer.getTrackPan(track) + turn / 50)))
    elif kind == midi.MIDI_CONTROLCHANGE and event.data1 == 60:
        event.handled = True
        ui.jog(-(event.data2 & 63) if event.data2 & 64 else event.data2)
    elif kind in (midi.MIDI_NOTEON, midi.MIDI_NOTEOFF):
        button(event.data1, press(event))


def button(note, down):
    if TOUCH <= note <= TOUCH + 8:
        (touched.add if down else touched.discard)(note - TOUCH)
        if not down:
            device.fullRefresh()
    elif buttons.run(note, down) or not down:
        pass
    elif note < 40:
        strip = note % 8
        if note >= KNOB:
            if bank.track(strip) is not None:
                mixer.setTrackPan(bank.track(strip), 0)
        else:
            {ARM: bank.arm, SOLO: bank.solo, MUTE: bank.mute, SELECT: bank.select}[note - strip](strip)
    elif 46 <= note <= 49:
        bank.move({46: -8, 47: 8, 48: -1, 49: 1}[note])
    elif 96 <= note <= 99:
        (ui.up, ui.down, ui.left, ui.right)[note - 96]()


def show(line, texts):
    text = "".join("%-7s" % t[:6] for t in texts)
    text = text.encode("ascii", "replace")
    if lines.get(line) != text:
        lines[line] = text
        device.midiOutSysex(bytes([0xF0, 0x00, 0x00, 0x66, 0x14, 0x12, line * 56]) + text + b"\xf7")


def OnRefresh(flags):
    if not device.isAssigned():
        return
    names, pans = [], []
    for strip in range(9):
        track = fader(strip)
        level = 0 if track is None else round(min(1, mixer.getTrackVolume(track)) * 16383)
        if strip not in touched:
            device.midiOutNewMsg(strip, 0xE0 | strip | (level & 127) << 8 | level >> 7 << 16)
        if strip == 8:
            break
        states = (mixer.isTrackArmed, mixer.isTrackSolo, mixer.isTrackMuted, mixer.isTrackSelected)
        for first, state in zip((ARM, SOLO, MUTE, SELECT), states):
            lights.set(first + strip, 127 if track is not None and state(track) else 0)
        pan = 0 if track is None else mixer.getTrackPan(track)
        # The ring's modes: one light, from 1 to 11.
        lights.set(48 + strip, 0 if track is None else 6 + round(pan * 5), 0xB0)
        names.append("" if track is None else mixer.getTrackName(track))
        pans.append("" if track is None else "%d%%%s" % (abs(round(pan * 100)), "L" if pan < 0 else "R" if pan > 0 else ""))
    show(0, names)
    show(1, pans)
    for number, on in buttons.lit():
        lights.set(number, 127 if on else 0)


def OnInit():
    device.setHasMeters()


def OnUpdateMeters():
    if device.isAssigned():
        for strip in range(8):
            track = bank.track(strip)
            level = 0 if track is None else min(12, round(mixer.getTrackPeaks(track, midi.PEAK_LR) * 12))
            device.midiOutMsg(0xD0 | (strip << 4 | level) << 8)


def OnDeInit():
    lights.clear()
