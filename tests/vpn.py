"""A VPN for the tests on a Mac: `vpn.py <IPv4 address of the other end>`. This Mac has the addresses 10.99.0.2 and
2001:db8:2::2 in it, and some VPNs give both ends the same one. What goes to 203.0.113.8 or 2001:db8:3::8 over TCP comes
back as if from there, so this Mac can answer. As in a real VPN, everything also leaves a second time, to the server of the
VPN. It needs root, and runs until it is stopped."""

import fcntl
import socket
import struct
import subprocess
import sys

OTHER_END = sys.argv[1]
INTERFACE = "utun42"
CTLIOCGINFO = 0xC0644E03
# After 4 bytes for the kind of a packet, this is where it has its protocol and its two addresses, and how long they are.
PARTS = {socket.AF_INET: (13, 16, 4), socket.AF_INET6: (10, 12, 16)}

tunnel = socket.socket(socket.PF_SYSTEM, socket.SOCK_DGRAM, socket.SYSPROTO_CONTROL)
name = struct.pack("I96s", 0, b"com.apple.net.utun_control")
number = struct.unpack("I96s", fcntl.ioctl(tunnel, CTLIOCGINFO, name))[0]
tunnel.connect((number, 43))  # one more than the number of the interface
subprocess.run(["/sbin/ifconfig", INTERFACE, "10.99.0.2", OTHER_END, "mtu", "1400", "up"], check=True)
for address in ["192.0.2.1", "203.0.113.8"]:  # the first is where Doorman looks for the way out
    subprocess.run(["/sbin/route", "-qn", "add", "-host", address, "-interface", INTERFACE], check=True)
subprocess.run(["/sbin/ifconfig", INTERFACE, "inet6", "2001:db8:2::2", "prefixlen", "128"], check=True)
subprocess.run(["/sbin/route", "-qn", "add", "-inet6", "-host", "2001:db8:3::8", "-interface", INTERFACE], check=True)

outside = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
while True:
    packet = bytearray(tunnel.recv(2000))
    outside.sendto(packet, ("203.0.113.9", 51820))
    protocol, start, length = PARTS[packet[3]]
    if packet[protocol] == socket.IPPROTO_TCP:
        middle, end = start + length, start + 2 * length
        packet[start:end] = packet[middle:end] + packet[start:middle]  # the checksums stay right
        tunnel.send(packet)
