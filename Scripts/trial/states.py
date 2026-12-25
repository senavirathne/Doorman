#!/usr/bin/env python3
"""What cuts a connection off when Doorman stops UDP of a blocked app: states.py <doorman>. Needs root."""

import ctypes
import fcntl
import os
import re
import socket
import struct
import subprocess
import sys
import threading
import time

DOORMAN, RULES = os.path.abspath(sys.argv[1]), "/var/run/trial.rules"
FILE = "https://github.com/senavirathne/Doorman/releases/download/v0.2.0/Doorman.tar.gz"
begin = time.perf_counter()


def say(*what):
    print(f"{time.perf_counter() - begin:7.2f}", *what, flush=True)


def run(command, text=None):
    done = subprocess.run(command, shell=True, input=text, capture_output=True, text=True)
    lines = (done.stdout + done.stderr).splitlines()
    noise = ("ALTQ", "Use of -f option", "present in the main ruleset", "See /etc/pf.conf")
    return "\n".join(line for line in lines if line.strip() and not any(part in line for part in noise))


def flows():
    """The UDP that pf keeps state of, as Doorman reads it: interface, local, remote, direction."""
    device = os.open("/dev/pf", os.O_RDONLY)
    size = struct.unpack("iiQ", fcntl.ioctl(device, 0xC0104419, struct.pack("iiQ", 0, 0, 0)))[0]
    buffer = ctypes.create_string_buffer(2 * size + 1000)
    length = struct.unpack("iiQ", fcntl.ioctl(device, 0xC0104419, struct.pack("iiQ", len(buffer), 0, ctypes.addressof(buffer))))[0]
    os.close(device)
    table, found = buffer.raw[:length], []
    for start in range(0, len(table), 297):
        record = table[start:start + 297]
        if record[282] == socket.AF_INET and record[284] == 17:
            ends = [f"{socket.inet_ntoa(record[at:at + 4])}:{struct.unpack('>H', record[at + 16:at + 18])[0]}" for at in (24, 48, 72, 96)]
            found.append((record[8:24].split(b"\0")[0].decode(), record[285], *ends))
    return found


class Watch(threading.Thread):
    """Says when a state with this text comes or goes."""

    def __init__(self, text):
        super().__init__(daemon=True)
        self.text, self.last, self.goes_on = text, None, True
        self.start()

    def run(self):
        while self.goes_on:
            now = sorted(line for line in run("pfctl -s states").splitlines() if self.text in line)
            kept = [re.sub(r"\s+(ESTABLISHED|FIN|CLOS|TIME|SYN).*", "", line) for line in now]
            if kept != self.last:
                say("states with", self.text, now)
                self.last = kept
            time.sleep(0.03)


def ports():
    return [int(port) for port in re.findall(r"port (\d+)$", run("pfctl -a com.apple/doorman -s nat"), re.M)]


def rules(stopped=()):
    """As Doorman writes them."""
    tcp4, tcp6, quic4, quic6 = ports()
    stop = "".join(
        f"block return out quick on ! lo0 proto udp from any port {port} to ! <nearby>\n"
        f"block drop in quick on ! lo0 proto udp from ! <nearby> to any port {port}\n" for port in stopped)
    exempt = "user != unknown group != 28462 flags S/SA keep state"
    return f"""table <own> {{ self, 127.0.0.0/8, fe80::/10 }}
table <nearby> {{ 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, 169.254.0.0/16, 224.0.0.0/4, 255.255.255.255, fc00::/7, fe80::/10, ff00::/8 }}
rdr pass on lo0 inet proto tcp from any to ! <own> -> 127.0.0.1 port {tcp4}
rdr pass on lo0 inet6 proto tcp from any to ! <own> -> ::1 port {tcp6}
rdr pass on lo0 inet proto udp from any to ! <own> port 443 -> 127.0.0.1 port {quic4}
rdr pass on lo0 inet6 proto udp from any to ! <own> port 443 -> ::1 port {quic6}
pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto tcp all {exempt}
pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto tcp from any to ! fe80::/10 {exempt}
pass out quick on ! lo0 route-to (lo0 127.0.0.1) inet proto udp from any to any port 443 user != unknown keep state
pass out quick on ! lo0 route-to (lo0 ::1) inet6 proto udp from any to ! fe80::/10 port 443 user != unknown keep state
{stop}pass out on ! lo0 proto udp all user != unknown keep state (if-bound)
"""


