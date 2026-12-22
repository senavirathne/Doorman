#!/bin/bash
# Tests a packaged Doorman folder on a CI Mac: installs it, answers its alerts as a user would, and
# removes it again. It needs sudo without a password and a logged-in user, and it changes the Mac's
# settings. Every check runs, even after one fails.
#
#   Scripts/test-package.sh Doorman

package="$1"
failures=0

check() {  # check <description> <command...>
    if "${@:2}"; then echo "ok: $1"; return; fi
    echo "::error::FAILED: $1"
    failures=$((failures + 1))
    show_state
}

show_state() {
    show_filter
    tail -3 doorman.log | cut -c1-200
    osascript -l JavaScript <<'EOS'  # the windows on screen, and whose they are
        ObjC.import("CoreGraphics")
        const windows = $.CGWindowListCopyWindowInfo($.kCGWindowListOptionOnScreenOnly, $.kCGNullWindowID)
        ObjC.deepUnwrap(ObjC.castRefToObject(windows))
            .map(window => `${window.kCGWindowOwnerName} ${window.kCGWindowOwnerPID} ${JSON.stringify(window.kCGWindowBounds)}`)
            .join("\n")
EOS
    ps -axo user,pid,command | grep "[U]serNotificationCenter"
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

fetch() { curl --silent --show-error --max-time 40 --output page.html "$@"; }

redirects() { sudo pfctl -a com.apple/doorman -s rules 2>/dev/null | grep -q route-to; }

logs() { grep -q "$1" doorman.log; }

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

finish() {
    sleep 1
    kill $log_stream
    echo "--- log"
    cut -c1-200 doorman.log

    check "it uninstalls" bash "$package/uninstall.sh"
    check "the program is gone" test ! -e /usr/local/bin/doorman
    check "the redirect is gone" refute redirects
    check "apps connect directly again" fetch https://example.org
    exit $((failures > 0))
}

# The runner's own programs, so they don't wait for an answer.
{ cat "$package/doorman.rules"; printf 'allow %s *\n' /Users /opt /private /usr/local /Library /Applications; } |
    sudo tee /etc/doorman.rules >/dev/null
xattr -w com.apple.quarantine "0081;00000000;Safari;" "$package"/*  # as a browser does
check "it installs" bash "$package/install.sh"
check "launchd starts it" within_10_seconds redirects
log stream --style compact --process doorman >doorman.log & log_stream=$!

check "the command changes the rules" sudo doorman allow /usr/bin/curl www.iana.org
check "a page that a rule allows loads" fetch https://www.iana.org
check "it is the right page" grep -q "Internet Assigned Numbers Authority" page.html
if ((failures)); then finish; fi  # the runner may be offline too

fetch https://example.com & request=$!
check "an alert asks about an app without a rule" alert 'get entire contents of window 1'
screencapture -x alert.png
check "Allow can be clicked" alert 'click button "Allow" of window 1'
check "the app gets its page" wait $request
check "it is the right page" grep -q "Example Domain" page.html
check "the answer is remembered" grep -qx "allow /usr/bin/curl example.com" /etc/doorman.rules
check "it isn't asked again" fetch https://example.com

fetch https://example.org & request=$!
check "Block can be clicked, only for this time" alert 'click pop up button 1 of window 1
    click menu item "Only this time" of menu 1 of pop up button 1 of window 1
    click button "Block" of window 1'
check "the app gets no page" refute wait $request
check "this answer isn't remembered" refute grep -q example.org /etc/doorman.rules

# Another process, WebKit's, makes Safari's connections.
check "a rule can name Safari" sudo doorman block /Applications/Safari.app example.net
open -a Safari https://example.net
check "the rule applies to Safari" within_10_seconds logs "block .*/Safari.app/Contents/MacOS/Safari example.net:443"

# The firewall in System Settings blocks incoming connections, and a redirected one is incoming to Doorman.
# It can block the replies to name lookups too, so curl gets the address.
address=$(curl --silent --output /dev/null --write-out '%{remote_ip}' http://www.iana.org)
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

finish
