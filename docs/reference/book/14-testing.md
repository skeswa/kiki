# Testing

Test kiki the way a person or a script uses it. Run a real command, then check what can be seen from outside: what the system does and what it stores. Private implementation details are not tested.

The default test is a very fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end). [Unit tests](appendix-a-glossary.md#ext-unit-test) are kept for logic that is really hard to understand. [D-0019](https://github.com/skeswa/kiki/blob/main/journal/decisions/0019-prefer-fast-end-to-end-tests.md) records this choice.

## End-to-end first

Start every new test as an [end-to-end test](appendix-a-glossary.md#ext-end-to-end). It drives the whole system at once, so it is also an [integration test](appendix-a-glossary.md#ext-integration-test): it checks that the parts work together.

Think of testing a bicycle. A unit test spins one wheel on a bench. An end-to-end test rides the bicycle, which is the only way to learn that the chain fits the gears. Most of kiki's risk is in the fit: [jj](appendix-a-glossary.md#ext-jj), [SQLite](appendix-a-glossary.md#ext-sqlite), [processes](appendix-a-glossary.md#ext-process), [hooks](appendix-a-glossary.md#ext-hook), and crashes meeting each other.

There are three kinds of test:

| Kind                                                      | When to use it                                                    | When it runs                                                                     |
| --------------------------------------------------------- | ----------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| [Fast end-to-end test](#what-a-fast-end-to-end-test-runs) | Always the first choice                                           | On every check                                                                   |
| [Unit test](#when-a-unit-test-is-allowed)                 | Only for really complicated logic                                 | On every check                                                                   |
| [Live test](#live-tests) against the outside programs     | Facts that only the outside program or operating system can prove | Before a release, and when an outside version changes. Run cheap ones more often |

### What a fast end-to-end test runs

A fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end) uses the real part by default. These are real:

- the one program, [`kk`](appendix-a-glossary.md#kk): its commands, printed output, and [exit codes](09-commands.md#exit-codes)
- `kk` running as a [hook](appendix-a-glossary.md#ext-hook), as the [launcher](appendix-a-glossary.md#kk-launch), and as the [watcher](appendix-a-glossary.md#watcher)
- [SQLite](appendix-a-glossary.md#ext-sqlite), file [locks](appendix-a-glossary.md#ext-lock), and files on disk
- [jj](appendix-a-glossary.md#ext-jj), in a small scratch repository
- [processes](appendix-a-glossary.md#ext-process), their start times, and their parents

Use a [fake](appendix-a-glossary.md#fake) (a stand-in) only when the real part:

- is too slow for the [speed rules](#speed-rules);
- needs a network, an account, or money; or
- cannot be made to show the case on demand, such as a lost reply.

For example, a real [harness](appendix-a-glossary.md#harness) calls a [model](appendix-a-glossary.md#ext-model), which is slow and costs money. So tests use a [scripted harness](appendix-a-glossary.md#scripted-harness): a small program that follows a fixed list of steps. It edits real files and runs the real `kk hook` at each step.

A test that needs a fake runs a small test program in place of `kk`. That program calls the same startup code as `kk`, with the fakes passed in. Several test processes may share one fake, so a fake keeps its state in the test's own folder.

Each test has its own home folder. The watcher does not start by itself there, unless the test is about the watcher.

A fast end-to-end test checks results through the same surfaces a user has: output, [events](09-commands.md#kk-events), files, jj history, and status. It may also read saved [database rows](13-architecture/schema.md#tables), because several rules in this book are about what is saved. It does not check which functions were called.

[Live tests](#live-tests) supply the proof about a program that a fake replaces.

### Speed rules

Slow tests do not get run, so speed is part of the test's job. These are starting budgets on a developer's laptop. Nothing has been measured yet; the first working suite must measure them.

- One fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end) finishes within 1 second.
- The whole fast suite, with its unit tests, finishes within 30 seconds. Build time is not counted.

To stay inside them:

- **Run in parallel.** Each test has its own home folder, database, and repository. No test depends on another or on the order they run in.
- **Never sleep to wait.** Wait for the event or the saved state, with a [timeout](appendix-a-glossary.md#ext-timeout) that fails the test.
- **Control time.** Use the fake [clock](appendix-a-glossary.md#ext-system-clock). A rule such as "after 7 days" is tested by moving that clock.
- **Copy, do not rebuild.** Start from a prepared repository and a prepared database where the test is not about making them.
- **Group checks on one path.** One test may follow a full story, such as create, edit, finish, and close, and check each step.
- **Keep it repeatable.** A test that sometimes fails is a broken test. Fix it, and never hide it with a retry.

A test over its budget is made faster. If that is impossible, its proof moves to the [live tests](#live-tests), with the reason written beside it. Do not answer a slow end-to-end test by replacing it with unit tests of simple parts.

### When a unit test is allowed

A [unit test](appendix-a-glossary.md#ext-unit-test) calls one piece of logic directly. Write one only when both of these are true:

1. The logic is really complicated. A careful reader cannot tell that it is right by reading it, because its rules or orderings combine in many ways.
2. Fast [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) cannot cover those combinations inside the [speed rules](#speed-rules).

A comment on the test says what makes the logic hard. The unit test adds to an end-to-end test and never replaces it: at least one end-to-end test still runs that logic for real.

These are the only expected places. The list permits unit tests there and does not require them:

- reading the [finished tip](appendix-a-glossary.md#finished-tip) and the [owned chain](appendix-a-glossary.md#owned-chain) from an odd graph of revisions
- [landing detection](appendix-a-glossary.md#landing-detection)
- the [edit-recovery](05-cascade.md#proving-nothing-was-lost) decision: which copy of a commit holds which edits

Where one is allowed, the unit test passes plain data through the module's public interface and checks the answer. If it needs several [fakes](appendix-a-glossary.md#fake), write an end-to-end test instead.

These do not get unit tests:

- simple functions, data types, and conversions
- code that only passes a call along
- configuration loading, command parsing, and printed output
- one test file for each module or function, or a target percentage of lines covered

Delete a unit test when its logic becomes simple, or when a fast end-to-end test covers the same cases.

## Fakes

A [fake](appendix-a-glossary.md#fake) replaces one outside part at the edge of the system, so the rest stays real. [Package layout](13-architecture/crates.md#fakes) lists the interfaces. Each fake must show the hard cases:

| Interface   | In fast tests                                                                                                                       | Cases it must be able to show                                                                                                                                                                                                                                                                  |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Jj`        | Real [jj](appendix-a-glossary.md#ext-jj). A wrapper may change one call                                                             | A failed call. A program that writes a file during a call. A byte changed after a move                                                                                                                                                                                                         |
| `Rex`       | A fake [Rex](appendix-a-glossary.md#rex) server on a real [socket](appendix-a-glossary.md#ext-unix-socket). It starts real programs | A lost reply after a successful create. Two sessions with one label. An ignored unknown setting. A program started in the wrong folder. Reused ids after a restart. A "closed" reply while a [process](appendix-a-glossary.md#ext-process) still runs                                          |
| `Processes` | Real                                                                                                                                | A process that left its session. A reused process number                                                                                                                                                                                                                                       |
| `Harness`   | A [scripted harness](appendix-a-glossary.md#scripted-harness)                                                                       | Parallel tools. A background task. [Subagents](appendix-a-glossary.md#ext-subagent). A hook run twice, late, or never. A crash. A [wake](appendix-a-glossary.md#wake) that is lost or doubled. A turn that an error or a usage limit ended. An answer to the status command: signed in, or not |
| `GitHub`    | A fake [`gh`](appendix-a-glossary.md#ext-gh) program that records its arguments                                                     | A merged, closed, or missing [pull request](appendix-a-glossary.md#ext-pull-request). No sign-in. No network                                                                                                                                                                                   |
| `Clock`     | Fake                                                                                                                                | Any time the test sets                                                                                                                                                                                                                                                                         |
| `Notifier`  | Fake, records what was sent                                                                                                         | A notification command that fails                                                                                                                                                                                                                                                              |

## Crash tests

Any kiki [process](appendix-a-glossary.md#ext-process) may die between any two lines. Kiki has one answer: the [operations journal](appendix-a-glossary.md#operations-journal) and [catch-up](appendix-a-glossary.md#catch-up). So crash tests all have the same shape:

1. Start [`kk`](appendix-a-glossary.md#kk) with a named stop point. The program kills itself there, with no cleanup. Only the test program has stop points.
2. Run any `kk` command, which catches up.
3. Check that the action was finished or undone, and that every edit still exists.
4. Run the same command again. Nothing may change.

Every journal step has two stop points. `update.move:before` is after the step is written and before it runs. `update.move:after` is after it ran and before its result is written. The test reads kiki's own list of steps, so none is left out.

| Action                                                                | Extra start                                                                        | Expected after catch-up, at every stop point                                                                                                                                                                 |
| --------------------------------------------------------------------- | ---------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [Create](03-threads.md#creating-a-thread)                             | A free name                                                                        | The [thread](appendix-a-glossary.md#thread) is `creating` and then `active`, or `failed` with its folder in the [trash](appendix-a-glossary.md#trash). One [harness](appendix-a-glossary.md#harness) at most |
| [Launch](13-architecture/terminal-runtime.md#launching-an-agent-once) | One attempt, and `kk launch` killed before and after its claim                     | No second harness for that attempt                                                                                                                                                                           |
| [Update](05-cascade.md#when-something-crashes), shape `move`          | Unsaved edits in the child                                                         | Every byte exists. The child is on the old [base](appendix-a-glossary.md#base) or the new one, never between. The [note](appendix-a-glossary.md#note) is given if files moved                                |
| Update, shape `rewritten`                                             | A [stale](appendix-a-glossary.md#ext-stale-workspace) workspace with unsaved edits | The same, and the [recovery copy](appendix-a-glossary.md#recovery-copy) stays until the proof is recorded                                                                                                    |
| [Fold](07-publishing.md#folding-into-a-parent)                        | Parent with [unfinished work](appendix-a-glossary.md#unfinished-work)              | The work is folded once or not at all. The parent's unfinished bytes exist                                                                                                                                   |
| [Pull request](07-publishing.md#pull-requests)                        | Killed after `gh pr create` succeeded                                              | The existing pull request is found. No second one is opened                                                                                                                                                  |
| [Cleanup](03-threads.md#cleanup-and-trash), and restoring from trash  | A folder with ignored files                                                        | The whole folder is at its old path or in the trash, never split. The thread's row remains                                                                                                                   |
| [Reopen](03-threads.md#reopening)                                     | A closed thread                                                                    | `active`, or `closed` again. The new folder is in the trash only if it holds no edits. Otherwise it is kept and listed in repair                                                                             |
| [Restart](03-threads.md#restarting-an-agent)                          | An idle agent                                                                      | One harness on the same conversation, or `stopped`                                                                                                                                                           |
| [Repair](03-threads.md#repair)                                        | Two copies of an edit                                                              | The choice was made once or not at all. Both copies exist                                                                                                                                                    |
| `kk close --keep`                                                     | A child with unsaved edits                                                         | `closing` until every child moved. Every byte exists                                                                                                                                                         |

Two crashes have no step. If a command dies while it holds a [lock](13-architecture/crates.md#locks), the operating system frees it. If the [watcher](appendix-a-glossary.md#watcher) dies, nothing is lost.

## What must be proven

Each row is one fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end), or a step in a longer one. Unless it says otherwise, the start is:

- one scratch repository whose [trunk](appendix-a-glossary.md#ext-trunk) is at T0;
- `auth`, made by the [owner](appendix-a-glossary.md#owner) on trunk, with finished revision A1;
- `tests`, a child of `auth` that the owner made, with finished revision B1 on A1;
- `docs`, a child of `tests`, with finished revision C1 on B1;
- idle [scripted harnesses](appendix-a-glossary.md#scripted-harness), all [autonomous](appendix-a-glossary.md#autonomous).

"Refused (4)" means that the command exits with [code](09-commands.md#exit-codes) 4 and changes nothing.

### No edit is lost

These tests prove [the first invariant](02-invariants.md#no-edit-is-lost). Every one compares bytes. An **unsaved file** is one that jj neither saves nor ignores, such as a new file above its size limit.

| Start                                                                                                               | Action                                                                       | Expected                                                                                                                  |
| ------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `tests` has an unsaved new file `b.txt`                                                                             | `auth` finishes A2                                                           | `tests` is on A2 ([a base update](appendix-a-glossary.md#base-update)). `b.txt` has the same bytes                        |
| `tests` and A2 change the same line of `f`                                                                          | `auth` finishes A2                                                           | The [conflict](appendix-a-glossary.md#ext-conflict) in `f` holds both versions                                            |
| `docs` is [stale](appendix-a-glossary.md#ext-stale-workspace), with edited, new, renamed, deleted, and binary files | `docs` is updated                                                            | All five are as they were. The [recovery copy](appendix-a-glossary.md#recovery-copy) existed before jj moved anything     |
| `tests` has an ignored `.env`                                                                                       | A2 adds a different `.env`                                                   | The child's bytes stay on disk. The [note](appendix-a-glossary.md#note) says that jj skipped the file                     |
| The recovery folder cannot be written                                                                               | `docs` is stale and due for an update                                        | Nothing moves. `docs` stays [`behind`](appendix-a-glossary.md#behind)                                                     |
| The `Jj` wrapper changes a byte after the move                                                                      | `tests` is updated                                                           | [`recovery`](appendix-a-glossary.md#recovery); the copy is kept; a loud [notification](12-observability.md#notifications) |
| `tests` in `recovery`                                                                                               | The owner picks a copy in [`kk repair`](09-commands.md#kk-repair)            | The chosen bytes are on disk. The other copy stays in the recovery folder for 7 days                                      |
| `kk repair` has shown its choices                                                                                   | A file changes before the answer                                             | Refused (4), with the new choices. Nothing was applied                                                                    |
| `tests` in `recovery`, its agent in a turn                                                                          | `kk repair`                                                                  | It waits for a [safe moment](appendix-a-glossary.md#safe-moment), and saves before it applies                             |
| `tests` in `recovery`                                                                                               | The owner restores the saved files as a new revision                         | A new revision holds them. Nothing is overwritten                                                                         |
| A program writes `b.txt` during the jj call                                                                         | `tests` is updated                                                           | Both versions of `b.txt` exist, or the update ends in `recovery`                                                          |
| A2 changes `b.txt`, and a program writes it during the move                                                         | `tests` is updated by a [swap](appendix-a-glossary.md#swap-move)             | The program's bytes are in the swapped-out file or on disk, and the proof finds them. The event holds `clone_ms`          |
| Kiki dies after swapping some files                                                                                 | [Catch-up](appendix-a-glossary.md#catch-up)                                  | The rest are swapped, and those already swapped are skipped. Every byte matches                                           |
| The fake file system cannot clone                                                                                   | `tests` is updated, then updated again                                       | Moved in place. One loud `updates_in_place` event, and [`kk repo ls`](09-commands.md#kk-repo) marks the repo              |
| `tests` has an unsaved file: 2 MiB, new, above jj's size limit                                                      | Any command                                                                  | `unfinished`, and the file is named, although jj exits 0                                                                  |
| The same                                                                                                            | `tests` is updated                                                           | The file was in the recovery copy before the move. Its bytes on disk are the same after it                                |
| The same                                                                                                            | `kk close`, a fold, then automatic [cleanup](appendix-a-glossary.md#cleanup) | Each is refused and names the file and the fix. The folder is not moved                                                   |
| The same                                                                                                            | Add the file to `.gitignore`, then `kk close`                                | Allowed. The file goes to the [trash](appendix-a-glossary.md#trash) with the folder                                       |
| `tests` has that unsaved file                                                                                       | A2 adds a file with the same name                                            | jj skips it. The workspace's bytes stay, and the note says so                                                             |

### Finishing and bases

| Start                                                                             | Action                                             | Expected                                                                                                                                 |
| --------------------------------------------------------------------------------- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------- |
| An edit in `auth`'s [working revision](appendix-a-glossary.md#working-revision)   | [`kk done -m "Add login"`](09-commands.md#kk-done) | A finished revision with that description. The [bookmark](appendix-a-glossary.md#bookmark) is on it. Output names `tests`                |
| The same                                                                          | `jj commit -m "Add login"` by hand                 | The same result after the next catch-up                                                                                                  |
| A check in `[done] check` fails                                                   | `kk done -m x`                                     | Exit 1, its output is shown, nothing is committed                                                                                        |
| A revision with no description, then a described one above it                     | Any command                                        | The [finished tip](appendix-a-glossary.md#finished-tip) is below both                                                                    |
| An empty described revision, or one with a conflict                               | Any command                                        | It is not finished                                                                                                                       |
| A merge, a second root, or another thread's revision in the chain                 | Any command                                        | [`diverged`](appendix-a-glossary.md#diverged), with the reason. No update runs until the chain is single again                           |
| The owner moved, renamed, or deleted the bookmark                                 | `kk done`                                          | Kiki leaves the bookmark alone and says so. The thread still works                                                                       |
| `auth` has 3 changed files and A1                                                 | [`kk new`](09-commands.md#kk-new) inside `auth`    | The child sits on A1. Output says that 3 files are not included                                                                          |
| `auth` has changed files and nothing finished                                     | `kk new` inside `auth`                             | Refused (4), and it names `kk done`                                                                                                      |
| `auth` has unfinished work and a child                                            | Its turn ends, twice                               | The first `Stop` continues the turn with one [note](appendix-a-glossary.md#note). The second lets it end and shows `unfinished, N files` |
| A conflicted revision beneath `@`, fixed only in `@`                              | `kk done`                                          | Refused (4), printing `jj squash --into <revision>`. After that squash it works                                                          |
| Stale, `diverged`, or in `recovery`                                               | `kk done`                                          | Refused (4) for each                                                                                                                     |
| Unfinished work, no child: `auth`, then a [helper](appendix-a-glossary.md#helper) | Its turn ends                                      | No note for `auth`. The helper is asked                                                                                                  |
| Asked, and no hook since                                                          | 9 minutes, then 11                                 | Then shown as `unfinished`                                                                                                               |
| `tests` sits on A1                                                                | [`kk detach tests`](09-commands.md#kk-detach)      | Its base is the trunk commit beneath it. Its revisions are unchanged, and it is not `diverged`                                           |

### Updates

An update is due when a parent's [finished tip](appendix-a-glossary.md#finished-tip) changes. It has two [shapes](05-cascade.md#two-shapes-of-update) and needs a [safe moment](05-cascade.md#safe-moments).

| Start                                                                                   | Action                                                     | Expected                                                                                            |
| --------------------------------------------------------------------------------------- | ---------------------------------------------------------- | --------------------------------------------------------------------------------------------------- |
| `tests` idle                                                                            | Unfinished edits in `auth`                                 | No update row. `tests` stays in sync                                                                |
| `tests` idle                                                                            | `auth` finishes A2                                         | Shape `move`. `tests` is on A2, and `docs` becomes `behind`                                         |
| `docs` behind after that                                                                | Catch-up                                                   | Shape `rewritten`. `docs` is on the new B1 and is no longer stale                                   |
| `tests` in the middle of a tool                                                         | `auth` finishes A2, then A3, then the tool ends            | One update, straight to A3                                                                          |
| An update has started                                                                   | `auth` finishes A3                                         | A second update follows the first                                                                   |
| Claude Code child, three parallel tools                                                 | `PostToolBatch`                                            | The update runs once, after all three. No tool call is blocked                                      |
| Claude Code child with a background task                                                | `PostToolBatch`                                            | No update. It waits for `Stop` with no task listed                                                  |
| A hook with `agent_id`                                                                  | `PostToolBatch`                                            | No update                                                                                           |
| [Codex](appendix-a-glossary.md#codex) child                                             | `PostToolUse`, then `Stop` or its agent's `kk sync`        | No update at the first. Updated at either of the others                                             |
| Idle, but the harness has a child [process](appendix-a-glossary.md#ext-process)         | `auth` finishes A2                                         | The update waits until that process ends                                                            |
| Idle, but a file changed 1 second ago                                                   | `auth` finishes A2                                         | It waits for `quiet_period`, then runs                                                              |
| Idle, but a subagent or background task is known, or may exist                          | `auth` finishes A2                                         | No update                                                                                           |
| Last hook is `Stop`, but a wake or another program's `Stop` hook has continued the turn | `auth` finishes A2                                         | Not idle. No update                                                                                 |
| Just started: `SessionStart` came, and no prompt yet                                    | `auth` finishes A2                                         | Counts as idle. Updated                                                                             |
| No harness runs in `tests`                                                              | `auth` finishes A2                                         | Updated at once                                                                                     |
| No harness, but a restart has planned or claimed an attempt                             | `auth` finishes A2                                         | No update. `kk launch` claims under the [thread lock](appendix-a-glossary.md#thread-lock)           |
| `docs` stale, agent in a turn                                                           | Its agent runs [`kk sync`](09-commands.md#kk-sync)         | Updated, and the output is the [note](appendix-a-glossary.md#note)                                  |
| Trunk moves by a fetch; `auth` is in a turn                                             | `PostToolBatch`, then `Stop`                               | Nothing at the first. Updated at the second. With `trunk = "boundary"`, updated at the first        |
| `auth` is [pinned](appendix-a-glossary.md#pinned-thread)                                | Trunk moves                                                | No update                                                                                           |
| An update is moving files                                                               | A prompt arrives                                           | It waits until the jj call ends                                                                     |
| That jj call hangs                                                                      | The prompt hook nears its 120 seconds                      | That one prompt is refused: "kiki is moving files, send it again"                                   |
| An update has the lock and has touched no file                                          | A prompt waits 3 seconds                                   | The update is cancelled and tried later                                                             |
| A2 conflicts with B1                                                                    | `auth` finishes A2                                         | `tests` is on A2 and [`conflicted`](appendix-a-glossary.md#conflicted). `docs` is given nothing new |
| `tests` [conflicted](appendix-a-glossary.md#conflicted)                                 | Its agent fixes the files, then runs `jj squash --into B1` | B1 is finished again, and `docs` is updated                                                         |

### Notes and wakes

A [note](appendix-a-glossary.md#note) may repeat. A [wake](appendix-a-glossary.md#wake) starts a turn in an idle agent.

| Start                                                                                 | Action                                                              | Expected                                                                                         |
| ------------------------------------------------------------------------------------- | ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| Update at `PostToolBatch`                                                             | The hook returns                                                    | Its output holds one note: both bases, changed files, each conflicted revision and how to fix it |
| A note was given                                                                      | A later hook of the same session                                    | The note is marked as seen and is not given again                                                |
| A note was given                                                                      | The harness crashes and restarts                                    | The note is given again                                                                          |
| A note given 3 times and never seen                                                   | The next chance                                                     | Not given. A [notification](12-observability.md#notifications) is sent                           |
| Idle update without conflicts                                                         | Nothing else                                                        | No wake. The note comes with the next prompt                                                     |
| Idle update with conflicts, [autonomous](appendix-a-glossary.md#autonomous)           | Catch-up runs twice                                                 | One wake for that base revision                                                                  |
| The same, [guarded](appendix-a-glossary.md#guarded)                                   | Catch-up                                                            | No wake. A notification                                                                          |
| Update at `Stop` with conflicts, autonomous                                           | The hook returns                                                    | The turn continues with the note                                                                 |
| `auth` has two running [helpers](appendix-a-glossary.md#helper) and the child `tests` | Both helpers stop                                                   | One wake, after the second. It holds both results                                                |
| One of those is `proposed`                                                            | It folds or fails                                                   | One more wake                                                                                    |
| Idle agent                                                                            | [`kk prompt auth -m "go"`](09-commands.md#kk-prompt), then a second | One wake with both messages, each with its id                                                    |
| The wake route loses the message                                                      | 60 seconds pass                                                     | Tried again, 3 times at most. Then a restart that resumes the same conversation with the message |
| The wake arrives twice                                                                | The next hook                                                       | The message id shows that it was handled. Nothing is sent again                                  |
| A restart is due while Rex.app shows the terminal                                     | 9 minutes, then 10                                                  | Waits, then restarts                                                                             |
| Any wake                                                                              | The fake Rex server's log                                           | No text was ever typed into a terminal                                                           |
| A helper's route is the `Stop` hook's waiting process                                 | It wakes the agent                                                  | The thread is `working` before the message is handed over                                        |
| `kk wait --children --for finished --timeout 5s`                                      | No child stops                                                      | Exit 6                                                                                           |

### Authority

[Authority](04-authority.md) decides who may do what. A caller is the owner or an agent.

| Start                                                                                   | Action                                                                                                                  | Expected                                                                             |
| --------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| A [shell](appendix-a-glossary.md#ext-shell) below a harness, with `KIKI_THREAD` removed | `kk landed auth`                                                                                                        | Exit 3: process ancestry marks it as an agent                                        |
| A shell with `KIKI_THREAD` and no harness above it                                      | `kk landed auth`                                                                                                        | Exit 3                                                                               |
| [Autonomous](appendix-a-glossary.md#autonomous) agent in `auth`                         | `new`, then `prompt`, `close`, `reopen`, `restart`, and `repair` on the [helper](appendix-a-glossary.md#helper) it made | Allowed. Each is in [`kk events`](09-commands.md#kk-events) with `auth` as the actor |
| The same agent                                                                          | `close` on itself, its parent, a sibling, or another repository's thread                                                | Exit 3 for each                                                                      |
| Its helper is in [`recovery`](appendix-a-glossary.md#recovery)                          | That agent runs [`kk repair`](09-commands.md#kk-repair)                                                                 | Only choices that discard nothing are allowed. Others exit 3                         |
| The owner made a child on a helper of `auth`                                            | The agent of `auth` closes that child, then the helper                                                                  | Refused for both. The owner may do both                                              |
| [Guarded](appendix-a-glossary.md#guarded) agent                                         | `kk ls`, `kk done`, `kk sync`, then `kk new`                                                                            | The first three work. The last exits 3                                               |
| Guarded parent with permission `ask`                                                    | The owner makes a child                                                                                                 | The child is guarded with `ask`, and cannot be made wider                            |
| `permissions = "unchecked"` as a default                                                | Any command                                                                                                             | Exit 2, and it names the file and the key                                            |
| The owner's shell                                                                       | `kk new x --permissions unchecked`                                                                                      | Started in that mode, and it is recorded                                             |
| Five [live agents](appendix-a-glossary.md#agent-cap)                                    | `kk new`, `kk reopen`, `kk restart` of a stopped thread                                                                 | Refused (4). The owner's `--over-limit` works                                        |
| Five live agents, one thread becomes `proposed`                                         | `kk new`                                                                                                                | Allowed                                                                              |
| At the cap, a failed check sends a `proposed` thread back                               | `kk new`                                                                                                                | That thread goes on. `kk new` is refused (4) until the count is under                |
| `kk repo unregister` shows its plan                                                     | A thread is created before the answer                                                                                   | Refused (4), with the new plan                                                       |
| A destructive command with no terminal                                                  | Run it                                                                                                                  | Exit 3, with the flag named if there is one                                          |

### Closing and arriving

[Closing](03-threads.md#closing-a-thread) ends a thread. Its finished work may first [arrive](appendix-a-glossary.md#arrive) in its base.

| Start                                                                     | Action                                                                                                         | Expected                                                                                                                              |
| ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| No changes ever                                                           | [`kk close`](09-commands.md#kk-close)                                                                          | [Cleanup](appendix-a-glossary.md#cleanup)                                                                                             |
| [Unfinished work](appendix-a-glossary.md#unfinished-work)                 | `kk close`                                                                                                     | Refused (4), naming `kk done` and `--unfinished`                                                                                      |
| Unfinished work                                                           | `kk close --unfinished`                                                                                        | Saved as its own revision, not folded                                                                                                 |
| `auth` finished, on trunk, no children                                    | `kk close auth`, then yes to the plan                                                                          | Revisions and bookmark kept, cleanup, and a warning                                                                                   |
| The same, with checks or `human` in `[arrive.trunk]`                      | `kk close auth`                                                                                                | `proposed` until they pass, then the same. With `pr`, one pull request                                                                |
| A [helper](appendix-a-glossary.md#helper) with finished work              | Its parent's agent closes it                                                                                   | [Folded](appendix-a-glossary.md#fold): the parent's tip is the helper's. The helper's bookmark is gone. Output names both old tips    |
| `docs`, made by the owner                                                 | `kk close docs` with no terminal                                                                               | Exit 3, naming `--fold` and `--keep`                                                                                                  |
| `tests` has the stopped child `docs`                                      | `kk close tests --keep`                                                                                        | `closing` until `docs` sits on `auth`. The bookmark stays                                                                             |
| The same, and moving `docs` would conflict                                | `kk close tests --keep`                                                                                        | Refused (4), naming `docs`                                                                                                            |
| `docs` has a live harness, idle or not                                    | `kk close tests --fold`, then with `--with-children`                                                           | Refused (4). Then `docs` first, and `tests` second                                                                                    |
| The helper is behind its base                                             | `kk close`                                                                                                     | Updated first. If it conflicts, it must be fixed before any [gate](appendix-a-glossary.md#gate) runs                                  |
| `[arrive.parent]` has a [check](appendix-a-glossary.md#check) that passes | Close a helper                                                                                                 | The check ran at the exact tip, in its own [workspace](appendix-a-glossary.md#workspace), which is then in the trash                  |
| A check that fails                                                        | Close a helper                                                                                                 | It is woken with the last 200 lines of output and is `active`. After 2 attempts it is `blocked`, and the parent is told               |
| The same, after one failure                                               | The helper finishes a fix and its turn ends                                                                    | Proposed again with no new `kk close`                                                                                                 |
| The same                                                                  | `kk close` again, or `kk close --cancel`                                                                       | The first resets the count. The second drops the wish to arrive                                                                       |
| A check that never ends                                                   | Close a helper                                                                                                 | Stopped at its timeout, as a failure. The [repo lock](appendix-a-glossary.md#repo-lock) was free all along                            |
| `approval = "human"`                                                      | Close a helper, then [`kk approve`](09-commands.md#kk-approve)                                                 | [`proposed`](appendix-a-glossary.md#proposed) until approved, then folded                                                             |
| The same                                                                  | `kk approve --reject -m "no tests"`                                                                            | `active` again, and the reason reaches the [agent](appendix-a-glossary.md#ext-agent)                                                  |
| Approved, then the tip changes                                            | Catch-up                                                                                                       | All gates run again                                                                                                                   |
| Approved, then the base moves and rebases cleanly                         | Catch-up                                                                                                       | Checks run again. The approval stays                                                                                                  |
| Parent in a turn, with unsaved edits                                      | A helper passes its gates                                                                                      | The fold waits for a [safe moment](appendix-a-glossary.md#safe-moment). The parent's unfinished edits sit on top, with the same bytes |
| Two helpers pass at once                                                  | Both fold                                                                                                      | One at a time, locking only parent and helper. The second is updated first                                                            |
| `proposed`, then its base moves                                           | Catch-up                                                                                                       | Updated, unless its pull request is open or an in-place check runs                                                                    |
| `docs` is `proposed` into `tests`                                         | `tests` folds, lands, or closes                                                                                | `docs` is `active` again, with the reason                                                                                             |
| A check that takes a while                                                | The parent's agent closes a helper                                                                             | Exit 0 at once, saying `proposed`. Later catch-ups go on, and a note tells the parent that it folded or failed                        |
| That helper is `ready`                                                    | The parent's agent runs [`kk sync`](09-commands.md#kk-sync)                                                    | The fold happens then                                                                                                                 |
| That helper is `proposed`                                                 | The parent's agent runs [`kk wait`](09-commands.md#kk-wait) for `arrived`, `folded`, or `closed`, then `ready` | The first three are refused (4): the fold needs that agent's own safe moment. `ready` returns when gates passed                       |
| A check's process is gone and left no result                              | Catch-up, 3 times                                                                                              | Run again each time. After 3 it counts as one failed attempt                                                                          |
| An in-place check, and files keep changing                                | 3 tries                                                                                                        | One failed attempt                                                                                                                    |
| The `kk` that started a check is killed                                   | The check ends, then any command                                                                               | Its result file is read. It does not run again                                                                                        |
| `prs = false`                                                             | `kk close --pr`                                                                                                | Refused (4). `gh` was not run                                                                                                         |
| `prs = true`, thread on trunk                                             | `kk close --pr`                                                                                                | One push, one `gh pr create`, the description as its body. No merge and no comment                                                    |
| `prs = true`, parent not landed                                           | `kk close tests --pr`                                                                                          | Refused (4)                                                                                                                           |

### Landing

[Landing detection](07-publishing.md#noticing-a-landing) runs when a fetch moves trunk. The first five follow what was [measured on jj 0.46.0](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md).

| Start                                                            | Action                                                                                               | Expected                                                              |
| ---------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------- |
| `auth` with two [revisions](appendix-a-glossary.md#ext-revision) | [Trunk](appendix-a-glossary.md#ext-trunk) gets a [squash](appendix-a-glossary.md#ext-squash) of them | [Landed](appendix-a-glossary.md#land)                                 |
| The same                                                         | Trunk gets an unrelated commit                                                                       | Not landed                                                            |
| The same                                                         | Trunk gets the squash and then an edit to the same line, in one fetch                                | Landed, because each new commit is checked                            |
| The same                                                         | A squash with a reviewer's edit in another file                                                      | Landed                                                                |
| The same                                                         | A squash in which a reviewer changed the same line                                                   | Not found by jj alone                                                 |
| That last case, bookmark pushed                                  | One [`gh`](appendix-a-glossary.md#ext-gh) lookup shows a merged pull request with that head          | Landed. The lookup only read                                          |
| The same                                                         | The owner runs [`kk landed auth --as <commit>`](09-commands.md#kk-landed)                            | Landed. An agent gets exit 3                                          |
| `auth`'s bookmark was never pushed, or `lookup = false`          | Fetch                                                                                                | `gh` is not run                                                       |
| `auth`'s tip is in trunk by a merge                              | Fetch                                                                                                | Landed                                                                |
| A thread whose changes cancel out                                | Any fetch                                                                                            | Never landed                                                          |
| `auth` landed, with a newer finished revision                    | Catch-up                                                                                             | `active`. The newer revision is on trunk                              |
| `auth` landed, with child `tests`                                | Catch-up                                                                                             | Only B1 moved onto the trunk commit, with no conflict. `docs` follows |

### Cleanup and reopening

[Cleanup](03-threads.md#cleanup-and-trash) moves a folder to the [trash](appendix-a-glossary.md#trash).

| Start                                                                  | Action                                        | Expected                                                                                                                                            |
| ---------------------------------------------------------------------- | --------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Landed](appendix-a-glossary.md#land) and idle                         | 59 minutes, then 61                           | Still there, then cleaned up with a soft [notification](12-observability.md#notifications)                                                          |
| Landed, with a child not yet moved                                     | 2 hours                                       | Not cleaned up                                                                                                                                      |
| Landed, with a new unsaved edit                                        | Cleanup                                       | Stops. `active` again, with a notification                                                                                                          |
| Cleanup done                                                           | Look                                          | The whole folder is in the trash, `.env` included. jj forgot the workspace. The local bookmark is gone, the remote branch is not, and the row stays |
| The harness ignores a polite request                                   | Cleanup                                       | Ended by force. No other process was signalled                                                                                                      |
| A process that left its session holds the folder                       | Cleanup                                       | It is reported. The rename still works                                                                                                              |
| The trash is on another disk                                           | Cleanup                                       | Refused. Nothing is copied or deleted                                                                                                               |
| Trash entry                                                            | 6 days, then 8                                | There, then deleted, ignored files included                                                                                                         |
| A file in the trash entry was written after the move                   | 8 days                                        | Kept, and shown as a late edit                                                                                                                      |
| Trash entry                                                            | [`kk trash restore`](09-commands.md#kk-trash) | Same bytes                                                                                                                                          |
| Low disk                                                               | Catch-up                                      | A warning. Nothing is deleted early                                                                                                                 |
| [Helper](appendix-a-glossary.md#helper) with no changes, parent closed | Catch-up                                      | Cleaned up                                                                                                                                          |
| Unlanded, untouched                                                    | 20 days, then 22                              | Active, then `stale` in [`kk ls`](09-commands.md#kk-ls). Never cleaned up by itself, like a thread of the owner's with nothing to land              |
| Closed, folder in the trash                                            | [`kk reopen`](09-commands.md#kk-reopen)       | Same path, at the finished tip. Ignored files are back, and the conversation resumes                                                                |
| Folded                                                                 | `kk reopen`                                   | At the parent's tip                                                                                                                                 |
| Landed by a squash, then cleaned up                                    | `kk reopen`                                   | At the current trunk, with none of the squashed work replayed. Old revision ids are in the events                                                   |
| Two `kk reopen` of one thread                                          | Both run                                      | One wins the name and path. The other is refused (4)                                                                                                |
| [Harness](appendix-a-glossary.md#harness) crashed                      | [`kk restart`](09-commands.md#kk-restart)     | Same conversation, one harness                                                                                                                      |

### Creating and launching

[Creating](03-threads.md#creating-a-thread) is a list of steps, and only one [launch](appendix-a-glossary.md#kk-launch) may win.

| Start                                                  | Action                                                 | Expected                                                                                                                 |
| ------------------------------------------------------ | ------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------ |
| A registered repository                                | [`kk new login -m "add login"`](09-commands.md#kk-new) | `active`. Folder, bookmark, one [Rex session](appendix-a-glossary.md#rex-session), and one harness with its first prompt |
| A bookmark `login` exists                              | `kk new login`                                         | Refused (4). The bookmark is untouched                                                                                   |
| A folder already at the default path                   | `kk new login`                                         | A short suffix is added to the new folder's name. The old folder is untouched                                            |
| The fake Rex server loses its reply                    | `kk new`                                               | One harness                                                                                                              |
| Two launchers with one attempt                         | Both start                                             | One becomes the harness. The other exits                                                                                 |
| Rex starts the launcher in the wrong folder            | `kk new`                                               | The launcher refuses. `failed`                                                                                           |
| The session-start hook never comes                     | The timeout passes                                     | `failed`; terminal ended, folder in the trash, bookmark gone, row kept                                                   |
| [Codex](appendix-a-glossary.md#codex) is not installed | `kk new --harness codex`                               | Exit 5. No folder is left                                                                                                |

### Catch-up and the watcher

[Catch-up](13-architecture/op-log-watcher.md#what-catch-up-does) is safe to repeat, and the [watcher](appendix-a-glossary.md#watcher) only makes it prompt.

| Start                                                                            | Action                                                | Expected                                                                                                               |
| -------------------------------------------------------------------------------- | ----------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------- |
| Unsaved edits, nothing due or interrupted                                        | `kk ls`, `kk status`, `kk log`                        | No new jj [operation](appendix-a-glossary.md#ext-operation), and no file changed                                       |
| An update is due, and the child is in a turn                                     | `kk ls`                                               | Its files do not change until a [safe moment](appendix-a-glossary.md#safe-moment)                                      |
| Two [operation heads](13-architecture/op-log-watcher.md#several-operation-heads) | Any command                                           | Merged once, under the [repo lock](appendix-a-glossary.md#repo-lock), and read again                                   |
| Another command holds one thread's lock                                          | `kk ls`                                               | Prints at once and skips that thread's work                                                                            |
| Two commands catch up together                                                   | Run both                                              | One update, one [note](appendix-a-glossary.md#note)                                                                    |
| Updates due in `tests` and `docs`                                                | A hook of `tests`, then `kk ls`, then the watcher     | The hook starts only its own. `kk ls` starts none. The watcher starts the rest                                         |
| A stuck operation                                                                | Any command                                           | In the attention list and in `kk repair`                                                                               |
| The database is locked, or kiki's code fails                                     | Any [hook](appendix-a-glossary.md#ext-hook)           | Exits 0 in time, and the tool call goes on. The next hook catches up                                                   |
| No watcher, or one stopped with `--stop`                                         | Any command                                           | One starts. Ten commands at once still start only one                                                                  |
| Watcher running                                                                  | `jj commit` by hand in `auth`                         | `tests` is updated with no `kk` command                                                                                |
| Watcher running                                                                  | A harness is killed                                   | `blocked`, and a notification                                                                                          |
| A harness hangs                                                                  | 30 minutes                                            | `working`, with the time since its last hook. Not restarted                                                            |
| Watcher running                                                                  | 50 jj operations within 250 ms                        | One catch-up                                                                                                           |
| The workspace folder was deleted by hand                                         | `kk ls`, then [`kk repair`](09-commands.md#kk-repair) | Shown. Repair lists choices and does nothing alone                                                                     |
| The fake Rex server restarts and reuses its ids                                  | Any command                                           | Threads are `stopped`, not `blocked`. No old id is trusted. `kk restart --all` brings back stopped and crashed threads |
| Two harnesses run for one thread                                                 | `kk repair`                                           | Both are shown. Only the owner may end one                                                                             |
| A renamed folder, bookmark, or Rex label                                         | Any command                                           | The same [thread](appendix-a-glossary.md#thread)                                                                       |

### Accounts

[Accounts](13-architecture/harness-adapter.md#accounts) has the rules ([D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md)). The [scripted harness](appendix-a-glossary.md#scripted-harness) plays the harness's sign-in report, so no test needs a real login.

| Start                                                                                           | Action                                                         | Expected                                                                                                      |
| ----------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Two [accounts](appendix-a-glossary.md#account) listed, both signed in                           | [`kk new a`](09-commands.md#kk-new), then `kk new b`           | The two [threads](appendix-a-glossary.md#thread) get different accounts. Each harness has its folder variable |
| `ANTHROPIC_API_KEY` is set where the test runs                                                  | `kk new`                                                       | The harness does not have that variable                                                                       |
| No listed account is signed in                                                                  | `kk new`                                                       | Exit 5, and the message names `kk account login`. No folder is left                                           |
| A thread on the account `second`                                                                | The harness ends a turn with a usage-limit error               | `blocked`, and a limit mark on `second`. A new run on another account resumes the same conversation           |
| The same, with `handoff = "offer"`                                                              | The same error                                                 | No harness is ended. `usage_limit` names the restart command                                                  |
| Every account has a limit mark                                                                  | The same error                                                 | No harness is ended. `usage_limit` is raised once                                                             |
| Kiki dies between ending the old harness and starting the new one                               | [Catch-up](appendix-a-glossary.md#catch-up)                    | One harness, on the new account                                                                               |
| A thread on `second`                                                                            | [`kk restart --account default`](09-commands.md#kk-restart)    | One harness, under `default`, with the same conversation                                                      |
| A harness starts with a folder variable that is not its account's                               | The session-start [hook](appendix-a-glossary.md#ext-hook) runs | `kk status` shows the event `wrong_account_folder`. No harness is ended                                       |
| A login file in an [account folder](appendix-a-glossary.md#account-folder) that nobody may read | A full story: create, limit, handoff, close                    | Every command works, so kiki never opened it                                                                  |

### Commands and output

| Start                                                                                | Action                                    | Expected                                                                                                                                        |
| ------------------------------------------------------------------------------------ | ----------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| No terminal                                                                          | `kk`                                      | Prints the same as [`kk ls`](09-commands.md#kk-ls)                                                                                              |
| Each read command and each final result                                              | `--json`                                  | Valid [JSON](appendix-a-glossary.md#ext-json) on [standard output](appendix-a-glossary.md#ext-standard-streams), and messages on standard error |
| No terminal                                                                          | Every command                             | None asks a question                                                                                                                            |
| An argument, `KIKI_THREAD`, and a folder that disagree                               | `kk status`                               | [The documented order](09-commands.md#which-thread-a-command-means) decides                                                                     |
| A mistake in the [configuration](11-configuration.md#where-settings-live)            | Any command, then a hook                  | The command exits 2, naming the file and the key. The hook exits 0                                                                              |
| A `.kiki` settings file committed to the repository                                  | Any command                               | Ignored, as [there is no repo file](11-configuration.md#why-there-is-no-repo-file)                                                              |
| A cursor from yesterday                                                              | `kk events --since <cursor> --follow`     | Every event once, in order                                                                                                                      |
| The [TUI](appendix-a-glossary.md#kk-tui) at 40 and 200 columns, in color and without | Draw every [state](03-threads.md#states)  | Each state is readable from text and [glyphs](10-interface/spec.md#glyphs) alone                                                                |
| Every TUI key                                                                        | Press it                                  | The same result as its command                                                                                                                  |
| No network allowed                                                                   | A full story: create, update, fold, close | It works. `gh` was never run                                                                                                                    |

## Live tests

A live test runs a real outside program. Keep them few, and put every other case in a [fast test](#what-a-fast-end-to-end-test-runs). They run by hand, in a scratch repository and a scratch home folder. They never touch the owner's Rex server or settings.

The first ten are the [observations](15-build-sequencing.md#observations) and their pass marks, with kiki in place of the scripts. The others are:

| Program                                                         | What must be true                                                                                                                                                                                                                                                           |
| --------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Claude Code](13-architecture/harness-adapter.md#claude-code)   | The session-start [hook](appendix-a-glossary.md#ext-hook) fires once, before any tool, on a fresh start and on a resume. The owner's hooks still run. The launch setting changes no file. `auto` mode starts as asked                                                       |
| A home Mac, over [SSH](appendix-a-glossary.md#ext-ssh)          | [Home Mac probes](15-build-sequencing.md#home-mac-probes) M1 and M2 pass, with kiki in place of the scripts                                                                                                                                                                 |
| [Accounts](13-architecture/harness-adapter.md#accounts)         | [Account probes](15-build-sequencing.md#account-probes) A1, A2, A3, and A7 pass, with kiki in place of the scripts                                                                                                                                                          |
| [Codex](13-architecture/harness-adapter.md#codex)               | The same, with hooks trusted for that launch only. `--approve-for-me` starts as asked. Every agent command works from inside, or its [fallback](03-threads.md#finishing-work) does. No request file is ever in a commit                                                     |
| [Rex](13-architecture/terminal-runtime.md#the-dedicated-server) | The server outlives `kk`. With `--restore=false`, a restart brings back no program. The launcher starts in the right folder with no shell between. Closing a terminal ends its programs, or the [process](appendix-a-glossary.md#ext-process) check finds those that remain |
| [Rex.app](13-architecture/terminal-runtime.md#showing-a-thread) | It shows a thread on kiki's server. [`kk switch`](09-commands.md#kk-switch) changes one window only. Quitting or updating the app ends no agent                                                                                                                             |
| [`gh`](07-publishing.md#pull-requests)                          | Opens one pull request, and finds a merged one by its head commit                                                                                                                                                                                                           |
| [jj](appendix-a-glossary.md#ext-jj), at a new version           | Every fast test passes, and the [jj probe script](https://github.com/skeswa/kiki/blob/main/journal/tools/design-interview/jj-probes.sh) prints the same results                                                                                                             |

A live test that fails is a fact about that version. Write it down in the [journal](https://github.com/skeswa/kiki/blob/main/journal/README.md), use the [planned fallback](15-build-sequencing.md#what-each-result-changes), and correct the fake. A fake never behaves better than the real program.
