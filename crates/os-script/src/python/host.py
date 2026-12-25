# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""The program side of a controller script: the modules it imports, the events it gets and the jobs `os_script` runs."""

import sys

import _frozen_importlib as _bootstrap
import _lemon


class _Output:
    """Passes on whole lines; what is left of the last one follows at the end of the job."""

    encoding = "utf-8"
    rest = ""

    def write(self, text):
        lines, end, rest = (self.rest + str(text)).rpartition("\n")
        self.rest = rest
        if end:
            _lemon.write(lines + end)
        if len(rest) > 4096:
            self.flush()
        return len(text)

    def flush(self):
        rest, self.rest = self.rest, ""
        if rest:
            _lemon.write(rest)

    def isatty(self):
        return False


_output = sys.stdout = sys.stderr = _Output()


class _Finder:
    """Imports the modules Lemon Studio has the source of: its own, the script's neighbours, the standard library."""

    @staticmethod
    def find_spec(name, path=None, target=None):
        found = _lemon.source(name)
        if found is None:
            return None
        return _bootstrap.ModuleSpec(name, _Finder, origin=name.replace(".", "/") + ".py", is_package=found[1])

    @staticmethod
    def create_module(spec):
        return None

    @staticmethod
    def exec_module(module):
        text, _ = _lemon.source(module.__name__)
        module.__file__ = module.__spec__.origin
        exec(compile(text, module.__file__, "exec"), module.__dict__)


sys.meta_path.append(_Finder)

import midi  # noqa: E402

_Module = type(sys)


class eventData:
    """A MIDI message as a callback gets it. Its notes, controllers and so on are views of the three bytes."""

    def __init__(self, status=0, data1=0, data2=0, port=0, timestamp=0, sysex=None, pmeFlags=0):
        self.handled = False
        self.timestamp = timestamp
        self.status = status
        self.data1 = data1
        self.data2 = data2
        self.port = port
        self.sysex = sysex
        self.pmeFlags = pmeFlags
        self.isIncrement = False
        self.res = midi.EKRes
        kind = status & 0xF0
        if kind == midi.MIDI_PITCHBEND:
            self.inEv = data1 | data2 << 7
            self.outEv = self.inEv * midi.FromMIDI_Max // 16383
        else:
            self.inEv = data1 if kind == midi.MIDI_CHANAFTERTOUCH else data2
            self.outEv = self.inEv * midi.FromMIDI_Max // 127
        self.midiChanEx = (status & 15) + ((port + 1) << 6)

    @property
    def pmeflags(self):
        return self.pmeFlags

    @property
    def midiId(self):
        return self.status & 0xF0

    @midiId.setter
    def midiId(self, value):
        self.status = value & 0xF0 | self.status & 15

    @property
    def midiChan(self):
        return self.status & 15

    @midiChan.setter
    def midiChan(self, value):
        self.status = self.status & 0xF0 | value & 15

    @property
    def note(self):
        return self.data1

    @note.setter
    def note(self, value):
        self.data1 = value

    @property
    def velocity(self):
        return self.data2

    @velocity.setter
    def velocity(self, value):
        self.data2 = value

    @property
    def pressure(self):
        return self.data1 if self.midiId == midi.MIDI_CHANAFTERTOUCH else self.data2

    @pressure.setter
    def pressure(self, value):
        if self.midiId == midi.MIDI_CHANAFTERTOUCH:
            self.data1 = value
        else:
            self.data2 = value

    @property
    def progNum(self):
        return self.data1

    @property
    def controlNum(self):
        return self.data1

    @property
    def controlVal(self):
        return self.data2

    @property
    def pitchBend(self):
        return self.data1 | self.data2 << 7

    # Lemon Studio's own names, for `on_midi(event, daw)`.
    _KINDS = {
        0x80: "note_off", 0x90: "note_on", 0xA0: "poly_pressure", 0xB0: "control_change",
        0xC0: "program_change", 0xD0: "channel_pressure", 0xE0: "pitch_bend",
    }

    @property
    def kind(self):
        if self.midiId == midi.MIDI_NOTEON and self.data2 == 0:
            return "note_off"
        return self._KINDS.get(self.midiId, "system")

    @property
    def midi_id(self):
        return self.midiId

    @property
    def channel(self):
        return self.midiChan + 1

    @property
    def number(self):
        return 0 if self.midiId in (midi.MIDI_CHANAFTERTOUCH, midi.MIDI_PITCHBEND) else self.data1

    @property
    def value(self):
        if self.midiId == midi.MIDI_PITCHBEND:
            return self.pitchBend
        return self.pressure if self.midiId == midi.MIDI_CHANAFTERTOUCH else self.data2

    def _fields(self):
        return (
            int(self.status) & 255, int(self.data1), int(self.data2), int(self.port), int(self.inEv), int(self.outEv),
            int(self.isIncrement), float(self.res), None if self.sysex is None else bytes(self.sysex),
        )


def _plain(value):
    if isinstance(value, eventData):
        return value._fields()
    if isinstance(value, (bytearray, list)):
        return bytes(value)
    return value


def _call(name, *args):
    return _lemon.call(name, *[_plain(a) for a in args])


def _process_midi_cc(event):
    """`device.processMIDICC`: a linked control that took the message has handled the event."""
    if _call("device.processMIDICC", event):
        event.handled = True


