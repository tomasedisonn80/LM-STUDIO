#!/usr/bin/env bash
# Copyright (C) 2026 Lemon Studio contributors
# SPDX-License-Identifier: GPL-3.0-or-later
# This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

# Signs what the macOS build made with an Apple Developer ID and has Apple notarize it, so that macOS opens it without
# asking (docs/releasing.md):
#
#   tools/package/macos/sign.sh <.app | .dmg | .vst3 | .clap>...
#
# Without the settings below it does nothing: the ad hoc signature stays, and the release's steps past Gatekeeper with it.
#
#   MACOS_CERTIFICATE            the "Developer ID Application" certificate with its key: a .p12 file, base64
#   MACOS_CERTIFICATE_PASSWORD   the .p12's password
#   APPLE_API_KEY                an App Store Connect API key: the .p8 file's text
#   APPLE_API_KEY_ID, APPLE_API_ISSUER   its ID and its issuer's
set -euo pipefail

if [ -z "${MACOS_CERTIFICATE:-}" ]; then
    echo "no Apple certificate (MACOS_CERTIFICATE): left as it is"
    exit 0
fi
: "${MACOS_CERTIFICATE_PASSWORD:?}" "${APPLE_API_KEY:?}" "${APPLE_API_KEY_ID:?}" "${APPLE_API_ISSUER:?}"
here=$(cd "$(dirname "$0")" && pwd)
work=$(mktemp -d)
keychain=$work/sign.keychain-db
before=$(security list-keychains -d user | tr -d '"')
cleanup() {
    # shellcheck disable=SC2086  # a list of paths macOS makes, without spaces
    security list-keychains -d user -s $before || true
    security delete-keychain "$keychain" 2>/dev/null || true
    rm -rf "$work"
}
trap cleanup EXIT
umask 077
printf '%s' "$MACOS_CERTIFICATE" | base64 --decode >"$work/certificate.p12"
printf '%s\n' "$APPLE_API_KEY" >"$work/key.p8"

password=$(uuidgen)
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 21600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
security import "$work/certificate.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >/dev/null
security set-key-partition-list -S apple-tool:,apple: -s -k "$password" "$keychain" >/dev/null
# shellcheck disable=SC2086
security list-keychains -d user -s "$keychain" $before
identity=$(security find-identity -v -p codesigning "$keychain" | awk '/Developer ID Application/ { print $2; exit }')
[ -n "$identity" ] || { echo "the certificate is no Developer ID Application one" >&2; exit 1; }

sign() { codesign --force --timestamp --sign "$identity" --keychain "$keychain" "$@"; }
mkdir "$work/submit"
for item; do
    case "$item" in
        *.app)
            # Code inside a bundle is signed before the bundle.
            for program in "$item"/Contents/MacOS/*; do
                sign --options runtime --entitlements "$here/entitlements.plist" "$program"
            done
            sign --options runtime --entitlements "$here/entitlements.plist" "$item"
            ;;
        *.dmg) sign "$item" ;;
        *) sign --options runtime "$item" ;;
    esac
    codesign --verify --strict "$item"
    ditto "$item" "$work/submit/$(basename "$item")"
done

# All of them in one submission; Apple's log says why when it refuses.
ditto -c -k "$work/submit" "$work/submit.zip"
key=(--key "$work/key.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER")
xcrun notarytool submit "$work/submit.zip" "${key[@]}" --wait --timeout 60m --output-format json >"$work/result.json"
status=$(plutil -extract status raw "$work/result.json")
if [ "$status" != Accepted ]; then
    xcrun notarytool log "$(plutil -extract id raw "$work/result.json")" "${key[@]}" >&2 || true
    echo "Apple's notary answered $status" >&2
    exit 1
fi
for item; do xcrun stapler staple -q "$item"; done
echo "signed and notarized: $*"
