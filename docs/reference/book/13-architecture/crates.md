# Package layout

This page describes the code: its parts, its locks, and how fast it must be.

## One package

Kiki is one [Rust](../appendix-a-glossary.md#ext-rust) package named `kiki`, built with [Cargo](https://doc.rust-lang.org/cargo/), Rust's build tool. It holds a library and one program, [`kk`](../appendix-a-glossary.md#kk). The program is a thin layer, so nearly everything is in the library.

The same program runs in five ways:

| Run as                                                                                     | By whom                                                           | Lives for                                                                                 |
| ------------------------------------------------------------------------------------------ | ----------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| [`kk <command>`](../09-commands.md)                                                        | You, a script, or an [agent](../appendix-a-glossary.md#ext-agent) | One action                                                                                |
| `kk`, the [TUI](../appendix-a-glossary.md#kk-tui)                                          | You                                                               | Until you leave it                                                                        |
| [`kk hook <event>`](../appendix-a-glossary.md#hook-entry), hidden                          | The [harness](../appendix-a-glossary.md#harness)                  | One event. `kk hook wait` stays until it has something to say                             |
| [`kk launch`](../appendix-a-glossary.md#kk-launch), hidden                                 | [Rex](../appendix-a-glossary.md#rex), in a new terminal           | An instant. It then replaces itself with the [harness](../appendix-a-glossary.md#harness) |
| [`kk watch`](../09-commands.md#kk-watch), the [watcher](../appendix-a-glossary.md#watcher) | Any command or hook                                               | Until it is stopped                                                                       |

One program means that [hooks](../appendix-a-glossary.md#ext-hook) and commands share one version of kiki's rules. A copy that runs for a long time, such as the watcher, stays older until it restarts.

The repo holds a [Bun](../appendix-a-glossary.md#ext-bun) placeholder today. The [first commit](../15-build-sequencing.md#first-commit) replaces it.

## Modules

A module is a named part of the library. These are the planned ones. Each hides its details behind a few functions.

| Module       | Its job                                                                                                                                                          | Rules                                                      |
| ------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------- |
| `cli`        | Reads arguments, prints results and [`--json`](../09-commands.md#output-for-scripts), sets [exit codes](../appendix-a-glossary.md#ext-exit-code)                 | [Commands](../09-commands.md)                              |
| `tui`        | Draws the [thread tree](../appendix-a-glossary.md#thread-tree) and [attention list](../appendix-a-glossary.md#attention-list). Calls the same functions as `cli` | [Interface](../10-interface/spec.md)                       |
| `config`     | Reads the settings file                                                                                                                                          | [Configuration](../11-configuration.md)                    |
| `caller`     | Works out who is calling and what they may do                                                                                                                    | [Authority](../04-authority.md#who-is-calling)             |
| `store`      | The only code that opens the database                                                                                                                            | [State schema](schema.md)                                  |
| `catchup`    | Compares the world with the database                                                                                                                             | [Catch-up](op-log-watcher.md)                              |
| `operations` | Runs the steps of the [operations journal](../appendix-a-glossary.md#operations-journal), and finishes or undoes them                                            | [One recovery path](../02-invariants.md#one-recovery-path) |
| `thread`     | Creates, closes, reopens, restarts, and repairs                                                                                                                  | [Threads](../03-threads.md)                                |
| `chain`      | Finds the [owned chain](../appendix-a-glossary.md#owned-chain) and the [finished tip](../appendix-a-glossary.md#finished-tip)                                    | [Revisions](../03-threads.md#revisions)                    |
| `update`     | [Base updates](../appendix-a-glossary.md#base-update): save, move, prove                                                                                         | [Cascade](../05-cascade.md)                                |
| `note`       | [Notes](../appendix-a-glossary.md#note) and [wakes](../appendix-a-glossary.md#wake)                                                                              | [Notes](../05-cascade.md#notes)                            |
| `arrive`     | [Gates](../appendix-a-glossary.md#gate), [folding](../appendix-a-glossary.md#fold), [landing detection](../appendix-a-glossary.md#landing-detection)             | [Arriving](../07-publishing.md)                            |
| `cleanup`    | Moves folders to the [trash](../appendix-a-glossary.md#trash) and empties it                                                                                     | [Cleanup](../03-threads.md#cleanup-and-trash)              |
| `watch`      | The [watcher](../appendix-a-glossary.md#watcher)'s loop                                                                                                          | [The watcher](op-log-watcher.md#the-watcher)               |
| `outside`    | The [interfaces](#fakes) to other programs                                                                                                                       | The rest of this chapter                                   |

Only `outside` may start another program or connect to one, with one exception: [`kk launch`](../appendix-a-glossary.md#kk-launch) becomes the [harness](../appendix-a-glossary.md#harness).

## Fakes

Everything outside kiki is reached through a [trait](https://doc.rust-lang.org/book/ch10-02-traits.html), which is Rust's word for an interface. Each trait has a real version and a [fake](../appendix-a-glossary.md#fake), a stand-in for tests. [Testing](../14-testing.md) says how they are used.

| Trait       | The real one                                                                                                                                                                                                               | Fast tests use                                                     |
| ----------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------ |
| `Jj`        | The `jj` program (`JjCli`)                                                                                                                                                                                                 | Real `jj`                                                          |
| `Processes` | The operating system's list of [processes](../appendix-a-glossary.md#ext-process), and [signals](../appendix-a-glossary.md#ext-signal)                                                                                     | Real processes                                                     |
| `Harness`   | [Claude Code](../appendix-a-glossary.md#claude-code) and [Codex](../appendix-a-glossary.md#codex) [adapters](../appendix-a-glossary.md#adapter-kiki)                                                                       | The [scripted harness](../appendix-a-glossary.md#scripted-harness) |
| `Rex`       | The control [API](../appendix-a-glossary.md#ext-api): [JSON](../appendix-a-glossary.md#ext-json) over a [WebSocket](../appendix-a-glossary.md#ext-websocket) on a [Unix socket](../appendix-a-glossary.md#ext-unix-socket) | A fake server                                                      |
| `GitHub`    | The [`gh`](../appendix-a-glossary.md#ext-gh) program                                                                                                                                                                       | A fake                                                             |
| `Clock`     | The system time                                                                                                                                                                                                            | A fake, so no test sleeps                                          |
| `Notifier`  | macOS notifications, or [your command](../11-configuration.md#notifications)                                                                                                                                               | A fake                                                             |

`Jj` and `Processes` also have fakes. A test may use them only [when the real one cannot show the case](../14-testing.md#when-a-unit-test-is-allowed).

## Stack

| Need              | Choice                                                                                                                                 |
| ----------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| Language          | [Rust](../appendix-a-glossary.md#ext-rust)                                                                                             |
| State             | [SQLite](../appendix-a-glossary.md#ext-sqlite) in [WAL mode](https://www.sqlite.org/wal.html), where reading does not wait for writing |
| SQLite library    | [`rusqlite`](https://docs.rs/rusqlite/latest/rusqlite/)                                                                                |
| Arguments         | [`clap`](https://docs.rs/clap/latest/clap/)                                                                                            |
| TUI               | [ratatui](../appendix-a-glossary.md#ext-ratatui)                                                                                       |
| Settings          | [TOML](../appendix-a-glossary.md#ext-toml)                                                                                             |
| WebSocket library | Chosen at the first build                                                                                                              |

[jj](../appendix-a-glossary.md#ext-jj) is used through its command line, so kiki works with the version you installed. [Rex](../appendix-a-glossary.md#rex) is closed source, so kiki never links its code.

## Locks

A [lock](../appendix-a-glossary.md#ext-lock) is like the key to a one-person room: whoever holds it goes in, and everyone else waits. Kiki uses two kinds.

- A **[thread lock](../appendix-a-glossary.md#thread-lock)**, one for each [thread](../appendix-a-glossary.md#thread). It covers an action that changes the thread, such as an update or a close.
- A **[repo lock](../appendix-a-glossary.md#repo-lock)**, one for each [repo](../appendix-a-glossary.md#ext-repository). It covers a short run of [jj](../appendix-a-glossary.md#ext-jj) commands.

They are file locks in `~/.local/share/kiki/locks/`. The operating system frees one when its program, and any [jj](../appendix-a-glossary.md#ext-jj) command still running for it, has ended. So a crash cannot leave one behind.

The order must always be the same:

1. thread locks, from ancestor to [descendant](../appendix-a-glossary.md#descendant);
2. then the repo lock;
3. then a short database write.

A [fold](../appendix-a-glossary.md#fold) locks the parent and the child, and not the child's siblings. A close with `--keep` locks the closing thread, then each of its children, one at a time.

Two programs that take locks in one order cannot wait for each other forever. A repo lock must be held only for a short run of jj commands. It must never be held while waiting for an [agent](../appendix-a-glossary.md#ext-agent), a [check](../appendix-a-glossary.md#check), or a person.

Database writes use [transactions](../appendix-a-glossary.md#ext-transaction) (changes that happen together or not at all). Keep them short, and run no other program inside one. [Catch-up](op-log-watcher.md#locks) says what happens when a lock is busy.

## Time budgets

An [agent](../appendix-a-glossary.md#ext-agent) waits for its [hooks](../appendix-a-glossary.md#ext-hook), so they must be quick. These are targets for a hook that finds nothing to do. A prompt hook may [wait longer](harness-adapter.md#hooks-never-block) while files are being moved.

| Measure                               | Budget |
| ------------------------------------- | ------ |
| Median (half of runs are faster)      | 100 ms |
| 95th percentile (19 of 20 are faster) | 300 ms |

Measured on 2026-11-30, on one Mac ([results](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md)):

| Step                                                                                                                 | Median   | Slowest of 20               |
| -------------------------------------------------------------------------------------------------------------------- | -------- | --------------------------- |
| Read [jj](../appendix-a-glossary.md#ext-jj)'s newest [operation](../appendix-a-glossary.md#ext-operation), jj 0.46.0 | 12–13 ms | 45 ms                       |
| A [Bun](../appendix-a-glossary.md#ext-bun) prototype hook: SQLite, then jj's operation heads                         | 17 ms    | 121 ms, and 584 ms compiled |

**Rust was not measured.** A hook on a real repo is part of [the probe](../15-build-sequencing.md#the-probe).

Other limits are in their own chapters: the [watcher](op-log-watcher.md#the-watcher)'s wait for a burst to end, the [quiet period](../11-configuration.md#finishing-and-updating) before an idle update, and the [speed rules](../14-testing.md#speed-rules) for tests.
