#!/usr/bin/env python3
"""Probe a Rex server for the behavior kiki needs from a terminal runtime.

The probe starts its own Rex servers on sockets in a fresh temporary
directory. It never sends a request to the user's default Rex server, except
to read that server's status before and after the run, without starting one.

It drives each server through the `rex` command line (`rex api call` and
`rex events`), so it measures the same control API that kiki would use. It
does not open the control WebSocket itself, so it cannot observe the wire
`seq` numbers or the reconnect token.

Usage:
    python3 rex_runtime_probe.py --rex /path/to/rex --out results.json
"""

from __future__ import annotations

import argparse
import json
import os
import platform
import shutil
import signal
import subprocess
import tempfile
import time
from pathlib import Path

SHELL_FLAVOR = "com.superlogical.terminal.shell"
TERMINAL = "com.superlogical.terminal"

# A fixture records what it was started with, then waits. It also records
# each signal it receives, so the probe can tell how Rex ends a program.
FIXTURE = r"""#!/bin/sh
out="$1"; mode="$2"; secs="${3:-600}"; code="${4:-0}"
echo launch >> "$out.launches"
{ echo "pid=$$"; echo "ppid=$PPID"; echo "cwd=$(pwd)"; echo "argv=$*"; } > "$out"
env | sort > "$out.env"
case "$mode" in
  ignore-hup) trap '' HUP ;;
  escape)
    # Start a second process in its own OS session, as a daemon would.
    perl -MPOSIX -e 'my $p = fork; if ($p) { print "$p\n"; exit } setsid(); sleep 600' > "$out.escaped" ;;
  log) for s in HUP TERM INT QUIT; do trap "echo $s >> '$out.signals'" $s; done ;;
  status) printf '\033]7501;state=blocked:kind=permission:app=probe\033\\' ;;
  notify) printf '\033]9;probe notice\033\\' ;;
esac
i=0
while [ "$i" -lt "$secs" ]; do sleep 1; i=$((i + 1)); done
exit "$code"
"""


def alive(pid: int) -> bool:
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def read_kv(path: Path) -> dict:
    out = {}
    if path.exists():
        for line in path.read_text().splitlines():
            key, _, value = line.partition("=")
            out[key] = value
    return out


def wait_for(predicate, timeout=8.0, step=0.1):
    end = time.time() + timeout
    while time.time() < end:
        value = predicate()
        if value:
            return value
        time.sleep(step)
    return predicate()


class Server:
    """One isolated Rex server owned by the probe."""

    def __init__(self, rex: str, root: Path, name: str, restore: bool):
        self.rex = rex
        self.dir = root / name
        self.state = self.dir / "state"
        self.state.mkdir(parents=True, exist_ok=True)
        self.config = self.dir / "init.lua"
        self.config.write_text("")
        self.socket = self.dir / "s.sock"
        self.endpoint = f"unix://{self.socket}"
        self.restore = restore
        self.proc = None

    def start(self):
        # A small, known environment. PROBE_SERVER_MARK shows whether a pane
        # inherits the server's own environment.
        env = {
            "HOME": os.environ["HOME"],
            "PATH": "/usr/bin:/bin:/usr/sbin:/sbin",
            "PROBE_SERVER_MARK": "from-server",
        }
        log = open(self.dir / "server.log", "ab")
        self.proc = subprocess.Popen(
            [
                self.rex, "--autostart=false", "server", "run",
                "--listen", self.endpoint,
                "--state-dir", str(self.state),
                "--config", str(self.config),
                f"--restore={'true' if self.restore else 'false'}",
            ],
            env=env, stdout=log, stderr=log, start_new_session=True,
        )
        if not wait_for(self.socket.exists):
            raise RuntimeError(f"server did not start: {self.dir / 'server.log'}")
        wait_for(lambda: self.cli("server", "status").returncode == 0)

    def cli(self, *args, timeout=20):
        return subprocess.run(
            [self.rex, "--autostart=false", "-S", self.endpoint, *args],
            capture_output=True, text=True, timeout=timeout,
        )

    def api(self, method: str, payload: dict | None = None, session: str | None = None):
        args = ["api", "call"]
        if session:
            args += ["-s", session]
        args.append(method)
        if payload is not None:
            args.append(json.dumps(payload))
        done = self.cli(*args)
        text = done.stdout.strip() or done.stderr.strip()
        try:
            return json.loads(text)
        except json.JSONDecodeError:
            return {"error_text": text}

    def block(self, session: str, block: str, method: str, args: dict | None = None):
        payload = {"block_id": block}
        if args:
            payload["args"] = args
        return self.api(f"{TERMINAL}.{method}", payload, session)

    def status(self):
        done = self.cli("server", "status", "--json")
        return json.loads(done.stdout) if done.returncode == 0 else None

    def launch(self, label: str, command: list, cwd: str, **options):
        opts = {"shell": "none", "login": False, "command": command, "cwd": cwd}
        opts.update(options)
        return self.api("session.create", {
            "label": label,
            "initial_windows": [{
                "window_label": "agent",
                "layout": {"block": {"flavor": SHELL_FLAVOR, "label": "agent", "options": opts}},
            }],
        })

    def stop(self):
        if self.proc and self.proc.poll() is None:
            self.api("server.stop")
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()


