#!/bin/bash
# Tests what people download, the installer and the folder, on a CI Mac: installs it, answers its alerts as a
# user would, and removes it again. It needs sudo without a password and a logged-in user, and it changes the
# Mac's settings. Every check runs, even after one fails.
#
#   Scripts/test-package.sh Doorman Doorman.pkg

package="$1" installer="$2"
rules=/etc/doorman.rules
failures=0

check() {  # check <description> <command...>
    if "${@:2}"; then echo "ok: $1"; return; fi
    echo "::error::FAILED: $1"
    failures=$((failures + 1))
    show_filter
    # The network of a test Mac can be bad, whatever Doorman does.
    past_doorman /usr/bin/curl --silent --output /dev/null --max-time 10 \
        --write-out 'Without Doorman, www.iana.org answers with %{http_code} after %{time_total} s\n' https://www.iana.org
    tail -3 doorman.log | cut -c1-200
}

show_filter() {
    { sudo pfctl -s info | head -1; sudo pfctl -s nat; sudo pfctl -s rules; } 2>/dev/null
    echo "Doorman has $({ sudo pfctl -a com.apple/doorman -s nat; sudo pfctl -a com.apple/doorman -s rules; } 2>/dev/null | wc -l) rules"
}

refute() { ! "$@"; }

shows() {  # shows <pattern> <command...>: whether the output has such a line. If not, it prints the output.
    local output
    output=$("${@:2}" 2>&1)
    grep -Eq "$1" <<<"$output" || { echo "$output"; return 1; }
}

within() {  # within <seconds> <command...>: tries until it works, and prints what the last try said
    local end=$((SECONDS + $1)) output
    until output=$("${@:2}" 2>&1); do
        ((SECONDS < end)) || { echo "$output"; return 1; }
        sleep 0.5
    done
    [ -z "$output" ] || echo "$output"
}

# Apple's curl. The runner's PATH finds Homebrew's first, and a rule below allows that one everything.
fetch() { /usr/bin/curl --silent --show-error --max-time 40 --output page.html "$@"; }

is_refused() {  # whether an app hears at once that it's blocked, instead of waiting for an alert
    local result=0
    fetch --max-time 10 "$1" || result=$?
    ((result != 0 && result != 28 && result != 60))  # 28: it gave up waiting, 60: the site has a bad certificate
}

past_doorman() { sudo perl -e '$) = 28462; exec @ARGV' "$@"; }  # with the group that marks Doorman's own connections

redirects() { sudo pfctl -a com.apple/doorman -s rules 2>/dev/null | grep -q route-to; }

logs() { grep -q "$1" doorman.log; }

lists() { echo activity | nc -U /var/run/doorman.sock | grep -q "$1"; }  # the latest connections

identifies_every_app() {
    local process
    for process in $(sed -nE "s/.*can't tell.*process ([0-9]+).*/\1/p" doorman.log | sort -u); do
        ps -o pid,ppid,user,lstart,command -p "$process"
    done
    refute logs "can't tell"
}

alert() {  # runs AppleScript on the alert, once it is on screen
    perl -e 'alarm 60; exec @ARGV' osascript <<EOS  # the first one takes half a minute on some Macs
        tell application "System Events"
            repeat until exists window 1 of process "UserNotificationCenter"
                delay 0.2
            end repeat
            tell process "UserNotificationCenter"
                $1
            end tell
        end tell
EOS
}

is_shown() { osascript -e "tell application \"System Events\" to exists ($1)" | grep -q true; }

ui() { ./ui "$(pgrep -x Doorman)" "$@"; }

front() { osascript -e 'tell application "System Events" to set frontmost of process "Doorman" to true'; }
page() {  # page <label> [press|focus|show|click]: finds something on the page, and does something with it
    # The first click on a window behind others only brings it to the front, and what someone types goes to the one in front.
    case "$2" in click | focus) front ;; esac
    ui window "$@"
}

notification() {  # notification <part of its text> [action]: finds a notification, and does something with it
    if [ -n "$2" ]; then screencapture -x notification.png; fi  # not later, because they move while macOS shows others
    perl -e 'alarm 30; exec @ARGV' ./ui "$(pgrep -x NotificationCenter)" notification "$@"
}

