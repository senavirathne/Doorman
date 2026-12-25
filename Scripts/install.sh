#!/bin/bash
# Installs Doorman. launchd starts the firewall with the Mac, as root, and the icon in the menu bar when a
# user logs in. It restarts both if they stop. Running this again replaces the programs and keeps the rules.
# Doorman.pkg runs this too. "doorman uninstall" is the way back.
set -eo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
chip=x86_64 version=Intel
if [ "$(sysctl -n hw.optional.arm64 2>/dev/null)" = 1 ]; then chip=arm64 version=Apple-silicon; fi
if ! file -b "$here/doorman" | grep -qw "$chip"; then
    echo "This Doorman is for another kind of Mac. Yours needs the file Doorman-$version.tar.gz."
    exit 1
fi

[ "$(id -u)" = 0 ] || exec sudo bash "$0" "$@"

firewall=com.local.doorman
menu=com.local.doorman.menu
programs=/Library/PrivilegedHelperTools  # only root can write here
app=/Applications/Doorman.app
approval="$programs/Doorman Approval.app"
rules=/etc/doorman.rules
user=$(stat -f %u /dev/console)  # whoever is logged in

if [ -e "$app" ] && [ "$(defaults read "$app/Contents/Info" CFBundleIdentifier 2>/dev/null)" != "$menu" ]; then
    echo "There is another app at $app. Give it another name first."
    exit 1
fi

# This version can't read them. Without them, the apps would connect directly.
proxies=$(cat "$rules" /etc/doorman.profiles/*.rules 2>/dev/null | grep "^proxy " | sort -u) || true
if [ -n "$proxies" ]; then
    echo "Your rules use proxies, which only the beta version has:"
    echo "$proxies"
    echo "So nothing has changed. Take them out first, such as with: doorman proxy forget /Applications/Slack.app"
    exit 1
fi

stop() {  # stop <service>
    launchctl bootout "$1" 2>/dev/null || true
    while launchctl print "$1" >/dev/null 2>&1; do sleep 0.2; done
}
stop "system/$firewall"
stop "gui/$user/$menu"

mkdir -p "$programs" /usr/local/bin
install -o root -g wheel -m 755 "$here/doorman" "$programs/"
rm -rf "$app" "$programs/doorman-menu"  # earlier versions had the menu there
cp -R "$here/Doorman.app" "$app"
rm -rf "$approval"
cp -R "$here/Doorman Approval.app" "$approval"
chown -R root:wheel "$app" "$approval"
chmod -R go-w "$app" "$approval"  # nobody else may change what asks for the password, or what the firewall trusts
install -o root -g wheel -m 644 "$here/$firewall.plist" /Library/LaunchDaemons/
install -o root -g wheel -m 644 "$here/$menu.plist" /Library/LaunchAgents/
[ -e "$rules" ] || install -o root -g wheel -m 644 "$here/doorman.rules" "$rules"
xattr -cr "$programs/doorman" "$app" "$approval" "/Library/LaunchDaemons/$firewall.plist" "/Library/LaunchAgents/$menu.plist"
ln -sf "$programs/doorman" /usr/local/bin/doorman
"$programs/doorman" rules >/dev/null  # stops here if the rules have a mistake

# The window says since when Doorman is on this Mac. Versions before 0.7.3 haven't written it down, but they have made a
# folder for the log then.
history=/etc/doorman.installed
# They, and the third beta of 0.8, had a limit of time and one of size for the log. Both stay until someone chooses again.
if [ -d /var/db/doorman ] && [ ! -e /etc/doorman.keep-log ]; then
    case "$(tail -1 "$history" 2>/dev/null)" in "" | *" 0.8.0-beta.3") printf "30 days\n100 MB\n" >/etc/doorman.keep-log ;; esac
fi
[ -e "$history" ] || stat -f "%SB earlier" -t "%Y-%m-%d %H:%M:%S" /var/db/doorman >"$history" 2>/dev/null || true
echo "$(date "+%Y-%m-%d %H:%M:%S") $("$programs/doorman" version)" >>"$history"
chmod 644 "$history" /etc/doorman.keep-log 2>/dev/null || true

launchctl bootstrap system "/Library/LaunchDaemons/$firewall.plist"
launchctl bootstrap "gui/$user" "/Library/LaunchAgents/$menu.plist" || echo "The icon appears when you next log in."
echo "Installed. Doorman is running and will start with your Mac."
echo "The door in the menu bar shows the latest connections and your profiles."
if [ -e /etc/doorman.off ]; then echo "Doorman is still off. Choose a profile in its menu to turn it on."; fi
