# Rex terminal-runtime probe, 2026-11-27

Receipts for the [Rex terminal-runtime investigation](../../../investigations/2026/2026-11-27-rex-terminal-runtime.md).
They record how an isolated Rex server behaved for the things kiki needs from
a terminal runtime: launch, identity, exit, close, restart, and presentation.

## Run

- Recorded: 2026-11-27, local time zone UTC-05:00.
- Environment: macOS 26.5.1, Darwin 25.5.0, arm64.
- Executable: `rex 0.1.0-preview.25`, commit
  `b070aae645f5cbfac65d65d031a8b712b2ebca36`, control API revision 24, at
  `/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex`;
  SHA-256 `9c93505473cd1aabb2d06a738e301853a262d6b8a5c413a8d9bceda3c51c5a4c`.
- Probe: [rex_runtime_probe.py](../../../tools/rex-runtime/rex_runtime_probe.py),
  SHA-256 `60a3b6ec917e4f063c3e68302ef04a9c9d5f6349224ac20a895908a55cf753ee`.
- Isolation: the probe started its own servers on sockets under a fresh
  `/tmp/rexp.*` directory, each with its own state directory and an empty
  configuration file. It read the status of the user's default Rex server
  before and after the run and sent it nothing else. Both readings were the
  same (`default_server_untouched` is true).
- Exit outcome: the probe exited 0 and removed its directory and processes.

Command, run from the repository root:

```sh
python3 journal/tools/rex-runtime/rex_runtime_probe.py \
  --rex "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex" \
  --out journal/evidence/rex-terminal-runtime/2026-11-27/results.json
```

The run before this one gave the same results once ids, process ids, and
timestamps were removed. That earlier output was not kept.

## Files

| File | SHA-256 | Contents |
| --- | --- | --- |
| [results.json](results.json) | `b269e44fd2f3d3e6a520f1af49969fd724aa2e9fbabc702dabaed2d08ebef1e1` | Probe output |
| [api-surface.txt](api-surface.txt) | `9fb871e830742c5aa632d5b278548e67d8effd217c9e5f03c2e81ce9f253526c` | Names of every control API method, block method, event, and terminal launch option the server reported, with hashes of the full documents it served at `/llms.txt` and `/api/help` |

The full API documents are not kept here. Any Rex server of the same version
serves them again at those two paths.

## Not measured

- Anything that needs the Rex app: showing a dedicated server in the app, and
  moving one of two attached apps without moving the other.
- The wire sequence numbers and reconnect token of the control connection.
  The probe used the `rex` command line, which hides them.
- Linux, and real Claude Code or Codex sessions.

## Stream probe, same day

A second probe ran later on 2026-11-27 with the same executable. It speaks
the server's WebSocket protocol directly, so it covers the control handshake,
event sequence numbers, the reconnect token, and the terminal data stream.
These were listed as not measured above.

```sh
python3 journal/tools/rex-runtime/rex_stream_probe.py \
  --rex "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex" \
  --out journal/evidence/rex-terminal-runtime/2026-11-27/stream-results.json
```

| File | SHA-256 | Contents |
| --- | --- | --- |
| [stream-results.json](stream-results.json) | `708d05c973a7869dd64309d1a2fa493dee18600ada75bd937fc2184ce73cf315` | Stream probe output |

Probe: [rex_stream_probe.py](../../../tools/rex-runtime/rex_stream_probe.py),
SHA-256 `bf58f9db084284cdf408dc26c4a94b9ead32fa517b2c8a4ffcbc0b4fa6fa668a`. It started its own server under a new `/tmp/rexs.*`
directory, contacted no other server, and removed the directory when it ended.
An earlier run gave the same results apart from ids and timestamps.
