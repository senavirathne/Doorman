#!/bin/bash
# Installs Doorman as a LaunchDaemon: launchd starts it with the Mac, as root, and restarts it if it
# stops. Running this again replaces the program and keeps the rules.
set -eo pipefail

[ "$(id -u)" = 0 ] || exec sudo bash "$0" "$@"

label=com.local.doorman
here="$(cd "$(dirname "$0")" && pwd)"
binary=/Library/PrivilegedHelperTools/doorman  # only root can write here, and root runs it
plist="/Library/LaunchDaemons/$label.plist"
rules=/etc/doorman.rules

launchctl bootout "system/$label" 2>/dev/null || true
while launchctl print "system/$label" >/dev/null 2>&1; do sleep 0.2; done

mkdir -p "$(dirname "$binary")" /usr/local/bin
install -o root -g wheel -m 755 "$here/doorman" "$binary"
install -o root -g wheel -m 644 "$here/$label.plist" "$plist"
[ -e "$rules" ] || install -o root -g wheel -m 644 "$here/doorman.rules" "$rules"
xattr -c "$binary" "$plist"
ln -sf "$binary" /usr/local/bin/doorman
"$binary" rules >/dev/null  # stops here if the rules have a mistake

launchctl bootstrap system "$plist"
echo "Installed. Doorman is running and will start with your Mac. It asks when an app first connects."