def ids(created: dict):
    return created["session_id"], created["initial_windows"][0]["block_ids"][0]


def default_server_status(rex: str):
    env = {k: v for k, v in os.environ.items() if k not in ("REX_SERVER", "REX_BLOCK")}
    done = subprocess.run([rex, "--autostart=false", "server", "status", "--json"],
                          capture_output=True, text=True, env=env)
    if done.returncode != 0:
        return None
    data = json.loads(done.stdout)
    return {k: data.get(k) for k in ("instance_id", "pid", "session_count")}


def run(rex: str, root: Path) -> dict:
    results: dict = {}
    work = root / "work"
    work.mkdir()
    fixture = root / "fixture.sh"
    fixture.write_text(FIXTURE)
    fixture.chmod(0o755)
    fx = str(fixture)
    spawned: list[int] = []

    def started(out: Path) -> dict:
        info = wait_for(lambda: read_kv(out) if read_kv(out).get("argv") is not None else None)
        info = info or {}
        if info.get("pid"):
            spawned.append(int(info["pid"]))
        return info

    results["default_server_before"] = default_server_status(rex)

    # 1. A socket path longer than the platform limit.
    long_dir = root / ("x" * 100)
    long_dir.mkdir()
    done = subprocess.run(
        [rex, "--autostart=false", "server", "run", "--listen", f"unix://{long_dir}/s.sock",
         "--state-dir", str(long_dir / "state"), "--restore=false"],
        capture_output=True, text=True, timeout=20)
    results["long_socket_path"] = {
        "path_bytes": len(f"{long_dir}/s.sock"),
        "exit_code": done.returncode,
        "error_tail": (done.stderr.strip().splitlines() or [""])[0][-120:],
    }

    a = Server(rex, root, "a", restore=False)
    a.start()
    status = a.status()
    results["server"] = {k: status.get(k) for k in ("instance_id", "pid", "started_at", "exit_empty")}
    results["server"]["pid_matches_child"] = status.get("pid") == a.proc.pid
    version = a.api("server.version")
    results["version"] = version

    events_log = open(root / "events.ndjson", "wb")
    events = subprocess.Popen([rex, "--autostart=false", "-S", a.endpoint, "events", "--all", "--json"],
                              stdout=events_log, stderr=subprocess.DEVNULL)
    time.sleep(0.5)

    # 2. Direct launch with exact argv and cwd, without the login wrapper.
    out = root / "direct"
    created = a.launch("direct", [fx, str(out), "plain", "600", "two words"], str(work))
    sid, bid = ids(created)
    info = started(out)
    proc = wait_for(lambda: (p := a.block(sid, bid, "process")).get("child") and p)
    envs = read_kv(Path(f"{out}.env"))
    results["direct_launch"] = {
        "fixture_ppid_is_server": info.get("ppid") == str(a.proc.pid),
        "child_pid_is_fixture": (proc.get("child") or {}).get("pid") == int(info.get("pid", 0)),
        "argv_exact": info.get("argv") == f"{out} plain 600 two words",
        "cwd_exact": os.path.realpath(info.get("cwd", "")) == os.path.realpath(work),
        "process_reports_argv": "argv" in json.dumps(proc) and "two words" in json.dumps(proc),
        "rex_env_names": sorted(k for k in envs if k.startswith("REX_")),
        "rex_block_matches": envs.get("REX_BLOCK") == bid,
        "inherits_server_env": envs.get("PROBE_SERVER_MARK") == "from-server",
        "term": envs.get("TERM"),
        "path_head": envs.get("PATH", "").split(":")[0].endswith("MacOS") or envs.get("PATH", "").split(":")[0],
        "size_without_owner": a.block(sid, bid, "size"),
    }

    # 3. The default launch (login left at its default).
    out = root / "login"
    created = a.launch("login", [fx, str(out), "plain"], str(work), login=None)
    lsid, lbid = ids(created)
    info = started(out)
    proc = wait_for(lambda: (p := a.block(lsid, lbid, "process")).get("child") and p)
    results["default_login_launch"] = {
        "child_name": (proc.get("child") or {}).get("name"),
        "child_pid_is_fixture": (proc.get("child") or {}).get("pid") == int(info.get("pid", 0)),
        "fixture_ppid_is_child": info.get("ppid") == str((proc.get("child") or {}).get("pid")),
        "foreground_name": (proc.get("foreground") or {}).get("name"),
    }

    # 4. Request keys and unknown parameters.
    schema = json.loads(a.cli("api", "describe", "session.create", "--json").stdout)
    before = len(a.api("session.list")["sessions"])
    same = {"label": "dup", "idempotency_key": "probe-key-1"}
    first, second = a.api("session.create", same), a.api("session.create", same)
    unknown = a.api("session.create", {"label": "unknown", "no_such_parameter": 1})
    results["request_keys"] = {
        "schema_parameters": sorted(schema["input_schema"]["properties"]),
        "schema_forbids_extra": schema["input_schema"].get("additionalProperties") is False,
        "same_key_returned_same_session": first.get("session_id") == second.get("session_id"),
        "sessions_added_by_two_calls": len(a.api("session.list")["sessions"]) - before - 1,
        "unknown_parameter_accepted": "session_id" in unknown,
    }

    # 5. Bad inputs.
    before = len(a.api("session.list")["sessions"])
    missing = a.launch("missing", ["/no/such/program"], str(work))
    out = root / "badcwd"
    created = a.launch("badcwd", [fx, str(out), "plain"], "/no/such/dir")
    info = started(out)
    results["bad_inputs"] = {
        "missing_program_error": missing.get("error_text", "")[-90:],
        "missing_program_left_a_session": len(a.api("session.list")["sessions"]) - before > 1,
        "bad_cwd_accepted": "session_id" in created,
        "bad_cwd_started_in_home": os.path.realpath(info.get("cwd", "")) == os.path.realpath(os.environ["HOME"]),
    }

    # 6. Program exit.
    def exit_case(label, secs, code, **options):
        out = root / label
        created = a.launch(label, [fx, str(out), "plain", str(secs), str(code)], str(work), **options)
        sid, bid = ids(created)
        started(out)
        time.sleep(secs + 2.5)
        blocks = a.api("session.list_blocks", session=sid).get("blocks", [])
        view = a.api("session.view", session=sid)
        proc = a.block(sid, bid, "process") if blocks else {}
        return sid, {
            "session_still_listed": any(s["session_id"] == sid for s in a.api("session.list")["sessions"]),
            "windows_left": len(view.get("windows", [])),
            "blocks_left": len(blocks),
            "last_exit": proc.get("last_exit"),
        }

    exit_sid, results["exit_clean_after_2s"] = exit_case("exit-clean", 2, 0)
    _, results["exit_failure_after_2s"] = exit_case("exit-fail", 2, 3)
    _, results["exit_failure_at_once"] = exit_case("exit-quick", 0, 3)
    _, results["exit_with_on_completion_false"] = exit_case("exit-keep", 1, 0, exit={"on_completion": False})

    # 7. Layout drift, detached blocks, and moving a window between sessions.
    view0 = a.api("session.view", session=sid)
    split = a.api("session.new_split", {
        "anchor_id": bid, "direction": "horizontal", "side": "after",
        "layout": {"block": {"flavor": SHELL_FLAVOR}},
    }, sid)
    view1 = a.api("session.view", session=sid)
    detached = a.api("session.new_block", {"flavor": SHELL_FLAVOR, "label": "hidden"}, sid)
    view2 = a.api("session.view", session=sid)
    listed = a.api("session.list_blocks", session=sid)["blocks"]
    window_id = view2["windows"][0]["window_id"]
    moved = a.api("session.transfer_window", {"window_id": window_id, "to_session_id": lsid}, sid)
    after_src = a.api("session.list_blocks", session=sid)["blocks"]
    after_dst = a.api("session.list_blocks", session=lsid)["blocks"]
    results["drift"] = {
        "revision_before_split": view0.get("revision"),
        "revision_after_split": view1.get("revision"),
        "split_error": split.get("error_text"),
        "detached_block_changed_revision": view2.get("revision") != view1.get("revision"),
        "detached_block_in_view": json.dumps(view2).count(detached.get("block_id", "?")) > 0,
        "detached_block_in_list_blocks": any(b["block_id"] == detached.get("block_id") for b in listed),
        "transfer_error": moved.get("error_text"),
        "transferred_block_keeps_id": any(b["block_id"] == bid for b in after_dst),
        "source_blocks_after_transfer": [b["placement"] for b in after_src],
        "fixture_survived_transfer": alive(spawned[0]),
    }

    # 8. Presentation: labels, program status (OSC 7501), and notices (OSC 9).
    out = root / "status"
    created = a.launch("status", [fx, str(out), "status"], str(work))
    ssid, sbid = ids(created)
    started(out)
    out = root / "notify"
    created = a.launch("notify", [fx, str(out), "notify"], str(work))
    started(out)
    time.sleep(1.0)
    relabel = a.api("session.set_label", {"label": "kiki · renamed"}, ssid)
    results["presentation"] = {
        "program_status_records": a.block(ssid, sbid, "program_status").get("records"),
        "set_label_error": relabel.get("error_text"),
        "label_now": next((s["label"] for s in a.api("session.list")["sessions"] if s["session_id"] == ssid), None),
        "duplicate_labels_allowed": results["request_keys"]["sessions_added_by_two_calls"] >= 1,
    }

    # 9. Closing a block, and a program that ignores hang-up.
    out = root / "close-log"
    created = a.launch("close-log", [fx, str(out), "log"], str(work))
    csid, cbid = ids(created)
    log_pid = int(started(out)["pid"])
    out_i = root / "close-ignore"
    created = a.launch("close-ignore", [fx, str(out_i), "ignore-hup"], str(work))
    isid, ibid = ids(created)
    ignore_pid = int(started(out_i)["pid"])
    out_e = root / "close-escape"
    created = a.launch("close-escape", [fx, str(out_e), "escape"], str(work))
    esid, _ = ids(created)
    started(out_e)
    escaped_pid = int(wait_for(lambda: Path(f"{out_e}.escaped").read_text().strip() or None))
    closed_at = time.time()
    closed = a.api("block.close", {"block_id": cbid}, csid)
    wait_for(lambda: not alive(log_pid), timeout=15, step=0.05)
    close_seconds = round(time.time() - closed_at, 1)
    destroyed = a.api("session.destroy", session=isid)
    a.api("session.destroy", session=esid)
    time.sleep(3.0)
    signals_file = Path(f"{out}.signals")
    results["close"] = {
        "block_close_reply": closed,
        "signals_received": signals_file.read_text().split() if signals_file.exists() else [],
        "signal_logging_program_alive_after_close": alive(log_pid),
        "seconds_until_that_program_was_gone": close_seconds,
        "process_in_its_own_os_session_alive_after_destroy": alive(escaped_pid),
        "session_destroy_reply": destroyed,
        "hup_ignoring_program_alive_after_destroy": alive(ignore_pid),
        "destroyed_session_still_listed": any(s["session_id"] == isid for s in a.api("session.list")["sessions"]),
    }

    # 10. Stopping the server, with restore off.
    out = root / "stop-plain"
    a.launch("stop-plain", [fx, str(out), "plain"], str(work))
    plain_pid = int(started(out)["pid"])
    out = root / "stop-ignore"
    a.launch("stop-ignore", [fx, str(out), "ignore-hup"], str(work))
    stop_ignore_pid = int(started(out)["pid"])
    events.terminate()
    events_log.close()
    a.stop()
    time.sleep(2.0)
    snapshot_files = [str(p.relative_to(a.state)) for p in a.state.rglob("*") if p.is_file() and "snapshot" in str(p)]
    results["server_stop"] = {
        "plain_program_alive": alive(plain_pid),
        "hup_ignoring_program_alive": alive(stop_ignore_pid),
        "snapshot_files_with_restore_false": snapshot_files,
    }
    a.start()
    restarted = a.status()
    results["restart_restore_false"] = {
        "instance_id_changed": restarted["instance_id"] != results["server"]["instance_id"],
        "sessions_after_restart": restarted["session_count"],
    }

    # 11. Killing the server outright.
    out = root / "kill-plain"
    a.launch("kill-plain", [fx, str(out), "plain"], str(work))
    kill_pid = int(started(out)["pid"])
    out = root / "kill-ignore"
    a.launch("kill-ignore", [fx, str(out), "ignore-hup"], str(work))
    kill_ignore_pid = int(started(out)["pid"])
    a.proc.kill()
    a.proc.wait(timeout=10)
    time.sleep(2.0)
    results["server_sigkill"] = {
        "plain_program_alive": alive(kill_pid),
        "hup_ignoring_program_alive": alive(kill_ignore_pid),
        "hup_ignoring_program_parent_pid": subprocess.run(
            ["ps", "-o", "ppid=", "-p", str(kill_ignore_pid)], capture_output=True, text=True).stdout.strip(),
        "socket_file_left": a.socket.exists(),
    }

    # 12. Restart with restore on (Rex's default).
    b = Server(rex, root, "b", restore=True)
    b.start()
    out = root / "restore"
    created = b.launch("restore", [fx, str(out), "plain"], str(work))
    rsid, rbid = ids(created)
    first_pid = int(started(out)["pid"])
    first_instance = b.status()["instance_id"]
    b.stop()
    time.sleep(1.5)
    b.start()
    time.sleep(2.0)
    sessions = b.api("session.list")["sessions"]
    blocks = b.api("session.list_blocks", session=rsid).get("blocks", []) if sessions else []
    proc = b.block(rsid, blocks[0]["block_id"], "process") if blocks else {}
    launches = Path(f"{out}.launches").read_text().count("launch")
    results["restart_restore_true"] = {
        "instance_id_changed": b.status()["instance_id"] != first_instance,
        "session_restored_with_same_id": any(s["session_id"] == rsid for s in sessions),
        "block_restored_with_same_id": any(bl["block_id"] == rbid for bl in blocks),
        "first_program_alive": alive(first_pid),
        "fixture_launch_count": launches,
        "restored_child_name": (proc.get("child") or {}).get("name"),
        "restored_child_is_new_process": (proc.get("child") or {}).get("pid") not in (None, first_pid),
    }
    b.stop()

    # Event order for the clean exit, from the stream recorded on server a.
    order = []
    for line in (root / "events.ndjson").read_text().splitlines():
        try:
            event = json.loads(line)
        except json.JSONDecodeError:
            continue
        if event.get("type") != "session_event" or event["payload"]["session_id"] != exit_sid:
            continue
        inner = event["payload"]["event"]
        name = inner["payload"].get("name") if inner["type"] == "block_event" else None
        order.append(f"{inner['type']}:{name}" if name else inner["type"])
    results["exit_clean_event_order"] = [e for e in order if not e.startswith("client_")]
    notices = [l for l in (root / "events.ndjson").read_text().splitlines() if "desktop_notification" in l]
    results["presentation"]["desktop_notification_events"] = len(notices)
    results["presentation"]["status_event_seen"] = "program_status_changed" in (root / "events.ndjson").read_text()

    results["default_server_after"] = default_server_status(rex)
    results["default_server_untouched"] = results["default_server_before"] == results["default_server_after"]

    for pid in spawned + [log_pid, ignore_pid, plain_pid, stop_ignore_pid, kill_pid, first_pid, escaped_pid, kill_ignore_pid]:
        if alive(pid):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--rex", default=shutil.which("rex"), help="path to the rex executable")
    parser.add_argument("--out", type=Path, help="write results as JSON to this file")
    parser.add_argument("--keep", action="store_true", help="keep the temporary directory")
    args = parser.parse_args()
    if not args.rex:
        parser.error("rex was not found on PATH; pass --rex")

    # Unix socket paths are short (104 bytes on macOS), so use the system
    # temporary directory directly.
    root = Path(tempfile.mkdtemp(prefix="rexp.", dir="/tmp"))
    started_at = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())
    try:
        results = run(args.rex, root)
    finally:
        subprocess.run(["pkill", "-f", str(root)], capture_output=True)
        if not args.keep:
            shutil.rmtree(root, ignore_errors=True)
    version = subprocess.run([args.rex, "version"], capture_output=True, text=True).stdout.strip().splitlines()
    report = {
        "recorded_at": started_at,
        "command": "rex_runtime_probe.py --rex <rex> --out results.json",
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