# macOS asks for an approval of every change.
question() {  # its texts, if it is on the screen
    osascript -e 'tell application "System Events" to get value of static texts of window 1 of process "coreautha"' 2>/dev/null
}
asks() { question | grep -Fq "$1"; }  # asks <a part of the question>
cancel() { osascript -e 'tell application "System Events" to key code 53'; }
list() {  # list <AppleScript>: for the window with many changes
    osascript -e "tell application \"System Events\" to tell (first process whose unix id is $(pgrep -f doorman-approval)) to $1"
}
enter_password() {  # of this Mac's user, who logs in without typing it. macOS keeps it in this file for that.
    local password asked try
    password=$(sudo perl -e 'open $file, "<:raw", "/etc/kcpassword"; read $file, $text, 100;
        @key = (0x7D, 0x89, 0x52, 0x23, 0xD2, 0xBC, 0xDD, 0xEA, 0xA3, 0xB9, 0x1F);
        for (split //, $text) { $letter = ord($_) ^ $key[$i++ % @key]; last unless $letter; print chr $letter }')
    asked=$(pgrep -f doorman-approval)
    for try in 1 2 3; do  # on one of about 150 Macs, the window didn't get it. People would type it again.
        osascript -e 'tell application "System Events" to keystroke "a" using command down' \
            -e "tell application \"System Events\" to keystroke \"$password\"" \
            -e 'tell application "System Events" to key code 36'
        within 10 refute sudo kill -0 "$asked" 2>/dev/null && return
        echo "macOS still asks for the password after try $try"
    done
}
# Nobody sits here to answer the many questions of the other tests. Only root can change this.
always_approve() { sudo security authorizationdb write com.local.doorman.change allow 2>/dev/null; }
ask_again() { sudo security authorizationdb remove com.local.doorman.change 2>/dev/null; }

popover='pop over 1 of last menu bar of process "Doorman"'
menu() { ui menu "$@"; }  # menu <label> [click]: the same for what opens below the door
pinned() { ui pinned "$@"; }  # pinned <label> [click]: the same for the menu in a window of its own
click_door() { ui door "$@"; }  # click_door [seconds]
open_menu() { is_shown "$popover" || click_door; }

finish() {
    sleep 1
    kill $log_stream
    echo "--- log"
    cut -c1-300 doorman.log

    check "it identified every app" identifies_every_app
    check "it uninstalls" sudo doorman uninstall
    check "the program is gone" test ! -e /usr/local/bin/doorman
    check "the icon is gone" refute pgrep -x Doorman
    check "the rules stay" test -e "$rules"
    check "the data use is gone" refute sudo test -e /var/db/doorman
    check "the firewall's errors are gone" refute test -e /var/log/doorman.log
    check "so is the memory of exports" refute test -e "$HOME/Library/Application Support/Doorman"
    check "the redirect is gone" refute redirects
    check "apps connect directly again" fetch https://www.iana.org
    exit $((failures > 0))
}

swiftc -o ui Scripts/ui.swift
other="$HOME/Doorman for another Mac"
other_chip=x86_64
if [ "$(uname -m)" = x86_64 ]; then other_chip=arm64e; fi
cp -R "$package" "$other"
lipo /bin/ls -thin $other_chip -output "$other/doorman"
check "the installer says which file this Mac needs" \
    grep -Fq "Yours needs the file $(echo Doorman-*.tar.gz)." <(bash "$other/install.sh")

xattr -r -w com.apple.quarantine "0081;00000000;Safari;" "$package" "$installer"  # as a browser does
install() { sudo installer -pkg "$installer" -target /; }
check "it installs" install
check "it has the code for each kind of Mac" shows "x86_64 arm64|arm64 x86_64" lipo -info /usr/local/bin/doorman
check "launchd starts it" within 10 redirects
has_licenses() {  # has_licenses <folder>
    cmp "$1/Doorman.txt" LICENSE && grep -q "^objc2 " "$1/Libraries.txt" && grep -q "Rust Standard Library" "$1/Rust.html"
}
check "the download has the licenses" has_licenses "$package/Licenses"
check "the letters that look alike have theirs" grep -q 'UNICODE LICENSE V3' "$package/Licenses/Unicode.txt"
check "the installed app has them too" has_licenses /Applications/Doorman.app/Contents/Resources/Licenses
check "it says when it was installed" shows "^Installed: $(date +%Y-%m-%d) " doorman about
can_be_changed() { find /Applications/Doorman.app \( ! -user root -o -perm +022 \) | grep .; }
check "only root can change the installed app" refute can_be_changed
check "the icon appears" within 10 pgrep -x Doorman
menu_process=$(pgrep -x Doorman)
log stream --style compact --predicate 'process == "doorman"' >doorman.log & log_stream=$!

check "every app may connect at first" fetch https://www.iana.org
check "it is the right page" grep -q "Internet Assigned Numbers Authority" page.html
check "Doorman saw it" lists "allow /usr/bin/curl www.iana.org:443"
if ((failures)); then finish; fi  # the runner may be offline too

# macOS tells an app that it is connected before Doorman is. So Doorman has to find an address that answers.
answering=$(/usr/bin/curl --silent --output /dev/null --write-out '%{remote_ip}' http://example.com)
printf '\n%s two.example.com\n' 192.0.2.1 "$answering" | sudo tee -a /etc/hosts >/dev/null
has_two_addresses() {
    local found
    found=$(dscacheutil -q host -a name two.example.com)
    grep -Fqw 192.0.2.1 <<<"$found" && grep -Fqw "$answering" <<<"$found" || { echo "$found"; return 1; }
}
check "a host has two addresses" within 10 has_two_addresses
check "an app reaches it at the one that answers" \
    fetch --max-time 10 --resolve two.example.com:80:192.0.2.1 http://two.example.com
check "the log has that address" shows "^/usr/bin/curl,.*,allow,,two.example.com,$answering," doorman log

allow_runner() {  # allow_runner <rules>: its own programs can't wait for an answer
    local folder
    for folder in /Users /opt /private /usr/local /Library /Applications; do sudo doorman --rules "$1" allow "$folder"; done
}
allow_runner "$rules"
sudo doorman allow /usr/bin/curl www.iana.org
check "without the rule for everything, it asks" sudo doorman remove "*"
fetch --max-time 90 https://example.com & request=$!
check "an alert from Doorman asks about an app without a rule" \
    alert 'get name of first static text of window 1 whose name starts with "Doorman: "'
check "it says what started the app" \
    alert 'get name of first static text of window 1 whose name contains "Started by test-package.sh"'
check "it says who signed the app" \
    alert 'get name of first static text of window 1 whose name contains "Signed by Apple"'
screencapture -x alert.png
check "Allow can be clicked" alert 'click button "Allow" of window 1'
check "an answer that lasts needs an approval" \
    within 10 asks "Doorman is trying to allow curl (/usr/bin/curl) at example.com"
check "there is no rule before that" refute grep -qx "allow /usr/bin/curl example.com" "$rules"
screencapture -x question.png
enter_password
check "the app gets its page" wait $request
check "it is the right page" grep -q "Example Domain" page.html
check "the answer is remembered" grep -qx "allow /usr/bin/curl example.com" "$rules"
check "it isn't asked again" fetch https://example.com

open_menu
check "the menu is simple at first" within 10 menu "Sites of curl"
shows_connections() {  # On one of about a hundred Macs, the first click changed nothing. People would click again.
    local try
    for try in 1 2 3; do
        menu Advanced click && within 5 menu "Connections of curl" && return
        echo "click $try has changed nothing"
    done
    return 1
}
check "it has an advanced mode, which shows single connections" shows_connections
click_door

fetch https://www.example.com & request=$!
waits_for_answer() { doorman status | grep -qx "  doorman allow /usr/bin/curl www.example.com"; }
check "the command shows what waits for an answer" within 10 waits_for_answer
sudo doorman allow /usr/bin/curl www.example.com
check "a command answers the alert" wait $request
has_no_alert() { refute is_shown 'window 1 of process "UserNotificationCenter"'; }
check "then the alert closes" within 5 has_no_alert

fetch https://example.org & request=$!
check "another one asks" alert 'get name of first static text of window 1 whose name contains "example.org"'
first_click_counts() {
    local try
    for try in 1 2 3; do
        open_menu
        within 10 menu "Connections of curl" click
        within 3 menu "example.com: *" && return
        # The alert may have come to the front in that moment, which closes every menu. Otherwise the click was lost.
        ! is_shown "$popover" || return 1
    done
    return 1
}
check "the first click in the menu counts while an alert is there" first_click_counts
click_door
check "Block can be clicked, only for this time" alert 'click pop up button 1 of window 1
    click menu item "Only this time" of menu 1 of pop up button 1 of window 1
    delay 1  -- the list has to close first
    click button "Block" of window 1'
check "this time needs no approval" refute asks Doorman
check "the app gets no page" refute wait $request
check "that closes the alert too" within 5 has_no_alert
check "this answer isn't remembered" refute grep example.org "$rules"

open_menu
check "the menu lists the apps" within 10 menu "Connections of curl"
check "an app opens" menu "Connections of curl" click
check "it shows its sites" within 10 menu "example.org: *"
check "a site opens, with what can be done with its only connection" menu "example.org: *" click
sleep 1
screencapture -x menu.png
check "it can be blocked for an hour" within 10 menu "For an hour" click
check "macOS says what changes, and asks" \
    within 10 asks "Doorman is trying to block curl (/usr/bin/curl) at example.org until"
screencapture -x asked.png
cancel
check "a no closes the question" within 5 refute asks Doorman
check "it changes nothing" refute grep -q "^block /usr/bin/curl example.org" "$rules"
check "the menu is still open, for another try" within 5 menu "For an hour" click
check "it asks again" within 10 asks "Doorman is trying to block"
enter_password
check "the password adds the rule" within 10 grep -q "^block /usr/bin/curl example.org until " "$rules"

doorman block /usr/bin/true >answer.txt 2>&1 & asking=$!
check "another program has its name in the question" within 10 asks "Asked by test-package.sh"
kill $asking
check "the question goes away with the command" within 5 refute asks Doorman
# As a program would do it that doesn't use the command, and wants to look like Doorman itself.
perl -MIO::Socket::UNIX -e '$firewall = IO::Socket::UNIX->new("/var/run/doorman.sock"); $firewall->autoflush;
    print $firewall "change word=block&word=/usr/bin/true\n"; <$firewall> =~ /repeat (.*)/; print $firewall "$1\n"; print <$firewall>' &
asking=$!
check "a program has its name there too if it asks the firewall directly" within 10 asks "Asked by perl"
kill $asking
check "that question goes away as well" within 5 refute asks Doorman
steps=()
for number in $(seq 40); do steps+=("block /usr/bin/true host$number.example.com until 18:0$((number % 10))"); done
doorman do "${steps[@]}" >answer.txt 2>&1 & asking=$!
check "many changes come as a list to read first" within 10 list 'get button "Continue…" of window 1'
sleep 1
screencapture -x list.png
check "it can go on" list 'click button "Continue…" of window 1'
check "then macOS asks once" within 10 asks "make the 40 changes that you have just read"
cancel
check "the command says that nothing has changed" refute wait $asking
check "nothing has" refute grep -q /usr/bin/true "$rules"
check "a program can't ask again at once" grep -q "Someone has just said no" <(doorman block /usr/bin/true 2>&1)
always_approve
sleep 20  # until programs may ask again

open_menu
check "the menu shows the app" within 10 menu curl click
sleep 1  # nobody has decided about it, so a list with Ask, Allow and Block opens
osascript -e 'tell application "System Events" to keystroke "al"' -e 'tell application "System Events" to key code 36'
is_allowed() { grep -qx "allow /usr/bin/curl \*" "$rules"; }
within 10 is_allowed || cancel  # while a list is open, nothing else in the app works
check "it can be allowed there" is_allowed
sleep 1  # the page follows
check "then it has a switch" menu curl click
check "that blocks the app" within 10 grep -qx "block /usr/bin/curl \*" "$rules"
screencapture -x switched.png
check "that applies without an alert" is_refused https://example.org
sudo doorman remove /usr/bin/curl
sudo doorman block /usr/bin/curl example.org
app="$HOME/It's \"Crème\" \\.app"  # its name could trip up a shell or AppleScript
check "an app can have any name" doorman block "$app" example.net
check "its rule is there" grep -Fqx "block $app example.net" "$rules"

check "the command says what is in use" shows "^Doorman is on, with the profile Default" doorman status
check "it needs no sudo, because macOS asks" doorman block /opt/tool "*.example.net"
check "the rule is there" grep -qx "block /opt/tool \*.example.net" "$rules"
check "it does several things at once" \
    doorman do "remove /opt/tool *.example.net" "add-profile \"It's \\\"odd\\\"\" ask" "limit \"It's \\\"odd\\\"\" 1 GB a day"
check "a profile can have any name too" grep -Fqx "  It's \"odd\" (ask, 1 GB a day)" <(doorman profiles)
check "it says what went wrong" grep -q "there is no profile Nowhere" <(doorman profile Nowhere 2>&1)
doorman remove-profile "It's \"odd\""

travel=/etc/doorman.profiles/Travel.rules
large_file=https://static.rust-lang.org/dist/rust-std-1.90.0-x86_64-apple-darwin.tar.xz
check "a profile can be added" sudo doorman add-profile Travel allow-list
allow_runner "$travel"
# Their widgets are on the desktop, and the first notification would be about them.
for app in Weather Stocks; do sudo doorman --rules "$travel" allow "/System/Applications/$app.app"; done
sudo doorman allow /usr/bin/curl static.rust-lang.org
fetch --limit-rate 100k $large_file & download=$!
check "a download runs" within 10 logs "allow /usr/bin/curl static.rust-lang.org:443"
open_menu
check "the menu shows the profile" within 10 menu "Profile: Default" click
check "it switches to another one" within 10 menu Travel click
check "that closes the list" within 5 refute menu Default
check "that ends the download" within 30 refute kill -0 $download  # it pauses, and only notices when it reads on
# GitHub turns off what shows notifications. While that starts, a click can get lost, as on one of 12 Macs.
launchctl load -w /System/Library/LaunchAgents/com.apple.notificationcenterui.plist
sleep 5
check "apps that aren't on its list can't connect" is_refused https://www.iana.org
click_door
sleep 1
check "another click on the door closes the menu" refute is_shown "$popover"
click_door 0.6
check "a long press opens it" within 5 is_shown "$popover"
click_door 0.6
sleep 1
check "another one closes it" refute is_shown "$popover"
# These stay on the screen until someone closes them, and leave little room for others.
for title in Tips "Background Items Added" "App Background Activity"; do
    for _ in 1 2 3; do notification "$title" Name:Close >/dev/null && sleep 1; done
done
check "macOS asks whether Doorman may show notifications" within 20 notification "“Doorman” Notifications"
screencapture -x permission.png
check "Allow can be chosen" notification "“Doorman” Notifications" "Name:Allow"
notification_log() {
    log show --last 2m --style compact --predicate 'eventMessage CONTAINS "com.local.doorman.menu"
        AND (subsystem == "com.apple.UserNotifications" OR subsystem == "com.apple.unc")' | cut -c1-300
}
can_be_clicked() {  # can_be_clicked <part of its text>
    within 20 notification "$1" AXPress && return
    notification_log | tail -40
    return 1
}
tells() {  # tells <seconds> <part of its text> <identifier>: macOS shows it only for 5 seconds, but it also writes it down
    within "$1" notification "$2" && return
    notification_log | grep "Presenting " | grep -F "req:\"$3\"" && return
    notification_log | tail -40
    return 1
}
# This one comes while macOS still takes its question away. Once, it was only in the list of notifications then.
check "a notification tells about curl" tells 20 "curl can’t connect" /usr/bin/curl
within 10 refute notification "curl can’t connect" >/dev/null  # so that the next one doesn't cover it
/usr/bin/openssl s_client -connect www.iana.org:443 </dev/null >/dev/null 2>&1
check "a notification can be clicked" can_be_clicked "openssl can’t connect"
check "that leads to the app, with its sites" within 30 page "openssl to *"
echo | /usr/bin/nc -w 5 www.iana.org 80
check "a notification comes while the window is in front" tells 20 "nc can’t connect" /usr/bin/nc
open_menu
/usr/bin/ssh -o BatchMode=yes -o ConnectTimeout=5 www.iana.org 2>/dev/null
check "a notification comes while the menu is open" tells 20 "ssh can’t connect" /usr/bin/ssh
check "the menu leads to the window" within 10 menu "Open Doorman…" click
check "the window opens" within 10 is_shown 'window "Doorman" of process "Doorman"'
check "a switch can be clicked there" within 20 page curl press
check "it puts the app on the list" within 10 grep -qx "allow /usr/bin/curl \*" "$travel"
check "the app can connect now" fetch https://www.iana.org
screencapture -x window.png
check "the window shows the data use" within 10 page "Data use" press
check "by month too" within 10 page "This month"
check "an app opens to show its sites" page "Sites of curl" click
check "with the hosts" within 10 page "www.iana.org*"
sleep 2
screencapture -x data.png
check "the command shows the data" shows "[MK]B today .* /usr/bin/curl$" doorman data
check "for each host too" shows "bit/s now .*[MK]B today .* www.iana.org  /usr/bin/curl$" doorman data hosts

# As in a call: 1000 packets, each with 1028 bytes. Nobody has these addresses, so nothing answers. It fails as soon as
# macOS refuses a packet.
cat >call.py <<'EOF'
import socket, sys, time

call = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
call.connect((sys.argv[1], 3478))
for _ in range(1000):
    call.send(bytes(1000))
    time.sleep(0.006)  # 6 seconds in all, because Doorman needs up to 2 to stop it
time.sleep(2)  # so that Doorman sees whose it is
EOF
call() { /usr/bin/python3 call.py "$1" 2>call.txt; }
check "an app can call" call 203.0.113.7
check "calls and games count" within 5 shows " 1[.]0 MB today .*  Calls, games etc[.]  /" doorman data hosts
sudo /usr/bin/python3 tests/vpn.py 10.99.0.1 & vpn=$!
check "a VPN starts" within 10 shows "interface: utun42" route -n get 203.0.113.8
check "an app can call through it" call 203.0.113.8
sudo kill $vpn
# Both calls have 2.06 MB. A slow Mac can miss the last packets when the VPN ends.
check "its tunnel doesn't count twice" within 5 shows " 2[.][01] MB today .*  Calls, games etc[.]  /" doorman data hosts
caller=$(doorman data hosts | sed -n 's/.*  Calls, games etc[.]  //p' | head -1)
echo "the calls came from $caller"
sudo doorman block "$caller"
check "an app that is off can't call" refute call 203.0.113.7
check "it hears that at once" shows "Connection refused" cat call.txt
sudo doorman remove "$caller"
sudo doorman limit Travel "$caller" 10 KB a day
check "a call ends at the app's limit" refute call 203.0.113.7
check "a notice says why" alert 'get name of first static text of window 1 whose name contains "reached its limit of 10 KB a day"'
sudo doorman limit Travel "$caller" none
check "the notice closes when there is no limit any more" within 5 has_no_alert
check "without the limit, it can call again" within 20 call 203.0.113.7
check "the month can be clicked" within 10 page "This month" press
check "it has a chart" within 10 page "Data use over time"
sleep 1
screencapture -x month.png
reconnect() {  # as when someone pulls out a dongle and plugs it in again
    local router
    router=$(route -n get default | awk '/gateway/ {print $2}')
    sudo route -qn delete default >/dev/null
    sleep 5
    sudo route -qn add default "$router" >/dev/null
    route -n get default >/dev/null
}
check "a session has the data since this Mac connected" shows "[MK]B this session .* /usr/bin/curl$" doorman data
check "this Mac disconnects and connects again" reconnect
check "that begins another session" within 10 shows "^ +0 B this session .*[MK]B today .* /usr/bin/curl$" doorman data
check "the window has an option for it" page "Current session" press
fetch https://www.iana.org
check "it counts there" within 10 page "Sites of curl"
sleep 2
screencapture -x session.png
download="https://github.com/senavirathne/Doorman/releases/download/v0.2.0/Doorman.tar.gz"
check "a file of 3.95 MB downloads in 8 seconds" fetch --location --limit-rate 500k "$download"
has_speeds() {  # 500 KB a second are 4.1 Mbit. macOS holds a part of the file for curl, so Doorman has it a bit earlier.
    doorman log --search release-assets |
        sed -nE 's/^.usr.bin.curl,.*,([0-9]+),[0-9]+,[0-9]+,([0-9.]+),([0-9.]+),(yes|no),[^,]*$/\2 \3 \1/p' |
        awk '{ print $1 " Mbit/s on average, " $2 " at most, open for " $3 " s"
               is_right = $1 > 3 && $1 < 12 && $2 >= $1 && $3 > 5 && $3 < 15 } END { exit !is_right }'
}
check "the log has its speeds, and how long it was open" within 5 has_speeds  # Doorman measures once a second
check "the log can leave out what is slower" shows "^/usr/bin/curl,.*github" doorman log --faster-than 3 Mbit/s
check "nothing is faster than it was" refute grep /usr/bin/curl <(doorman log --faster-than 200 Mbit/s)
check "the log says what started a program" \
    grep -Eq "^/usr/bin/curl,.*Scripts/test-package.sh \(/bin/bash\) < .*,allow,,www.iana.org," <(doorman log)
check "the window has a page about Doorman" page About press
check "it says which version this is" within 10 page "$(doorman version)*"
screencapture -x about.png
folders() { osascript -e 'tell application "System Events" to get name of windows of process "Finder"'; }
# Without the icon service, which mac.yml switches off on macOS 26 for Intel, Finder hangs for minutes.
if launchctl print "gui/$UID/com.apple.iconservices.iconservicesagent" >/dev/null 2>&1; then
    check "it leads to the other licenses" page "Other licenses…" press
    check "they are in a folder" within 20 shows "(^|, )Licenses(,|$)" folders
    osascript -e 'tell application "Finder" to close windows'
fi
report() { doorman report "The chat is offline" "$@" 2>&1; }
check "a report says what is installed" shows "^    Doorman $(doorman version) is on$" report
check "nothing has been sent" shows "Nothing has been sent" report
check "it has no connections" refute grep -q iana.org <(report)
check "it can have those of an app" shows "^    20.* allow www.iana.org:443 " report for /usr/bin/curl
sudo cp $rules rules.before
echo "nonsense about secret.example" | sudo tee -a $rules >/dev/null
check "it has the firewall's errors" within 10 shows "^    20.* $rules: line [0-9]+: " report
check "but not what someone has written there" refute grep -q secret.example <(report)
sudo cp rules.before $rules
if past_doorman /usr/bin/curl --fail --silent https://raw.githubusercontent.com/senavirathne/Doorman/main/report-address.txt | grep -q @; then
    check "it can go by mail" shows "The report is open in your mail app, for .*@" report to mail
    sleep 2
    pkill -x Mail
else
    check "without an address for mails, it can go to GitHub" shows "Please use GitHub instead" report to mail
fi
check "the window has a page for it" page "Report a problem" press
check "someone says what went wrong" within 10 page "What went wrong?" focus
osascript -e 'tell application "System Events" to keystroke "The chat is offline"'
check "then it shows the report" page "Show the report" press
sleep 2
screencapture -x report.png
sudo doorman allow /Applications/Safari.app
check "it leads to GitHub" within 10 page "On GitHub ↗" press
safari_title() { osascript -e 'tell application "System Events" to get name of window 1 of process "Safari"'; }
check "the browser opens it, and GitHub asks who it is" within 60 shows "Sign in to GitHub" safari_title
screencapture -x browser.png
pkill -x Safari
sudo doorman remove /Applications/Safari.app
check "the window says that nothing is sent yet" within 10 page "The report is open in your browser*"
check "the window has a page for the connections" page Connections press
sleep 2
check "it has the connections of all apps" within 10 page "openssl*"
check "other days can be chosen" within 10 page "Other days…" press
check "that says how far back the log goes" within 10 page "The log begins *"
screencapture -x days.png
check "today is there again" within 10 page Today press
check "the command has single days too" shows "^/usr/bin/curl," doorman log "$(date +%Y-%m-%d)"
check "it can be searched" within 10 page "Search for an app or a site" focus
osascript -e 'tell application "System Events" to keystroke "curl"'
check "that applies while someone types" within 5 refute page "openssl*"
# Command-A takes the way through the menu. So a Delete without a pause would come first.
osascript -e 'tell application "System Events" to keystroke "a" using command down' -e 'delay 0.5' -e 'tell application "System Events" to key code 51'
check "without the term, everything is back" within 5 page "openssl*"
osascript -e 'tell application "System Events" to keystroke "curl"'
within 5 refute page "openssl*" >/dev/null
place=$(osascript -e 'tell application "System Events" to get position of window "Doorman" of process "Doorman"')
move_window() {  # move_window <x>, <y>
    osascript -e "tell application \"System Events\" to set position of window \"Doorman\" of process \"Doorman\" to {$1}"
    sleep 1  # until the page knows where it is
}
move_window "-400, 60"  # away from the notifications of macOS, which are above it and would take the click
check "the field has a button that removes the term" within 5 page cancel click
check "that shows everything again too" within 5 page "openssl*"
move_window "$place"
osascript -e 'tell application "System Events" to keystroke "curl"' -e 'tell application "System Events" to key code 36'
firewall=$(pgrep -f "doorman run")
sudo kill -STOP "$firewall"; sleep 7; sudo kill -CONT "$firewall"  # the app waits 5 seconds for an answer
sudo doorman add-profile Another ask
check "the window follows a command, also after the firewall was busy" within 10 page Another
sudo doorman remove-profile Another
check "also when a profile is gone" within 10 refute page Another
check "it shows the speed, and leads to a limit" within 20 page "Pause large downloads of curl at www.iana.org"
check "a column sorts the lines" within 10 page "Sort by data" press
sleep 2
choose() {  # choose <pop-up menu> <the first letter of a choice>, which applies at once
    within 10 page "$1" focus && osascript -e "tell application \"System Events\" to keystroke \"$2\""
}
check "they can be in groups" choose "Group by" S
check "there is a group for a site" within 20 page "iana.org*"
check "they can be icons, as in Finder" within 10 page Icons press
check "a site is a folder there" within 20 page iana.org
sleep 1
screencapture -x icons.png
check "it opens" page iana.org press
check "then there is a way back" within 10 page All
check "they can be in columns" within 10 page Columns press
check "a site shows its apps there" within 10 page GitHub press
check "an app shows its hosts" within 10 page curl press
check "and a host its details" within 10 page "githubusercontent.com*" press
check "such as the speed" within 10 page " Mbit/s*"
sleep 1
screencapture -x columns.png
check "the command has groups too" shows "^iana.org,[0-9]+,[0-9]+,[0-9]+," doorman log --group-by site --regex "iana[.]org$"
check "speeds can be in bytes" doorman set speeds MB/s
sleep 2
check "the open window follows" within 20 page " MB/s*"
check "the menu can show the data of this month" doorman set menu-data month
sleep 2
screencapture -x speed.png
check "it has a map" within 10 page Map press
sleep 1
screencapture -x map.png
check "it leads back to the list" within 10 page List press
check "it can show less" choose Show O
check "that is what was allowed" within 10 page "Only allowed*"
check "and everything again" choose Show E
check "the command shows what was blocked" shows "^/usr/bin/curl,.*,block," doorman log --only-blocked
check "and nothing else" refute grep -q ",allow," <(doorman log --only-blocked)
check "the log names countries" grep -Eq "^/usr/bin/curl,.*,allow,,www.iana.org,[0-9a-f.:]+,[A-Z][A-Za-z ]+,443," <(doorman log)
is_copied() { pbpaste | grep -q "Which connections are unusual" && pbpaste | grep -q "^/usr/bin/curl,"; }
check "it can be copied for an AI" within 10 page "Copy for an AI…" press
check "the window shows the text first" within 10 page "The text"
check "the clipboard is as before" refute is_copied
screencapture -x for-ai.png
check "a click copies it" within 10 page " rows*" press
check "the clipboard has it, with a question" within 10 is_copied
check "it leads back to the connections" within 10 page "Done" press
sleep 1
screencapture -x connections.png
check "it can be saved as a file" within 10 page "Save as a file…" press
check "macOS asks for the place" within 15 is_shown 'window "Save" of process "Doorman"'
osascript -e 'tell application "System Events" to get name of windows of process "Doorman"'
sleep 1
osascript -e 'tell application "System Events" to key code 36'  # Return confirms the place that macOS suggests
saved_file() { find ~ -maxdepth 2 -name "Doorman connections.csv" 2>/dev/null | grep .; }
check "the file is there" within 10 saved_file
check "the window has questions for an AI" page "Terminal and AI" press
check "one can be copied with the data" within 10 page "Copy with my data: What was blocked, and was it right?" press
check "the window shows that text first too" within 15 page "Copy" press
is_question() { pbpaste | grep -q "Whether the block is probably a mistake" && pbpaste | grep -q "^/usr/bin/curl,.*,block,"; }
check "the clipboard has both" within 15 is_question
sudo doorman profile Default

in_use() { doorman profiles | grep -q "^\* $1 "; }
sudo doorman schedule Travel daily 00:00-24:00
check "a profile is used when its time comes" within 10 in_use Travel
check "a notification says so" tells 20 "The profile Travel is in use now" "?schedule"
sudo doorman schedule Travel never
check "then the one before is back" within 10 in_use Default
check "a notification says that too" tells 20 "The profile Default is in use again" "?schedule"
minute() { date -v"$1M" "+%Y-%m-%d %H:%M"; }
sudo doorman schedule Travel "$(minute -2)" to "$(minute +9)"
check "a time can be on a date" within 10 in_use Travel
check "the window has a page for the schedule" within 10 page Schedule press
check "it has that time" within 10 page "Remove Travel, today*"
screencapture -x schedule.png
sudo doorman schedule Travel never
check "without it, the one before is back" within 10 in_use Default
sudo doorman schedule off daily 00:00-24:00
check "Doorman can be off at set times too" within 10 refute redirects
check "a notification says so then" tells 20 "Doorman is off now" "?schedule"
check "the window says until when" within 10 page "Remove Off, Every day, all day"
sudo doorman schedule off never
check "afterwards it is on again" within 10 redirects
check "with the profile from before" in_use Default
sudo doorman limit Travel 1 KB a day
sudo doorman profile Travel
fetch https://www.iana.org  # because it counts from now on
check "a notice tells about the limit" alert 'get name of first static text of window 1 whose name contains "reached its limit of 1 KB a day"'
screencapture -x limit.png
check "it can be closed" alert 'click button "OK" of window 1'
check "nothing can connect to the internet then" is_refused https://www.iana.org
sudo doorman limit Travel none
sudo doorman profile Default
check "without the limit it works again" within 10 fetch https://www.iana.org
sudo doorman limit Default /usr/bin/curl 1 KB a day
fetch https://www.iana.org  # because it counts from now on
check "a limit can be for one app" alert 'get name of first static text of window 1 whose name contains "curl has reached its limit of 1 KB a day"'
check "that can be closed too" alert 'click button "OK" of window 1'
check "this app can't connect then" is_refused https://www.iana.org
check "others can" python3 -c 'import urllib.request; urllib.request.urlopen("http://example.com", timeout=10)'
check "the command says so" shows "^Limit for curl: [0-9.]+ KB of 1 KB used since [0-9:]+$" doorman status
sudo doorman limit Default /usr/bin/curl none
check "without its limit, it connects again" within 10 fetch https://www.iana.org
sudo doorman limit Default 1 GB for 1 min
tells 80 "The data limit of 1 GB has ended" "" >ended.txt & ended=$!
hosts=https://raw.githubusercontent.com/blocklistproject/Lists/master/gambling.txt
domains=https://raw.githubusercontent.com/hagezi/dns-blocklists/main/wildcard/gambling.medium-onlydomains.txt
past_doorman /usr/bin/curl --silent --compressed $hosts --output hosts.txt $domains --output domains.txt
listed=$(awk 'NR == FNR { on_other_list[$1]; next }
    $1 == "0.0.0.0" {
        name = $2
        while (!(name in on_other_list) && sub(/^[^.]*[.]/, "", name));
        if (!(name in on_other_list)) { print $2; exit }
    }' domains.txt hosts.txt)
site_address() { /usr/bin/curl --silent --output /dev/null --write-out '%{remote_ip}' http://www.iana.org; }
address=$(site_address)
visit_listed() { fetch --max-time 5 --resolve "$listed:80:$address" "http://$listed"; }  # at another server
check "the window has a page for blocklists" within 10 page Blocklists press
check "a list can be switched on there" within 10 page Gambling press
check "Doorman makes it from two lists" \
    within 60 shows "^[*] Gambling: [0-9]{6,} entries, without [0-9]+ duplicates$" doorman blocklists
check "each says how old it is" \
    shows "^  [*] Block List Project: Gambling  $hosts: [0-9]{6} entries, changed 20[-0-9]+, checked 20" doorman blocklists
check "its own downloads pass by it" refute logs "curl \(raw.githubusercontent.com\|iana.org\):"
check "the page shows the addresses" within 10 page "Addresses of Gambling" click
sleep 2
screencapture -x blocklists.png
check "nothing reaches the hosts on it" refute visit_listed
sudo doorman allow /usr/bin/curl "$listed"
check "a rule that names a host comes first" visit_listed
sudo doorman remove /usr/bin/curl "$listed"
sudo doorman allow /usr/bin/curl  # or it would ask
check "an address can be switched off" within 10 page "Block List Project: Gambling" press
check "then its hosts are in reach" within 10 visit_listed
sudo doorman remove /usr/bin/curl
last_check() { doorman blocklists | sed -nE 's/.*HaGeZi Gambling.*, checked (.*)$/\1/p'; }
before=$(last_check)
check "a click looks for new versions" page "Look for new versions now" press
is_checked_again() { [[ $(last_check) > "$before" ]]; }
check "Doorman asks for them" within 30 is_checked_again
check "a purpose can be switched off" sudo doorman remove-blocklist Gambling
check "a notification says that the time of a limit is over" wait $ended
cat ended.txt
check "then there is none" refute grep -q "^limit" "$rules"

printf https://example.com/pasted.txt | pbcopy
front
check "a field can have the focus" within 10 page "Another list, by its address" focus
osascript -e 'tell application "System Events" to keystroke "v" using command down'
sleep 1
screencapture -x pasted.png
check "an address can be pasted" page "Add this list" press
check "that adds the list" within 10 grep -qx https://example.com/pasted.txt /etc/doorman.blocklists
sudo doorman remove-blocklist https://example.com/pasted.txt

pbcopy <<'EOS'
You can block these:

```text
# Name: From an AI
ex*ple.edu                 # any site
http://example.net/ads/*   # a part of a site
https://example.net/ads/*  # HTTPS hides this
/usr/bin/openssl *         # a program
```
EOS
check "a list can be imported from the clipboard" within 10 page "Import from the clipboard" press
check "its lines are shown first" within 10 page "ex*ple.edu"
check "nothing has changed yet" refute test -e "/etc/doorman.lists/From an AI.txt"
sleep 1
screencapture -x import.png
check "it can be added" page "Add this list" press
is_imported() { doorman blocklists | grep -qx "\* From an AI: 3 entries"; }
check "Doorman uses it" within 10 is_imported
sudo doorman allow /usr/bin/curl
check "a star stands for any characters" is_refused https://example.edu
check "a part of a site can be blocked" is_refused http://example.net/ads/1.js
check "the rest of the site stays" fetch http://example.net/
/usr/bin/curl --silent --max-time 20 http://example.net/ --output rest.html http://example.net/ads/1.js --output ads.html
check "both can come over one connection" test -s rest.html -a ! -s ads.html
# As browsers do without encryption: they connect before they need it, and name the site only then.
ask_late() { (sleep 2; printf 'GET / HTTP/1.1\r\nHost: %s\r\n\r\n' "$1"; sleep 3) | /usr/bin/nc -w 5 example.net 80; }
sudo doorman allow /usr/bin/nc
check "an app can name its site late" shows "^HTTP/1.1 " ask_late example.net
check "the list applies to that as well" refute shows "^HTTP/1.1 " ask_late example.edu
sudo doorman remove /usr/bin/nc
/usr/bin/openssl s_client -connect example.com:443 </dev/null >/dev/null 2>&1 &
is_blocked_by_list() { doorman log --search "$1" | grep -q ",block,From an AI,"; }
check "a program can be on a list" within 10 is_blocked_by_list openssl
check "the log names the list" is_blocked_by_list example.edu
check "the command says what a list blocks" grep -Eq "^ +[0-9]+  ex\*ple.edu  # any site$" <(doorman show-blocklist "From an AI")
check "it explains the block" shows "^Blocked by  The list From an AI$" doorman explain /usr/bin/curl example.edu
check "an own list can be deleted" sudo doorman delete-blocklist "From an AI"

# A made-up name for the server of example.com. A real imitation would lead to criminals.
printf '%s paypa1.example\n' "$answering" | sudo tee -a /etc/hosts >/dev/null
doorman set warnings notify
check "an app reaches a site that imitates another one" fetch http://paypa1.example/
check "a notification warns about it" can_be_clicked "curl → paypa1.example"
check "that leads to the page of this warning" within 30 page "Block in every app…"
screencapture -x warning.png
check "so does the command" shows "^  This looks like paypal.com, but it is another address" doorman warnings
check "the window has a page for this" within 10 page Privacy press
sleep 1
screencapture -x privacy.png
check "the site can be blocked there" within 10 page "Block curl → paypa1.example" press
check "then no app reaches it" within 10 is_refused http://paypa1.example/
check "the warning is gone" within 10 refute shows "paypa1.example" doorman warnings
sudo doorman remove "*" "*.paypa1.example"
sudo doorman remove /usr/bin/curl
doorman set warnings list
echo "--- what Doorman would warn about on this Mac"; doorman warnings
echo "--- whom the apps have contacted"; doorman privacy; echo "--- end"
check "the log can have one line for each domain" \
    grep -Eq "^/usr/bin/curl,.*,allow,,[*a-z.]*iana.org," <(doorman log --by-domain --no-blocked --search curl)
check "the log leaves out what an earlier one had" test "$(doorman log --new | wc -l)" -gt "$(doorman log --new | wc -l)"
check "it has a question for an AI" grep -q "# Name: Ads and trackers" <(doorman log --for-ai)
check "it sums up the countries" grep -q "^United States," <(doorman log --by-country)
genuine="$HOME/Genuine.app/Contents/MacOS/genuine"
mkdir -p "$(dirname "$genuine")"
cp "$(find "$RUNNER_TOOL_CACHE/node" -path "*/bin/node" | sort | tail -1)" "$genuine"  # signed by its developer
sudo doorman allow "$HOME/Genuine.app"
check "a signed app can connect" \
    "$genuine" -e 'require("https").get("https://www.iana.org", () => process.exit(0)).on("error", () => process.exit(1))'
check "the log says who signed it" grep -Eq "Genuine.app.*Node.js Foundation \(HX7739G8FX\),allow,,www.iana.org" <(doorman log)
sudo launchctl kickstart -k system/com.local.doorman  # forgets which code it has seen
within 10 redirects
update="$HOME/genuine-update"
cp "$(find "$RUNNER_TOOL_CACHE/node" -path "*/bin/node" | sort | head -1)" "$update"  # another version
"$genuine" -e 'setTimeout(() => require("https").get("https://www.iana.org", () => process.exit(0)), 3000)' & request=$!
sleep 1
mv "$update" "$genuine"  # at once, as updaters do
check "an app can update itself while it runs" wait $request
codesign --force --sign - "$genuine"  # now it doesn't say who has made it
"$genuine" -e 'require("https").get("https://www.iana.org", () => process.exit(0))' & request=$!
check "an alert says that another program has its place" \
    alert 'get name of first static text of window 1 whose name contains "“Genuine” has another signature now"'
screencapture -x signer.png
check "Block can be clicked" alert 'click button "Block" of window 1'
check "the other program can't use the app's rule" refute wait $request
is_logged() { doorman log | grep -Eq "$1"; }
check "the log says what macOS has found out" is_logged "Genuine.app.*,Ad hoc signature · publisher unverified,block,"
if [ "$(uname -m)" = x86_64 ]; then  # Apple silicon runs nothing without a signature
    codesign --remove-signature "$genuine"
    "$genuine" -e 'require("https").get("https://www.iana.org", () => process.exit(0))' & request=$!
    check "a program without a signature is another one too" alert 'click button "Block" of window 1'
    check "it can't use the rule either" refute wait $request
    check "the log says that it has none" is_logged "Genuine.app.*,No signature · publisher unknown,block,"
fi
quick=()
for _ in {1..30}; do /usr/bin/nc -z -w 1 www.iana.org 80 >/dev/null 2>&1 & quick+=($!); done  # they quit at once
wait "${quick[@]}"
check "a program that quits at once is Apple's, or it wasn't checked" \
    refute is_logged "^/usr/bin/nc,.*,(No signature|Ad hoc|Invalid|Certificate|Legacy|Signature not checked · macOS)"
doorman log | grep "^/usr/bin/nc," | cut -c1-200
check "a profile can have this network" sudo doorman add-network Travel "GitHub's network"
check "it is used there" within 10 in_use Travel
sudo doorman remove-network Travel "GitHub's network"
check "and only there" within 10 in_use Default
check "the window has the profile" within 10 page Default press
check "with its settings" within 10 page "Use on this network" show
sleep 1
screencapture -x settings.png
check "it leads to its rules" within 10 page "All rules" press
check "they can be removed there" within 10 page "Remove block /usr/bin/curl example.org"
screencapture -x rules.png
check "a profile can be made in the window" within 10 page "New profile" press
check "it gets a name" within 10 page "Name" focus
osascript -e 'tell application "System Events" to keystroke "Desk"'
check "it blocks nothing by itself" within 10 page "Block list*" press  # the programs of this Mac's runner go on
check "it can be for the network of this Mac" within 10 page "This internet connection*" press
check "which gets a name, too" within 10 page "Name of this internet connection" focus
osascript -e 'tell application "System Events" to keystroke "Office"'
sleep 1
screencapture -x new-profile.png
check "one click adds both" within 10 page "Add profile" press
check "Doorman uses it at once" within 10 shows "^[*] Desk [(]block-list, on Office[)]$" doorman profiles
sudo doorman remove-network Desk Office
check "without the network, the one from before is back" within 10 in_use Default
sudo doorman remove-profile Desk

# The screenshots go into the log too, for whoever can't open a run's downloads.
print_pictures() {  # print_pictures <height> <width> <top> <left> <name...>
    local image
    for image in "${@:5}"; do
        sips -c "$1" "$2" --cropOffset "$3" "$4" "$image.png" --out crop.png >/dev/null
        sips -s format jpeg -s formatOptions 70 crop.png --out "$image.jpg" >/dev/null
        echo "--- begin $image.jpg"; base64 <"$image.jpg" | fold -w 200; echo "--- end $image.jpg"
    done
}
width=$(sips -g pixelWidth menu.png | awk '/pixelWidth/ {print $2}')
print_menu() { print_pictures 420 960 0 $((width - 960)) "$@"; }
print_menu menu asked switched permission notification
print_pictures 420 480 130 $(((width - 480) / 2)) question
print_pictures 620 800 110 $(((width - 800) / 2)) list
print_pictures 620 800 110 $(((width - 800) / 2)) window data month session about report browser speed icons columns for-ai warning connections days map schedule blocklists pasted import privacy \
    settings rules new-profile limit signer

# Another process, WebKit's, makes Safari's connections.
check "a rule can name Safari" sudo doorman block /Applications/Safari.app example.net
open -a Safari https://example.net
check "the rule applies to Safari" within 30 logs "block .*/Safari.app/Contents/MacOS/Safari example.net:443"

sudo doorman slow /usr/bin/curl static.rust-lang.org to 4 Mbit/s
# From the first byte on, because the start can take seconds on a busy Mac.
times='%{size_download} %{time_starttransfer} %{time_total}'
speed=$(/usr/bin/curl --silent --max-time 8 --output /dev/null --write-out "$times" $large_file | awk '{ print int($1 / ($3 - $2)) }')
echo "$speed bytes a second"
is_half_a_megabyte() { awk "BEGIN { exit !(350000 < $speed && $speed < 560000) }"; }
check "a site can be slower" is_half_a_megabyte
sudo doorman slow /usr/bin/curl static.rust-lang.org never
sudo doorman slow /usr/bin/curl to 4 Mbit/s
speed=0
for part in $(for _ in 1 2; do
    /usr/bin/curl --silent --max-time 8 --output /dev/null --write-out '%{speed_download} ' $large_file &
done; wait); do speed=$(awk "BEGIN { print $speed + $part }"); done
echo "$speed bytes a second for two downloads"
check "all connections of an app can share a speed" is_half_a_megabyte
sudo doorman slow /usr/bin/curl never

sudo doorman pause /usr/bin/curl "*" above 4 Mbit/s over 5 s for 10 min
fetch --limit-rate 2M $large_file & download=$!
site="block /usr/bin/curl static.rust-lang.org"
check "a large download is too fast" within 10 shows "^$site until " doorman rules
check "that ends it" within 10 refute kill -0 $download
check "its site is blocked for a while" is_refused $large_file
check "other sites aren't" fetch https://www.iana.org
check "a notification says so" tells 20 "curl is blocked at static.rust-lang.org until" /usr/bin/curl
open_menu
check "the menu shows the data of this month" within 10 menu "Show the data of this session"
check "the menu has the app" within 10 menu "Connections of curl" click
check "a site opens" within 10 menu "rust-lang.org: *" click
check "it says until when the site is blocked" within 10 menu "blocked until*"
screencapture -x paused.png
click_door
sudo doorman pause /usr/bin/curl "*" never
sudo doorman allow /usr/bin/curl static.rust-lang.org
check "the icons come from the sites" sudo find /var/db/doorman/icons -size +0 -name "*.org" | grep .
sudo ls -l /var/db/doorman/icons
check "a new Doorman keeps connections for 30 days" shows "after 30 days[.]$" doorman keep-log
check "it says how large the log is" \
    shows "^The log has .* now[.] The oldest connections are from (today|yesterday)[.]" doorman keep-log  # after midnight
check "the log can have another limit" sudo doorman keep-log 2 GB
check "that one counts" shows "once the log is larger than 2 GB[.]$" doorman keep-log
check "the window has the settings" within 10 page Settings press
check "with that limit" within 10 page "2 GB" show
screencapture -x old-data.png
check "it warns before it keeps everything" within 10 page Never press
check "that can be cancelled" within 10 page Cancel press
check "then nothing has changed" shows "larger than 2 GB[.]$" doorman keep-log
sudo doorman keep-log 30 days
check "all that is set up can be saved to a file" within 10 page "Save to a file…" press
check "macOS asks for the place" within 15 is_shown 'window "Save" of process "Doorman"'
sleep 1
osascript -e 'tell application "System Events" to key code 36'
saved_state() { find ~ -maxdepth 2 -name "Doorman 20*.txt" 2>/dev/null | grep .; }
check "the file is there" within 10 saved_state
check "the page says that it is private" within 10 page "Saved. *"
screencapture -x state.png
check "a file can be loaded" within 10 page "Load from a file…" press
check "macOS asks which one" within 15 is_shown 'window "Open" of process "Doorman"'
closes() {  # closes <window>: presses Escape, which a new one doesn't take at once
    cancel
    sleep 1
    refute is_shown "$1"
}
check "someone can change their mind" within 10 closes 'window "Open" of process "Doorman"'
check "without the limit, it downloads again" fetch --max-time 60 $large_file

fetch --limit-rate 1200k $large_file & download=$!
open_menu
check "the menu says which site an app downloads from" within 20 menu "MB/s · rust-lang.org*"
check "so does the command" within 20 shows "^ +1[.][0-9] MB/s now .* static.rust-lang.org  /usr/bin/curl$" doorman data hosts
screencapture -x busy.png
kill $download
check "the app has the other site too" within 10 menu "Connections of curl" click
check "that one opens as well" within 10 menu "iana.org: *" click
check "the menu has a field for any speed" within 10 menu "Another speed" click
osascript -e 'tell application "System Events" to keystroke "3.3"' -e 'tell application "System Events" to key code 36'
check "it sets the limit" within 10 shows "^slow /usr/bin/curl www.iana.org to 26.4 Mbit/s$" doorman rules  # 3.3 MB/s
screencapture -x typed.png
# It had a letter while it was blocked.
check "a site has its icon once an app may connect there" within 10 sudo test -s /var/db/doorman/icons/rust-lang.org
sudo doorman slow /usr/bin/curl www.iana.org never

menu "All connections of curl" show
sleep 1
check "the app has a speed for all its connections" within 10 menu "All connections of curl" click
check "it can be chosen" within 10 menu "0.31" click  # MB/s
check "that is one limit" within 10 grep -qx "slow /usr/bin/curl \* to 2.5 Mbit/s" "$rules"
sudo doorman slow /usr/bin/curl never
check "the menu has a simple mode" within 10 menu Simple click
check "the app stays open, and each site has one switch" within 10 menu "curl to iana.org" click
check "that is one rule" within 10 grep -qx "block /usr/bin/curl site:iana.org" "$rules"
check "it applies at once" is_refused https://www.iana.org
sleep 1
check "another click allows the site again" menu "curl to iana.org" click
check "that is a rule too" within 10 grep -qx "allow /usr/bin/curl site:iana.org" "$rules"
check "the site is back" fetch https://www.iana.org
sleep 1
screencapture -x simple-menu.png
print_menu paused busy typed simple-menu
check "it leads to the window" within 10 menu "Open Doorman…" click
sleep 2
check "the data can have a limit there" within 10 page "Set a limit…" press
check "someone chooses the amount first" within 10 page "Amount" focus
osascript -e 'tell application "System Events" to keystroke "2"'  # chooses the next that begins with it
check "the page says what that means" within 10 page "2 GB available from now*"
screencapture -x editor.png
check "nothing has changed until then" refute grep -q "^limit" "$rules"
check "a click asks for the approval" page "Set 2 GB limit…" press
check "that is a limit" within 10 grep -Eqx "limit 2 GB from .* until .*" "$rules"
check "it counts from now on" shows "^Limit: .* of 2.00 GB used since [0-9:]+$" doorman status
sudo doorman limit Default 100 GB for 24 h  # the updates of macOS could reach the other one, and its notice takes the keyboard
sudo doorman add-ai-app /usr/bin/curl
check "a program may restrict an app that someone has chosen" \
    shows "^Done without asking" doorman block /usr/bin/curl www.iana.org
check "that applies at once" is_refused https://www.iana.org
check "a notification says who it was" tells 20 "test-package.sh has restricted curl" "?terminal#changes"
check "the command knows it too" shows "  block /usr/bin/curl www.iana.org  [(]Default, by test-package.sh[)]$" doorman ai-changes
sleep 2
screencapture -x ai.png
check "the window shows it, and a click takes it back" within 10 page "Take back: curl is blocked at www.iana.org" press
check "the site is back then" within 10 fetch https://www.iana.org
doorman slow /usr/bin/curl www.iana.org to 1 Mbit/s
check "the command takes it back as well" shows "^Taken back" doorman undo
check "nothing is left of it" refute grep "www.iana.org" "$rules"
sudo doorman remove-ai-app /usr/bin/curl
check "ads can be switched off" within 10 page "Block ads and trackers" press
has_every_list() { [[ $(doorman blocklists | grep -Ec "^  [*] .* [0-9]{5,} entries, changed 20.*, checked 20") == 5 ]]; }
check "Doorman downloads all five lists for that" within 120 has_every_list
check "it has one list without duplicates" \
    shows "^[*] Ads, trackers and malware: [0-9]{6,} entries, without [0-9]{6,} duplicates$" doorman blocklists
check "the command looks for new versions" shows "^  [*] hBlock .* checked $(date +%F)" doorman update-blocklists
doorman blocklists
past_doorman /usr/bin/curl --silent --compressed --output /dev/null --write-out 'hBlock sends %{size_download} bytes\n' \
    https://hblock.molinero.dev/hosts
memory() { sudo vmmap -summary "$(pgrep -f 'doorman run')" | grep "Physical footprint\|^MALLOC\|^VM_ALLOCATE\|^TOTAL"; }
memory
sudo doorman allow /usr/bin/curl  # a list still comes before that
for site in www.apple.com www.google.com web.whatsapp.com www.facebook.com www.wikipedia.org github.com; do
    check "$site isn't on it" fetch --location "https://$site"
done
check "an ad is" is_refused https://googleads.g.doubleclick.net
sudo doorman remove /usr/bin/curl
sleep 2
screencapture -x simple.png
print_pictures 620 800 110 $(((width - 800) / 2)) old-data editor simple ai
check "ads can be switched on again" within 10 page "Block ads and trackers" press
check "then no list is in use" within 10 refute grep -q "^https" /etc/doorman.blocklists
memory
check "the window has the advanced mode too" within 10 page Advanced press
check "with its pages" within 10 page Connections press
is_dark() {  # whether the middle of the window is
    local start
    screencapture -x look.png
    sips -c 300 300 --cropOffset 300 $(((width - 300) / 2)) look.png --out spot.png >/dev/null
    sips -z 8 8 -s format bmp spot.png --out spot.bmp >/dev/null
    start=$(od -An -tu4 -j10 -N4 spot.bmp)
    od -An -v -tu1 -j$((start)) spot.bmp | tr -s ' ' '\n' | awk 'NF { all++; dark += $1 < 100 } END { exit !(dark * 2 > all) }'
}
check "the window is light like the Mac" refute is_dark
check "a command can change the theme" doorman set theme dark
check "the window follows" within 10 is_dark
doorman set theme system
check "then it is like the Mac again" within 10 refute is_dark
check "a command can change the mode" doorman set mode simple
check "the open window follows" within 20 page "Save data"
check "it leads to the settings" within 10 page Settings press
check "with the theme" within 10 page "Like the Mac"
check "and back" within 10 page Done press
sudo doorman limit Default none

doorman set mode advanced
streaming_file=/etc/doorman.streaming-sites
check "the window has a page for streaming sites" within 20 page "Streaming sites" press
check "another address can be added" within 10 page "Another address" focus
osascript -e 'tell application "System Events" to keystroke "*.static.rust-lang.org"'
check "with a name" within 10 page "Its site" focus
osascript -e 'tell application "System Events" to keystroke "Rust"'
check "a click adds it" page "Add this address" press
check "it is on the list then" within 10 grep -qx "[*].static.rust-lang.org Rust" $streaming_file
sleep 2
screencapture -x streaming.png
print_pictures 620 800 110 $(((width - 800) / 2)) streaming
check "a site can be switched off" within 10 page YouTube press
check "its videos aren't slower then" within 10 grep -qx "# [*].googlevideo.com YouTube" $streaming_file
sudo doorman reset-streaming-sites
doorman set mode simple

# Apple's example comes in many qualities. The title of the page says which one Safari plays.
stream=https://devstreaming-cdn.apple.com/videos/streaming/examples/img_bipbop_adv_example_ts/master.m3u8
video_height() {  # video_height <name> <seconds>: after a while of playing, with more time to get to a good quality
    cat >"$1.html" <<EOS
        <video autoplay muted src="$stream"></video>
        <script>setInterval(() => document.title = "height " + document.querySelector("video").videoHeight, 500)</script>
EOS
    height() { osascript -e 'tell application "System Events" to get name of window 1 of process "Safari"' | tr -dc '0-9'; }
    has_lines() { [ "0$(height)" -ge "$1" ]; }
    open -a Safari "$1.html"
    sleep 20
    within 60 has_lines 1 >&2
    within "$2" has_lines 540 >&2
    height
    screencapture -x "$1.png"
    osascript -e 'tell application "System Events" to tell process "Safari" to keystroke "w" using command down' >&2
}
sudo doorman allow "*" devstreaming-cdn.apple.com
fast=$(video_height fast 60)
sudo doorman add-streaming-site "Apple's example" "$stream"  # as copied from the browser
check "the list has another site" shows "^  on   [*].devstreaming-cdn.apple.com  [(]added[)]$" doorman streaming-sites
sudo doorman slow streaming to 1.1 Mbit/s
slow=$(video_height slow 10)
echo "Safari plays the video with ${fast:-no} lines, and with a speed limit ${slow:-no}"
if [ "${fast:-0}" -lt 540 ] && [ "$(sw_vers -productVersion | cut -d. -f1) $(uname -m)" = "26 x86_64" ]; then
    echo "GitHub's Intel Mac with macOS 26 is too slow for a better quality at times, so it can't tell."
else
    check "a streaming site then chooses a lower quality" test "${slow:-0}" -gt 0 -a "${slow:-0}" -lt "${fast:-0}"
fi

# With the app that people get, and not a build for tests. Both ways take turns, because GitHub's line isn't always as fast.
huge_file=https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.23.3/codeql-bundle.tar.gz
speed() {  # speed [past_doorman]: of half a gigabyte, in Mbit/s
    "$@" /usr/bin/curl --silent --location --max-time 30 --range 0-499999999 --output /dev/null \
        --write-out '%{speed_download}\n' $huge_file | awk '{ print int($1 * 8 / 1000000) }'
}
worked() { ps -o time= -p "$(pgrep -f "doorman run")" | awk -F: '{ print $1 * 60 + $2 }'; }  # in seconds
middle() { sort -n "$1" | sed -n 2p; }
stays_fast() {  # enough for most lines at home, or at least half as fast
    local with without
    with=$(middle with.txt) without=$(middle without.txt)
    echo "Large downloads have $with Mbit/s, and $without past Doorman, which works $1 s for each gigabyte"
    [ "$with" -gt 300 ] || [ "$with" -gt $((without / 2)) ]
}
for host in github.com release-assets.githubusercontent.com; do sudo doorman allow /usr/bin/curl $host; done
before=$(worked)
for _ in 1 2 3; do speed >>with.txt; speed past_doorman >>without.txt; done
check "a fast download stays fast" stays_fast "$(echo "$(worked) $before" | awk '{ printf "%.1f", ($1 - $2) / 1.5 }')"

# The firewall in System Settings blocks incoming connections, and a redirected one is incoming to Doorman.
# It can block the replies to name lookups too, so curl gets the address.
sudo doorman block /usr/bin/curl blocked.test
address=$(site_address)
decides() {  # whether an allowed page loads and a blocked one doesn't
    local allowed=(--max-time 5 --resolve "www.iana.org:80:$address" http://www.iana.org)
    if ! fetch "${allowed[@]}"; then
        echo "Past Doorman, the site at $address says:"
        past_doorman /usr/bin/curl --silent --show-error --head "${allowed[@]}" 2>&1 | head -1
        return 1
    fi
    refute fetch --max-time 5 --resolve "blocked.test:80:$address" http://blocked.test
}
system_firewall() { sudo /usr/libexec/ApplicationFirewall/socketfilterfw "$@"; show_filter; }
check "it decides" decides
system_firewall --setglobalstate on
check "it decides with the firewall in System Settings" within 10 decides
system_firewall --setblockall on
check "it decides while that blocks all incoming connections" within 10 decides
system_firewall --setblockall off
system_firewall --setglobalstate off
check "it decides after that is off again" within 10 decides

goes_on() {
    [ "$(pgrep -x Doorman)" = "$menu_process" ] && return
    head -c 3000 ~/Library/Logs/DiagnosticReports/Doorman*
    return 1
}
check "the icon has never crashed" goes_on
check "the icon can be hidden" launchctl bootout "gui/$(id -u)/com.local.doorman.menu"
check "it is hidden" within 10 refute pgrep -x Doorman
check "it isn't an update yet" refute shows "^Updated: " doorman about
check "a newer version installs over it" bash "$package/install.sh"
check "it says when that was" shows "^Updated: $(date +%Y-%m-%d) " doorman about
check "the rules stay" grep -qx "allow /usr/bin/curl example.com" "$rules"
check "it runs again" within 10 redirects
check "the icon is back" within 10 pgrep -x Doorman
sudo doorman block /usr/bin/nc until restart
check "it can be turned off" sudo launchctl bootout system/com.local.doorman
check "the redirect is gone meanwhile" within 10 refute redirects
open_menu
sleep 1
screencapture -x off.png
osascript -e 'tell application "System Events" to key code 53'
check "Escape closes the menu" within 10 refute is_shown "$popover"
check "it can be turned on again" sudo launchctl bootstrap system /Library/LaunchDaemons/com.local.doorman.plist
check "the redirect is back" within 10 redirects
check "a rule can last until the Mac restarts" grep -qx "block /usr/bin/nc \* until restart" "$rules"
echo "another start" | sudo tee /var/db/doorman/boot >/dev/null
sudo launchctl kickstart -k system/com.local.doorman
check "then it ends" within 10 refute grep -q "until restart" "$rules"
check "the redirect is back again" within 10 redirects
nc -l 4567 & process=$!
sudo doorman block /usr/bin/nc until quit
sleep 3
check "a rule can last while an app runs" grep -qx "block /usr/bin/nc \* until quit" "$rules"
kill $process
check "it ends when the app quits" within 10 refute grep -q "until quit" "$rules"
open /Applications/Doorman.app
check "it opens from the Applications folder" within 10 is_shown 'window "Doorman" of process "Doorman"'

# Without a profile, connections don't even pass Doorman.
door_says() {
    osascript -e 'tell application "System Events" to get {title, description, help} of menu bar item 1 of last menu bar of process "Doorman"' |
        grep "$1"
}
doorman set mode advanced
sudo doorman block /usr/bin/curl example.net
check "a site is blocked at first" is_refused https://example.net
open_menu
while true; do fetch https://example.net 2>/dev/null; sleep 1; done & trying=$!
check "a dot shows that an app keeps trying" within 10 menu "Trying to connect, but blocked"
check "so does the command" within 10 shows "^  doorman allow /usr/bin/curl example.net$" doorman status
screencapture -x trying.png
kill $trying
check "the dot goes away" within 20 refute menu "Trying to connect, but blocked"
use_profile() {  # use_profile <present one> <wanted one>. A click gets lost if macOS takes the focus just then, such as for an update.
    menu "$2" click || { menu "Profile: $1" click && sleep 0.5 && menu "$2" click; }
}
check "the menu has the profile" within 10 menu "Profile: Default"
check "Doorman can be off" within 10 use_profile Default Off
check "then connections pass by it" within 10 refute redirects
check "the site can be reached" fetch https://example.net
check "the menu says that it is off" within 10 menu "Doorman is off, so every app can connect*"
check "so does the door" within 5 door_says "Doorman is off"
screencapture -x no-profile.png
check "so does the command" shows "^Doorman is off, because no profile is in use" doorman status
sudo launchctl kickstart -k system/com.local.doorman
sleep 4
check "it stays off after a restart" refute redirects
open_menu
check "the list of profiles is still there" within 10 menu "Profile: Off"
check "a profile can be chosen again" within 10 use_profile Off Default
check "then Doorman is on" within 10 redirects
check "the site is blocked again" is_refused https://example.net
check "the door is as before" within 5 refute door_says "Doorman is off"

# So that someone can watch the connections while they work in another app.
is_pinned() { is_shown 'window "Doorman live" of process "Doorman"'; }
is_in_front() { osascript -e 'tell application "System Events" to get name of first process whose frontmost is true' | grep -qx "$1"; }
open_menu
check "the menu can be pinned" within 10 menu Pin click
check "it gets a window of its own" within 10 is_pinned
check "the menu itself closes" within 5 refute is_shown "$popover"
# Away from the notifications of macOS, which are above it and would take the clicks.
check "it can be moved" osascript -e "tell application \"System Events\" to set position of window \"Doorman live\" of process \"Doorman\" to {$((width - 900)), 60}"
osascript -e 'tell application "Finder" to activate'
check "another app comes to the front" within 10 is_in_front Finder
check "the pinned menu stays" within 10 pinned "Connections of curl"
check "a click in it counts" pinned "Connections of curl" click
check "it opens the app there" within 10 pinned "example.com: *"
check "the other app stays in front" is_in_front Finder
check "nothing is blocked now" within 20 refute pinned "Trying to connect, but blocked"
fetch https://example.net 2>/dev/null
check "it goes on showing what happens" within 5 pinned "Trying to connect, but blocked"
screencapture -x pinned.png
check "another click on the pin closes it" pinned Pin click
check "then it is gone" within 5 refute is_pinned
open_menu
check "the menu is as before" within 10 menu "Connections of curl"
check "it can be pinned again" menu Pin click
check "that window is there" within 10 is_pinned
click_door
check "the door closes it too" within 5 refute is_pinned
open_menu
check "it can be pinned once more" within 10 menu Pin click
check "the window is there again" within 10 is_pinned
osascript -e 'tell application "System Events" to click button 1 of window "Doorman live" of process "Doorman"' >/dev/null
check "its own button closes it" within 5 refute is_pinned
check "the settings know that" shows "^pin off$" doorman settings
check "a command pins it again, right after that" doorman set pin on
check "that window opens by itself" within 10 is_pinned
check "with the apps" within 10 pinned "Connections of curl"
doorman set pin off
check "and closes" within 10 refute is_pinned
click_door
check "then the door opens the menu" within 5 is_shown "$popover"
click_door
print_menu trying no-profile pinned

open_menu
check "Doorman can quit" within 10 menu "Quit Doorman…" click
runs() { pgrep -f "doorman run" >/dev/null; }
check "that stops the firewall" within 25 refute runs
check "it closes the door" within 10 refute pgrep -x Doorman
check "the redirect is gone then" refute redirects
check "apps connect directly then" fetch https://example.net
open /Applications/Doorman.app
check "the app says that it isn't running" within 15 page "Doorman isn’t running, so every app can connect*"
screencapture -x stopped.png
# There is no firewall yet that could ask, so macOS asks for an administrator's password itself.
sudo security authorizationdb read system.privilege.admin >admin.plist 2>/dev/null
sudo security authorizationdb write system.privilege.admin allow
check "it can start the firewall" page "Start Doorman…" press
check "connections pass Doorman again" within 25 redirects
sudo security authorizationdb write system.privilege.admin <admin.plist
check "the site is blocked then" is_refused https://example.net
check "the window shows the profile again" within 10 page "All rules"
kill "$(pgrep -x Doorman)"  # someone has opened this one by hand
launchctl bootstrap "gui/$(id -u)" /Library/LaunchAgents/com.local.doorman.menu.plist
check "launchd opens the door again" within 10 pgrep -x Doorman
sleep 5  # until macOS has moved it to its place in the menu bar

ask_again
open_menu
check "Doorman can only quit with an approval" within 10 menu "Quit Doorman…" click
check "macOS asks for it" within 10 asks "Doorman is trying to quit, so that every app can connect"
check "nothing stops before that" redirects
cancel
sleep 3
check "nor after a no" redirects
menu_process=$(pgrep -x Doorman)  # another one since the update
kill "$menu_process"
is_restarted() { pgrep -x Doorman | grep -qvx "$menu_process"; }
check "launchd brings the icon back" within 20 is_restarted

# As on the first day, without installing it again.
always_approve
sudo doorman add-profile Another ask
state=$HOME/state.txt
check "the state can be saved to a file" doorman export "$state"
check "only its owner can read it" shows "^-rw-------" ls -l "$state"
check "a reset keeps what was there" shows "To go back: doorman import /etc/doorman[.]saved/20" doorman reset rules
has_profile() { doorman profiles | grep -q "^  Another "; }
check "then the profile is gone" refute has_profile
check "loading the file says what changes" shows "add the profile .*Another.*, which asks about each app" doorman import "$state"
check "then it is back" has_profile
check "it goes on" redirects
check "it can be reset" doorman reset everything
check "the rules are those of the first day" diff "$rules" "$package/doorman.rules"
has_logged() { doorman log 30 | grep -q "^/usr/bin/curl,"; }
check "its log is empty" within 5 refute has_logged
check "it looks as on the first day" shows "^mode simple" doorman settings
check "it still knows since when it is here" shows "^Installed: 20" doorman about
check "it goes on" redirects
ask_again

# macOS can install a package, but not remove it. So Doorman does that itself.
doorman uninstall everything >answer.txt 2>&1 &
check "macOS asks before Doorman goes" \
    within 10 asks "Doorman is trying to uninstall itself, with all your rules, profiles and lists"
screencapture -x uninstall.png
check "nothing goes before that" redirects
enter_password
leftovers() {
    sudo find /Applications /Library/{PrivilegedHelperTools,LaunchDaemons,LaunchAgents} /usr/local/bin ~/Library \
        /private/{etc,var/db,var/run} -maxdepth 4 -iname "*doorman*" 2>/dev/null
}
is_gone() { refute runs && refute pgrep -x Doorman && refute redirects && [ -z "$(leftovers)" ]; }
check "then nothing of it is left" within 30 is_gone
leftovers
check "apps connect directly" fetch https://www.iana.org

# Many people only drag the app to the Trash.
check "it installs again" install
check "it runs again" within 10 redirects
sudo mv /Applications/Doorman.app "$HOME/Doorman in the Trash.app"
check "without its app, it offers to remove the rest" within 20 \
    asks "uninstall the rest of itself, because its app is no longer in the Applications folder"
enter_password
check "the rest goes then" within 30 refute test -e /Library/PrivilegedHelperTools/doorman
check "the rules stay for the next time" test -e "$rules"

# What everyone does who has version 0.3. The name of the imported list stands for one of Doorman's own since then.
sudo rm -rf /etc/doorman.*
mkdir before
/usr/bin/curl --silent --show-error --fail --location --max-time 60 \
    "https://github.com/senavirathne/Doorman/releases/download/v0.3.0/$(echo Doorman-*.tar.gz)" | tar -xz -C before
check "version 0.3 installs" bash before/Doorman/install.sh
check "it runs" within 10 redirects
sudo doorman block /usr/bin/nc old.example
sudo doorman limit Default 1 GB a month
sudo doorman add-blocklist https://raw.githubusercontent.com/StevenBlack/hosts/master/hosts
echo casino.example >gambling.txt
sudo doorman import-blocklist Gambling gambling.txt
fetch https://www.iana.org
check "it counts data" within 10 shows "[KM]B today .* /usr/bin/curl$" doorman data
check "it has the public list" within 60 shows "StevenBlack/hosts/master/hosts: [0-9]{5,} entries" doorman blocklists
check "an update installs over it" install
check "it finds out since when there was an earlier one" shows "^$(date +%Y-%m-%d) .* earlier$" cat /etc/doorman.installed
check "its log keeps the limits that it had" shows "never gets larger than 100 MB[.]$" doorman keep-log
check "it runs then" within 10 redirects
check "its icon appears" within 10 pgrep -x Doorman
check "the rules are still there" grep -qx "block /usr/bin/nc old.example" "$rules"
check "so is the limit" shows "1 GB a month" doorman profiles
check "so is the data use" shows "[KM]B today .* /usr/bin/curl$" doorman data
check "so is the public list" within 30 shows "^  [*] StevenBlack  .*: [0-9]{5,} entries" doorman blocklists
check "the imported list has another name" shows "^[*] Gambling [(]imported[)]: 1 entry" doorman blocklists
check "it still blocks" refute fetch --max-time 5 --resolve "casino.example:80:$address" http://casino.example
check "other sites aren't blocked" fetch --max-time 5 --resolve "www.iana.org:80:$address" http://www.iana.org

finish
