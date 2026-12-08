# D-0034: Count subagents by their hooks, and assume a quiet one has ended

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #6](https://github.com/skeswa/kiki/issues/6). It confirms the v1 build's counting and adds two rules.
- Topic: Cascade
- Supersedes: —
- Superseded by: —

## Decision

Kiki counts a [Claude Code](../../docs/reference/book/appendix-a-glossary.md#claude-code) session's [subagents](../../docs/reference/book/appendix-a-glossary.md#ext-subagent) with the `SubagentStart` and `SubagentStop` [hooks](../../docs/reference/book/appendix-a-glossary.md#ext-hook). While the count is above zero, no [safe moment](../../docs/reference/book/appendix-a-glossary.md#safe-moment) comes, so no update moves files. Two rules are new:

1. **A quiet subagent counts as gone.** Suppose no hook has carried a subagent's `agent_id` for 30 minutes, and the main agent is at `Stop`. Kiki then drops it from the count, records the soft event `subagent_assumed_ended` ("assumed subagent `<id>` ended"), and the update goes ahead.
2. **A new or ended session clears the count.** `SessionStart`, after a resume, `/clear`, or a compaction, and `SessionEnd` both set it to zero, because no subagent outlives its session.

## Why

The [cascade probe](../investigations/2026/2026-11-30-cascade-probe.md#other-facts) saw subagents run in the background without being asked, with a `SubagentStart` and `SubagentStop` for each. Counting them works. But if one `SubagentStop` is lost, the count never returns to zero, and that thread silently gets no update again.

A subagent that is really working fires tool hooks with its `agent_id`, so 30 quiet minutes is a strong sign that it ended. If kiki is wrong, the [swap move](../../docs/reference/book/appendix-a-glossary.md#swap-move) and the proof still keep every edit. The worst case is a subagent that reads code that changed under it.

## Alternatives and consequences

- **Never assume.** A stuck count would go to the attention list, and the owner would clear it with `kk repair`. Rejected: it turns a lost hook into work for the owner, for a risk that the proof already covers.
- **A 10-minute limit.** Rejected: a subagent can think for that long between tools.

## Links

[Background tasks and subagents](../../docs/reference/book/05-cascade.md#background-tasks-and-subagents) · [Harness adapter: Claude Code](../../docs/reference/book/13-architecture/harness-adapter.md#claude-code) · [Issue #6](https://github.com/skeswa/kiki/issues/6)
