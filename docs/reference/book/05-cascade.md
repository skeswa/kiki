# Cascade

When a [thread](appendix-a-glossary.md#thread) finishes work, the threads built on it should receive that work without anyone moving [commits](appendix-a-glossary.md#ext-commit) by hand. Kiki does this for you. The whole feature is called the [cascade](appendix-a-glossary.md#cascade). One such move is a [base update](appendix-a-glossary.md#base-update).

Kiki works like someone who changes a tablecloth between courses. They lift every plate, change the cloth, put the plates back, and count them. Lifting is [saving](#saving-before-moving), and counting is [proving](#proving-nothing-was-lost). The one promise is in [Invariants](02-invariants.md#no-edit-is-lost): kiki never loses an edit that you have not committed. It has one limit, for [ignored files](03-threads.md#cleanup-and-trash) when a closed thread's folder leaves the [trash](appendix-a-glossary.md#trash). An update never moves or deletes an ignored file.

```mermaid
flowchart LR
    A[A base changed] --> B[Wait for a safe moment]
    B --> C[Save every edit]
    C --> D[Move]
    D --> E{Every edit still there?}
    E -- yes --> F[Record and tell the agent]
    E -- no --> G[Stop: recovery]
```

Nothing here is built. What this page says about [harnesses](appendix-a-glossary.md#harness) comes from reading their documentation. [What is not proven yet](#what-is-not-proven-yet) lists those claims. [D-0021](https://github.com/skeswa/kiki/blob/main/journal/decisions/0021-follow-finished-revisions.md), [D-0022](https://github.com/skeswa/kiki/blob/main/journal/decisions/0022-deliver-repeatable-notes.md), [D-0031](https://github.com/skeswa/kiki/blob/main/journal/decisions/0031-move-files-by-swapping-a-clone.md), [D-0032](https://github.com/skeswa/kiki/blob/main/journal/decisions/0032-catch-edits-that-undo-a-base-update.md), [D-0033](https://github.com/skeswa/kiki/blob/main/journal/decisions/0033-give-lost-notes-at-stop.md), and [D-0034](https://github.com/skeswa/kiki/blob/main/journal/decisions/0034-count-subagents-and-assume-quiet-ones-ended.md) record the choices.

## What starts an update

A [thread](appendix-a-glossary.md#thread) sits on a [base](appendix-a-glossary.md#base): its parent's [finished tip](appendix-a-glossary.md#finished-tip), or a [trunk](appendix-a-glossary.md#ext-trunk) [commit](appendix-a-glossary.md#ext-commit). A thread with a parent is a **child** of that [parent](appendix-a-glossary.md#parent-thread). Kiki compares the base with the commit that the child last sat on, called `synced_base`. When they differ, a [base update](appendix-a-glossary.md#base-update) starts waiting.

| What happened                                                                                                                                              | Shape     |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------- | --------- |
| The parent finished a [revision](appendix-a-glossary.md#ext-revision), with [`kk done`](09-commands.md#kk-done) or a plain `jj commit`                     | Move      |
| The parent folded a [helper](appendix-a-glossary.md#helper)'s work into itself                                                                             | Move      |
| The parent closed, so the child gets a [new base](03-threads.md#closing-a-thread)                                                                          | Move      |
| You fetched, trunk moved, and the thread is a [root thread](appendix-a-glossary.md#root-thread) that is not [pinned](appendix-a-glossary.md#pinned-thread) | Move      |
| The parent changed or removed a revision beneath the child, for example with `jj squash`                                                                   | Rewritten |
| A thread further down the stack moved                                                                                                                      | Rewritten |

Edits in the parent's [working revision](appendix-a-glossary.md#working-revision) start nothing. Neither does a revision with no description, or one with a [conflict](appendix-a-glossary.md#ext-conflict), because it is not finished. The finished tip stays below it.

Some cases are settled before any update starts:

- When trunk moves, [landing detection](07-publishing.md#noticing-a-landing) runs first. A thread whose work is already in trunk is not [rebased](appendix-a-glossary.md#ext-rebase) onto itself.
- A [diverged](appendix-a-glossary.md#diverged) child gets no update. Its [owned chain](appendix-a-glossary.md#owned-chain) is no longer one simple line, so kiki shows why and waits for [`kk repair`](09-commands.md#kk-repair).
- If kiki cannot find the child's old base, or a recorded rewrite of it, in the parent's chain, the child becomes diverged too. This can happen after `jj undo` in the parent.
- A [proposed](appendix-a-glossary.md#proposed) thread is updated like any other, and its [gates](07-publishing.md#proposed-work) then run again. It waits while its [pull request](appendix-a-glossary.md#ext-pull-request) is open or a check runs in its own folder.

## Two shapes of update

**Move.** The child's own [revisions](appendix-a-glossary.md#ext-revision) sit on an old [commit](appendix-a-glossary.md#ext-commit), and kiki [rebases](appendix-a-glossary.md#ext-rebase) them onto the new one. The child's files match what [jj](appendix-a-glossary.md#ext-jj) recorded, so jj can record any new edits first.

**Rewritten.** Somebody rewrote a revision beneath the child. jj then rebuilt everything above it, including the child's own commits. The child's folder still holds the old files, so jj calls the [workspace](appendix-a-glossary.md#workspace) [stale](appendix-a-glossary.md#ext-stale-workspace). Kiki has no commits to move. It has to bring the files up to date.

```mermaid
flowchart TB
    subgraph Move
        direction BT
        a1[a1] --> a2[a2: new tip]
        a1 --> b1[b1: child's revision]
        b1 -. kiki moves it .-> a2
    end
    subgraph Rewritten
        direction BT
        x1["a1, changed"] --> y1["b1, rebuilt by jj"]
        y1 --> y2["the child's @"]
        y2 -. files on disk are old .-> f[workspace folder]
    end
```

Rewritten is ordinary in a [stack](#stacks). These facts were [measured on jj 0.46.0](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md):

- A child based on a [finished revision](appendix-a-glossary.md#finished-revision) did not go stale when its parent's files were saved.
- In a chain A, B, C, moving B made C stale.
- In a stale workspace, jj suggests `jj workspace update-stale`. That command exited with 0 and removed an unsaved file from disk. The edit survived only in a second copy of the commit.

So an [agent](appendix-a-glossary.md#ext-agent) must never run `update-stale` itself. Kiki's [session-start text](13-architecture/harness-adapter.md#session-start) says to run [`kk sync`](09-commands.md#kk-sync) instead.

Both shapes can wait at once. Kiki then brings the files up to date first, moves second, and gives one [note](appendix-a-glossary.md#note).

## Waiting updates merge

Each [thread](appendix-a-glossary.md#thread) has at most one waiting update. A newer base replaces its target. Suppose `auth` finishes three [revisions](appendix-a-glossary.md#ext-revision) while `login-ui` is busy. `login-ui` moves once, straight to the third.

A waiting update shows as [behind](appendix-a-glossary.md#behind). Kiki reads the target again when the update starts, under the [lock](appendix-a-glossary.md#ext-lock). If the parent has gone back to the old base by then, the update is dropped.

Once an update starts changing files, its target is fixed. A later change makes a new waiting update.

| State      | Meaning                                                                                     |
| ---------- | ------------------------------------------------------------------------------------------- |
| `waiting`  | The base changed, and no file has been touched                                              |
| `updating` | The steps below are running, or a crash interrupted them                                    |
| `done`     | Every edit was proven present, and the note is stored                                       |
| `recovery` | Kiki could not prove every edit. It stops and [keeps the copies](#proving-nothing-was-lost) |

[State schema](13-architecture/schema.md#tables) holds the row.

## Safe moments

Kiki changes a [thread](appendix-a-glossary.md#thread)'s files only at a [safe moment](appendix-a-glossary.md#safe-moment). These are the only ones (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)):

| #   | Moment                                                                                                                                                                                                 | Condition                                                                                                                                 | [Trunk](appendix-a-glossary.md#ext-trunk) updates                                     |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| 1   | After a tool batch in the main [agent](appendix-a-glossary.md#ext-agent) of [Claude Code](appendix-a-glossary.md#claude-code) ([`PostToolBatch`](https://code.claude.com/docs/en/hooks#posttoolbatch)) | Kiki knows of no background task or [subagent](appendix-a-glossary.md#ext-subagent) in that [session](appendix-a-glossary.md#ext-session) | Only with [`[update] trunk = "boundary"`](11-configuration.md#finishing-and-updating) |
| 2   | The turn ends (`Stop`), in both [harnesses](appendix-a-glossary.md#harness)                                                                                                                            | No background task is listed                                                                                                              | Yes                                                                                   |
| 3   | The agent is idle                                                                                                                                                                                      | [Idle agents](#idle-agents) gives the rules                                                                                               | Yes                                                                                   |
| 4   | No harness is running                                                                                                                                                                                  | No launch is under way, and no file changed during the quiet period                                                                       | Yes                                                                                   |
| 5   | The agent ran [`kk sync`](09-commands.md#kk-sync)                                                                                                                                                      | No other tool of that turn is known to be running                                                                                         | Yes                                                                                   |

Anything kiki does not know counts as "not safe". An update that waits loses nothing.

At moments 1 and 2 the [hook](appendix-a-glossary.md#ext-hook) itself does the update. The harness waits for it before asking the [model](appendix-a-glossary.md#ext-model) for the next step. The quiet period cannot apply at 1, 2, and 5, because the agent has only just changed files.

At moment 4, a [session row](13-architecture/schema.md#tables) that is `planned` or `claimed` means that a launch is under way. `kk launch` takes the [thread lock](appendix-a-glossary.md#thread-lock) to claim its row, so a launch and an update cannot overlap.

Codex threads use moments 2 to 5 only. If the [probe](15-build-sequencing.md#what-each-result-changes) shows that moment 1 does not work, every thread updates at moment 2.

### Background tasks and subagents

A [Claude Code](appendix-a-glossary.md#claude-code) [hook](appendix-a-glossary.md#ext-hook) whose input has [`agent_id`](https://code.claude.com/docs/en/hooks#common-input-fields) fired inside a [subagent](appendix-a-glossary.md#ext-subagent). It is never a [safe moment](appendix-a-glossary.md#safe-moment), because the main [agent](appendix-a-glossary.md#ext-agent) may be working too.

`PostToolBatch` input does not list background tasks, but it lists the calls in the batch. So kiki marks the [session](appendix-a-glossary.md#ext-session) as having background work when:

- a hook carries an `agent_id`;
- a batch contains an `Agent` call; or
- a batch contains a command with `run_in_background`.

Kiki also counts subagents, as [D-0034](https://github.com/skeswa/kiki/blob/main/journal/decisions/0034-count-subagents-and-assume-quiet-ones-ended.md) decided. `SubagentStart` adds one, and `SubagentStop` takes one away. While the count is above zero, no moment is safe. Two rules keep a lost hook from stopping updates for good:

- **A quiet subagent counts as gone.** If no hook has carried a subagent's `agent_id` for 30 minutes, and the main agent is at `Stop`, kiki drops it from the count. It records the soft event [`subagent_assumed_ended`](12-observability.md#attention-events), and the update goes ahead. A working subagent fires tool hooks, so it is not quiet that long. If kiki is wrong, the [swap](#moving) and the [proof](#proving-nothing-was-lost) still keep every edit. The subagent may then read code that changed under it.
- **A new or ended session clears the count.** `SessionStart`, after a resume, `/clear`, or a compaction, and `SessionEnd` set it to zero. No subagent outlives its session.

The mark goes away at the next [`Stop`](https://code.claude.com/docs/en/hooks#stop-input) that lists no background tasks and counts no subagent. A `Stop` with a running task keeps it, so the update waits. A `Stop` that leaves the list out counts as unknown. So does a task that you sent to the background by hand, which no batch lists. Whether `Stop` lists it, or lists kiki's own [waiting hook](13-architecture/harness-adapter.md#the-native-route), is not known.

Kiki counts each [subagent](appendix-a-glossary.md#ext-subagent) from its `SubagentStart` [hook](appendix-a-glossary.md#ext-hook) to its `SubagentStop`. A lost `SubagentStop` would leave the count stuck, and the thread would never update again. So once the main [agent](appendix-a-glossary.md#ext-agent) is at `Stop`, a subagent with no hook carrying its `agent_id` for 30 minutes counts as gone. Kiki records a soft event, "assumed subagent `<id>` ended", and the update goes ahead. The `Stop` hook checks this, and so do catch-up and the [watcher](13-architecture/op-log-watcher.md#the-watcher) before they decide an update. A subagent that really works fires tool hooks with its `agent_id`. If kiki is wrong, the [swap and the proof](#proving-nothing-was-lost) still lose no edit; the worst case is a subagent that reads old code. No subagent outlives its [session](appendix-a-glossary.md#ext-session), so `SessionStart` (a resume, `/clear`, or a compaction) and `SessionEnd` clear the count.

[Codex](appendix-a-glossary.md#codex) does not document such a list. At its `Stop`, kiki looks at [processes](appendix-a-glossary.md#ext-process) instead, with the rules in [Idle agents](#idle-agents).

A command started with `npm test &` is on no list. [Proving](#proving-nothing-was-lost) says what kiki can and cannot catch.

### `kk sync` inside a turn

An [agent](appendix-a-glossary.md#ext-agent) runs [`kk sync`](09-commands.md#kk-sync) when [jj](appendix-a-glossary.md#ext-jj) says its [workspace](appendix-a-glossary.md#workspace) is [stale](appendix-a-glossary.md#ext-stale-workspace), or when it wants a waiting update or [fold](#folds-and-updates) now. The agent asked, so its turn need not end. The command updates the files, prints the [note](appendix-a-glossary.md#note), and returns.

Kiki refuses with [code 4](09-commands.md#exit-codes) when the [session](appendix-a-glossary.md#ext-session) has background work, or when the [harness](appendix-a-glossary.md#harness) has started another [process](appendix-a-glossary.md#ext-process), apart from its tool servers. It cannot see a file edit that the harness makes inside its own process at the same instant. So the session-start text says to run `kk sync` alone. In a [Codex](appendix-a-glossary.md#codex) [sandbox](appendix-a-glossary.md#ext-sandbox), [every `kk` command](13-architecture/harness-adapter.md#finishing-work-in-the-sandbox) may lack permission to write kiki's files.

### When a prompt arrives during an update

Someone may send a [prompt](appendix-a-glossary.md#ext-prompt) to an idle [thread](appendix-a-glossary.md#thread) while kiki updates it. The [prompt hook](13-architecture/harness-adapter.md#claude-code) takes the same [thread lock](appendix-a-glossary.md#thread-lock):

1. **No file has been touched.** The [hook](appendix-a-glossary.md#ext-hook) waits up to 3 seconds for the update to finish. Then the update gives way: it is cancelled and tried later. One write to the [database](appendix-a-glossary.md#ext-sqlite) settles whether "give way" or "start moving" came first.
2. **Files are being moved.** The hook waits until the moving jj process ends. The prompt then goes in together with the [note](appendix-a-glossary.md#note). Kiki gives this hook a [timeout](appendix-a-glossary.md#ext-timeout) of 120 seconds.
3. **The move has still not ended shortly before that.** The hook refuses this one prompt: "kiki is moving files, send it again".

So a prompt does not enter a folder while its files move. If an earlier crash left a move half done, the hook finishes it first when the [idle rules](#idle-agents) hold. If they do not, the prompt goes in with a note that says to run `kk sync`. This is the only thing that a kiki hook ever refuses. It is untested, and part of [observation 3](15-build-sequencing.md#observations).

### Locks

An update holds the [thread lock](appendix-a-glossary.md#thread-lock) of the [thread](appendix-a-glossary.md#thread) it changes. It takes the [repo lock](appendix-a-glossary.md#repo-lock) only for the short run of [jj](appendix-a-glossary.md#ext-jj) commands, which run in that thread's [workspace](appendix-a-glossary.md#workspace), and first reads jj again. If the thread's [working revision](appendix-a-glossary.md#working-revision), base, or target changed since the save, kiki lets go and starts over. A thread lock stays held until the jj [process](appendix-a-glossary.md#ext-process) that kiki started has ended, even if [`kk`](appendix-a-glossary.md#kk) itself was killed. [Package layout](13-architecture/crates.md#locks) gives the order.

## Saving before moving

Kiki first takes the [locks](appendix-a-glossary.md#ext-lock) and [catches up](appendix-a-glossary.md#catch-up). Then it saves every edit that a move could hide. The save depends on whether [jj](appendix-a-glossary.md#ext-jj) can read the [workspace](appendix-a-glossary.md#workspace).

On a Mac disk, the save is also an [APFS clone](appendix-a-glossary.md#ext-apfs-clone) of the whole folder, ignored files included. The clone is made in one call and shares disk space with the folder until a file changes. Kiki never changes it, so it holds every byte as it was at the save. The copying below matters most on a disk that [cannot clone](#when-the-disk-cannot-clone).

**Fresh workspace.** jj takes a [snapshot](appendix-a-glossary.md#ext-snapshot), and kiki records the [commit](appendix-a-glossary.md#ext-commit)'s id. A snapshot that exits with 0 may still have left files out. So kiki reads jj's "Refused to snapshot" and "Untracked paths" output, and [copies those files](#files-that-jj-does-not-save).

**Stale workspace.** jj refuses to take a snapshot there. Kiki copies files itself, before any command that changes jj:

1. It finds the commit that the folder's files came from.
2. It copies each file that differs from that commit, including new files that are not ignored. It also lists each file that is missing.
3. It checks each copy's [hash](appendix-a-glossary.md#ext-hash) and writes the list to disk.

If kiki cannot tell which commit the files came from, it copies every file that is not ignored.

Copies go to a recovery folder under `~/.local/share/kiki/`, readable only by you. Kiki keeps a copy for as long as [trashed folders](03-threads.md#cleanup-and-trash) are kept, and at least until any `recovery` is settled.

If a save fails, nothing moves. A full disk is the likely cause. The update keeps waiting, with the reason shown.

### Files that jj does not save

An **unsaved file** is a file that is not ignored and that [jj](appendix-a-glossary.md#ext-jj) has not recorded. A new file above jj's [size limit](https://docs.jj-vcs.dev/latest/config/#maximum-size-for-new-files), 1 MiB by default, is the usual case. An unsaved file counts as [unfinished work](appendix-a-glossary.md#unfinished-work). Kiki copies it to the recovery folder before any move, and checks it afterwards. [Closing](03-threads.md#closing-a-thread), folding, and automatic [cleanup](appendix-a-glossary.md#cleanup) refuse while one exists.

Ignored files, such as `.env`, are not copied, with one exception. If the new base adds a file with the same name, kiki copies the ignored file first and checks it afterwards.

Both kinds were [measured](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/jj-untracked-results.txt) on jj 0.46.0, in the Move shape. `.env` and a 3 MiB `big.bin` kept their bytes through a move. They also kept them when the new base added files with those names: jj skipped the two updates and then showed the folder's versions as changes. The [note](#notes) names each skipped file, because that change can put the contents of `.env` into the next [commit](appendix-a-glossary.md#ext-commit). The Rewritten shape was not measured.

An editor's unsaved buffer is not on disk, so kiki cannot save it. Your editor should warn you that the file changed.

## Moving

Kiki never lets [jj](appendix-a-glossary.md#ext-jj) write in the live folder. It moves by swapping, as [D-0031](https://github.com/skeswa/kiki/blob/main/journal/decisions/0031-move-files-by-swapping-a-clone.md) decided. It is like a stage crew that builds the next scene behind the curtain and then swaps it in, piece by piece:

1. Kiki makes a second [APFS clone](appendix-a-glossary.md#ext-apfs-clone) of the [workspace](appendix-a-glossary.md#workspace), from the [save](#saving-before-moving).
2. jj moves the files in that clone, as described below.
3. Each file that jj changed trades places with the live one, in one step for each file (`renamex_np` with `RENAME_SWAP`). Then jj's record of the folder's files is swapped too.

Nothing is written over. If another program writes a file during the move, its bytes end up in the file that was swapped out, where the [proof](#proving-nothing-was-lost) finds them. A crash in step 3 is safe: before the first swap, kiki writes down what jj wrote at each path, and a second run skips the paths that already match.

The update's event records how long the clone took, in milliseconds, as `clone_ms`. The clone holds ignored folders, such as `target/`, too. [Copy-on-write](appendix-a-glossary.md#ext-copy-on-write) that suits jj better is on the [roadmap](16-roadmap.md#next).

The jj step depends on whether the workspace is fresh or [stale](appendix-a-glossary.md#ext-stale-workspace).

**Fresh workspace.** Kiki runs this in the clone:

```sh
jj rebase -s <first own revision> -d <new base>
```

[jj](appendix-a-glossary.md#ext-jj) takes one more [snapshot](appendix-a-glossary.md#ext-snapshot), moves the child's [revisions](appendix-a-glossary.md#ext-revision), and writes the files. Every revision above them moves too, so any [grandchildren](#stacks) become [stale](appendix-a-glossary.md#ext-stale-workspace).

**Stale workspace.** Kiki runs `jj workspace update-stale`, then looks at what jj did:

- If the folder had no unsaved edits, the files are now right.
- If it had some, jj put them in a second copy of the [working revision](appendix-a-glossary.md#working-revision) and checked out the clean one. Kiki stays on the clean one. It brings over each path the other copy changed, with `jj restore --from <copy>`. A renamed file is two paths. It removes the other copy only after the [proof](#proving-nothing-was-lost) passes.

Measured on jj 0.46.0: this kept every file 20 times out of 20, with edited, new, deleted, renamed, binary, ignored, and too-large files. Making the other copy the working revision did not: `jj edit` wrote over a too-large file whose name the new base had added ([results](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md)).

If jj shows more than one copy that could hold the edits, kiki does not choose. The [thread](appendix-a-glossary.md#thread) goes to [recovery](appendix-a-glossary.md#recovery).

### When the disk cannot clone

Some disks cannot make an [APFS clone](appendix-a-glossary.md#ext-apfs-clone), such as an [exFAT](appendix-a-glossary.md#ext-exfat) drive or a network drive. There kiki moves in place: [jj](appendix-a-glossary.md#ext-jj) writes the live folder. The save then copies only what jj does not save in a fresh [workspace](appendix-a-glossary.md#workspace), and every file in a [stale](appendix-a-glossary.md#ext-stale-workspace) one. Before kiki brings a stale folder's edits back, it looks for edits made after the save, so that it does not write an older version over a newer one.

This is less safe. A write during the move can be lost, as [the gap that remains](#the-gap-that-remains) says. So kiki makes it loud:

- The first time an update moves files in place for a repo, kiki records the loud event [`updates_in_place`](12-observability.md#attention-events).
- [`kk repo ls`](09-commands.md#kk-repo) marks that repo, in text and in `--json`.

Kiki does not refuse to update on such a disk.

## Proving nothing was lost

Before kiki calls an update done, it checks every file it saved, [unsaved files](#files-that-jj-does-not-save) included. Deleted files, links, and the "may be run as a program" setting count too. Each saved version must meet one of these:

1. **Same.** The file on disk has the same bytes, or is still deleted.
2. **Merged.** The base also changed this file, and [jj](appendix-a-glossary.md#ext-jj) combined both without a [conflict](appendix-a-glossary.md#ext-conflict). The file on disk equals the one in the new [working revision](appendix-a-glossary.md#working-revision). jj records that [revision](appendix-a-glossary.md#ext-revision) as a rewrite of the saved one, and the saved version is still readable by its recorded [commit](appendix-a-glossary.md#ext-commit) id.
3. **In conflict.** jj recorded a conflict in this file, and one side is the saved version.

The saved version means the newest one that kiki or jj recorded before files moved. jj takes its own [snapshot](appendix-a-glossary.md#ext-snapshot) as a move begins, so that one wins if it is newer.

If any file fails, the [thread](appendix-a-glossary.md#thread) gets the condition `recovery`. The [agent](appendix-a-glossary.md#ext-agent) is told to wait, you get a notification, and the copies stay. [`kk repair`](09-commands.md#kk-repair) offers two choices: pick one of the copies that jj holds, or restore the saved files as a new revision. Kiki never picks for you. A repair is itself [a journaled step](03-threads.md#repair) that saves first, and the copy you do not pick is kept. An agent may make only a choice that [discards nothing](04-authority.md#what-an-agent-may-do).

Sometimes the alarm is false. Suppose a program changed a saved file right after the move. Kiki cannot tell a newer edit from a lost one, so it stops and keeps both.

### The gap that remains

This gap is open only when kiki [moves in place](#when-the-disk-cannot-clone). The swap closes it, because jj never writes the live folder.

In place, [jj](appendix-a-glossary.md#ext-jj) reads a folder and then writes it. Suppose another program writes a file in the tiny time between, and the new base changes that same file. jj can then overwrite bytes that nobody recorded, and no later check can see it.

This is why kiki waits for moments with no known running work. These can still reach the gap:

| Who writes                                                                                             | When                                                                                                                                                                                         |
| ------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| You, from an editor or another terminal                                                                | Any moment. The quiet period makes it unlikely at 3 and 4, not impossible                                                                                                                    |
| The [harness](appendix-a-glossary.md#harness), in its own process                                      | During `kk sync`, if the [agent](appendix-a-glossary.md#ext-agent) edits a file in the same batch                                                                                            |
| Background work that kiki does not know of, such as `npm test -- --update-snapshots &`                 | Any moment                                                                                                                                                                                   |
| Your own [hook](appendix-a-glossary.md#ext-hook) at `PostToolBatch` or `Stop`, for example a formatter | Moments 1 and 2. [Claude Code](appendix-a-glossary.md#claude-code) [runs matching hooks in parallel](https://code.claude.com/docs/en/hooks#hook-handler-fields) (documented, not yet tested) |

What happens depends on the instant. A write before jj's [snapshot](appendix-a-glossary.md#ext-snapshot) is saved. A write after the move is kept, and may raise the false alarm above. A write in between may be lost, if the base changed the same file. With the swap, a write in between ends up in the swapped-out file instead, and the proof finds it.

[Observation 5](15-build-sequencing.md#observations) covers all of these and decides whether moment 1 stays. Until it passes, do not rely on the promise against them on a disk that moves in place.

## Conflicts

[jj](appendix-a-glossary.md#ext-jj) stores [conflicts](appendix-a-glossary.md#ext-conflict) inside [revisions](appendix-a-glossary.md#ext-revision), so an update with conflicts still completes. The [thread](appendix-a-glossary.md#thread) becomes [conflicted](appendix-a-glossary.md#conflicted), its files show jj's [conflict markers](https://docs.jj-vcs.dev/latest/conflicts/), and you get a notification.

The child's [agent](appendix-a-glossary.md#ext-agent) has to fix them, because it knows its own change. Editing the files is not enough: that changes `@`, and the conflict stays in the revision below. So the note names each conflicted revision and the two steps. Fix the files, then run:

```sh
jj squash --into <revision>
```

[`kk done`](09-commands.md#kk-done) refuses with [code 4](09-commands.md#exit-codes) while a conflicted revision is left beneath `@`, and prints that command. It also refuses in a [stale](appendix-a-glossary.md#ext-stale-workspace) workspace, and while the thread is [diverged](appendix-a-glossary.md#diverged) or in [recovery](appendix-a-glossary.md#recovery).

After a batch, the agent learns of the conflict at once. Otherwise:

| Thread                                          | At the end of a turn                                                    | Idle                                                |
| ----------------------------------------------- | ----------------------------------------------------------------------- | --------------------------------------------------- |
| [Autonomous](appendix-a-glossary.md#autonomous) | Kiki continues the turn with the note                                   | Kiki [wakes](appendix-a-glossary.md#wake) the agent |
| [Guarded](appendix-a-glossary.md#guarded)       | The note waits for the next [prompt](appendix-a-glossary.md#ext-prompt) | The note waits for the next prompt                  |

Kiki continues or wakes an agent at most once for each base revision. If the agent stops again with the conflict still there, the thread stays `conflicted` and only you are told.

A revision with conflicts is not finished. The thread's [finished tip](appendix-a-glossary.md#finished-tip) stays below it, so its children receive nothing from it.

## Notes

A [note](appendix-a-glossary.md#note) is a short text that tells an [agent](appendix-a-glossary.md#ext-agent) what changed. It has an id, and reading it twice does no harm.

```text
[kiki note 3f9a] The base of this thread moved from auth a1c4 to auth 77de.
These files changed on disk: src/session.ts, src/token.ts.
Copies of them read earlier are out of date.
Conflicts: none.
```

The text states facts instead of giving orders. [Claude Code](appendix-a-glossary.md#claude-code)'s documentation says that the [model](appendix-a-glossary.md#ext-model) may distrust text phrased as [outside commands](https://code.claude.com/docs/en/hooks#add-context-for-claude). A note also names each [file that jj skipped](#files-that-jj-does-not-save). It lists at most 20 changed files and then a count, so it stays under both [harnesses](appendix-a-glossary.md#harness)' size limits. An update that changed no file and left no [conflict](appendix-a-glossary.md#ext-conflict) needs no note.

Kiki stores the note in the same [transaction](appendix-a-glossary.md#ext-transaction) that records the update. Then it gives it:

| Update happened                        | Note is given                                                                  |
| -------------------------------------- | ------------------------------------------------------------------------------ |
| After a batch                          | At once, in that [hook](appendix-a-glossary.md#ext-hook)'s `additionalContext` |
| By [`kk sync`](09-commands.md#kk-sync) | At once, as the command's output                                               |
| At `Stop`, or while idle               | With the next [prompt](appendix-a-glossary.md#ext-prompt)                      |
| No harness was running                 | At [session](appendix-a-glossary.md#ext-session) start                         |

A note that waits goes out with the first hook that can carry text, whichever comes first. At `Stop`, adding text would [continue the turn](https://code.claude.com/docs/en/hooks#stop-decision-control). So kiki does it only in two cases (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)):

- **A conflict**, as [Conflicts](#conflicts) says.
- **A lost note.** The note was waiting before this `Stop` and never reached the agent: no hook took it, or a [hook](appendix-a-glossary.md#ext-hook) took it and [crashed](#when-something-crashes) before printing it. [Observation 3](15-build-sequencing.md#results-so-far) showed that without this, the agent ends its turn with an old answer.

A note made by an update at this same `Stop` is not lost. It waits for the next [prompt](appendix-a-glossary.md#ext-prompt).

Kiki continues a turn for a lost note at most once for each `Stop`, as [D-0033](https://github.com/skeswa/kiki/blob/main/journal/decisions/0033-give-lost-notes-at-stop.md) decided. The `Stop` input's [`stop_hook_active`](https://code.claude.com/docs/en/hooks#stop-input) field says that the turn was already continued. Kiki reads the same field from [Codex](appendix-a-glossary.md#codex). At such a `Stop`, kiki gives no lost note. If kiki already continued the turn for a note and it still shows as not seen, kiki stops trying. It marks the note undelivered and raises the loud event [`delivery_failed`](12-observability.md#attention-events). Any other lost note waits for the next prompt. Like two people who each wait for the other to hang up, two hooks could otherwise pass the turn back and forth forever.

Kiki counts a note as seen when a later hook from the same session shows that the agent went on. Until then it repeats the note at each chance, up to [`[deliver] attempts = 3`](11-configuration.md#notes-and-wakes) times. After that you get a notification, and [`kk status`](09-commands.md#kk-status) still shows the note. A new session, such as one after `/clear`, gets an unseen note again.

Between a crash and the next note, an agent may take a step among files it was not told about. [D-0022](https://github.com/skeswa/kiki/blob/main/journal/decisions/0022-deliver-repeatable-notes.md) accepts this. No edit is lost, and Claude Code may refuse an edit to a file that changed since it was read. [Observation 4](15-build-sequencing.md#observations) tests that.

### Edits that undo an update

An [agent](appendix-a-glossary.md#ext-agent) that has not read the note yet may write a file back the way it was. Measured on [Claude Code](appendix-a-glossary.md#claude-code): an agent that rewrote a whole file by [shell](appendix-a-glossary.md#ext-shell) command, with no note, dropped the base's new line 20 times out of 20 ([observation 4](15-build-sequencing.md#results-so-far)). It kept its own new line. An editor that saves an old copy of a file does the same. The base's change is still in the parent's [revision](appendix-a-glossary.md#ext-revision). But when the child's work [lands](appendix-a-glossary.md#land), it would quietly undo it.

So [`kk done`](09-commands.md#kk-done) checks, line by line, as [D-0032](https://github.com/skeswa/kiki/blob/main/journal/decisions/0032-catch-edits-that-undo-a-base-update.md) decided. For each file that the thread's last [base update](appendix-a-glossary.md#base-update) changed, kiki takes the lines that the update added. It flags the file when all three of these hold:

1. one of those added lines is missing from `@`;
2. the agent's own work did not change that part of the file; and
3. the lines that the update removed there are back.

Rule 2 keeps an honest edit of the same lines from being flagged. Comparing whole files is not enough: in the probe the file also held the agent's own line, so it matched neither base.

Example: the update turned `one` into `two`. An `@` that says `one` again undoes it. An `@` that says `three` does not, because the agent changed that place itself.

Some limits:

- A part where the update only removed lines is never flagged, since it added no line that could go missing.
- A file that is missing counts as an empty file.
- A file whose versions differ by more than 2,000 lines is not checked, so the check stays quick.

The first `kk done` leaves a note that names the files, and refuses once with [code 4](09-commands.md#exit-codes) and the reason `undoes_update`. The agent may mean it, so a second `kk done` goes ahead. It records the soft event [`base_change_undone`](12-observability.md#attention-events), which stays in the [attention list](appendix-a-glossary.md#attention-list) while the thread is open. So it leaves when the work lands. You may also dismiss it, but how is not designed yet.

### When the end of a turn has two reasons

At `Stop`, an [agent](appendix-a-glossary.md#ext-agent) may also be asked to [finish its work](03-threads.md#finishing-work). A helper is always asked. Kiki asks first and leaves the update waiting. The agent's answer ends with another `Stop`, and the update happens there. If none comes within `[done] ask_timeout` (10 minutes), the thread shows [unfinished](appendix-a-glossary.md#unfinished), and the update waits for the next safe moment.

## Trunk

[Trunk](appendix-a-glossary.md#ext-trunk) is a parent too. It finishes [revisions](appendix-a-glossary.md#ext-revision) when you fetch, for example with `jj git fetch`. Kiki does not fetch for you.

A trunk update reaches a [root thread](appendix-a-glossary.md#root-thread) at moments 2 to 5, so never between two steps of a turn. Trunk changes often touch files unrelated to the work, and a busy [agent](appendix-a-glossary.md#ext-agent) should not be disturbed for them. Set [`[update] trunk = "boundary"`](11-configuration.md#finishing-and-updating) to allow moment 1.

A [pinned thread](appendix-a-glossary.md#pinned-thread) gets no trunk updates. Its children still follow it.

Only the root thread follows trunk directly. The [threads](appendix-a-glossary.md#thread) above it are rewritten when it moves, and take the new files by the ordinary rules.

## Idle agents

An idle [agent](appendix-a-glossary.md#ext-agent)'s [thread](appendix-a-glossary.md#thread) is updated at once, and the agent is not [woken](appendix-a-glossary.md#wake). It reads the [note](appendix-a-glossary.md#note) with its next [prompt](appendix-a-glossary.md#ext-prompt). Kiki wakes an agent only when the update left [conflicts](#conflicts), and only an [autonomous](appendix-a-glossary.md#autonomous) one.

A command or hook that notices the update does not do it for another thread. The [watcher](13-architecture/op-log-watcher.md#the-watcher) does.

A thread is idle when all of these hold:

- The [session](appendix-a-glossary.md#ext-session)'s last [hook](appendix-a-glossary.md#ext-hook) was `Stop`, or `SessionStart` with no prompt since. A `SessionStart` that follows a compaction does not count, because it can come in the middle of a turn.
- Kiki's own record says that no turn is running. `Stop` as the last hook is not enough: a turn that kiki continued or woke starts again without a new prompt. So kiki records `working` before it continues or wakes an agent.
- No background task or [subagent](appendix-a-glossary.md#ext-subagent) is known, and none is unknown. For Codex, which gives no list, the next rule stands in.
- No process below the harness has appeared since the session's first prompt, apart from kiki's own. Tool servers that were already there do not count.
- No file in the [workspace](appendix-a-glossary.md#workspace) changed during [`[update] quiet_period`](11-configuration.md#finishing-and-updating), which is 2 seconds.

Another program's `Stop` hook may continue a turn without kiki knowing. The quiet period is the guard there. It is a weak one, because a model can think for longer than 2 seconds. [Observation 5](15-build-sequencing.md#observations) includes this case. So once kiki sees a continued turn (`stop_hook_active`) that it did not ask for, it stops using moment 3 for that session. The first such turn can still slip through.

These look idle but are not, so kiki waits:

- **A permission prompt is open.** A [tool call](appendix-a-glossary.md#ext-tool-call) is waiting, and its edit would land on changed files. The last hook was not `Stop`.
- **You pressed Esc.** [Claude Code](appendix-a-glossary.md#claude-code) does not run `Stop` after an interrupt (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)). The thread shows `working` until its next turn ends.
- **An error in the [model](appendix-a-glossary.md#ext-model) service ended the turn.** That is a different event, [`StopFailure`](https://code.claude.com/docs/en/hooks#stopfailure).

If the harness has ended, [moment 4](#safe-moments) applies.

## Stacks

A stack is a chain of [threads](appendix-a-glossary.md#thread): [trunk](appendix-a-glossary.md#ext-trunk), then `auth`, then `login-ui`, then `login-tests`.

```mermaid
sequenceDiagram
    participant A as auth
    participant B as login-ui
    participant C as login-tests
    A->>A: kk done (a2)
    Note over B: behind
    B->>B: safe moment: move onto a2
    Note over C: jj rebuilt its commits, so it is stale
    C->>C: safe moment: save, update, prove
    Note over A,C: all in sync
```

When `auth` finishes `a2`, only `login-ui` is behind. `login-tests` is [stale](appendix-a-glossary.md#ext-stale-workspace) only after `login-ui` moves. Each thread updates at its own [safe moment](appendix-a-glossary.md#safe-moment), and the thread nearest trunk goes first.

While it is stale, the [agent](appendix-a-glossary.md#ext-agent) in `login-tests` can read and edit files. Its [jj](appendix-a-glossary.md#ext-jj) commands fail until [`kk sync`](09-commands.md#kk-sync) or the next safe moment. Kiki's [hooks](appendix-a-glossary.md#ext-hook) cannot take a [snapshot](appendix-a-glossary.md#ext-snapshot) there either, so its newest edits exist only on disk. That is why the save for a stale [workspace](appendix-a-glossary.md#workspace) copies files.

### A conflict in the middle

Suppose moving `login-ui` leaves a [conflict](appendix-a-glossary.md#ext-conflict). [jj](appendix-a-glossary.md#ext-jj) rebuilds the [commits](appendix-a-glossary.md#ext-commit) of `login-tests` on top of it anyway. Kiki leaves the files of `login-tests` as they are:

- It shows as `behind`, waiting for `login-ui`.
- Its [agent](appendix-a-glossary.md#ext-agent) is not asked to fix the conflict, or to finish work while it cannot commit.
- [`kk sync`](09-commands.md#kk-sync) there says what it is waiting for and exits with code 4.

When `login-ui` fixes the conflict, jj rebuilds `login-tests` again, and it updates once. This cost is real: a conflict low in a stack stops commits above it until somebody fixes it.

### Folds and updates

A fold changes the parent's files, so it follows the same rules. It happens at the parent's next [safe moment](appendix-a-glossary.md#safe-moment), or when the parent's [agent](appendix-a-glossary.md#ext-agent) runs [`kk sync`](09-commands.md#kk-sync). [`kk close <helper>`](09-commands.md#kk-close) from that agent returns as soon as the [helper](appendix-a-glossary.md#helper) is `proposed`, and a note tells the agent when the fold is done. That agent may wait for `ready` with [`kk wait`](09-commands.md#kk-wait), and then run `kk sync` to fold. It may not wait for the fold itself, which needs its own safe moment. If the helper is [behind](appendix-a-glossary.md#behind), its base update runs and ends before the fold opens. [Folding](07-publishing.md#folding-into-a-parent) uses the same save and proof.

A fold takes two [thread locks](appendix-a-glossary.md#thread-lock), the parent's and the folding thread's. The parent's other children get ordinary updates later.

What if a [thread](appendix-a-glossary.md#thread) folds while its own child updates? Say `auth-tests` folds into `auth`, and `auth-fixtures` sits on `auth-tests`. The two run jj only under the [repo lock](appendix-a-glossary.md#repo-lock), so one goes first, and the other reads jj again before it acts. Neither order puts `auth-fixtures` at risk. The fold moves `auth`'s [working revision](appendix-a-glossary.md#working-revision) on top of the tip of `auth-tests`. `auth-fixtures` already sits on that [commit](appendix-a-glossary.md#ext-commit), so only its recorded base changes.

`kk close --keep` moves the closing thread's children by ordinary updates, each at its own safe moment and under its own lock. The thread stays `closing` until all have moved. [Closing](03-threads.md#closing-a-thread) first tries the move on copies, and refuses if one would conflict.

## When something crashes

Each step is written to the [operations journal](appendix-a-glossary.md#operations-journal) before it runs. [Catch-up](appendix-a-glossary.md#catch-up) in the next command or [hook](appendix-a-glossary.md#ext-hook), even one that only reads, looks at what happened. Looking is safe at any time. Any step that writes files waits for the next [safe moment](appendix-a-glossary.md#safe-moment), because the [agent](appendix-a-glossary.md#ext-agent) may have gone on.

| Crash after                                                                                             | What catch-up finds                                                                                                              | What it does                                                                      |
| ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| Locks taken                                                                                             | Nothing changed                                                                                                                  | Starts over                                                                       |
| Save                                                                                                    | Copies or a [snapshot](appendix-a-glossary.md#ext-snapshot), and no move                                                         | Starts over. It saves again, because edits may be newer, and keeps the first save |
| [jj](appendix-a-glossary.md#ext-jj) changed [commits](appendix-a-glossary.md#ext-commit), not all files | A [stale](appendix-a-glossary.md#ext-stale-workspace) [workspace](appendix-a-glossary.md#workspace), perhaps with some new files | Saves the folder as it is, then continues in the Rewritten shape                  |
| Move complete                                                                                           | New commits and new files                                                                                                        | Runs the proof against the recorded save                                          |
| Some files swapped                                                                                      | Some live files match what jj wrote in the clone                                                                                 | Swaps the rest, and skips those that already match                                |
| Edits brought over                                                                                      | The clean [working revision](appendix-a-glossary.md#working-revision) holds them, and the other copy is still there              | Runs the proof, then removes the other copy                                       |
| Proof                                                                                                   | Nothing recorded yet                                                                                                             | Runs the proof again                                                              |
| Result recorded                                                                                         | A note that was not given                                                                                                        | Gives it at the next chance                                                       |
| Note given                                                                                              | A note that was not seen                                                                                                         | Repeats it. Repeating is harmless                                                 |

If an edit was made after the crash, the proof uses the newest save. An edit that a proof cannot explain means `recovery`.

A hook that fails, or runs out of time, [lets the agent continue](13-architecture/harness-adapter.md#hooks-never-block). If you run jj by hand in the middle of an update, jj records both operations, and kiki [reads the merged result](13-architecture/op-log-watcher.md#several-operation-heads). A result that kiki did not expect means `recovery` or `diverged`. Kiki [never guesses](02-invariants.md#kiki-never-guesses).

## Worked examples

### A clean move

`login-ui` has an unsaved edit in `src/login.tsx`. `auth` runs [`kk done -m "Add token refresh"`](09-commands.md#kk-done), which changes `src/session.ts`. At the next batch in `login-ui`, [jj](appendix-a-glossary.md#ext-jj) takes a [snapshot](appendix-a-glossary.md#ext-snapshot), kiki [rebases](appendix-a-glossary.md#ext-rebase), and the proof finds `src/login.tsx` unchanged. The [agent](appendix-a-glossary.md#ext-agent) reads the note before its next step.

### Both sides edit one file

`login-ui` changed line 10 of `src/session.ts`, and `auth` changed line 80. [jj](appendix-a-glossary.md#ext-jj) merges them. The bytes on disk match neither version, so the proof uses rule 2. Had both changed line 10, jj would record a [conflict](appendix-a-glossary.md#ext-conflict). Rule 3 would then find the child's line inside it, and the [agent](appendix-a-glossary.md#ext-agent) would fix it.

### A stale workspace with unsaved edits

`login-tests` is [stale](appendix-a-glossary.md#ext-stale-workspace). Its [agent](appendix-a-glossary.md#ext-agent) has edited `test/login.test.ts`, added `test/helpers.ts`, and deleted `test/old.test.ts`. At `Stop`, kiki copies the first two and lists the third as missing. `update-stale` then puts the old files back, because the edits went to a second copy. Kiki brings those three paths over from that copy. The proof finds two files with the same bytes and one file still missing. Only now does kiki remove the other copy.

### `kk sync` in the middle of a turn

The [agent](appendix-a-glossary.md#ext-agent) in `login-tests` runs `jj log`, and [jj](appendix-a-glossary.md#ext-jj) answers that the [workspace](appendix-a-glossary.md#workspace) is [stale](appendix-a-glossary.md#ext-stale-workspace). It runs [`kk sync`](09-commands.md#kk-sync), alone. Kiki updates and prints the note. When the agent runs `npm test &` and then `kk sync`, kiki sees the other [process](appendix-a-glossary.md#ext-process) and exits with code 4. The update comes when the turn ends and the tests are done.

### A prompt beats an update

`login-ui` is idle, and an update is still saving. You type a prompt. Its hook waits 3 seconds, the update gives way, and your prompt goes in. The update waits for the end of that turn. Had files been moving, the prompt would have waited for them.

### A subagent's batch

Claude starts a [subagent](appendix-a-glossary.md#ext-subagent) to search the code. The subagent's batches carry an `agent_id`, so kiki changes nothing. The [session](appendix-a-glossary.md#ext-session) is now marked, so the main [agent](appendix-a-glossary.md#ext-agent)'s batches are passed over too. The update happens at `Stop`, when no task is listed.

### Your formatter hook

Your own `PostToolBatch` [hook](appendix-a-glossary.md#ext-hook) runs `prettier --write src/login.tsx` during an update. If it wrote before [jj](appendix-a-glossary.md#ext-jj)'s [snapshot](appendix-a-glossary.md#ext-snapshot), the formatted file was saved. If it wrote after the move, the proof may see other bytes and stop with `recovery`. In between, the swap puts the formatted file in the swapped-out copy, and the proof stops with `recovery` and keeps it. Only on a disk that [moves in place](#when-the-disk-cannot-clone), if the base also changed `src/login.tsx`, may the formatting be [lost unseen](#the-gap-that-remains).

## What is not proven yet

Measured on [jj](appendix-a-glossary.md#ext-jj) 0.46.0: when [workspaces](appendix-a-glossary.md#workspace) go [stale](appendix-a-glossary.md#ext-stale-workspace), that `update-stale` hides edits, recovery of every edit 20 times out of 20, and that a move keeps files that jj does not save. **An in-place move can lose a write**: when the base changed a file that another program was writing, 56 of 60 runs lost lines. The swap lost none in the same runs, and the [owner](appendix-a-glossary.md#owner) chose it in [D-0031](https://github.com/skeswa/kiki/blob/main/journal/decisions/0031-move-files-by-swapping-a-clone.md). The swap was tested only on clean moves, in one small repository ([probe](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md)). [Observations](15-build-sequencing.md#observations) has the pass marks.

| Claim                                                                                                        | [Observation](15-build-sequencing.md#observations) | 2026-11-30                                                                                                                                                                                                                              |
| ------------------------------------------------------------------------------------------------------------ | -------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `PostToolBatch` fires once, after all parallel tools, and lists `run_in_background`                          | 1                                                  | Passed                                                                                                                                                                                                                                  |
| An [agent](appendix-a-glossary.md#ext-agent) rereads, or correctly uses, a file that changed                 | 2                                                  | Passed on [Claude Code](appendix-a-glossary.md#claude-code)                                                                                                                                                                             |
| A hook killed after an update loses nothing, and the note comes again                                        | 3                                                  | Passed, if an ungiven note is given at `Stop`                                                                                                                                                                                           |
| No [prompt](appendix-a-glossary.md#ext-prompt) enters a half-moved folder                                    | 3                                                  | Not tested                                                                                                                                                                                                                              |
| An edit to a file that kiki changed is refused, or both changes survive                                      | 4                                                  | Passed for edit tools. A [shell](appendix-a-glossary.md#ext-shell) command that rewrites the whole file undid the base's change 20 of 20 times with no note, and 0 of 10 with it. [`kk done` checks for it](#edits-that-undo-an-update) |
| Background commands the agent starts are noticed                                                             | 5                                                  | Passed                                                                                                                                                                                                                                  |
| Writes by your editor, your [hooks](appendix-a-glossary.md#ext-hook), or `kk sync`'s own batch lose no bytes | 5                                                  | **Failed** for an in-place move. The swap lost nothing in 60 runs                                                                                                                                                                       |
| A turn that another `Stop` hook continues is not taken for idle                                              | 5                                                  | Not tested                                                                                                                                                                                                                              |
| [Subagent](appendix-a-glossary.md#ext-subagent) batches can be told apart                                    | 6                                                  | Passed                                                                                                                                                                                                                                  |
| You prefer this to [rebasing](appendix-a-glossary.md#ext-rebase) by hand                                     | 7                                                  | Not tested                                                                                                                                                                                                                              |
| A reviewed [Codex](appendix-a-glossary.md#codex) agent can finish work                                       | 8                                                  | Passed, one run of ten                                                                                                                                                                                                                  |
| An idle agent can be [woken](appendix-a-glossary.md#wake) for conflicts, and never looks idle once woken     | 9                                                  | Not tested                                                                                                                                                                                                                              |
| A stale workspace gives back every edit                                                                      | 10                                                 | Passed, with the step above                                                                                                                                                                                                             |
| Every `kk` command works inside Codex's [sandbox](appendix-a-glossary.md#ext-sandbox)                        | 8                                                  | Not tested                                                                                                                                                                                                                              |

A failure of 4 for edit tools stops the design. The shell-rewrite case is covered by [the check at `kk done`](#edits-that-undo-an-update). If 1, 5, or 6 fails, every [thread](appendix-a-glossary.md#thread) updates at `Stop`.
