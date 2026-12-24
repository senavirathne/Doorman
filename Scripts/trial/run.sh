#!/bin/bash
# What macOS shows when root asks the logged-in user for approval, and whether a test can answer.
me=$(id -un); uid=$(id -u); mkdir -p shots; sudo mkdir -p /Library/PrivilegedHelperTools
swiftc -O -o approve Scripts/trial/approve.swift || exit 1
codesign --force --options runtime --sign - approve; sudo install -o root -g wheel -m 755 approve /Library/PrivilegedHelperTools/doorman-approve
tool=/Library/PrivilegedHelperTools/doorman-approve
sw_vers; bioutil -r 2>&1 | head -5; dscl . -read /Users/$me AuthenticationAuthority 2>&1 | cut -c1-300 | head -3
dialogs() { ps -axo pid,user,comm | grep -i "coreaut\|SecurityAgent\|LocalAuthentication" | grep -v grep; osascript -e 'tell application "System Events" to get {name, name of every window} of (every process whose name contains "auth" or name contains "Security" or name contains "doorman")' 2>&1 | cut -c1-400; }
print() { sips -Z 900 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 60 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
try() {  # try <name> <text> <command...>
    echo "=== $1"; local name=$1 text=$2; shift 2
    printf '%s' "$text" | "$@" >"$name.out" 2>&1 & local process=$!
    sleep 7; dialogs; screencapture -x "shots/$name.png"; echo "--- so far:"; cat "$name.out"
}
stop() { sudo pkill -f doorman-approve; sudo pkill -x coreautha; sudo pkill -x SecurityAgent; sleep 2; echo "--- at the end:"; cat "$1.out"; print "$1"; }
long=$'do this:\nblock /usr/bin/curl example.com\nallow "/Applications/Web Browser.app"\nprofile Travel\nslow "*" streaming to 1.1 Mbit/s\nlimit Default 1 GB a day\nadd-blocklist Gambling\noff\non\nremove-profile Work\nkind Default ask\nblock /usr/bin/nc *\nblock /Applications/Mail.app tracker.example\nAsked by claude, zsh, Terminal'
as_user=(sudo launchctl asuser "$uid" sudo -u "$me" "$tool")
try 1-as-user "block curl." "$tool" 2; stop 1-as-user
try 2-from-root "$long" "${as_user[@]}" 2; stop 2-from-root
try 3-biometrics "block curl." "${as_user[@]}" 1; stop 3-biometrics
try 4-root-itself "block curl." sudo launchctl asuser "$uid" "$tool" 2; stop 4-root-itself
# Without the user's session
printf 'block curl.' | sudo sudo -u "$me" "$tool" 2 >5-no-session.out 2>&1 & sleep 6; screencapture -x shots/5-no-session.png; stop 5-no-session
echo "=== can a test answer?"; sudo dscl . -passwd /Users/$me "Trial-1234" 2>&1 || sudo sysadminctl -resetPasswordFor "$me" -newPassword "Trial-1234" 2>&1 | tail -2
dscl . -authonly "$me" "Trial-1234" && echo "the password is set"
try 6-typed "block curl." "${as_user[@]}" 2
osascript -e 'tell application "System Events" to keystroke "Trial-1234"' -e 'delay 1' -e 'tell application "System Events" to key code 36' 2>&1; sleep 4; echo "--- after typing:"; cat 6-typed.out; screencapture -x shots/6b-typed.png; stop 6-typed; print 6b-typed
# The classic way, with a right of its own whose text only root can set
cat >right.plist <<PLIST
<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>class</key><string>user</string><key>group</key><string>admin</string><key>allow-root</key><false/><key>shared</key><false/><key>timeout</key><integer>0</integer><key>default-prompt</key><dict><key>en</key><string>Doorman will block curl.</string><key>English</key><string>Doorman will block curl.</string></dict></dict></plist>
PLIST
sudo security authorizationdb write com.local.doorman.trial <right.plist; sudo security authorizationdb read com.local.doorman.trial 2>/dev/null | head -40
try 7-right "" sudo launchctl asuser "$uid" security authorize -u com.local.doorman.trial; stop 7-right
