#!/bin/bash
# Tests a packaged Doorman folder on a CI Mac: installs it, answers its alerts as a user would, and
# removes it again. It needs sudo without a password and a logged-in user, and it changes the Mac's
# settings. Every check runs, even after one fails.
#
#   Scripts/test-package.sh Doorman

package="$1"
rules=/etc/doorman.rules
failures=0

check() {  # check <description> <command...>
    if "${@:2}"; then echo "ok: $1"; return; fi
    echo "::error::FAILED: $1"
    failures=$((failures + 1))
    show_filter
    tail -3 doorman.log | cut -c1-200
}

show_filter() {
    { sudo pfctl -s info | head -1; sudo pfctl -s nat; sudo pfctl -s rules; } 2>/dev/null
    echo "Doorman has $({ sudo pfctl -a com.apple/doorman -s nat; sudo pfctl -a com.apple/doorman -s rules; } 2>/dev/null | wc -l) rules"
}

refute() { ! "$@"; }

within_10_seconds() {
    local end=$((SECONDS + 10))
    until "$@"; do
        ((SECONDS < end)) || return 1
        sleep 0.5
    done
}

# Apple's curl. The runner's PATH finds Homebrew's first, and a rule below allows that one everything.
fetch() { /usr/bin/curl --silent --show-error --max-time 40 --output page.html "$@"; }

is_refused() {  # whether an app hears at once that it's blocked, instead of waiting for an alert
    local result=0
    fetch --max-time 10 "$1" || result=$?
    ((result != 0 && result != 28))  # 28: it gave up waiting
}

redirects() { sudo pfctl -a com.apple/doorman -s rules 2>/dev/null | grep -q route-to; }

logs() { grep -q "$1" doorman.log; }

identifies_every_app() {
    local process
    for process in $(sed -nE "s/.*can't tell.*process ([0-9]+).*/\1/p" doorman.log | sort -u); do
        ps -o pid,ppid,user,lstart,command -p "$process"
    done
    refute logs "can't tell"
}

