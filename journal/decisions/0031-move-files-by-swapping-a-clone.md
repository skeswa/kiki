# D-0031: Move a thread's files by swapping them in from a clone

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #4](https://github.com/skeswa/kiki/issues/4). The v1 build had already used this as a provisional default.
- Topic: Cascade
- Supersedes: —
- Superseded by: —

## Decision

A [base update](../../docs/reference/book/appendix-a-glossary.md#base-update) moves files by swapping:

1. Kiki makes an [APFS clone](../../docs/reference/book/appendix-a-glossary.md#ext-apfs-clone) of the whole [workspace](../../docs/reference/book/appendix-a-glossary.md#workspace) folder (`clonefile`). Ignored files, such as `target/`, are included for now.
2. [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) moves the clone, never the live folder.
3. Each file that jj changed trades places with the live one in one step (`renamex_np` with `RENAME_SWAP`). Nothing is written over.

The update's event records how long the clone took, in milliseconds (`clone_ms`).

On a disk that cannot clone, such as exFAT or a network drive, kiki keeps the older way: jj moves the live folder, and kiki checks for edits made late. This must be loud. The first time it happens for a repo, kiki records a loud event. [`kk repo ls`](../../docs/reference/book/09-commands.md#kk-repo) shows, in text and in `--json`, that the repo's updates move files in place and are less safe.

## Why

The [cascade probe](../investigations/2026/2026-11-30-cascade-probe.md#moving-in-place) measured the in-place move. When the base changed a file that another program was writing, 56 of 60 runs lost lines. The swap lost none in the same 60 runs. A late write lands in the file that was swapped out, where the proof can see it. The swap took about 220 ms for 300 files, against 140 ms in place. It was measured only on clean moves in one small repository, so `clone_ms` will show its cost on real work.

## Alternatives and consequences

- **Refuse updates on a disk that cannot clone.** Rejected: some owners keep code on such disks, and the older way still saves and proves.
- **Fall back without saying so.** Rejected: the owner would believe the stronger promise holds.
- **Clone only tracked files now.** Rejected for v1 as more work for an unmeasured gain. A [jj-friendly copy-on-write](../../docs/reference/book/16-roadmap.md#next) strategy is on the roadmap.

Cost: a large ignored folder, such as `target/`, is cloned at every update. A clone shares disk blocks until a file changes, so it is cheap in space, but not free in time.

## Links

[Moving](../../docs/reference/book/05-cascade.md#moving) · [The one gap left](../../docs/reference/book/02-invariants.md#what-is-not-proven-yet) · [Probe results](../investigations/2026/2026-11-30-cascade-probe.md) · [Issue #4](https://github.com/skeswa/kiki/issues/4)
