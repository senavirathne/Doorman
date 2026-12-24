#!/bin/bash
# Tries Doorman.pkg on a real Mac, as someone does who has downloaded it: Scripts/trial/run.sh Doorman.pkg
installer="$HOME/Downloads/Doorman.pkg"; mkdir -p ~/Downloads shots; cp "$1" "$installer"
swiftc -o look Scripts/trial/look.swift 2>/dev/null; swiftc -o ui Scripts/ui.swift 2>/dev/null
step() { echo; echo "=== $*"; }
look() { perl -e 'alarm 25; exec @ARGV' ./look "$@" | head -${lines:-45}; }
print() { screencapture -x "shots/$1.png"; sips -Z 1300 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 55 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
password() { sudo perl -e 'open F, "/etc/kcpassword"; binmode F; read F, $text, 100; @key = (0x7D, 0x89, 0x52, 0x23, 0xD2, 0xBC, 0xDD, 0xEA, 0xA3, 0xB9, 0x1F);
        for (split //, $text) { $letter = ord($_) ^ $key[$i++ % 11]; last unless $letter; print chr $letter }'; }
type_password() { osascript -e "tell application \"System Events\" to keystroke \"$(password)\"" -e 'tell application "System Events" to key code 36' >/dev/null; }
question() { perl -e 'alarm 10; exec @ARGV' osascript -e "tell application \"System Events\" to get value of static texts of window 1 of process \"${1:-coreautha}\"" 2>&1 | cut -c1-300; }
asked() { for _ in {1..45}; do for by in coreautha SecurityAgent; do question $by | grep -q "$1" && { question $by; return; }; done; sleep 1; done; echo "  nobody has asked: $1"; }
shows() { for _ in {1..45}; do lines=400 look "$1" | grep -q "$2" && return; sleep 1; done; echo "  no $2 in $1"; }
state() { pgrep -fl "doorman run" || echo "  no firewall"; pgrep -lx Doorman || echo "  no door"; }
leftovers() { sudo find /Applications /Library /usr/local/bin ~/Library /private/{etc,var/db,var/run} -maxdepth 5 -iname "*doorman*" 2>/dev/null | sed 's/^/  left: /'; }
dark() { osascript -e "tell application \"System Events\" to tell appearance preferences to set dark mode to $1"; }

step "the file"; ls -l "$installer"; pkgutil --check-signature "$installer"; pkgutil --expand "$installer" expanded; sed 's/^/  /' expanded/Distribution; ls -la expanded/Doorman.pkg/Scripts | cut -c1-120
spctl --status; spctl --assess --verbose=2 --type install "$installer"
step "as a browser saves it"; xattr -w com.apple.quarantine "0083;$(printf %x "$(date +%s)");Safari;$(uuidgen)" "$installer"
spctl --status | grep -q disabled && { sudo spctl --global-enable; spctl --status; }
open "$installer" & sleep 6; print 1-opened; look CoreServicesUIAgent; look Installer
step "Done, then System Settings"; look CoreServicesUIAgent press Done || look CoreServicesUIAgent press OK; sleep 1
open "x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Security"; sleep 7; lines=70 look "System Settings" | grep -i "doorman\|anyway\|allow app" ; print 2-settings
look "System Settings" press "Open Anyway"; sleep 3; print 3-anyway; look CoreServicesUIAgent; question SecurityAgent; question
step "Open Anyway"; look CoreServicesUIAgent press "Open Anyway"; asked "Privacy & Security"; type_password; shows Installer Welcome
osascript -e 'tell application "System Settings" to quit' >/dev/null 2>&1
step "the Installer"; pgrep -x Installer >/dev/null || { echo "  it didn't open, so without the browser's mark"; xattr -d com.apple.quarantine "$installer"; open "$installer" & sleep 6; }
look Installer; print 4-welcome; look Installer press Continue; shows Installer "Button “Install”"; look Installer; print 5-install; look Installer press Install; asked "install new software"; type_password; shows Installer "Button “Close”"; look Installer; print 6-end; state
look Installer press Close; sleep 3; look Installer; print 7-close; look Installer press Keep; sleep 1; osascript -e 'tell application "Installer" to quit' >/dev/null 2>&1
grep -i doorman /var/log/install.log | tail -12 | cut -c1-220; pkgutil --pkgs | grep -i doorman; lipo -info /usr/local/bin/doorman
step "in the dark"; dark true; xattr -d com.apple.quarantine "$installer" 2>/dev/null; open "$installer" & sleep 5; print 8-dark; osascript -e 'tell application "Installer" to quit' >/dev/null 2>&1; dark false
step "the Settings of Doorman"; doorman set mode advanced; /usr/bin/curl -so /dev/null https://www.iana.org; open /Applications/Doorman.app; sleep 4
page() { ./ui "$(pgrep -x Doorman)" window "$@" | cut -c1-200; }; page Settings press; sleep 2; page "Uninstall Doorman…" show; sleep 1; print 9-settings
leftovers; page "Uninstall Doorman…" press; sleep 5; question; print 10-question; type_password; sleep 8; state; leftovers; print 11-gone; ls /etc/doorman* 2>/dev/null
step "from Terminal, while the firewall is off"; sudo installer -pkg "$installer" -target / | tail -1; sleep 4; sudo doorman quit; sleep 1; state
doorman uninstall everything >out.txt 2>&1 & asking=$!; sleep 5; question SecurityAgent; print 12-terminal; type_password; sleep 8; kill $asking 2>/dev/null && echo "  it still waits"; echo "$(cat out.txt)"; state; leftovers
step "in the Trash"; sudo installer -pkg "$installer" -target / | tail -1; sleep 5; state
osascript -e 'tell application "Finder" to delete POSIX file "/Applications/Doorman.app"' >out.txt 2>&1 & sleep 6; print 13-trash; question SecurityAgent; question; type_password; sleep 6; ls -d /Applications/Doorman.app ~/.Trash/Doorman* 2>&1; [ -e /Applications/Doorman.app ] && sudo mv /Applications/Doorman.app ~/Gone.app
sleep 6; question; print 14-rest; type_password; sleep 8; state; leftovers; ls /etc/doorman* 2>/dev/null
exit 0
