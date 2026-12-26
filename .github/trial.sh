#!/bin/bash
# Runs the package test, and watches the network of the Mac meanwhile, past Doorman.
gateway=$(route -n get default | awk '/gateway/ {print $2}')
interface=$(route -n get default | awk '/interface/ {print $2}')
exempt() { sudo perl -e '$) = 28462; exec @ARGV' "$@"; }
works() { "$@" >/dev/null 2>&1 && echo ok || echo NO; }
look_up() { dig +time=1 +tries=1 +short @"$gateway" "$1" A | grep -q '^[0-9]'; }
details() {
    echo "DETAILS $1 at $(date +%H:%M:%S)"
    sudo tcpdump -n -l -i "$interface" "port 53 or icmp or arp or host 1.1.1.1" >dump.txt 2>/dev/null & sleep 1
    look_up "www.example.com"; exempt nc -z -G 2 1.1.1.1 443; ping -c1 -t1 "$gateway"; ping -c1 -t1 1.1.1.1
    sudo pkill tcpdump; sleep 0.5; echo "- packets on $interface:"; tail -30 dump.txt | cut -c1-170
    echo "- pf:"; sudo pfctl -s info 2>/dev/null | sed -n 1,40p; sudo pfctl -s memory 2>/dev/null
    echo "- its table, by protocol and state:"; sudo pfctl -s states 2>/dev/null | awk '{print $1, $2, $NF}' | sort | uniq -c | sort -rn | head -12
    sudo pfctl -s states 2>/dev/null | grep -i " udp " | head -12
    echo "- Doorman's rules, with their counters:"; sudo pfctl -a com.apple/doorman -v -s rules 2>/dev/null | cut -c1-170
    echo "- routes:"; netstat -rn -f inet | head -16; ifconfig "$interface" | head -8; arp -an | head -5
    echo "- sockets:"; netstat -an -p tcp | awk 'NR > 2 {print $6}' | sort | uniq -c; netstat -m | head -6
    echo "- busy:"; ps -Ao pcpu=,time=,comm= -r | head -6
}
watch_network() {
    local count=0 bad=0 next=0
    while :; do
        states=$(sudo pfctl -s info 2>/dev/null | awk '/current entries/ {print $3}')
        link=$(works ping -c1 -t1 1.1.1.1); dns=$(works look_up www.iana.org); tcp=$(works exempt nc -z -G 2 1.1.1.1 443)
        echo "NET $(date +%H:%M:%S) link $link dns $dns tcp $tcp states $states cpu $(ps -Ao pcpu=,comm= -r | head -1 | awk '{print $1, $2}' | sed 's|/.*/||')"
        if [ "$link$dns$tcp" != okokok ]; then
            bad=$((bad + 1))
            # Two in a row, because a single packet can get lost.
            if ((bad >= 2 && count < 8 && SECONDS > next)); then count=$((count + 1)); next=$((SECONDS + 20)); details "number $count"; fi
        else bad=0; fi
        if [ "$link$dns$tcp" = okokok ] && [ -z "$has_good" ] && ((SECONDS > 120)); then has_good=1; details "while all is well"; fi
        sleep 1
    done
}
watch_network >net.txt 2>&1 & watcher=$!
tar -xzf Doorman-*.tar.gz
Scripts/test-package.sh Doorman Doorman.pkg >test.txt 2>&1
kill $watcher
echo "SUMMARY $(grep -c '^ok: ' test.txt) ok, $(grep -c 'FAILED: ' test.txt) failed, $(grep -c '^NET .*NO' net.txt) of $(grep -c '^NET ' net.txt) looks were bad"
grep "FAILED: " test.txt
cat net.txt
echo "=== Doorman"; grep "doorman\[" test.txt | grep -v "libsqlite\|SecKey\|SecTrust\|CoreAnalytics\|keychain" | cut -c12-220
