# Could kiki use Rex instead of Herdr as its terminal runtime?

- Date: 2026-11-27, UTC-05:00
- Type: Investigation
- Topic: Terminal runtime
- Related plan or decision: [D-0004](../../decisions/0004-use-herdr-as-terminal-runtime.md) chose Herdr. After this record, the owner chose Rex; see [D-0018](../../decisions/0018-use-rex-as-terminal-runtime.md).

## Summary

The owner asked how the planned implementation could move from [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr) to
[Rex](https://www.superlogical.com/rex/docs/installation), a terminal
[multiplexer](../../../docs/reference/book/appendix-a-glossary.md#ext-terminal-multiplexer) by Superlogical. A terminal multiplexer is a program that runs
terminals and keeps them alive while viewers come and go.

Rex can do the job. Its server [API](../../../docs/reference/book/appendix-a-glossary.md#ext-api) covers what kiki's
[terminal runtime](../../../docs/reference/book/13-architecture/terminal-runtime.md)
contract asks for, and it closes several gaps that Herdr left to kiki. It
gives a server identity, a relocatable state directory, a switch that turns
restore off, and a way to move one viewer without moving the others.

Rex also brings three new problems:

- It has no terminal client. People view sessions in the [Rex app](../../../docs/reference/book/appendix-a-glossary.md#rex-app), so the
  parts of kiki's interface that assume a terminal client need a new design.
- It is a closed-source preview. We can measure it but cannot read or fork it.
- The public manual describes features that the installed preview does not
  have. One of them is the request key that would make creation safe to
  retry.

The safety work that kiki planned for Herdr stays the same under Rex. Rex
does not prove that a [process](../../../docs/reference/book/appendix-a-glossary.md#ext-process) exited, and it does not stop layout changes
during a close.

## Context

Kiki gives each [thread](../../../docs/reference/book/appendix-a-glossary.md#thread)
a group of terminals. D-0004 placed those terminals in a dedicated [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr)
server. The book already hides the runtime behind three interfaces:
[`TerminalRuntime`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#terminalruntime), `TerminalClient`, and `ProcessSupervisor`. So a switch is
mostly a new [adapter](../../../docs/reference/book/appendix-a-glossary.md#ext-adapter) contract, plus new names for the Herdr-specific words,
settings, [environment variables](../../../docs/reference/book/appendix-a-glossary.md#ext-environment-variable), and [schema](../../../docs/reference/book/appendix-a-glossary.md#ext-schema) notes found in about 75 files.

There is no application code yet. A switch changes documents only.

An [earlier investigation](2026-11-17-rex-t3-remote-access.md) read [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex)'s
manuals for ideas about remote access. It did not run Rex or judge it as a
runtime.

## Findings

Each finding is marked by how we know it:

- **Measured**: the probe ran it on [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex) 0.1.0-preview.25, macOS 26.5.1, arm64.
- **Server document**: the server's own [API](../../../docs/reference/book/appendix-a-glossary.md#ext-api) description, which it builds from
  its code and serves at `/llms.txt` and `/api/help`. Not run by the probe.
- **Manual**: the public Rex manual. Not checked against the installed build.

### The server API

- **Transport (server document).** A client opens one
  [WebSocket](https://en.wikipedia.org/wiki/WebSocket) to `/api/control` on
  the server's [Unix socket](../../../docs/reference/book/appendix-a-glossary.md#ext-unix-socket). Every message is one [JSON](../../../docs/reference/book/appendix-a-glossary.md#ext-json) object. A request
  carries an id the client picks, and the response carries the same id.
- **Versions (server document).** Client and server agree on an [API](../../../docs/reference/book/appendix-a-glossary.md#ext-api) revision
  when they connect. The installed server speaks revisions 0 to 24 and
  translates for older clients.
- **Objects (server document).** A _session_ holds _windows_ (tabs). A window
  holds _blocks_ (terminals). Every object has an id that "never changes and
  is never reused". A label is the only data a client can attach.
- **Events (server document).** Events arrive on the same connection. Each
  has a sequence number with no gaps. A response says which events it already
  includes. If a client falls 8 MiB behind, the server closes the connection.
  Events sent while a client is disconnected are lost, and the client must
  read the state again.
- **Size (measured).** The server reported 77 methods, 25 terminal methods,
  and 15 terminal events. The [API surface list](../../evidence/rex-terminal-runtime/2026-11-27/api-surface.txt)
  names them.

### What the probe measured

**A [dedicated server](../../../docs/reference/book/appendix-a-glossary.md#dedicated-rex-server).**

- A server started with `--listen`, `--state-dir`, and `--config` ran beside
  the user's own Rex server. The user's server had the same identity and
  session count before and after.
- A [socket](../../../docs/reference/book/appendix-a-glossary.md#ext-unix-socket) path of 126 bytes failed with `bind: invalid argument`. macOS
  allows 104 bytes. The server exited with an error instead of picking
  another path.
- `server.status` reports an `instance_id`. It changed on every restart. The
  reported [process id](../../../docs/reference/book/appendix-a-glossary.md#ext-process) was the server's own.

**Launching a program.**

- One `session.create` call made a session, a window, and a terminal that ran
  an exact command in an exact directory. A missing program failed the whole
  call and left no session behind.
- With `shell: "none"` and `login: false`, the program was the server's
  direct child, and `process` reported it as the terminal's child.
- With `login` left at its default, the terminal's child on macOS was
  `/usr/bin/login`, which runs as root. The real program was a child of that,
  and `process` did not name it. Kiki would have to set `login: false`.
- A directory that does not exist was accepted. The program started in the
  home directory with no error.
- The launch options have no environment setting. The program inherited the
  server's whole environment, including a marker the probe put there.
- [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex) added `REX_BLOCK` (the terminal's id) and `REX_BIN_DIR`, and put its
  own directory first on `PATH`. It did not set `REX_SERVER` or
  `REX_SESSION` on this server.
- `process` did not return the program's arguments.

**Request keys.**

- The manual says create calls accept an `idempotency_key`, which lets a
  client repeat a call safely. The installed server's description of
  `session.create` lists only `label` and `initial_windows`.
- Two calls with the same key made two sessions.
- A parameter the server does not know was accepted without an error, even
  though the description says extra parameters are not allowed. [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr) behaves
  the same way. So a client cannot test for a feature by sending it.
- Two sessions can have the same label.

**When a program exits.**

- After a normal exit, Rex sent `child_exited` with the [exit code](../../../docs/reference/book/appendix-a-glossary.md#ext-exit-code), then
  closed the window and the block. The session stayed, with no windows.
  Herdr removes the whole container in this case.
- After a failure in the first quarter second, Rex kept the terminal open and
  `process` reported the exit code. A later failure closed it.
- With `exit.on_completion: false`, the terminal stayed open after exit.

**Closing and stopping.**

- `block.close` sent a [hang-up](../../../docs/reference/book/appendix-a-glossary.md#ext-hangup) signal (`HUP`). The program was gone about one
  second later, though it had caught that signal. The reply said only that
  the block closed.
- `session.destroy` and `server.stop` also ended a program that ignores
  hang-up.
- A process that had moved to its own OS session, as a [daemon](../../../docs/reference/book/appendix-a-glossary.md#ext-daemon) does, survived
  `session.destroy`.
- When the server itself was killed with [`SIGKILL`](../../../docs/reference/book/appendix-a-glossary.md#ext-signal), an ordinary program died,
  but a program that ignores hang-up kept running under process 1. The
  socket file was left behind.

**Restart.**

- With `--restore=false`, the server wrote no saved sessions and came back
  empty.
- With restore on, which is Rex's default, the session and block came back
  with the **same ids**. The block ran the user's login [shell](../../../docs/reference/book/appendix-a-glossary.md#ext-shell), not the
  original command. The original program was not started again.

**Layout changes.**

- A split raised the session's view revision from 1 to 3.
- A block created outside any window did not change the revision and did not
  appear in `session.view`. It did appear in `session.list_blocks`.
- `session.transfer_window` moved a window into another session. The block
  kept its id and its program kept running.

**Presentation.**

- A session label can be set and read back.
- A program that printed the status [escape sequence](../../../docs/reference/book/appendix-a-glossary.md#ext-escape-code)
  ([OSC](https://en.wikipedia.org/wiki/ANSI_escape_code#OSC) 7501) produced a
  status record and a `program_status_changed` event. Any program in the
  terminal can print it.
- A program that printed a notice sequence (OSC 9) produced a
  `desktop_notification` event.
- With no viewer, a terminal was 80 columns by 24 rows and had no owner.

### What a terminal client would use

A second probe spoke the server's [WebSocket](../../../docs/reference/book/appendix-a-glossary.md#ext-websocket) protocol directly, as a [`kk`](../../../docs/reference/book/appendix-a-glossary.md#kk)
terminal client would. All of this is measured.

- **Handshake.** The server answered a hello with a welcome that named the
  protocol, [API](../../../docs/reference/book/appendix-a-glossary.md#ext-api) revision 24, a 1 MiB message limit, a client id, and a
  reconnect token.
- **Event numbers.** Events on one connection were numbered from 1 with no
  gaps. Each response carried the number of the last event it included.
- **Reconnect.** After the connection was dropped without a close message,
  the server listed the client as `lost`. A new connection that sent the
  token resumed the same client id, stayed attached to its session, and still
  owned its block. Event numbers started again at 1.
- **Typing.** A paste event sent on the control connection reached the
  program, and its echo arrived on the data stream.
- **Size.** After the client claimed the block and asked for 132 by 43, the
  terminal took that size, and the stream carried a resize message.
- **The stream's first bytes.** The stream began with 1,232 bytes of a binary
  snapshot that starts with `GHOSTSNP`. It did not hold the screen text in a
  readable form. The first resize message followed it. [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex)'s document says
  this format is for terminal emulators built on Ghostty. A client that
  cannot read it can find the end of the snapshot by looking for the first
  Rex message, which carries a random number from the handshake.
- **A readable first screen.** `format` with `vt` returned plain escape
  sequences that redraw the screen. Any terminal emulator can apply them.
- **End of stream.** Closing the block closed the stream with status 4000
  and the reason `block closed`.

So a terminal client is possible without the [Rex app](../../../docs/reference/book/appendix-a-glossary.md#rex-app). One part is unproven:
painting the first screen from `format` and then following the stream, with
no output lost or drawn twice in between.

### What the manual adds

These points come from the manual and were not measured.

- **Viewers.** The `rex` command has no attach command. The viewers are the
  Rex apps. The Mac app is open to all testers. The iOS and Windows apps need
  enrollment, and a Linux client is not in testing.
- **Moving one viewer.** `client.perform` asks one named client to run one of
  its actions, such as selecting a session. The app must have its Remote
  Control setting on, and it is off by default.
- **Reaching other machines.** A client can reach a server over [SSH](../../../docs/reference/book/appendix-a-glossary.md#ext-ssh) or
  [Tailscale](../../../docs/reference/book/appendix-a-glossary.md#ext-tailscale). The `rex hosts` list is command-line only and does not yet show
  up in the app.
- **Access control.** Any connection to a server can do everything that
  server can. Tokens and permissions are planned.
- **[Agents](../../../docs/reference/book/appendix-a-glossary.md#ext-agent).** `rex skill setup` installs a skill and a [session-start hook](../../../docs/reference/book/appendix-a-glossary.md#ext-hook)
  into [Claude Code](../../../docs/reference/book/appendix-a-glossary.md#ext-claude-code) and [Codex](../../../docs/reference/book/appendix-a-glossary.md#ext-codex). After a server restart with restore on, [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex)
  starts Claude Code again through that hook.
- **Release state.** Rex is free and needs no account. No licence or source
  repository is published. There is no stable release, only preview and
  snapshot builds.

## How kiki's contract would map onto Rex

This section is interpretation.

| Kiki today                                                                                                                                                                                                                  | With Rex                                                                                                                        |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| Dedicated [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr) server, by name                                                                                                                            | Dedicated Rex server, by [socket](../../../docs/reference/book/appendix-a-glossary.md#ext-unix-socket) path and state directory |
| [Terminal group](../../../docs/reference/book/appendix-a-glossary.md#terminal-group) = Herdr workspace                                                                                                                      | Terminal group = [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex) session                                         |
| [Role pane](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#role-pane) = Herdr [pane](../../../docs/reference/book/appendix-a-glossary.md#ext-pane) | Role pane = [Rex block](../../../docs/reference/book/appendix-a-glossary.md#rex-session)                                        |
| Create, then apply a layout                                                                                                                                                                                                 | One `session.create` call                                                                                                       |
| Server identity = socket peer                                                                                                                                                                                               | `instance_id`, still checked against the socket peer                                                                            |
| `HERDR_*` variables for context                                                                                                                                                                                             | `REX_BLOCK`, checked the same way                                                                                               |
| Generated Herdr configuration file                                                                                                                                                                                          | Server flags and a generated `init.lua`                                                                                         |
| `herdr_bin`, `herdr_dir`, `session`                                                                                                                                                                                         | A Rex executable path, a state directory, and a socket path                                                                     |
| Herdr sidebar tokens and [toasts](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#toast)                                                            | Labels, plus status and notice sequences printed inside a terminal                                                              |
| Herdr popup for the [overlay](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#overlay-tui)                                                          | A floating layer, or a normal block                                                                                             |
| Client-targeted focus (not in Herdr)                                                                                                                                                                                        | `client.perform`, if its gate passes                                                                                            |

The book's capability table would change like this:

| Capability                                                                                                                                                          | Rex compared with Herdr                                                                                                                                                                                                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Dedicated server                                                                                                                                                    | Better. State can be moved, so kiki need not share a directory with the user's own use.                                                                                                                                               |
| Direct launch                                                                                                                                                       | Works with `login: false`. No environment option, so the launch [nonce](../../../docs/reference/book/appendix-a-glossary.md#ext-nonce) needs another channel.                                                                         |
| Exactly-once provisioning                                                                                                                                           | Better in part. Creation is one [atomic](../../../docs/reference/book/appendix-a-glossary.md#ext-atomic) call. There is still no request key in the tested build.                                                                     |
| [Server instance](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#server-instance) identity | Better. Rex reports one.                                                                                                                                                                                                              |
| [Durable](../../../docs/reference/book/appendix-a-glossary.md#ext-durable) bindings                                                                                 | Same. Labels are hints, and bindings stay in kiki's database.                                                                                                                                                                         |
| Events and resync                                                                                                                                                   | Better. Events are numbered. They remain hints.                                                                                                                                                                                       |
| Restore policy                                                                                                                                                      | Better. `--restore=false` removes the restored-container cases.                                                                                                                                                                       |
| Verified process exit                                                                                                                                               | Same. Rex's orderly close is stronger than a [hang-up](../../../docs/reference/book/appendix-a-glossary.md#ext-hangup), but it gives no proof, and [daemons](../../../docs/reference/book/appendix-a-glossary.md#ext-daemon) survive. |
| Layout change during a close                                                                                                                                        | Slightly better. The view revision shows changes, but not blocks outside a window.                                                                                                                                                    |
| [Caller-local focus](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#caller-local-focus)    | Possibly solved without an upstream change. Not measured.                                                                                                                                                                             |
| Sidebar, toasts, popups                                                                                                                                             | Different. Needs a new design.                                                                                                                                                                                                        |
| Attaching from a terminal                                                                                                                                           | Missing. Rex has no terminal client.                                                                                                                                                                                                  |
| Zero attached clients                                                                                                                                               | Same. The server ran every probe step with no viewer.                                                                                                                                                                                 |

Rex changes four of kiki's current rules:

1. **A missing terminal looks different.** Under Herdr, a container vanishes
   when its last pane exits. Under Rex, the session stays, empty. The rule
   for [`TerminalMissing`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#terminalmissing) would test for the [agent](../../../docs/reference/book/appendix-a-glossary.md#ext-agent) block, not the container.
2. **A tab can move between [threads](../../../docs/reference/book/appendix-a-glossary.md#thread).** `session.transfer_window` lets a
   person move a terminal from one thread's session to another, and the id
   stays valid. Kiki has no rule for this. A binding would need to record
   both the block and the session, and treat a mismatch as drift.
3. **The launch nonce cannot travel in the environment.** Two options exist.
   The [launcher](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#pane-launcher) can send its `REX_BLOCK` to [`kkd`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kkd), which then checks through
   `process` and the OS that the caller is that block's child. Or the launch
   command can set variables with a wrapper, which puts the nonce in the
   argument list that other local [processes](../../../docs/reference/book/appendix-a-glossary.md#ext-process) can read.
4. **The server's environment reaches every terminal.** `kkd` must start the
   server with an environment it builds on purpose, and the [harness](../../../docs/reference/book/appendix-a-glossary.md#harness) must be
   started with `REX_*` removed, as it is with `HERDR_*` today.

Two existing rules matter more under Rex:

- Run the server with `--restore=false`. With restore on, a restarted server
  shows the same ids with different programs behind them.
- Check that Rex's own agent [hook](../../../docs/reference/book/appendix-a-glossary.md#ext-hook) is absent from the settings kiki launches a
  harness with. Kiki reserves the hook boundary.

### Remote access

[Rex](../../../docs/reference/book/appendix-a-glossary.md#rex)'s remote support is about viewing and control. A [Rex app](../../../docs/reference/book/appendix-a-glossary.md#rex-app) on a laptop can
show sessions that run on another machine. That fits kiki's existing plan,
where one host keeps the terminals, the [hooks](../../../docs/reference/book/appendix-a-glossary.md#ext-hook), and the [jj](../../../docs/reference/book/appendix-a-glossary.md#ext-jj) [workspace](../../../docs/reference/book/appendix-a-glossary.md#workspace).

It does not remove kiki's own limit. [`ProcessSupervisor`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) must inspect local
[processes](../../../docs/reference/book/appendix-a-glossary.md#ext-process) and file holders, so [`kkd`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kkd) still has to run on the machine that
runs the [agents](../../../docs/reference/book/appendix-a-glossary.md#ext-agent). Rex would carry the screen to another device. Kiki would
still need its own answer for commands and approvals from that device.

## Conclusion and follow-up

Recommendation, not a decision: [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex) is a sound base for kiki's terminal
runtime if two gates pass and one risk is accepted.

Gates that need the [Rex app](../../../docs/reference/book/appendix-a-glossary.md#rex-app) and a person:

1. **Viewing.** The Rex app can show a dedicated kiki server next to the
   user's own server. If it cannot, kiki would have to use the user's own Rex
   server, which D-0004 rejected for [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr) because it ties kiki to unrelated
   terminals.
2. **Focus.** With two apps attached, `client.perform` moves only the app
   that asked.

The risk: Rex is closed-source and changes quickly. Kiki could not fork it,
and every claim must be re-measured when the version changes. The mismatch
between the manual and the installed build over request keys shows why.

Other gates to measure before the book relies on them:

- real [Claude Code](../../../docs/reference/book/appendix-a-glossary.md#ext-claude-code) and [Codex](../../../docs/reference/book/appendix-a-glossary.md#ext-codex) sessions behind the [launcher](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#pane-launcher);
- Linux;
- the wire sequence numbers and the reconnect token;
- the server running under the user's [service manager](../../../docs/reference/book/appendix-a-glossary.md#ext-service-manager), and surviving the Rex
  app quitting or updating;
- whether a newer build has request keys.

If the owner confirms the switch, there are three next steps:

- a new decision record that supersedes D-0004;
- a rewrite of the terminal runtime chapter and its neighbors; and
- a new design for `kk attach`, `kk switch`, the sidebar, and the
  [overlay](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#overlay-tui).

## Evidence and reproduction

- Results and [API](../../../docs/reference/book/appendix-a-glossary.md#ext-api) surface: [2026-11-27 run](../../evidence/rex-terminal-runtime/2026-11-27/README.md).
- Probe: [rex_runtime_probe.py](../../tools/rex-runtime/rex_runtime_probe.py).
  It starts its own servers under a new `/tmp/rexp.*` directory and removes
  them and their [processes](../../../docs/reference/book/appendix-a-glossary.md#ext-process) when it ends. It reads the status of the user's
  default Rex server and sends it nothing else.
- Kiki's current contract: [Terminal runtime](../../../docs/reference/book/13-architecture/terminal-runtime.md),
  and the [Herdr](../../../docs/reference/book/appendix-a-glossary.md#ext-herdr) measurements in the [2026-11-16 revalidation](2026-11-16-herdr-jj-revalidation.md).
- [Rex](../../../docs/reference/book/appendix-a-glossary.md#rex) manual: [server API](https://www.superlogical.com/rex/docs/automate/server-api),
  [remote access](https://www.superlogical.com/rex/docs/linux/remote-access),
  [session restore](https://www.superlogical.com/rex/docs/features/session-restore),
  [agent skill](https://www.superlogical.com/rex/docs/automate/agent-skill).
  Read on 2026-11-27.
