#!/bin/bash
uid=$(id -u); mkdir -p shots; tools=/Library/PrivilegedHelperTools; app=$tools/Doorman.app
ls -lde / /Library $tools /Applications "/Library/Application Support" 2>&1
sudo mkdir -p $app/Contents/MacOS $app/Contents/Resources
swiftc -O -o Doorman Scripts/trial/approve.swift || exit 1
cat >Info.plist <<PLIST
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleExecutable</key><string>Doorman</string><key>CFBundleIdentifier</key><string>com.local.doorman.approval</string><key>CFBundleName</key><string>Doorman</string><key>CFBundleDisplayName</key><string>Doorman</string><key>CFBundleIconFile</key><string>Doorman</string><key>CFBundlePackageType</key><string>APPL</string><key>CFBundleShortVersionString</key><string>0.7</string><key>LSUIElement</key><true/></dict></plist>
PLIST
sudo cp Info.plist $app/Contents/; sudo cp App/Doorman.icns $app/Contents/Resources/; sudo cp Doorman $app/Contents/MacOS/
sudo codesign --force --options runtime --sign - $app; sudo chown -R root:wheel $tools; sudo chmod -R go-w $app; codesign -dv $app 2>&1 | head -6
tool=$app/Contents/MacOS/Doorman
echo "=== the right"; security authorizationdb read com.local.doorman.change 2>&1 | head -3; echo "as root:"; sudo $tool; echo "as the user:"; $tool
print() { sips -Z 1200 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 60 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
texts() { osascript -e 'tell application "System Events" to tell process "coreautha" to get {count of windows, size of window 1, value of every static text of window 1, name of every button of window 1}' 2>&1 | cut -c1-600; }
ask() {  # ask <name> <text>
    echo "=== $1"; printf '%s' "$2" | sudo launchctl asuser "$uid" "$tool" "$uid" >"$1.out" 2>&1 & process=$!
    sleep 5; texts; screencapture -x "shots/$1.png"
}
lines() { for i in $(seq 1 "$1"); do echo "$i. block /Applications/Some App.app at host$i.example.com"; done; }
ask 1-one "block curl at example.com, for every app."; echo "- Escape"; osascript -e 'tell application "System Events" to key code 53'; sleep 2; cat 1-one.out; print 1-one
for n in 12 25 40 80; do ask 2-lines-$n "make these $n changes for claude (zsh, Terminal):"$'\n'"$(lines $n)"; sudo pkill -f "$tool"; sleep 2; echo "- after the end of the helper:"; texts; cat 2-lines-$n.out; print 2-lines-$n; done
ask 3-long "block $(printf 'very-long-name-%.0s' {1..20}).example.com for every app."; sudo pkill -f "$tool"; sleep 1; print 3-long
echo "=== allowed by the policy"; sudo security authorizationdb write com.local.doorman.change allow; sudo $tool; $tool; security authorizationdb read com.local.doorman.change 2>/dev/null | grep -A1 "class\|rule" | head -8
sudo security authorizationdb remove com.local.doorman.change; sudo $tool
echo "=== somebody who isn't logged in"; sudo launchctl print gui/$uid >/dev/null 2>&1; echo "gui/$uid: $?"; sudo launchctl print gui/499 >/dev/null 2>&1; echo "gui/499: $?"
exit 0
