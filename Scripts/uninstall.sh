#!/bin/bash
# Stops and removes Doorman. The rules stay in /etc/doorman.rules in case you install it again.
set -eo pipefail

[ "$(id -u)" = 0 ] || exec sudo bash "$0" "$@"

label=com.local.doorman
launchctl bootout "system/$label" 2>/dev/null || true
while launchctl print "system/$label" >/dev/null 2>&1; do sleep 0.2; done
pfctl -q -a com.apple/doorman -F all 2>/dev/null || true  # Doorman does this itself, unless it was killed

rm -f "/Library/LaunchDaemons/$label.plist" /Library/PrivilegedHelperTools/doorman /usr/local/bin/doorman
echo "Removed. Your apps connect directly again."
