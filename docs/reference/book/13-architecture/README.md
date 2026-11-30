# Architecture

This chapter shows the parts of kiki and what each one owns. The earlier chapters say how kiki must behave, and they [win](../../) over this one.

Kiki is one [Rust](../appendix-a-glossary.md#ext-rust) program, [`kk`](../appendix-a-glossary.md#kk). No permanent server sits behind it ([D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md)). Each run of `kk` reads the world, does its job, and exits. The [watcher](../appendix-a-glossary.md#watcher) is the same program in a loop.

```mermaid
flowchart LR
    owner["owner's shell"] --> kk["kk<br/>commands and TUI"]
    harness["harness in a terminal<br/>Claude Code or Codex"] -- "the agent runs" --> kk
    harness -- "runs at set moments" --> hook["kk hook"]
    watch["kk watch<br/>the watcher"]
    kk -. "starts if missing" .-> watch
    hook -. "starts if missing" .-> watch

    kk --> catchup["catch-up"]
    hook --> catchup
    watch --> catchup

    catchup --> db[("SQLite<br/>state.db")]
    catchup --> jj["jj<br/>workspaces, revisions"]
    catchup --> rex["dedicated Rex server<br/>terminals"]

    rex -- "starts" --> launch["kk launch"]
    launch -- "becomes" --> harness
    rexapp["Rex.app"] -- "draws" --> rex
    kk -. "kk switch" .-> rexapp
    kk -. "only for pull requests<br/>and one lookup" .-> gh["gh, GitHub"]
```

## Parts

| Part                                                    | What it owns                                                                                                                                                    | What it must not decide                                                            |
| ------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| [`kk`](../appendix-a-glossary.md#kk)                    | Every rule and every action                                                                                                                                     | What you meant, when it [cannot tell](../02-invariants.md#kiki-never-guesses)      |
| [Hooks](../appendix-a-glossary.md#hook-entry)           | Telling kiki that a turn started, a step ended, or a turn ended                                                                                                 | Whether a tool may run                                                             |
| [Watcher](../appendix-a-glossary.md#watcher)            | Promptness and notifications                                                                                                                                    | Anything. It has no state                                                          |
| [SQLite](../appendix-a-glossary.md#ext-sqlite) database | Kiki's own records                                                                                                                                              | What is in the repo or in a terminal                                               |
| [jj](../appendix-a-glossary.md#ext-jj)                  | [Revisions](../appendix-a-glossary.md#ext-revision), [workspaces](../appendix-a-glossary.md#ext-workspace), [conflicts](../appendix-a-glossary.md#ext-conflict) | Which [thread](../appendix-a-glossary.md#thread) owns what                         |
| [Rex](../appendix-a-glossary.md#rex)                    | Terminals and their contents                                                                                                                                    | Whether a process ended or an [agent](../appendix-a-glossary.md#ext-agent) is idle |
| [Harness](../appendix-a-glossary.md#harness)            | The conversation, and its own permission prompts                                                                                                                | When kiki may change files                                                         |

The [hook](../appendix-a-glossary.md#ext-hook) and [Rex.app](../appendix-a-glossary.md#rex-app) arrows are documented, not yet tested; see [Observations](../15-build-sequencing.md#observations).

## How one change travels

Thread `auth-tests` was started from thread `auth`.

1. The [agent](../appendix-a-glossary.md#ext-agent) in `auth` runs [`kk done -m "Add login"`](../09-commands.md#kk-done). The command [catches up](../appendix-a-glossary.md#catch-up), commits, and sees that `auth` has a new [finished tip](../appendix-a-glossary.md#finished-tip).
2. It writes one waiting [base update](../appendix-a-glossary.md#base-update) for `auth-tests` in the database.
3. At the next [safe moment](../05-cascade.md#safe-moments) in `auth-tests`, one of three programs carries it out: a [hook](../appendix-a-glossary.md#hook-entry) of `auth-tests` itself, its agent's [`kk sync`](../09-commands.md#kk-sync), or the [watcher](../appendix-a-glossary.md#watcher).
4. It [saves, moves, and proves](../05-cascade.md#saving-before-moving). It then records the result and a [note](../appendix-a-glossary.md#note) together.
5. The note reaches the agent through its [harness](harness-adapter.md).

A hook starts due work only for its own thread. A command starts only the work it was asked for. The watcher starts the rest. Any of them may [finish or undo](op-log-watcher.md#finishing-interrupted-work) interrupted work.

If the program is killed after any of these steps, the next catch-up [continues](op-log-watcher.md#finishing-interrupted-work).

## Read in this order

1. [Package layout](crates.md): the code, the locks, and the time budgets.
2. [Catch-up and the watcher](op-log-watcher.md): how kiki learns what happened.
3. [State schema](schema.md): the tables.
4. [Terminal runtime](terminal-runtime.md): [Rex](../appendix-a-glossary.md#rex), launching, and ending terminals.
5. [Harness adapter](harness-adapter.md): [Claude Code](../appendix-a-glossary.md#claude-code) and [Codex](../appendix-a-glossary.md#codex).
6. [Remote access](remote-access.md): after v1.

Two pages remain only so that old links work: [Daemon](daemon.md) and [gRPC service](grpc.md).
