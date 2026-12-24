#!/bin/bash
# Tries on a real Mac how other programs, such as VoiceOver, can read the list of many changes: Scripts/trial/run.sh Doorman <helpers>
package="$1"; helpers="$2"; mkdir -p shots
swiftc -o ui Scripts/ui.swift; swiftc -o look Scripts/trial/look.swift
step() { echo; echo "=== $*"; }
print() { screencapture -x "shots/$1.png"; sips -Z 1400 "shots/$1.png" --out crop.png >/dev/null; sips -s format jpeg -s formatOptions 60 crop.png --out "$1.jpg" >/dev/null; echo "--- begin $1.jpg"; base64 <"$1.jpg" | fold -w 200; echo "--- end $1.jpg"; }
question() { perl -e 'alarm 10; exec @ARGV' osascript -e 'tell application "System Events" to get value of static texts of window 1 of process "coreautha"' 2>&1 | cut -c1-200; }
front() { osascript -e 'tell application "System Events" to get name of first process whose frontmost is true'; }
helper="/Library/PrivilegedHelperTools/Doorman Approval.app"
step "install"; bash "$package/install.sh"; sleep 4; /usr/bin/curl -s -o /dev/null https://www.iana.org
steps=(); for i in $(seq 40); do steps+=("block /usr/bin/true host$i.example.com until 18:0$((i % 10))"); done
for variant in a b c; do
    step "the list, variant $variant"
    sudo cp "$helpers/$variant" "$helper/Contents/MacOS/doorman-approval"; sudo codesign --force --options runtime --sign - "$helper"
    doorman do "${steps[@]}" >out.txt 2>&1 & asking=$!
    sleep 5; process=$(pgrep -f doorman-approval); echo "helper: $process, in front: $(front)"
    perl -e 'alarm 20; exec @ARGV' ./look "$process"; print "list-$variant"
    echo "System Events: $(osascript -e "tell application \"System Events\" to tell (first process whose unix id is $process) to get name of every button of window 1" 2>&1)"
    osascript -e 'tell application "System Events" to key code 36'; sleep 3; echo "after Return: $(question)"
    pgrep -qf doorman-approval && ! question | grep -q Doorman && { perl -e 'alarm 20; exec @ARGV' ./look "$process" press; sleep 3; echo "after a press: $(question)"; }
    kill $asking; sleep 2; pgrep -fl doorman-approval; echo "answer: $(cat out.txt)"
done
step "a click in the menu while another app has the focus"
doorman set mode advanced; menu() { ./ui "$(pgrep -x Doorman)" menu "$@" | cut -c1-200; }
for other in Finder Safari; do
    ./ui "$(pgrep -x Doorman)" door; sleep 2; menu "Profile: Default"
    osascript -e "tell application \"$other\" to activate"; sleep 3; echo "in front: $(front)"
    osascript -e 'tell application "System Events" to exists (pop over 1 of last menu bar of process "Doorman")'
    menu "Profile: Default" click; sleep 1; echo "the list of profiles: $(menu Off)"; print "menu-$other"
    osascript -e 'tell application "System Events" to key code 53'; sleep 1
done
exit 0
