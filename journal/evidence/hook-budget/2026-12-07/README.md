# Hook time budget, 2026-12-07

- Investigation: [2026-12-07 hook time budget](../../../investigations/2026/2026-12-07-hook-budget.md)
- Machine: Apple M3 Ultra, macOS 27.2.1 (Darwin 27.2.0, arm64)
- Versions: jj 0.46.0, rustc 1.100.1, `kk` built by Cargo's bench profile (release settings)
- Source: jj change `vozswlzs`, on top of commit `c4d6c8816ae9`, before it was finished
- Command: `mise run bench:hook`, three times in a row, standard error left out

| File | What it is |
| --- | --- |
| [results.txt](results.txt) | The three runs as printed, each after its UTC start time and before its exit code. All three ended with exit code 0 |

The benchmark program is [benches/hook.rs](../../../../benches/hook.rs). Each
run makes a new home folder and jj repository with one commit under `TMPDIR`,
then runs `kk ls` once, which makes the state database. It then times 40 runs,
one after another, of each program in the repository. A time is from starting
the program to its end, as the benchmark program saw it.

## Results

Milliseconds for `kk hook Stop`, which opened the database, checked its schema
version, and listed jj's operation heads. It ran no jj.

| Run | Fastest | Median | 95th percentile | Slowest |
| --- | --- | --- | --- | --- |
| 1 | 2.3 | 2.3 | 2.4 | 3.1 |
| 2 | 2.3 | 2.4 | 2.6 | 3.1 |
| 3 | 2.3 | 2.4 | 2.5 | 3.1 |

The budget is 100 ms at the median and 300 ms at the 95th percentile. Every run
was within it.

For comparison, in the same runs `/usr/bin/true` took 1.2 to 1.3 ms at the
median. `jj op log -n1 --ignore-working-copy` took 8.8 ms at the median, and
at most 15.0 ms.

## Limits

- One machine, a fast one, with nothing else heavy running. The results file
  has every number.
- A scratch repository, not a large one. The hook does not read jj's history,
  so the size should not matter, but that was not measured.
- The hook had nothing to do. A hook that finds new jj operations runs one
  `jj log`, and the update and note work is not built yet.
- Each program ran right after the one before, so the files it read were in
  memory. A first run after a reboot may be slower.
