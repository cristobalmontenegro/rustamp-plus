#!/usr/bin/env python3
"""Cliente del dev API de RustAMP+ (TCP, una línea JSON por comando)."""
import json
import socket
import sys

HOST, PORT = "127.0.0.1", 17362


def send(cmd: dict, timeout: float = 10.0):
    with socket.create_connection((HOST, PORT), timeout=timeout) as sock:
        sock.sendall((json.dumps(cmd) + "\n").encode())
        buf = b""
        while b"\n" not in buf:
            chunk = sock.recv(4096)
            if not chunk:
                break
            buf += chunk
        if not buf:
            return None
        return json.loads(buf.split(b"\n")[0].decode())


def main():
    cmds = json.loads(sys.argv[1]) if len(sys.argv) > 1 else {"cmd": "status"}
    if isinstance(cmds, dict):
        cmds = [cmds]
    for cmd in cmds:
        result = send(cmd)
        print(f"> {json.dumps(cmd)}")
        print(json.dumps(result, indent=2, ensure_ascii=False))
        print()


if __name__ == "__main__":
    main()
