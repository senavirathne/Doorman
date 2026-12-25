"""A VPN for the tests on a Mac: `vpn.py <IPv4 address of the other end>`. This Mac has the addresses 10.99.0.2 and
2001:db8:2::2 in it, and some VPNs give both ends the same one. What goes to 203.0.113.8 or 2001:db8:3::8 over TCP comes
back as if from there, so this Mac can answer. As in a real VPN, everything also leaves a second time, to the server of the
VPN. It needs root, and runs until it is stopped.

It also sends packets to 2001:db8:2::2 all the time: to port 5556 through the tunnel, and to port 5555 from another
network, as someone would who wants to get into the VPN. And whoever calls someone in the tunnel, at port 37145 over UDP,
hears the last thing that they have said, again and again."""

import fcntl
import socket
import struct
import subprocess
import sys
import threading
import time

OTHER_END = sys.argv[1]
CTLIOCGINFO = 0xC0644E03
CALL = struct.pack("!H", 37145)
# After 4 bytes for the kind of a packet, this is where it has its protocol and its two addresses, and how long they are.
PARTS = {socket.AF_INET: (13, 16, 4), socket.AF_INET6: (10, 12, 16)}


def run(*command):
    subprocess.run(command, check=True)


def open_tunnel(number):
    tunnel = socket.socket(socket.PF_SYSTEM, socket.SOCK_DGRAM, socket.SYSPROTO_CONTROL)
    name = struct.pack("I96s", 0, b"com.apple.net.utun_control")
    control = struct.unpack("I96s", fcntl.ioctl(tunnel, CTLIOCGINFO, name))[0]
    tunnel.connect((control, number + 1))
    return tunnel


def packet_to(port):
    source, target = (socket.inet_pton(socket.AF_INET6, address) for address in ["2001:db8:5::5", "2001:db8:2::2"])
    udp = lambda checksum: struct.pack("!4H", port, port, 13, checksum) + b"hello"
    total = sum(struct.unpack("!27H", source + target + struct.pack("!2I", 13, socket.IPPROTO_UDP) + udp(0) + b"\0"))
    checksum = 0xFFFF - (total % 0xFFFF)
    header = struct.pack("!2I2H", socket.AF_INET6, 6 << 28, 13, socket.IPPROTO_UDP << 8 | 64)
    return header + source + target + udp(checksum)


def talk(tunnel, other_network):
    while True:
        tunnel.send(packet_to(5556))
        other_network.send(packet_to(5555))
        for answer in list(answers.values()):
            tunnel.send(answer)
        time.sleep(0.2)


other_network = open_tunnel(43)
run("/sbin/ifconfig", "utun43", "inet6", "2001:db8:4::2", "prefixlen", "128", "up")
tunnel = open_tunnel(42)
run("/sbin/ifconfig", "utun42", "10.99.0.2", OTHER_END, "mtu", "1400", "up")
run("/sbin/ifconfig", "utun42", "inet6", "2001:db8:2::2", "prefixlen", "128")
run("/sbin/route", "-qn", "add", "-inet6", "-host", "2001:db8:3::8", "-interface", "utun42")
for address in ["192.0.2.1", "203.0.113.8"]:  # the first is where Doorman looks for the way out
    run("/sbin/route", "-qn", "add", "-host", address, "-interface", "utun42")
answers = {}  # by the addresses that this Mac calls
threading.Thread(target=talk, args=[tunnel, other_network], daemon=True).start()

outside = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
while True:
    packet = bytearray(tunnel.recv(2000))
    outside.sendto(packet, ("203.0.113.9", 51820))
    protocol, start, length = PARTS[packet[3]]
    middle, end = start + length, start + 2 * length
    source, target = packet[start:middle], packet[middle:end]
    packet[start:end] = target + source  # the checksums stay right
    if packet[protocol] == socket.IPPROTO_TCP:
        tunnel.send(packet)
    elif packet[protocol] == socket.IPPROTO_UDP and packet[end + 2 : end + 4] == CALL:
        packet[end : end + 4] = CALL + packet[end : end + 2]
        answers[bytes(target)] = bytes(packet)
