# D-0011: Select a verified recovery successor by commit id

- Recorded: 2026-11-18
- Decided by: agent, in response to the owner’s request to address the open headless questions
- Topic: Headless operation
- Supersedes: —
- Superseded by: [D-0026](0026-close-through-gates-and-trash.md), which simplifies recovery

## Decision

When several [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) successors could become visible after [cascade](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#cascade-reconciliation) recovery, a person or script can select one by full [commit id](../../docs/reference/book/appendix-a-glossary.md#ext-commit) through the existing repair command. Kiki binds that choice to the paused intent, the [recovery bundle](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#recovery-bundle), and the exact [jj operation](../../docs/reference/book/appendix-a-glossary.md#ext-operation). The choice requires one-shot approval. Every selectable result must retain the saved edits.

## Why

A policy can say who may make the choice. It cannot tell which branch of the work the caller wants. Accepting an arbitrary revision, or choosing the first successor [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) lists, could hide the edits that caused kiki to pause. The same diagnosis and proof apply with and without a terminal.

## Links

[Recovery steps](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#recovery-steps) · [Repair plans](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/09-commands.md#every-issue-and-its-plan) · [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md)
