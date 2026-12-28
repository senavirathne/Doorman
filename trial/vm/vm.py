"""Windows 11 in a virtual machine: installs it, gives it tasks, pulls its cables, and restarts it."""

import base64
import json
import os
import queue
import shutil
import socket
import subprocess
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIRMWARE = Path("/usr/share/OVMF")


class Machine:
    def __init__(self, work):
        self.work = Path(work)
        self.tasks, self.results = queue.Queue(), {}
        self.has_result = threading.Condition()
        self.count = 0
        self.latest = 0.0  # when the machine has asked for a task
        self.process = None
        machine = self

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                if self.path.startswith("/file/"):
                    file = machine.work / "files" / Path(self.path).name
                    self.answer(file.read_bytes() if file.exists() else b"", 200 if file.exists() else 404)
                    return
                machine.latest = time.time()
                try:
                    self.answer(json.dumps(machine.tasks.get(timeout=20)).encode())
                except queue.Empty:
                    self.answer(b"{}")

            def do_POST(self):
                result = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                with machine.has_result:
                    machine.results[result["id"]] = result
                    machine.has_result.notify_all()
                self.answer(b"{}")

            def answer(self, body, code=200):
                self.send_response(code)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        self.server = ThreadingHTTPServer(("192.168.100.1", 8000), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def install(self):
        """Takes about twenty minutes. Afterwards, the machine waits for tasks."""
        subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", self.work / "disk.qcow2", "64G"], check=True)
        # These come with the keys of Microsoft, so that Secure Boot is on.
        shutil.copy(FIRMWARE / "OVMF_VARS_4M.ms.fd", self.work / "vars.fd")
        self.start(with_installer=True)
        for _ in range(30):  # "Press any key to boot from CD or DVD"
            self.qmp("send-key", keys=[{"type": "qcode", "data": "spc"}])
            time.sleep(0.5)
        self.wait_until_ready(50 * 60)

    def start(self, with_installer=False):
        tpm = self.work / "tpm"
        tpm.mkdir(exist_ok=True)
        chip = subprocess.Popen(["swtpm", "socket", "--tpm2", "--tpmstate", f"dir={tpm}",
                                 "--ctrl", f"type=unixio,path={tpm}/socket", "--terminate"])
        time.sleep(1)
        if chip.poll() is not None:
            raise RuntimeError("the program for the security chip has ended")
        command = [
            "qemu-system-x86_64", "-machine", "q35,smm=on,accel=kvm", "-smp", "4", "-m", "8G", "-rtc", "base=localtime",
            "-cpu", "host,hv_relaxed,hv_vapic,hv_spinlocks=0x1fff,hv_time,hv_vpindex,hv_runtime,hv_synic,hv_stimer",
            "-global", "driver=cfi.pflash01,property=secure,value=on",
            "-drive", f"if=pflash,format=raw,unit=0,readonly=on,file={FIRMWARE}/OVMF_CODE_4M.ms.fd",
            "-drive", f"if=pflash,format=raw,unit=1,file={self.work}/vars.fd",
            "-chardev", f"socket,id=tpm,path={tpm}/socket", "-tpmdev", "emulator,id=tpm0,chardev=tpm",
            "-device", "tpm-crb,tpmdev=tpm0",
            "-drive", f"file={self.work}/disk.qcow2,if=none,id=disk,cache=unsafe,discard=unmap",
            "-device", "nvme,drive=disk,serial=disk,bootindex=1",
            "-device", "qemu-xhci", "-device", "usb-tablet", "-vga", "std", "-display", "none",
            "-qmp", f"unix:{self.work}/qmp,server=on,wait=off",
        ]
        for number in range(3):
            command += ["-netdev", f"tap,id=net{number},ifname=tap{number},script=no,downscript=no",
                        "-device", f"e1000e,netdev=net{number},id=card{number},mac=52:54:00:00:00:0{number}"]
        if with_installer:
            command += ["-drive", f"file={self.work}/windows.iso,if=none,id=installer,media=cdrom,readonly=on",
                        "-device", "ide-cd,drive=installer,bootindex=0",
                        "-drive", f"file={self.work}/answers.iso,media=cdrom,readonly=on"]
        self.latest = 0.0
        self.process = subprocess.Popen(command)
        time.sleep(2)

    def wait_until_ready(self, seconds):
        start, shown = time.time(), 0
        while time.time() < start + seconds:
            if self.process.poll() is not None:
                raise RuntimeError("the virtual machine has ended")
            if self.latest > start:
                print(f"        ready after {time.time() - start:.0f} s", flush=True)
                return
            if time.time() - start > shown * 240:
                shown += 1
                self.picture(f"waiting-{int(time.time() - start)}")
            time.sleep(1)
        self.picture("not-ready")
        raise TimeoutError("Windows doesn't get ready")

    def run(self, script, seconds=300, quiet=False):
        """Runs a script of PowerShell, prints what it says, and returns that."""
        self.count += 1
        number = self.count
        self.tasks.put({"id": number, "script": script})
        with self.has_result:
            if not self.has_result.wait_for(lambda: number in self.results, timeout=seconds):
                self.picture("no-result")
                raise TimeoutError("no result")
        output = self.results[number]["output"].strip()
        if not quiet and output:
            print("\n".join(f"        {line}" for line in output.splitlines()), flush=True)
        return output

    def cable(self, number, is_connected):
        self.qmp("set_link", name=f"net{number}", up=is_connected)

    def qmp(self, command, **arguments):
        """Tells the virtual machine's program something, such as to press a key."""
        with socket.socket(socket.AF_UNIX) as connection:
            connection.connect(str(self.work / "qmp"))
            stream = connection.makefile("rw")
            stream.readline()
            for message in ({"execute": "qmp_capabilities"}, {"execute": command, "arguments": arguments}):
                stream.write(json.dumps(message) + "\n")
                stream.flush()
                while True:
                    answer = json.loads(stream.readline())
                    if "return" in answer or "error" in answer:
                        break
            if "error" in answer:
                raise RuntimeError(answer["error"])
            return answer["return"]

    def picture(self, name):
        """Puts a small picture of the screen into the log."""
        try:
            self.qmp("screendump", filename=f"{self.work}/screen.ppm")
            time.sleep(0.5)
            subprocess.run(["convert", f"{self.work}/screen.ppm", "-resize", "800x", "-colors", "32", f"{self.work}/screen.png"],
                           check=True)
            data = base64.b64encode((self.work / "screen.png").read_bytes()).decode()
            print(f"--- begin {name}.png")
            for start in range(0, len(data), 200):
                print(data[start:start + 200])
            print(f"--- end {name}.png", flush=True)
        except Exception as error:  # a picture is only a help
            print(f"        no picture: {error}", flush=True)
