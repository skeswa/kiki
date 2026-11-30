# D-0017: Keep event replay stable across working directories

- Recorded: 2026-11-18
- Decided by: project owner, who accepted the recommendations from the reference book review on 2026-11-18
- Topic: Reference book review
- Superseded by: [D-0025](0025-replace-the-daemon-with-a-watcher.md)

## Decision

Use the repo summary stream for ordinary events, even with a [thread](../../docs/reference/book/appendix-a-glossary.md#thread) filter. A caller explicitly selects full detail with the thread's own [credential](../../docs/reference/book/appendix-a-glossary.md#ext-credential). Bind each [resume cursor](../../docs/reference/book/appendix-a-glossary.md#ext-cursor) to the registration, thread filter, stream and sequence.

## Why

A [cursor](../../docs/reference/book/appendix-a-glossary.md#ext-cursor) marks a place in a [stream](../../docs/reference/book/appendix-a-glossary.md#ext-event-stream). The same integer can name different events on the two streams. A script should be able to move between directories and resume without silent data loss or a change in what it can read.

[Owning chapter](../../docs/reference/book/09-commands.md#kk-events) · [Review cases](../investigations/2026/2026-11-18-reference-book-failure-cases.md)
