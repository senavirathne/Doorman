#!/bin/bash
# Stops and removes Doorman. The rules and profiles stay in /etc in case you install it again.
set -eo pipefail

[ "$(id -u)" = 0 ] || exec sudo bash "$0" "$@"

firewall=com.local.doorman
menu=com.local.doorman.menu
programs=/Library/PrivilegedHelperTools
user=$(stat -f %u /dev/console)  # whoever is logged in

stop() {  # stop <service>
    launchctl bootout "$1" 2>/dev/null || true
    while launchctl print "$1" >/dev/null 2>&1; do sleep 0.2; done
}
stop "gui/$user/$menu"
stop "system/$firewall"
pfctl -q -a com.apple/doorman -F all 2>/dev/null || true  # Doorman does this itself, unless it was killed

rm -f "/Library/LaunchDaemons/$firewall.plist" "/Library/LaunchAgents/$menu.plist" \
    "$programs"/doorman{,-menu} /usr/local/bin/doorman /var/run/doorman.sock
rm -rf /Applications/Doorman.app "$programs/Doorman Approval.app"
rm -rf /var/db/doorman  # the data use and the log
rm -f /etc/doorman.off  # if you install it again, it is on
security authorizationdb remove com.local.doorman.change 2>/dev/null || true  # only there if someone has set it
home=$(eval echo "~$(id -un "$user")")
rm -rf "$home/Library/Application Support/Doorman"  # the settings, and which lines of the log were exported
echo "Removed. Your apps connect directly again."
