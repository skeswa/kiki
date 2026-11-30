# D-0026: End threads through gates, landing, and trash

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Thread lifecycle
- Supersedes: the close, snapshot, and destroy rules in [D-0006](0006-close-repair-and-proof-gaps.md), [D-0014](0014-prepare-dirty-checkpoints-separately.md), and [D-0015](0015-create-only-bookmarks-and-preserve-revisions.md); [D-0011](0011-select-a-verified-recovery-successor.md) is simplified
- Superseded by: —

## Decision

`kk close` ends a thread. Finished work goes to its base: it **folds** into a parent thread, or **lands** on trunk. Both pass the same gates first: check commands, then `none`, `human`, or `pr` approval. Kiki opens a pull request only where the owner turned that on, for trunk first.

A thread that an agent created folds when closed. A thread the owner created asks, unless `--fold` or `--keep` is given.

Kiki notices when trunk contains a thread's work, including a squash, moves its children, and cleans up by itself. Cleanup moves the workspace folder to kiki's trash, where it stays for 7 days. Revisions stay in jj. Unlanded work that the owner created is never cleaned up automatically.

## Why

Agents that split work need the results back, and the owner mostly squash-merges. Moving a folder can be undone. The earlier design froze and checked every process, because deleting cannot be undone.

## Alternatives and consequences

- **Freeze, prove, and delete.** Immediate, and the largest safety mechanism in the old book.
- **Never clean up.** Fills the disk.
- **Separate fold and close commands.** The owner wanted one.

Costs: disk space for 7 days. A squash whose own lines a reviewer changed needs a read-only `gh` lookup or `kk landed`.

## Links

[Threads](../../docs/reference/book/03-threads.md) · [Arriving](../../docs/reference/book/07-publishing.md)
