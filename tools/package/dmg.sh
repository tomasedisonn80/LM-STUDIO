#!/usr/bin/env bash
# Copyright (C) 2026 ItsAlphaNeon
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Packs Lemon Studio's .app as the macOS download (docs/installers.md): a .dmg that opens a Finder window in Pith, the
# app on the left, Applications on the right, an arrow between them and, under them, how to open it the first time.
#
#   tools/package/dmg.sh <Lemon Studio.app> <out.dmg> [nightly]
#
# An app notarized by Apple (macos/sign.sh) opens without those steps, and its window leaves them out.
#
# Needs only macOS: hdiutil makes the disk image, and Finder lays out its window (AppleScript), which stores the layout
# in the image's .DS_Store. The art is tools/package/art.py's, kept in the repository (macos/art/<channel>), drawn for a
# window of 660 x 440 points with the icons at (170, 198) and (490, 198), and the note at (554, 54): change those there and here together.
#
# Finder lays the window out only where it can run: on a Mac with someone logged in, or a CI runner, which has Finder.
# Where it can't, the .dmg is still made, with Finder's plain window, and a warning says so.
set -euo pipefail

if [ $# -lt 2 ] || [ $# -gt 3 ]; then
    echo "usage: $0 <Lemon Studio.app> <out.dmg> [nightly]" >&2
    exit 2
fi
app=$1
out=$2
channel=stable
[ "${3:-}" = nightly ] && channel=nightly
name="Lemon Studio"
[ "$channel" = nightly ] && name="Lemon Studio Nightly"
here=$(cd "$(dirname "$0")" && pwd)
art=$here/macos/art/$channel
appname=$(basename "$app")

work=$(mktemp -d)
mnt=""
dev=""
cleanup() {
    [ -n "$dev" ] && hdiutil detach "$dev" -quiet -force 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT

# hdiutil fails with "Resource busy" while macOS is still reading a new volume (Finder, Spotlight, the malware scan): it
# gets several tries, and says why the last one failed. For the commands that can simply be run again.
again() {
    local try
    for try in 1 2 3 4 5 6 7; do
        "$@" >"$work/again.log" 2>&1 && return 0
        sleep $((try * 2))
    done
    echo "failed 7 times: $*" >&2
    cat "$work/again.log" >&2
    return 1
}

# What the window holds. Names starting with a dot are hidden by Finder.
stage=$work/stage
mkdir -p "$stage/.background"
ditto "$app" "$stage/$appname"
ln -s /Applications "$stage/Applications"
# One picture for both kinds of screen: Finder picks the 2x one on a Retina screen.
picture=background
notarized=false
if xcrun stapler validate "$app" >/dev/null 2>&1; then
    notarized=true
    picture=notarized
fi
tiffutil -cathidpicheck "$art/$picture.png" "$art/$picture@2x.png" -out "$stage/.background/background.tiff" >/dev/null
icns=$(find "$app/Contents/Resources" -maxdepth 1 -name '*.icns' | head -n 1)
[ -n "$icns" ] && cp "$icns" "$stage/.VolumeIcon.icns"
$notarized || cat >"$stage/How to open.txt" <<TXT
How to open $name the first time

$name isn't notarized by Apple (that needs a paid Apple developer account the project doesn't have), so macOS stops
it the first time it is opened.

1. Drag $name to Applications (in this window).
2. Open it from Applications. macOS says it can't check it: choose Done.
3. Open System Settings, then Privacy & Security. Near the bottom, next to "$name" was blocked, choose Open Anyway,
   and then Open.

Or, instead of 2 and 3, paste this into Terminal and press Return:

    xattr -dr com.apple.quarantine "/Applications/$appname"

After that it opens like any other app.

Its plugins for other DAWs (VST3 and CLAP) aren't in here: they're the release's plugin download.
TXT

# A writable image to lay out, made into the compressed one at the end. The volume's name is the window's title.
rw=$work/rw.dmg
size=$(( $(du -sm "$stage" | cut -f1) + 40 ))
again hdiutil create -ov -srcfolder "$stage" -volname "$name" -fs HFS+ -format UDRW -size "${size}m" "$rw"
attached=$(hdiutil attach -readwrite -noverify -noautoopen "$rw")
# The image's whole disk (the first line), which has to go before the image can be read again: the volume can be
# unmounted while the disk is still attached, and then `convert` says "Resource temporarily unavailable".
dev=$(awk 'NR == 1 { print $1 }' <<<"$attached")
mnt=$(awk -F'\t' '/\/Volumes\// { print $NF; exit }' <<<"$attached")
disk=$(basename "$mnt")

# The custom volume icon (the app's), where SetFile is there to switch it on (Xcode's command line tools).
if [ -f "$mnt/.VolumeIcon.icns" ] && command -v SetFile >/dev/null; then
    SetFile -a C "$mnt"
fi

# Finder moves every icon down when one is nearer the top than 54, and shows a scroll bar when one is nearer the right
# edge than 106.
# The window: no toolbar, the background, the icons on their wells and the note top right, out of the drag's way. The
# bounds are the window's frame, so its height is the picture's plus Finder's title bar.
note="set position of item \"How to open.txt\" of container window to {554, 54}"
$notarized && note=""
layout() {
    osascript <<APPLESCRIPT
tell application "Finder"
    tell disk "$disk"
        open
        set current view of container window to icon view
        set toolbar visible of container window to false
        set statusbar visible of container window to false
        set bounds of container window to {200, 120, 860, 588}
        set opts to the icon view options of container window
        set arrangement of opts to not arranged
        set icon size of opts to 80
        set text size of opts to 13
        set background picture of opts to file ".background:background.tiff"
        set position of item "$appname" of container window to {170, 198}
        set position of item "Applications" of container window to {490, 198}
        $note
        close
        open
        update without registering applications
        delay 2
        close
    end tell
end tell
APPLESCRIPT
}
if ! layout; then
    echo "warning: Finder couldn't lay out the window; the .dmg has Finder's plain window" >&2
fi
# Finder writes the .DS_Store when it gets round to it.
for _ in 1 2 3 4 5 6 7 8 9 10; do [ -f "$mnt/.DS_Store" ] && break; sleep 1; done
chmod -Rf go-w "$mnt" || true
sync
unmount() {
    hdiutil detach "$dev" || hdiutil detach "$dev" -force || true
    ! hdiutil info | grep -Fq "$rw_name"
}
rw_name=${work##*/}/rw.dmg
if ! again unmount; then
    hdiutil info >&2
    exit 1
fi
mnt=""
dev=""

rm -f "$out"
again hdiutil convert "$rw" -ov -format UDZO -imagekey zlib-level=9 -o "$out"
echo "$out"
