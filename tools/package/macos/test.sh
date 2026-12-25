#!/usr/bin/env bash
# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Installs Lemon Studio from its .dmg as a user would, runs it, and checks its parts (docs/installers.md):
#
#   tools/package/macos/test.sh <LemonStudio.dmg> <arm64|x86_64|universal> [plugin...]
#
# The plugins are files the installed copy has to load: one built for Intel, say. SHOTS names a folder for pictures of
# the windows. The app goes to a folder of the test's own and is deleted at the end.
set -euo pipefail

dmg=$1 arch=$2
shift 2
fails=0
check() {
    local what=$1
    shift
    if "$@"; then echo "ok    $what"; else echo "FAIL  $what"; fails=$((fails + 1)); fi
}
shot() {
    [ -n "${SHOTS:-}" ] || return 0
    mkdir -p "$SHOTS"
    screencapture -x "$SHOTS/$1.png" 2>/dev/null || echo "no picture of $1"
}
work=$(mktemp -d)
mnt=""
cleanup() {
    pkill -f "$work/Applications" 2>/dev/null || true
    [ -n "$mnt" ] && hdiutil detach "$mnt" -quiet -force 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

echo "== The disk image"
check "its checksum" hdiutil verify -quiet "$dmg"
mnt=$(hdiutil attach -readonly -noautoopen "$dmg" | awk -F'\t' '/\/Volumes\// { print $NF; exit }')
app=$(find "$mnt" -maxdepth 1 -name '*.app' | head -n 1)
name=$(basename "$app")
check "it holds the app" test -d "$app"
check "it links to Applications" test "$(readlink "$mnt/Applications")" = /Applications
check "its window's picture" test -s "$mnt/.background/background.tiff"
check "Finder laid its window out" test -s "$mnt/.DS_Store"
open "$mnt" && sleep 4
shot disk-image

echo "== The app, dragged out of it"
mkdir -p "$work/Applications"
ditto "$app" "$work/Applications/$name"
# "Resource busy" while macOS is still reading the volume.
for try in 1 2 3 4 5 6; do hdiutil detach "$mnt" -force && break; sleep $((try * 2)); done
mnt=""
app="$work/Applications/$name"
exe="$app/Contents/MacOS/lemonstudio"
plist() { /usr/libexec/PlistBuddy -c "Print $1" "$app/Contents/Info.plist"; }
check "its signature" codesign --verify --deep --strict "$app"
archs=$arch
[ "$arch" = universal ] && archs="x86_64 arm64"
check "built for $archs" test "$(lipo -archs "$exe" | tr ' ' '\n' | sort)" = "$(echo "$archs" | tr ' ' '\n' | sort)"
check "a valid Info.plist" plutil -lint -s "$app/Contents/Info.plist"
check "it opens .lemon files" test "$(plist UTExportedTypeDeclarations:0:UTTypeTagSpecification:public.filename-extension:0)" = lemon
check "it opens .flp files" test "$(plist CFBundleDocumentTypes:0:CFBundleTypeExtensions:0)" = flp
# Every library it needs is macOS's own.
libraries() { ! otool -L "$app"/Contents/MacOS/* | grep '^[[:space:]]' | grep -vE '^[[:space:]]+(/usr/lib|/System/Library)/'; }
check "it needs only macOS's libraries" libraries
if [ "$arch" = arm64 ]; then
    check "it carries the Intel program" test "$(lipo -archs "$app/Contents/MacOS/lemonstudio-intel")" = x86_64
fi
if [ "$arch" != arm64 ] || [ "$(uname -m)" = arm64 ]; then
    export OPENSTUDIO_USER_DIR=$work/user
    check "it says its version" "$exe" --version
    check "it has all its parts" "$exe" --check-install --online "$@"
    check "it opens" open -n "$app" --env OPENSTUDIO_USER_DIR="$work/user"
    sleep 25
    shot program
    check "it goes on running" pgrep -qf "$exe"
else
    echo "built for another processor than this Mac's: not run"
fi

[ "$fails" -eq 0 ] || { echo "$fails failed"; exit 1; }
echo "all passed"
