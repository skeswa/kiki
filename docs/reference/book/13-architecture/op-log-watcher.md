# Catch-up and the watcher

Kiki has no permanent server. Instead, every [`kk`](../appendix-a-glossary.md#kk) command and every [hook](../appendix-a-glossary.md#ext-hook) starts with [catch-up](../appendix-a-glossary.md#catch-up): a repeatable step that compares the world with kiki's [database](schema.md). It then finishes or undoes any work that was cut short. The [watcher](../appendix-a-glossary.md#watcher) is a small background program that does the same thing when nobody runs a command.

[D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md) records this choice. Nothing here is built yet.

## What catch-up does

[Catch-up](../appendix-a-glossary.md#catch-up) runs these steps in order:

1. Read what changed in [jj](../appendix-a-glossary.md#ext-jj), the [version-control](../appendix-a-glossary.md#ext-version-control) tool kiki drives.
2. Look at [processes](../appendix-a-glossary.md#ext-process), [Rex](../appendix-a-glossary.md#rex) terminals, and the [trash](../appendix-a-glossary.md#trash).
3. Record what it saw, with one [event](../appendix-a-glossary.md#event-list) for each change, in one short [transaction](../appendix-a-glossary.md#ext-transaction). A transaction is saved whole or not at all.
4. Finish or undo interrupted work.
5. Start work that is due, if this caller may.
6. Start the [watcher](../appendix-a-glossary.md#watcher) if it is missing.

How much of this happens depends on the caller:

| Caller                                       | Looks at                                                                | Interrupted work            | Due work it starts                                                                                                                                                                                 |
| -------------------------------------------- | ----------------------------------------------------------------------- | --------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Hook](../appendix-a-glossary.md#hook-entry) | jj and processes for its own [thread](../appendix-a-glossary.md#thread) | its own thread's            | its own thread's, and a waiting [fold](../appendix-a-glossary.md#fold) into it, at a [safe moment](../05-cascade.md#safe-moments)                                                                  |
| Command                                      | everything in its [repo](../appendix-a-glossary.md#ext-repository)      | every thread's in that repo | only what the person or [agent](../appendix-a-glossary.md#ext-agent) asked for                                                                                                                     |
| Watcher                                      | every repo                                                              | every thread's              | all of it: [base updates](../appendix-a-glossary.md#base-update), [wakes](../appendix-a-glossary.md#wake), [checks](../appendix-a-glossary.md#check), [cleanup](../appendix-a-glossary.md#cleanup) |

A command that only reads, such as [`kk ls`](../09-commands.md#kk-ls), still catches up first. It may finish interrupted work or join [operation heads](#several-operation-heads). No caller changes files in a [workspace](../appendix-a-glossary.md#workspace) except at a safe moment.

A problem with one thread never stops the rest. In a hook, any failure ends with [exit code](../appendix-a-glossary.md#ext-exit-code) 0, because [hooks never block](harness-adapter.md#hooks-never-block). The one exception is under [Locks](#locks).

**Many at once.** Ten hooks may run catch-up in the same second. Looking takes no [lock](#locks), so a slow reader could save old facts over new ones. A counter in [`jj_seen`](schema.md#tables) prevents that:

1. A reader notes the counter, for example 41, and then reads jj.
2. It saves its facts only if the counter is still 41, and makes it 42 in the same transaction.
3. If the counter moved, it throws its facts away and starts again. After three tries it leaves the repo to the next caller.

This is a [compare-and-swap](../appendix-a-glossary.md#ext-cas): save only if nothing changed since you looked. The same rule applies to every state change, so an event is recorded once even when ten callers notice it.

## Reading jj

[jj](../appendix-a-glossary.md#ext-jj) records each change to a [repository](../appendix-a-glossary.md#ext-repository) as an [operation](../appendix-a-glossary.md#ext-operation). The newest operation is the _head_. If the heads are the ones kiki last saw, jj has nothing new, and kiki does not run jj at all.

- **Finding the heads.** Kiki lists the files in `<main folder>/.jj/repo/op_heads/heads/`. Each file name is one head. In an added [workspace](../appendix-a-glossary.md#workspace), `.jj/repo` is a small file that points to the main one. Kiki stores the real path at [`kk init`](../09-commands.md#kk-init).
- **Why not a jj command.** On jj 0.46.0, no flag or command lists all heads without changing the repository (measured [2026-11-16](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-16-herdr-jj-revalidation.md)). So this one read depends on jj's own file layout. If the folder is missing or holds anything unexpected, [catch-up](../appendix-a-glossary.md#catch-up) skips the repo and says so.
- **Reading the rest.** Kiki runs `jj --at-op=<head> --ignore-working-copy`. Naming one exact operation means every answer comes from the same moment. The second flag stops jj from [snapshotting](../appendix-a-glossary.md#ext-snapshot), or saving the files on disk. Such reads changed nothing (measured 2026-11-16).
- **If that operation is gone,** because someone trimmed the [operation log](../appendix-a-glossary.md#ext-operation-log), kiki lists the heads again.

Two limits:

- A read sees only saved work. An edit that jj has not snapshotted shows up after the next snapshot. Some files are [never saved by jj](../05-cascade.md#saving-before-moving): ignored files, and new files above its size limit.
- Work done with plain [Git](../appendix-a-glossary.md#ext-git) shows up after the next ordinary jj command imports it.

Before it acts, kiki reads again under the [locks](#locks). Commands that write files cannot name an old operation: snapshots, `jj rebase`, `jj commit`, `jj workspace add` and `forget`, and `jj workspace update-stale`. They run in the [thread's](../appendix-a-glossary.md#thread) workspace under its [thread lock](../appendix-a-glossary.md#thread-lock) and the [repo lock](../appendix-a-glossary.md#repo-lock). Afterward kiki reads what really happened.

## Several operation heads

Two [jj](../appendix-a-glossary.md#ext-jj) commands that run together can each leave a [head](../appendix-a-glossary.md#ext-operation). jj joins them the next time an ordinary command runs. A list taken while jj swaps heads can also show two for an instant. That case has not been tested.

So when kiki sees several heads, or none, it does this:

1. It lists the heads up to five times, 20 ms apart.
2. If there are still several, it takes the [repo lock](../appendix-a-glossary.md#repo-lock) and lists once more.
3. It runs one ordinary command, `jj op log -n1 --ignore-working-copy`. It joined several heads and left files alone (measured on jj 0.46.0, 2026-11-16).
4. It lists again, and reads the single head that resulted.

If the repo lock is busy, [catch-up](../appendix-a-glossary.md#catch-up) skips the repo. If there are still no heads, or several, it also reports the repo as unreadable.

Joining heads can leave a [conflicted bookmark](../appendix-a-glossary.md#ext-conflict) or two versions of one [change](../appendix-a-glossary.md#ext-change). Any jj command would have done the same. Kiki shows the bookmark as moved. If the two versions are in a [thread](../appendix-a-glossary.md#thread)'s own chain, the thread becomes [`diverged`](../appendix-a-glossary.md#diverged) and waits for [`kk repair`](../09-commands.md#kk-repair).

## What catch-up looks at

| Source                                             | What it reads                                                                                                                                                                                                                                                                                                                                                                                               | What it may conclude                                                                                                                                                                        |
| -------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [jj](../appendix-a-glossary.md#ext-jj)             | [trunk](../appendix-a-glossary.md#ext-trunk); each [thread's](../appendix-a-glossary.md#thread) `@`, [owned chain](../appendix-a-glossary.md#owned-chain), [finished tip](../appendix-a-glossary.md#finished-tip), [conflicts](../appendix-a-glossary.md#ext-conflict), and [bookmark](../appendix-a-glossary.md#bookmark); whether its workspace is [stale](../appendix-a-glossary.md#ext-stale-workspace) | a new finished tip, `behind`, [`conflicted`](../appendix-a-glossary.md#conflicted), [`diverged`](../appendix-a-glossary.md#diverged), [landed](../appendix-a-glossary.md#landing-detection) |
| Folders                                            | whether each [workspace](../appendix-a-glossary.md#workspace) folder exists and is listed by jj                                                                                                                                                                                                                                                                                                             | missing folder                                                                                                                                                                              |
| [Processes](../appendix-a-glossary.md#ext-process) | each recorded [process id](../appendix-a-glossary.md#ext-process) and its start time                                                                                                                                                                                                                                                                                                                        | running, gone, or ended by a reboot                                                                                                                                                         |
| [Rex](../appendix-a-glossary.md#rex)               | the server's identity, sessions, and terminals                                                                                                                                                                                                                                                                                                                                                              | restarted or unknown server, missing or duplicate terminal                                                                                                                                  |
| [Trash](../appendix-a-glossary.md#trash)           | each entry and its deadline                                                                                                                                                                                                                                                                                                                                                                                 | entry to delete, late edit, entry that vanished                                                                                                                                             |
| Clock                                              | launch deadlines, [wake](../appendix-a-glossary.md#wake) timeouts, cleanup delays                                                                                                                                                                                                                                                                                                                           | work that is due                                                                                                                                                                            |

**A process id is not enough.** The system gives a dead program's number to a new one. Kiki always compares the number with the start time that the operating system reports. If both match, it is the same process. A start time before the last boot means the machine restarted. If the start time cannot be read, kiki treats the process as unknown: it never reports it gone and never [signals](../appendix-a-glossary.md#ext-signal) it. A [zombie](../appendix-a-glossary.md#ext-zombie), which is dead but not yet cleared away, counts as gone.

**Rex is evidence, not proof.** A terminal in a list does not show that an [agent](../appendix-a-glossary.md#ext-agent) runs. A missing one does not show that it ended. See [Terminal runtime](terminal-runtime.md#who-owns-what).

## Finishing interrupted work

Any action with several steps is written in the [operations journal](../appendix-a-glossary.md#operations-journal): create, update, [check](../appendix-a-glossary.md#check), [arrive](../appendix-a-glossary.md#arrive), close, [cleanup](../appendix-a-glossary.md#cleanup), reopen, restart, [repair](../03-threads.md#repair), and restoring from [trash](../appendix-a-glossary.md#trash). The tables are in [State schema](schema.md#tables).

**Nobody owns an operation.** Whoever holds the needed [locks](#locks) may run its next step. A step that must wait, such as waiting for a session to start, stores a deadline and releases every lock.

**Safe moments still apply.** A step that changes files waits for a [safe moment](../05-cascade.md#safe-moments), even after a crash. Until then the [thread](../appendix-a-glossary.md#thread) shows `updating`. A repair waits the same way. It also checks that what it showed you is still true, and ends with code 4 if not.

**Order.** Kiki saves "started" in its own [transaction](../appendix-a-glossary.md#ext-transaction), then acts, then saves "done". After a crash, a step marked "started" may have happened or not. So every kind of step has a question that the world can answer:

| Step                                                                       | Already done if                                                                         | Otherwise                                                                                                   |
| -------------------------------------------------------------------------- | --------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Add a [workspace](../appendix-a-glossary.md#workspace)                     | [jj](../appendix-a-glossary.md#ext-jj) lists it and its folder exists                   | forget the name; move a partial folder to [trash](../appendix-a-glossary.md#trash); add again               |
| Create a [bookmark](../appendix-a-glossary.md#bookmark)                    | it is at the planned [commit](../appendix-a-glossary.md#ext-commit)                     | create it if the name is free; if it points elsewhere, leave it and record that the thread has none         |
| Create a [Rex](../appendix-a-glossary.md#rex) session                      | the [launch attempt](terminal-runtime.md#launching-an-agent-once) was claimed           | wait until the deadline, then give up on that attempt                                                       |
| Copy files to a [recovery folder](../appendix-a-glossary.md#recovery-copy) | its file list, written last, is there                                                   | start a new folder                                                                                          |
| [Move](../05-cascade.md#moving) revisions                                  | the thread's own revisions sit on the new [base](../appendix-a-glossary.md#base)        | move again                                                                                                  |
| Bring files up to date                                                     | jj no longer calls the workspace [stale](../appendix-a-glossary.md#ext-stale-workspace) | [save first](../05-cascade.md#saving-before-moving), into a new recovery folder, then run it                |
| End a [harness](../appendix-a-glossary.md#harness)                         | its [process](../appendix-a-glossary.md#ext-process) and start time are gone            | end it again                                                                                                |
| Record a folder before the rename                                          | the record is saved                                                                     | [snapshot](../appendix-a-glossary.md#ext-snapshot), compare, and record again                               |
| Rename a folder to trash                                                   | only the trash path exists                                                              | only the old path: rename; both or neither: stop, and list it in [`kk repair`](../09-commands.md#kk-repair) |
| Forget a workspace                                                         | jj does not list it                                                                     | forget it                                                                                                   |
| Delete a bookmark                                                          | it is gone                                                                              | delete it only if it is still at the recorded commit                                                        |
| Run a [check](../appendix-a-glossary.md#check)                             | its result file exists                                                                  | if its process is gone, run it again, 3 times at most                                                       |
| Open a [pull request](../appendix-a-glossary.md#ext-pull-request)          | one exists for that exact [head](../appendix-a-glossary.md#ext-head)                    | open it                                                                                                     |

The dangerous gap is in a move. `jj rebase` first saves the new commits and then rewrites the files. If it dies between the two, the workspace is stale, with perhaps half its files new. [Catch-up](../appendix-a-glossary.md#catch-up) handles that as the [rewritten](../05-cascade.md#two-shapes-of-update) shape: it saves again, then brings the files up to date. An earlier recovery folder is never overwritten. If [the proof](../05-cascade.md#proving-nothing-was-lost) fails, the thread enters [`recovery`](../appendix-a-glossary.md#recovery) and both copies stay.

**Forward or back.** Each operation has one point after which kiki only goes forward. Before it, kiki undoes the work:

| Operation          | Last point for undoing                                                                                                               |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------ |
| Create             | the session-start [hook](../appendix-a-glossary.md#ext-hook) reports in                                                              |
| Reopen             | the same; the thread returns to `closed`                                                                                             |
| Update, repair     | revisions or files change; an update goes back to waiting                                                                            |
| Arrive             | the parent starts to move; the thread goes back to `active`                                                                          |
| Close `--keep`     | [cleanup](../appendix-a-glossary.md#cleanup) starts; children already moved stay on their new [base](../appendix-a-glossary.md#base) |
| Cleanup            | the folder is renamed; the thread goes back to `active`                                                                              |
| Restore from trash | the folder is renamed                                                                                                                |
| Restart            | the old harness is ended; after that, kiki starts the new one                                                                        |

A failed reopen moves its new folder to trash only if the folder has no edits. Otherwise the folder stays, and `kk repair` lists it.

Cleanup runs in this order: end the harness and terminals, snapshot, compare with the arrived work, record the files and their [hashes](../appendix-a-glossary.md#ext-hash), and rename. If the comparison finds more work, cleanup stops and the thread is `active` again. Trash is deleted by age only if it still [equals that record](schema.md#trash).

A fold first needs its child to be up to date. That update ends before the arrive operation begins.

A step that fails three times is marked `stuck`. Kiki stops trying, sends an [attention event](../appendix-a-glossary.md#attention-event), and lists it in `kk repair` with the error.

## Locks

Kiki uses [locks](../appendix-a-glossary.md#ext-lock) on files in `~/.local/share/kiki/locks/`, taken with the system call [`flock`](https://man7.org/linux/man-pages/man2/flock.2.html). The operating system releases such a lock when the last [process](../appendix-a-glossary.md#ext-process) holding the open file ends.

The order never changes:

1. [Thread locks](../appendix-a-glossary.md#thread-lock), from [ancestor to descendant](../appendix-a-glossary.md#descendant). Threads at the same depth go by `thread_id`.
2. The one [repo lock](../appendix-a-glossary.md#repo-lock), held only for a short run of [jj](../appendix-a-glossary.md#ext-jj) commands.
3. A short [SQLite](../appendix-a-glossary.md#ext-sqlite) write [transaction](../appendix-a-glossary.md#ext-transaction). Inside it, kiki takes no lock and runs no other program.

With one order, two callers cannot each hold what the other needs. After locking, kiki reads the threads again. If a parent changed meanwhile, it releases everything and starts over.

| Action                                                                                                              | Thread locks                                                               |
| ------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| Create a child, reopen                                                                                              | the parent, the new thread                                                 |
| [Base update](../appendix-a-glossary.md#base-update), restart, repair, [cleanup](../appendix-a-glossary.md#cleanup) | that thread                                                                |
| [`kk launch`](../appendix-a-glossary.md#kk-launch) claiming its attempt                                             | that thread                                                                |
| [Fold](../appendix-a-glossary.md#fold)                                                                              | the parent and the child; siblings are updated later, by their own updates |
| Close `--keep`                                                                                                      | the closing thread, then each child, one at a time                         |
| A prompt hook                                                                                                       | that thread                                                                |

- **Waiting.** [Catch-up](../appendix-a-glossary.md#catch-up) tries for 200 ms and then skips the thread. A command whose own action needs the lock tries for 30 seconds, then ends with code 6.
- **Never held while waiting** for an [agent](../appendix-a-glossary.md#ext-agent), a [check](../appendix-a-glossary.md#check), or a person.
- **A prompt never enters a half-moved folder.** The hook for a new prompt marks itself as waiting and tries for the lock. An update that has touched no file gives way once the mark is 3 seconds old. After files start to move, the hook waits until jj ends. Its own [time limit](../appendix-a-glossary.md#ext-timeout) is 120 seconds. Shortly before that, it refuses that one prompt with "kiki is moving files, send it again". If it finds a move cut short, it finishes the move first. A kiki hook refuses nothing else (not yet tested; see [Observations](../15-build-sequencing.md#observations)).
- **A dead holder with a live child.** If `kk` is killed while `jj` runs, that `jj` may still be writing. So each jj command that changes something keeps the lock files open too, and the locks stay held until it ends. Kiki turns off jj's file-monitor helper for such a command, so no background program keeps them.
- **No other program inherits them.** The [watcher](../appendix-a-glossary.md#watcher), the [Rex](../appendix-a-glossary.md#rex) server, a [harness](../appendix-a-glossary.md#harness), and a check start with those files closed.
- **Lock files are never deleted.** Two callers could then lock two different files with one name.

Kiki's locks bind only kiki. You and your agents may run jj at any moment, so kiki reads before and after each step.

**Locks and the database together.** The lock says who may act, and the database says what is true. A lock holder still changes a row only if it holds the expected state. A [hook](../appendix-a-glossary.md#ext-hook) that finds the database busy for 200 ms exits 0. A prompt hook keeps trying instead.

## The watcher

`kk watch` only makes kiki prompt. There is one per user. It keeps the lock on `locks/watch.lock` for its whole life. It holds no state and takes no requests.

It wakes for five things:

- a change in a repo's [operation](../appendix-a-glossary.md#ext-operation) heads folder;
- a [Rex](../appendix-a-glossary.md#rex) event, on one open connection;
- the end of a [harness](../appendix-a-glossary.md#harness) [process](../appendix-a-glossary.md#ext-process);
- a change to kiki's database, such as a [`Stop`](harness-adapter.md#claude-code) that a [hook](../appendix-a-glossary.md#ext-hook) recorded;
- a timer, set for the next thing that is due and never more than 30 seconds away.

It waits 250 ms for a burst to end, then runs [catch-up](../appendix-a-glossary.md#catch-up). Every signal is only a hint. A lost or doubled one does no harm. Rex, for example, loses events while a connection is down (measured [2026-11-27](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-27-rex-terminal-runtime.md)).

The [watcher](../appendix-a-glossary.md#watcher) also sends [notifications](../12-observability.md#notifications). It marks one as sent after sending it. A crash in between can repeat a notification, but cannot drop one.

The watcher also runs the deep [repair](../03-threads.md#repair) checks, on its timer and on Rex events. They ask Rex and jj whether a thread's terminal is missing or doubled, and whether jj still knows its [workspace](../appendix-a-glossary.md#workspace). The watcher saves each result with the time of the check, in [`repair_findings`](schema.md#repair-findings-table). [`kk ls`](../09-commands.md#kk-ls) and the [attention list](../appendix-a-glossary.md#attention-list) read only these saved results, because asking Rex and jj there would be too slow ([D-0037](https://github.com/skeswa/kiki/blob/main/journal/decisions/0037-show-saved-deep-checks-in-kk-ls.md)).

The watcher never starts the Rex server.

## Starting and stopping the watcher

Any command or [hook](../appendix-a-glossary.md#ext-hook) that finds nobody holding `watch.lock` starts `kk watch`. The new [process](../appendix-a-glossary.md#ext-process) is detached: it has its own [session](../appendix-a-glossary.md#ext-session), works in `/`, and is connected to no terminal. It closes every file it inherited, so a [harness](../appendix-a-glossary.md#harness) that waits for its hook's output is not kept waiting.

**Two at once.** Ten hooks may each start one. Each new watcher tries the [lock](../appendix-a-glossary.md#ext-lock) for one second. One wins and the rest exit 0. The wait is there because a caller that tests the lock holds it for an instant.

A watcher ends by itself in three cases, and the next caller starts a fresh one:

- the `kk` file on disk changed, or the [database](schema.md#migrations) is newer than it understands;
- the system refuses it permission to write the database, write to a repo, or reach [Rex](../appendix-a-glossary.md#rex). This is what happens if a hook inside a [sandbox](../appendix-a-glossary.md#ext-sandbox) started it;
- you ran [`kk watch --stop`](../09-commands.md#kk-watch). Only the [owner](../appendix-a-glossary.md#owner) may do that.

`kk watch --status` reports whether one is running, its process id, and when it last finished [catch-up](../appendix-a-glossary.md#catch-up). `--stop` checks the start time before it sends a [signal](../appendix-a-glossary.md#ext-signal).

After a reboot, nothing runs until the next `kk` command. See [When the watcher is not running](../12-observability.md#when-the-watcher-is-not-running).

## Cost

A [hook](../appendix-a-glossary.md#ext-hook) with nothing to do should take 100 ms at the median and 300 ms at the 95th percentile. That is a [budget](crates.md#time-budgets), not a result.

| Step                                  | Median | Maximum | Where              |
| ------------------------------------- | ------ | ------- | ------------------ |
| `jj op log -n1 --ignore-working-copy` | 12 ms  | 45 ms   | a scratch repo     |
| The same                              | 13 ms  | 19 ms   | a larger work repo |

These were measured on [2026-11-30](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md), 20 runs each, with [jj](../appendix-a-glossary.md#ext-jj) 0.46.0. A [Rust](../appendix-a-glossary.md#ext-rust) `kk` has not been measured.

When the heads have not changed, a hook runs no jj. When they have, one `jj log` call covers every [thread](../appendix-a-glossary.md#thread) in the repo. A hook does not connect to [Rex](../appendix-a-glossary.md#rex). An idle [watcher](../appendix-a-glossary.md#watcher) lists one small folder per repo every 30 seconds.

[Testing](../14-testing.md#catch-up-and-the-watcher) lists what must be proven.
