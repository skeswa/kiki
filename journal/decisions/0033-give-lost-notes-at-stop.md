# D-0033: Give a note lost to a crashed hook at `Stop`, once

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #5](https://github.com/skeswa/kiki/issues/5). It confirms the v1 build's provisional behavior and adds a cap.
- Topic: Cascade
- Supersedes: —
- Superseded by: —

## Decision

At `Stop`, when a turn ends, kiki looks for a [note](../../docs/reference/book/appendix-a-glossary.md#note) that was waiting before this `Stop` and never reached the [agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent). Either no hook took it, or a hook took it and died before printing it. Kiki gives that note and continues the turn for it.

- A note made by an update that runs at this same `Stop` waits for the next [prompt](../../docs/reference/book/appendix-a-glossary.md#ext-prompt). A conflict note is the exception, as [Conflicts](../../docs/reference/book/05-cascade.md#conflicts) says.
- **At most one continuation for each `Stop`.** The `Stop` input's `stop_hook_active` field says that the turn was already continued. If the agent stops again and the note still shows as not seen, kiki stops trying. It marks the note undelivered and raises the loud event `delivery_failed`. It never loops.

## Why

[Observation 3](../investigations/2026/2026-11-30-cascade-probe.md#findings) killed the hook after it moved files and before it printed the note. When that was the last batch of the turn and nothing gave the note at `Stop`, the agent ended with an old answer, 10 times out of 10. Giving the note at `Stop` fixes that. Continuing a turn costs [model](../../docs/reference/book/appendix-a-glossary.md#ext-model) time, so a note that is merely new can wait for the next prompt.

## Alternatives and consequences

- **Continue the turn for every waiting note, including one made at this `Stop`.** Rejected: an idle-time update would keep the agent busy for news it can read with the next prompt.
- **Allow up to three continuations.** Rejected: if one did not work, more are unlikely to, and the owner should hear of it.

Cost: if the continued turn fails too, the agent may answer from old files until you notice the notification.

## Links

[Notes](../../docs/reference/book/05-cascade.md#notes) · [Harness adapter: Claude Code](../../docs/reference/book/13-architecture/harness-adapter.md#claude-code) · [Probe results](../investigations/2026/2026-11-30-cascade-probe.md) · [Issue #5](https://github.com/skeswa/kiki/issues/5)
