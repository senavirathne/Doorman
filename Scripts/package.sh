#!/bin/bash
# Puts the built programs and all they need into a folder, for people to download.
#
#   cargo build --release --target aarch64-apple-darwin --target x86_64-apple-darwin
#   Scripts/package.sh Doorman aarch64-apple-darwin x86_64-apple-darwin  # or only one of them
set -eo pipefail

folder="$1" targets=("${@:2}")
put() {  # put <program> <file>: with the code for each of the targets
    local target programs=()
    for target in "${targets[@]}"; do programs+=("target/$target/release/$1"); done
    if ((${#programs[@]} == 1)); then cp "${programs[0]}" "$2"; else lipo -create "${programs[@]}" -output "$2"; fi
}
app="$folder/Doorman.app"
mkdir -p "$app"/Contents/{MacOS,Resources}
cp App/Info.plist "$app/Contents/"
cp App/Doorman.icns "$app/Contents/Resources/"
put doorman-menu "$app/Contents/MacOS/Doorman"  # macOS shows this name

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
cp App/Unicode-license.txt "$licenses/Unicode.txt"  # for the letters that look alike
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$licenses/Rust.html"
cp -R "$licenses" "$app/Contents/Resources/"

# Asks for the fingerprint or the password. It's an app, so that macOS shows Doorman's name and icon in the question.
approval="$folder/Doorman Approval.app"
mkdir -p "$approval"/Contents/{MacOS,Resources}
cp App/Approval.plist "$approval/Contents/Info.plist"
cp App/Doorman.icns "$approval/Contents/Resources/"
put doorman-approval "$approval/Contents/MacOS/doorman-approval"
put doorman "$folder/doorman"
cp Resources/* Scripts/install.sh "$folder/"

# Without a signature, macOS shows no notifications. The hardened runtime keeps other programs from running code in these,
# and so from approving something, or from asking in Doorman's name.
for program in "$app" "$approval" "$folder/doorman"; do
    codesign --force --options runtime --sign - "$program"
done
