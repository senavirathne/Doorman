#!/bin/bash
# Finds out on a Mac how fast apps take IPv4 when the packet filter turns IPv6 down in a tunnel.
# Python stands for Doorman here, at port 9001 of the loopback interface.

cat >server.py <<'END_OF_SERVER'
import socket, sys
family = socket.AF_INET6 if ":" in sys.argv[1] else socket.AF_INET
server = socket.socket(family)
server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
server.bind((sys.argv[1], int(sys.argv[2])))
server.listen()
while True:
    app, peer = server.accept()
    app.settimeout(3)
    try:
        app.recv(1000)
        app.sendall(f"HTTP/1.0 200 OK\r\n\r\npage of {sys.argv[3]}\n".encode())
    except OSError as error:
        print(sys.argv[3], error, flush=True)
    app.close()
END_OF_SERVER

cat >app.py <<'END_OF_APP'
import socket, time
start = time.time()
try:
    app = socket.create_connection(("two.example.com", 8001), timeout=5)
    print("python is connected to", app.getpeername()[0], "after", round(time.time() - start, 3), "s")
except OSError as error:
    print("python:", error, "after", round(time.time() - start, 3), "s")
call = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
try:
    call.connect(("2001:db8:3::8", 443))
    print("QUIC:", call.send(b"hello"), "bytes sent")
except OSError as error:
    print("QUIC:", error)
END_OF_APP

sw_vers -productVersion
sudo /usr/bin/python3 tests/vpn.py 10.99.0.1 &
sleep 3
/usr/bin/python3 server.py 127.0.0.1 9001 "Doorman, over IPv4" &
/usr/bin/python3 server.py ::1 9001 "Doorman, over IPv6" &
/usr/bin/python3 server.py 10.99.0.2 8001 "the site, over IPv4" &
/usr/bin/python3 server.py 2001:db8:2::2 8001 "the site, over IPv6" &
printf '2001:db8:3::8 two.example.com\n203.0.113.8 two.example.com\n' | sudo tee -a /etc/hosts >/dev/null
sleep 1
sudo pfctl -E 2>&1 | tail -1

load() { echo "$1" | sudo pfctl -a com.apple/trial -f - 2>&1 | grep -v "ALTQ\|flushing\|present in\|See /etc\|^$"; }
both() {
    echo "-- only IPv6"
    curl -sS -m 5 -w "%{time_total} s\n" "http://[2001:db8:3::8]:8001"
    echo "-- IPv6 and IPv4"
    curl -sS -m 5 -w "%{time_total} s\n" "http://two.example.com:8001"
    /usr/bin/python3 app.py
    nscurl "http://two.example.com:8001" 2>&1 | head -5
}

ipv4='rdr on lo0 inet proto tcp from 10.99.0.2 to 203.0.113.8 -> 127.0.0.1 port 9001'
ipv4_filter='pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto tcp from any to 203.0.113.8 flags S/SA keep state
pass in quick on lo0 reply-to (lo0 127.0.0.1) inet proto tcp from 10.99.0.2 to 127.0.0.1 keep state'
ipv6_filter='pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto tcp from any to 2001:db8:3::8 flags S/SA keep state'

echo "== without rules"
both
echo "== IPv6 is lost, as in Doorman now"
load "$ipv4
rdr pass on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$ipv4_filter
$ipv6_filter"
both
for word in drop return; do
    echo "== IPv6 is turned down with $word"
    load "$ipv4
$ipv4_filter
block $word out quick on ! lo0 inet6 proto tcp from 2001:db8:2::2 to ! fe80::/10 flags S/SA
block $word out quick on ! lo0 inet6 proto udp from 2001:db8:2::2 to ! fe80::/10 port 443"
    both
done
echo "== IPv6 with reply-to, while macOS doesn't check the interface"
sudo sysctl -w net.inet6.ip6.check_interface=0
load "$ipv4
rdr on lo0 inet6 proto tcp from any to 2001:db8:3::8 -> ::1 port 9001
$ipv4_filter
$ipv6_filter
pass in quick on lo0 reply-to (lo0 ::1) inet6 proto tcp from any to ::1 port 9001 keep state"
both
sudo sysctl -w net.inet6.ip6.check_interface=1
sudo pfctl -a com.apple/trial -F all 2>/dev/null
exit 0
