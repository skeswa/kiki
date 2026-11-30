# Terminal runtime

Kiki hosts every [thread](../appendix-a-glossary.md#thread)'s terminals in [Rex](https://www.superlogical.com/rex/docs/installation), by Superlogical. Rex is a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer): a program that runs many terminals on a background server and keeps them alive while viewers come and go.

Rex owns the terminals themselves. That means the [PTYs](../appendix-a-glossary.md#ext-pty) ([pseudoterminals](https://en.wikipedia.org/wiki/Pseudoterminal), the operating-system objects that connect a program to a terminal), each terminal's screen state and [scrollback](../appendix-a-glossary.md#ext-scrollback), and the layout of each [Rex session](../appendix-a-glossary.md#rex-session). [`kkd`](../appendix-a-glossary.md#kkd), kiki's background program, remains a separate coordinator. What a person sees is drawn by the [kiki client](../appendix-a-glossary.md#kiki-client), a part of [`kk`](../appendix-a-glossary.md#kk).

This chapter defines how these programs meet. It covers:

- the [topology](#topology) (what runs where);
- the identities kiki records;
- the three modules that touch the runtime or the [operating system (OS)](../appendix-a-glossary.md#ext-os);
- the protocols for provisioning (setting up), restoring, and closing terminals.

[D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md) records the choice of Rex. It replaces the earlier choice of [Herdr](../appendix-a-glossary.md#ext-herdr) in [D-0004](https://github.com/skeswa/kiki/blob/main/journal/decisions/0004-use-herdr-as-terminal-runtime.md). The measurements behind this chapter are in the [Rex investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-27-rex-terminal-runtime.md).

The rules for kiki's behavior still live in [Invariants](../02-invariants.md) and [Threads](../03-threads.md). Rex does not make those promises itself. This chapter shows how kiki can keep them anyway.

**How this chapter labels Rex facts.** Rex is closed source, so kiki knows it only from the outside. Each claim about Rex carries one of three labels:

- **measured**: a probe (a small test program) ran it against the candidate build, the exact Rex version kiki tested, on an isolated server;
- **server document**: the server's own description of its [API](../appendix-a-glossary.md#ext-api) says so, and no probe ran it;
- **manual**: Rex's public manual says so, and nobody checked it against the build.

Anything else kiki needs from Rex is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate): a test that has to pass before kiki relies on the behavior. The table in [What exists, what kiki builds, what is unproven](#what-exists-what-kiki-builds-what-is-unproven) lists the gates.

## Ownership

This table says which program is responsible for each concern.

| Concern                                                                                                                                                                                                                                                                                                                                      | Owner                                                                                                              |
| -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Thread identity, [SQLite](https://www.sqlite.org/) (kiki's database), [lifecycle journals](../appendix-a-glossary.md#lifecycle-journal), [approvals](../04-authority.md#two-phase-foreground-approval), [follows](../appendix-a-glossary.md#follows), [sync intents](../appendix-a-glossary.md#sync-intent)                                  | [`kkd`](../appendix-a-glossary.md#kkd)                                                                             |
| Creating a [jj workspace](https://docs.jj-vcs.dev/latest/working-copy/), forgetting it, and deleting its directory                                                                                                                                                                                                                           | `kkd`, through [`JjBackend`](crates.md#internal-layout-inside-kkd)                                                 |
| [Harness](../appendix-a-glossary.md#harness) [launch gating](../appendix-a-glossary.md#launch-gate), exclusive [hooks](../appendix-a-glossary.md#ext-hook), readiness, [delivery and acknowledgement](../05-cascade.md#delivery-protocol)                                                                                                    | `kkd`, the [pane launcher](../appendix-a-glossary.md#pane-launcher), and the [harness adapter](harness-adapter.md) |
| OS process identity, [freeze](../appendix-a-glossary.md#freeze), [verified resume](../appendix-a-glossary.md#verified-resume), termination, inventory of [workspace holders](../appendix-a-glossary.md#holder)                                                                                                                               | `kkd`, through [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor)   |
| [PTYs](../appendix-a-glossary.md#ext-pty), terminal screen state, [scrollback](../appendix-a-glossary.md#ext-scrollback), and the layout of [Rex](../appendix-a-glossary.md#rex) sessions (windows and blocks)                                                                                                                               | Rex                                                                                                                |
| Everything a person sees: drawing the terminals, the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [client bar](../appendix-a-glossary.md#client-bar), the [overlay](../appendix-a-glossary.md#overlay-tui), [toasts](../appendix-a-glossary.md#toast) (pop-up notices), approval cards, and sending keys and mouse events | the kiki client, part of [`kk`](../appendix-a-glossary.md#kk)                                                      |
| Which terminal a human is looking at                                                                                                                                                                                                                                                                                                         | each kiki client; requested through [`TerminalClient`](#terminalclient)                                            |

The last two rows are the only ones that involve a [kiki client](../appendix-a-glossary.md#kiki-client), the program a person runs to look at the server's terminals. Every other row works with no client attached. See [Topology](#topology).

Kiki uses Rex only from the outside, as a separate program. It uses three parts of Rex:

- the `rex` executable, only to start the server;
- the `rex.control.v1` [API](../appendix-a-glossary.md#ext-api), with its companion data stream. Both are [WebSocket](https://en.wikipedia.org/wiki/WebSocket) connections on the server's local [socket](https://en.wikipedia.org/wiki/Unix_domain_socket). A WebSocket is a long-lived connection that carries messages in both directions;
- a configuration file, `init.lua`, that kiki generates.

Kiki links no Rex code. Kiki does not use Rex's Lua scripts, its block plugins, `rex skill`, its [Tailscale](../appendix-a-glossary.md#ext-tailscale) support, or `rex hosts`.

**The dependency carries a risk.** Rex is closed source and in preview. There is no stable release. Kiki cannot read it, and kiki cannot fork it (keep a changed copy of its code). So every claim in this chapter must be measured again whenever the pinned Rex version (the fixed version kiki allows) changes. One example shows why: the manual describes a request key, a value that lets a server spot a repeated request. The candidate build does not have one. See [Provisioning](#provisioning).

## Topology

The diagram shows the pieces and which module connects them.

```mermaid
flowchart TB
    subgraph server ["dedicated Rex server — one per user — its own socket, state directory, and init.lua"]
        direction LR
        subgraph g1 ["Rex session = terminal group for thread auth"]
            direction TB
            a1["agent pane (a block)<br/>pane launcher → harness"]
            s1["shell pane (v1.x)<br/>pane launcher → $SHELL"]
            u1["user panes: other blocks and windows<br/>observed, never recreated"]
        end
        subgraph g2 ["terminal group for thread billing"]
            direction TB
            a2["agent pane"]
        end
    end
    kkd["kkd"] -- "TerminalRuntime: provision, observe, close" --> server
    kkd -- "ProcessSupervisor" --> os["OS processes and workspace holders"]
    kk["kiki client: kk attach in a caller's terminal"] -- "Rex control and data connections: draw, type, resize" --> server
    kk -- "TerminalClient: AttachClient, RequestFocus" --> kkd
    def["the user's own Rex server"] ~~~ server
```

- **One dedicated server.** Kiki runs one Rex server per user. This is the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server).
  - It is separate from the user's own Rex server in four ways: its process, its [socket](../appendix-a-glossary.md#ext-unix-socket), its state directory, and its configuration file.
  - [Rex](../appendix-a-glossary.md#rex) can move all of its state to a directory the caller names. So kiki shares no directory with the user's other Rex use.
  - A server started this way runs beside the user's own Rex server and does not disturb it (measured).
- **Rex's object model.** A Rex _session_ holds _windows_. A window is a tab. A window holds _blocks_. A block is one terminal, shown as a [pane](../appendix-a-glossary.md#ext-pane).
  - In this book the word "session" alone could mean an OS session, a [harness](../appendix-a-glossary.md#harness) session, or a [Rex session](../appendix-a-glossary.md#rex-session). So this book always writes "Rex session" for the Rex object.
- **Zero clients is normal.** The dedicated server runs with zero attached clients. kiki is [headless](../appendix-a-glossary.md#headless): it works with no user interface attached and with no human present.
  - In this book a "client" is a viewer: a kiki client or a [Rex app](../appendix-a-glossary.md#rex-app). [`kkd`](../appendix-a-glossary.md#kkd) holds its own [control connection](#observation-and-presentation) to the server. That connection is not a viewer.
  - No lifecycle step needs a client. Creation, provisioning, the [ready handshake](../appendix-a-glossary.md#ready-handshake), [cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery, close, reopen, restart, and every [repair plan](../appendix-a-glossary.md#repair-plan) run the same way with nobody attached.
  - No safety proof needs a client. [Freeze](../appendix-a-glossary.md#freeze), the [holder scan](../appendix-a-glossary.md#holder), the [final proof](../appendix-a-glossary.md#final-proof), [verified exit](../appendix-a-glossary.md#verified-exit), and the [orphan scan](../appendix-a-glossary.md#orphan-scan) read the runtime's snapshot and the OS. None of them reads a screen.
  - A pane's [PTY](../appendix-a-glossary.md#ext-pty) and its [processes](../appendix-a-glossary.md#ext-process) exist whether or not anyone is viewing the pane. With no viewer, a terminal is 80 columns by 24 rows and has no [owner](#native-and-custom-ui) (measured).
  - A client is a view. [`kk attach`](../09-commands.md#kk-attach) opens one, and [`kk switch`](../09-commands.md#kk-switch) moves one. Those are the only two commands that need a client.
  - Everything a view shows is also printed by a [`kk`](../appendix-a-glossary.md#kk) command [with `--json`](../09-commands.md#output-for-scripts).
- **One terminal group per [thread](../appendix-a-glossary.md#thread).** A **[terminal group](../appendix-a-glossary.md#terminal-group)** is kiki's name for the per-thread terminal home. With Rex it is one Rex session.
  - In this book, the word "[workspace](../appendix-a-glossary.md#workspace)" with nothing in front of it always means a [jj](../appendix-a-glossary.md#ext-jj) workspace.
  - The terminal object is written "Rex session" or "terminal group".
- **Role panes.** Inside the Rex session's first window, kiki provisions panes by role. A pane set up this way is a [role pane](../appendix-a-glossary.md#role-pane). Each role pane is one block.
  - The roles are `agent`, `shell` ([v1.x](../appendix-a-glossary.md#v1-x-polish), on by default), and [`ui`](../appendix-a-glossary.md#ui-role-pane) (v1.x, optional).
  - `agent` is the only [required role](../appendix-a-glossary.md#required-role). Provisioning fails without it. A missing `shell` or `ui` launcher is a warning.
  - Every role pane's direct PTY child is the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher). "Direct PTY child" means the first program the terminal starts.
  - Any other block or window in the Rex session is a [`user` pane](../appendix-a-glossary.md#user-pane). That includes a block created outside any window (a "detached" block) and a block in a floating layer. Kiki never recreates a `user` pane. But [close](../03-threads.md#close) observes and accounts for every process in it.
- **Viewers.** Two kinds of program can show the server's terminals.
  - The [kiki client](../appendix-a-glossary.md#kiki-client) is `kk attach`. It draws in the caller's own terminal and needs no Rex app. See [Native and custom UI](#native-and-custom-ui).
  - The [Rex app](../appendix-a-glossary.md#rex-app) is Rex's own viewer. A person may point it at the dedicated server's socket. It is optional. Kiki never needs one and never moves one.

### Starting and addressing the server

Only [`kkd`](../appendix-a-glossary.md#kkd) starts the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server). It runs this command:

```
rex --autostart=false server run
    --listen unix://<rex_dir>/server.sock
    --state-dir <rex_dir>/state
    --config <rex_dir>/init.lua
    --restore=false
    --max-sessions 0 --max-blocks 0
```

- `<rex_dir>` comes from [`[paths] rex_dir`](../11-configuration.md#path-keys). Its default is `<user_state_dir>/rex/`.
- The executable comes from [`[terminal] rex_bin`](../11-configuration.md#terminal-keys). Its default is `rex` on the `PATH` (the list of folders to search for programs) that `kkd` builds for the server. On macOS, if that is absent, `kkd` uses the copy inside `/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/`.
- Both keys are user-config-only: only the [user config file](../11-configuration.md#keys-that-only-the-user-config-file-can-set) can set them.
- `--restore=false` tells [Rex](../appendix-a-glossary.md#rex) to save nothing and to restart empty (measured). See [Runtime changes are reconciliation](#runtime-changes-are-reconciliation).
- `--max-sessions 0 --max-blocks 0` removes Rex's limits. Without them a server allows 64 [Rex sessions](../appendix-a-glossary.md#rex-session) and 1024 blocks (server document).
- Rex needs no session name to select the server. The socket path is the address.

Kiki never uses Rex's autostart (its option to start a server by itself), `rex server start`, or `rex server install`. Every `rex` command kiki runs passes `--autostart=false`. So kiki can never start, or connect to, a server by accident.

**The socket path has a length limit.** A [Unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket) path may be only so long: 104 bytes on macOS. A Rex server given a longer path exits with an error (measured). So before it starts anything, `kkd` checks that `<rex_dir>/server.sock` fits the platform's limit. If it does not, `kkd` fails with an error that names the limit.

**The server's environment.** Rex has no per-terminal [environment](https://en.wikipedia.org/wiki/Environment_variable) option. Every program in every [pane](../appendix-a-glossary.md#ext-pane) inherits the server's whole environment (measured). So `kkd` starts the server with an environment that it builds on purpose:

- It is the user's login baseline, the basic variables of a login: `HOME`, `USER`, `SHELL`, `PATH`, and locale (language and region).
- It holds no `REX_*` variable.
- It is not the environment of whatever terminal happened to run the first [`kk`](../appendix-a-glossary.md#kk).

Kiki **must not** redirect the [XDG base-directory](https://specifications.freedesktop.org/basedir-spec/latest/) variables. These variables tell programs where to keep configuration and state. Because panes inherit the server's environment, every [shell](../appendix-a-glossary.md#ext-shell), [jj](../appendix-a-glossary.md#ext-jj), git, and gh in every [thread](../appendix-a-glossary.md#thread) would then read its configuration from the wrong place. Kiki has no need to redirect them: the command above already places all of Rex's state.

Rex adds a few variables of its own to each program: `REX_BLOCK` (the id of the terminal's [block](#topology)) and `REX_BIN_DIR`. It also puts its own directory first on `PATH`. It does not set `REX_SERVER` or `REX_SESSION` on a server started this way (all measured).

- **Generated configuration.** The file is `<rex_dir>/init.lua`. ([Lua](https://www.lua.org/) is the small scripting language Rex uses for its configuration.)
  - `kkd` regenerates it immediately before every server start. Hand edits are overwritten.
  - In v1 the file is empty apart from a comment. It defines no key bindings, no actions, and no resume trust rules (rules that let Rex start a program again).
  - So Rex never relaunches a program on kiki's server. Rex's resume feature starts a program again only when a trust rule in `init.lua` allows it (manual), and kiki writes none.
  - Restore is turned off by the command-line flag, not by this file. So a damaged file cannot turn restore back on.
  - The user's own Rex configuration is never read or changed.

- **Placement.** The server must outlive two things: the terminal application, and `kkd` itself.
  - On macOS, a server that lives inside the terminal application's [launchd](https://en.wikipedia.org/wiki/Launchd) job dies when that application quits. (launchd is the macOS [service manager](../appendix-a-glossary.md#ext-service-manager), the system program that starts and restarts background programs.)
  - So `kk` sets up `kkd` as a launchd user agent. (That is launchd's name for a per-user background job. It is not a coding agent.) On Linux it uses a [systemd](https://en.wikipedia.org/wiki/Systemd) user unit, the Linux equivalent. (A unit is one job that the service manager runs.)
  - `kk` does not [fork](../appendix-a-glossary.md#ext-fork) `kkd` from the terminal. "Fork" here means start it as a child of the terminal.
  - `kkd` does not run the server as a child inside its own service-manager unit either. A service manager may stop everything in a unit when the unit's main program stops. That would end every agent each time `kkd` crashed, restarted, or was upgraded.
  - Instead, `kkd` asks the service manager to start the server as its own unit. On macOS that is a separate launchd job. On Linux it is a separate transient systemd user unit. ("Transient" means created at run time, with no unit file on disk.)
  - A `kkd` crash, restart, or upgrade **must not** stop the server. This is a proof gate, one of the [acceptance gates](../appendix-a-glossary.md#acceptance-gate). The test kills `kkd` under each real service manager and checks that the server and the agents keep running.
  - The server **must** also keep running when a [Rex app](../appendix-a-glossary.md#rex-app) quits or updates itself. This is a gate too. It matters most when `rex_bin` is the copy inside the Rex app.
  - After a reboot or a login, the service manager does not start the server unit by itself. Only `kkd` comes back automatically. `kkd` starts the server on demand, the next time a command needs it, such as [`kk new`](../09-commands.md#kk-new), [`kk attach`](../09-commands.md#kk-attach), or a `restart-terminal` plan.
  - **No graphical login.** On macOS reached over Secure Shell ([SSH](../appendix-a-glossary.md#ext-ssh)) with no graphical login, the per-user graphical launchd domain does not exist. (A launchd domain is a group of services that launchd keeps apart. This one belongs to a person logged in at the screen.) `kkd` and the server job then run in launchd's per-user domain that is not tied to a graphical login. This is an unproven gate: the kill-`kkd` test must pass in that domain.
  - **No service manager.** Many containers and continuous-integration ([CI](../appendix-a-glossary.md#ext-ci)) runners have no per-user service manager. There the operator runs [`kkd --foreground`](../09-commands.md#hosts-with-no-user-service-manager) under their own supervisor (a program that keeps another one running). `kkd` then starts the server as a detached process in its own [OS session](../appendix-a-glossary.md#ext-session). The same proof is a gate for this mode: kill `kkd`, and the server and the agents must keep running. This gate is unproven. A platform mode that fails it is unsupported. See [Daemon](daemon.md#lifecycle).
- **Start record.** A [`terminal_servers`](schema.md#tables) row is in one of four states: `Starting | Open | Unverified | Ended`. Before it [spawns](../appendix-a-glossary.md#ext-fork) a server, `kkd` writes a row in state `Starting`. It moves the row to `Open` once it has verified the server's identity (see "Recognising the server" below).
  - So a `kkd` crash between the spawn and the first connection is recoverable. On restart, `kkd` finds the `Starting` row and connects to `<rex_dir>/server.sock`. It then either completes the row from the identity it reads or marks the start as failed. After a failed start it does not start again at once. It starts a server on demand, the next time a command needs one.
  - A Rex server that is killed outright leaves its socket file behind (measured). A socket file that no process answers on is not a server. Before a start, `kkd` removes such a file from `<rex_dir>`, after it has checked that no process is listening on it.
- **Attaching.** `kk attach` asks `kkd` to ensure the server is running, through [`EnsureTerminalServer`](grpc.md#terminal-server). Then the [kiki client](../appendix-a-glossary.md#kiki-client) connects to the server's socket itself, as a Rex client. It never runs a `rex` command that could start a server.
  - Attaching is optional. The server starts with no client, and no command waits for one.
  - `kk attach` needs a terminal of its own, because it draws one. It works over SSH. Without a terminal it fails and says so.
- **Verification.** `kkd` checks the server before using it.
  - Kiki pins (fixes in advance) a [supported range of Rex versions](../11-configuration.md#supported-rex-versions) and a supported range of control [API](../appendix-a-glossary.md#ext-api) revisions. The candidate is `0.1.0-preview.25`, API revision 24.
  - On every connection, `kkd` sends its pinned revision in the `hello` message. It then checks `server.version` and the revision the server agreed to in its `welcome` reply.
  - An unsupported server is not used. Terminal lifecycle commands fail with an error that names the version found and the version required. Nothing is corrupted, and existing threads keep their recorded state.
  - `kkd` records the [server instance](../appendix-a-glossary.md#server-instance).

- **Recognising the server.** Rex's `server.status` reports an `instance_id`, the server's `pid`, and `started_at`. The `instance_id` changes on every restart (measured). Kiki's `server_instance_id` is that `instance_id`. But `kkd` accepts it only when two checks pass:
  - the `(pid, start_time)` of the socket peer, the program at the other end of the socket, is the process `kkd` started, as read from the OS; and
  - `server.status.pid` equals that [pid](../appendix-a-glossary.md#ext-process).

  A server that fails either check is one `kkd` did not start. Such a server is unverified, because its flags and configuration are unknown. It may be running with restore on.
  - `kkd` then ends the old row. That ends the old row's [bindings](../appendix-a-glossary.md#terminal-binding) and raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) for each affected thread. `kkd` records the new peer in a row in state `Unverified`.
  - `kkd` provisions nothing on an unverified server.
  - The fix is the approved [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) plan. After it, each thread is brought back with [`restart-terminal`](../appendix-a-glossary.md#restart-terminal).
  - An instance change where `kkd` itself started the new server is different. One example is a start after a server crash. That server gets an `Open` row, and each thread needs only `restart-terminal`.

- **Replacing the server.** `replace-terminal-server` is the one plan that stops a running dedicated server. It is user-scoped (it acts for the whole user), not thread-scoped, because one server hosts every thread's terminals. It is applied with [`kk repair --server`](../09-commands.md#the-terminal-server-replace-terminal-server).
  - Stopping the server ends every program in it (measured, for `server.stop`). So the plan lists every thread and every process that the replacement stops.
  - It needs a one-shot approval. That is a [`HumanApproval`](../appendix-a-glossary.md#human-approval) or, under an activated [automation policy](../appendix-a-glossary.md#automation-policy), a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval). [Authority](../04-authority.md#policyapproval) owns the rule that either one satisfies every "one-shot approval" and every "approved plan" in this chapter.
  - Its plan always carries the [risk label](../appendix-a-glossary.md#risk-label) `server-wide`. A risk label names one kind of harm a plan carries. A policy rule allows a plan only if it accepts every label on it. See [Authority](../04-authority.md#risk-labels).
  - It stops the old server with [verified exit](../appendix-a-glossary.md#verified-exit) and ends its row, whether that row was `Open` or `Unverified`. Then it starts a new one through the normal start path above.
  - The new server is a new [server instance](../appendix-a-glossary.md#server-instance) with an `Open` row. It is empty. Every binding of the old instance has ended, and each affected thread raises `TerminalMissing`. Each one is then brought back with `restart-terminal`.
- **Changed server settings.** Two settings choose which server `kkd` runs and where its files are: `[terminal] rex_bin` and `[paths] rex_dir`. If one of them changes while an instance is open, `kkd` does not start a second server.
  - It keeps the old server running.
  - It reports that a change is pending.
  - The change takes effect only through `replace-terminal-server`.

Kiki never runs `rex skill setup`. That command installs a Rex skill and a [session-start hook](../appendix-a-glossary.md#ext-hook) into [Claude Code](../appendix-a-glossary.md#ext-claude-code) and [Codex](../appendix-a-glossary.md#ext-codex) (manual). The pre-tool boundary (the moment before a tool runs) belongs to kiki alone. The [exclusive-hook proof](harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) checks a managed [harness](../appendix-a-glossary.md#harness)'s launch settings for any Rex hook entry. Kiki never reads or changes the configuration or terminals of the user's own Rex server.

A launch is explicit about what Rex lets a caller state: the program, its arguments, and its [working directory](https://en.wikipedia.org/wiki/Working_directory). Kiki passes all three in the provisioning call for each [role pane](../appendix-a-glossary.md#role-pane). Rex has no way to state a pane's environment, so the [pane launcher](../appendix-a-glossary.md#pane-launcher) sets the thread's variables itself. See [Provisioning](#provisioning).

## Identity

A [thread](../appendix-a-glossary.md#thread)'s terminal presence is a ladder of separate identities. Each rung is recorded separately. No lower rung can stand in for a higher one.

In the table, "Authority" means the one source kiki trusts for that identity.

| Identity              | What it is                                                                                                                                                    | Lifetime                                                                                                                          | Authority                                                                                                                                                                      |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `thread_id`           | kiki's stable identity                                                                                                                                        | the thread                                                                                                                        | kiki [SQLite](../appendix-a-glossary.md#ext-sqlite)                                                                                                                            |
| `server_instance_id`  | one lifetime of the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) process: [Rex](../appendix-a-glossary.md#rex)'s `instance_id`          | until that process exits                                                                                                          | Rex's `server.status`, accepted only with the [socket](../appendix-a-glossary.md#ext-unix-socket) peer identity `(pid, start_time)`, checked on each connection                |
| `terminal_binding_id` | one provisioned [terminal group](../appendix-a-glossary.md#terminal-group) for one thread on one [server instance](../appendix-a-glossary.md#server-instance) | until it is closed or replaced, its server instance ends, or its `agent` [launcher](../appendix-a-glossary.md#pane-launcher) dies | kiki's [journal](../appendix-a-glossary.md#lifecycle-journal), proven by launcher handshakes                                                                                   |
| Rex refs              | [Rex session](../appendix-a-glossary.md#rex-session), window, and block ids (`session:<uuid>`, `window:<uuid>`, `block:<uuid>`)                               | never reused (server document); the same ids can return on a server with restore on                                               | none: a locator valid only within one `server_instance_id`                                                                                                                     |
| role                  | `agent`, `shell`, or [`ui`](../appendix-a-glossary.md#ui-role-pane)                                                                                           | the claiming process's life                                                                                                       | the launcher's [gate](../appendix-a-glossary.md#launch-gate) claim, bound to the claiming process identity; never [pane](../appendix-a-glossary.md#ext-pane) position or label |
| process identity      | `(pid, start_time)` with OS session and process-group ids                                                                                                     | one OS process                                                                                                                    | the OS, read by [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor)                                                              |
| `agent_session_id`    | one managed [harness](../appendix-a-glossary.md#harness) incarnation                                                                                          | one harness process                                                                                                               | the ready handshake                                                                                                                                                            |
| `harness_session_id`  | the harness's resumable conversation; see [Two session ids](harness-adapter.md#two-session-ids)                                                               | may span incarnations                                                                                                             | the harness                                                                                                                                                                    |

In [kiki's records](schema.md#terminals-and-processes), `group_ref` is the Rex session id, `tab_ref` is the window id, and `pane_ref` is the block id. Rex has no second per-terminal id, so kiki records none.

Some terms from the table:

- A **locator** is a value that helps kiki find something and proves nothing about it.
- A **pid** is a [process id](https://en.wikipedia.org/wiki/Process_identifier), the number the OS gives a running program. The OS reuses pids, so kiki pairs a pid with the process's start time.
- **Socket peer process identity** is what the OS reports about the program on the other end of a [Unix domain socket](https://en.wikipedia.org/wiki/Unix_domain_socket). See [socket peer credentials](https://man7.org/linux/man-pages/man7/unix.7.html).
- An **OS session** and a **[process group](https://en.wikipedia.org/wiki/Process_group)** are the OS's ways of grouping related processes, such as everything started from one terminal.
- A **[terminal binding](../appendix-a-glossary.md#terminal-binding)** is kiki's record that a terminal group belongs to a thread.
- An **[incarnation](../appendix-a-glossary.md#incarnation)** is one run of a harness process that kiki manages.
- The **[ready handshake](../appendix-a-glossary.md#ready-handshake)** is the report that proves a harness started with kiki's settings.

Rules that follow from the ladder:

- **A Rex ref means something only together with the `server_instance_id` it was read under.**
  - Rex's own document says an id never changes and is never reused. An id alone still proves nothing.
  - On a server with restore on, a restarted server brings back the same Rex session and block ids, running the user's login [shell](../appendix-a-glossary.md#ext-shell) instead of the original command (measured). The id is the same and the program behind it is not.
  - A person can move a window to another Rex session. Its blocks keep their ids, and their programs keep running (measured). So a block id does not prove which Rex session, or which thread, a pane belongs to.
  - A matching ref on a different instance is a coincidence, not a binding.
- **Presentation is not identity.** Labels, [working directories](../appendix-a-glossary.md#ext-working-directory), program status, pane titles, and pane placement are presentation.
  - Any connection to the server's socket can do everything the server can (manual). That includes any process inside a pane.
  - Any program in a terminal can print a status or notice [escape sequence](https://en.wikipedia.org/wiki/ANSI_escape_code), and Rex turns it into an event (measured).
  - Two Rex sessions may share a label (measured).
  - These values **may** help a human or seed a [repair plan](../appendix-a-glossary.md#repair-plan)'s display.
  - They never bind a thread, authorize a mutation (a change), or prove that a directory is safe to delete.
- **A role belongs to the process identity that claimed it.**
  - That identity survives when the `shell` or `ui` launcher replaces itself with the shell or UI program.
  - The identity ends when that process ends.
  - A pane with no live claiming process has no role, whatever its id or label says. It is a [`user`](../appendix-a-glossary.md#user-pane) pane.
  - `user` is the absence of a role, not a role.
- **A process identity is trusted only as far as it was checked.**
  - Kiki accepts a pane's root process only when its parent is the current server process.
  - Kiki sends a [signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>) (a short OS message such as "stop" or "die") to a process only after re-reading its identity.
  - Kiki terminates a process only while that process is stopped and re-verified. Where the OS offers a process handle, kiki terminates through it. A [process handle](https://man7.org/linux/man-pages/man2/pidfd_open.2.html) is a reference that keeps pointing at the same process even if its pid is reused.
- **Entering `Active`, the [lifecycle state](../appendix-a-glossary.md#thread-lifecycle-states) of a working thread, needs three things:**
  - a current binding on the current server instance;
  - a live `agent` role launcher;
  - a ready handshake from the incarnation that launcher started.
- **Staying `Active`** needs the binding and the live `agent` launcher. The existence of a Rex session, window, or block proves none of these.
- **The `agent` launcher outlives incarnations.**
  - When the harness exits, the incarnation is retired without acknowledgement. (Kiki marks that run as ended and acknowledges no delivery.) Then [`AgentStatus`](../appendix-a-glossary.md#agentstatus) becomes `Crashed`. (`AgentStatus` is the [harness adapter](harness-adapter.md#agent-status)'s status value for an [agent](../appendix-a-glossary.md#ext-agent).)
  - The role, the binding, and the lifecycle state are unchanged. No surface shows the agent as working.
  - Only three things end the `agent` role and raise [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing): the end of the launcher itself, the end of its binding, or the end of its server instance.
- **An empty Rex session is normal.** When a program exits, Rex closes its block and its window. The Rex session stays, with no windows (measured).
  - So a terminal group can exist and be empty. In a group with only an agent pane, the launcher's exit leaves an empty Rex session behind.
  - `TerminalMissing` is decided by the absence of a live `agent` role. It is never decided by whether the container exists.
  - A Rex session whose binding ended is an [unbound container](../appendix-a-glossary.md#unbound-container), whether it is empty or not.
- **A moved [role pane](../appendix-a-glossary.md#role-pane) is drift (an unexpected difference), never a new home.** If a role pane's block is found in a different Rex session than the one its binding names, [`kkd`](../appendix-a-glossary.md#kkd) raises [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved). Kiki never adopts the new location. See [Moved windows](#moved-windows).

## Three modules

Three modules face the runtime and the OS. Each is described below as a [Rust trait](https://doc.rust-lang.org/book/ch10-02-traits.html), a named list of functions that each implementation provides.

Each module has two implementations: the production [adapter](../appendix-a-glossary.md#ext-adapter), used for real work, and an in-process [fake](../appendix-a-glossary.md#fake). The [fast end-to-end tests](../14-testing.md#fakes) use the `TerminalRuntime` and `TerminalClient` fakes in place of Rex. They use the `ProcessSupervisor` fake only for a case that real processes cannot show on demand. Running both through the same interface tests whether implementations can be swapped without changing their callers.

[Harness](../appendix-a-glossary.md#harness) safety and delivery are deliberately not in any of the three. They stay with the [harness adapter](harness-adapter.md) and the [cascade](../appendix-a-glossary.md#cascade-reconciliation) protocol.

### `TerminalRuntime`

[`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime) lives in [`kkd`](../appendix-a-glossary.md#kkd). It does three jobs:

- It starts and observes the server.
- It provisions and closes [terminal groups](../appendix-a-glossary.md#terminal-group).
- It publishes presentation: the [labels](../appendix-a-glossary.md#runtime-label) a person sees in Rex.

It reports observations. It never claims [agent](../appendix-a-glossary.md#ext-agent) readiness, process absence, or delivery.

```
trait TerminalRuntime {
    fn ensure_server(&self) -> Result<ServerInstance>;
    fn capabilities(&self) -> RuntimeCapabilities;
    fn provision(&self, plan: &ProvisionPlan) -> Result<ProvisionObservation>;
    fn snapshot(&self) -> Result<RuntimeSnapshot>;
    fn subscribe(&self) -> Result<EventStream>;
    fn fence(&self, group: &GroupHandle) -> Result<Fence>;
    fn close_group(&self, group: &GroupHandle) -> Result<CloseRequested>;
    fn publish(&self, group: &GroupHandle, presentation: &Presentation) -> Result<()>;
}
```

The [trait](../appendix-a-glossary.md#ext-rust) has no `notify` function. [Rex](../appendix-a-glossary.md#rex) has no [toast](../appendix-a-glossary.md#toast) [API](../appendix-a-glossary.md#ext-api). Notices reach people by other routes; see [Observation and presentation](#observation-and-presentation).

- **`RuntimeCapabilities`.** The [adapter](../appendix-a-glossary.md#ext-adapter) works out this value from two things the server reports: the API revision it agreed to, and its list of methods (`help.all`).
  - Rex accepts request parameters it does not know, with no error (measured). So an adapter **must** never detect a feature by sending it and seeing no error.
- **Handles.** `GroupHandle` and every [pane](../appendix-a-glossary.md#ext-pane) handle carry the [`server_instance_id`](#identity) they were observed under. (A handle is a value that stands for one group or pane.) A handle from another instance is rejected before any call is made.
- **`provision`** is one `session.create` call. It is [atomic](../appendix-a-glossary.md#ext-atomic) at the runtime: Rex makes every pane or none (measured). It is not [idempotent](https://en.wikipedia.org/wiki/Idempotence), and it says so. (An idempotent call can be repeated safely with the same result.) A lost reply may have created a [Rex session](../appendix-a-glossary.md#rex-session). The exactly-once effect comes from the protocol in [Provisioning](#provisioning).
- **`snapshot`** is the only runtime observation that kiki treats as final, and it is not atomic. That is, it is not taken at one single instant. (It is not a jj snapshot.)
  - It is `session.list`, then for each Rex session `session.view` and `session.list_blocks`, then `terminal.process` for each block.
  - `session.list_blocks` is the only call that lists a detached block (one outside any window). `session.view` leaves it out (measured).
  - `ProcessSupervisor` then re-reads every reported [pid](../appendix-a-glossary.md#ext-process) from the OS.
  - Rex lists blocks in floating layers like other blocks (server document).
  - One case is unproven. A [Rex app](../appendix-a-glossary.md#rex-app) can close a block with an "undo" option that keeps the block running, hidden, for about a minute (server document). Whether such a block still appears in `session.list_blocks` is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate). Until it passes, kiki's own [OS scans](#process-supervision) are what stand between a hidden block and a deletion.
  - A snapshot does not depend on any client being attached.
- **`subscribe`** yields wake-up hints only: each event tells `kkd` to look again.
- **`fence`** stops layout changes for a while. It exists only where the runtime advertises [`mutation_fence`](../appendix-a-glossary.md#mutation-fence). It returns a guard, a value that keeps the fence up. Dropping (discarding) the guard releases the fence. The candidate Rex build has no such feature, so `RexRuntime` reports `mutation_fence` as false. Callers then use [drift detection](#process-quiescence-proof) instead.
- **`close_group`** is `session.destroy`. It returns `CloseRequested`. That reply says only that the request was made. It does not say how the close ended.
  - Rex's reply does not establish that any process exited.
  - Rex's own close is strong: it sends a [hangup](../appendix-a-glossary.md#ext-hangup), and about one second later the program is gone even if it caught or ignored the hangup (measured). But Rex gives no receipt, and a process that moved to its own OS session, as a [daemon](../appendix-a-glossary.md#ext-daemon) does, survives `session.destroy` (measured).
  - So kiki ends and verifies every process itself first. The destroy call is cleanup.

`RuntimeCapabilities` includes at least these values. Callers decide what to do from them, never from a version string.

| Capability            | Value with the candidate Rex build | Meaning                                                                     |
| --------------------- | ---------------------------------- | --------------------------------------------------------------------------- |
| `direct_argv_launch`  | true                               | A pane's program is started directly, with exact arguments                  |
| `atomic_provision`    | true                               | One call creates the whole terminal group, or nothing                       |
| `server_instance_id`  | true                               | The server reports an identity that changes on every restart                |
| `mutation_fence`      | false                              | The server can stop layout changes during a freeze                          |
| `request_keys`        | false                              | A repeated create call with the same key creates nothing new                |
| `termination_receipt` | false                              | A close reply proves which processes exited                                 |
| `live_handoff`        | false                              | Processes can move to a new server process and be re-proven; unsupported v1 |

There is no focus capability. [Caller-local focus](#caller-local-focus) needs nothing from the runtime.

### `TerminalClient`

[`TerminalClient`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) lives in [`kk`](../appendix-a-glossary.md#kk), because focus belongs to a viewer and not to the [daemon](../appendix-a-glossary.md#ext-daemon). It performs caller-local navigation with an explicit caller identity. "Caller-local" means it moves only the [kiki client](../appendix-a-glossary.md#kiki-client) that issued the command.

```
trait TerminalClient {
    fn caller(&self) -> Result<CallerClient>;
    fn focus(&self, caller: &CallerClient, target: &PaneTarget) -> Result<FocusOutcome>;
    fn attach(&self, initial: Option<&PaneTarget>) -> Result<()>;
    fn focus_all_clients(&self, target: &PaneTarget) -> Result<()>;
}
```

The production implementation has two halves: the kiki client itself, and a [relay](../appendix-a-glossary.md#ext-relay) in [`kkd`](../appendix-a-glossary.md#kkd). The relay uses two [gRPC](../appendix-a-glossary.md#ext-grpc) calls, [`AttachClient` and `RequestFocus`](grpc.md#switch-and-attach). It needs no capability from [Rex](../appendix-a-glossary.md#rex).

- `attach` opens a kiki client in the caller's terminal. The client registers with `kkd` through `AttachClient` and connects to the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server).
  - It starts on `initial` when one is given. Each kiki client keeps its own view in its own process, so placing one client never moves another.
- `caller` resolves which registered kiki client issued the command. With no client attached, there is none to resolve.
- `focus` asks that client, and no other, to move itself. `FocusOutcome` is `Focused` or [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient).
- `focus_all_clients` is the explicitly global operation behind [`kk switch --all-clients`](../09-commands.md#moving-every-client). Nothing else calls it.
- This [trait](../appendix-a-glossary.md#ext-rust) is the only one of the three that needs a client. No lifecycle step or proof depends on it. `kkd`'s part is a relay: it passes a focus request to a registered client and changes no terminal and no [durable](../appendix-a-glossary.md#ext-durable) state.
- A `PaneTarget` carries the `server_instance_id` and the server's peer `(pid, start_time)` as well as the Rex refs (see [Identity](#identity)). So a kiki client verifies that it is talking to the instance the target was issued for, before it acts.

The contract is in [Caller-local focus](#caller-local-focus).

### `ProcessSupervisor`

[`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) lives in [`kkd`](../appendix-a-glossary.md#kkd) and faces the local OS, not [Rex](../appendix-a-glossary.md#rex). It owns:

- process identity;
- the inventory of descendants ([child processes](../appendix-a-glossary.md#ext-child-process), their children, and so on) and of [holders](../appendix-a-glossary.md#holder);
- [freeze](../appendix-a-glossary.md#freeze);
- [verified resume](../appendix-a-glossary.md#verified-resume);
- termination.

```
trait ProcessSupervisor {
    fn inventory(&self, roots: &[ProcessIdentity], workspace: &Path) -> Inventory;
    fn freeze(&self, roots: &[ProcessIdentity], workspace: &Path, journal: &mut FreezeJournal) -> FreezeResult;
    fn reprove(&self, frozen: &FrozenSet) -> ProofResult;
    fn resume(&self, frozen: &FrozenSet) -> ResumeResult;
    fn terminate(&self, recorded: &[ProcessIdentity]) -> ExitResult;
    fn survivors(&self, recorded: &[ProcessIdentity], workspace: &Path) -> Survivors;
}
```

- **Every result carries evidence:** the identities sampled, the samples compared, and the holders found.
- **Every result type has an `Unknown` outcome.**
  - `Unknown` always preserves files.
  - `Unknown` always names each offending process by [pid](../appendix-a-glossary.md#ext-process) and command line, together with the step that would clear it.
  - A bare "unknown" is not an acceptable result.
- **`freeze` [writes ahead](../appendix-a-glossary.md#ext-write-ahead) through its journal.** It records what it is about to do before it does it.
- **The `FrozenSet`** owns the armed (started) filesystem watch. It can be rebuilt from [journaled rows](schema.md#terminals-and-processes).

The algorithms are in [Process supervision](#process-supervision).

A Rex reply is never an input to these proofs, with one exception. A reply may be one source of root process ids. The supervisor re-reads those ids from the OS before trusting them.

## Provisioning

Provisioning means creating a thread's [terminal group](../appendix-a-glossary.md#terminal-group) and starting kiki's pane launcher in each [role pane](../appendix-a-glossary.md#role-pane).

Provisioning is one `session.create` call. The call names every role pane in its `initial_windows` parameter. [Rex](../appendix-a-glossary.md#rex) creates the [Rex session](../appendix-a-glossary.md#rex-session), its first window, and every block together. If any program is missing, the whole call fails and leaves nothing behind (measured). So there is never a half-made group at the runtime.

The call is still not safe to repeat. The [candidate build](#what-exists-what-kiki-builds-what-is-unproven) has no request key (a value that would let Rex spot a repeated call). The public manual describes an `idempotency_key`, but two create calls with the same key made two Rex sessions (measured). Labels are not unique either. So a repeated call after a lost reply creates a second group.

Kiki makes provisioning exactly-once in effect: however often the call is made, each role is filled once. It uses two tools: a [journal](../appendix-a-glossary.md#lifecycle-journal), and a [gate](../appendix-a-glossary.md#launch-gate) that only one launcher per role can claim.

**The pane launcher.** Every role pane is created with a direct [argv](../appendix-a-glossary.md#ext-argv) command. That is, Rex starts the program directly with a list of arguments. It is never text typed into a [shell](../appendix-a-glossary.md#ext-shell). The executable is the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher).

Each block in the call carries four things:

- `shell: "none"`, so Rex does not wrap the command in a shell;
- `login: false`, so Rex does not wrap the command in the OS login program;
- `command`: the pane launcher and its arguments;
- [`cwd`](../appendix-a-glossary.md#ext-working-directory): the thread's [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace).

**`login: false` is required.** With these options, the launcher is the server's direct child. It gets its exact arguments and working directory, and Rex's `terminal.process` reports it as the block's `child` (measured). With `login` left at its default, on macOS the block's child is `/usr/bin/login` running as root, and Rex does not name the real program (measured). Kiki's launcher checks below could not pass.

**What the launcher is given.**

- The launcher's argv names a `provision_id`, a role, and a [provision nonce](../appendix-a-glossary.md#provision-nonce). A [nonce](https://en.wikipedia.org/wiki/Cryptographic_nonce) is a random value with a strictly limited use. This one admits one claim per role.
- The launcher's environment is the server's environment plus Rex's own variables. It reads its block id from `REX_BLOCK`.
- The thread's context variables, such as [`KIKI_THREAD_ID`](daemon.md#context-discovery), are not in the provisioning call. The launcher receives them through its gate. It sets them when it starts the shell, the [`ui`](../appendix-a-glossary.md#ui-role-pane) process, or the [harness](../appendix-a-glossary.md#harness).
- [`kkd`](../appendix-a-glossary.md#kkd) computes everything the launcher will run. The launcher only executes it.

On start, the launcher does this:

1. It checks that its working directory is the planned one. Rex accepts a `cwd` that does not exist and starts the program in the home directory with no error (measured). On a mismatch the launcher claims nothing and exits.
2. It calls [`ReportLauncherStarted`](grpc.md#pane-launcher). In that call it presents the nonce and reports its Rex session id and its block id.
3. It then blocks (waits) on a database-backed gate. It does nothing else until the gate opens.

The `agent` launcher waits on its gate through the `SuperviseLauncher` call. This is a stream (a long-lived connection) that it keeps open for its whole life.

The launcher stays alive as the [pane](../appendix-a-glossary.md#ext-pane)'s direct child, or replaces itself with the pane's real program. It never exits while the pane should live, because Rex closes a block when its program exits (measured).

**Why the nonce travels in the arguments.** Rex has no per-terminal environment option, so the nonce cannot be placed in one pane's environment. It travels in the launcher's arguments instead. Four facts make that acceptable:

- Rex's [API](../appendix-a-glossary.md#ext-api) never returns a program's arguments (measured).
- With restore off, Rex saves nothing (measured). So the arguments are not written to disk by the runtime.
- Any same-UID process can read another process's arguments through the OS. But it could already read that process's starting environment the same way. ("Same-UID" means running as the same [user id](https://en.wikipedia.org/wiki/User_identifier), that is, as the same user.) So arguments expose nothing that an [environment variable](../appendix-a-glossary.md#ext-environment-variable) would have hidden.
- The nonce is single-use, and `kkd` accepts it only together with the process checks below.

So the nonce is not a secret boundary: kiki does not count on it staying hidden. It is safe only for two reasons: it is one-use per role, and `kkd` binds (ties) the claim to the caller's process identity.

`kkd` accepts a launcher's report only when both of these hold:

- the caller's OS identity, read from the connection's [peer credentials](https://man7.org/linux/man-pages/man7/unix.7.html) and not from the report, has the verified current server process as its parent;
- a fresh `terminal.process` query for the reported block, on a verified connection, reports that caller as the block's `child`.

A report that fails either check is refused and binds nothing. One example is a [process](../appendix-a-glossary.md#ext-process) that copied a nonce from another process's arguments: it is not the block's child.

**Reports can be repeated safely.** A launcher may send the same report twice, for example after a lost reply or a `kkd` restart.

- A repeat of an accepted report from the same peer process identity `(pid, start_time)` gets the same answer again. It changes nothing.
- A different process that presents for a role that is already claimed is refused. It must exit without starting anything.
- `ReportHarnessStarted` works the same way. A repeat from the same launcher, for the same [incarnation](../appendix-a-glossary.md#incarnation) and the same child identity, is accepted and changes nothing.
- A launcher that already holds a recorded child ignores a gate specification that is delivered again. It reports the existing child instead of creating a second one.

**How later calls are authenticated.** Once `kkd` has accepted a launcher's claim, it authenticates that launcher's later calls by the accepted peer process identity.

- `kkd` rotates (replaces) the thread [credential](../appendix-a-glossary.md#ext-credential) when an incarnation ends. That rotation does not close `SuperviseLauncher`, and it does not reject `ReportHarnessExit`, the launcher's report that the harness ended.
- So a launcher never loses its place because the credential it started with was replaced.

What happens when the gate opens depends on the role:

- **For the `agent` role,** the gate is the [launch gate](../appendix-a-glossary.md#launch-gate) defined in [Threads](../03-threads.md#creation). When it opens:
  1. The launcher creates the harness [child process](../appendix-a-glossary.md#ext-child-process), held before it runs.
  2. The launcher reports the child through `ReportHarnessStarted`.
  3. `kkd` verifies from the OS that the child is that launcher's child, and records its identity.
  4. Only then does the launcher release the child.

  So the harness identity is [durable](../appendix-a-glossary.md#ext-durable) (saved) before the harness executes anything.

  The launcher never passes the nonce to the harness. The [launch specification](../appendix-a-glossary.md#launch-specification) removes every `REX_*` variable from the harness's environment and keeps `KIKI_THREAD_ID`.

  The launcher stays alive as the role's supervisor. It keeps `SuperviseLauncher` open, reports the harness's exit, and then waits for the next gate. So a replacement incarnation needs no new pane. Each gate is one-use and belongs to one incarnation.

  The spent nonce stays visible in the `agent` launcher's arguments for as long as that launcher lives. That is harmless: the role is already claimed, and a spent nonce admits nothing.

- **For the `shell` and `ui` roles,** the role-claim [transaction](https://en.wikipedia.org/wiki/Database_transaction) itself releases the gate. (A transaction is a group of database changes that all happen or all do not.)
  - The launcher sets the thread's context variables.
  - The launcher also sets `REX_SERVER`, the variable that tells `rex` which server to use, to the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s address. So a `rex` command typed in that pane reaches the dedicated server and not the user's own.
  - The launcher replaces itself with the user's shell or the kiki UI process. The new program's arguments do not include the nonce.
  - The role stays with that process identity until the process ends.

Wherever this book requires that "the `agent` launcher answers", it means two things together:

- its OS identity is alive and not stopped; and
- its `SuperviseLauncher` stream to `kkd` is open.

The `shell` and `ui` roles hold no stream. For them kiki checks the recorded process identity only.

**The protocol.** Provisioning one terminal group is one journaled step sequence inside the owning lifecycle [saga](../appendix-a-glossary.md#saga). A saga is a multi-step operation that records each step so it can recover after a crash.

1. Persist the `provision_id`, the nonce's [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function), the intended roles, the exact jj workspace path, and the current [`server_instance_id`](#identity). Mark the step [`Started`](schema.md#threads-checkpoints-and-lifecycle).
2. Send one `session.create` call that names every role pane, with the options above and a label for the Rex session.
   - The label is the repo's directory name, the thread's [display name](../appendix-a-glossary.md#display-name), and a short `provision_id` tag. This is the [runtime label](../appendix-a-glossary.md#runtime-label).
   - Each block's label is its role name.
   - Labels are for people and for discovery hints only.
3. Wait for launcher reports, up to the launcher-report bound. That bound is [`[timeouts] launcher_report`](../11-configuration.md#timeout-keys), default `10s`. There is no table of pending reports. Each report is handled when it arrives.
4. Handle each report in its own transaction. The transaction accepts that launcher for `(provision_id, role)` and records its observed `(server_instance_id, Rex refs, process identity)` and its [pane row](schema.md#terminals-and-processes).
   - Exactly one launcher is accepted per `(provision_id, role)`.
   - The first accepted launcher fixes the [binding](../appendix-a-glossary.md#terminal-binding)'s Rex session. A launcher reporting from any other Rex session is refused.
   - The binding becomes `Bound`, and the step `Completed`, in the transaction that accepts the `agent` claim. `agent` is the only [required role](../appendix-a-glossary.md#required-role).
   - A `shell` or `ui` launcher that does not report within the bound is recorded as absent. That raises a warning. It does not fail provisioning.
   - If the `agent` launcher does not report within the bound, recovery follows "Lost replies and duplicates" below.
   - For the `agent` role, a second transaction later records the process incarnation and activates its launch gate. The gate requires a `Bound` binding.
5. Refuse every other process that presents the same nonce for a claimed role. A refused launcher exits without starting anything. A repeat from the accepted launcher itself is not refused: it gets the same answer again.

**Unbound containers.** An **[unbound container](../appendix-a-glossary.md#unbound-container)** is a Rex session on the current [server instance](../appendix-a-glossary.md#server-instance) with no current binding. Two things produce one:

- a duplicate group from a repeated create call (see below);
- a group whose binding ended because its `agent` launcher died. The Rex session stays even when it has no windows left. It may also still hold a `shell` pane or a [`user`](../appendix-a-glossary.md#user-pane) pane.

Because creation is one [atomic](../appendix-a-glossary.md#ext-atomic) call, a create call never leaves a half-made group with a stray shell in it.

The rules for unbound containers:

- Unbound containers are never adopted.
- The processes inside one are terminal members, not [orphans](#orphans).
- Kiki ties an unbound container to a thread in two ways only. It never uses the container's label.
  - Kiki's own record says the container belonged to that thread's provisioning or binding on the same server instance.
  - Or OS evidence shows that its processes [hold](../appendix-a-glossary.md#holder) the thread's workspace.
- The [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) and [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) plans list unbound containers with their processes and dispose of them: they end the processes and close the containers. So do the cleanup plans for a failed create, reopen, or restart. See [Runtime changes are reconciliation](#runtime-changes-are-reconciliation).

**Lost replies and duplicates.** Suppose the reply to step 2 is lost, or `kkd` crashes anywhere before the `agent` claim is accepted. Recovery does not blindly repeat the call. It takes a fresh [snapshot](#terminalruntime) and looks at the launcher reports already accepted for the `provision_id`. Then it does one of three things:

- it continues with a group whose `agent` launcher has reported; or
- it waits, up to `launcher_report`, for launchers that are still starting; or
- it rotates (replaces) the nonce and issues one new create call.

If two groups ever report the same `provision_id`, exactly one is accepted. The other group's launchers are refused, and each refused launcher exits.

- Rex does not remove the duplicate Rex session when its launchers exit. The Rex session stays, empty or with blocks that run nothing. A program that fails within its first 250 ms leaves its terminal open with nothing running (measured).
- `kkd` records the duplicate's Rex session id from the refused reports, after the same process checks. It is an unbound container that kiki's own journal ties to this provisioning.
- When a fresh snapshot and the OS both show that the duplicate holds no running process, the provisioning step destroys it as cleanup. Kiki confirms the result from a snapshot. It does not assume it.
- A duplicate that still holds a process is left for an approved plan, like any other unbound container.

So a duplicate group can exist briefly, but a duplicate harness cannot: the gate is claimed once.

**What is never evidence.** Each of the following proves only that Rex accepted a request or drew a screen:

- a successful `session.create` reply;
- text or keys accepted by a block;
- a visible prompt;
- a program status that Rex reports, or any [agent](../appendix-a-glossary.md#ext-agent) state a [Rex app](../appendix-a-glossary.md#rex-app) shows.

None proves that the launcher ran, that the harness is configured, or that any message was delivered.

The reverse also holds. Nothing in provisioning waits for a screen to be drawn or for a client to attach. The launcher reports, the gate, and the handshake below are all the evidence there is, and all of them arrive with zero clients.

Readiness is proven by the [ready handshake](../appendix-a-glossary.md#ready-handshake), a report tied to the launch settings. [`kk-hook`](../appendix-a-glossary.md#kk-hook) sends it from the harness's [session-start hook](harness-adapter.md#the-session-start-hook) event. The transaction that commits it re-reads the launcher's OS identity and the server instance. Delivery is proven by the [cascade protocol](../05-cascade.md#delivery-protocol).

The handshake has a deadline. `kkd` waits up to `[timeouts] ready_handshake` (default `60s`) from launch until the ready handshake. If the time runs out, a creation becomes [`CreateFailed`](../03-threads.md#lifecycle-states). A reopen or a restart takes its own failure state.

**[Compensation](../appendix-a-glossary.md#compensation) is limited.** Compensation means undoing the steps a saga already completed, after a later step fails. A failed creation or reopen **may** automatically close the group it provisioned and remove the jj workspace it created, but only while all three of these hold:

- the launch gate was never activated;
- [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) shows the group contains nothing but kiki's own blocked launchers; and
- the workspace still equals its initial [materialization](../appendix-a-glossary.md#materialization) (the files as kiki first wrote them).

Otherwise the saga stops in its failure state with every [projection](../appendix-a-glossary.md#projection) intact. Cleanup is then an approved [repair plan](../appendix-a-glossary.md#repair-plan), either [`cleanup-failed-create`](../appendix-a-glossary.md#cleanup-failed-create) or [`cleanup-failed-reopen`](../appendix-a-glossary.md#cleanup-failed-reopen). That plan uses the close machinery below.

A failed [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) follows the same limits. It removes only the half-made terminal group, never the jj workspace, which existed before the restart. Its approved cleanup plan is [`cleanup-failed-restart`](../appendix-a-glossary.md#cleanup-failed-restart). See [Restarting the terminal](#restarting-the-terminal).

An automatic undo never sweeps away a harness that ran. It also never sweeps away a pane the user opened while the thread was still `Creating`.

## Observation and presentation

This section covers how [`kkd`](../appendix-a-glossary.md#kkd) learns what [Rex](../appendix-a-glossary.md#rex) is doing, and how `kkd` shows thread state in Rex.

`kkd` holds one control connection to the server. It is one [WebSocket](../appendix-a-glossary.md#ext-websocket) at `/api/control`, with one [JSON](https://en.wikipedia.org/wiki/JSON) object per message (measured). On it, `kkd` calls `session.bootstrap` and attaches to each [bound](../appendix-a-glossary.md#terminal-binding) [Rex session](../appendix-a-glossary.md#rex-session).

Rex's events are better than a plain stream, and still not [durable](../appendix-a-glossary.md#ext-durable):

- **Events are numbered.** On one connection, events are numbered from 1 with no gaps, and each response carries the number of the last event it includes (measured). So on one connection, `kkd` can merge a snapshot with the events around it exactly.
- **Events are lost across a reconnect.** After a dropped connection, a new connection can present a reconnect token (a value that names its earlier connection) and resume the same Rex client id. But event numbers restart at 1, and events sent while disconnected are lost (measured).
- **A slow reader is cut off.** A connection that falls 8 MiB of events behind is closed (server document).

The rules:

- **Subscribe, then snapshot.** `kkd` subscribes to events and then takes a full [snapshot](#terminalruntime). An event wakes the reconciler, the part of `kkd` that compares records with reality. The snapshot is what the reconciler reconciles against.
  - `kkd` resyncs (gets back in step) after any of these: any connection error, a reconnect, or a changed [`instance_id`](#identity).
  - To resync, `kkd` resubscribes, takes a fresh snapshot, reconciles every binding, and republishes presentation.
  - The reconciler never waits for a group-closed event. When a group's last program exits, Rex sends `child_exited` and closes the block and the window, and the Rex session stays (measured).
- **Reconciliation.** Reconciliation compares each binding's recorded handles and [launcher](../appendix-a-glossary.md#pane-launcher) identities with the snapshot and the OS.
  - Differences become [projection issues](../appendix-a-glossary.md#projection-issue) under the rules in [Threads](../03-threads.md#projection-divergence-and-repair).
  - A terminal change that an in-flight (unfinished) [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal) expected belongs to that journal.
- **Presentation is one-way.** `kkd` publishes only to a [terminal group](../appendix-a-glossary.md#terminal-group) with a current binding.
  - A [remnant](../appendix-a-glossary.md#remnant-container) or [unbound container](../appendix-a-glossary.md#unbound-container) keeps whatever label the runtime has. It receives nothing from kiki.
  - For a bound group, `publish` sets the [runtime label](../appendix-a-glossary.md#runtime-label): the Rex session's label, and each role block's label.
  - The runtime label is what a [Rex app](../appendix-a-glossary.md#rex-app) shows. The [kiki client](../appendix-a-glossary.md#kiki-client) does not read it. The kiki client draws its [thread sidebar](../appendix-a-glossary.md#thread-sidebar) from `kkd`'s own state.
  - Kiki never reads a decision back out of a label.
  - Presentation is republished after every resync and on every state change. So a value that someone overwrote is put right, and kiki never reads it as an input.
  - `kkd` publishes whether or not a client is attached. Nothing waits for a label to be seen.
- **The durable record is elsewhere.** Kiki's journals and [jj](../appendix-a-glossary.md#ext-jj)'s [operation history](https://docs.jj-vcs.dev/latest/operation-log/) remain the durable record. Nothing is reconstructed from Rex's events.

**Rex's program status is a hint.** A program can print a status [escape sequence](../appendix-a-glossary.md#ext-escape-code), and Rex turns it into a `program_status_changed` event (measured). A Rex app may show an [agent](../appendix-a-glossary.md#ext-agent) state built from such signals.

- Any program in the terminal can print the sequence.
- Kiki never reads it as its own state. Kiki prints no status sequences in v1.
- It is not [`AgentStatus`](../appendix-a-glossary.md#agentstatus).
- It never admits a [tool boundary](../appendix-a-glossary.md#safe-boundary).
- It never substitutes for [agent quiescence](../appendix-a-glossary.md#agent-quiescence), [soft-delivery proof](../appendix-a-glossary.md#softbatch-delivery-proof), or acknowledgement.

**Notices.** Rex has no toast [API](../appendix-a-glossary.md#ext-api), so the runtime carries no notices. An [attention event](../appendix-a-glossary.md#attention-event) goes to three places:

- [`thread_events`](schema.md#thread-events), where [`kk events`](../09-commands.md#kk-events) reads it;
- every attached kiki client, which draws a [toast](../appendix-a-glossary.md#toast);
- the configured [`[notifications] os_provider`](../11-configuration.md#transport-keys). Its values are `auto | notify-rust | osascript | command | off`.

A toast is never the only route. With zero clients attached, nobody sees one. The [`command` provider](../11-configuration.md#the-command-provider) is the transport for a host with no desktop and no attached client. See [Observability](../12-observability.md).

## Runtime changes are reconciliation

Several different events can sit behind "the terminal came back". Kiki tells them apart. It treats none of them as a ready [agent](../appendix-a-glossary.md#ext-agent).

| Event                                               | What Rex preserves                                                                                                                                                                                                     | What kiki does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| --------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Client reconnect**                                | Everything. [Processes](../appendix-a-glossary.md#ext-process) never stopped.                                                                                                                                          | Nothing changes in kiki's [durable](../appendix-a-glossary.md#ext-durable) state. The client registers with [`kkd`](../appendix-a-glossary.md#kkd) again. The same holds when the last client detaches: the server keeps running with zero clients.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| **[Pane](../appendix-a-glossary.md#ext-pane) exit** | The server, the [Rex](../appendix-a-glossary.md#rex) session, and other panes. Rex closes the exited program's block and window. The [Rex session](../appendix-a-glossary.md#rex-session) stays, even with no windows. | The claiming process identity is gone, so its role ends. If the ended role is `agent` (the [launcher](../appendix-a-glossary.md#pane-launcher) itself exited), kiki retires any live [incarnation](../appendix-a-glossary.md#incarnation) (marks it ended) without acknowledgement and raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing). The Rex session is then an [unbound container](../appendix-a-glossary.md#unbound-container). A [harness](../appendix-a-glossary.md#harness) that exits under a live launcher is not this case: the incarnation is retired and the role continues.                                                                                                                                                              |
| **Window moved**                                    | Everything. The moved blocks keep their ids, and their programs keep running.                                                                                                                                          | A window moved into a [thread](../appendix-a-glossary.md#thread)'s Rex session holds [`user`](../appendix-a-glossary.md#user-pane) panes. A [role pane](../appendix-a-glossary.md#role-pane) found outside its bound Rex session raises [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved). See [Moved windows](#moved-windows).                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| **Server restart**                                  | Nothing. With `--restore=false` the server saves nothing and comes back empty.                                                                                                                                         | `kkd` itself started the new server, so there is a new `server_instance_id` with an `Open` [row](schema.md#tables). Every binding from the old instance is ended, and every incarnation is retired. `kkd` runs the [orphan scan](#orphans), then raises `TerminalMissing` for each affected thread. A restart is a `kk repair` plan with a fresh [credential](../appendix-a-glossary.md#ext-credential), launch settings, gate, and handshake.                                                                                                                                                                                                                                                                                                                               |
| **A server `kkd` did not start**                    | Unknown. If it runs with restore on, it brings back Rex sessions and blocks with the same ids, each running a login [shell](../appendix-a-glossary.md#ext-shell).                                                      | The [socket](../appendix-a-glossary.md#ext-unix-socket)'s peer fails the identity check. `kkd` ends the old row, which ends every binding of the old instance and raises `TerminalMissing`. It records the new peer as `Unverified` and provisions nothing on it. The fix is [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server), and after it `restart-terminal` for each thread. Live handoff, where processes move to a new server process, is this case too. Kiki has no evidence that Rex does it, and never initiates it. Kiki does not re-prove survivors in v1.                                                                                                                                                                           |
| **`kkd` restart**                                   | Everything. The server and processes never stopped.                                                                                                                                                                    | `kkd` reconnects, verifies the `server_instance_id` against its record, snapshots, and reconciles. A binding or incarnation continues if its recorded process identities are still live under the same instance. `kkd`'s in-memory [`PassThrough`](../appendix-a-glossary.md#batch-admission) [cache](../appendix-a-glossary.md#ext-cache) is gone. So `kkd` treats an incarnation's first pre-tool call after the restart as an unknown in-flight batch. The exception is a [hook](../appendix-a-glossary.md#ext-hook) payload that proves the call is the first of a new [model turn](../appendix-a-glossary.md#model-turn) (see [Harness adapter](harness-adapter.md#the-admission-cache)). In-flight [sagas](../appendix-a-glossary.md#saga) resume from their journals. |

**A `kkd`-started server never restores anything.** It always runs with `--restore=false`. After any restart it is empty, so every thread reads `TerminalMissing` until it is repaired. No program is relaunched. That this always holds is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate).

This is why the flag matters. With restore on, which is Rex's default, a restarted server brings back the same Rex session and block ids with a different program behind each one (measured). That is a [cold restore](../appendix-a-glossary.md#cold-restore). It can happen only on a server `kkd` did not start, which is always `Unverified`.

A Rex session found on such a server is a **[remnant container](../appendix-a-glossary.md#remnant-container)**, not a binding. Its panes are **[remnant panes](../appendix-a-glossary.md#remnant-pane)**. A remnant pane is usually a plain login shell that the runtime started.

- Kiki never adopts a remnant container.
- Kiki never reuses one.
- Kiki never binds from its id or label.
- Kiki ties a remnant to a thread only by OS evidence: a pane process that holds the thread's [workspace](../appendix-a-glossary.md#workspace).

[Repair plans](../appendix-a-glossary.md#repair-plan) dispose of remnant and unbound containers explicitly. Two plans do this: [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) and [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal). On a server `kkd` started, the listed containers are always unbound containers.

- Both list, for approval, every remnant or unbound container tied to the thread, together with the processes in each.
- Both have the same precondition: no recorded process survives outside the listed containers. A recorded process that does survive outside them is an [orphan](#orphans), and [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans) comes first.
- Both follow the order in [Process supervision](#process-supervision): freeze, prove, terminate with [verified exit](../appendix-a-glossary.md#verified-exit), and only then request the container's close.

A human may have started anything in such a pane, including a second copy of the agent. That is why the plan lists processes instead of assuming they are shells.

A plan that terminates running processes in its listed containers carries the [risk label](../appendix-a-glossary.md#risk-label) `live-processes`. With no human present, only a policy rule that accepts that label can approve it. The plan and its process list are also printed by [`kk repair --json`](../09-commands.md#kk-repair), so a script sees what a human would see on the card.

Kiki does not let Rex resume agents. A resumed process would run without kiki's credential, launch-scoped settings, gate, or [exclusive-hook proof](harness-adapter.md#exclusive-hook-boundary-and-settings-ownership). Three things prevent it on kiki's server: `--restore=false`, an `init.lua` with no trust rules, and harness settings with no Rex hook.

### Moved windows

A person can move a window from one [Rex](../appendix-a-glossary.md#rex) session to another. They can do it with `session.transfer_window`, or by dragging a tab in a [Rex app](../appendix-a-glossary.md#rex-app). The moved blocks keep their ids, and their programs keep running (measured). So a terminal can change [threads](../appendix-a-glossary.md#thread) while every id stays valid.

Kiki's binding names both the [Rex session](../appendix-a-glossary.md#rex-session) and the block of each [role pane](../appendix-a-glossary.md#role-pane). The rule:

- **A window moved into a thread's Rex session holds [`user`](../appendix-a-glossary.md#user-pane) [panes](../appendix-a-glossary.md#ext-pane).** Close accounts for them like any other `user` pane.
- **A role pane found in another Rex session is drift (an unexpected difference).** If a role pane's block is found in a different Rex session than the one the binding names, [`kkd`](../appendix-a-glossary.md#kkd) raises a [projection issue](../appendix-a-glossary.md#projection-issue) with the reason [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved) on that thread.
  - `TerminalMoved` blocks [boundary mutation](../03-threads.md#what-still-works-while-a-projection-is-broken) exactly as [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) does.
  - It clears by itself when the block is observed back in the bound Rex session.
  - Otherwise `kk repair` offers [`restart-terminal`](../appendix-a-glossary.md#restart-terminal). Its plan lists the moved blocks by id and ends their [processes](../appendix-a-glossary.md#ext-process) with [verified exit](../appendix-a-glossary.md#verified-exit). It does not close the other thread's Rex session.
- **Kiki never adopts the new location.** A block's presence in a Rex session never binds it to that session's thread.

That a moved window is always detected, and never adopted, is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate).

### Closing without a terminal

[`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) closes a [thread](../appendix-a-glossary.md#thread) that has no [terminal group](../appendix-a-glossary.md#terminal-group) of its own. It uses the general [close order](#process-quiescence-proof). Nothing is terminated before the final proof. The steps:

1. [Preflight](../appendix-a-glossary.md#preflight) inventory and plan.
2. The approval claims [`CloseCommit`](../03-threads.md#the-two-phases), the phase that does the work.
3. [Freeze](../appendix-a-glossary.md#freeze) the [processes](../appendix-a-glossary.md#ext-process) in the listed [remnant](../appendix-a-glossary.md#remnant-container) and [unbound containers](../appendix-a-glossary.md#unbound-container).
4. [Post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck).
5. [Holder scan](../appendix-a-glossary.md#holder).
6. [Checkpoint](../03-threads.md#what-a-checkpoint-does).
7. Each [child step](../03-threads.md#checkpoint-child-work-and-the-final-proof) (work on the threads that follow this one).
8. [Final proof](../appendix-a-glossary.md#final-proof): each listed container holds exactly the processes recorded at freeze.
9. Kiki-side termination with [verified exit](../appendix-a-glossary.md#verified-exit).
10. Terminal-container close request for each listed container.
11. [Post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck).
12. Workspace forget: [jj](../appendix-a-glossary.md#ext-jj) drops its record of the [workspace](../appendix-a-glossary.md#workspace).
13. Directory delete.

A failure before the final proof takes [verified resume](#verified-resume) of the frozen processes. This is the same step list as an ordinary close. The only difference is which containers are listed.

### Restarting the terminal

[`restart-terminal`](../appendix-a-glossary.md#restart-terminal) is a journaled lifecycle operation with its own step list:

1. [Preflight](../appendix-a-glossary.md#preflight) inventory and plan. The plan lists the [remnant](../appendix-a-glossary.md#remnant-container) and [unbound containers](../appendix-a-glossary.md#unbound-container) and their [processes](../appendix-a-glossary.md#ext-process). For [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved), it also lists each moved block by id, with its processes.
2. The approval is claimed together with the operation [journal](../appendix-a-glossary.md#lifecycle-journal).
3. [Freeze](../appendix-a-glossary.md#freeze) the processes in the listed containers and moved blocks. If the freeze returns `Unknown`, kiki takes [verified resume](../appendix-a-glossary.md#verified-resume) and the plan stops.
4. Prove that each listed container and moved block holds exactly the processes recorded at freeze. Then terminate them with verified exit. Then request each listed container's close, and close each moved block by itself. The [Rex](../appendix-a-glossary.md#rex) session that a moved block sits in is not closed.
5. Run the [holder scan](../appendix-a-glossary.md#holder) and the [orphan scan](../appendix-a-glossary.md#orphan-scan) again.
6. Provision a fresh [terminal group](../appendix-a-glossary.md#terminal-group), with a fresh [credential](../appendix-a-glossary.md#ext-credential), launch settings, gate, and [ready handshake](../appendix-a-glossary.md#ready-handshake).

If the restart fails after provisioning:

- [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) stays open.
- The [thread](../appendix-a-glossary.md#thread) stays [`ProjectionDiverged`](../03-threads.md#projection-divergence-and-repair).
- The half-made group is removed by [`cleanup-failed-restart`](../appendix-a-glossary.md#cleanup-failed-restart), under the same limits as [`cleanup-failed-create`](../appendix-a-glossary.md#cleanup-failed-create). See [Compensation is limited](#provisioning).

## Process supervision

Kiki deletes a [thread](../appendix-a-glossary.md#thread)'s files only after proving that every program it can see using them is stopped, or was accepted by name in the approved plan. This section says how [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) builds that proof.

The proof is the same whoever approved the plan. An [automation policy](../appendix-a-glossary.md#automation-policy) replaces only the human's confirm step. It never replaces a step in this section, and it never turns an `Unknown` result into a pass. ([`Unknown`](#processsupervisor) means kiki could not prove the answer.)

[Rex](../appendix-a-glossary.md#rex) alone cannot prove it:

- Rex's `terminal.process` reports a block's direct child. It never returns a program's arguments (measured).
- Rex's close path sends a [hangup](../appendix-a-glossary.md#ext-hangup) [signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>). About one second later the program is gone, even if it caught or ignored the hangup (measured). The reply says only that the block or [Rex session](../appendix-a-glossary.md#rex-session) closed.
- A [process](../appendix-a-glossary.md#ext-process) that moved to its own OS [session](https://en.wikipedia.org/wiki/Process_group), as a [daemon](../appendix-a-glossary.md#ext-daemon) does, survives `session.destroy` (measured).
- If the server itself is killed outright, a program that ignores hangup keeps running under process 1, the OS's first process (measured).

That is useful cleanup, but it is no proof. Stock (unmodified) [tmux](https://github.com/tmux/tmux) gives no stronger proof. None of this section is specific to Rex.

The proofs below see same-UID processes on the local host. That is, they see processes running as the same user on the same machine. Two kinds of writer are invisible to them:

- a writer under another [UID](../appendix-a-glossary.md#ext-uid);
- a writer that reaches the files through another mount (a second path to the same storage).

For those, the filesystem recheck after exit is the only check that can still notice the writes.

### Process quiescence proof

"Quiescence" means being quiet: nothing is running. `freeze` establishes that nothing kiki can account for is running against the [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace). It proceeds in this order:

1. **Roots.** A root is a process that the search starts from. Take every block's direct child in every listed terminal container, from a fresh runtime snapshot. This covers [role panes](../appendix-a-glossary.md#role-pane) and [`user`](../appendix-a-glossary.md#user-pane) [panes](../appendix-a-glossary.md#ext-pane) alike, including detached blocks. Add every [process](../appendix-a-glossary.md#ext-process) identity kiki recorded for the binding.
   - Read each root's `(pid, start_time, os_session_id, process_group_id)` from the OS.
   - In two cases kiki treats a root as unknown, not as the process it expected. Either its parent is not the current server process, or its start time disagrees with a record.
   - A `user` pane that a person opened with [Rex](../appendix-a-glossary.md#rex)'s default options may have the OS login program as its direct child, running as root on macOS (measured). Kiki cannot stop a process it has no right to signal. A member (a process in the set) that kiki cannot stop and verify makes the result `Unknown`. Whether such a pane can be frozen through its descendants (its [child processes](../appendix-a-glossary.md#ext-child-process) and theirs) is part of the [acceptance gate](../appendix-a-glossary.md#acceptance-gate) for this proof.
2. **Write ahead.** Before signalling any process, commit three things to [`process_records`](schema.md#terminals-and-processes): its identity, its current stop state, and the id of the [lifecycle operation](../appendix-a-glossary.md#lifecycle-journal) that the freeze belongs to. (This is [write-ahead logging](https://en.wikipedia.org/wiki/Write-ahead_logging): record the plan before acting.)
   - A process that was already stopped is recorded as such, so that resume leaves it stopped.
   - A crash at any point in a freeze is therefore recoverable. Recovery resumes exactly the journaled rows.
3. **Fixed-point discovery.** This step repeats until nothing new turns up (a fixed point).
   - Stop the journaled members.
   - After each stop, re-read the identity. On a mismatch, continue that process and treat it as unknown.
   - Then repeatedly enumerate descendants, OS-session members, and process-group members of every known member. Journal and stop any new ones, and sample again.
   - Discovery may grow the set on every round.
   - The proof holds only when two consecutive complete samples are identical and every member is observed stopped.
   - A [zombie](https://en.wikipedia.org/wiki/Zombie_process) (a process that has ended but is still listed) counts as exited.
   - The result is `Unknown` in two cases. Either a member is stopped by a tracer (a debugger-like program controlling it), or the set has not stopped changing within [`[timeouts] freeze_stabilize`](../11-configuration.md#timeout-keys) (default `5s`).
4. **Holders.** List the same-UID processes that refer to the workspace. A process can refer to it through its [working directory](../appendix-a-glossary.md#ext-working-directory), root directory, mapped file, or open [file descriptor](https://en.wikipedia.org/wiki/File_descriptor). (A mapped file is loaded straight into memory. A file descriptor is the OS's handle for an open file.)
   - Exclude [`kkd`](../appendix-a-glossary.md#kkd), `kkd`'s own child processes, and the invoking [`kk`](../appendix-a-glossary.md#kk).
   - A holder outside the [frozen set](../appendix-a-glossary.md#frozen-set) makes the result `Unknown`, unless the approved plan names that exact process identity as an [accepted holder](../appendix-a-glossary.md#accepted-holder). One example is an editor that someone chose to leave open.
   - A plan that names an accepted holder carries the [risk label](../appendix-a-glossary.md#risk-label) `outside-holders`. A policy rule approves it only if the rule accepts that label. The holder must still be named by exact identity in the plan. A rule never accepts holders in general.
5. **Repository [locks](../appendix-a-glossary.md#ext-lock).** Confirm that no frozen member has an open file descriptor under the repository's `.jj` directory.
   - A jj command frozen mid-flight would hold repository-wide locks that the checkpoint and every other thread need.
   - Finding one takes [verified resume](../appendix-a-glossary.md#verified-resume).
6. **Arm (start) the filesystem proof.** Start a filesystem watch on the workspace. Record its generation with the workspace [fingerprint](../appendix-a-glossary.md#ext-hash). (The watch reports file changes, the generation identifies the watch's state, and the fingerprint is a compact summary of the files.)
7. **Detect terminal mutation.** The Rex server is itself a parent that can start a new program in the group at any time. A person splitting a pane in a viewer, or any other [API](../appendix-a-glossary.md#ext-api) caller, can cause this.
   - The candidate Rex build has no [`mutation_fence`](../appendix-a-glossary.md#mutation-fence). Where a runtime offers one, kiki fences the group (blocks layout changes in it) for the duration.
   - Without one, kiki records two things with the frozen set: the `session.view` revision, and the set of blocks from `session.list_blocks`. It treats any difference at a later proof as [drift](../appendix-a-glossary.md#drift).
   - Both are needed. A split raises the revision. A detached block does not change the revision and is absent from `session.view`, but `session.list_blocks` lists it (measured).
   - Without a fence, kiki detects a changed layout or block set. It does not detect terminal input, and it does not claim to.

Every single step taken while processes are frozen has a deadline: `[timeouts] frozen_step` (default `30s`).

- If the deadline expires before termination begins, kiki takes verified resume.
- Once termination has begun, there is nothing to resume. A failure from then on is [`CloseFailed`](../03-threads.md#lifecycle-states), or the plan's own failed state. It is never resume.

**The close order.** Every close runs the same journaled steps in the same order. [Schema](schema.md#threads-checkpoints-and-lifecycle) records them, and [Threads](../03-threads.md#close) owns the rules:

1. freeze;
2. post-freeze recheck;
3. [holder scan](../appendix-a-glossary.md#holder);
4. [checkpoint](../03-threads.md#what-a-checkpoint-does);
5. each [child step](../03-threads.md#checkpoint-child-work-and-the-final-proof) (work on the threads that follow this one);
6. final proof;
7. kiki-side termination with verified exit;
8. terminal-container close request;
9. [post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck);
10. workspace forget (jj drops its record of the workspace);
11. directory delete.

[`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) uses the same list, preceded by its [preflight](../appendix-a-glossary.md#preflight) inventory and approval.

**Two proofs bracket the work a close does while frozen: one before it, one after.**

- The **[post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck)** runs immediately after the freeze. It ties the decision to the approved fingerprint. The holder scan follows it, before the checkpoint.
- The **[final proof](../appendix-a-glossary.md#final-proof)** runs after the checkpoint and all child work, immediately before the first step that cannot be resumed from. It does all of these:
  - It re-asserts that every member is still stopped.
  - It confirms, from a fresh runtime observation, that each listed container still holds the recorded [launcher](../appendix-a-glossary.md#pane-launcher) (if it had one) and exactly the processes recorded at freeze.
  - It repeats the membership sample (the list of processes in the set), the holder scan, the runtime snapshot comparison, the filesystem generation, and the fingerprint.
  - It journals the generation and fingerprint it saw.

If either proof finds any unknown writer, any instability, or any drift, kiki preserves files and takes the verified-resume path.

One case is outside the guarantee. A process may detach from every tracked relationship and touch the workspace only after the final proof. That process is outside the cooperative guarantee, exactly as [Workspaces are cooperative isolation](../02-invariants.md#workspaces-are-cooperative-isolation) says.

**What the approval covers.** [Threads](../03-threads.md#the-approval-and-its-fingerprint) owns this list. The approval fingerprint covers:

- the exact [thread head](../appendix-a-glossary.md#thread-head);
- the operation evidence relevant to this thread and its child edges;
- the workspace state: its inventory and byte fingerprint;
- the set of terminal containers ([Rex sessions](../appendix-a-glossary.md#rex-session)) the plan lists;
- the identity of each role's pane launcher;
- the set of holders outside those containers, with any holders the caller accepts by name;
- the expected [projections](../appendix-a-glossary.md#projection);
- the children: every child-edge decision;
- the [checkpoint target](../appendix-a-glossary.md#checkpoint-target); and
- the security-relevant flags.

It does not cover the list of processes inside each container. Those processes are covered by container scope. That is, the approval covers every process in a listed container at freeze time, and kiki records them at the freeze.

- The plan card shows the preflight process inventory and states the container scope in those words. A plan approved by policy is printed by `kk` with the same inventory and the same words, and `--json` carries them too.
- A process that joins a listed container between preflight and freeze is covered. It is terminated under the plan's container-scope statement. It is not drift.
- "Membership change" drift means one of three things: a change in the container set, a changed role launcher identity, or a change in the holders outside the listed containers.

**Where this proof is used.** This **[process quiescence proof](../appendix-a-glossary.md#process-quiescence-proof)** is used by close, destroy, and repair only. It is not the [cascade](../appendix-a-glossary.md#cascade-reconciliation)'s boundary. The cascade's non-hook boundary is **[agent quiescence](../appendix-a-glossary.md#agent-quiescence)**, the [harness adapter](harness-adapter.md#agent-status)'s `AgentStatus::Quiescent`. Neither kind of quiescence is ever inferred from a terminal observation.

### Verified resume

An aborted operation (one stopped before it finished) **must** leave the [thread](../appendix-a-glossary.md#thread) able to continue. `resume` lets the [processes](../appendix-a-glossary.md#ext-process) kiki froze run again.

- `resume` continues exactly the members whose recorded prior state was running.
- It continues children before parents, and session leaders (the first process of each [OS session](../appendix-a-glossary.md#ext-session)) last. This way a [shell](../appendix-a-glossary.md#ext-shell) does not see its foreground job as stopped.
- It leaves members that were already stopped untouched.

It then verifies what kiki needs. The proof covers every role that was live at freeze time:

- each such role process still has its recorded identity;
- the `agent` [launcher](../appendix-a-glossary.md#pane-launcher) [answers](#provisioning); and
- the [terminal group](../appendix-a-glossary.md#terminal-group) still has the [role panes](../appendix-a-glossary.md#role-pane) that were live at freeze time.

The set of roles that had already ended before the freeze is part of the frozen record. So a [pane](../appendix-a-glossary.md#ext-pane) the user closed earlier, such as the `shell` pane, does not fail the resume.

Processes in [`user`](../appendix-a-glossary.md#user-pane) panes that exited during the freeze are reported. They are not treated as failure.

When the frozen processes belong to [remnant](../appendix-a-glossary.md#remnant-container) or [unbound containers](../appendix-a-glossary.md#unbound-container), there are no roles to prove. The resume then verifies that each process that was running before the freeze is running again with its recorded identity.

If a [tool batch](../appendix-a-glossary.md#tool-batch) was in flight when the freeze began, the [incarnation](../appendix-a-glossary.md#incarnation)'s batch state is unknown afterwards. The existing [unknown-batch rule](harness-adapter.md#the-admission-cache) applies: files are left untouched, and the incarnation is restarted to a clean boundary.

Only a [verified resume](../appendix-a-glossary.md#verified-resume) lets the lifecycle return to [`Active`](../03-threads.md#lifecycle-states). A failed or unprovable resume is `CloseFailed` or the owning [saga](../appendix-a-glossary.md#saga)'s failure state, with the [workspace](../appendix-a-glossary.md#workspace) present.

### Termination and verified exit before deletion

Kiki ends the [frozen set](../appendix-a-glossary.md#frozen-set) itself, while it is still stopped, before it asks the runtime to close anything. The reason:

- A stopped process cannot act on a [hangup](../appendix-a-glossary.md#ext-hangup) or a termination request. (A hangup is the [signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>) a [process](../appendix-a-glossary.md#ext-process) gets when its terminal closes.)
- But a hangup can wake it.
- A process that woke with a handler (code that runs when a signal arrives) could write into the [workspace](../appendix-a-glossary.md#workspace) after the [final proof](../appendix-a-glossary.md#final-proof).

So, after the final proof, `terminate` takes each frozen identity in turn:

1. It confirms the process is still stopped and still the recorded identity.
2. It kills it outright.
3. It verifies that it is gone, waiting up to [`[timeouts] verified_exit`](../11-configuration.md#timeout-keys) (default `10s`). A process that is still there after that is a failed exit, and the files stay.

Only then does kiki ask the runtime to close the [terminal group](../appendix-a-glossary.md#terminal-group), with `session.destroy`. That close is now cleanup. Its reply is not read as an outcome.

After termination and the close request, two checks run:

- The **[post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck)** confirms that the workspace's filesystem [generation](#process-quiescence-proof) (the watch's state) and [fingerprint](../appendix-a-glossary.md#ext-hash) still equal the values the final proof journaled.
- The [holder scan](../appendix-a-glossary.md#holder) runs once more.

After a [`kkd`](../appendix-a-glossary.md#kkd) crash the watch is gone. So recovery re-reads the fingerprint and compares it with the journaled value before going further.

Kiki **may** forget the [jj](../appendix-a-glossary.md#ext-jj) workspace and delete its directory only when all three of these are true:

- every frozen identity is verified gone;
- the recheck matches; and
- no [unaccepted holder](../appendix-a-glossary.md#accepted-holder) remains.

Otherwise the files stay and the lifecycle fails loudly.

The same order applies wherever kiki removes a terminal container. That means the [thread](../appendix-a-glossary.md#thread)'s own terminal group, and each remnant or [unbound container](../appendix-a-glossary.md#unbound-container) a [repair plan](../appendix-a-glossary.md#repair-plan) lists.

### Orphans

Some [processes](../appendix-a-glossary.md#ext-process) outlive the thing that started them (see [orphan process](https://en.wikipedia.org/wiki/Orphan_process)):

- A terminal server that is killed leaves behind any process that ignored [hangup](../appendix-a-glossary.md#ext-hangup) (measured for [Rex](../appendix-a-glossary.md#rex)).
- A graceful stop leaves any process that escaped its session.
- A [harness](../appendix-a-glossary.md#harness) that is killed leaves behind the tool it was running.

Such a process can be absent from every [terminal view](../appendix-a-glossary.md#terminal-view) and still be writing. So kiki scans for survivors instead of trusting absence. It scans at these times:

- at [`kkd`](../appendix-a-glossary.md#kkd) start, before any [thread](../appendix-a-glossary.md#thread) is reported `Active`, and whenever the `server_instance_id` changes;
- before provisioning a replacement [terminal group](../appendix-a-glossary.md#terminal-group) or opening a [gate](../appendix-a-glossary.md#launch-gate) for a replacement [incarnation](../appendix-a-glossary.md#incarnation);
- before any step that forgets or deletes a [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace), where it runs together with the [holder scan](../appendix-a-glossary.md#holder).

An **[orphan](../appendix-a-glossary.md#orphan)** is a process that is alive where kiki's records say none should be. There are two kinds:

- **A survivor:** a recorded process identity that is alive with no current [binding](../appendix-a-glossary.md#terminal-binding), and that is not a member of a container on the current [server instance](../appendix-a-glossary.md#server-instance).
- **A [harness remnant](../appendix-a-glossary.md#harness-remnant):** any descendant (a [child process](../appendix-a-glossary.md#ext-child-process), its children, and so on) of a live `agent` [launcher](../appendix-a-glossary.md#pane-launcher), other than the launcher itself, while no incarnation is live.
  - A remnant need not have been recorded before. A tool that the old harness started is one example.
  - Stopping or [hard-pausing](../appendix-a-glossary.md#hard-pause) a harness records and covers the harness's whole process tree.
  - The gate for a replacement incarnation opens only when the inventory rooted at the launcher shows nothing but the launcher.

An orphan raises the [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) [projection issue](../appendix-a-glossary.md#projection-issue), with its identity as evidence. While it is unresolved, it blocks three things in that workspace:

- replacement: kiki starts no replacement [agent](../appendix-a-glossary.md#ext-agent) and provisions no replacement terminal group;
- [materialization](../appendix-a-glossary.md#materialization): kiki writes nothing into the workspace; and
- deletion: kiki deletes nothing.

`kk repair` offers two choices: the [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans) plan, or leaving the processes and keeping the thread blocked.

`terminate-orphans` needs a one-shot approval. It works like this:

1. It finds the exact processes. For a harness remnant, it runs [freeze discovery](#process-quiescence-proof) starting from the launcher. For a survivor, it uses the recorded identities.
2. It records what it found as `FreezeDiscovery` rows in [`process_records`](schema.md#terminals-and-processes), under the approval.
3. It terminates those processes with [verified exit](../appendix-a-glossary.md#verified-exit).

A process that is a [pane](../appendix-a-glossary.md#ext-pane) member of a container on the current instance is a terminal member, not an orphan, except a harness remnant under a live `agent` launcher. This holds for a bound terminal group and for an [unbound container](../appendix-a-glossary.md#unbound-container) alike. [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) and [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) dispose of the members of remnant and unbound containers. `terminate-orphans` does not.

**Holders kiki never recorded.** A workspace holder that kiki never recorded is not an orphan and is not a standing issue.

- Examples are an editor, a file watcher, or a [shell](../appendix-a-glossary.md#ext-shell) in another terminal that has changed into the workspace.
- Such a holder never blocks an `Active` thread's [boundaries](../appendix-a-glossary.md#safe-boundary).
- It matters only to an operation that deletes the workspace. There the [holder rule](#process-quiescence-proof) applies: the plan names it as accepted, or the result is `Unknown` and reports it.

Kiki signals only process identities it recorded itself. It records them at launch, at a handshake, or during freeze discovery inside an approved operation.

## Caller-local focus

[`kk switch`](../09-commands.md#kk-switch) moves the caller's view and nobody else's. This is [caller-local focus](../appendix-a-glossary.md#caller-local-focus). It needs no feature from the runtime, because each viewer is kiki's own program.

**Each [kiki client](../appendix-a-glossary.md#kiki-client) keeps its own view.** A kiki client's view is the [thread](../appendix-a-glossary.md#thread), the window, and the [pane](../appendix-a-glossary.md#ext-pane) it has focused. The client keeps that view in its own process. [Rex](../appendix-a-glossary.md#rex) also has shared focus methods, such as `session.focus_window` and `session.focus_block`. Kiki never calls them. So nothing kiki does to one client's view can reach another client.

**The registry.** Each kiki client registers with [`kkd`](../appendix-a-glossary.md#kkd) over [gRPC](../appendix-a-glossary.md#ext-grpc) through [`AttachClient`](grpc.md#switch-and-attach). This is a stream that the client keeps open while it runs. On it, the client reports which pane it is focused on.

- `kkd` keeps the registry in memory only.
- The registry is navigation state. It is never authority, and no lifecycle step or safety proof reads it.
- After a `kkd` restart the registry is empty until each client registers again.

**Resolving the caller.** `TerminalClient::caller` resolves the caller in this order:

1. A command issued inside a kiki client, from its [overlay](../appendix-a-glossary.md#overlay-tui) or its sidebar, is that client.
2. A command typed in a pane names its [block](#topology) through `REX_BLOCK`, a variable that Rex sets. `kkd` verifies that block as [context discovery](daemon.md#context-discovery) does. The caller is the one registered client that is focused on that block.

If no registered client is focused on that block, or more than one is, the command resolves [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient) and moves no one. Kiki does not guess between two viewers.

Other callers resolve `NoCallerClient` too:

- An [agent](../appendix-a-glossary.md#ext-agent)'s [tool call](../appendix-a-glossary.md#ext-tool-call). The [harness](../appendix-a-glossary.md#harness)'s environment has no `REX_BLOCK`, because the [launch specification](../appendix-a-glossary.md#launch-specification) removes every `REX_*` variable.
- A script, or a pane nobody is looking at.

This is the normal result on a server with zero attached clients. `kk switch` then exits with [code 4](../09-commands.md#exit-codes). Nothing else in kiki depends on a caller client.

**Moving the client.** `kkd` [relays](../appendix-a-glossary.md#ext-relay) the request to the resolved client with `RequestFocus`, on that client's `AttachClient` stream. The client moves itself. `kkd` changes no terminal and no [durable](../appendix-a-glossary.md#ext-durable) state to do it.

[`kk switch --all-clients <thread>`](../09-commands.md#moving-every-client) is the explicit, differently named operation. It asks every registered kiki client to move.

Kiki never falls back from the first form to the second on its own.

**The [Rex app](../appendix-a-glossary.md#rex-app) is outside this contract.** Kiki never moves a Rex app and never registers one. A Rex app's view is its own business. Rex's `client.perform` can ask one named Rex app to act (manual). Kiki does not use it.

Kiki's own terminal operations **must not** move anyone either. Provisioning, duplicate cleanup, and restart leave every kiki client's view as it was, because that view lives in the client. Two things are worth stating:

- A kiki client that is showing a terminal which closes sees that terminal's data stream end. The [Interface](../10-interface/spec.md#kiki-client) chapter says what the client shows next.
- With zero clients attached, these calls move no one.

Two [gates](../appendix-a-glossary.md#acceptance-gate) remain open, which means two tests have not passed yet. With two kiki clients on one thread, `kk switch` moves only the invoker. And kiki's operations move no attached kiki client.

## Native and custom UI

[Rex](../appendix-a-glossary.md#rex) owns the terminals and their layout. Kiki draws everything a person sees. The Rex app is an optional native viewer.

**The kiki client.** [`kk attach [<thread>]`](../09-commands.md#kk-attach) opens the [kiki client](../appendix-a-glossary.md#kiki-client): a full-screen [TUI](../appendix-a-glossary.md#ext-tui) drawn by [`kk`](../appendix-a-glossary.md#kk) in the caller's own terminal. (A TUI is a [text-based user interface](https://en.wikipedia.org/wiki/Text-based_user_interface): an interactive screen drawn in a terminal.) It works in any terminal, including an [SSH](../appendix-a-glossary.md#ext-ssh) session. It needs no Rex app.

The kiki client is a Rex client. It does these things:

- It attaches to the [thread](../appendix-a-glossary.md#thread)'s [Rex session](../appendix-a-glossary.md#rex-session) over a control connection.
- For each terminal it shows, it asks for a one-time ticket (a pass that works once) with `data.connect` and opens a data connection at `/api/data`. That connection streams one terminal's output (measured).
- It draws each stream with a terminal emulator built into `kk`. (A [terminal emulator](https://en.wikipedia.org/wiki/Terminal_emulator) is the code that turns a program's output bytes into a screen.)
- It sends keys, pasted text, and mouse events to the program with `block.event` (measured).
- It claims the blocks it shows with `session.own_block`, and sets their size with `terminal.resize`, so the terminals take the client's size (measured).

**Kiki shows the terminal's own byte stream.** It never reads meaning out of what a [harness](../appendix-a-glossary.md#harness) draws. No kiki decision depends on the content of a screen.

**The first screen is an open [gate](../appendix-a-glossary.md#acceptance-gate).** A data stream begins with a binary snapshot, a saved picture of the screen in the format of the Ghostty terminal emulator. Next come a Rex `resize` message and then the program's bytes (measured). There are two ways to paint the first screen, and neither is proven:

- Ask `terminal.format` with `format: "vt"`. It returns plain [escape sequences](../appendix-a-glossary.md#ext-escape-code) that redraw the screen and that any terminal emulator can apply (measured). Then follow the stream with no output lost or drawn twice.
- Or read Rex's snapshot directly.

**Regions.** The kiki client has four parts. The [Interface](../10-interface/spec.md) chapter owns their design.

| Need                                                                                                                                                                                     | Surface                                                                                                                                                                                                                                                                                  |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [PTYs](../appendix-a-glossary.md#ext-pty), terminal state, [scrollback](../appendix-a-glossary.md#ext-scrollback), the layout of [panes](../appendix-a-glossary.md#ext-pane) and windows | Rex                                                                                                                                                                                                                                                                                      |
| Seeing and typing into a thread's panes; mouse, resize, copy                                                                                                                             | the kiki client's [terminal view](../appendix-a-glossary.md#terminal-view), drawn from Rex's streams                                                                                                                                                                                     |
| A cross-repo list of threads with attention state                                                                                                                                        | the kiki client's [thread sidebar](../appendix-a-glossary.md#thread-sidebar), drawn by kiki from [`kkd`](../appendix-a-glossary.md#kkd)'s state                                                                                                                                          |
| A one-line summary of where the viewer is                                                                                                                                                | the kiki client's [client bar](../appendix-a-glossary.md#client-bar), at the bottom                                                                                                                                                                                                      |
| A quiet "something needs you" while the person is busy                                                                                                                                   | the thread sidebar and [toasts](../appendix-a-glossary.md#toast) drawn by the kiki client, plus OS notifications                                                                                                                                                                         |
| "Something needs you" with nobody attached                                                                                                                                               | no terminal surface: [`kk events`](../09-commands.md#kk-events) and the `command` notification provider                                                                                                                                                                                  |
| Moving between threads                                                                                                                                                                   | the kiki client's own navigation, and `kk switch` through [`TerminalClient`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor)                                                                                                                                 |
| The follows tree, stack-aware log, [transcript](../appendix-a-glossary.md#thread-transcript) and diff preview, [spawn form](../10-interface/spec.md#forms) (for a new thread)            | the `kk` [overlay TUI](../appendix-a-glossary.md#overlay-tui). It opens inside the kiki client on a prefix key ([`[ui] prefix_key`](../11-configuration.md#ui-keys), default `ctrl+g`). Bare `kk` in any terminal runs it inline                                                         |
| Approval cards                                                                                                                                                                           | custom, always: the plan is rendered by an enrolled [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter) that owns its foreground terminal. Any terminal will do, including an SSH session with no kiki client. No card is shown when the activated policy allows the plan |
| A permanently visible Stack tree                                                                                                                                                         | custom and optional: a [`ui` role pane](../appendix-a-glossary.md#ui-role-pane)                                                                                                                                                                                                          |
| A native window onto the same terminals                                                                                                                                                  | optional: the [Rex app](../appendix-a-glossary.md#rex-app), pointed at the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s [socket](../appendix-a-glossary.md#ext-unix-socket)                                                                                      |

**Every surface in this table is a view.** The sidebar, the overlay, and the `ui` pane show state that `kkd` already holds. Each thing they show is also printed by a `kk` command [with `--json`](../09-commands.md#output-for-scripts), and each action they offer is a `kk` command. No command, lifecycle step, or safety proof needs one of them to be open, or needs a kiki client, a Rex app, or a desktop session.

**The sidebar.** The thread sidebar is the user's to hide or resize (`[ui] sidebar` and `[ui] sidebar_width`). Kiki never relies on it being visible.

**The overlay.** The overlay runs in the kiki client's own `kk` process. It is not a program inside a pane, and it is not a Rex object. So no snapshot needs to list it, and it holds no file in any thread's [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace).

**Approval cards in the client.** A card opened from a kiki client is drawn by that client's own `kk` process, in the terminal that process owns. So the presenter owns its foreground terminal directly. There is no popup drawn by Rex whose behavior kiki would have to prove.

**Approval in a pane.** A pane's PTY is a [controlling terminal](<https://en.wikipedia.org/wiki/Job_control_(Unix)>) for its child. So an `ApprovalPresenter` running in a pane can own its foreground terminal.

A pane is one place a presenter can run. It is not the only one. A presenter in a plain terminal or an SSH session works the same way, with no kiki client involved.

**Approval with no human.** When the activated [automation policy](../appendix-a-glossary.md#automation-policy) allows a plan, `kkd` issues a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) and no presenter runs at all. When it does not, and the caller has no terminal, the command [fails closed](../appendix-a-glossary.md#fail-closed) with exit code 3. kiki never waits for a card that nobody can see. See [exit codes](../09-commands.md#exit-codes).

**The Rex app and direct `rex` commands.** A person may point a Rex app at the dedicated server's socket, or type `rex` commands in a `shell` pane.

- This is part of kiki's [ambient-coordinator](../appendix-a-glossary.md#ambient-coordinator) promise. Users may always work with the runtime directly, as they may with `jj`.
- Kiki observes what such use changes. A new block or window is a [`user`](../appendix-a-glossary.md#user-pane) pane. A moved window follows [Moved windows](#moved-windows).
- Ambiguous external changes to a thread's [projections](../appendix-a-glossary.md#projection) still require repair.
- Rex's own viewers are apps. The `rex` command has no attach command. The Mac app is open to testers, the iOS and Windows apps need enrollment, and a Linux client is not in testing (all manual). This is one reason kiki draws its own client.

**Rex actions carry no authority.** Anything done through a Rex app or a `rex` command **may** change the layout or open a pane. It is never an approval. It never carries more authority than the `kk` process it starts.

Two measures narrow accidents:

- `kkd` refuses a confirmation from a presenter process that is a descendant (a [child process](../appendix-a-glossary.md#ext-child-process), its child, and so on) or [OS-session](../appendix-a-glossary.md#ext-session) member of any `agent` [launcher](../appendix-a-glossary.md#pane-launcher).
- The harness is started with every `REX_*` variable removed from its environment.

Neither is a security boundary. Any connection to a Rex server can do everything that server can; tokens and permissions are planned (manual).

## What exists, what kiki builds, what is unproven

The candidate is `rex 0.1.0-preview.25`, commit `b070aae645f5`, control [API](../appendix-a-glossary.md#ext-api) revision 24, on macOS arm64. It was examined on 2026-11-27 by running it on isolated servers. Nothing here comes from reading [Rex](../appendix-a-glossary.md#rex) source, because none is published.

In the table, "Available in Rex" says how each fact is known: **measured**, **server document**, or **manual**, as defined at the top of this chapter. An "[acceptance gate](../appendix-a-glossary.md#acceptance-gate)" is a test that has to pass before kiki relies on the behavior.

| Capability                                                                                                                            | Available in Rex                                                                                                                                                                                        | Kiki adapter work                                                                                                                                                                                     | Acceptance gate still unproven                                                                                                                                                                                                      |
| ------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Dedicated server and configuration                                                                                                    | measured: [socket](../appendix-a-glossary.md#ext-unix-socket), state directory, and configuration file are all chosen by flags; runs beside the user's own server; an over-long socket path is an error | generate `init.lua`; check the socket path length; construct the server environment; start, find, verify                                                                                              | the user's own server and configuration are undisturbed; [panes](../appendix-a-glossary.md#ext-pane) see a clean environment                                                                                                        |
| Direct [argv](../appendix-a-glossary.md#ext-argv) launch with [cwd](../appendix-a-glossary.md#ext-working-directory)                  | measured: with `shell: "none"` and `login: false` the program is the server's direct child with exact argv and cwd; a missing cwd is accepted silently; no env option                                   | [pane launcher](../appendix-a-glossary.md#pane-launcher); launcher checks its cwd; launcher sets [thread](../appendix-a-glossary.md#thread) variables itself                                          | real [Claude Code](../appendix-a-glossary.md#ext-claude-code) and [Codex](../appendix-a-glossary.md#ext-codex) behind the launcher in the [kiki client](../appendix-a-glossary.md#kiki-client): input, resize, signals, mouse, copy |
| Exactly-once provisioning                                                                                                             | measured: one [atomic](../appendix-a-glossary.md#ext-atomic) `session.create`; no request key in the candidate build (the manual describes one); duplicate labels accepted                              | journal, verified launcher reports, single gate claim, unbound-container cleanup, [nonce](../appendix-a-glossary.md#ext-nonce) in launcher arguments                                                  | lost replies and crashes caused on purpose during `session.create` never yield two [harnesses](../appendix-a-glossary.md#harness)                                                                                                   |
| [Server instance](../appendix-a-glossary.md#server-instance) identity                                                                 | measured: `server.status` reports `instance_id`, `pid`, `started_at`; `instance_id` changes on every restart                                                                                            | accept `instance_id` only with the socket peer `(pid, start_time)` of the process [`kkd`](../appendix-a-glossary.md#kkd) started                                                                      | a restart is always detected by `instance_id` plus peer identity                                                                                                                                                                    |
| [Durable](../appendix-a-glossary.md#ext-durable) bindings                                                                             | measured: labels can be set and read; server document: ids never change and are never reused                                                                                                            | bindings live in kiki [SQLite](../appendix-a-glossary.md#ext-sqlite); labels are hints                                                                                                                | no Rex id or label ever binds or reports the wrong thread                                                                                                                                                                           |
| Events and resync                                                                                                                     | measured: events numbered with no gaps on one connection; lost across a reconnect; server document: a connection 8 MiB behind is closed                                                                 | subscribe-then-snapshot with per-block process queries; resync on error, reconnect, or changed `instance_id`                                                                                          | events lost and connections dropped on purpose                                                                                                                                                                                      |
| Presentation                                                                                                                          | measured: [Rex session](../appendix-a-glossary.md#rex-session), window, and block labels; program status and notice sequences become events                                                             | one-way publisher of the [runtime label](../appendix-a-glossary.md#runtime-label), with republish                                                                                                     | the label heals after loss or overwrite; kiki's operations move no attached kiki client                                                                                                                                             |
| Restore policy                                                                                                                        | measured: `--restore=false` saves nothing and restarts empty; with restore on, the same ids return running a login [shell](../appendix-a-glossary.md#ext-shell)                                         | always start with `--restore=false`; empty `init.lua`; treat any other server as `Unverified`                                                                                                         | nothing is restored with `--restore=false`; no program is relaunched                                                                                                                                                                |
| Empty Rex sessions                                                                                                                    | measured: a Rex session stays, with no windows, after its last program exits; an early failure leaves a terminal open with nothing running                                                              | decide [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) by the live `agent` role; treat the leftover Rex session as an [unbound container](../appendix-a-glossary.md#unbound-container) | an empty Rex session is never reported `Active`                                                                                                                                                                                     |
| Moved windows                                                                                                                         | measured: `session.transfer_window` moves a window; blocks keep their ids and programs                                                                                                                  | record Rex session and block per [role pane](../appendix-a-glossary.md#role-pane); raise [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved); never adopt                                      | a moved window is detected and never adopted                                                                                                                                                                                        |
| [Process quiescence](../appendix-a-glossary.md#process-quiescence-proof) and [verified exit](../appendix-a-glossary.md#verified-exit) | measured: close sends [hangup](../appendix-a-glossary.md#ext-hangup), then the program is gone in about a second; no receipt; a daemonized process survives `session.destroy`                           | all of [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor)                                                                                              | multiple panes, background jobs, escaped and daemonized writers, a [`user`](../appendix-a-glossary.md#user-pane) pane under the login program, crash mid-freeze                                                                     |
| Terminal mutation during a freeze                                                                                                     | measured: a split raises the `session.view` revision; a detached block appears only in `session.list_blocks`; no fence                                                                                  | compare the revision and the block set as drift detection                                                                                                                                             | a split or a new block during freeze aborts the close                                                                                                                                                                               |
| Hidden blocks                                                                                                                         | server document: an undo-close keeps a block running, hidden, for about a minute                                                                                                                        | list blocks with `session.list_blocks`; rely on OS holder and [orphan scans](../appendix-a-glossary.md#orphan-scan)                                                                                   | a block hidden by undo-close cannot hide a holder from close                                                                                                                                                                        |
| Terminal client: data stream                                                                                                          | measured: `data.connect` ticket, then a stream of one terminal's output; the stream closes with status 4000 when the block closes                                                                       | Rex control and data protocol client in [`kk`](../appendix-a-glossary.md#kk); embedded terminal emulator                                                                                              | real harness output is drawn correctly over a long session                                                                                                                                                                          |
| Terminal client: first paint                                                                                                          | measured: the stream starts with a Ghostty-format snapshot; `terminal.format` with `vt` returns a plain redraw                                                                                          | paint from `terminal.format`, then follow the stream; or read the snapshot                                                                                                                            | the first screen is painted with no output lost or drawn twice                                                                                                                                                                      |
| Terminal client: input                                                                                                                | measured: `block.event` (`key`, `paste`, `mouse`, `wheel`, `focus`) reaches the program                                                                                                                 | translate the caller's terminal input into `block.event` messages                                                                                                                                     | real Claude Code and Codex: keys, paste, mouse, signals, copy                                                                                                                                                                       |
| Terminal client: resize and ownership                                                                                                 | measured: `session.own_block` plus `terminal.resize` sets the size; with no viewer a terminal is 80 by 24 with no owner                                                                                 | claim shown blocks; resize on the caller's terminal size                                                                                                                                              | two kiki clients on one thread: sizes follow the owner                                                                                                                                                                              |
| Terminal client: reconnect                                                                                                            | measured: a reconnect token resumes the same Rex client id and its owned blocks; event numbers restart                                                                                                  | reconnect and resync in the kiki client                                                                                                                                                               | a dropped client connection recovers without disturbing the program                                                                                                                                                                 |
| [Caller-local focus](../appendix-a-glossary.md#caller-local-focus)                                                                    | not needed from Rex                                                                                                                                                                                     | per-client view; `AttachClient` registry and `RequestFocus` [relay](../appendix-a-glossary.md#ext-relay) in `kkd`; caller resolution from `REX_BLOCK`                                                 | two kiki clients; `kk switch` moves only the invoker                                                                                                                                                                                |
| Surviving the terminal application quitting                                                                                           | not applicable: kiki starts the server itself                                                                                                                                                           | run `kkd` and the server under the user's [service manager](../appendix-a-glossary.md#ext-service-manager)                                                                                            | quit the terminal application; [agents](../appendix-a-glossary.md#ext-agent) keep running                                                                                                                                           |
| Surviving the [Rex app](../appendix-a-glossary.md#rex-app) quitting or updating                                                       | unmeasured                                                                                                                                                                                              | start the server from `rex_bin` as kiki's own unit                                                                                                                                                    | quit and update the Rex app; the server and agents keep running                                                                                                                                                                     |
| Surviving `kkd` stopping                                                                                                              | none; this is the service manager's behavior                                                                                                                                                            | start the server as its own [launchd](../appendix-a-glossary.md#ext-launchd) job or transient [systemd](../appendix-a-glossary.md#ext-systemd) user unit                                              | kill `kkd` under each real service manager; the server and agents keep running                                                                                                                                                      |
| Surviving `kkd` stopping with no service manager                                                                                      | none                                                                                                                                                                                                    | under `kkd --foreground`, start the server as a detached process in its own session                                                                                                                   | kill `kkd` under a container supervisor and a [CI](../appendix-a-glossary.md#ext-ci) runner; the server and agents keep running                                                                                                     |
| macOS with no graphical login                                                                                                         | none                                                                                                                                                                                                    | install `kkd` and the server job in launchd's per-user, non-graphical domain                                                                                                                          | over [SSH](../appendix-a-glossary.md#ext-ssh) with no graphical login: install, kill `kkd`, log out; the server and agents keep running                                                                                             |
| Zero attached clients                                                                                                                 | measured: every probe step ran with no viewer                                                                                                                                                           | no step or proof reads a client                                                                                                                                                                       | a full lifecycle (create, [cascade](../appendix-a-glossary.md#cascade-reconciliation), close, reopen, repair) with zero attached clients                                                                                            |
| Linux                                                                                                                                 | unmeasured: every measured fact above is from macOS                                                                                                                                                     | the same [adapter](../appendix-a-glossary.md#ext-adapter)                                                                                                                                             | every gate above, on Linux                                                                                                                                                                                                          |
| Live handoff                                                                                                                          | no evidence that Rex offers it                                                                                                                                                                          | none in v1; a replaced server process is `Unverified`                                                                                                                                                 | handoff with a managed agent and re-proven [incarnation](../appendix-a-glossary.md#incarnation)                                                                                                                                     |

No change to Rex is required before these gates can pass. Six changes would each remove adapter work or tighten a proof, and kiki may ask for them:

- a working request key;
- a per-terminal environment option;
- a termination receipt (proof of which processes ended);
- a [mutation fence](../appendix-a-glossary.md#mutation-fence);
- a documented start for the data stream;
- access tokens.

Each is an optimization of something the adapter already makes safe.

**The risk.** Rex is free, closed source, and in preview, with no stable release. Kiki cannot fork it and cannot read its code. Every "measured" entry above is true of one build on one platform. Each must be measured again when the pinned version changes, and a pinned version that fails a gate is unsupported.

## Platform scope

The v1 runtime is local. [`kkd`](../appendix-a-glossary.md#kkd), the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server), and every [thread](../appendix-a-glossary.md#thread)'s [processes](../appendix-a-glossary.md#ext-process) run on one host (one machine) under one user.

[`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) needs to inspect local OS processes and file holders. So a remote [Rex](../appendix-a-glossary.md#rex) server cannot supply kiki's deletion proof, and remote terminal hosting stays out of scope.

**Viewing from another machine.** A person on another machine runs `kk attach` over [SSH](../appendix-a-glossary.md#ext-ssh) on the host. The [kiki client](../appendix-a-glossary.md#kiki-client) then runs on the host and draws in the SSH session's terminal. Rex has its own remote transports, such as SSH and [Tailscale](../appendix-a-glossary.md#ext-tailscale) (manual). Kiki does not use them in v1.

macOS and Linux are the supported platforms once their gates pass. Every measured fact in this chapter is from macOS so far. Linux is supported only once the same gates pass there.

"Local" does not mean "with a screen". A supported host can be a server reached over SSH, a container, or a [CI](../appendix-a-glossary.md#ext-ci) runner, with no desktop session and no attached client. Two of those modes have their own unproven gates in the table above: a host with no user [service manager](../appendix-a-glossary.md#ext-service-manager), and macOS with no graphical login. Each is supported only once its gate passes.

Kiki's freeze, holder inventory, and verified-exit proofs have no Windows evidence, and no Rex server has been measured on Windows. Windows support is a [roadmap](../16-roadmap.md) item gated on that evidence.
