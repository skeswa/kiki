# D-0014: Keep checkpoint previews read-only and end follows links on close

- Recorded: 2026-11-18
- Decided by: project owner, who accepted the recommendations from the reference book review on 2026-11-18
- Topic: Reference book review
- Superseded by: [D-0021](0021-follow-finished-revisions.md) and [D-0026](0026-close-through-gates-and-trash.md)

## Decision

A preview pins existing clean heads: it uses exact [live heads](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head) whose workspaces hold no edits that jj has not saved yet. The caller can prepare a dirty workspace (one that does hold such edits) with a separate approved [snapshot](../../docs/reference/book/appendix-a-glossary.md#ext-snapshot). Close settles and ends every live [follows link](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows-edge) of the closing [thread](../../docs/reference/book/appendix-a-glossary.md#thread). Reopen starts independently at its archived checkpoint. A verified resume after an aborted close restores the original binding and prior [agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent) status.

## Why

Previewing a close used to risk rewriting the head before [approval](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#human-approval). A closed workspace cannot receive a [cascade](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#cascade-reconciliation), and a resumed process cannot send a new session-start event. Separate outcomes give each step evidence it can actually check.

[Owning chapter](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/03-threads.md#close) · [Review cases](../investigations/2026/2026-11-18-reference-book-failure-cases.md)
