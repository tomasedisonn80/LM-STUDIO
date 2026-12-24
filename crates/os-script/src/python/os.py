# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""The little of `os` that the standard library's own modules need. Files, processes and the environment are out of a
script's reach."""

import _random

name = "lemon"
sep = "/"
linesep = "\n"
_source = _random.Random()


def urandom(size):
    return _source.getrandbits(size * 8).to_bytes(size, "little") if size else b""


def fspath(path):
    return path


def getpid():
    return 0
