#!/usr/bin/env bash
# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Runs Lemon Studio's AppImage as a user would, puts it into the applications menu and takes it out again
# (docs/installers.md):
#
#   tools/package/linux/test.sh <LemonStudio.AppImage> [plugin...]
#
# The plugins are files it has to load: a 32-bit one, say. SHOTS names a folder for a picture of the window. All of it
# happens in a home folder of the test's own. Needs xvfb, and desktop-file-utils to check the entry.
set -euo pipefail

source=$(readlink -f "$1")
shift
fails=0
check() {
    local what=$1
    shift
    if "$@"; then echo "ok    $what"; else echo "FAIL  $what"; fails=$((fails + 1)); fi
}
work=$(mktemp -d)
trap 'pkill -f "$work/" 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -p "$work/home/Downloads"
image=$work/home/Downloads/LemonStudio.AppImage
cp "$source" "$image"
chmod +x "$image"
export HOME=$work/home XDG_DATA_HOME=$work/home/.local/share XDG_CONFIG_HOME=$work/home/.config
# No FUSE in most containers.
[ -e /dev/fuse ] || export APPIMAGE_EXTRACT_AND_RUN=1

echo "== Downloaded"
check "it says its version" "$image" --version
check "it has all its parts" "$image" --check-install --online "$@"
mkdir "$work/x" && (cd "$work/x" && "$image" --appimage-extract >/dev/null)
root=$work/x/squashfs-root
check "it finds all its libraries" test -z "$(ldd "$root/usr/bin/lemonstudio" | grep 'not found' || true)"
check "it carries the 32-bit bridge" test -x "$root/usr/bin/lemonstudio-bridge32"
check "its desktop entry" desktop-file-validate "$root/lemonstudio.desktop"

echo "== In the applications menu"
check "added" "$image" --add-to-menu
new=$HOME/Applications/LemonStudio.AppImage
entry=$XDG_DATA_HOME/applications/lemonstudio.desktop
check "the AppImage moved" test -x "$new" -a ! -e "$image"
check "the entry is valid" desktop-file-validate "$entry"
check "it starts the AppImage" grep -qxF "Exec=\"$new\" %f" "$entry"
check "its icon is there" test -s "$XDG_DATA_HOME/icons/hicolor/256x256/apps/lemonstudio.png"
check "it opens .lemon files" grep -q 'lemonstudio.desktop' "$XDG_DATA_HOME/applications/mimeinfo.cache"

echo "== Its window"
xvfb-run -a -s "-screen 0 1600x900x24" bash -c '
    "$1" & sleep 25
    [ -n "${SHOTS:-}" ] && command -v import >/dev/null && mkdir -p "$SHOTS" && import -window root "$SHOTS/program.png"
    kill -0 $! && echo running >"$2"; kill $!' _ "$new" "$work/running" >"$work/log" 2>&1 || true
check "it opens and goes on running" test -s "$work/running"
[ -s "$work/running" ] || tail -20 "$work/log"

echo "== Out of the menu"
check "removed" "$new" --remove-from-menu
check "nothing is left but the AppImage" test ! -e "$entry" -a ! -e "$XDG_DATA_HOME/icons/hicolor/256x256/apps/lemonstudio.png" -a -x "$new"

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
