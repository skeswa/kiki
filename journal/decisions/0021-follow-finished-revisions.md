# D-0021: Follow finished revisions

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Cascade
- Supersedes: the live-head rules in [Native evolution](../../docs/reference/book/17-decisions/native-evolution.md) and [Thread head and sagas](../../docs/reference/book/17-decisions/thread-head-and-sagas.md); the follows rules in [D-0014](0014-prepare-dirty-checkpoints-separately.md); checkpoint tracking in [D-0005](0005-track-checkpoint-through-native-successors.md) is simplified
- Superseded by: —

## Decision

A child thread follows its parent's newest **finished revision**: one that is below the parent's `@` and has a description. Work still in `@` is never offered to a child. Trunk, the repo's main line, is a parent too, and finishes revisions when the owner fetches. Trunk updates reach a thread only when it is idle.

## Why

A child based on `@` went stale each time its parent's files were saved. Following jj's own hint then removed an unsaved file from disk. See the [measured results](../evidence/design-interview/2026-11-30/README.md). Half-written code also gives a child errors that are not its own.

## Alternatives and consequences

- **Keep the live head.** Children see work within moments, at the cost above.
- **Follow an explicit release.** Quietest, but a forgotten command leaves children behind.

Costs: agents must finish revisions. Stale workspaces still happen in stacks, because moving one thread rewrites the threads above it.

## Links

[Cascade](../../docs/reference/book/05-cascade.md) · [Threads](../../docs/reference/book/03-threads.md)
