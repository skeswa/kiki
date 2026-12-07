# Does a Rust kk hook with nothing to do meet its time budget?

- Date: 2026-12-07
- Type: Outcome
- Topic: Hook speed
- Related plan or decision: GitHub issue #26; the budget in [Package layout](../../../docs/reference/book/13-architecture/crates.md#time-budgets)

## Summary

Yes, on one fast Mac. A release build of `kk hook Stop` took about 2.4 ms at
the median and at most 2.6 ms at the 95th percentile, over three runs of 40.
The budget is 100 ms and 300 ms.

## Context

An [agent](../../../docs/reference/book/appendix-a-glossary.md#ext-agent)
waits for each of its
[hooks](../../../docs/reference/book/appendix-a-glossary.md#ext-hook) to end,
so a slow hook slows every step. The
[time budget](../../../docs/reference/book/13-architecture/crates.md#time-budgets)
was set before any Rust was written. The book says Rust was not measured, and
that a hook on a real repository is part of
[the probe](../../../docs/reference/book/15-build-sequencing.md#the-probe).

The [hook entry](../../../docs/reference/book/appendix-a-glossary.md#hook-entry)
now does the first steps of every hook. It opens the
[SQLite](../../../docs/reference/book/appendix-a-glossary.md#ext-sqlite)
database without
[migrating](../../../docs/reference/book/13-architecture/schema.md#migrations) it, and
lists the files that name jj's newest
[operation](../../../docs/reference/book/appendix-a-glossary.md#ext-operation),
as [Reading jj](../../../docs/reference/book/13-architecture/op-log-watcher.md#reading-jj)
says. Then it ends with code 0.

## Findings

- `kk hook Stop` took 2.3 to 2.4 ms at the median, and 2.4 to 2.6 ms at the
  95th percentile. The slowest run of 120 took 3.1 ms.
- Starting `/usr/bin/true` took about 1.3 ms at the median, so about half of
  the hook's time is the cost of starting any program.
- One `jj op log -n1 --ignore-working-copy` took 8.8 ms at the median, a little
  less than the 12 ms that the 2026-11-30 design interview measured on
  another Mac. A hook
  that skips jj when nothing changed saves most of its time.

These come from one Apple M3 Ultra running macOS 27.2.1, in a scratch
repository. [The evidence](../../evidence/hook-budget/2026-12-07/README.md)
lists its limits.

## Conclusion and follow-up

The hook with nothing to do has a lot of room under its budget. The budget
still has to be checked when hooks do real work, and on a real repository in
the probe. Run `mise run bench:hook` again after a change to the hook's first
steps.

## Evidence and reproduction

- [Results and environment](../../evidence/hook-budget/2026-12-07/README.md)
- The benchmark program, [benches/hook.rs](../../../benches/hook.rs), run with
  `mise run bench:hook`. It writes only under `TMPDIR`, and its scratch folder
  is deleted when it ends.
