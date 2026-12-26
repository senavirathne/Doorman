#!/bin/bash
# Runs the first part of the package test and only listens to the network meanwhile. Once it is dead, this finds out whether
# the packet filter is the reason.
interface=$(route -n get default | awk '/interface/ {print $2}')
gateway=$(route -n get default | awk '/gateway/ {print $2}')
own=$(ipconfig getifaddr "$interface")
exempt() { sudo perl -e '$) = 28462; exec @ARGV' "$@"; }  # past Doorman's relay
works() { "$@" >/dev/null 2>&1 && echo ok || echo NO; }
look_up() { dig +time=1 +tries=1 +short @"$gateway" www.iana.org A | grep -q '^[0-9]'; }
now() { date +%H:%M:%S; }
look() {
    dns=$(works look_up); tcp=$(works exempt nc -z -G 2 8.8.8.8 443); ping=$(works ping -c1 -t1 8.8.8.8)
    echo "LOOK $(now) $1 dns $dns tcp $tcp ping $ping | $(sudo pfctl -s info 2>/dev/null | awk '/^Status/ {print $2} /current entries/ {print "states", $3} /^Counters/ {on=1; next} on && $2 > 0 && $1 != "match" {print $1, $2}' | tr '\n' ' ')"
}
looks() { for _ in 1 2 3 4; do look "$1"; done; }

echo "START $(now) $own"
sudo tcpdump -i "$interface" -n -e -s 128 -U -w all.pcap 2>/dev/null &
sudo tcpdump -i "$interface" -n -l 2>/dev/null | /usr/bin/python3 .github/listen.py "$own" >dead.txt &
tar -xzf Doorman-*.tar.gz
Scripts/test-package.sh Doorman Doorman.pkg >test.txt 2>&1 & test=$!
while ((SECONDS < 330)) && ! [ -s dead.txt ]; do sleep 1; done
if [ -s dead.txt ]; then
    cat dead.txt
    sleep 10
    sudo pfctl -a com.apple/doorman -s rules 2>/dev/null; netstat -rn -f inet | head -9; arp -an | head -6
    looks "       "
    sudo pfctl -d 2>&1 | tail -1; looks "pf off "
    sudo pfctl -e 2>&1 | tail -1; looks "pf on  "
    sudo pfctl -d 2>&1 | tail -1; looks "pf off "
    sudo pfctl -e 2>&1 | tail -1
    sudo arp -d "$gateway"; sleep 1; looks "new arp"; arp -an | head -4
    end=$((SECONDS + 420)); while ((SECONDS < end)); do look "       "; sleep 2; done
    log show --last 14m --style compact --predicate 'process == "kernel" OR process == "configd"' 2>/dev/null |
        grep -i "$interface\|arp\|duplicate\|conflict\|dhcp\|lease" | grep -vi "necp\|sandbox" | tail -60 | cut -c1-220
fi
kill $test
sudo pkill tcpdump; sleep 1
echo "SUMMARY $([ -s dead.txt ] && echo dead || echo never dead), $(grep -c '^ok: ' test.txt) ok"
grep "FAILED: \|^ok: it installs\|ok: it switches to another one\|the window opens" test.txt
echo "=== ARP"; tcpdump -n -e -r all.pcap arp 2>/dev/null | sed -E 's/^[0-9:.]+ //' | sort | uniq -c | sort -rn | head -12
echo "=== packets on $interface in five seconds: all in and out, SYN out, their answers, resets in and out, questions for names, answers"
tcpdump -n -r all.pcap 2>/dev/null | awk -v own="$own" '
    { split($1, t, ":"); slot = sprintf("%s:%s:%02d", t[1], t[2], int(t[3] / 5) * 5); is_out = index($3, own ".") == 1 || $3 == own
      if (!(slot in seen)) { seen[slot] = 1; order[++n] = slot }
      if (is_out) out[slot]++; else into[slot]++
      if (/Flags \[S[EW]*\]/ && is_out) syn[slot]++
      if (/Flags \[S\.[EW]*\]/ && !is_out) answer[slot]++
      if (/Flags \[R/) { if (is_out) rout[slot]++; else rin[slot]++ }
      if ($5 ~ /\.53:$/ && is_out) ask[slot]++
      if ($3 ~ /\.53$/ && !is_out) told[slot]++ }
    END { for (i = 1; i <= n; i++) { s = order[i]; printf "%s in %d out %d | syn %d answered %d | rst in %d out %d | names %d answered %d\n", s, into[s], out[s], syn[s], answer[s], rin[s], rout[s], ask[s], told[s] } }'
if [ -s dead.txt ]; then
    echo "=== the packets around that moment"
    dead=$(awk '{print $2}' dead.txt | cut -d: -f1,2)
    from=$(date -j -v-40S -f %H:%M "$dead" +%H:%M:%S)
    tcpdump -n -e -r all.pcap 2>/dev/null | awk -v from="$from" '$1 >= from' | head -260 | cut -c1-210
fi
