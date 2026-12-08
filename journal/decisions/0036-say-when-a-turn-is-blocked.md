# D-0036: A turn's outcome is `blocked` when it stopped short twice, or on an error

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #60](https://github.com/skeswa/kiki/issues/60). Case 1 confirms the v1 build; case 2 is new.
- Topic: Thread lifecycle
- Supersedes: —
- Superseded by: —

## Decision

When a turn ends, kiki stores an outcome: `done`, `blocked`, or `conflicted`. The outcome is `blocked` in two cases:

1. **It stopped short after being asked.** At an earlier `Stop`, kiki asked the [agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent) to [finish its work](../../docs/reference/book/03-threads.md#finishing-work) with `kk done`. The agent then stopped again, with [unfinished](../../docs/reference/book/appendix-a-glossary.md#unfinished) files.
2. **An error ended the turn.** The [harness](../../docs/reference/book/appendix-a-glossary.md#harness) reported an error (`StopFailure`), or a [usage limit](../../docs/reference/book/appendix-a-glossary.md#ext-usage-limit) ended the turn and kiki did not [hand it off](../../docs/reference/book/appendix-a-glossary.md#handoff).

The reason shown with it is the agent's last message in case 1, and the error in case 2. `conflicted` still wins over `blocked`. Every other turn is `done`. There is no new "I give up" command for agents.

## Why

A parent reads its children's outcomes, and the owner reads them in `kk ls`. `blocked` should mean "this needs someone", and both cases do. A turn that stopped with unfinished work, but was never asked to finish, is not a sign of trouble: the agent may be waiting for its next prompt.

## Alternatives and consequences

- **An explicit `kk blocked "<why>"` command as the only signal.** Rejected: an agent that is stuck often does not know it, and a crash or an error cannot run a command.
- **`blocked` whenever a turn ends with unfinished work, without asking first.** Rejected: most such turns are normal pauses.

## Links

[Results from children](../../docs/reference/book/13-architecture/harness-adapter.md#results-from-children) · [Blocked agents](../../docs/reference/book/13-architecture/harness-adapter.md#blocked-agents) · [Finishing work](../../docs/reference/book/03-threads.md#finishing-work) · [Issue #60](https://github.com/skeswa/kiki/issues/60)
