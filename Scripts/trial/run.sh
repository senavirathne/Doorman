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

typed() {  # the password of this Mac's user, which logs in by itself
    sudo perl -e 'open F, "/etc/kcpassword"; binmode F; read F, $text, 100; @key = (0x7D, 0x89, 0x52, 0x23, 0xD2, 0xBC, 0xDD, 0xEA, 0xA3, 0xB9, 0x1F);
        for (split //, $text) { $letter = ord($_) ^ $key[$i++ % 11]; last unless $letter; print chr $letter }'
}
type_password() { osascript -e "tell application \"System Events\" to keystroke \"$(typed)\"" -e 'tell application "System Events" to key code 36' >/dev/null; }

step "install"; bash "$package/install.sh"; sleep 4; /usr/bin/curl -s -o /dev/null https://www.iana.org
[ -n "$(typed)" ] && echo "the password is known"; dscl . -authonly "$USER" "$(typed)" && echo "and right"
step "a command asks, and gets the password"; ask block /usr/bin/true; helper; ./windows; texts; type_password; answer; rule /usr/bin/true; helper
step "many changes"; steps=(); for i in $(seq 40); do steps+=("block /usr/bin/true host$i.example.com until 18:0$((i % 10))"); done
ask do "${steps[@]}"; helper; ./windows; print 1-list
step "another program tells it to quit"; ./windows quit "$(pgrep -f doorman-approval)"; sleep 2; helper; answer; rule host1.example.com
step "once more, and Return goes on"; ask do "${steps[@]}"; key 36; sleep 4; ./windows; texts; print 2-after-list; type_password; answer; rule host40.example.com
step "a click in the menu"; ui door; sleep 2; within 10 ui menu Advanced click; sleep 1; within 10 ui menu curl click; sleep 5; helper; ./windows; is_shown "$popover"; print 3-menu; type_password; sleep 4
helper; rule "^block /usr/bin/curl"; is_shown "$popover"; within 10 ui menu curl; print 4-menu-after
step "a wrong password three times"; within 10 ui menu curl click; sleep 5
for i in 1 2 3; do osascript -e 'tell application "System Events" to keystroke "wrong"' -e 'tell application "System Events" to key code 36' >/dev/null; sleep 4; helper; done; texts; key 53; sleep 2; helper; rule "^block /usr/bin/curl"
step "the pin, from the terminal"; doorman set pin on; sleep 4; ./windows; doorman settings | tail -1; print 5-pinned; doorman set pin off; sleep 4; ./windows
step "with the menu open"; is_shown "$popover"; [ "$(is_shown "$popover")" = true ] || { ui door; sleep 2; }; doorman set pin on; sleep 4; ./windows; is_shown "$popover"
osascript -e 'tell application "System Events" to click button 1 of window "Doorman live" of process "Doorman"' >/dev/null; sleep 1; ./windows; doorman settings | tail -1
step "start again without the firewall"; sudo security authorizationdb read system.privilege.admin >admin.plist 2>/dev/null; sudo doorman quit; sleep 3; pgrep -fl "doorman run"; pgrep -xl Doorman; open /Applications/Doorman.app; sleep 5; ./windows
within 10 ./ui "$(pgrep -x Doorman)" window "Start Doorman…" press; sleep 5; ./windows; texts SecurityAgent; print 6-start; type_password; sleep 8; pgrep -fl "doorman run"; ./windows
kill $log_stream; echo "--- log"; grep -i "approve\|on$\|off$\|start\|stop\|ask" doorman.log | cut -c1-300 | tail -30
exit 0
