#!/bin/bash
# Tests a packaged Doorman folder on a CI Mac: installs it, answers its alerts as a user would, and
# removes it again. It needs sudo without a password and a logged-in user, and it changes the Mac's
# settings. Every check runs, even after one fails.
#
#   Scripts/test-package.sh Doorman

package="$1"
failures=0

check() {  # check <description> <command...>
    if "${@:2}"; then echo "ok: $1"; else echo "::error::FAILED: $1"; failures=$((failures + 1)); fi
}

refute() { ! "$@"; }

within_10_seconds() {
    for _ in {1..20}; do "$@" && return; sleep 0.5; done
    return 1
}

fetch() { curl --silent --show-error --max-time 40 "$1" >"$2"; }

redirects() { sudo pfctl -a com.apple/doorman -s rules 2>/dev/null | grep -q route-to; }

doorman_log() { log show --last 5m --style compact --predicate 'process == "doorman"'; }

logs() { doorman_log | grep -q "$1"; }

alert() {  # runs AppleScript on the alert, once it is on screen
    osascript <<EOS
        tell application "System Events" to tell process "UserNotificationCenter"
            repeat 100 times
                if exists window 1 then exit repeat
                delay 0.2
            end repeat
            $1
        end tell
EOS
}

# The runner's own programs, so they don't wait for an answer.
{ cat "$package/doorman.rules"; printf 'allow %s *\n' /Users /opt /private /usr/local /Library /Applications; } |
    sudo tee /etc/doorman.rules >/dev/null
xattr -w com.apple.quarantine "0081;00000000;Safari;" "$package"/*  # as a browser does
check "it installs" bash "$package/install.sh"
check "launchd starts it" within_10_seconds redirects

check "the command changes the rules" sudo doorman allow /usr/bin/curl www.iana.org
check "a page that a rule allows loads" fetch https://www.iana.org page.html
check "it is the right page" grep -q "Internet Assigned Numbers Authority" page.html
if ((failures)); then  # the runner may be offline too
    doorman_log | tail -20
    bash "$package/uninstall.sh"
    exit 1
fi

# The firewall in System Settings blocks incoming connections, and a redirected one is incoming to Doorman.
system_firewall=/usr/libexec/ApplicationFirewall/socketfilterfw
sudo $system_firewall --setglobalstate on
check "it works with the firewall in System Settings" fetch https://www.iana.org page.html
sudo $system_firewall --setblockall on
check "even when that blocks all incoming connections" fetch https://www.iana.org page.html
sudo $system_firewall --setblockall off
sudo $system_firewall --setglobalstate off

fetch https://example.com page.html & request=$!
check "an alert asks about an app without a rule" alert 'get entire contents of window 1'
screencapture -x alert.png
check "Allow can be clicked" alert 'click button "Allow" of window 1'
check "the app gets its page" wait $request
check "it is the right page" grep -q "Example Domain" page.html
check "the answer is remembered" grep -qx "allow /usr/bin/curl example.com" /etc/doorman.rules
check "it isn't asked again" fetch https://example.com page.html

fetch https://example.org page.html & request=$!
check "Block can be clicked, only for this time" alert 'click pop up button 1 of window 1
    click menu item "Only this time" of menu 1 of pop up button 1 of window 1
    click button "Block" of window 1'
check "the app gets no page" refute wait $request
check "this answer isn't remembered" refute grep -q example.org /etc/doorman.rules

# Another process, WebKit's, makes Safari's connections.
check "a rule can name Safari" sudo doorman block /Applications/Safari.app example.net
open -a Safari https://example.net
check "the rule applies to Safari" within_10_seconds logs "block .*/Safari.app/Contents/MacOS/Safari example.net:443"

echo "--- log"
doorman_log | tail -60

check "it uninstalls" bash "$package/uninstall.sh"
check "the program is gone" test ! -e /usr/local/bin/doorman
check "the redirect is gone" refute redirects
check "apps connect directly again" fetch https://example.org page.html

exit $((failures > 0))
