# Copyright (C) 2026 tomasedisonn80
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

"""`importlib.machinery` for the standard library's modules: there are no module files to look for."""

from _frozen_importlib import BuiltinImporter, FrozenImporter, ModuleSpec

SOURCE_SUFFIXES = [".py"]
BYTECODE_SUFFIXES = []
EXTENSION_SUFFIXES = []


class SourceFileLoader:
    pass


class ExtensionFileLoader:
    pass


def all_suffixes():
    return list(SOURCE_SUFFIXES)
