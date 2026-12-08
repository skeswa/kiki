# D-0032: Find work that undoes a base update by lines, and refuse kk done once

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a grilling session on [issue #3](https://github.com/skeswa/kiki/issues/3). The agent wrote the line diff that carries it out.
- Topic: Cascade
- Supersedes: —
- Superseded by: —

## Decision

Before it commits, [`kk done`](../../docs/reference/book/09-commands.md#kk-done) compares each file that the thread's last [base update](../../docs/reference/book/appendix-a-glossary.md#base-update) changed, line by line. It looks at each place where the update changed lines. The place counts as undone when all three hold:

- a line that the update added is missing from `@`,
- the agent's own work did not change that place, and
- the lines that the update removed are back.

The first `kk done` leaves a [note](../../docs/reference/book/appendix-a-glossary.md#note) and refuses with exit code 4, reason `undoes_update`. A second `kk done` goes ahead. It records a soft `base_change_undone` event, "base change undone on purpose in `<files>`", which the [attention list](../../docs/reference/book/10-interface/spec.md#attention-list) shows while the thread is open. There is no new flag.

## Why

The [cascade probe](../investigations/2026/2026-11-30-cascade-probe.md) found that a shell command which rewrites a whole file can drop the base's new line, 20 times out of 20. The rewrite also carries the agent's own edit, so the file equals neither the old base nor the new one. The build's first check compared whole files and missed it. A line check sees it, and it still lets the agent change the base's lines on purpose.

## Alternatives and consequences

- Rejected: the whole-file check, which misses the probe's case.
- Rejected: flagging any missing added line. It would refuse an agent that edits the base's new lines on purpose.
- Rejected: a `--undo-base` flag, or refusing until a person approves. Both stop autonomous work for a case the agent can settle itself.
- Cost: three file reads for each changed file at `kk done`. A file whose changes are too large to compare (more than 2,000 changed lines) is not checked.
- Not designed yet: a way for the owner to dismiss the attention line while the thread stays open. It leaves when the work lands and the thread closes.

## Links

- [Finishing work](../../docs/reference/book/03-threads.md#finishing-work)
- [Attention events](../../docs/reference/book/12-observability.md#attention-events)
