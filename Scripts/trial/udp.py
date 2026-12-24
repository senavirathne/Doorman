#!/usr/bin/env python3
"""Whether pf counts UDP as it should, which program each flow belongs to, and what a VPN looks like. Needs root."""

import ctypes
import fcntl
import os
import socket
import struct
import subprocess
import threading
import time

RULE = "pass out on ! lo0 proto udp all user != unknown keep state (if-bound)\n"
libc = ctypes.CDLL(None, use_errno=True)


def run(command, text=None):
    done = subprocess.run(command, shell=True, input=text, capture_output=True, text=True)
    return (done.stdout + done.stderr).strip()


def check(what, is_so, more=""):
    print(("ok     " if is_so else "WRONG  ") + what, more, flush=True)


def states():
    """pf's table, as the kernel hands it out."""
    DIOCGETSTATES = 0xC0104419
    device = os.open("/dev/pf", os.O_RDONLY)
    size = struct.unpack("iiQ", fcntl.ioctl(device, DIOCGETSTATES, struct.pack("iiQ", 0, 0, 0)))[0]
    buffer = ctypes.create_string_buffer(2 * size + 1000)
    length = struct.unpack("iiQ", fcntl.ioctl(device, DIOCGETSTATES, struct.pack("iiQ", len(buffer), 0, ctypes.addressof(buffer))))[0]
    os.close(device)
    return buffer.raw[:length]


LENGTH = 297


def flows():
    table = states()
    if len(table) % LENGTH:
        print("the table has", len(table), "bytes")
    found = []
    for start in range(0, len(table), LENGTH):
        record = table[start:start + LENGTH]
        if record[284] != socket.IPPROTO_UDP:
            continue
        family = record[282]

        def end(offset):
            address = record[offset:offset + 16]
            port = struct.unpack(">H", record[offset + 16:offset + 18])[0]
            return (socket.inet_ntop(family, address[:4] if family == socket.AF_INET else address), port)

        first, second = struct.unpack(">QQ", record[260:276])
        packets = struct.unpack(">QQ", record[244:260])
        is_out = record[285] == 2
        found.append({
            "id": record[0:8].hex(), "interface": record[8:24].split(b"\0")[0].decode(), "is_out": is_out,
            "local": end(24), "remote": end(72), "sent": first if is_out else second, "received": second if is_out else first,
            "packets": packets, "age": struct.unpack("Q", record[228:236])[0], "expires": struct.unpack("Q", record[236:244])[0],
        })
    return found


def sockets():
    """The kernel's table of UDP sockets, as Doorman reads the one of TCP."""
    name = b"net.inet.udp.pcblist_n"
    length = ctypes.c_size_t()
    libc.sysctlbyname(name, None, ctypes.byref(length), None, 0)
    length.value *= 2
    buffer = ctypes.create_string_buffer(length.value)
    libc.sysctlbyname(name, buffer, ctypes.byref(length), None, 0)
    table, ends, found, at = buffer.raw[:length.value], None, [], 24
    while at + 8 <= len(table):
        size, kind = struct.unpack("II", table[at:at + 8])
        if size <= 24:
            break
        record = table[at:at + size]
        if kind == 0x10:
            is_v4 = record[44] & 1

            def end(port, address):
                raw = record[address + 12:address + 16] if is_v4 else record[address:address + 16]
                return (socket.inet_ntop(socket.AF_INET if is_v4 else socket.AF_INET6, raw), struct.unpack(">H", record[port:port + 2])[0])

            ends = (end(18, 64), end(16, 48), record[44])
        elif kind == 0x01 and ends:
            process, effective = struct.unpack("ii", record[68:76])
            found.append({"local": ends[0], "remote": ends[1], "version": ends[2], "process": process, "acting_for": effective})
            ends = None
        at += (size + 7) // 8 * 8
    return found


def program(process):
    path = ctypes.create_string_buffer(4096)
    return path.value.decode() if libc.proc_pidpath(process, path, 4096) > 0 else f"process {process}"


