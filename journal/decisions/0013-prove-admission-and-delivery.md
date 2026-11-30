# D-0013: Prove tool admission and message delivery

- Recorded: 2026-11-18
- Decided by: project owner, who accepted the recommendations from the reference book review on 2026-11-18
- Topic: Reference book review
- Superseded by: [D-0022](0022-deliver-repeatable-notes.md)
- Supersedes: the outage rule in [D-0006](0006-close-repair-and-proof-gaps.md) and the original [soft-delivery recovery rule](../../docs/reference/book/17-decisions/cascade-outbox.md)

## Decision

A managed tool needs a positive decision for its batch. Kiki changes files only after it accounts for every writer. Every soft delivery needs a matching [harness receipt](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#delivery-receipt), batch completion, and a later turn in the conversation that received the message. Use the bounded restart path on versions that cannot prove these facts.

## Why

One [hook](../../docs/reference/book/appendix-a-glossary.md#ext-hook) can time out just before a sibling reaches the [daemon](../../docs/reference/book/appendix-a-glossary.md#ext-daemon). A whole batch can also finish on generic denials after the daemon saves a message. These rules cost tool availability during an outage and require live [adapter](../../docs/reference/book/appendix-a-glossary.md#ext-adapter) tests.

[Owning chapter](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#delivery-protocol) · [Review cases](../investigations/2026/2026-11-18-reference-book-failure-cases.md)
