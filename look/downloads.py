"""Only for now. downloads.py <target folder> <rounds>: downloads the same half gigabyte with different versions of Doorman."""
import os, re, statistics, subprocess, sys, threading, time

FILE = "https://github.com/github/codeql-action/releases/download/codeql-bundle-v2.23.3/codeql-bundle.tar.gz"
RULES = "/var/run/doorman-look.rules"
TARGET, ROUNDS = sys.argv[1], int(sys.argv[2])
VERSIONS = {  # name: build, environment
    "without": None,
    "now": ("release", {}),
    "128K": ("release", {"LOOK_DOWN": "131072", "LOOK_UP": "131072"}),
    "256K": ("release", {"LOOK_DOWN": "262144", "LOOK_UP": "262144"}),
    "512K": ("release", {"LOOK_DOWN": "524288", "LOOK_UP": "524288"}),
    "1M": ("release", {"LOOK_DOWN": "1048576", "LOOK_UP": "1048576"}),
}

def run(*command):
    done = subprocess.run(command, capture_output=True, text=True)
    return done.stdout + done.stderr

def download(end=500_000_000):
    """Its speed in Gbit/s, and its size."""
    said = run("/usr/bin/curl", "--silent", "--show-error", "--location", "--max-time", "40", "--range", f"0-{end - 1}",
               "--output", "/dev/null", "--write-out", "%{speed_download} %{size_download}", FILE).split()
    return float(said[-2]) * 8 / 1e9, int(float(said[-1]))

def upload():
    said = run("/usr/bin/curl", "--silent", "--show-error", "--max-time", "40", "--data-binary", "@/tmp/look-data", "--output", "/dev/null",
               "--write-out", "%{speed_upload} %{size_upload}", "https://speed.cloudflare.com/__up").split()
    return float(said[-2]) * 8 / 1e9, int(float(said[-1]))

def start(version):
    build, more = version
    with open(RULES, "w") as rules:
        rules.write("allow * *\n")
    doorman = subprocess.Popen([f"{TARGET}/{build}/doorman", "--rules", RULES, "run"], stdout=subprocess.PIPE, text=True,
                               env={**os.environ, **more})
    for line in doorman.stdout:
        if line.strip() == "started":
            break
    threading.Thread(target=lambda: [None for _ in doorman.stdout], daemon=True).start()
    return doorman

def stop(doorman):
    doorman.terminate()
    doorman.wait()

def seconds(text):
    parts = [float(part) for part in text.strip().replace("-", ":").split(":")]
    return sum(part * 60 ** place for place, part in enumerate(reversed(parts)))

def work(doorman):
    """The seconds of a core that it has used itself, and in the kernel."""
    total, own = run("/bin/ps", "-o", "time=,utime=", "-p", str(doorman.pid)).split()
    return seconds(own), seconds(total) - seconds(own)

def packets():
    line = [l.split() for l in run("/usr/sbin/netstat", "-I", "lo0", "-b", "-n").splitlines() if l.startswith("lo0") and "<Link" in l][0]
    return int(line[-4]), int(line[-2])  # packets out, bytes out

class Processor(threading.Thread):
    """How busy the whole Mac is during a download."""
    def run(self):
        self.said = subprocess.run(["/usr/bin/top", "-l", "2", "-n", "0", "-s", "2"], capture_output=True, text=True).stdout
    def busy(self):
        self.join()
        found = re.findall(r"CPU usage: ([\d.]+)% user, ([\d.]+)% sys", self.said)
        return sum(map(float, found[-1]))

def measure(version):
    doorman = start(version) if version else None
    try:
        if doorman:
            download(1_000_000)  # what only the first connection needs
        before, sent = work(doorman) if doorman else (0, 0), packets()
        processor = Processor()
        processor.start()
        speed, size = download()
        after, sent_after = work(doorman) if doorman else (0, 0), packets()
        gigabytes = size / 1e9
        memory = int(run("/bin/ps", "-o", "rss=", "-p", str(doorman.pid))) / 1024 if doorman else 0
        up, sent_up = upload()
        last = work(doorman) if doorman else (0, 0)
        work_up = (sum(last) - sum(after)) / (sent_up / 1e9)
        count, bytes_ = sent_after[0] - sent[0], sent_after[1] - sent[1]
        return speed, (after[0] - before[0]) / gigabytes, (after[1] - before[1]) / gigabytes, processor.busy(), bytes_ / max(count, 1), up, work_up, memory
    finally:
        if doorman:
            stop(doorman)

def profile(name):
    """Where the time goes, in Doorman and in the kernel."""
    doorman = start(VERSIONS[name])
    try:
        loader = threading.Thread(target=download, args=(1_900_000_000,))
        loader.start()
        time.sleep(2)
        run("/usr/bin/sample", str(doorman.pid), "4", "1", "-file", "/tmp/sample.txt")
        run("/usr/sbin/spindump", str(doorman.pid), "3", "1", "-onlyTarget", "-noBinary", "-o", "/tmp/spindump.txt")
        loader.join()
    finally:
        stop(doorman)
    for file, most in (("/tmp/sample.txt", 230), ("/tmp/spindump.txt", 420)):
        print(f"--- {name}: {file}")
        try:
            print("\n".join(line[:200] for line in open(file, errors="replace").read().splitlines()[:most]))
        except OSError as error:
            print(error)

print(run("/usr/bin/sw_vers"), run("/usr/sbin/sysctl", "-n", "machdep.cpu.brand_string", "hw.ncpu", "hw.memsize"), run("/usr/bin/csrutil", "status"))
for name in ("net.inet.tcp", "net.link.loopback"):
    wanted = r"space|auto|mss|delayed|tso|chain|lro|loopback|threshold|cubic|ecn|rledbat"
    print("\n".join(l for l in run("/usr/sbin/sysctl", name).splitlines() if re.search(wanted, l)))
interface = re.search(r"interface: (\S+)", run("/sbin/route", "-n", "get", "default"))[1]
print(run("/sbin/ifconfig", "lo0"), run("/sbin/ifconfig", interface))

with open("/tmp/look-data", "wb") as data:
    data.write(os.urandom(100_000_000))
results = {name: [] for name in VERSIONS}
for turn in range(ROUNDS):
    for name, version in VERSIONS.items():
        try:
            results[name].append(measure(version))
            print("%-10s down %5.2f Gbit/s, %5.2f + %5.2f s for a GB, the Mac is %3.0f %% busy, %5.0f bytes in a packet; up %5.2f Gbit/s, %5.2f s for a GB; %4.0f MB of memory" % (name, *results[name][-1]))
        except Exception as error:
            print(name, "failed:", repr(error))
print("\nthe middle of all rounds:")
for name, found in results.items():
    if found:
        print("%-10s down %5.2f Gbit/s, %5.2f + %5.2f s for a GB, the Mac is %3.0f %% busy, %5.0f bytes in a packet; up %5.2f Gbit/s, %5.2f s for a GB; %4.0f MB of memory" % (name, *(statistics.median(v[i] for v in found) for i in range(8))))
