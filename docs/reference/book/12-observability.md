# Observability

This chapter says how you find out what your [agents](appendix-a-glossary.md#ext-agent) are doing, and how kiki gets your attention. Nothing here is built yet. Signals from a [harness](appendix-a-glossary.md#harness) are documented, not yet tested; see [Observations](15-build-sequencing.md#observations).

## Ways to see what is happening

| You want to know                                                        | Look at                                                                                                                                        |
| ----------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| Which [threads](appendix-a-glossary.md#thread) exist and how they stand | [`kk ls`](09-commands.md#kk-ls), or the [TUI](appendix-a-glossary.md#kk-tui)                                                                   |
| Who needs you now                                                       | The TUI's [attention list](appendix-a-glossary.md#attention-list), or [`kk status`](09-commands.md#kk-status) in a repo with no current thread |
| Why one thread is waiting                                               | `kk status` with its name                                                                                                                      |
| What [revisions](appendix-a-glossary.md#ext-revision) it has            | [`kk log`](09-commands.md#kk-log)                                                                                                              |
| What an [agent](appendix-a-glossary.md#ext-agent) is saying and doing   | Its [terminal](appendix-a-glossary.md#ext-terminal), through [`kk switch`](09-commands.md#kk-switch)                                           |
| What happened, and who did it                                           | [`kk events`](09-commands.md#kk-events)                                                                                                        |
| Whether kiki is watching                                                | [`kk watch --status`](09-commands.md#kk-watch)                                                                                                 |

You never need to keep a screen open. A command [catches up](appendix-a-glossary.md#catch-up) before it prints, so it shows what is true now, even after hours away. Catching up may finish interrupted work, but [looking](02-invariants.md#looking-changes-nothing) at a thread does not change its files. (A [base update](appendix-a-glossary.md#base-update) that was waiting may still happen, at a [safe moment](appendix-a-glossary.md#safe-moment).)

Kiki judges an agent by its [process](appendix-a-glossary.md#ext-process) and by the [hooks](appendix-a-glossary.md#ext-hook) its [harness](appendix-a-glossary.md#harness) runs, never by the text on the terminal. If the harness reports nothing, the agent shows as `working`. A hung agent looks the same, so `kk ls` also shows how long ago its last hook ran. Kiki does not restart it. [Agent display](03-threads.md#agent-display) has the words.

## Attention events

An [attention event](appendix-a-glossary.md#attention-event) is something you may need to act on. Its name is also its key in [Notifications](11-configuration.md#notifications).

| Event                                             | Level  | What happened                                                                                                                                                                                                                           | What you can do                                                                                                      |
| ------------------------------------------------- | ------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| `agent_blocked`                                   | `loud` | The [agent](appendix-a-glossary.md#ext-agent) waits on a permission prompt, or its turn [ended `blocked`](13-architecture/harness-adapter.md#results-from-children): it stopped short after being asked to finish, or an error ended it | Answer it in the [terminal](appendix-a-glossary.md#ext-terminal): [`kk switch`](09-commands.md#kk-switch)            |
| `agent_crashed`                                   | `loud` | The [harness](appendix-a-glossary.md#harness) [process](appendix-a-glossary.md#ext-process) ended by itself                                                                                                                             | [`kk restart`](09-commands.md#kk-restart)                                                                            |
| [`conflicted`](appendix-a-glossary.md#conflicted) | `loud` | A [base update](appendix-a-glossary.md#base-update) left [conflicts](appendix-a-glossary.md#ext-conflict)                                                                                                                               | Usually wait: an [autonomous](appendix-a-glossary.md#autonomous) agent is told to fix them                           |
| [`recovery`](appendix-a-glossary.md#recovery)     | `loud` | An update could not prove that every edit was kept                                                                                                                                                                                      | [`kk repair`](09-commands.md#kk-repair)                                                                              |
| [`diverged`](appendix-a-glossary.md#diverged)     | `loud` | The [revisions](appendix-a-glossary.md#ext-revision) are not one straight chain, so updates stopped                                                                                                                                     | `kk repair`                                                                                                          |
| `gate_failed`                                     | `loud` | [A check](appendix-a-glossary.md#check) failed for the last time                                                                                                                                                                        | [`kk status`](09-commands.md#kk-status) shows the output                                                             |
| `approval_wanted`                                 | `loud` | [Proposed](appendix-a-glossary.md#proposed) work waits for your yes                                                                                                                                                                     | [`kk approve`](09-commands.md#kk-approve)                                                                            |
| `delivery_failed`                                 | `loud` | Every try to give a [note](appendix-a-glossary.md#note) or to [wake](appendix-a-glossary.md#wake) an agent was used. This includes a [lost note](05-cascade.md#notes) still not seen after one continued turn                           | `kk switch`, or `kk restart`                                                                                         |
| `trash_disk_low`                                  | `loud` | The disk that holds the [trash](appendix-a-glossary.md#trash) is nearly full                                                                                                                                                            | [`kk trash`](09-commands.md#kk-trash)                                                                                |
| `trash_late_edit`                                 | `loud` | A folder in the trash changed after [cleanup](appendix-a-glossary.md#cleanup)                                                                                                                                                           | `kk trash`, then restore it if you need it                                                                           |
| `operation_stuck`                                 | `loud` | An interrupted action can be neither finished nor undone                                                                                                                                                                                | `kk repair`                                                                                                          |
| `rex_server_bad`                                  | `loud` | The [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) is not usable                                                                                                                                                   | `kk repair`                                                                                                          |
| `rex_restarted`                                   | `loud` | The [Rex](appendix-a-glossary.md#rex) server restarted, so its agents are `stopped`                                                                                                                                                     | `kk restart --all`                                                                                                   |
| `updates_in_place`                                | `loud` | The repo's disk cannot make an [APFS clone](appendix-a-glossary.md#ext-apfs-clone), so its updates [move files in place](05-cascade.md#when-the-disk-cannot-clone), which is less safe. Raised once for each repo                       | Move the repo to an APFS disk, or accept the risk. [`kk repo ls`](09-commands.md#kk-repo) keeps showing it           |
| `usage_limit`                                     | `loud` | An [account](appendix-a-glossary.md#account) reached its [usage limit](appendix-a-glossary.md#ext-usage-limit), and kiki did not move the thread                                                                                        | Wait for the reset, or `kk restart <thread> --account <name>`                                                        |
| [`landed`](appendix-a-glossary.md#land)           | `soft` | Work landed and its [thread](appendix-a-glossary.md#thread) was cleaned up                                                                                                                                                              | Nothing                                                                                                              |
| `children_stopped`                                | `soft` | No [helper](appendix-a-glossary.md#helper) of a [parent](appendix-a-glossary.md#parent-thread) is running or proposed any more                                                                                                          | Nothing; the parent is told                                                                                          |
| `base_change_undone`                              | `soft` | A second [`kk done`](09-commands.md#kk-done) finished work that [undoes the last base update](05-cascade.md#edits-that-undo-an-update) in some files. The detail names them                                                             | Read the files. It stays in the attention list until the work [lands](appendix-a-glossary.md#land) or you dismiss it |
| `subagent_assumed_ended`                          | `soft` | No hook carried a [subagent](appendix-a-glossary.md#ext-subagent)'s id for 30 minutes, so kiki [counted it as gone](05-cascade.md#background-tasks-and-subagents) and updated the thread                                                | Nothing, unless the subagent was still working                                                                       |
| `handed_off`                                      | `soft` | Kiki moved a thread to another account after a usage limit                                                                                                                                                                              | Nothing                                                                                                              |

- A permission prompt raises `agent_blocked` only when the harness reports it. Kiki never answers the prompt.
- A [guarded](appendix-a-glossary.md#guarded) thread is never woken for conflicts, so they wait for you.
- Some states are only listed, such as a `stale` thread. They raise no event.
- [At a usage limit](13-architecture/harness-adapter.md#at-a-usage-limit) says when `usage_limit` and `handed_off` are raised. While a thread waits at a limit, [Claude Code](appendix-a-glossary.md#claude-code) continues by itself after the reset.

The [attention list](10-interface/spec.md#attention-list) shows an event until its cause is gone. Good news, such as `landed`, never enters that list. `base_change_undone` stays in the list while its thread is open, so it leaves when the work lands. It is the one event that you may also dismiss before then. How you dismiss it is not designed yet.

## Notifications

The [watcher](appendix-a-glossary.md#watcher) sends a notification for each `loud` or `soft` event. A `soft` one makes no sound. `[notifications] provider` chooses how:

- **`macos`** shows a macOS notification that names the [thread](appendix-a-glossary.md#thread) and the event. Clicking it does nothing in [v1](appendix-a-glossary.md#v1).
- **`command`** runs a program of yours. Kiki starts it directly, without a [shell](appendix-a-glossary.md#ext-shell), and writes the event to its [standard input](appendix-a-glossary.md#ext-standard-streams) as [JSON](appendix-a-glossary.md#ext-json). The object is the one that [`kk events --json`](09-commands.md#kk-events) prints.
- **`off`** sends nothing.

On a Mac that you are not sitting at, such as a home Mac, nobody sees a macOS notification. Use `command` there, with a program that sends the event to where you are.

```toml
[notifications]
provider = "command"
command  = ["/usr/local/bin/kiki-notify", "--channel", "shop"]
```

For `command`:

- It runs once for each event and may take 10 seconds. Kiki then stops it and does not try again.
- If it fails, only that notification is lost. The event stays in `kk events` and the thread keeps its state.
- It runs as you, outside any [agent](appendix-a-glossary.md#ext-agent)'s [sandbox](appendix-a-glossary.md#ext-sandbox).

The watcher marks each event in the database after sending it, so a restarted watcher does not send them twice. A crash at just the wrong time can repeat one.

A notification is only a nudge. It gives no permission, and kiki does not know if you saw it.

## Events

Everything that happens is one row in the [event list](appendix-a-glossary.md#event-list). Each row has:

| Field       | Meaning                                                                                                                                  |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| `seq`       | A number that only grows. It is also the [cursor](appendix-a-glossary.md#ext-cursor) for [`kk events --since`](09-commands.md#kk-events) |
| `time`      | When kiki recorded it                                                                                                                    |
| `repo_id`   | The repo                                                                                                                                 |
| `thread_id` | The [thread](appendix-a-glossary.md#thread), or `null` for the whole repo                                                                |
| `actor`     | Who did it: `owner`, a thread id, or `kiki` for something kiki did or found by itself                                                    |
| `kind`      | What happened                                                                                                                            |
| `detail`    | More, as [JSON](appendix-a-glossary.md#ext-json). It depends on `kind`                                                                   |

Kinds cover these areas:

- **threads**: created, failed, finished a [revision](appendix-a-glossary.md#ext-revision), detached, closed, reopened, restarted, settings changed;
- **[agents](appendix-a-glossary.md#ext-agent)**: turn started, turn ended, crashed, blocked, subagent assumed ended;
- **[accounts](appendix-a-glossary.md#account)**: usage limit seen, handed off, wrong account folder;
- **updates**: started, done with the time the clone took (`clone_ms`), conflicted, recovery, [diverged](appendix-a-glossary.md#diverged), moved in place;
- **[notes](appendix-a-glossary.md#note) and [wakes](appendix-a-glossary.md#wake)**: saved, given, seen, used up;
- **[arriving](appendix-a-glossary.md#arrive)**: [proposed](appendix-a-glossary.md#proposed), each check's result, ready, approved, rejected, [folded](appendix-a-glossary.md#fold) with its [jj operation](appendix-a-glossary.md#ext-operation) ids, fold failed, [landed](appendix-a-glossary.md#land);
- **[trash](appendix-a-glossary.md#trash)**: folder moved in, late edit, restored, deleted;
- **repair**: a choice was taken, an operation is stuck;
- **refusals**: a command that a caller may not run.

Refusals answer questions such as "did an agent try to open a [pull request](appendix-a-glossary.md#ext-pull-request)?". The actor is kiki's best reading of who called; [Limits](04-authority.md#limits) says how it can be wrong.

Events hold names, paths, [commit](appendix-a-glossary.md#ext-commit) ids, and short messages, such as a failed check's last lines. They are not a transcript of the conversation. They stay on your Mac, unless your own notification program sends one away. Kiki's one network call that is on by default is the read-only [GitHub lookup](11-configuration.md#github) for work you already pushed. [The record of what happened](04-authority.md#the-record-of-what-happened) has the rest.

## When the watcher is not running

The [watcher](appendix-a-glossary.md#watcher) holds no state. If it is killed, nothing is lost except speed:

- [Hooks](appendix-a-glossary.md#ext-hook) still [catch up](appendix-a-glossary.md#catch-up), so working [agents](appendix-a-glossary.md#ext-agent) still get updates and [notes](appendix-a-glossary.md#note).
- Any [`kk`](appendix-a-glossary.md#kk) command catches up and starts the watcher again.
- Hooks and commands may finish or undo interrupted work. But a hook starts due work only for its own [thread](appendix-a-glossary.md#thread), and a command starts only what it was asked for. The watcher starts the rest, such as updating another idle thread.
- Until it runs, no notifications are sent, and nobody notices a crashed agent or a [jj](appendix-a-glossary.md#ext-jj) command you ran by hand.
- No new [deep repair check](03-threads.md#repair) runs, so `kk ls` shows no new missing terminal or workspace. `kk repair` still checks for itself.

After a reboot, nothing runs until your next `kk` command. Agents then show `stopped`, and [`kk restart --all`](09-commands.md#kk-restart) starts them again. [Starting and stopping the watcher](13-architecture/op-log-watcher.md#starting-and-stopping-the-watcher) has the details.

[`kk watch --status`](09-commands.md#kk-watch) tells you if it runs:

```text
$ kk watch --status
running, process 48213, since 09:12, last catch-up 3 seconds ago
```

If it keeps stopping, [`kk events`](09-commands.md#kk-events) and [`kk config show`](09-commands.md#kk-config) are the first places to look. A broken configuration file stops its work.