alert() {  # runs AppleScript on the alert, once it is on screen
    perl -e 'alarm 20; exec @ARGV' osascript <<EOS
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

click_icon() {  # without waiting for an answer, because that would only come when the menu closes
    osascript -e 'ignoring application responses
        tell application "System Events" to click menu bar item 1 of last menu bar of process "doorman-menu"
    end ignoring'
}

menu() {  # runs AppleScript on the menu, once it is open
    perl -e 'alarm 20; exec @ARGV' osascript <<EOS
        tell application "System Events"
            tell last menu bar of process "doorman-menu"
                repeat until exists menu 1 of menu bar item 1
                    delay 0.2
                end repeat
                tell menu 1 of menu bar item 1
                    $1
                end tell
            end tell
        end tell
EOS
}

finish() {
    sleep 1
    kill $log_stream
    echo "--- log"
    cut -c1-300 doorman.log

    check "it identified every app" identifies_every_app
    check "it uninstalls" bash "$package/uninstall.sh"
    check "the program is gone" test ! -e /usr/local/bin/doorman
    check "the icon is gone" refute pgrep -x doorman-menu
    check "the rules stay" test -e "$rules"
    check "the redirect is gone" refute redirects
    check "apps connect directly again" fetch https://example.org
    exit $((failures > 0))
}

# The runner's own programs, so they don't wait for an answer.
{ cat "$package/doorman.rules"; printf 'allow %s *\n' /Users /opt /private /usr/local /Library /Applications; } |
    sudo tee "$rules" >/dev/null
xattr -w com.apple.quarantine "0081;00000000;Safari;" "$package"/*  # as a browser does
check "it installs" bash "$package/install.sh"
check "launchd starts it" within_10_seconds redirects
check "the icon appears" within_10_seconds pgrep -x doorman-menu
log stream --style compact --predicate 'process == "doorman"' >doorman.log & log_stream=$!

check "the command changes the rules" sudo doorman allow /usr/bin/curl www.iana.org
check "a page that a rule allows loads" fetch https://www.iana.org
check "it is the right page" grep -q "Internet Assigned Numbers Authority" page.html
if ((failures)); then finish; fi  # the runner may be offline too

fetch https://example.com & request=$!
check "an alert from Doorman asks about an app without a rule" \
    alert 'get name of first static text of window 1 whose name starts with "Doorman: "'
screencapture -x alert.png
check "Allow can be clicked" alert 'click button "Allow" of window 1'
check "the app gets its page" wait $request
check "it is the right page" grep -q "Example Domain" page.html
check "the answer is remembered" grep -qx "allow /usr/bin/curl example.com" "$rules"
check "it isn't asked again" fetch https://example.com

fetch https://example.org & request=$!
check "Block can be clicked, only for this time" alert 'click pop up button 1 of window 1
    click menu item "Only this time" of menu 1 of pop up button 1 of window 1
    repeat until value of pop up button 1 of window 1 is "Only this time"
        delay 0.1
    end repeat
    click button "Block" of window 1'
check "the app gets no page" refute wait $request
check "this answer isn't remembered" refute grep example.org "$rules"

blocked='first menu item whose name contains "curl" and name contains "example.org"'
click_icon
check "the menu lists the connections" menu "log (get name of every menu item)
    get first menu item whose name contains \"curl\" and name contains \"example.com\"
    click ($blocked)"
check "it says what happened" menu "get menu item \"Blocked: /usr/bin/curl to example.org:443\" of menu 1 of ($blocked)"
screencapture -x menu.png
check "a rule can be chosen there" menu "click menu item \"Always block, for example.org\" of menu 1 of ($blocked)"
sleep 3
screencapture -x password.png
check "nothing changes without the password" refute grep example.org "$rules"
pkill -f "Doorman will add this rule"  # closes the dialog
sudo security authorizationdb write system.privilege.admin allow  # as if someone entered the password
click_icon
menu "click menu item \"Always block, for example.org\" of menu 1 of ($blocked)"
check "the password adds the rule" within_10_seconds grep -qx "block /usr/bin/curl example.org" "$rules"
check "it applies without an alert" is_refused https://example.org

# Temporary: a run's downloads can't be opened from where this is written.
for image in menu password; do
    sips -s format jpeg -s formatOptions 55 -Z 1500 $image.png --out $image.jpg >/dev/null
    echo "--- begin $image.jpg"; base64 <$image.jpg | fold -w 200; echo "--- end $image.jpg"
done

# Another process, WebKit's, makes Safari's connections.
check "a rule can name Safari" sudo doorman block /Applications/Safari.app example.net
open -a Safari https://example.net
check "the rule applies to Safari" within_10_seconds logs "block .*/Safari.app/Contents/MacOS/Safari example.net:443"

# The firewall in System Settings blocks incoming connections, and a redirected one is incoming to Doorman.
# It can block the replies to name lookups too, so curl gets the address.
address=$(/usr/bin/curl --silent --output /dev/null --write-out '%{remote_ip}' http://www.iana.org)
sudo doorman block /usr/bin/curl blocked.test
decides() {  # whether an allowed page loads and a blocked one doesn't
    fetch --max-time 5 --resolve "www.iana.org:80:$address" http://www.iana.org &&
        refute fetch --max-time 5 --resolve "blocked.test:80:$address" http://blocked.test
}
system_firewall() { sudo /usr/libexec/ApplicationFirewall/socketfilterfw "$@"; show_filter; }
check "it decides" decides
system_firewall --setglobalstate on
check "it decides with the firewall in System Settings" within_10_seconds decides
system_firewall --setblockall on
check "it decides while that blocks all incoming connections" within_10_seconds decides
system_firewall --setblockall off
system_firewall --setglobalstate off
check "it decides after that is off again" within_10_seconds decides

check "a newer version installs over it" bash "$package/install.sh"
check "the rules stay" grep -qx "allow /usr/bin/curl example.com" "$rules"
check "it runs again" within_10_seconds redirects
check "so does the icon" within_10_seconds pgrep -x doorman-menu
check "it can be turned off" sudo launchctl bootout system/com.local.doorman
check "the redirect is gone meanwhile" within_10_seconds refute redirects
check "it can be turned on again" sudo launchctl bootstrap system /Library/LaunchDaemons/com.local.doorman.plist
check "the redirect is back" within_10_seconds redirects

finish
