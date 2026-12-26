#!/bin/bash
# Watches the network of a Mac, with the first part of the package test or without Doorman, to find out why it was dead at
# times. $1: "with" or "without".
interface=$(route -n get default | awk '/interface/ {print $2}')
gateway=$(route -n get default | awk '/gateway/ {print $2}')
exempt() { sudo perl -e '$) = 28462; exec @ARGV' "$@"; }  # past Doorman's relay
works() { "$@" >/dev/null 2>&1 && echo ok || echo NO; }
look_up() { dig +time=1 +tries=1 +short @"$gateway" www.iana.org A | grep -q '^[0-9]'; }
now() { date +%H:%M:%S; }
counters() {  # the packet filter's states, and its counters that aren't zero
    sudo pfctl -s info 2>/dev/null |
        awk '/^Status/ {print $2} /current entries/ {print "states", $3} /^Counters/ {on=1; next} on && $2 > 0 && $1 != "match" {print $1, $2}' |
        tr '\n' ' '
}
look() {
    dns=$(works look_up); tcp=$(works exempt nc -z -G 2 8.8.8.8 443)
    echo "LOOK $(now) $1 dns $dns tcp $tcp | $(counters)| $(netstat -I "$interface" -b -n | awk 'NR == 2 {print "in", $5, $6, $7, "out", $8, $9, $10}')"
    [ "$dns" = ok ]  # the test takes the route to other networks away for 5 seconds, which only stops the other one
}
looks() { for _ in 1 2 3 4; do look "$1"; done; }

sudo tcpdump -i "$interface" -n -s 128 -U -w all.pcap 2>/dev/null &
echo "START $(now) $1, on since $(sysctl -n kern.boottime | sed 's/.*} //')"
if [ "$1" = with ]; then
    tar -xzf Doorman-*.tar.gz
    Scripts/test-package.sh Doorman Doorman.pkg >test.txt 2>&1 & test=$!
else
    while :; do curl -s -o /dev/null --max-time 5 https://www.iana.org; sleep 5; done &
fi

bad=0; is_dead=
while ((SECONDS < 330)) || { [ "$is_dead" ] && ((SECONDS < 1000)); }; do
    if look "      "; then
        [ "$is_dead" ] && ((bad > 0)) && echo "BACK $(now)"
        bad=0
    else
        bad=$((bad + 1))
        if ((bad == 3)); then
            is_dead=yes
            echo "DEAD $(now)"
            date -v-20S +%H:%M:%S >dead.txt
            sudo pfctl -a com.apple/doorman -v -s rules 2>/dev/null | cut -c1-170
            sudo pfctl -a com.apple/doorman -s nat 2>/dev/null | cut -c1-170
            netstat -rn -f inet | head -9; arp -an | head -4; ping -c2 -t2 "$gateway"; ping -c2 -t2 8.8.8.8
            netstat -an -p tcp | awk 'NR > 2 {print $6}' | sort | uniq -c
            sudo pfctl -d 2>&1 | tail -1; looks "pf off"
            sudo pfctl -e 2>&1 | tail -1; looks "pf on "
            sudo pfctl -d 2>&1 | tail -1; looks "pf off"
            sudo pfctl -e 2>&1 | tail -1
            sudo ifconfig "$interface" down; sleep 1; sudo ifconfig "$interface" up; sleep 3; looks "again "
            log show --last 4m --style compact --predicate 'process == "kernel" OR process == "configd"' 2>/dev/null |
                grep -i "$interface\|arp\|duplicate\|conflict\|dhcp\|link \|watchdog" | grep -vi "necp\|sandbox" | tail -40 | cut -c1-220
        fi
    fi
    sleep 1
done
[ "$test" ] && kill "$test"
sudo pkill tcpdump; sleep 1
echo "SUMMARY $1: ${is_dead:-never} dead"
[ -f test.txt ] && grep -c "^ok: " test.txt && grep "FAILED: \|^ok: it installs$\|ok: it switches to another one\|the window opens" test.txt
echo "=== packets on $interface in five seconds: all in and out, SYN out, their answers, resets in and out, questions for names, answers"
own=$(ipconfig getifaddr "$interface")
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
if [ "$is_dead" ]; then
    echo "=== the packets while it was dead"
    tcpdump -n -r all.pcap 2>/dev/null | awk -v from="$(cat dead.txt)" '$1 >= from' | head -160 | cut -c1-170
fi
