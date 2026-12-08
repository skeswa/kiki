# D-0032: Catch edits that undo a base update, line by line

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #3](https://github.com/skeswa/kiki/issues/3). It refines the v1 build's provisional check. The agent wrote the line diff that carries it out, in `src/thread/undone.rs`.
- Topic: Cascade
- Supersedes: —
- Superseded by: —

## Decision

After a [base update](../../docs/reference/book/appendix-a-glossary.md#base-update), an agent may write a file back the way it was, and so undo the base's change. Kiki looks for this in [`kk done`](../../docs/reference/book/09-commands.md#kk-done), by lines, not by whole files.

For each file that the thread's last base update changed, kiki takes the lines that the update added. It flags the file when all three of these hold:

1. one of those added lines is missing from the thread's head (`@`);
2. the agent's own work did not change that part of the file; and
3. the lines that the update removed there are back.

- **The first `kk done`** leaves a [note](../../docs/reference/book/appendix-a-glossary.md#note) and refuses once, with exit code 4 and the reason `undoes_update`.
- **A second `kk done`** goes ahead. It records the soft event `base_change_undone`: "base change undone on purpose in `<files>`". The thread's [attention list](../../docs/reference/book/appendix-a-glossary.md#attention-list) shows it in `kk ls` and the [TUI](../../docs/reference/book/appendix-a-glossary.md#kk-tui) until the work [lands](../../docs/reference/book/appendix-a-glossary.md#land) or the owner dismisses it. There is no new flag.

## Why

[Observation 4](../investigations/2026/2026-11-30-cascade-probe.md#findings) passed for edit tools. But an agent that rewrote a whole file by [shell](../../docs/reference/book/appendix-a-glossary.md#ext-shell) command, with no note, dropped the base's line 20 times out of 20. Its own new line was still there. An editor that saves an old copy of a file does the same.

The build's check compared whole files: it flagged a file only when `@` equalled the old base exactly. In the probe's case the file also held the agent's own line, so that check saw nothing. A line check catches it, and the rule about the agent's own region keeps it from flagging honest edits.

The base's change is not lost: it stays in the parent's revision. The risk is a silent undo when the child's work lands.

## Alternatives and consequences

- **Compare whole files.** Rejected: it misses the probe's failing case.
- **Flag any missing added line.** Rejected: an agent that rewrites the same lines on purpose would be stopped every time.
- **Require a flag, such as `--undo-base`.** Rejected: a second `kk done` already says "I mean it".
- **Refuse until a person approves.** Rejected: it would stop [autonomous](../../docs/reference/book/appendix-a-glossary.md#autonomous) threads for a choice the agent can make.

Consequences:

- An agent may run `kk done` twice without reading the note. The soft event keeps that visible to the owner.
- `kk done` reads three versions of each changed file: before the update, after it, and at `@`.
- A part where the update only removed lines is never flagged, because no added line can go missing there.
- A file whose versions differ by more than 2,000 lines is not checked. This keeps the comparison small and quick.
- Not designed yet: how the owner dismisses the attention line. Until then it leaves when the work lands and the thread closes.

## Links

[Edits that undo an update](../../docs/reference/book/05-cascade.md#edits-that-undo-an-update) · [Finishing work](../../docs/reference/book/03-threads.md#finishing-work) · [Probe results](../investigations/2026/2026-11-30-cascade-probe.md) · [Issue #3](https://github.com/skeswa/kiki/issues/3)
