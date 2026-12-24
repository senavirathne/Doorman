#!/bin/bash
# Makes Doorman.pkg out of the folder from package.sh, for macOS's Installer. install.sh does the work there too, so both
# ways end the same.
#
#   Scripts/installer.sh Doorman Doorman.pkg
set -eo pipefail

folder="$1" installer="$2"
version=$(plutil -extract CFBundleShortVersionString raw "$folder/Doorman.app/Contents/Info.plist")
kilobytes=$(du -sk "$folder" | cut -f1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cp -R "$folder" "$work/scripts"
mv "$work/scripts/install.sh" "$work/scripts/postinstall"  # this name has the Installer run it, as root
pkgbuild --nopayload --identifier com.local.doorman --version "$version" --scripts "$work/scripts" "$work/Doorman.pkg"
sed "s/VERSION/$version/; s/KILOBYTES/$kilobytes/" App/Installer/Distribution.xml >"$work/Distribution.xml"
productbuild --distribution "$work/Distribution.xml" --package-path "$work" --resources App/Installer "$installer"
