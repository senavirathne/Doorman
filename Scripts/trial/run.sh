#!/bin/bash
# Tries the approval on a real Mac: Scripts/trial/run.sh Doorman
package="$1"; rules=/etc/doorman.rules; mkdir -p shots
swiftc -o ui Scripts/ui.swift; swiftc -o windows Scripts/trial/windows.swift
step() { echo; echo "=== $*"; }
print() { screencapture -x "shots/$1.png"; sips -Z 1400 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 60 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
key() { osascript -e "tell application \"System Events\" to key code $1"; }
texts() { perl -e 'alarm 20; exec @ARGV' osascript -e "tell application \"System Events\" to tell process \"${1:-coreautha}\" to get {count of windows, title of window 1, size of window 1, value of every static text of window 1, name of every button of window 1}" 2>&1 | cut -c1-900; }
helper() { pgrep -fl doorman-approval || echo "  no helper runs"; }
rule() { grep "$1" "$rules" || echo "  no rule for $1"; }
ask() { doorman "$@" >out.txt 2>&1 & asking=$!; sleep 6; }
answer() { wait $asking; echo "exit $?: $(cat out.txt)"; }
ui() { ./ui "$(pgrep -x Doorman)" "$@"; }
popover='pop over 1 of last menu bar of process "Doorman"'
is_shown() { osascript -e "tell application \"System Events\" to exists ($1)"; }
within() { local end=$((SECONDS + $1)) output; until output=$("${@:2}" 2>&1); do ((SECONDS < end)) || { echo "failed: $output" | cut -c1-600; return 1; }; sleep 0.5; done; echo "$output" | cut -c1-300; }
log stream --style compact --predicate 'process == "doorman"' >doorman.log & log_stream=$!

step "install"; bash "$package/install.sh"; sleep 5
for program in "$package/doorman" "/Library/PrivilegedHelperTools/Doorman Approval.app" /Applications/Doorman.app; do codesign -dv "$program" 2>&1 | grep flags; done
/usr/bin/curl -s -o /dev/null https://www.iana.org
step "a command asks"; ask block /usr/bin/true; helper; ./windows; texts; print 1-command
step "Escape"; key 53; answer; rule /usr/bin/true; helper; ./windows
step "again at once"; doorman block /usr/bin/true; echo "exit $?"
sleep 20
step "someone stops the command"; ask block /usr/bin/true; helper; kill $asking; sleep 2; helper; ./windows; texts; rule /usr/bin/true
step "many changes"; steps=(); for i in $(seq 40); do steps+=("block /usr/bin/true host$i.example.com until 18:0$((i % 10))"); done
ask do "${steps[@]}"; helper; ./windows; print 2-list
step "Return goes on"; key 36; sleep 4; ./windows; texts; print 3-after-list; key 53; answer; rule /usr/bin/true
sleep 20

step "a click in the menu"; ui door; sleep 2; within 10 ui menu Advanced click; sleep 1; within 10 ui menu curl click; sleep 5; helper; ./windows; texts; is_shown "$popover"; print 4-menu
step "Escape"; key 53; sleep 2; helper; rule /usr/bin/curl; is_shown "$popover"; within 10 ui menu curl; print 5-menu-after
step "a password"; sudo dscl . -passwd "/Users/$USER" doorman-test; echo "new password: $?"
within 10 ui menu curl click; sleep 5; helper; osascript -e 'tell application "System Events" to keystroke "doorman-test"'; sleep 1; print 6-typed; key 36; sleep 4; helper; rule /usr/bin/curl; is_shown "$popover"; print 7-menu-approved
tail -5 doorman.log | cut -c1-300
step "a wrong password"; within 10 ui menu curl click; sleep 5; osascript -e 'tell application "System Events" to keystroke "wrong"'; key 36; sleep 3; helper; texts; key 53; sleep 2; helper; rule /usr/bin/curl

step "the policy allows it"; sudo security authorizationdb write com.local.doorman.change allow; doorman remove /usr/bin/curl; echo "exit $?"; rule /usr/bin/curl; doorman block /usr/bin/true; echo "exit $?"; rule /usr/bin/true
sudo security authorizationdb remove com.local.doorman.change
step "somebody who isn't an administrator"; sudo -n true && sudo cat /etc/sudoers.d/* | head -5
for folder in /Users /opt /private /usr/local /Library /Applications /usr/libexec; do sudo doorman allow $folder; done
sudo doorman allow /usr/bin/curl www.iana.org; sudo doorman remove "*"
sudo dseditgroup -o edit -d "$USER" -t user admin; dseditgroup -o checkmember -m "$USER" admin; sudo -n true; echo "sudo: $?"
/usr/bin/curl -sS -m 90 -o /dev/null https://example.com >curl.txt 2>&1 & request=$!
sleep 8; ./windows; texts UserNotificationCenter
osascript -e 'tell application "System Events" to tell process "UserNotificationCenter" to click button "Allow" of window 1'; sleep 6; helper; ./windows; texts SecurityAgent; texts; print 8-standard
key 53; sleep 2; wait $request; echo "curl: $? $(cat curl.txt)"; rule example.com; helper; sudo pkill -x SecurityAgent
sudo dseditgroup -o edit -a "$USER" -t user admin; dseditgroup -o checkmember -m "$USER" admin; sudo doorman allow "*"

step "quit from the menu"; sudo security authorizationdb write com.local.doorman.change allow
[ "$(is_shown "$popover")" = true ] || { ui door; sleep 2; }
within 10 ui menu "Quit Doorman…" click; sleep 8; pgrep -fl "doorman run" || echo "  no firewall"; pgrep -xl Doorman || echo "  no app"; ls -la ~/Library/Logs/DiagnosticReports 2>/dev/null | tail -5
step "start again"; doorman start; echo "exit $? (macOS asks for the password here)" & sleep 6; ./windows; texts SecurityAgent; sudo pkill -x SecurityAgent; sleep 1
kill $log_stream; echo "--- log"; cut -c1-400 doorman.log | tail -40
exit 0
