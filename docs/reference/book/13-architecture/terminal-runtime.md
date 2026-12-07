# Terminal runtime

Kiki runs each [agent](../appendix-a-glossary.md#ext-agent) in a terminal hosted by [Rex](../appendix-a-glossary.md#rex). Rex is a program that keeps terminals alive in the background while viewers come and go. In v1 you look at them in [Rex.app](../appendix-a-glossary.md#rex-app).

[D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md) chose Rex, and [D-0023](https://github.com/skeswa/kiki/blob/main/journal/decisions/0023-let-rex-app-draw-terminals.md) chose Rex.app as the viewer. Nothing here is built yet. Rex is closed source, so kiki knows it only from outside. Each claim about Rex has a label:

- **measured**: a [probe](../appendix-a-glossary.md#probe) ran it on 2026-11-27, against Rex 0.1.0-preview.25;
- **server document**: the server describes itself that way;
- **manual**: the public manual says so.

## Who owns what

| Thing                                                                                                                                      | Owner                                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------- |
| Terminals, their screens, and how they are arranged                                                                                        | [Rex](../appendix-a-glossary.md#rex)                                      |
| What you see                                                                                                                               | [Rex.app](../appendix-a-glossary.md#rex-app)                              |
| Which [thread](../appendix-a-glossary.md#thread) is which, its [workspace](../appendix-a-glossary.md#workspace), and when files may change | kiki, in its [database](schema.md)                                        |
| Whether a [process](../appendix-a-glossary.md#ext-process) runs                                                                            | the [operating system](../appendix-a-glossary.md#ext-os), which kiki asks |
| Whether the [agent](../appendix-a-glossary.md#ext-agent) is working or [idle](../05-cascade.md#idle-agents)                                | [hooks](harness-adapter.md), which report to kiki                         |

A Rex id, label, or reply never proves that a process ended, that an agent is idle, or which thread a terminal belongs to. Four measured facts show why:

- Two [Rex sessions](../appendix-a-glossary.md#rex-session) may have the same label.
- Moving a tab to another session keeps the terminal's id and program.
- With restore on, a restarted server brings back the same ids with different programs.
- A program can outlive its terminal.

Kiki uses three parts of Rex: the `rex` program, to start the server; its control [API](../appendix-a-glossary.md#ext-api), over a [WebSocket](../appendix-a-glossary.md#ext-websocket) on a [Unix socket](../appendix-a-glossary.md#ext-unix-socket); and a configuration file that kiki writes. It does not run `rex skill setup`, which adds a hook to [harnesses](../appendix-a-glossary.md#harness) (manual).

Any program that reaches the socket can control every terminal (manual). Kiki does not treat the socket as a wall between agents. See [Limits](../04-authority.md#limits).

## The dedicated server

Kiki has its own Rex server, the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). There is one per user. It is separate from any server you use yourself, and the two ran side by side without disturbing each other (measured).

```
rex --autostart=false server run
    --listen unix://<state_dir>/rex/server.sock
    --state-dir <state_dir>/rex/state
    --config <state_dir>/rex/init.lua
    --restore=false
    --max-sessions 0 --max-blocks 0
```

- `<state_dir>` is `~/.local/share/kiki`, from [Paths](../11-configuration.md#paths).
- `--restore=false` makes a restarted server come back empty (measured).
- The last two flags remove limits of 64 sessions and 1024 terminals (server document).
- `init.lua` holds only a comment. Kiki rewrites it before each start.
- The program is [`[rex] bin`](../11-configuration.md#rex), or `rex` on the `PATH`, or the copy inside Rex.app.

**When it starts.** A command that needs a terminal starts it: [`kk new`](../09-commands.md#kk-new), [`kk reopen`](../09-commands.md#kk-reopen), [`kk restart`](../09-commands.md#kk-restart), or [`kk switch`](../09-commands.md#kk-switch). [Hooks](../appendix-a-glossary.md#hook-entry) and the [watcher](../appendix-a-glossary.md#watcher) never do. Neither does a command from inside an [agent](../appendix-a-glossary.md#ext-agent): it ends with code 5. A server started inside an agent's [sandbox](../appendix-a-glossary.md#ext-sandbox) would pass that sandbox to every terminal.

**Starting it once:**

1. Take the [lock](../appendix-a-glossary.md#ext-lock) `locks/rex.lock`. Kiki takes this lock only while holding no other.
2. Connect to the socket. If a server answers, go to step 5.
3. If nothing answers and the recorded server [process](../appendix-a-glossary.md#ext-process) is gone, remove the old socket file. A killed server leaves one behind (measured). If that process is alive, stop with code 5.
4. Record a `starting` row and start the server, detached from this terminal, with no inherited files.
5. **Check it.** Ask the operating system which process is at the other end of the socket. `server.status` must report the same process id. That process must have been started with exactly the arguments above.
6. Record its `instance_id`, process id, and start time as `running`.

If `kk` dies between steps 4 and 6, the next command finds the server at step 2 and checks it. If step 5 fails, kiki neither uses nor stops that server. It ends with code 5 sends an [attention event](../appendix-a-glossary.md#attention-event), and lists the problem in [`kk repair`](../09-commands.md#kk-repair). A server started by hand without `--restore=false` is caught here.

**Version.** Kiki asks for control API revision 24. If the server cannot speak it, the command ends with code 5. A Rex version that kiki has not recorded only gets a warning. Rex says newer servers translate for older clients (server document).

**Environment.** Rex has no setting for one terminal's [environment variables](../appendix-a-glossary.md#ext-environment-variable). Every terminal gets the server's (measured). So kiki starts the server with a fixed list, copied from your [shell](../appendix-a-glossary.md#ext-shell): `HOME`, `USER`, `LOGNAME`, `SHELL`, `PATH`, `LANG`, `LC_*`, `TMPDIR`, and `SSH_AUTH_SOCK`. No `KIKI_*`, `REX_*`, or [harness](../appendix-a-glossary.md#harness) variable gets in. That keeps out a key or token that would override an [account](harness-adapter.md#launching-under-an-account)'s login. A change to your `PATH` takes effect at the next server start.

**Socket path.** macOS allows 104 bytes. A longer path made Rex exit with an error (measured). Kiki checks the length first and names the limit.

The server outlives `kk`. Whether it outlives the terminal app that started it is [not proven](#what-is-not-proven-yet).

## One session per thread

A [thread's](../appendix-a-glossary.md#thread) [terminal group](../appendix-a-glossary.md#terminal-group) is one [Rex session](../appendix-a-glossary.md#rex-session). Rex calls a tab a window, and a terminal a block.

- The session starts with one window and one terminal, the [agent terminal](../appendix-a-glossary.md#agent-terminal).
- You may open other terminals in it. Kiki never recreates them, but [cleanup](../appendix-a-glossary.md#cleanup) ends them, and the plan lists them.
- The session's label is `<repo>/<slug>`. It is only for reading.
- The server works with no viewer. A terminal nobody views is 80 columns by 24 rows (measured).

**An empty session is ordinary.** When a program ends, Rex closes its block and window, and the session stays with none (measured). So kiki asks whether the agent's recorded [process](../appendix-a-glossary.md#ext-process) runs, not whether a session exists.

**Listing.** A block outside any window is missing from `session.view` but appears in `session.list_blocks` (measured). Kiki uses the second. If the agent's block has moved to another session, kiki reports a missing terminal in [`kk repair`](../09-commands.md#kk-repair). It ends nothing, because the agent still runs.

**Events.** The [watcher](../appendix-a-glossary.md#watcher) keeps one control connection. Events on it are numbered from 1 with no gaps, and those sent while disconnected are lost (measured). So an event is a hint to look. A connection that falls 8 MiB behind is closed (server document).

Any program in a terminal can print a code that Rex turns into a status event (measured). Kiki ignores those.

## Launching an agent once

Two [agents](../appendix-a-glossary.md#ext-agent) in one [workspace](../appendix-a-glossary.md#workspace) would overwrite each other's work. [Rex](../appendix-a-glossary.md#rex) has no request key, a value that would let it spot a repeated call. Two calls with the same `idempotency_key` made two sessions (measured), although the manual describes one. So a lost reply could lead to two launches. Kiki lets both happen, and lets only one start an agent, as a ticket admits only the first person who shows it.

The call is one `session.create`:

```json
{
  "label": "app/login",
  "initial_windows": [
    {
      "window_label": "agent",
      "layout": {
        "block": {
          "flavor": "com.superlogical.terminal.shell",
          "label": "agent",
          "options": {
            "command": ["/path/to/kk", "launch", "<thread>", "<attempt>"],
            "cwd": "<workspace>",
            "shell": "none",
            "login": false
          }
        }
      }
    }
  ]
}
```

If the [thread](../appendix-a-glossary.md#thread)'s session still exists, for example in a restart, kiki adds a window to it with the same block. Everything below is the same.

1. Kiki writes a [session row](../appendix-a-glossary.md#session-row) with a new attempt number, state `planned`, and a deadline 60 seconds away.
2. It sends the call. If the program is missing, the whole call fails and leaves no session (measured).
3. [`kk launch`](../appendix-a-glossary.md#kk-launch) starts in the new terminal. It checks that it is in the thread's workspace folder. Rex accepts a folder that does not exist and starts in your home folder instead (measured). In the wrong folder it claims nothing and exits.
4. **It claims the attempt.** It takes the [thread lock](../appendix-a-glossary.md#thread-lock), so an update that moves files ends first. One [transaction](../appendix-a-glossary.md#ext-transaction) changes `planned` to `claimed` and records its [process id](../appendix-a-glossary.md#ext-process), start time, and terminal id, which Rex gives it as `REX_BLOCK` (measured). If the row is no longer `planned`, or the lock stays busy until the deadline, it prints why and exits. The harness does not inherit the lock.
5. It removes every `REX_*` variable, sets `KIKI_THREAD`, and replaces itself with the [harness](../appendix-a-glossary.md#harness). Replacing keeps the process id and start time, so the claim stays true. In this step it also [points the harness at the thread's account](harness-adapter.md#launching-under-an-account).
6. The [session-start hook](harness-adapter.md#session-start) reports in. The row becomes `running`, and the thread becomes `active`.

With `login` left on, Rex reported the system's `login` program, running as [root](../appendix-a-glossary.md#ext-root), and not the real one (measured). That is why `login` is `false`.

What each failure leads to:

| Failure                               | Result                                                                                                                                                                                                                         |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `kk` dies before the call             | no launcher appears; the attempt passes its deadline and becomes `failed`                                                                                                                                                      |
| The reply is lost                     | kiki does not call again. It waits for the claim, which names the terminal                                                                                                                                                     |
| The call ran twice                    | the first launcher claims; the second exits                                                                                                                                                                                    |
| A launcher starts after the deadline  | the row is `failed`, so it exits                                                                                                                                                                                               |
| Claim and deadline at the same moment | both are changes from `planned`; the database lets one win                                                                                                                                                                     |
| The launcher dies after the claim     | its process is gone, so [catch-up](op-log-watcher.md#what-catch-up-looks-at) ends the row                                                                                                                                      |
| The harness never reports             | at the deadline, the terminal is [ended](#ending-a-terminal) and creation is [undone](../03-threads.md#creating-a-thread). A failed [reopen](../03-threads.md#reopening) returns to `closed`. A failed restart shows `blocked` |

**Leftover sessions.** A session that belongs to no thread, and whose programs have all ended, is destroyed. One that still runs something is listed as a duplicate terminal in [`kk repair`](../09-commands.md#kk-repair). Kiki never ends running programs that it cannot tie to a thread.

A program that fails in its first quarter second leaves its terminal open with the [exit code](../appendix-a-glossary.md#ext-exit-code) (measured). So the launcher's message stays readable.

## Showing a thread

[`kk switch`](../09-commands.md#kk-switch) shows a [thread](../appendix-a-glossary.md#thread) in [Rex.app](../appendix-a-glossary.md#rex-app) (manual, not yet tested; see [Observations](../15-build-sequencing.md#observations)):

1. Start the server if needed, and open Rex.app if it is closed.
2. Ask the server which viewers are attached.
3. With one viewer, ask it to show the thread's session, with `client.perform`.
4. With none or several, print the session's label and end with code 4. Kiki does not guess which window you meant.

`client.perform` works only if the app's Remote Control setting is on. It is off by default (manual).

**On a home Mac**, nobody sits at the screen, and you reach it over [SSH](../appendix-a-glossary.md#ext-ssh). The plan is to see its terminals in Rex.app on the laptop, connected to that Mac's dedicated server through Rex's own list of hosts. The owner called this probable, not final ([D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md)). None of it is tested; [home Mac probe](../15-build-sequencing.md#home-mac-probes) M3 comes first. Until then, `kk switch` over SSH finds no viewer and prints the session's label.

Nothing else needs a viewer. A thread with no running [agent](../appendix-a-glossary.md#ext-agent) still has its session, and `kk switch` names [`kk restart`](../09-commands.md#kk-restart).

**Is someone looking?** A [wake](../appendix-a-glossary.md#wake) that must restart the [harness](../appendix-a-glossary.md#harness) waits while Rex.app shows that terminal, up to [`[wake] restart_after`](../11-configuration.md#notes-and-wakes). A viewed terminal has an owner, and an unviewed one had none (measured with a test client, not with Rex.app). If kiki cannot tell, it waits the full time.

## Ending a terminal

Kiki ends terminals for [cleanup](../appendix-a-glossary.md#cleanup), restart, and a failed launch. A restart ends only the [agent](../appendix-a-glossary.md#ext-agent) terminal.

1. **List first.** Note the recorded [harness](../appendix-a-glossary.md#harness) [process](../appendix-a-glossary.md#ext-process), the [processes](../appendix-a-glossary.md#ext-process-descendant) under it and under each terminal, and the start time of each.
2. **Ask [Rex](../appendix-a-glossary.md#rex)** to close, with `block.close` or `session.destroy`. Rex sends [hang-up](../appendix-a-glossary.md#ext-hangup). A program that caught or ignored it was gone about one second later (measured).
3. **Wait** up to 5 seconds, and check each listed process by id and start time.
4. **[Signal](../appendix-a-glossary.md#ext-signal) what remains**: `SIGTERM`, then `SIGKILL` after 5 more seconds. Kiki compares the start time again right before each signal.
5. **Look in the folder.** Find processes whose current folder is inside the [workspace](../appendix-a-glossary.md#workspace). A process that moved to its own [session](../appendix-a-glossary.md#ext-session), as a [daemon](../appendix-a-glossary.md#ext-daemon) does, survived `session.destroy` (measured). Kiki reports those and does not end them.

- **A lost reply is harmless.** Asking again to close something that is gone counts as done.
- **If the harness is still alive** after step 4, the operation is [stuck](op-log-watcher.md#finishing-interrupted-work), and the folder is not moved.
- **A reused process id** has another start time, so kiki leaves that program alone. macOS cannot check and signal in one act, so a tiny gap remains.
- **A process that kiki may not inspect** is reported, not signaled.

A process that stays behind does no harm to saved files. [Cleanup](../appendix-a-glossary.md#cleanup) moves the folder to the [trash](../appendix-a-glossary.md#trash) instead of deleting it. A program that still works inside the folder goes on writing to the moved one. Kiki [notices such a late edit](schema.md#trash) and keeps the folder.

## After a server restart

A changed `instance_id` means a new server. It changed on every restart (measured). Kiki then does this in one [transaction](../appendix-a-glossary.md#ext-transaction):

- It ends the old server row.
- It clears each [thread's](../appendix-a-glossary.md#thread) [Rex](../appendix-a-glossary.md#rex) session.
- It ends each [session row](../appendix-a-glossary.md#session-row) whose [process](../appendix-a-glossary.md#ext-process) is gone.

Those threads show [`stopped`](../03-threads.md#agent-display), not `blocked`, and the same holds after the machine restarts. [`kk repair`](../09-commands.md#kk-repair) lists the restart, and one [attention event](../appendix-a-glossary.md#attention-event) names them. No agent starts by itself. [`kk restart --all`](../09-commands.md#kk-restart) resumes the conversation of each `stopped` or crashed thread in a new session, up to the [agent cap](../appendix-a-glossary.md#agent-cap). Files and revisions are untouched.

**An agent may survive its server.** When the server was killed, an ordinary program ended, but one that ignored [hang-up](../appendix-a-glossary.md#ext-hangup) kept running (measured). Its row stays live, so kiki refuses to start a second agent there. `kk repair` offers the [owner](../appendix-a-glossary.md#owner) to end it.

If the server only fails to answer, kiki changes nothing. A command that needs it ends with code 5.

## What was measured

All of this comes from one build on one machine: [Rex](../appendix-a-glossary.md#rex) 0.1.0-preview.25, control [API](../appendix-a-glossary.md#ext-api) revision 24, macOS 26.5.1 on arm64, 2026-11-27. The [investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-27-rex-terminal-runtime.md) and its [evidence](https://github.com/skeswa/kiki/blob/main/journal/evidence/rex-terminal-runtime/2026-11-27/README.md) hold the details. Each fact must be measured again when the Rex version changes.

| Measured fact                                                                                                      | What it means for kiki                                                                           |
| ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------ |
| Socket, state folder, and configuration are set by flags; your own server was undisturbed                          | a [dedicated server](#the-dedicated-server) is safe                                              |
| A 126-byte socket path failed                                                                                      | check the length first                                                                           |
| `instance_id` changed on every restart                                                                             | it identifies one server run, together with the [process](../appendix-a-glossary.md#ext-process) |
| `session.create` made a session, window, and terminal, or nothing                                                  | no half-made groups                                                                              |
| With `shell: "none"` and `login: false`, the program was the server's direct child with exact arguments and folder | `kk launch` runs as planned                                                                      |
| A missing folder was accepted                                                                                      | `kk launch` checks its folder                                                                    |
| Terminals inherit the server's environment; `REX_BLOCK` and `REX_BIN_DIR` are added                                | start the server with a fixed list                                                               |
| `terminal.process` did not return arguments                                                                        | kiki asks the operating system                                                                   |
| A repeated request key made two sessions; unknown parameters were accepted silently                                | [claim in the database](#launching-an-agent-once); never test for a feature by sending it        |
| After an exit, the block and window closed and the session stayed                                                  | look at the process, not the session                                                             |
| A program that failed at once left its terminal open                                                               | the error stays readable                                                                         |
| `block.close` sent hang-up; the program was gone in about a second                                                 | a polite ending is usually enough                                                                |
| A process in its own [session](../appendix-a-glossary.md#ext-session) survived `session.destroy`                   | check, report, and use [trash](../appendix-a-glossary.md#trash)                                  |
| After `SIGKILL` of the server, a program ignoring hang-up survived, and the socket file stayed                     | refuse a second [agent](../appendix-a-glossary.md#ext-agent); remove a dead socket file          |
| With restore off, a restart came back empty and wrote no saved sessions                                            | always off                                                                                       |
| With restore on, the same ids came back running a login [shell](../appendix-a-glossary.md#ext-shell)               | check the server's arguments                                                                     |
| A moved tab kept its ids and program                                                                               | an id does not name a [thread](../appendix-a-glossary.md#thread)                                 |
| A detached block was only in `session.list_blocks`                                                                 | list with that call                                                                              |
| Events are numbered on one connection and restart at 1 after a reconnect                                           | events are hints                                                                                 |
| Labels may repeat                                                                                                  | labels are for people                                                                            |

The stream probe of the same day also measured typing, resizing, and reading a screen over the API. Kiki does not need those in v1. They matter for the [terminal client](../16-roadmap.md) after v1.

## What is not proven yet

[Build sequencing](../15-build-sequencing.md#the-probe) tests these:

- [Rex.app](../appendix-a-glossary.md#rex-app) can open the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) next to your own.
- `kk` can move one Rex.app window and leave others alone.
- A terminal's owner shows whether Rex.app displays it.
- The server survives when the terminal app that started it quits, when Rex.app quits or updates, and when the Mac sleeps. On a home Mac, it must also survive the end of the [SSH](../appendix-a-glossary.md#ext-ssh) session that started it; see the [home Mac probes](../15-build-sequencing.md#home-mac-probes).
- [Claude Code](../appendix-a-glossary.md#claude-code) and [Codex](../appendix-a-glossary.md#codex) work under `kk launch`, and closing lets each save its conversation.
- A [process](../appendix-a-glossary.md#ext-process) keeps its start time when `kk launch` replaces itself, and `kk` can read start times, arguments, and current folders of your processes on macOS.
- A block closed with "undo" in Rex.app keeps running, hidden, for about a minute (server document). Whether `session.list_blocks` shows it is unknown. Steps 3 to 5 of [ending](#ending-a-terminal) do not depend on it.
- A terminal on this server can reach the [Keychain](../appendix-a-glossary.md#ext-keychain), where [Claude Code](../appendix-a-glossary.md#claude-code) keeps its login. A home Mac has nobody at its screen, so this must hold there; see the [account probes](../15-build-sequencing.md#account-probes).
- Rex.app on the laptop can show, and type into, a terminal of the dedicated server on a home Mac. Rex keeps a list of other servers, which it calls hosts (read from the help of `rex hosts`). Nothing more is known.
- A newer Rex may have request keys.

If the first two fail, kiki builds its own terminal client, as [D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md) planned. It does not go back to [tmux](../appendix-a-glossary.md#ext-tmux).

Linux is [after v1](../appendix-a-glossary.md#after-v1), and nothing was measured there.