def owners(flow):
    """The sockets that can have sent it, the most exact ones first."""
    ANY = ("0.0.0.0", "::")
    fitting = [
        one for one in sockets()
        if one["local"][1] == flow["local"][1] and one["local"][0] in (*ANY, flow["local"][0])
        and (one["remote"][0] in ANY or one["remote"] == flow["remote"])
    ]
    fitting.sort(key=lambda one: (one["remote"][0] in ANY, one["local"][0] in ANY))
    return [(program(one["process"]), one["process"], one["acting_for"], one["local"], one["remote"], one["version"]) for one in fitting]


def flow_to(address, port=None):
    return [flow for flow in flows() if flow["remote"][0] == address and port in (None, flow["remote"][1])]


def interface_to(address):
    """The one that the kernel would use. This sends nothing."""
    probe = socket.socket(socket.AF_INET6 if ":" in address else socket.AF_INET, socket.SOCK_DGRAM)
    try:
        probe.connect((address, 9))
        own = probe.getsockname()[0]
    except OSError as error:
        return f"no route: {error}"
    for name in run("ifconfig -l").split():
        if own in run(f"ifconfig {name}").replace("%", " ").split():
            return name


print(run("sw_vers -productVersion"), run("uname -m"), flush=True)
print(run("pfctl -E"))
print(run("pfctl -a com.apple/doorman -f -", RULE))
print(run("pfctl -a com.apple/doorman -vv -s rules"))
print(run("pfctl -s info | head -20; pfctl -s memory; pfctl -s timeouts"))
way_out = interface_to("192.0.2.1")
print("the way out:", way_out, "and for IPv6:", interface_to("2001:db8::1"), flush=True)

print("=== known amounts")
connected = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
connected.connect(("192.0.2.1", 3478))
for _ in range(100):
    connected.send(bytes(1000))
    time.sleep(0.002)
[flow] = flow_to("192.0.2.1") or [None]
print(flow)
check("a connected socket: 100 packets of 1000 bytes, and 28 for each header", flow and flow["sent"] == 102_800 and flow["received"] == 0)
check("on the way out", flow and flow["interface"] == way_out)
mine = owners(flow)
print(mine)
check("the program is this one", mine and mine[0][1] == os.getpid() and len(mine) == 1)

for _ in range(50):
    connected.send(bytes(1000))
    time.sleep(0.002)
[later] = flow_to("192.0.2.1")
check("the same flow goes on", later["id"] == flow["id"] and later["sent"] == 154_200, later["sent"])

both = socket.socket(socket.AF_INET6, socket.SOCK_DGRAM)
both.setsockopt(socket.IPPROTO_IPV6, socket.IPV6_V6ONLY, 0)
both.bind(("::", 0))
for number in range(1, 4):
    for _ in range(10 * number):
        both.sendto(bytes(500), (f"::ffff:198.51.100.{number}", 50_000))
        time.sleep(0.002)
for number in range(1, 4):
    [flow] = flow_to(f"198.51.100.{number}") or [None]
    mine = owners(flow) if flow else []
    check(f"one socket for IPv4 and IPv6, remote end {number}", flow and flow["sent"] == 10 * number * 528 and [one[1] for one in mine] == [os.getpid()], (flow and flow["sent"], mine))

print("=== an answer from the internet")
question = b"\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01"
asking = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
asking.settimeout(5)
asking.sendto(question, ("8.8.8.8", 53))
try:
    answer, _ = asking.recvfrom(2000)
    [flow] = flow_to("8.8.8.8", 53)[-1:]
    check("both directions count", flow["sent"] == len(question) + 28 and flow["received"] == len(answer) + 28, (flow["sent"], flow["received"], len(answer)))
except OSError as error:
    print("no answer:", error)