def load(stopped=()):
    return run("pfctl -a com.apple/doorman -f -", rules(stopped)) or "loaded"


def nc(address, port):
    """A blocked app that sends something and waits."""
    process = subprocess.Popen(["/usr/bin/nc", "-u", address, str(port)], stdin=subprocess.PIPE)
    process.stdin.write(b"hello\n")
    process.stdin.flush()
    for _ in range(12):
        time.sleep(0.1)
        say("  flows", [flow for flow in flows() if address in "".join(flow[2:])])
    return process


def download(what, act=lambda: None):
    say("=====", what)
    seen, listeners = [], []
    for name in ("en0", "lo0"):
        listener = subprocess.Popen(["/usr/sbin/tcpdump", "-l", "-n", "-i", name, "tcp[13] & 4 != 0 and port 443"],
                                    stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
        note = lambda lines=listener.stdout, name=name: seen.extend((time.perf_counter() - begin, name, line.strip()) for line in lines)
        threading.Thread(target=note, daemon=True).start()
        listeners.append(listener)
    host = subprocess.run(["/usr/bin/curl", "-sIo", "/dev/null", "-w", "%{redirect_url}", FILE], capture_output=True, text=True).stdout
    curl = subprocess.Popen(["/usr/bin/curl", "-sS", "--limit-rate", "500k", "-o", "/dev/null", "-w", "%{size_download} bytes from %{remote_ip}, local port %{local_port}", host],
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    time.sleep(2)
    port = re.search(r":(\d+)->", run(f"lsof -nP -a -p {curl.pid} -i tcp"))
    watch = Watch(f":{port[1]} " if port else "no port")
    time.sleep(1)
    start = time.perf_counter()
    result = act()
    say("  did it in", round((time.perf_counter() - start) * 1000), "ms:", result if isinstance(result, str) else "")
    output = curl.communicate(timeout=60)[0]
    say("RESULT", what, "->", "goes on:" if curl.returncode == 0 else f"BROKEN ({curl.returncode}):", output)
    watch.goes_on = False
    if isinstance(result, subprocess.Popen):
        result.kill()
        time.sleep(1.5)
    time.sleep(0.3)
    for listener in listeners:
        listener.terminate()
    for at, name, line in sorted(seen):
        if port and f".{port[1]}" in line:
            print(f"        {at:7.2f} reset on {name}: {line[:200]}")


print(run("sw_vers -productVersion"), run("uname -m"))
print(run("ls -d /Users/runner/hostedtoolcache/node/*/*/bin/node /Users/runner/actions-runner/cached/externals/*/bin/node"))
with open(RULES, "w") as file:
    file.write("allow * *\nblock /usr/bin/nc *\n")
log = open("/tmp/trial.log", "w")
doorman = subprocess.Popen([DOORMAN, "--rules", RULES, "run"], stdout=log, stderr=log)
time.sleep(3)
print(run("pfctl -a com.apple/doorman -s nat; pfctl -a com.apple/doorman -vv -s rules"))
print(run("ifconfig en0; netstat -rn -f inet | head -20"))


def once_stopped(address, port):
    return lambda: nc(address, port)


for number in (1, 2):
    say("######## round", number)
    download("nothing")
    download("clear the states of en0", lambda: run("pfctl -i en0 -F states"))
    download("clear the states of lo0", lambda: run("pfctl -i lo0 -F states"))
    download("load the same rules", load)
    download("load rules that stop a port", lambda: load([50_000]))
    download("load the usual rules again", load)
    download("a blocked app tries a call", once_stopped("203.0.113.7", 3478))
    download("a blocked app tries UDP to port 443", once_stopped("198.51.100.9", 443))
print(run("pfctl -a com.apple/doorman -vv -s rules"))
doorman.terminate()
doorman.wait()
print(run("cat /tmp/trial.log | tail -80"))
