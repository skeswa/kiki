# D-0022: Update after a batch and deliver a repeatable note

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Cascade
- Supersedes: [D-0013](0013-prove-admission-and-delivery.md), [Embedded cascade outbox](../../docs/reference/book/17-decisions/cascade-outbox.md), and the delivery rules in [Codex as a second harness](../../docs/reference/book/17-decisions/codex-adapter.md)
- Superseded by: —

## Decision

Kiki changes a child's files between steps, when no tool is running, and gives the agent a short note. The note may be repeated. Kiki blocks no tool call, and it does not need sole control of any hook.

Claude Code children update after a batch of tools or when a turn ends. Codex children update only when a turn ends. An idle child is updated at once and reads the note with its next prompt. Kiki wakes an agent only when an update leaves conflicts.

**This is a hypothesis.** The owner accepted it "for now but this will need to ba based on real observations".

## Why

The documentation of both harnesses describes these moments. The blocking protocol needed barriers, receipts, and proofs for each harness version. Codex's own documentation calls tool hooks "a useful guardrail, not a complete enforcement boundary".

## Alternatives and consequences

- **Keep blocking whole batches.** Strongest proof, most parts.
- **Update only at the end of a turn.** This is the fallback if the probe fails.

Cost: after a crash, an agent may take one step among files it has not been told about.

## Links

[Cascade](../../docs/reference/book/05-cascade.md) · [Harness adapter](../../docs/reference/book/13-architecture/harness-adapter.md) · [Observations](../../docs/reference/book/15-build-sequencing.md)
