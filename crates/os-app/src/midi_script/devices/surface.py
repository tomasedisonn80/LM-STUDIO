# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""What Lemon Studio's own controller scripts share: a bank of mixer tracks, a transport and a step grid."""

import channels
import device
import general
import midi
import mixer
import patterns
import transport
import ui


def press(event):
    """Whether a button's message is its press; its release is taken too."""
    event.handled = True
    if event.midiId == midi.MIDI_NOTEOFF:
        return False
    return event.data2 > 0


class Bank:
    """`size` mixer tracks next to each other, from the first insert on."""

    def __init__(self, size):
        self.size = size
        self.first = 1

    def last(self):
        return mixer.getTrackInfo(midi.TN_LastIns)

    def track(self, strip):
        """The mixer track of a strip, or None past the last one."""
        track = self.first + strip
        return track if track <= self.last() else None

    def move(self, by):
        self.first = max(1, min(self.first + by, max(1, self.last() - self.size + 1)))
        ui.setHintMsg("Mixer tracks %d - %d" % (self.first, min(self.first + self.size - 1, self.last())))
        device.fullRefresh()

    def volume(self, strip, value, pickup=midi.PIM_FollowGlobal):
        track = self.track(strip)
        if track is not None:
            mixer.setTrackVolume(track, value, pickup)

    def pan(self, strip, value, pickup=midi.PIM_FollowGlobal):
        track = self.track(strip)
        if track is not None:
            mixer.setTrackPan(track, value * 2 - 1, pickup)

    def mute(self, strip):
        if self.track(strip) is not None:
            mixer.muteTrack(self.track(strip))

    def solo(self, strip):
        if self.track(strip) is not None:
            mixer.soloTrack(self.track(strip))

    def arm(self, strip):
        if self.track(strip) is not None:
            mixer.armTrack(self.track(strip))

    def select(self, strip):
        if self.track(strip) is not None:
            mixer.setTrackNumber(self.track(strip))


class Transport:
    """Buttons by number: `run(number)` does what the button is for, and tells whether it is one."""

    def __init__(self, **buttons):
        self.names = {number: name for name, number in buttons.items()}
        self.buttons = buttons

    def run(self, number, pressed):
        name = self.names.get(number)
        if name is None:
            return False
        if name == "rewind":
            transport.rewind(midi.SS_Start if pressed else midi.SS_Stop)
        elif name == "forward":
            transport.fastForward(midi.SS_Start if pressed else midi.SS_Stop)
        elif pressed:
            getattr(self, name)()
        return True

    def play(self):
        transport.start()

    def stop(self):
        transport.stop()

    def record(self):
        transport.record()

    def loop(self):
        transport.setLoopMode()

    def metronome(self):
        transport.globalTransport(midi.FPT_Metronome, 1)

    def undo(self):
        general.undo()

    def marker(self):
        transport.globalTransport(midi.FPT_AddMarker, 1)

    def marker_back(self):
        transport.markerJumpJog(-1)

    def marker_next(self):
        transport.markerJumpJog(1)

    def lit(self):
        """(number, on) of the buttons that have a state to show."""
        state = {
            "play": transport.isPlaying(),
            "stop": not transport.isPlaying(),
            "record": transport.isRecording(),
            "loop": transport.getLoopMode() == midi.SM_Song,
            "metronome": ui.isMetronomeEnabled(),
        }
        return [(self.buttons[name], bool(on)) for name, on in state.items() if name in self.buttons]


class StepGrid:
    """The channel rack's steps on pads: a channel a row, from the top."""

    def __init__(self, rows, columns):
        self.rows = rows
        self.columns = columns
        self.channel = 0
        self.step = 0

    def toggle(self, row, column):
        channel = self.channel + row
        if channel < channels.channelCount():
            step = self.step + column
            channels.setGridBit(channel, step, not channels.getGridBit(channel, step))

    def move(self, channels_by, steps_by):
        self.channel = max(0, min(self.channel + channels_by, max(0, channels.channelCount() - 1)))
        self.step = max(0, self.step + steps_by)
        device.fullRefresh()

    def select(self, row):
        if self.channel + row < channels.channelCount():
            channels.selectOneChannel(self.channel + row)

    def mute(self, row):
        if self.channel + row < channels.channelCount():
            channels.muteChannel(self.channel + row)

    def pattern(self, by):
        patterns.jumpToPattern(max(1, min(patterns.patternNumber() + by, patterns.patternMax())))

    def playing_column(self):
        """The column the playing pattern is at, or -1."""
        if not transport.isPlaying() or transport.getLoopMode() != midi.SM_Pat:
            return -1
        column = mixer.getSongStepPos() - self.step
        return column if 0 <= column < self.columns else -1

    def cells(self, playing=-1):
        """(row, column, state): 0 off, 1 a step, 2 the playing column, None for a row without a channel."""
        count = channels.channelCount()
        for row in range(self.rows):
            channel = self.channel + row
            for column in range(self.columns):
                if channel >= count:
                    yield row, column, None
                elif column == playing:
                    yield row, column, 2
                else:
                    yield row, column, int(bool(channels.getGridBit(channel, self.step + column)))


class Lights:
    """The device's lights, sent only when they change."""

    def __init__(self, status=0x90):
        self.status = status
        self.sent = {}

    def set(self, number, value, status=None):
        status = self.status if status is None else status
        if self.sent.get((status, number)) != value:
            self.sent[status, number] = value
            device.midiOutMsg(status | number << 8 | value << 16)

    def forget(self):
        self.sent.clear()

    def clear(self):
        for (status, number), value in list(self.sent.items()):
            if value:
                device.midiOutMsg(status | number << 8)
        self.sent.clear()
