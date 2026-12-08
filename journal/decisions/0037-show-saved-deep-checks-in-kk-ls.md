# D-0037: The watcher runs the deep repair checks, and `kk ls` shows what it saved

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #59](https://github.com/skeswa/kiki/issues/59).
- Topic: Repair
- Supersedes: —
- Superseded by: —

## Decision

Some [repair](../../docs/reference/book/03-threads.md#repair) problems can be found only by asking [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) or [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj): a terminal that is missing or doubled in Rex, and a [workspace](../../docs/reference/book/appendix-a-glossary.md#workspace) that jj no longer knows. These are the deep checks.

- **The [watcher](../../docs/reference/book/appendix-a-glossary.md#watcher) runs them**, on its timer and on Rex events. It saves what it finds in the database, with the time of the check.
- **`kk ls` and the [TUI](../../docs/reference/book/appendix-a-glossary.md#kk-tui)'s [attention list](../../docs/reference/book/appendix-a-glossary.md#attention-list) read the saved results.** They call no Rex and run no jj for them. They show when each result was checked. With no watcher running, nothing new shows.
- **`kk repair` still runs the checks live** before it fixes anything.

The results are saved in a new table, added by migration 3 of the [state schema](../../docs/reference/book/13-architecture/schema.md#migrations).

## Why

Before this, only `kk repair` looked for these problems, so a missing terminal stayed hidden until the owner thought to run it. Running the checks inside `kk ls` would cost a Rex call and a jj run for every repo, every time, and `kk ls` must be fast. The watcher already wakes on Rex events and a timer, so it can pay that cost in the background.

## Alternatives and consequences

- **Leave them to `kk repair` only.** Rejected: the owner would not learn of a problem until they went looking.
- **Run the checks live in `kk ls`.** Rejected: too slow for a command that agents and the TUI run often.

Cost: a result can be old. `kk ls` shows its age, and `kk repair` checks again before acting.

## Links

[Repair](../../docs/reference/book/03-threads.md#repair) · [The watcher](../../docs/reference/book/13-architecture/op-log-watcher.md#the-watcher) · [`kk ls`](../../docs/reference/book/09-commands.md#kk-ls) · [Issue #59](https://github.com/skeswa/kiki/issues/59)
