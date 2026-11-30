# D-0016: Fence the registration before unregister removes state

- Recorded: 2026-11-18
- Decided by: project owner, who accepted the recommendations from the reference book review on 2026-11-18
- Topic: Reference book review
- Superseded by: [D-0025](0025-replace-the-daemon-with-a-watcher.md)

## Decision

Both modes of unregister stop admission (they accept no new work) and drain earlier work (they wait for it to finish). Both refuse to remove the records of a live [thread](../../docs/reference/book/appendix-a-glossary.md#thread) or unfinished operation. A user-level journal owns the fence (the block on new work) and verifies deletion or retention of the exact old directory before completing.

## Why

The user registry survives removal of a repo database. It can invalidate old [credentials](../../docs/reference/book/appendix-a-glossary.md#ext-credential) and finish the approved plan after a crash. Keeping the directory lets a person inspect it even though that registration has ended.

[Owning chapter](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/09-commands.md#repo-registry) · [Review cases](../investigations/2026/2026-11-18-reference-book-failure-cases.md)
