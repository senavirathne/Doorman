#!/bin/bash
# Which description of a package has macOS's Installer show only the pages that people need, and the right size?
swiftc -o look Scripts/trial/look.swift 2>/dev/null; mkdir -p shots; work=$(mktemp -d); mkdir "$work/scripts"
printf '#!/bin/bash\nexit 0\n' >"$work/scripts/postinstall"; chmod +x "$work/scripts/postinstall"
pkgbuild --quiet --nopayload --identifier com.local.trial --version 1 --scripts "$work/scripts" "$work/Doorman.pkg"
look() { perl -e 'alarm 20; exec @ARGV' ./look "$@"; }
print() { screencapture -x "shots/$1.png"; sips -Z 1300 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 55 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
check='<volume-check><allowed-os-versions><os-version min="13.0"/></allowed-os-versions></volume-check>'
try() {  # try <name> <more options> <more elements>
    echo; echo "=== $1: $2 $3"
    cat >"$work/Distribution.xml" <<XML
<?xml version="1.0" encoding="utf-8"?>
<installer-gui-script minSpecVersion="2">
    <title>Doorman</title>
    <welcome file="Welcome.html" mime-type="text/html"/>
    <conclusion file="Conclusion.html" mime-type="text/html"/>
    <options customize="never" hostArchitectures="arm64,x86_64" $2/>
    $3
    <choices-outline><line choice="doorman"/></choices-outline>
    <choice id="doorman" title="Doorman"><pkg-ref id="com.local.trial"/></choice>
    <pkg-ref id="com.local.trial" version="1" installKBytes="18432">Doorman.pkg</pkg-ref>
</installer-gui-script>
XML
    productbuild --quiet --distribution "$work/Distribution.xml" --package-path "$work" --resources App/Installer "$1.pkg"
    pkgutil --expand "$1.pkg" "$work/$1"; grep -o 'installKBytes="[0-9]*"' "$work/$1/Distribution" | head -1
    sed -i '' 's/installKBytes="0"/installKBytes="18432"/' "$work/$1/Distribution"; pkgutil --flatten "$work/$1" "$1.pkg"
    open "$1.pkg" & sleep 5
    look Installer press Continue; sleep 2
    look Installer | grep -i "“Select\|“Standard\|space\|“Installation Type”\|Button “Install\|perform"; print "$1"
    osascript -e 'tell application "Installer" to quit' >/dev/null 2>&1; sleep 2; pkill -x Installer; sleep 1
}
try only-system "" "<domains enable_localSystem=\"true\"/> $check"
try root-volume 'rootVolumeOnly="true"' "$check"
try no-check "" '<domains enable_anywhere="false" enable_currentUserHome="false" enable_localSystem="true"/>'
try plain "" "$check"
try root-no-check 'rootVolumeOnly="true"' ""
exit 0