# The names of `gamepad`'s constants, in the order of `os_app::gamepads`, which has their values.
_GAMEPAD = {
    "GAMEPAD_TYPE_": "UNKNOWN XBOX PLAYSTATION",
    "XBOX_BUTTON_": "A B X Y LB RB BACK START LEFT_STICK RIGHT_STICK UP DOWN LEFT RIGHT",
    "XBOX_AXIS_": "LEFT_STICK_X LEFT_STICK_Y RIGHT_STICK_X RIGHT_STICK_Y LEFT_TRIGGER RIGHT_TRIGGER",
    "PS_BUTTON_": "SQUARE CROSS CIRCLE TRIANGLE L1 R1 L2 R2 SELECT START LEFT_STICK RIGHT_STICK",
    "PS_AXIS_": "LEFT_X LEFT_Y RIGHT_X RIGHT_Y L2 R2",
    "PS_POV_": "CENTERED UP RIGHT DOWN LEFT",
}


def _install():
    """Makes the modules of `api.txt`, with each function's parameters and defaults."""
    scope = dict(vars(midi), _call=_call)
    for line in _lemon.api().splitlines():
        head, _, _ = line.partition(" -> ")
        name, _, params = head.partition("(")
        module, _, function = name.partition(".")
        params = params[:-1]
        names = [p.partition("=")[0].strip() for p in params.split(",") if p.strip()]
        made = {}
        exec(f"def {function}({params}): return _call({', '.join([repr(name)] + names)})", scope, made)
        if module not in sys.modules:
            sys.modules[module] = _Module(module)
        setattr(sys.modules[module], function, made[function])
    sys.modules["device"].processMIDICC = _process_midi_cc
    gamepad = sys.modules["gamepad"]
    for prefix, names in _GAMEPAD.items():
        for value, name in enumerate(names.split()):
            setattr(gamepad, prefix + name, value)
    gamepad.XBOX_BUTTON_SELECT = gamepad.XBOX_BUTTON_BACK


_install()
import device  # noqa: E402
import transport  # noqa: E402


class _Daw:
    """The `daw` of `on_midi(event, daw)`, Lemon Studio's short form."""

    def __init__(self):
        self.state = {}

    has_output = property(lambda self: bool(device.isAssigned()))

    def play(self):
        if not transport.isPlaying():
            transport.start()

    def stop(self):
        transport.stop()

    def toggle_play(self):
        self.stop() if transport.isPlaying() else self.play()

    def send_message(self, midi_id, channel, data1, data2=0):
        if not 1 <= channel <= 16:
            raise ValueError("A MIDI channel is from 1 to 16")
        device.midiOutMsg(midi_id, channel - 1, data1, data2)

    def send_cc(self, channel, number, value):
        self.send_message(0xB0, channel, number, value)

    def send_note(self, channel, note, velocity, on=True):
        self.send_message(0x90 if on else 0x80, channel, note, velocity)


_daw = _Daw()
device.state = _daw.state
_script = _Module("__main__")
_scope = _script.__dict__

_AFTER = {
    midi.MIDI_NOTEOFF: "OnNoteOff",
    midi.MIDI_NOTEON: "OnNoteOn",
    midi.MIDI_KEYAFTERTOUCH: "OnKeyPressure",
    midi.MIDI_CONTROLCHANGE: "OnControlChange",
    midi.MIDI_PROGRAMCHANGE: "OnProgramChange",
    midi.MIDI_CHANAFTERTOUCH: "OnChannelPressure",
    midi.MIDI_PITCHBEND: "OnPitchBend",
}


def _midi(status, data1, data2, port, timestamp, sysex, flags):
    """A message through the callbacks, in order, until one handles it: what it is afterwards, and whether one did."""
    event = eventData(status, data1, data2, port, timestamp, sysex, flags)
    chain = ["OnMidiIn"]
    if sysex is not None:
        chain += ["OnSysEx"]
    else:
        chain += ["on_midi", "OnMidiMsg", None]
    for name in chain:
        if name is None:
            # What the message is now: an earlier callback may have changed it.
            name = _AFTER.get(event.midiId)
            if name == "OnNoteOn" and event.data2 == 0:
                name = "OnNoteOff"
        function = _scope.get(name)
        if callable(function):
            function(event, _daw) if name == "on_midi" else function(event)
            if event.handled:
                break
    return (bool(event.handled),) + event._fields()


def _load(text, file):
    sys.modules["__main__"] = _script
    _script.__file__ = file
    exec(compile(text, file, "exec"), _scope)
    return tuple(n for n, f in _scope.items() if callable(f) and (n.startswith("On") or n == "on_midi"))


def _evaluate(text):
    """A line typed in the script window: its value's text, or None for a statement."""
    try:
        code = compile(text, "<input>", "eval")
    except SyntaxError:
        exec(compile(text, "<input>", "exec"), _scope)
        return None
    value = eval(code, _scope)
    return None if value is None else repr(value)


def run(job, *args):
    try:
        return _run(job, *args)
    finally:
        _output.flush()


def _run(job, *args):
    if job == "@midi":
        return _midi(*args)
    if job == "@load":
        return _load(*args)
    if job == "@eval":
        return _evaluate(*args)
    function = _scope.get(job)
    if callable(function):
        function(*args)
    return None
