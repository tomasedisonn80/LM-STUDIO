# Copyright (C) 2026 OpenAI
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""Runs a script of Lemon Note Script: `load` starts it, `block` takes it through a stretch of time."""

import _lemon
import flvfx

_scope = {"__name__": "__main__", "__builtins__": __builtins__}
_coming = {}


def load(text):
    exec(compile(text, "script", "exec"), _scope)
    create = _scope.get("createDialog")
    form = create() if callable(create) else None
    if not isinstance(form, flvfx.ScriptDialog):
        form = flvfx.ScriptDialog()
    flvfx.context.form = form
    _lemon.call("form", form.description, tuple(form._inputs))


def _on(name, *args):
    function = _scope.get(name)
    if callable(function):
        function(*args)


def _voice(voice, note, velocity, pan, fcut, fres, color, pitch):
    voice.note, voice.velocity, voice.pan, voice.fcut, voice.fres, voice.color, voice.finePitch = float(note), velocity, pan, fcut, fres, color, pitch


def block(tempo, playing, values, steps):
    """`steps` in order: (frame, 0, tick), (frame, 1, id, note...) for a start or a change, (frame, 2, id) for an end."""
    context = flvfx.context
    context.tempo, context.isPlaying = tempo, playing
    for (name, kind, _, low, high, _, _), value in zip(context.form._inputs, values):
        value = low + (high - low) * value
        context.form._values[name] = value if kind == 0 else round(value)
    for step in steps:
        flvfx._now = step[0]
        if step[1] == 0:
            context.ticks = step[2]
            _on("onTick")
            for voice in context.voices:
                voice._update()
                if voice._left > 0:
                    voice._left -= 1
                    if voice._left == 0:
                        voice.release()
        elif step[1] == 1:
            known = _coming.get(step[2])
            voice = known or flvfx.Voice()
            _voice(voice, *step[3:])
            if known is None:
                _coming[step[2]] = voice
                _on("onTriggerVoice", voice)
        else:
            voice = _coming.pop(step[2], None)
            if voice is not None:
                _on("onReleaseVoice", voice)
    sent = tuple(flvfx._sent)
    flvfx._sent.clear()
    outputs = tuple(flvfx._outputs.values()) if flvfx._changed else ()
    flvfx._changed.clear()
    _lemon.call("sent", sent, outputs)
