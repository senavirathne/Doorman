#!/bin/bash
# trial.sh stay|go: whether WebKit may keep the letters of sites, as it could before, or not. Runs the test of the package
# until a site has its icon again after it was blocked. Then it shows which icons the firewall has, and what the menu
# shows when it opens once more.
echo "The letters $1."
sw_vers -productVersion
if [ "$(sw_vers -productVersion | cut -d. -f1)" = 26 ]; then  # as in mac.yml
    launchctl bootout "gui/$UID/com.apple.iconservices.iconservicesagent"
    launchctl disable "gui/$UID/com.apple.iconservices.iconservicesagent"
fi
if [ "$1" = stay ]; then
    sed -i '' 's/if is_icon {/if is_icon || true {/' src/bin/doorman-menu/window.rs
    grep -q 'if is_icon || true {' src/bin/doorman-menu/window.rs || exit 1
fi
target=x86_64-apple-darwin
export MACOSX_DEPLOYMENT_TARGET=13.0
{ cargo build --release --target $target && Scripts/package.sh Doorman $target; } >build.log 2>&1 || { tail -40 build.log; exit 1; }
Scripts/installer.sh Doorman Doorman.pkg || exit 1

last='^check "a site has its icon once'
grep -q "$last" Scripts/test-package.sh || exit 1
{
    # Two checks at its beginning need the files for both kinds of Mac, and it would end after them.
    sed "/$last/q; /^if ((failures)); then finish; fi/d" Scripts/test-package.sh
    cat <<'END_OF_PART'
icons() { sudo ls -l /var/db/doorman/icons; }
echo "== the firewall's icons"; icons
echo "== asked directly, the firewall answers with $(echo "icon rust-lang.org" | nc -U /var/run/doorman.sock | wc -c) bytes"; icons
click_door; sleep 1; open_menu
within 10 menu "Connections of curl" click
sleep 3
screencapture -x reopened.png
print_menu paused typed reopened
sudo test -s /var/db/doorman/icons/rust-lang.org && echo "== now the firewall has the icon"
END_OF_PART
} >part.sh
bash part.sh Doorman Doorman.pkg
