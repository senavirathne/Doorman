#!/bin/bash
# Puts the built programs and all they need into a folder, for people to download.
#
#   target=aarch64-apple-darwin  # or x86_64-apple-darwin
#   cargo build --release --target $target && Scripts/package.sh Doorman $target
set -eo pipefail

folder="$1"
programs="target/$2/release"
app="$folder/Doorman.app"
mkdir -p "$app"/Contents/{MacOS,Resources}
cp App/Info.plist "$app/Contents/"
cp App/Doorman.icns "$app/Contents/Resources/"
cp "$programs/doorman-menu" "$app/Contents/MacOS/Doorman"  # macOS shows this name

# Where addresses are, from https://github.com/sapics/ip-location-db, in the public domain
lists=https://github.com/sapics/ip-location-db/releases/download
for list in server-country-ipv{4,6}.csv; do
    curl --silent --show-error --fail --location --retry 3 --output "target/$list" "$lists/latest/$list"
    checksum=$(curl --silent --show-error --fail --location --retry 3 "$lists/checksum/$list.sha256")
    echo "${checksum%% *}  target/$list" | shasum --algorithm 256 --check
done
Scripts/countries.py target/server-country-ipv{4,6}.csv "$app/Contents/Resources/countries"

# Every copy has to bring the licenses along: the download, and the app that it installs.
licenses="$folder/Licenses"
mkdir -p "$licenses"
cp LICENSE "$licenses/Doorman.txt"
Scripts/licenses.py >"$licenses/Libraries.txt"
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$licenses/Rust.html"
cp -R "$licenses" "$app/Contents/Resources/"

# Without a signature, macOS shows no notifications. The hardened runtime keeps other programs from running code in the
# app, which may change rules without a password.
codesign --force --options runtime --sign - "$app"
cp "$programs/doorman" Resources/* Scripts/{install,uninstall}.sh "$folder/"
