# Copyright (C) 2026 OpenAI
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""The `flvfx` module of Lemon Note Script: voices, the script's controls and the clock, as the public API reference of
VFX Script describes them."""

_sent = []
_outputs = {}
_changed = set()
_last_id = 0


class Voice:
    """A note: one that came in, or one a script makes and triggers."""

    _SHAPES = ("velocity", "pan", "fcut", "fres")

    def __init__(self, existingVoice=None):
        self.note = 60.0
        self.finePitch = 0.0
        self.velocity = 100 / 127
        self.pan = 0.0
        self.length = 0
        self.output = 0
        self.fcut = 0.0
        self.fres = 0.0
        self.color = 0
        self._id = 0
        if existingVoice is not None:
            self.copyFrom(existingVoice)

    def copyFrom(self, otherVoice):
        if otherVoice is None:
            return
        for name in ("note", "finePitch", "velocity", "pan", "output", "fcut", "fres", "color"):
            setattr(self, name, getattr(otherVoice, name))

    def _shape(self):
        pitch = float(self.note) + float(self.finePitch) - self._key
        return (pitch,) + tuple(float(getattr(self, n)) for n in self._SHAPES)

    def trigger(self):
        global _last_id
        if self._id:
            return
        _last_id += 1
        self._id = _last_id
        self._key = min(max(round(float(self.note)), 0), 127)
        self._left = int(self.length)
        self._last = self._shape()
        context._voices.append(self)
        _sent.append((_now, 1, self._id, self._key, int(self.color) & 15, min(max(int(self.output), 0), 15)) + self._last)

    def release(self):
        if self._id:
            _sent.append((_now, 0, self._id))
            context._voices.remove(self)
            self._id = 0

    def _update(self):
        shape = self._shape()
        if shape != self._last:
            _sent.append((_now, 2, self._id) + shape)
            self._last = shape


class ScriptDialog:
    """The script's controls, in the order they are added."""

    def __init__(self, title="", description=""):
        self.title = str(title)
        self.description = str(description)
        self._group = ""
        self._inputs = []
        self._values = {}

    def _add(self, kind, name, start, low, high, options, hint):
        name = f"{self._group}: {name}" if self._group else str(name)
        self._inputs.append((name, kind, float(start), float(low), float(high), tuple(str(o) for o in options), str(hint)))
        self._values[name] = start

    def addInputKnob(self, name, default=0, min=0, max=1, hint=""):
        self._add(0, name, default, min, max, (), hint)

    def addInputKnobInt(self, name, default=0, min=0, max=1, hint=""):
        self._add(1, name, default, min, max, (), hint)

    def addInputCheckbox(self, name, default=0, hint=""):
        self._add(2, name, int(default), 0, 1, (), hint)

    def addInputCombo(self, name, options=(), default=0, hint=""):
        options = tuple(options)
        self._add(3, name, default, 0, max(len(options) - 1, 0), options, hint)

    def addInputText(self, name, default="", hint=""):
        self._values[f"{self._group}: {name}" if self._group else str(name)] = default

    def addInputSurface(self, *args, **kwargs):
        print("Lemon Studio has no control surfaces in scripts: addInputSurface() adds nothing")

    def addGroup(self, name, *args, **kwargs):
        self._group = str(name)

    def endGroup(self):
        self._group = ""

    def getInputValue(self, name):
        if name in self._values:
            return self._values[name]
        # A control's own name does for one in a group.
        for full, value in self._values.items():
            if full.rpartition(": ")[2] == name:
                return value
        raise KeyError(f"the script has no control called {name!r}")

    def setNormalizedValue(self, name, value):
        for (full, kind, _, low, high, _, _) in self._inputs:
            if full == name:
                value = low + (high - low) * min(max(value, 0), 1)
                self._values[name] = value if kind == 0 else round(value)


class _Context:
    ticks = 0
    PPQ = 96
    isPlaying = False
    tempo = 130.0
    form = None

    def __init__(self):
        self._voices = []

    @property
    def voices(self):
        # A copy: voices end while a script goes through them.
        return list(self._voices)

    @property
    def tick(self):
        return self.ticks


context = _Context()
_now = 0


def addOutputController(name, default=0):
    _outputs.setdefault(name, float(default))
    _changed.add(name)


def setOutputController(name, value):
    if name not in _outputs:
        raise KeyError(f"the script has no output controller called {name!r}")
    if _outputs[name] != value:
        _outputs[name] = float(value)
        _changed.add(name)
