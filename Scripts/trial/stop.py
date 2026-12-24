#!/usr/bin/env python3
"""Whether pf can stop one app's calls and leave the others alone. Needs root."""

import ctypes
import fcntl
import os
import socket
import struct
import subprocess
import threading
import time

NEARBY = "table <nearby> { 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255, fc00::/7, fe80::/10, ff00::/8 }\n"
COUNT = "pass out on ! lo0 proto udp all user != unknown keep state (if-bound)\npass out proto tcp from any to 93.184.216.0/24 keep state\n"


def run(command, text=None):
    done = subprocess.run(command, shell=True, input=text, capture_output=True, text=True)
    return "\n".join(line for line in (done.stdout + done.stderr).splitlines() if "ALTQ" not in line and line.strip())


def check(what, is_so, more=""):
    print(("ok     " if is_so else "WRONG  ") + what, more, flush=True)


def rules(ports):
    stop = "".join(
        f"block return out quick on ! lo0 proto udp from any port {port} to ! <nearby>\n"
        f"block drop in quick on ! lo0 proto udp from ! <nearby> to any port {port}\n"
        for port in ports
    )
    return NEARBY + stop + COUNT


def load(ports):
    started = time.perf_counter()
    print(run("pfctl -a com.apple/doorman -f -", rules(ports)))
    loaded = time.perf_counter()
    print(run("pfctl -i en0 -F states"))
    print("loading took", round((loaded - started) * 1000), "ms, clearing", round((time.perf_counter() - loaded) * 1000), "ms", flush=True)


def flows():
    device = os.open("/dev/pf", os.O_RDONLY)
    size = struct.unpack("iiQ", fcntl.ioctl(device, 0xC0104419, struct.pack("iiQ", 0, 0, 0)))[0]
    buffer = ctypes.create_string_buffer(2 * size + 1000)
    length = struct.unpack("iiQ", fcntl.ioctl(device, 0xC0104419, struct.pack("iiQ", len(buffer), 0, ctypes.addressof(buffer))))[0]
    os.close(device)
    table, found = buffer.raw[:length], {}
    for start in range(0, len(table), 297):
        record = table[start:start + 297]
        if record[282] == socket.AF_INET:
            high, low, high_back, low_back = struct.unpack("IIII", record[260:276])
            found[(record[284], struct.unpack(">H", record[40:42])[0], socket.inet_ntoa(record[72:76]))] = (
                record[8:24].split(b"\0")[0].decode(), (high << 32) + low, (high_back << 32) + low_back)
    return found


class Call(threading.Thread):
    """Sends a packet every ten milliseconds, and notes what goes wrong."""

    def __init__(self, address, is_connected):
        super().__init__(daemon=True)
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.socket.bind(("", 0))
        self.address, self.is_connected, self.errors, self.sent = (address, 3478), is_connected, [], 0
        if is_connected:
            self.socket.connect(self.address)
        self.port = self.socket.getsockname()[1]
        self.start()

    def run(self):
        while True:
            try:
                self.socket.send(bytes(1000)) if self.is_connected else self.socket.sendto(bytes(1000), self.address)
                self.sent += 1
            except OSError as error:
                self.errors.append((time.perf_counter(), error.strerror))
            time.sleep(0.01)

    def state(self):
        return flows().get((17, self.port, self.address[0]))


print(run("sw_vers -productVersion"), run("uname -m"))
print(run("pfctl -E"))
load([])
print(run("pfctl -a com.apple/doorman -s rules"))
stopped, other, open_one = Call("203.0.113.7", True), Call("203.0.113.8", True), Call("203.0.113.9", False)
tcp = socket.socket()
tcp.settimeout(3)
try:
    tcp.connect(("93.184.216.34", 80))
except OSError as error:
    print("tcp:", error)
time.sleep(1.5)
print(flows())
check("all calls pass at first", stopped.state() and other.state() and open_one.state() and not stopped.errors)
tcp_before = [key for key in flows() if key[0] == 6]

before = time.perf_counter()
load([stopped.port, open_one.port])
print(run("pfctl -a com.apple/doorman -s rules"))
time.sleep(1)
print(flows())
check("the blocked app hears it", stopped.errors, stopped.errors[:1] and (round((stopped.errors[0][0] - before) * 1000), "ms", stopped.errors[0][1], len(stopped.errors)))
check("its data doesn't leave any more", stopped.state() is None)
check("nor that of a socket that isn't connected", open_one.state() is None, open_one.errors[:1])
check("another call goes on without an error", other.state() and not other.errors, (other.state(), other.errors[:1]))
check("connections stay", [key for key in flows() if key[0] == 6] == tcp_before, tcp_before)

question = b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01"
asking = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
asking.settimeout(2)
asking.bind(("", 0))


def answers():
    try:
        asking.sendto(question, ("8.8.8.8", 53))
        return len(asking.recvfrom(2000)[0]) > 0
    except OSError as error:
        return str(error) == ""


check("an answer comes at first", answers())
print(run("pfctl -a com.apple/doorman -f -", rules([]) + f"block drop in quick on ! lo0 proto udp from ! <nearby> to any port {asking.getsockname()[1]}\n"))
print(run("pfctl -i en0 -F states"))
run("sleep 0.1")
check("a state lets answers in", answers())
load([asking.getsockname()[1]])
check("a blocked port gets no answer", not answers())
gateway = run("route -n get default | awk '/gateway/ {print $2}'")
asking.sendto(question, (gateway, 53))
try:
    check("but one from the own network", len(asking.recvfrom(2000)[0]) > 0, gateway)
except OSError as error:
    print("no answer from", gateway, error)

stopped.errors.clear()
load([])
time.sleep(0.3)
stopped.errors.clear()
time.sleep(1)
check("afterwards it works again", stopped.state() and open_one.state() and not stopped.errors, (stopped.state(), stopped.errors[:1]))
print(run("pfctl -a com.apple/doorman -F all"))
