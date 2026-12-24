# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""The little of `importlib` that scripts and the standard library's modules use, over the program's own importer."""

import _frozen_importlib as _bootstrap
import sys


def import_module(name, package=None):
    if name.startswith("."):
        level = len(name) - len(name.lstrip("."))
        return _bootstrap._gcd_import(name[level:], package, level)
    return _bootstrap._gcd_import(name)


def reload(module):
    module.__spec__.loader.exec_module(module)
    return module


def invalidate_caches():
    pass
