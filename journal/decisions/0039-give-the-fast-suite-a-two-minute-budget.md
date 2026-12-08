# D-0039: Give the fast suite a 2-minute budget

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08; source: the instruction "bump the budget to 2 minutes", after the measurements for GitHub issue #57
- Topic: Testing
- Supersedes: [D-0019](0019-prefer-fast-end-to-end-tests.md) for the suite budget only
- Superseded by: —

## Decision

The whole fast test suite, with its unit tests, must finish within 2 minutes on the owner's Mac. Build time is not counted. The budget of 1 second for one fast [end-to-end test](../../docs/reference/book/appendix-a-glossary.md#ext-end-to-end) does not change.

## Why

[D-0019](0019-prefer-fast-end-to-end-tests.md) started with 30 seconds before anything was measured. The first working suite has 730 tests. After the speed work for issue #57, it takes about 104 seconds on an Apple M3 Ultra.

More parallel tests did not make it faster: with 8, 12, or 16 tests at once it took 95 to 107 seconds, and most cores sat idle. The [investigation](../investigations/2026/2026-12-08-fast-suite-time.md) has the numbers. Reaching 30 seconds would need each test to make far fewer file changes, which is a large rework.

## Alternatives and consequences

- **Keep 30 seconds and rework the tests.** Rejected for now. It would delay the build for a speed that a developer does not yet need.
- **Move slow tests to the live tests.** Not needed while the suite fits the new budget.

Costs: the suite has little room left. A suite over 2 minutes is made faster, as the [speed rules](../../docs/reference/book/14-testing.md#speed-rules) say.

## Links

[Owning chapter](../../docs/reference/book/14-testing.md#speed-rules) · [Investigation](../investigations/2026/2026-12-08-fast-suite-time.md) · [Contributor guide](../../AGENTS.md#testing)
