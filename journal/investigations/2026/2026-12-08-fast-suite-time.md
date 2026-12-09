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

## Follow-up: where the time goes, measured in the evening

These runs used `--test-threads=16` on the same Mac, with no other test
runs at the same time. All 726 tests passed in each run unless a line says
otherwise. Times are wall time for the test programs, without the build.
The same run can differ by a few seconds from one try to the next.

### What a test does

- One test of a full story, `arrive::a_full_story_works_with_no_network_and_never_runs_gh`,
  started about 150 [processes](../../../docs/reference/book/appendix-a-glossary.md#ext-process).
  143 of them were [jj](../../../docs/reference/book/appendix-a-glossary.md#ext-jj),
  through the jj shim, which is one more process for each.
- Over the whole suite, `kk` ran jj 19,358 times, about 29 times per test.
  The test kit ran it about 6,100 more times to set up repositories.
- Without a terminal, jj 0.46.0 runs
  `tput`, a small program
  that reports terminal settings, twice in
  each `jj log` to learn the window size. That was about 51,000 more
  processes.
- `jj workspace add` in a colocated repository runs `git worktree add`.
  `/usr/bin/git` is a stub that runs `xcodebuild -license check` when its
  saved answer under `TMPDIR` is missing. Each test has its own `TMPDIR`.

### A system-wide profile

A 6-second sample of every process during the suite, with Instruments'
Time Profiler, after the changes below:

| Process                                        | Share of samples |
| ---------------------------------------------- | ---------------- |
| jj                                             | 31%              |
| `kk-test`                                      | 12%              |
| fseventsd, which tracks file changes for macOS | 11%              |
| the test program itself                        | 7%               |
| git                                            | 7%               |
| xcodebuild                                     | 6%               |

jj's time was mostly in the `open`, `stat`, and `rename` system calls.
Before the changes, 12% of jj's samples were starting `tput`, and another
12% were jj's idle worker threads spinning while they waited. jj starts one
worker per core, 32 here.

### What each change saved

| Change                                                                   | Suite time  |
| ------------------------------------------------------------------------ | ----------- |
| Before, 38 test programs one after another                               | 147 s       |
| The 31-second test moves the fake clock instead                          | about 120 s |
| All tests in one test program, `tests/main.rs`                           | 112 s       |
| Trunk read with the graph, and reads at one operation remembered per run | 109 s       |
| jj with one worker thread, no `tput`, and the real git                   | 104 s       |

The second line is an estimate: that test ran alone at the end of its
program for about 25 seconds. The changes to `kk` cut its jj runs from
19,358 to 16,541.

A benchmark of 16 `jj log` runs at once, each in its own repository, shows
the jj changes on their own. One worker thread cut its time from 1.10 to
0.84 seconds. With no `tput` as well, it took 0.63 seconds.

### Why more threads do not help

| Threads | Suite time             | User time | System time |
| ------- | ---------------------- | --------- | ----------- |
| 8       | 102 s                  | 193 s     | 293 s       |
| 12      | 95 s                   | 200 s     | 429 s       |
| 16      | 107 s                  | 211 s     | 628 s       |
| 32      | 140 s, one test failed | 224 s     | 1,088 s     |

The Mac has 32 cores, but on average only 5 to 9 were busy. More threads
add system time, the work the operating system does, without adding
speed. Something in the operating system serves one test at a time.

A guess, not tested here: the tests make and change many small files on
one volume of APFS, Apple's disk format,, and fseventsd reads every change. A 4 GB RAM disk, a second APFS
volume, made four test programs about 15% faster. The owner chose not to
use one.

### Conclusion

The suite is still about three times its 30-second budget. Fewer processes
helped only a little. To reach the budget, each test must make far fewer
file changes. The likely places are:

- the operation steps in `kk`, which read a workspace's head with jj again
  at each step (1,722 of the 16,541 runs);
- the test kit's own 6,100 jj runs for setup;
- `jj workspace add` and the working-copy snapshots, which write the most
  files.

## Follow-up: fewer file writes, measured on 2026-12-09

The budget is now 2 minutes
([D-0039](../../decisions/0039-give-the-fast-suite-a-two-minute-budget.md)).
These runs used the same Mac and `--test-threads=16`. Each comparison ran
the old and new builds one after the other, two times each, because the
same build ran in 104 seconds one day and 112 the next.

### What limits the suite

- A new 6-second profile had about 7,200 samples per second, so only about
  7 of the 32 cores were busy. Of those samples, 23% were the program
  loader starting [processes](../../../docs/reference/book/appendix-a-glossary.md#ext-process),
  13% were the `open` system call, and 12% were fseventsd.
- [jj](../../../docs/reference/book/appendix-a-glossary.md#ext-jj) alone,
  in separate scratch repositories, shows the limit. A read-only `jj log`
  went from 63 runs per second, one at a time, to 683 with 16 at once. A
  `jj new`, which writes, went from 53 to 315 with 8 at once, then fell to
  291 with 16 and 188 with 32. A repository colocated with Git gave the same
  numbers as one that is not.
- Turning off a volume's change log (`.fseventsd/no_log`) on a disk image
  changed nothing: 213 against 214 `jj new` runs per second.
- Loading the test library that skips flushes cost jj 2 to 4% of its reads
  per second.

So file writes from many programs at once wait in line, and adding threads
past about 8 adds waiting, not speed. Removing processes alone helps little.
Removing writes helps more.

### What each change saved

| Change                                                         | Suite time                   |
| -------------------------------------------------------------- | ---------------------------- |
| Before, measured the same day                                  | 112 s                        |
| The jj shim's work done inside `kk-test` and the test kit      | about 110 s                  |
| Reads at the newest operation, remembered per run              | 107 s                        |
| Common setups built once per run and copied; no `set-url` runs | about 88 s                   |
| Test homes deleted after the run ends                          | 79 s; 88 s right after a run |

The jj shim is the small wrapper that makes each jj run predictable, with
fixed times and ids. Its work used to cost one more process for each jj
run. Run alone, a heavy test went from 3.41 to 2.81 seconds without it. In the full suite it saved only 2 to 3%. With homes kept until the
end, a run that starts right after another one still waits for that
cleanup.

### What is left

In the last counted run, the tests made 20,343 jj runs. About 5,500 were the
test kit's own setup. The largest groups in `kk` were the graph read (2,631),
the stale-folder check (1,000), and the update steps: `jj status` (995),
file lists (860), `@` reads (716), and diffs (574).

Ideas not tried:

- Turn on the Developer Tools setting for the terminal in macOS's Privacy &
  Security settings. It stops macOS scanning each program the terminal
  starts, and it made one Rust test suite 2.7 times faster
  ([Nethercote](https://nnethercote.github.io/2025/09/04/faster-rust-builds-on-mac.html)).
  It needs the owner's password.
- Spread test homes over several volumes of APFS, Apple's disk format. When jj's developers asked
  why their tests were slow on macOS, an Apple support engineer asked if
  they had tried this
  ([Apple forum](https://developer.apple.com/forums/thread/800906)). One
  disk image tried here was slower than the main disk.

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

For the follow-up:

- Programs per test and jj call sites: temporary logging in `kk-test` and
  in `JjCli`, kept out of the history, then counted by test home.
- The profile: `xctrace record --template 'Time Profiler' --all-processes`
  during a suite run, exported with `xctrace export`, and system frames
  named with `atos`.
- The thread counts: the merged test program with `--test-threads=N`,
  timed with `/usr/bin/time`.

For the second follow-up:

- Old against new: each build's test program run in turn with
  `--test-threads=16`, waiting between runs until the cleanup helper ended.
- jj alone: 1, 4, 8, 16, and 32 shell loops at once, each running one jj
  command for 8 seconds in its own copy of the test repository, counting
  runs.
- Call sites: a temporary backtrace in the shim's log, kept out of the
  history.
