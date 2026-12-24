# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""The helpers FL Studio's `utils` module offers to controller scripts, by name (Lemon Studio's own code)."""

import colorsys
import math


class TRect:
    def __init__(self, left, top, right, bottom):
        self.Left, self.Top, self.Right, self.Bottom = left, top, right, bottom

    def Width(self):
        return self.Right - self.Left

    def Height(self):
        return self.Bottom - self.Top


class TClipLauncherLastClip:
    def __init__(self, trackNum, subNum, flags):
        self.TrackNum, self.SubNum, self.Flags = trackNum, subNum, flags


def RectOverlapEqual(R1, R2):
    """Whether two rectangles overlap or touch."""
    return max(R1.Left, R2.Left) <= min(R1.Right, R2.Right) and max(R1.Top, R2.Top) <= min(R1.Bottom, R2.Bottom)


def RectOverlap(R1, R2):
    return max(R1.Left, R2.Left) < min(R1.Right, R2.Right) and max(R1.Top, R2.Top) < min(R1.Bottom, R2.Bottom)


def OffsetRect(R, dx, dy):
    R.Left += dx
    R.Right += dx
    R.Top += dy
    R.Bottom += dy


def Limited(Value, Min, Max):
    return min(max(Value, Min), Max)


def InterNoSwap(X, A, B):
    return A <= X <= B


def DivModU(A, B):
    return divmod(A, B)


def SwapInt(A, B):
    return B, A


def Zeros(value, nChars, c="0"):
    """The number padded on the left to `nChars` digits, its sign before them."""
    return ("-" if value < 0 else "") + str(abs(value)).rjust(nChars, c)


def Zeros_Strict(value, nChars, c="0"):
    """The number padded to exactly `nChars` characters, sign included; a longer one keeps its last characters."""
    sign = "-" if value < 0 else ""
    return (sign + str(abs(value)).rjust(nChars - len(sign), c))[-nChars:]


def Sign(value):
    return (value > 0) - (value < 0)


SignOf = Sign


def KnobAccelToRes2(Value):
    """The step multiplier of an endless knob turned by `Value` at once."""
    return max(1, abs(Value)) ** 0.75


def RGBToHSV(R, G, B):
    """Hue in degrees, saturation and value 0..1, of components 0..1."""
    h, s, v = colorsys.rgb_to_hsv(R, G, B)
    return h * 360.0, s, v


def HSVtoRGB(H, S, V):
    return colorsys.hsv_to_rgb(H / 360.0 % 1.0, S, V)


def ColorToRGB(Color):
    return Color >> 16 & 255, Color >> 8 & 255, Color & 255


def RGBToColor(R, G, B):
    return int(R) << 16 | int(G) << 8 | int(B)


def RGBToHSVColor(Color):
    return RGBToHSV(*(c / 255 for c in ColorToRGB(Color)))


def FadeColor(StartColor, EndColor, Value):
    """The colour `Value` of the way (0..255) from one to the other."""
    pairs = zip(ColorToRGB(StartColor), ColorToRGB(EndColor))
    return RGBToColor(*(round(a + (b - a) * Value / 255) for a, b in pairs))


def LightenColor(Color, Value):
    return FadeColor(Color, 0xFFFFFF, Value)


def GetNoteName(NoteNum):
    """C5 is note 60."""
    octave, key = divmod(int(NoteNum), 12)
    return ("C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B")[key] + str(octave)


def VolTodB(Value):
    """A volume fader's level in dB, 0.8 being 0 dB."""
    if Value <= 0:
        return -math.inf
    gain = (math.exp(Value * 1.25 * math.log(11)) - 1) * 0.1
    return round(math.log10(gain) * 20, 1)
