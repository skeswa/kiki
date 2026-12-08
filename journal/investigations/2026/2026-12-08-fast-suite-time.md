# How long does the fast test suite take after Stage 4?

- Date: 2026-12-08
- Type: Outcome
- Topic: Test speed
- Related plan or decision: GitHub issue #55; the
  [speed rules](../../../docs/reference/book/14-testing.md#speed-rules)

## Summary

The whole fast suite takes about 133 seconds of wall time. Its budget is 30
seconds. Run alone, almost every
[end-to-end test](../../../docs/reference/book/appendix-a-glossary.md#ext-end-to-end)
takes 0.2 to 2 seconds. Under the suite's full parallel load, the same tests
take 10 to 17 seconds each. One test took 31 seconds alone, because it waited
on the real clock. It now takes about 1.6 seconds.

These are measurements. The reasons given below are guesses that this work
did not test.

## Context

The [testing chapter](../../../docs/reference/book/14-testing.md#speed-rules)
sets two starting budgets: 1 second for one fast end-to-end test, and 30
seconds for the whole fast suite. It says the first working suite must measure
them. A review of Stage 4 (landing and cleanup) found that its tests were over
the 1 second budget, and that nothing recorded the times or a reason.

## Findings

Measured on an Apple M3 Ultra with 32 cores, rustc 1.100.1, a debug build,
on 2026-12-08. The build time is not counted.

- `mise run test` took 134, 133, and 133 seconds in three runs in a row. All
  tests passed each time. `cargo test` runs one test program after another,
  and runs the tests inside one program in parallel.
- The `lifecycle` program, with 226 tests, takes about 51 seconds of that.
  Next are `update` (13 seconds), `landing` (10 seconds), and `moments`
  (7 seconds).
- Run one at a time, the 226 `lifecycle` tests add up to 227 seconds. The
  slowest was `a_folded_helpers_cleanup_waits_until_its_agent_ends_its_turn`,
  at 31 seconds. Its stand-in agent ignores the request to end, so `kk close`
  waited for its 30 second real-clock safety net. The test now moves the
  [fake clock](../../../docs/reference/book/appendix-a-glossary.md#ext-system-clock)
  instead, as the speed rules ask, and takes 1.6 seconds.
- Without that test, no test in any program takes more than 2.4 seconds when
  run alone. Each Stage 4 test takes at most 2.1 seconds, and most take 1 to 2. The slowest are
  multi-step stories, such as a landed parent whose child moves and then
  follows trunk.
- With all 32 threads, each `lifecycle` test takes 10 to 17 seconds, and the
  program takes 51 seconds. With 16 threads it takes 38 seconds, and with 8
  threads 40 seconds. So more threads than about 16 make it slower, not
  faster.

A guess at the cause: each test starts many short programs, such as `kk`, the
[fakes](../../../docs/reference/book/appendix-a-glossary.md#fake), and real
[jj](../../../docs/reference/book/appendix-a-glossary.md#ext-jj), and each writes to its own
[SQLite](../../../docs/reference/book/appendix-a-glossary.md#ext-sqlite)
database and repository. Starting programs and writing files may be what the
machine runs out of, not processor time.

## Conclusion and follow-up

The 1 second budget is close for single tests, but it is not met under load.
The 30 second budget is far from met. Nothing here is a decided choice. Ideas
to try next:

- Run the test programs at the same time, with a runner such as
  [cargo-nextest](https://nexte.st/), and cap the threads near 16.
- Count the jj and `kk-test` runs in the slowest stories, and remove the ones
  that a test does not need.
- If a test cannot be made fast, move its proof to the
  [live tests](../../../docs/reference/book/14-testing.md#live-tests) with the
  reason beside it, as the speed rules say.

## Follow-up: running tests at the same time, measured later the same day

These runs shared the machine with other test runs, so the load average
was 9 to 20 throughout. The times are rough. All tests passed in each run.

- Each test as its own process, from one queue of 16 at a time, longest
  program first: 121 seconds. With 32 at a time: 175 seconds.
- `cargo test` with its default of 32 threads in each program: 168 seconds,
  with 1,133 seconds of system time.
- `cargo test -- --test-threads=16`: 146 seconds, with 662 seconds of
  system time.

System time, the work the operating system does for the tests, is far
larger than the tests' own work. That fits the guess above: starting
programs and writing files is the limit. Running more tests at once does
not help.

`mise run test` now caps each program at 16 threads. It is simpler than a
queue of single tests and was nearly as fast. The 30 second budget is still
far from met. Fewer program starts in each test is the next idea to try.

## Evidence and reproduction

- `mise run test`, timed with the shell's clock, three times.
- Per-test times when run alone: run each test program with `--exact <name>`
  for every name from `--list`, one after another.
- Per-test times under load: `RUSTC_BOOTSTRAP=1 <lifecycle test program> -Z
unstable-options --report-time`, which prints each test's time.
- Thread counts: the `lifecycle` test program with `--test-threads=8` and
  `--test-threads=16`.
- The queue of single tests: list each program's tests with `--list`, then
  run `<program> --exact <name> --test-threads=1` for each, through
  `xargs -P 16`.

Each run used its own temporary folders, which the tests delete. No raw output
is kept.
