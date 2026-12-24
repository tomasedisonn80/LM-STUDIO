#!/usr/bin/env bash
# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Downloads appimagetool to <file>: a fixed version with its checksum, as what it makes goes into releases that installed
# copies trust.
set -euo pipefail
curl -fsSL -o "$1" https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
echo "ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0  $1" | sha256sum -c -
chmod +x "$1"