print("=== Apple's network library")
swift = """
import Foundation
import Network
let connection = NWConnection(host: "203.0.113.5", port: 5000, using: .udp)
connection.start(queue: .global())
for _ in 0..<50 { connection.send(content: Data(count: 1000), completion: .contentProcessed { error in if let error { print(error) } }); usleep(5000) }
print("path:", connection.currentPath.map { "\\($0)" } ?? "none")
sleep(4)
"""
os.makedirs("/tmp/trial", exist_ok=True)
with open("/tmp/trial/send.swift", "w") as file:
    file.write(swift)
print(run("cd /tmp/trial && swiftc send.swift -o send 2>&1 | tail -5"))
sender = subprocess.Popen(["/tmp/trial/send"])
time.sleep(3)
[flow] = flow_to("203.0.113.5") or [None]
print(flow, owners(flow) if flow else None)
check("pf sees it", flow and flow["sent"] == 51_400, flow and flow["sent"])
check("and its program is found", flow and [one[0] for one in owners(flow)] == [os.path.realpath("/tmp/trial/send")])
sender.wait()

print("=== a tunnel, as of a VPN")
tunnel = socket.socket(socket.PF_SYSTEM, socket.SOCK_DGRAM, socket.SYSPROTO_CONTROL)
number = struct.unpack("I96s", fcntl.ioctl(tunnel, 0xC0644E03, struct.pack("I96s", 0, b"com.apple.net.utun_control")))[0]
tunnel.connect((number, 43))
print(run("ifconfig utun42 10.99.0.2 10.99.0.1 mtu 1400 up; route -n add -net 198.18.0.0/24 10.99.0.1; route -n add -host 192.0.2.1 10.99.0.1"))
outer = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)


def forward():
    while True:
        packet = tunnel.recv(2000)[4:]
        outer.sendto(bytes(32) + packet, ("203.0.113.9", 51820))


threading.Thread(target=forward, daemon=True).start()
inner = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
for _ in range(20):
    inner.sendto(bytes(1000), ("198.18.0.7", 40_000))
    time.sleep(0.01)
time.sleep(0.5)
print("the way out now:", interface_to("192.0.2.1"))
[inside] = flow_to("198.18.0.7") or [None]
[outside] = flow_to("203.0.113.9") or [None]
print(inside)
print(outside)
check("the app's data has the tunnel's interface", inside and inside["interface"] == "utun42" and inside["sent"] == 20_560)
check("the tunnel's own data has the real one", outside and outside["interface"] == way_out and outside["sent"] >= 20 * (1028 + 32 + 28))
check("the way out is the tunnel", interface_to("192.0.2.1") == "utun42")
print(run("route -n delete -host 192.0.2.1; route -n delete -net 198.18.0.0/24"))
tunnel.close()

print("=== other rules, and how long a flow stays")
print(run("pfctl -a com.apple/doorman -f -", RULE))
connected.send(bytes(1000))
[later] = flow_to("192.0.2.1", 3478)
check("a flow outlives new rules", later["sent"] == 155_228, later["sent"])
started = time.perf_counter()
for _ in range(100):
    flows()
print("reading the table takes", round((time.perf_counter() - started) * 10, 2), "ms, with", len(states()) // LENGTH, "states")

print("=== what this Mac does by itself, and a few short look-ups")
seen = {}
for second in range(75):
    if second in (3, 6, 9):
        subprocess.Popen("dig +short @1.1.1.1 example.com; sntp -t 2 time.apple.com; host example.org", shell=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    now = {flow["id"]: flow for flow in flows()}
    for number, flow in now.items():
        if number not in seen:
            found = owners(flow)
            seen[number] = (second, [(one[0], one[2] != one[1] and program(one[2])) for one in found])
            print(second, "new", flow["interface"], flow["local"], "->", flow["remote"], flow["sent"], flow["received"], "of", seen[number][1])
    for number in [number for number in seen if number not in now and seen[number]]:
        print(second, "gone", number, "seen at", seen[number][0])
        seen[number] = None
    time.sleep(1)
print(run("pfctl -s states -v | grep -A2 udp | head -20"))
print(run("pfctl -a com.apple/doorman -F all"))
