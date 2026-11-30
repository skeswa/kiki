# D-0015: Create bookmarks only under free names and preserve revisions on destroy

- Recorded: 2026-11-18
- Decided by: project owner, who accepted the recommendations from the reference book review on 2026-11-18
- Topic: Reference book review
- Superseded by: [D-0026](0026-close-through-gates-and-trash.md)
- Supersedes: the optional abandonment mode in [Thread head and lifecycle sagas](../../docs/reference/book/17-decisions/thread-head-and-sagas.md) and its risk label in [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md)

## Decision

A [thread](../../docs/reference/book/appendix-a-glossary.md#thread) claims its first [bookmark](../../docs/reference/book/appendix-a-glossary.md#bookmark) with a create-only operation. A retry needs the attributed [jj operation](../../docs/reference/book/appendix-a-glossary.md#ext-operation) that introduced it. Destroy removes kiki's resources and preserves revision history. The planned [v1.x](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#v1-x-polish) destroy command has no revision abandonment mode.

## Why

An existing [bookmark](../../docs/reference/book/appendix-a-glossary.md#bookmark) can move forward without warning. Abandoning a linear chain can delete an unrelated bookmark, even when the chain has no outside [descendants](../../docs/reference/book/appendix-a-glossary.md#ext-ancestor). Users retain direct control over history through [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj).

[Owning chapter](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/03-threads.md#destroy) · [Review cases](../investigations/2026/2026-11-18-reference-book-failure-cases.md)
