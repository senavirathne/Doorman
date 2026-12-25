#!/bin/bash
# Runs the test of the package until a site has its icon again after it was blocked. Then it shows which icons the
# firewall has, and what the menu shows when it opens once more.
sw_vers -productVersion
if [ "$(sw_vers -productVersion | cut -d. -f1)" = 26 ]; then  # as in mac.yml
    launchctl bootout "gui/$UID/com.apple.iconservices.iconservicesagent"
    launchctl disable "gui/$UID/com.apple.iconservices.iconservicesagent"
fi
target=x86_64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=13.0
{ cargo build --release --target $target && Scripts/package.sh Doorman $target; } >build.log 2>&1 || { tail -40 build.log; exit 1; }
Scripts/installer.sh Doorman Doorman.pkg || exit 1

last='^check "a site has its icon once'
grep -q "$last" Scripts/test-package.sh || exit 1
{
    sed "/$last/q" Scripts/test-package.sh
    cat <<'END_OF_PART'
icons() { sudo ls -l /var/db/doorman/icons; }
echo "== the firewall's icons"; icons
echo "== asked directly, the firewall answers with $(echo "icon rust-lang.org" | nc -U /var/run/doorman.sock | wc -c) bytes"; icons
click_door; sleep 1; open_menu
within 10 menu "Connections of curl" click
sleep 3
screencapture -x reopened.png
print_menu paused typed reopened
exit $((failures > 0))
END_OF_PART
} >part.sh
bash part.sh Doorman Doorman.pkg
