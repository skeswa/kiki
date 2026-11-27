#!/usr/bin/env python3
"""Probe what a terminal client needs from a Rex server.

`rex_runtime_probe.py` drives the `rex` command line. This probe speaks the
server's WebSocket protocol itself, the way a `kk` terminal client would. It
measures the parts the command line hides:

- the control connection: hello, welcome, sequence numbers, reconnect token;
- the data connection that streams one terminal's output;
- typing into a terminal, and resizing it as its owner.

It starts its own Rex server on a socket in a fresh temporary directory and
never contacts any other server.

Usage:
    python3 rex_stream_probe.py --rex /path/to/rex --out stream-results.json
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import platform
import shutil
import socket
import struct
import subprocess
import tempfile
import time
from pathlib import Path

SHELL_FLAVOR = "com.superlogical.terminal.shell"
TERMINAL = "com.superlogical.terminal"


class WebSocket:
    """A minimal WebSocket client over a Unix socket (no compression)."""

    def __init__(self, path: str, url_path: str, subprotocol: str):
        self.sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.sock.connect(path)
        self.sock.settimeout(5)
        key = base64.b64encode(os.urandom(16)).decode()
        self.sock.sendall((
            f"GET {url_path} HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\n"
            f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\n"
            f"Sec-WebSocket-Version: 13\r\nSec-WebSocket-Protocol: {subprotocol}\r\n\r\n"
        ).encode())
        self.buffer = b""
        while b"\r\n\r\n" not in self.buffer:
            self.buffer += self.sock.recv(4096)
        head, _, self.buffer = self.buffer.partition(b"\r\n\r\n")
        self.status_line = head.split(b"\r\n")[0].decode()
        if " 101 " not in self.status_line:
            raise RuntimeError(self.status_line)

    def _read(self, count: int) -> bytes:
        while len(self.buffer) < count:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise ConnectionError("closed")
            self.buffer += chunk
        data, self.buffer = self.buffer[:count], self.buffer[count:]
        return data

    def send(self, payload: bytes, opcode: int):
        mask = os.urandom(4)
        head = bytes([0x80 | opcode])
        size = len(payload)
        if size < 126:
            head += bytes([0x80 | size])
        elif size < 65536:
            head += bytes([0x80 | 126]) + struct.pack(">H", size)
        else:
            head += bytes([0x80 | 127]) + struct.pack(">Q", size)
        self.sock.sendall(head + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))

    def recv(self):
        """Return (opcode, payload) for the next data or close message."""
        parts, first = b"", None
        while True:
            b0, b1 = self._read(2)
            opcode, size = b0 & 0x0F, b1 & 0x7F
            if size == 126:
                size = struct.unpack(">H", self._read(2))[0]
            elif size == 127:
                size = struct.unpack(">Q", self._read(8))[0]
            payload = self._read(size)
            if opcode == 0x9:  # ping
                self.send(payload, 0xA)
                continue
            if opcode == 0xA:
                continue
            if opcode == 0x8:
                return 0x8, payload
            first = opcode if opcode else first
            parts += payload
            if b0 & 0x80:
                return first, parts

    def drop(self):
        """Close the socket without a WebSocket close message."""
        self.sock.close()


class Control:
    def __init__(self, path: str, token: str | None = None):
        self.ws = WebSocket(path, "/api/control", "rex.control.v1")
        hello = {"type": "hello", "api_revision": 24,
                 "client": {"kind": "cli", "name": "kiki-stream-probe", "version": "0"}}
        if token:
            hello["reconnect_token"] = token
        self.ws.send(json.dumps(hello).encode(), 0x1)
        self.welcome = self.read()
        self.events: list[dict] = []
        self.next_id = 0

    def read(self) -> dict:
        opcode, payload = self.ws.recv()
        if opcode == 0x8:
            raise ConnectionError(f"closed: {payload[2:].decode(errors='replace')}")
        return json.loads(payload)

    def call(self, method: str, payload: dict | None = None) -> dict:
        self.next_id += 1
        request = {"type": "request", "id": str(self.next_id), "method": method}
        if payload is not None:
            request["payload"] = payload
        self.ws.send(json.dumps(request).encode(), 0x1)
        while True:
            message = self.read()
            if message["type"] == "event":
                self.events.append(message)
            elif message["type"] == "response" and message["id"] == str(self.next_id):
                return message

    def drain(self, seconds: float):
        self.ws.sock.settimeout(seconds)
        try:
            while True:
                message = self.read()
                if message["type"] == "event":
                    self.events.append(message)
        except (socket.timeout, TimeoutError):
            pass
        self.ws.sock.settimeout(5)


def read_stream(ws: WebSocket, seconds: float) -> tuple[bytes, str | None]:
    data, closed = b"", None
    ws.sock.settimeout(seconds)
    try:
        while True:
            opcode, payload = ws.recv()
            if opcode == 0x8:
                closed = f"{struct.unpack('>H', payload[:2])[0]} {payload[2:].decode(errors='replace')}"
                break
            data += payload
    except (socket.timeout, TimeoutError):
        pass
    ws.sock.settimeout(5)
    return data, closed


def printable(data: bytes, limit: int = 400) -> str:
    return "".join(chr(b) if 32 <= b < 127 else f"\\x{b:02x}" for b in data[:limit])


def run(rex: str, root: Path) -> dict:
    results: dict = {}
    sock_path = str(root / "s.sock")
    (root / "init.lua").write_text("")
    env = {"HOME": os.environ["HOME"], "PATH": "/usr/bin:/bin:/usr/sbin:/sbin"}
    server = subprocess.Popen(
        [rex, "--autostart=false", "server", "run", "--listen", f"unix://{sock_path}",
         "--state-dir", str(root / "state"), "--config", str(root / "init.lua"), "--restore=false"],
        env=env, stdout=open(root / "server.log", "ab"), stderr=subprocess.STDOUT,
        start_new_session=True)
    for _ in range(80):
        if os.path.exists(sock_path):
            break
        time.sleep(0.1)
    time.sleep(0.3)

    try:
        control = Control(sock_path)
        welcome = control.welcome
        results["welcome"] = {
            "type": welcome.get("type"),
            "protocol": welcome.get("protocol"),
            "api_revision": welcome.get("api_revision"),
            "max_message_bytes": (welcome.get("limits") or {}).get("max_message_bytes"),
            "has_client_id": bool((welcome.get("client") or {}).get("id")),
            "has_reconnect_token": bool((welcome.get("client") or {}).get("reconnect_token")),
            "features": welcome.get("features"),
        }
        client_id = welcome["client"]["id"]

        boot = control.call("session.bootstrap", {"event_scope": "all", "attach_session_ids": []})
        script = "printf '\\033[31mred\\033[0m plain\\n'; cat"
        created = control.call("session.create", {
            "label": "stream",
            "initial_windows": [{"layout": {"block": {"flavor": SHELL_FLAVOR, "options": {
                "shell": "none", "login": False, "command": ["/bin/sh", "-c", script],
                "size": {"columns": 100, "rows": 30}}}}}],
        })
        sid = created["payload"]["session_id"]
        bid = created["payload"]["initial_windows"][0]["block_ids"][0]
        attached = control.call("session.attach", {"session_id": sid})
        control.drain(0.8)
        seqs = [e["seq"] for e in control.events]
        results["events"] = {
            "bootstrap_ok": "payload" in boot,
            "count": len(seqs),
            "first_seq": seqs[0] if seqs else None,
            "gapless": seqs == list(range(seqs[0], seqs[0] + len(seqs))) if seqs else None,
            "attach_response_seq": attached.get("seq"),
            "attach_client_id_matches_welcome": attached["payload"].get("client_id") == client_id,
        }

        # The data connection for the terminal's output.
        ticket = control.call("data.connect", {
            "session_id": sid, "block_id": bid, "data_ref_id": "terminal",
            "subprotocol": "rex.data.terminal.v1"})["payload"]
        data = WebSocket(sock_path, "/api/data", "rex.data.terminal.v1")
        raw_ticket = base64.urlsafe_b64decode(ticket["ticket"] + "==")
        data.send(b"\x01" + raw_ticket, 0x2)
        _, handshake = data.recv()
        nonce = struct.unpack("<Q", handshake[24:32])[0] if len(handshake) == 32 else None
        first, _ = read_stream(data, 1.0)

        # Type through the control connection and watch the echo arrive.
        typed = control.call("block.event", {"session_id": sid, "block_id": bid, "event": {
            "type": "paste", "payload": {"text": "typed-by-probe\n"}}})
        echoed, _ = read_stream(data, 1.0)

        # Claim the block and resize it, as a client that shows it would.
        owned = control.call("session.own_block", {"session_id": sid, "block_ids": [bid], "mode": "take"})
        resized = control.call(f"{TERMINAL}.resize", {"session_id": sid, "block_id": bid,
                                                      "args": {"columns": 132, "rows": 43}})
        after_resize, _ = read_stream(data, 1.0)
        size = control.call(f"{TERMINAL}.size", {"session_id": sid, "block_id": bid})

        marker = f"\x1b_rex1;{nonce};".encode()
        snapshot_end = first.find(marker)
        results["data_stream"] = {
            "ticket_expires_in_ms": ticket.get("expires_in_ms"),
            "handshake_bytes": len(handshake),
            "handshake_kind": f"0x{handshake[0]:02x}",
            "first_read_bytes": len(first),
            "bytes_before_first_rex_message": snapshot_end,
            "stream_start_printable": printable(first),
            "rex_messages_in_first_read": [
                json.loads(part.split(b"\x1b\\")[0]).get("type")
                for part in first.split(marker)[1:]],
            "snapshot_contains_screen_text": b"plain" in first,
            "typing_reply_ok": "payload" in typed,
            "typed_text_echoed_on_stream": b"typed-by-probe" in echoed,
            "own_block_owner_is_us": owned["payload"]["blocks"][0].get("owner") == client_id,
            "resize_reply": resized.get("payload", resized.get("error")),
            "resize_message_on_stream": b'"type":"resize"' in after_resize.replace(b" ", b""),
            "size_after_resize": {k: size["payload"].get(k) for k in ("columns", "rows", "owner")},
        }

        # A second control client sees the first one attached to the session.
        other = Control(sock_path)
        other.call("session.attach_all", {"event_scope": "session"})
        clients = other.call("session.list_clients", {"session_id": sid})["payload"]["clients"]
        results["clients"] = {
            "attached_count": len(clients),
            "first_client_kind_and_name": [(c.get("client") or c).get("kind") for c in clients],
            "observer_is_listed": any(c.get("client_id") == other.welcome["client"]["id"] for c in clients),
        }

        # Drop the first control connection and resume it with the token.
        token = welcome["client"]["reconnect_token"]
        control.ws.drop()
        time.sleep(0.5)
        during = other.call("session.list_clients", {"session_id": sid})["payload"]["clients"]
        resumed = Control(sock_path, token)
        owner_after = resumed.call("session.attach", {"session_id": sid})
        blocks = resumed.call("session.list_blocks", {"session_id": sid})["payload"]["blocks"]
        resumed.call("session.create", {"label": "after-resume"})
        resumed.drain(0.5)
        results["reconnect"] = {
            "client_listed_while_dropped": [c.get("connection_state") for c in during],
            "resumed": (resumed.welcome.get("client") or {}).get("resumed"),
            "same_client_id": (resumed.welcome.get("client") or {}).get("id") == client_id,
            "new_token_issued": (resumed.welcome.get("client") or {}).get("reconnect_token") != token,
            "still_attached_without_reattach_error": "payload" in owner_after,
            "still_owner": blocks[0].get("owner") == client_id,
            "first_event_seq_after_resume": resumed.events[0]["seq"] if resumed.events else None,
        }

        # Closing the block ends the data stream.
        resumed.call("block.close", {"session_id": sid, "block_id": bid})
        _, closed = read_stream(data, 3.0)
        results["data_stream"]["close_after_block_closed"] = closed

        resumed.call("server.stop")
    finally:
        try:
            server.wait(timeout=5)
        except subprocess.TimeoutExpired:
            server.kill()
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rex", default=shutil.which("rex"), help="path to the rex executable")
    parser.add_argument("--out", type=Path, help="write results as JSON to this file")
    args = parser.parse_args()
    if not args.rex:
        parser.error("rex was not found on PATH; pass --rex")
    root = Path(tempfile.mkdtemp(prefix="rexs.", dir="/tmp"))
    started_at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    try:
        results = run(args.rex, root)
    finally:
        subprocess.run(["pkill", "-f", str(root)], capture_output=True)
        shutil.rmtree(root, ignore_errors=True)
    version = subprocess.run([args.rex, "version"], capture_output=True, text=True).stdout.strip().splitlines()
    report = {
        "recorded_at": started_at,
        "command": "rex_stream_probe.py --rex <rex> --out stream-results.json",
        "rex_version": version,
        "platform": f"{platform.system()} {platform.release()} {platform.machine()}",
        "results": results,
    }
    text = json.dumps(report, indent=2, sort_keys=True) + "\n"
    if args.out:
        args.out.write_text(text)
    print(text)


if __name__ == "__main__":
    main()
