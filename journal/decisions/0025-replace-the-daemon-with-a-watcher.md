# D-0025: Replace the daemon with a disposable watcher

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, for working fully with no TUI open and for Rust; agent, 2026-11-30, for the watcher that meets it, stated to the owner without objection; source: the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Architecture
- Supersedes: the daemon, gRPC, and four-crate design; [D-0016](0016-fence-repo-unregister.md); [D-0017](0017-scope-event-cursors.md); the daemon startup rule in [D-0019](0019-prefer-fast-end-to-end-tests.md)
- Superseded by: —

## Decision

Kiki is one Rust package with one program, `kk`. All of kiki's own state is in one SQLite database. Every command and hook first **catches up**: it compares jj and Rex with what kiki last saw, and finishes or undoes unfinished work. Catching up is safe to repeat.

`kk watch` is a small background loop that only catches up and sends notifications. Any command or hook starts it when it is missing. It holds no state. Killing it loses only promptness.

## Why

After D-0022 and D-0024, little needed a permanent process. The owner requires kiki to "work fully without the TUI open", so something must notice hand-run jj commands and crashed agents. One recovery path replaces one for each component.

## Alternatives and consequences

- **Keep `kkd`, gRPC, and launchd.** Ready for remote access; a service must be installed first.
- **No background process.** Fails the owner's requirement.
- **TypeScript on Bun.** The agent recommended it. The owner chose Rust.

Costs: remote access later needs a server. After a reboot nothing runs until the next `kk` command.

## Links

[Architecture](../../docs/reference/book/13-architecture/README.md) · [Catch-up](../../docs/reference/book/13-architecture/op-log-watcher.md)
