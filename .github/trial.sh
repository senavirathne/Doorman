#!/bin/bash
# How long does Finder take to show a folder on a fresh Mac, without Doorman? And what does it wait for?
folders() { perl -e 'alarm 10; exec @ARGV' osascript -e 'tell application "System Events" to get name of windows of process "Finder"' 2>&1; }
show() {  # show <folder>
    local start=$SECONDS answer
    open "$1"
    until answer=$(folders) && grep -q "$(basename "$1")" <<<"$answer"; do
        if ((SECONDS - start == 30 || SECONDS - start > 150)); then
            sudo sample Finder 2 -file sample.txt >/dev/null 2>&1
            echo "--- after $((SECONDS - start)) s, Finder is in:"
            sed -n '/Call graph/,/Total number/p' sample.txt | grep -v "^$" | head -45 | cut -c1-170
        fi
        ((SECONDS - start < 180)) || { echo "RESULT $1: nothing after $((SECONDS - start)) s, last answer: $answer"; return 1; }
        sleep 1
    done
    echo "RESULT $1: after $((SECONDS - start)) s"
}
sw_vers; uptime
if [ "$1" = off ]; then
    launchctl bootout "gui/$UID/com.apple.iconservices.iconservicesagent"
    launchctl disable "gui/$UID/com.apple.iconservices.iconservicesagent"
fi
echo "the icon service: $(pgrep -lf iconservicesagent | tr '\n' ' ')"
mkdir -p "$HOME/Trial one" "$HOME/Trial two"; touch "$HOME/Trial one/a.txt" "$HOME/Trial two/b.html"
show "$HOME/Trial one"
top -l 2 -n 8 -o cpu -stats pid,command,cpu | tail -9
show "$HOME/Trial two"
uptime
log show --last 5m --style compact --predicate 'process == "Finder" OR process CONTAINS "iconservices"' 2>/dev/null | grep -i "error\|fail\|timed out\|icon" | cut -c1-230 | tail -15
ls ~/Library/Logs/DiagnosticReports /Library/Logs/DiagnosticReports 2>/dev/null | grep -i icon
echo "the icon service: $(pgrep -lf iconservicesagent | tr '\n' ' ')"
