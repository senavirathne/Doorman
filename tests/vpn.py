"""A VPN for the tests on a Mac: `vpn.py <address of the other end>`. This Mac has the address 10.99.0.2 in it, and some
VPNs give both ends the same one. What goes to 203.0.113.8 over TCP comes back as if from there, so this Mac can answer.
As in a real VPN, everything also leaves a second time, to the server of the VPN. It needs root, and runs until it is
stopped."""

import fcntl
import socket
import struct
import subprocess
import sys

OTHER_END = sys.argv[1]
INTERFACE = "utun42"
CTLIOCGINFO = 0xC0644E03

tunnel = socket.socket(socket.PF_SYSTEM, socket.SOCK_DGRAM, socket.SYSPROTO_CONTROL)
name = struct.pack("I96s", 0, b"com.apple.net.utun_control")
number = struct.unpack("I96s", fcntl.ioctl(tunnel, CTLIOCGINFO, name))[0]
tunnel.connect((number, 43))  # one more than the number of the interface
subprocess.run(["/sbin/ifconfig", INTERFACE, "10.99.0.2", OTHER_END, "mtu", "1400", "up"], check=True)
for address in ["192.0.2.1", "203.0.113.8"]:  # the first is where Doorman looks for the way out
    subprocess.run(["/sbin/route", "-qn", "add", "-host", address, "-interface", INTERFACE], check=True)

outside = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
while True:
    packet = bytearray(tunnel.recv(2000))  # 4 bytes say its kind. The protocol is at 13, and the addresses are at 16 and 20.
    outside.sendto(packet, ("203.0.113.9", 51820))
    if packet[3] == socket.AF_INET and packet[13] == socket.IPPROTO_TCP:
        packet[16:24] = packet[20:24] + packet[16:20]  # the checksums stay right
        tunnel.send(packet)
