#!/bin/bash
# place.sh <cable> <number>: what is behind a cable of the virtual machine, as at home or at work: the network 10.<number>.0.0/24
# with a router that gives out addresses and knows names. Everything that ends with .test is the same server. For all others, it
# says at once that there is no such name. If it refused the question, Windows would ask again and again, for 11 seconds.
set -euo pipefail
cable=tap$1; number=$2; pid=/run/router-$1.pid
if [ -s "$pid" ]; then sudo kill "$(cat "$pid")"; sleep 0.5; fi
sudo ip address flush dev "$cable" scope global
sudo sysctl -q "net.ipv6.conf.$cable.accept_dad=0" # else the router's own address isn't ready when dnsmasq starts
sudo ip link set "$cable" down; sudo ip link set "$cable" up
sudo ip address add "10.$number.0.1/24" dev "$cable"; sudo ip address add "fd0$number::1/64" dev "$cable" nodad
sudo dnsmasq --pid-file="$pid" --dhcp-leasefile="/run/router-$1.leases" --dhcp-authoritative --no-resolv --no-hosts \
    --bind-interfaces --interface="$cable" --except-interface=lo --enable-ra \
    --dhcp-range="10.$number.0.50,10.$number.0.99,12h" --dhcp-range="::,constructor:$cable,ra-only" \
    --dhcp-option="option:dns-server,10.$number.0.1" \
    --address=/test/203.0.113.10 --address=/test/2001:db8::10 --address=/vpn.test/203.0.113.11 \
    --address=/www.msftconnecttest.com/203.0.113.10 --address=/dns.msftncsi.com/131.107.255.255 \
    --address=/#/
