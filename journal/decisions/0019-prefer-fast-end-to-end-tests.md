# D-0019: Prefer fast end-to-end tests

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, for the preference; source: the instruction "Update the docs in the repo to prefer super fast end to end integration testing and only to use unit testing for really complicated difficult to understand logic". The agent carrying it out chose the details listed under "Agent choices" below.
- Topic: Testing
- Supersedes: —
- Superseded by: [D-0025](0025-replace-the-daemon-with-a-watcher.md) for the startup rule only; [D-0039](0039-give-the-fast-suite-a-two-minute-budget.md) for the suite budget only

## Decision

The default test is a very fast [end-to-end test](../../docs/reference/book/appendix-a-glossary.md#ext-end-to-end): it runs the whole system and checks what a user could observe. A [unit test](../../docs/reference/book/appendix-a-glossary.md#ext-unit-test), which calls one piece of code by itself, is only for logic that is really complicated and hard to understand.

### Agent choices

- Use real parts by default. Use a [fake](../../docs/reference/book/appendix-a-glossary.md#fake) only where the real part is slow, needs a network, account, or money, or cannot show a case on demand.
- Start with budgets of 1 second per test and 30 seconds for the fast suite. Nothing has been measured yet.
- Start the whole [daemon](../../docs/reference/book/appendix-a-glossary.md#ext-daemon) inside the test program, with adapters passed in.
- Keep a small set of live tests against real outside programs. The existing [acceptance gates](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#acceptance-gate) do not change.

## Why

The owner's instruction settles the preference. It also fits the risk: most of kiki's hard problems happen where [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj), [SQLite](../../docs/reference/book/appendix-a-glossary.md#ext-sqlite), [processes](../../docs/reference/book/appendix-a-glossary.md#ext-process), and [hooks](../../docs/reference/book/appendix-a-glossary.md#ext-hook) meet. Tests that check only observable results also let the code inside change freely.

## Alternatives and consequences

- **Test each module against fakes.** This was the earlier plan for core interpretation logic. It remains allowed as a unit test where that logic is really complicated.
- **Run everything against real [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) and real [harnesses](../../docs/reference/book/appendix-a-glossary.md#harness).** Too slow and costly for every check. A fake can drift from the real program, so the live tests stay.

Costs: a failing end-to-end test points less exactly at the faulty code. Staying fast takes steady work on the shared test setup.

## Links

[Owning chapter](../../docs/reference/book/14-testing.md#end-to-end-first) · [Startup rule](../../docs/reference/book/13-architecture/crates.md#fakes) · [Contributor guide](../../AGENTS.md#testing)
