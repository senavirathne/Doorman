"""Proxies for the tests on a Mac or on Windows: `proxies.py <folder>`. One speaks HTTP over TLS, for me:secret at localhost:18443. It
writes what it is asked for into the file `asked`. The certificates come from an authority of its own, `ca.pem`."""

import os
import socket
import ssl
import subprocess
import sys
import threading

CONFIG = """
[req]
distinguished_name = name
[name]
[authority]
basicConstraints = critical, CA:TRUE
keyUsage = critical, keyCertSign
subjectKeyIdentifier = hash
[server]
basicConstraints = critical, CA:FALSE
extendedKeyUsage = serverAuth
subjectAltName = DNS:localhost
"""


OPENSSL = "/usr/bin/openssl" if os.path.exists("/usr/bin/openssl") else "openssl"


def openssl(*arguments):
    subprocess.run([OPENSSL, *arguments], check=True, stderr=subprocess.DEVNULL)


def make_certificates():
    with open("openssl.cnf", "w") as file:
        file.write(CONFIG)
    new = ["-config", "openssl.cnf", "-newkey", "rsa:2048", "-nodes", "-sha256"]
    authority = ["-x509", "-days", "30", "-extensions", "authority", "-subj", "/CN=Doorman Test CA"]
    openssl("req", *new, *authority, "-keyout", "ca.key", "-out", "ca.pem")
    openssl("req", *new, "-subj", "/CN=localhost", "-keyout", "server.key", "-out", "server.csr")
    signed = ["-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-days", "30", "-sha256"]
    openssl("x509", "-req", "-in", "server.csr", *signed, "-extfile", "openssl.cnf", "-extensions", "server", "-out", "server.pem")


def carry(source, target):
    try:
        while data := source.recv(16384):
            target.sendall(data)
        target.shutdown(socket.SHUT_WR)
    except OSError:
        pass


def serve(client):
    with client:
        header = b""
        while b"\r\n\r\n" not in header:
            data = client.recv(1)
            if not data:
                return
            header += data
        target = header.split(b" ")[1].decode()
        if b"\r\nProxy-Authorization: Basic bWU6c2VjcmV0\r\n" not in header:
            return client.sendall(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
        with open("asked", "a") as file:
            file.write(target + "\n")
        host, port = target.rsplit(":", 1)
        with socket.create_connection((host, int(port)), timeout=20) as server:
            client.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
            back = threading.Thread(target=carry, args=[server, client])
            back.start()
            carry(client, server)
            back.join()


os.chdir(sys.argv[1])
make_certificates()
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("server.pem", "server.key")
listener = socket.create_server(("127.0.0.1", 18443))
print("ready", flush=True)
while True:
    connection, _ = listener.accept()

    def answer(connection=connection):
        try:
            serve(context.wrap_socket(connection, server_side=True))
        except OSError as error:
            print(error, flush=True)

    threading.Thread(target=answer, daemon=True).start()
