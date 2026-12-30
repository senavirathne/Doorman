"""Only for now. ping.py <doorman> <rounds>: how long answers from the internet take, with and without Doorman, in turns."""
import http.client, os, re, socket, ssl, statistics, subprocess, sys, threading, time

DOORMAN, ROUNDS = sys.argv[1], int(sys.argv[2])
RULES = "/var/run/doorman-look.rules"
LARGE = "https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.23.3/codeql-bundle.tar.gz"
WEB = "www.cloudflare.com"
CERTIFICATES = ssl.create_default_context(cafile="/etc/ssl/cert.pem")

def run(*command):
    done = subprocess.run(command, capture_output=True, text=True)
    return done.stdout + done.stderr

def start():
    with open(RULES, "w") as rules:
        rules.write("allow * *\n")
    doorman = subprocess.Popen([DOORMAN, "--rules", RULES, "run"], stdout=subprocess.PIPE, text=True)
    for line in doorman.stdout:
        if line.strip() == "started":
            break
    threading.Thread(target=lambda: [None for _ in doorman.stdout], daemon=True).start()
    return doorman

# Each returns the times of its answers in milliseconds, and how many never came.
def ping(count, host="1.1.1.1"):
    """What everyone calls ping (ICMP)."""
    said = run("/sbin/ping", "-c", str(count), "-i", "0.1", "-t", "10", host)
    times = [float(t) for t in re.findall(r"time=([\d.]+) ms", said)]
    return times, count - len(times)

def game(count, server=("stun.cloudflare.com", 3478)):
    """Small packets as in games and calls (UDP), each with an answer."""
    way = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    way.settimeout(1)
    way.connect((socket.gethostbyname(server[0]), server[1]))
    times, lost = [], 0
    for number in range(count):
        code = number.to_bytes(12, "big")
        begin = time.perf_counter()
        way.send(b"\x00\x01\x00\x00\x21\x12\xa4\x42" + code)
        try:
            while way.recv(1500)[8:20] != code:
                pass
            times.append((time.perf_counter() - begin) * 1000)
        except (socket.timeout, OSError):
            lost += 1
        time.sleep(0.04)
    way.close()
    return times, lost

def request(count):
    """Requests over a connection that is open already, as in web apps and online games over TCP."""
    web = http.client.HTTPSConnection(WEB, timeout=10, context=CERTIFICATES)
    times = []
    for number in range(count + 2):
        begin = time.perf_counter()
        web.request("GET", "/cdn-cgi/trace")
        web.getresponse().read()
        if number > 1:  # the first ones open the connection
            times.append((time.perf_counter() - begin) * 1000)
        time.sleep(0.02)
    web.close()
    return times, 0

def page(count):
    """A small page over a new connection, with all that belongs to that."""
    times = []
    for _ in range(count):
        said = run("/usr/bin/curl", "--silent", "--output", "/dev/null", "--max-time", "10", "--write-out", "%{http_code} %{time_total}", f"https://{WEB}/cdn-cgi/trace").split()
        if said[0] == "200":
            times.append(float(said[1]) * 1000)
    return times, count - len(times)

KINDS = {
    "ping": lambda: ping(20),
    "game, call": lambda: game(40),
    "request": lambda: request(40),
    "new page": lambda: page(10),
}
BUSY = {
    "ping, during a download": lambda: ping(15),
    "game, during a download": lambda: game(30),
    "request, during a download": lambda: request(30),
}

def measure(results):
    for name, kind in KINDS.items():
        times, lost = kind()
        results.setdefault(name, []).append((times, lost))
    loader = subprocess.Popen(["/usr/bin/curl", "--silent", "--location", "--max-time", "8", "--output", "/dev/null", LARGE])
    time.sleep(1.2)
    found, threads = {}, []
    for name, kind in BUSY.items():
        thread = threading.Thread(target=lambda name=name, kind=kind: found.__setitem__(name, kind()))
        thread.start()
        threads.append(thread)
    for thread in threads:
        thread.join()
    was_busy = loader.poll() is None
    loader.kill()
    loader.wait()
    for name, value in found.items():
        results.setdefault(name + ("" if was_busy else " (it had ended)"), []).append(value)

print(run("/usr/bin/sw_vers"), run("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string"), run(DOORMAN, "about")[:200])
gateway = re.search(r"gateway: (\S+)", run("/sbin/route", "-n", "get", "default"))[1]
for host in ("1.1.1.1", "8.8.8.8", gateway):
    print("ping", host if host != gateway else "to the router", run("/sbin/ping", "-c", "3", "-t", "4", host).strip().splitlines()[-2:])
without, with_ = {}, {}
for turn in range(ROUNDS):
    order = [False, True] if turn % 2 == 0 else [True, False]
    for is_on in order:
        doorman = start() if is_on else None
        time.sleep(1)
        try:
            measure(with_ if is_on else without)
        finally:
            if doorman:
                doorman.terminate()
                doorman.wait()
        time.sleep(1)

def p95(times): return sorted(times)[int(len(times) * 0.95)] if times else float("nan")
print("\n| | Without Doorman | With it | Difference | Slowest 5 % without | With | Lost |\n|---|--:|--:|--:|--:|--:|--:|")
for name in without:
    a, b = ([t for times, _ in side.get(name, []) for t in times] for side in (without, with_))
    lost = [sum(l for _, l in side.get(name, [])) for side in (without, with_)]
    if not a or not b:
        print(f"| {name} | no answers: {len(a)}, {len(b)}, lost {lost} |")
        continue
    middles = [statistics.median(y[0]) - statistics.median(x[0]) for x, y in zip(without[name], with_[name]) if x[0] and y[0]]
    print(f"| {name} | {statistics.median(a):.2f} ms | {statistics.median(b):.2f} ms | {statistics.median(b) - statistics.median(a):+.2f} ms | {p95(a):.2f} ms | {p95(b):.2f} ms | {lost[0]} and {lost[1]} of {len(a) + lost[0]} | rounds: {' '.join(f'{m:+.2f}' for m in middles)}")
