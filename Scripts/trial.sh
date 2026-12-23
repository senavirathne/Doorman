#!/bin/bash
# Does "Today" begin at zero at midnight on a real Mac, with the published version? This file goes away again.

# A time zone in which midnight comes in six minutes. The clock itself stays right.
python3 - <<'PYTHON'
import struct, time
offset = 86_400 - 6 * 60 - int(time.time()) % 86_400
if offset > 43_200: offset -= 86_400
zone = b'TZif' + bytes(16) + struct.pack('>6l', 0, 0, 0, 0, 1, 4) + struct.pack('>lBB', offset, 0, 0) + b'TRL\0'
open('trial-zone', 'wb').write(zone)
PYTHON
if [ "$1" = zone ]; then TZ=":$PWD/trial-zone" date; exit; fi
ls -l /etc/localtime /var/db/timezone
sudo rm /etc/localtime
sudo cp trial-zone /etc/localtime
sudo chmod 644 /etc/localtime
echo "In UTC: $(date -u). Here: $(date)."

file=https://github.com/senavirathne/Doorman/releases/download/v0.2.0/Doorman.tar.gz
download() { /usr/bin/curl -sSL -o Doorman.tar.gz -w 'downloaded %{size_download} bytes\n' "$file"; }
download
shasum -a 256 Doorman.tar.gz
tar -xzf Doorman.tar.gz
bash Doorman/install.sh

sed '/^swiftc -o mouse/,$d' Scripts/test-package.sh >helpers.sh
source helpers.sh Doorman
swiftc -o mouse Scripts/mouse.swift
touch doorman.log

texts() {  # texts <container>: everything written there
    perl -e 'alarm 90; exec @ARGV' osascript <<EOS
        set seen to ""
        tell application "System Events"
            repeat with part in (get entire contents of $1)
                try
                    if role of part is "AXStaticText" then set seen to seen & (value of part as text) & linefeed
                end try
            end repeat
        end tell
        return seen
EOS
}
window='window "Doorman" of process "Doorman"'
reads() {  # reads <picture>: what the window says, and curl's amount
    screencapture -x "$1.png"
    texts "$window" >"$1.txt"
    echo "$1: $(sed -n '/^Data use$/,$p' "$1.txt" | tr '\n' '|' | cut -c1-600)"
    amount=$(awk '/^curl$/ {getline; print; exit}' "$1.txt")
    echo "$1: curl has ${amount:-nothing}"
}
opens() { page "$1" click >/dev/null; sleep 2; reads "$2"; }
command_says() { doorman data | grep ' /usr/bin/curl$'; }

check "the firewall runs" within 20 redirects
check "the icon appears" within 20 pgrep -x Doorman
echo "=== before midnight: $(date)"
download; download; sleep 3
command_says
open_menu
check "the menu leads to the window" within 20 menu "Open Doorman…" click
check "the window opens" within 20 is_shown "$window"
sleep 2
opens "Data use" evening-today; before=$amount
opens "This month" evening-month
check "on the first day, today and this month are the same" test "$amount" = "$before"
opens "Today" evening-again
echo "waiting at $(date)"
until [ "$(date +%H)" = 00 ]; do sleep 1; done
sleep 5
echo "=== after midnight: $(date)"
command_says
reads midnight-today
check "at midnight, today begins at zero in the open window" test -z "$amount"
download; sleep 3
command_says
opens "Today" morning-today; today=$amount
opens "This month" morning-month; month=$amount
opens "12 months" morning-year; year=$amount
opens "Today" morning-again
echo "today: $today, this month: $month, 12 months: $year, today again: $amount"
check "today has only the last download" test "$today" = "4.0 MB"
check "this month has all three" test "$month" = "11.9 MB"
check "12 months too" test "$year" = "$month"
check "today is the same after the others" test "$amount" = "$today"
doorman data 2 | grep -e "^day" -e /usr/bin/curl
open_menu; sleep 2; screencapture -x menu.png
echo "menu: $(texts "$popover" | tr '\n' '|' | cut -c1-500)"

width=$(sips -g pixelWidth menu.png | awk '/pixelWidth/ {print $2}')
sips -c 420 960 --cropOffset 0 $((width - 960)) menu.png --out menu-crop.png >/dev/null
for image in evening-today evening-month midnight-today morning-today morning-month morning-year; do sips -c 620 800 --cropOffset 110 $(((width - 800) / 2)) $image.png --out $image-crop.png >/dev/null; done
for image in menu evening-today evening-month midnight-today morning-today morning-month morning-year; do
    sips -s format jpeg -s formatOptions 70 $image-crop.png --out $image.jpg >/dev/null
    echo "--- begin $image.jpg"; base64 <$image.jpg | fold -w 200; echo "--- end $image.jpg"
done
exit $((failures > 0))
