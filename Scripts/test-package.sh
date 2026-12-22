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

within() {  # within <seconds> <command...>
    local end=$((SECONDS + $1))
    until "${@:2}"; do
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

icon='menu bar item 1 of last menu bar of process "doorman-menu"'

is_shown() { osascript -e "tell application \"System Events\" to exists ($1)" | grep -q true; }

click() {
    within 10 is_shown "$1" && osascript <<EOS
        tell application "System Events"
            set wanted to $1
            try
                with timeout of 2 seconds  -- the answer only comes when the menu or the dialog closes
                    click wanted
                end timeout
            on error number -1712  -- no answer yet
            end try
        end tell
EOS
}

entry() {  # entry <app> <host>: what the menu says about a connection
    echo "first menu item of menu 1 of $icon whose name contains \"$1\" and name contains \"$2\""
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
check "launchd starts it" within 10 redirects
check "the icon appears" within 10 pgrep -x doorman-menu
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

always_block="menu item \"Always block, for example.org\" of menu 1 of ($(entry curl example.org))"
click "$icon"
screencapture -x open.png  # Temporary
osascript -e 'tell application "System Events" to key code {125, 124}'  # down and right open the first submenu
sleep 1
screencapture -x menu.png
osascript -e "tell application \"System Events\" to get name of every menu item of menu 1 of $icon"
check "the menu lists the connections" is_shown "$(entry curl example.com)"
check "it says what happened" is_shown "menu item \"Blocked: /usr/bin/curl to example.org:443\" of menu 1 of ($(entry curl example.org))"
check "a rule can be chosen there" click "$always_block"
check "macOS asks for the password" within 10 pgrep -x SecurityAgent
if ! pgrep -qx SecurityAgent; then  # Temporary
    log show --last 1m --style compact --predicate 'process == "doorman-menu"' | tail -25 | cut -c1-260
    sample doorman-menu 1 2>/dev/null | sed -n '/^Call graph/,/^Total number/p' | head -70 | cut -c1-200
fi
sleep 2
screencapture -x password.png
check "nothing changes without the password" refute grep example.org "$rules"
menu_process=$(pgrep -x doorman-menu)
kill "$menu_process"  # closes the dialog
is_restarted() { pgrep -x doorman-menu | grep -qvx "$menu_process"; }
check "launchd brings the icon back" within 20 is_restarted
sudo security authorizationdb write system.privilege.admin allow  # as if someone entered the password
click "$icon"
click "$always_block"
check "the password adds the rule" within 10 grep -qx "block /usr/bin/curl example.org" "$rules"
check "it applies without an alert" is_refused https://example.org

app="$HOME/It's \"Crème\" \\.app"  # its name could trip up a shell or AppleScript
mkdir -p "$app/Contents/MacOS"
cp /usr/local/opt/curl/bin/curl "$app/Contents/MacOS/"
"$app/Contents/MacOS/curl" --silent --max-time 10 --output /dev/null https://example.net
app_entry=$(entry "It's" example.net)
click "$icon"
click "menu item \"Always block, for example.net\" of menu 1 of ($app_entry)"
check "an app can have any name" within 10 grep -Fqx "block $app example.net" "$rules"

# Temporary: a run's downloads can't be opened from where this is written.
sips -c 560 960 --cropOffset 0 960 menu.png --out menu-crop.png >/dev/null
sips -c 24 240 --cropOffset 0 1640 menu.png --out icon-crop.png >/dev/null; sips -z 192 1920 icon-crop.png >/dev/null
sips -c 360 420 --cropOffset 170 750 password.png --out password-crop.png >/dev/null
sips -c 560 960 --cropOffset 0 960 open.png --out open-crop.png >/dev/null
for image in open menu icon password; do
    sips -s format jpeg -s formatOptions 80 $image-crop.png --out $image.jpg >/dev/null
    echo "--- begin $image.jpg"; base64 <$image.jpg | fold -w 200; echo "--- end $image.jpg"
done

# Another process, WebKit's, makes Safari's connections.
check "a rule can name Safari" sudo doorman block /Applications/Safari.app example.net
open -a Safari https://example.net
check "the rule applies to Safari" within 30 logs "block .*/Safari.app/Contents/MacOS/Safari example.net:443"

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
check "it decides with the firewall in System Settings" within 10 decides
system_firewall --setblockall on
check "it decides while that blocks all incoming connections" within 10 decides
system_firewall --setblockall off
system_firewall --setglobalstate off
check "it decides after that is off again" within 10 decides

check "a newer version installs over it" bash "$package/install.sh"
check "the rules stay" grep -qx "allow /usr/bin/curl example.com" "$rules"
check "it runs again" within 10 redirects
check "so does the icon" within 10 pgrep -x doorman-menu
check "it can be turned off" sudo launchctl bootout system/com.local.doorman
check "the redirect is gone meanwhile" within 10 refute redirects
check "it can be turned on again" sudo launchctl bootstrap system /Library/LaunchDaemons/com.local.doorman.plist
check "the redirect is back" within 10 redirects

finish
