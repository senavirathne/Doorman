#!/bin/bash
# Puts the built programs and all they need into a folder, for people to download.
#
#   cargo build --release && Scripts/package.sh Doorman
set -eo pipefail

folder="$1"
app="$folder/Doorman.app"
mkdir -p "$app"/Contents/{MacOS,Resources}
cp App/Info.plist "$app/Contents/"
cp App/Doorman.icns "$app/Contents/Resources/"
cp target/release/doorman-menu "$app/Contents/MacOS/"
codesign --force --sign - "$app"  # without a signature, macOS shows no notifications
cp target/release/doorman Resources/* Scripts/{install,uninstall}.sh "$folder/"
