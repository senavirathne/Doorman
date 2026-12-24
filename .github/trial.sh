#!/bin/bash
# Finds out on a Mac why an app gets no answer over IPv6 through a VPN, and tries other rules of the packet filter.
# Python stands for Doorman here, at port 9001 of the loopback interface.

cat >server.py <<'PYTHON'
import socket, sys
family = socket.AF_INET6 if ":" in sys.argv[1] else socket.AF_INET
server = socket.socket(family)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind((sys.argv[1], int(sys.argv[2])))
server.listen()
while True:
    app, peer = server.accept()
    print(f"{sys.argv[3]} has a connection from {peer[0]} port {peer[1]}", flush=True)
    app.settimeout(3)
    try:
        app.recv(1000)
        app.sendall(f"HTTP/1.0 200 OK\r\n\r\npage of {sys.argv[3]}\n".encode())
    except OSError as error:
        print(sys.argv[3], error, flush=True)
    app.close()
PYTHON

sw_vers -productVersion
sudo /usr/bin/python3 tests/vpn.py 10.99.0.1 &
sleep 3
ifconfig utun42
netstat -rnf inet6 | grep -v "fe80\|ff0" | head -30
route -n get -inet6 2001:db8:2::2
sysctl -a 2>/dev/null | grep -i "checkinterface\|check_interface"
/usr/bin/python3 server.py 2001:db8:2::2 8001 "the site" &
/usr/bin/python3 server.py ::1 9001 "Doorman" &
sleep 1
echo "== without rules"
curl -sS -m 5 "http://[2001:db8:3::8]:8001"
curl -sS -m 5 "http://[2001:db8:2::2]:8001"
sudo pfctl -E 2>&1 | tail -1

try() {  # try <name> <rules>
    echo "== $1"
    echo "$2" | sudo pfctl -a com.apple/trial -f - 2>&1 | grep -v "ALTQ\|flushing\|present in\|See /etc\|^$"
    sudo pfctl -k 2001:db8:2::2 2>/dev/null
    sudo tcpdump -lnni lo0 "ip6 and tcp and (port 8001 or port 9001)" >lo0.txt 2>/dev/null &
    sudo tcpdump -lnni utun42 "ip6 and tcp and (port 8001 or port 9001)" >utun42.txt 2>/dev/null &
    sleep 2
    netstat -s -p ip6 >before.txt
    netstat -s -p tcp >before-tcp.txt
    curl -sS -m 3 "http://[2001:db8:3::8]:8001"
    netstat -s -p ip6 | diff before.txt - | grep ">"
    netstat -s -p tcp | diff before-tcp.txt - | grep ">" | head -12
    sudo pfctl -s states 2>/dev/null | grep 2001
    sleep 1
    sudo pkill tcpdump
    sleep 1
    echo "-- lo0"; head -12 lo0.txt | cut -c1-160
    echo "-- utun42"; head -12 utun42.txt | cut -c1-160
}

out='pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto tcp from any to 2001:db8:3::8 flags S/SA keep state'
try "as in Doorman now" "rdr pass on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$out"
try "reply-to, as for IPv4" "rdr on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$out
pass in quick on lo0 reply-to (lo0 ::1) inet6 proto tcp from any to ::1 port 9001 keep state"
try "with the checks of the interface off" "rdr pass on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$out"
sudo sysctl -w net.inet6.ip6.checkinterface=0 net.inet.ip.check_interface=0
try "weak checks, as in Doorman now" "rdr pass on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$out"
try "weak checks, reply-to" "rdr on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$out
pass in quick on lo0 reply-to (lo0 ::1) inet6 proto tcp from any to ::1 port 9001 keep state"
sudo pfctl -a com.apple/trial -F all 2>/dev/null
exit 0
