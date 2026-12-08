# Threads

A [thread](appendix-a-glossary.md#thread) is a named line of work. It has a [workspace](appendix-a-glossary.md#workspace) (its own folder of files), a [terminal group](appendix-a-glossary.md#terminal-group), an [agent](appendix-a-glossary.md#ext-agent) conversation, and a chain of [revisions](appendix-a-glossary.md#ext-revision).

This chapter says what a thread is and how it begins and ends. [Cascade](05-cascade.md) says how updates reach it. [Arriving](07-publishing.md) says how its finished work moves on. Nothing here is built yet.

## Identity

Each [thread](appendix-a-glossary.md#thread) has a `thread_id`, a [UUID](appendix-a-glossary.md#ext-uuid) that kiki makes once and never reuses. These parts may change while the thread stays the same:

- its name and its folder path;
- its [bookmark](appendix-a-glossary.md#bookmark);
- its [Rex session](appendix-a-glossary.md#rex-session);
- its [harness](appendix-a-glossary.md#harness) session, the saved [agent](appendix-a-glossary.md#ext-agent) conversation; and
- its [account](appendix-a-glossary.md#account), the login that its harness runs under (see [Accounts](13-architecture/harness-adapter.md#accounts)).

Kiki finds these parts through the thread's row in its [database](13-architecture/schema.md#threads). It never works out a thread from a name it sees elsewhere. For example, you rename the bookmark `api` to `api-v2` in [jj](appendix-a-glossary.md#ext-jj). The thread is still `api`, with the same id, and [`kk status`](09-commands.md#kk-status) reports the bookmark.

A name is unique among the threads of one repo that are not `closed` or `failed`. The row also records `created_by`: the [owner](appendix-a-glossary.md#owner), or the thread whose agent made this one.

## Revisions

A [revision](appendix-a-glossary.md#ext-revision) is one saved change in [jj](appendix-a-glossary.md#ext-jj). Here is the chain of a [thread](appendix-a-glossary.md#thread) on [trunk](appendix-a-glossary.md#ext-trunk), newest first:

```text
@   r5  (no description)   retry.rs        the working revision
○   r4  "Test retries"     retry_test.rs   finished, but above r3
○   r3  (no description)   limits.rs       not finished
○   r2  "Add retries"      client.rs       finished: the finished tip
○   r1  "Add a client"     client.rs       finished
◆   b0  a trunk commit                     the base
```

Children are offered `r2`. The work in `r3`, `r4`, and `r5` is [unfinished work](appendix-a-glossary.md#unfinished-work).

### The working revision

The [working revision](appendix-a-glossary.md#working-revision) is the one [jj](appendix-a-glossary.md#ext-jj) calls `@`. It holds whatever the files contain now, so it may be half done. Kiki never offers it to a child. Why: a child on a [parent](appendix-a-glossary.md#parent-thread)'s `@` went stale each time the parent's files were saved (measured on jj 0.46.0; see [D-0021](https://github.com/skeswa/kiki/blob/main/journal/decisions/0021-follow-finished-revisions.md)).

### Finished revisions

A [finished revision](appendix-a-glossary.md#finished-revision) meets all five of these:

- it is on the [owned chain](appendix-a-glossary.md#owned-chain);
- it is below `@`;
- it has a description;
- it is not empty; and
- it has no [conflicts](appendix-a-glossary.md#ext-conflict).

The **[finished tip](appendix-a-glossary.md#finished-tip)** is the newest finished revision with no unfinished one beneath it. If there is none, it is the [base](appendix-a-glossary.md#base). An empty [revision](appendix-a-glossary.md#ext-revision) has nothing to finish, so it is skipped and blocks nothing.

[Unfinished work](appendix-a-glossary.md#unfinished-work) is anything with content above the finished tip. It includes **unsaved files**: files that [jj](appendix-a-glossary.md#ext-jj) neither saved nor was told to ignore. jj skips a new file above its size limit, 1 MiB by default, and still exits 0 ([measured](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/jj-untracked-results.txt) on jj 0.46.0). So kiki reads jj's warnings after each [snapshot](appendix-a-glossary.md#ext-snapshot). [`kk status`](09-commands.md#kk-status) names each unsaved file.

A conflict counts where it first appears. Suppose `r3` has a conflict. Editing the files in `@` fixes them there, but `r3` still has the conflict. The fix must go into `r3`: run `jj squash --into r3`.

**A tip that seems to go backward.** An [agent](appendix-a-glossary.md#ext-agent) may run `jj edit r1` to fix something old. Now `@` is `r1`, and `r2` is above it. Kiki remembers `r2`. While `r2` is still visible in jj and not below `@`:

- children stay where they are;
- [`kk close`](09-commands.md#kk-close) refuses, and [cleanup](appendix-a-glossary.md#cleanup) does not start; and
- `kk status` says that `r2` is above `@`.

Kiki does not treat the [thread](appendix-a-glossary.md#thread) as empty. It uses a lower tip only when `r2` was really abandoned.

### The owned chain

The [owned chain](appendix-a-glossary.md#owned-chain) runs from just above the [base](appendix-a-glossary.md#base) up to `@`. Each [revision](appendix-a-glossary.md#ext-revision) in it has one [parent](appendix-a-glossary.md#parent-thread). To find it, kiki walks down from `@` until it reaches the parent thread's chain, or [trunk](appendix-a-glossary.md#ext-trunk).

Three things make the [thread](appendix-a-glossary.md#thread) [`diverged`](appendix-a-glossary.md#diverged): a [merge](appendix-a-glossary.md#ext-merge), a second root, or a revision that belongs to some other thread. So does landing on a parent's revision that was never finished there. Kiki then stops updating the thread and shows why. It does not pick a side. See [Repair](#repair).

When [jj](appendix-a-glossary.md#ext-jj) rewrites a revision, kiki follows the rewrite by the revision's change id. If that id now has two visible copies, kiki cannot tell which one counts, so the thread is `diverged`. One case is different: the second copy that an update leaves behind, which [Cascade](05-cascade.md#moving) handles.

### The bookmark

Each [thread](appendix-a-glossary.md#thread) starts with one [bookmark](appendix-a-glossary.md#bookmark), a named pointer in [jj](appendix-a-glossary.md#ext-jj). Kiki moves its own bookmark forward to the [finished tip](appendix-a-glossary.md#finished-tip). When jj rewrites a [revision](appendix-a-glossary.md#ext-revision), it carries the bookmark along, and kiki accepts that.

If somebody else moved, renamed, or deleted the bookmark, kiki leaves it alone and says so. The thread goes on working. A bookmark is never the thread's identity.

## Parents and bases

Every [thread](appendix-a-glossary.md#thread) sits on a [base](appendix-a-glossary.md#base):

| Kind of thread                                    | Its base                                                                                                        |
| ------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| [Root thread](appendix-a-glossary.md#root-thread) | A [trunk](appendix-a-glossary.md#ext-trunk) [commit](appendix-a-glossary.md#ext-commit)                         |
| Child                                             | Its [parent thread](appendix-a-glossary.md#parent-thread)'s [finished tip](appendix-a-glossary.md#finished-tip) |

Trunk is the repo's main line, as [jj](appendix-a-glossary.md#ext-jj)'s `trunk()` finds it. `synced_base` records the exact commit that the thread last sat on. Parents form a tree, so a loop cannot happen.

There are two usual kinds of child. Both are ordinary threads, and `created_by` tells them apart.

- A **[stacked child](appendix-a-glossary.md#stacked-child)** is mostly made by the [owner](appendix-a-glossary.md#owner). It usually [lands](appendix-a-glossary.md#land) by itself.
- A **[helper](appendix-a-glossary.md#helper)** is made by an [agent](appendix-a-glossary.md#ext-agent). It [folds](appendix-a-glossary.md#fold) into its parent when it is closed.

A [pinned thread](appendix-a-glossary.md#pinned-thread) (`--pin`) does not receive trunk updates.

A child moves only when its base has new finished work, or when jj rewrote what lies beneath it. [Cascade](05-cascade.md#what-starts-an-update) owns those updates.

## Creating a thread

[`kk new`](09-commands.md#kk-new) makes a [thread](appendix-a-glossary.md#thread). Inside a thread, the new thread's [base](appendix-a-glossary.md#base) is that thread. This holds for your shell in its [workspace](appendix-a-glossary.md#workspace) and for its [autonomous](appendix-a-glossary.md#autonomous) [agent](appendix-a-glossary.md#ext-agent). Elsewhere the base is [trunk](appendix-a-glossary.md#ext-trunk). `--base` overrides both.

Before it changes anything, kiki refuses with [exit code](appendix-a-glossary.md#ext-exit-code) 4 in these cases:

- the repo is at its [agent cap](appendix-a-glossary.md#agent-cap);
- another open thread or a [bookmark](appendix-a-glossary.md#bookmark), local or on a [remote](appendix-a-glossary.md#ext-remote), has the name; or
- the [parent](appendix-a-glossary.md#parent-thread) has [unfinished work](appendix-a-glossary.md#unfinished-work) and nothing finished. The message names [`kk done`](09-commands.md#kk-done).

If the parent has both, kiki says what is missing: `3 unfinished files in api are not included`. With no name given, the thread is called `unnamed-` and a few hex digits.

The steps are written in the [operations journal](appendix-a-glossary.md#operations-journal), each before it runs:

1. [Catch up](appendix-a-glossary.md#catch-up). Check the cap, the name, and the base.
2. Write the thread row, in state `creating`.
3. Run `jj workspace add` at the base's [finished tip](appendix-a-glossary.md#finished-tip).
4. Create the bookmark, only if its name is still free.
5. Write the [harness](appendix-a-glossary.md#harness) settings for this launch. [Choose the account](13-architecture/harness-adapter.md#choosing-an-account), and check with the harness that it is signed in.
6. Create a [Rex session](appendix-a-glossary.md#rex-session) with one `agent` terminal. It runs [`kk launch <thread> <attempt>`](appendix-a-glossary.md#kk-launch).
7. `kk launch` claims the attempt in the [database](appendix-a-glossary.md#ext-sqlite). It checks its folder and records its [process id](appendix-a-glossary.md#ext-process) and start time. Then it replaces itself with the harness.
8. The session-start [hook](appendix-a-glossary.md#ext-hook) reports in, and the thread becomes `active`.

Only the first claim of an attempt wins. Say [Rex](appendix-a-glossary.md#rex) starts the terminal but its reply is lost. Kiki may ask for another, but the second `kk launch` finds the attempt taken and exits. Two agents never start.

**When creation fails.** An error, or no session-start report within 60 seconds, undoes the steps:

1. Cancel the attempt, so a late `kk launch` cannot claim it.
2. End the terminal and any harness, as [cleanup](#cleanup-and-trash) does.
3. [Snapshot](appendix-a-glossary.md#ext-snapshot) the workspace. If nothing changed and no file is unsaved, move the folder to the [trash](appendix-a-glossary.md#trash), and delete the bookmark if it is still where kiki put it.
4. Set the state to `failed`, and keep the row.

An agent may have started and lost only its report. If step 3 finds any change, kiki leaves the folder and the bookmark in place. The thread is `failed`, and [repair](#repair) offers what to do. A late session-start report cannot make the thread `active` by itself.

## Workspaces

Each [workspace](appendix-a-glossary.md#workspace) is a folder beside the repo: `<parent-of-repo>/<repo>-kiki-<slug>/`. For example, the [thread](appendix-a-glossary.md#thread) `api` in `/code/shop` works in `/code/shop-kiki-api/`. The [slug](appendix-a-glossary.md#slug) is the name made safe for a path. Kiki never writes into a folder that already exists. If the path is taken, it adds a short suffix. [`workspaces_root`](11-configuration.md#paths) puts the folders elsewhere.

All workspaces of a repo share one [jj](appendix-a-glossary.md#ext-jj) store. So moving one thread can rewrite the [revisions](appendix-a-glossary.md#ext-revision) of the threads above it. Their [workspaces are then stale](appendix-a-glossary.md#ext-stale-workspace): the files on disk are behind what jj records. This is ordinary in stacks. The thread shows [`behind`](appendix-a-glossary.md#behind) until a [safe moment](appendix-a-glossary.md#safe-moment).

An [agent](appendix-a-glossary.md#ext-agent) in a stale workspace should run [`kk sync`](09-commands.md#kk-sync). It must not run `jj workspace update-stale`, which once removed an unsaved file from disk (measured on jj 0.46.0). [Cascade](05-cascade.md#saving-before-moving) explains how kiki saves the files first.

## States

### Lifecycle

A [thread](appendix-a-glossary.md#thread) is in one lifecycle state at a time.

| State      | Meaning                                                                                         |
| ---------- | ----------------------------------------------------------------------------------------------- |
| `creating` | Kiki is making it                                                                               |
| `active`   | Work goes on, with or without an [agent](appendix-a-glossary.md#ext-agent) running              |
| `proposed` | [Gates](appendix-a-glossary.md#gate) are running on one exact tip                               |
| `arrived`  | Its finished work reached its [base](appendix-a-glossary.md#base): `folded` or `landed`         |
| `closing`  | [Cleanup](appendix-a-glossary.md#cleanup) is running                                            |
| `closed`   | No terminals and no folder; its row and [revisions](appendix-a-glossary.md#ext-revision) remain |
| `failed`   | Creation did not finish                                                                         |

```mermaid
stateDiagram-v2
  [*] --> creating
  creating --> active: agent reports in
  creating --> failed: creation undone
  failed --> active: adopted by repair
  failed --> closed: cleaned up by repair
  active --> proposed: gates begin
  proposed --> active: a gate says no
  proposed --> arrived: folded or landed
  proposed --> closing: kept
  active --> arrived: landing noticed
  arrived --> active: new work appears
  arrived --> closing: cleanup
  active --> closing: kept, or nothing to keep
  closing --> active: late edit found
  closing --> closed: folder in trash
  closed --> creating: reopening
  creating --> closed: reopening undone
```

### Conditions

Conditions are extra facts. A [thread](appendix-a-glossary.md#thread) may have any number of them.

| Condition                                         | Meaning                                                                                                                                                                                                                        |
| ------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [`unfinished`](appendix-a-glossary.md#unfinished) | There is content above the [finished tip](appendix-a-glossary.md#finished-tip)                                                                                                                                                 |
| [`behind`](appendix-a-glossary.md#behind)         | A [base update](appendix-a-glossary.md#base-update) waits for a [safe moment](appendix-a-glossary.md#safe-moment)                                                                                                              |
| `updating`                                        | A base update is running                                                                                                                                                                                                       |
| [`conflicted`](appendix-a-glossary.md#conflicted) | A [revision](appendix-a-glossary.md#ext-revision) on the [owned chain](appendix-a-glossary.md#owned-chain) has [conflicts](appendix-a-glossary.md#ext-conflict)                                                                |
| [`diverged`](appendix-a-glossary.md#diverged)     | The owned chain cannot be read safely                                                                                                                                                                                          |
| [`recovery`](appendix-a-glossary.md#recovery)     | An update could not prove that every edit was kept                                                                                                                                                                             |
| `blocked`                                         | The [agent](appendix-a-glossary.md#ext-agent) crashed, waits on a permission [prompt](appendix-a-glossary.md#ext-prompt), or its last turn's [outcome](13-architecture/harness-adapter.md#results-from-children) was `blocked` |
| `stale`                                           | Unlanded and untouched for `[cleanup] stale_after` (default `21d`); only listed                                                                                                                                                |

The `stale` condition is about a thread. A [stale workspace](appendix-a-glossary.md#ext-stale-workspace) is a [jj](appendix-a-glossary.md#ext-jj) term, and it shows as `behind`.

### Agent display

The [agent](appendix-a-glossary.md#ext-agent) has its own display state:

| Display    | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `idle`     | It has had no turn yet                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `working`  | A turn is going on, or kiki cannot tell                                                                                                                                                                                                                                                                                                                                                                                                         |
| `finished` | Its turn ended                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `blocked`  | It crashed, waits on a permission [prompt](appendix-a-glossary.md#ext-prompt), was stopped by an error or a [usage limit](appendix-a-glossary.md#ext-usage-limit), or was asked to finish and stopped again with unfinished files. A [Codex](appendix-a-glossary.md#codex) agent whose hooks did not report within 10 seconds of starting is `blocked` too, because their [trust](13-architecture/harness-adapter.md#hook-trust) may be missing |
| `stopped`  | No [harness](appendix-a-glossary.md#harness) is running                                                                                                                                                                                                                                                                                                                                                                                         |

A hung agent shows `working`. Kiki does not restart it, but [`kk ls`](09-commands.md#kk-ls) shows how long since its last [hook](appendix-a-glossary.md#ext-hook). A `finished` agent has ended a turn. That says nothing about its [revisions](appendix-a-glossary.md#ext-revision): the [thread](appendix-a-glossary.md#thread) may still show `unfinished, 3 files`. The [glyphs](10-interface/spec.md#glyphs) always come with words.

## Finishing work

At session start, the [agent](appendix-a-glossary.md#ext-agent) gets a few hundred words on how its [thread](appendix-a-glossary.md#thread) works. They say to finish a piece of work with [`kk done -m "<what and why>"`](09-commands.md#kk-done). The [harness adapter](13-architecture/harness-adapter.md#session-start) owns that text.

`kk done` does this:

1. Refuse, with [exit code](appendix-a-glossary.md#ext-exit-code) 4 and the reason, if `@` is empty, the [workspace is stale](appendix-a-glossary.md#ext-stale-workspace), or the thread is [`diverged`](appendix-a-glossary.md#diverged) or in [`recovery`](appendix-a-glossary.md#recovery). Refuse too if a [revision](appendix-a-glossary.md#ext-revision) on the [owned chain](appendix-a-glossary.md#owned-chain) has [conflicts](appendix-a-glossary.md#ext-conflict). For one beneath `@`, print the `jj squash --into` command that fixes it.
2. Refuse once, with code 4 and the reason `undoes_update`, if `@` [puts back what the last base update replaced](05-cascade.md#edits-that-undo-an-update). Kiki leaves a [note](appendix-a-glossary.md#note) that names the files. The next `kk done` goes ahead and records the soft event `base_change_undone`.
3. Run the `[done] check` command, if you set one. The default is none. If it fails, print its output and stop. If files changed while it ran, stop and ask for another run.
4. [Commit](appendix-a-glossary.md#ext-commit) `@` with the description.
5. Move the [bookmark](appendix-a-glossary.md#bookmark) to the [finished tip](appendix-a-glossary.md#finished-tip).
6. Print which children will be updated.

If kiki is killed after step 4, the next [catch-up](appendix-a-glossary.md#catch-up) moves the bookmark and queues the updates. A plain `jj commit` works too. Catch-up sees it the same way, but no `[done]` check runs.

**When a turn ends.** Suppose there is [unfinished work](appendix-a-glossary.md#unfinished-work), and the thread is a [helper](appendix-a-glossary.md#helper), has children, or was asked to [arrive](appendix-a-glossary.md#arrive). The `Stop` [hook](appendix-a-glossary.md#ext-hook) then continues the turn with one [note](appendix-a-glossary.md#note). It asks the agent to finish, or to say why not. Kiki asks at most `[done] ask_attempts` times per [prompt](appendix-a-glossary.md#ext-prompt) (default 1). Then it lets the agent stop. If the agent stops again with unfinished files, the turn's [outcome](13-architecture/harness-adapter.md#results-from-children) is `blocked`, with its last message as the reason ([D-0036](https://github.com/skeswa/kiki/blob/main/journal/decisions/0036-say-when-a-turn-is-blocked.md)). The thread shows `unfinished, 3 files` after that, or when `[done] ask_timeout` (default `10m`) has passed. Continuing a turn this way is documented, not yet tested; see [Observations](15-build-sequencing.md#observations).

**[Codex](appendix-a-glossary.md#codex).** `jj commit` failed inside Codex's `workspace-write` [sandbox](appendix-a-glossary.md#ext-sandbox) in every [colocated](appendix-a-glossary.md#ext-colocated-repository) repo tried (measured 2026-11-30). Every `kk` command there also needs to write kiki's [database](appendix-a-glossary.md#ext-sqlite) and [locks](appendix-a-glossary.md#thread-lock). Kiki will try these in order, and [observation 8](15-build-sequencing.md#observations) decides for all agent commands:

1. Send the command to review, with `--approve-for-me`.
2. Have `kk done` leave a request file in the [workspace](appendix-a-glossary.md#workspace). The `Stop` hook carries it out, if hooks run outside the sandbox. The repo's own exclude file keeps request files out of commits.
3. Use a repo that is not colocated, with the main `.jj` and kiki's state folder made writable.

## Closing a thread

<a id="close"></a>[`kk close`](09-commands.md#kk-close) ends a [thread](appendix-a-glossary.md#thread). It [catches up](appendix-a-glossary.md#catch-up) and [snapshots](appendix-a-glossary.md#ext-snapshot) first, then uses the first row that fits. [D-0026](https://github.com/skeswa/kiki/blob/main/journal/decisions/0026-close-through-gates-and-trash.md) records why one command does all of this.

| What the thread has                                                         | Flag           | What close does                                                                                                                                                                        |
| --------------------------------------------------------------------------- | -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Unfinished work](appendix-a-glossary.md#unfinished-work)                   | none           | Refuse. Name the files, [`kk done`](09-commands.md#kk-done), and `--unfinished`                                                                                                        |
| Unfinished work                                                             | `--unfinished` | Save it as its own [revision](appendix-a-glossary.md#ext-revision), then use the rows below                                                                                            |
| Work that already [arrived](appendix-a-glossary.md#arrive), nothing newer   | any            | [Cleanup](appendix-a-glossary.md#cleanup)                                                                                                                                              |
| No changes ever, or none but unfinished                                     | any            | Cleanup                                                                                                                                                                                |
| Finished work, no [parent](appendix-a-glossary.md#parent-thread)            | none           | With `approval = "pr"`, as `--pr`. Otherwise show the plan and ask; pass the `[arrive.trunk]` checks and `human` [approval](appendix-a-glossary.md#approval), if set; then as `--keep` |
| Finished work, no parent                                                    | `--keep`       | Keep revisions and bookmark, run no gates, warn, cleanup                                                                                                                               |
| Finished work, no parent                                                    | `--pr`         | Propose to [trunk](appendix-a-glossary.md#ext-trunk), if [pull requests](appendix-a-glossary.md#ext-pull-request) are on                                                               |
| Finished work, no parent                                                    | `--fold`       | Refuse: there is no parent to [fold](appendix-a-glossary.md#fold) into                                                                                                                 |
| Finished work, parent, made by an [agent](appendix-a-glossary.md#ext-agent) | none           | Fold                                                                                                                                                                                   |
| Finished work, parent, made by the [owner](appendix-a-glossary.md#owner)    | none           | Ask: fold or keep. With no terminal, [exit code](appendix-a-glossary.md#ext-exit-code) 3                                                                                               |
| Finished work, has a parent                                                 | `--fold`       | Fold                                                                                                                                                                                   |
| Finished work, has a parent                                                 | `--keep`       | Keep revisions and bookmark, cleanup                                                                                                                                                   |
| Finished work, has a parent                                                 | `--pr`         | Refuse; see [Pull requests](07-publishing.md#pull-requests)                                                                                                                            |

A fold, a pull request, or a trunk [gate](appendix-a-glossary.md#gate) makes the thread `proposed`, and [gates](07-publishing.md#proposed-work) begin. `kk close --cancel` [drops](07-publishing.md#proposed-work) a close that has not yet arrived. The other rows go straight to cleanup.

Close also refuses when:

- it is called from inside the thread's own agent (exit code 3);
- the thread is [`diverged`](appendix-a-glossary.md#diverged), `updating`, or in [`recovery`](appendix-a-glossary.md#recovery);
- its agent is `working`, since kiki will not cut off a turn (for a hung agent, end the [harness](appendix-a-glossary.md#harness) in [Rex.app](appendix-a-glossary.md#rex-app) first);
- a child has a live harness [process](appendix-a-glossary.md#ext-process), idle or not, and the thread was not named as `<thread>::`;
- an agent asks, and the owner made a thread on top of this one;
- the last known [finished tip](appendix-a-glossary.md#finished-tip) is [not below `@`](#finished-revisions);
- it has [unsaved files](#finished-revisions), which no flag overrides. The message names each one and the fixes: ignore it, raise [jj](appendix-a-glossary.md#ext-jj)'s limit, or move it; or
- another operation on the thread has not ended.

**Unfinished work that is kept.** With `--unfinished`, jj already holds the work after the snapshot. Kiki leaves those revisions as they are, with no new description, so they never count as finished. The row records their ids, and close prints them. They are never folded or pushed.

**Children, when the thread is kept.** The children move to the closing thread's own [base](appendix-a-glossary.md#base), taking only their own revisions. Kiki first snapshots each child, makes a trial copy of its revisions on that base, and then abandons the copy. If any trial has a [conflict](appendix-a-glossary.md#ext-conflict), close refuses, names that child, and moves nothing.

The real moves are ordinary [base updates](05-cascade.md#saving-before-moving): save, move, and prove. Each waits for its child's [safe moment](appendix-a-glossary.md#safe-moment). Kiki [locks](appendix-a-glossary.md#thread-lock) the closing thread, then each child, one at a time. The thread shows `closing` until all have moved. If a real move still conflicts, close stops. The thread goes back to `active`, and the child shows [`conflicted`](appendix-a-glossary.md#conflicted) with all its revisions.

**Children, when the thread folds.** Their base becomes the parent's new tip, which already contains what they sit on.

**A thread and all below it.** [`kk close <thread>::`](09-commands.md#kk-close) closes the children too. Kiki shows the plan, asks the owner, and [checks the plan again](04-authority.md#confirming-destructive-commands). It closes the deepest threads first, by the same table. It stops at the first one that refuses or is still `proposed`. Those already closed stay closed, and running it again goes on from there. An agent closes its [helpers](appendix-a-glossary.md#helper) one at a time. A [fold](07-publishing.md#folding-into-a-parent) may be started only by the owner or the parent's agent.

## Cleanup and trash

[Cleanup](appendix-a-glossary.md#cleanup) ends a [thread](appendix-a-glossary.md#thread)'s terminals and moves its folder to the [trash](appendix-a-glossary.md#trash). The steps are in the [operations journal](appendix-a-glossary.md#operations-journal):

1. Check that a plain rename into the trash is possible, on the same disk. If not, refuse, and change nothing.
2. End the [harness](appendix-a-glossary.md#harness) and the other terminals, politely and then by force. See [Ending a terminal](13-architecture/terminal-runtime.md#ending-a-terminal).
3. [Snapshot](appendix-a-glossary.md#ext-snapshot) the [workspace](appendix-a-glossary.md#workspace), and compare it with the work that [arrived](appendix-a-glossary.md#arrive). Look for a late edit.
4. Record every file and its [hash](appendix-a-glossary.md#ext-hash) in the `trash` row.
5. Rename the folder into the trash.
6. Run `jj workspace forget`.
7. Delete the local [bookmark](appendix-a-glossary.md#bookmark) if the work arrived, or if there never was any. Do this only if the bookmark is still where kiki put it. Never delete a [remote](appendix-a-glossary.md#ext-remote) branch.
8. Set the state to `closed`. Keep the row and the harness session id.

A **late edit** is any change that the arrival, or the close decision, did not cover. An unsaved file counts too. On a late edit, cleanup stops and the thread goes back to `active`, with a [notification](appendix-a-glossary.md#attention-event). Its [base](appendix-a-glossary.md#base) is where its work arrived. Its [agent](appendix-a-glossary.md#ext-agent) shows `stopped`. A folder that [jj](appendix-a-glossary.md#ext-jj) could not fully snapshot never reaches the rename.

**After a crash**, [catch-up](appendix-a-glossary.md#catch-up) reads what is really there before it repeats a step:

| What it finds                     | What it does                        |
| --------------------------------- | ----------------------------------- |
| Folder in place, not yet in trash | Start again at step 2               |
| Folder gone, but in trash         | Go on with `jj workspace forget`    |
| Both present                      | Stop; [repair](#repair) shows both  |
| Neither present                   | Stop; repair shows a missing folder |

**What is cleaned up by itself:**

| Thread                                                                                                                         | Automatic cleanup |
| ------------------------------------------------------------------------------------------------------------------------------ | ----------------- |
| [Landed](appendix-a-glossary.md#land)                                                                                          | Yes               |
| [Helper](appendix-a-glossary.md#helper) with no changes, whose [parent](appendix-a-glossary.md#parent-thread) landed or closed | Yes               |
| Unlanded and `stale`                                                                                                           | Never; listed     |
| Made by the [owner](appendix-a-glossary.md#owner), with nothing to land                                                        | Never             |

For a landed thread, kiki waits until the agent is idle, no file is unsaved, and all children have moved off. Then it waits `[cleanup] after_landing` (default one hour). A new turn starts the hour again. New work makes the thread `active`.

**The trash.** Entries are deleted after `[cleanup] trash_days` (default 7), or by [`kk trash empty`](09-commands.md#kk-trash). Kiki does not empty the trash early. It warns when the disk is low. A [process](appendix-a-glossary.md#ext-process) that outlived its terminal could still write into a trashed folder. So kiki deletes an entry by age only if its files still equal the recorded list. Otherwise it keeps the entry and shows a late edit in the [attention list](12-observability.md#attention-events).

The folder also holds [ignored files](https://git-scm.com/docs/gitignore), such as `.env` or a local [database](appendix-a-glossary.md#ext-sqlite). jj never saw them. They stay in the trash with the rest, and they are deleted with it. This is the one limit of [the promise](02-invariants.md#no-edit-is-lost).

## Reopening

[`kk resume`](09-commands.md#kk-resume) of a closed [thread](appendix-a-glossary.md#thread) brings it back with the same `thread_id`. The steps are journaled like [creation](#creating-a-thread):

1. [Catch up](appendix-a-glossary.md#catch-up). Check [the cap](appendix-a-glossary.md#agent-cap). In one [transaction](appendix-a-glossary.md#ext-transaction), reserve the name and the path and set the state to `creating`. Refuse if something else now uses either.
2. Add a new [workspace](appendix-a-glossary.md#workspace) at the old path, at the place in the table below.
3. Copy the [ignored files](https://git-scm.com/docs/gitignore) back from the [trash](appendix-a-glossary.md#trash) entry, if it is still there. Never overwrite a file that the new workspace has. The entry stays in the trash.
4. Launch the [harness](appendix-a-glossary.md#harness) and resume the saved conversation.

| How it closed                         | Where it reopens                                                                    |
| ------------------------------------- | ----------------------------------------------------------------------------------- |
| Kept                                  | Its [finished tip](appendix-a-glossary.md#finished-tip)                             |
| [Folded](appendix-a-glossary.md#fold) | Its [parent](appendix-a-glossary.md#parent-thread)'s finished tip                   |
| [Landed](appendix-a-glossary.md#land) | Today's [trunk](appendix-a-glossary.md#ext-trunk), so squashed work is not replayed |
| No changes                            | Its [base](appendix-a-glossary.md#base)                                             |

If the parent has closed too, kiki uses the thread that the parent folded into, or else the trunk [commit](appendix-a-glossary.md#ext-commit) beneath. If the parent was kept, kiki uses the parent's finished tip as plain [revisions](appendix-a-glossary.md#ext-revision), as [detaching](#detaching) does. If close saved [unfinished work](appendix-a-glossary.md#unfinished-work), reopen prints its id and the [jj](appendix-a-glossary.md#ext-jj) command that brings it back.

The thread becomes `active` when the [agent](appendix-a-glossary.md#ext-agent) reports in. If a step fails, the thread goes back to `closed`. The new folder goes to the trash only if it has no edits. Otherwise it is kept and listed in [repair](#repair).

The [event list](appendix-a-glossary.md#event-list) names the old revision ids. Reopening does not [undo a fold](07-publishing.md#folding-into-a-parent).

## Restarting an agent

[`kk resume`](09-commands.md#kk-resume) of an open [thread](appendix-a-glossary.md#thread) starts its [harness](appendix-a-glossary.md#harness) again and resumes its conversation. Use it after a crash or a [Rex server](appendix-a-glossary.md#dedicated-rex-server) restart. `--all` does this for each thread whose [agent](appendix-a-glossary.md#ext-agent) is `stopped` or crashed.

Kiki first checks the recorded [process id](appendix-a-glossary.md#ext-process) and start time. If that harness still runs, kiki restarts it only when the agent is idle. If two harnesses are found, kiki refuses and points to [repair](#repair). Next it ends the old harness and terminal. With no harness running, it applies a waiting [base update](appendix-a-glossary.md#base-update). Then it launches a new attempt. [The cap](appendix-a-glossary.md#agent-cap) applies. If the conversation cannot be resumed, the thread shows `stopped` with the reason. Kiki does not start a new conversation in its place.

A restart keeps the thread's [account](appendix-a-glossary.md#account) if that account is still [usable](13-architecture/harness-adapter.md#choosing-an-account), and chooses another if not. `kk resume --account <name>` moves the thread to the account you name. Either way the same conversation resumes. A turn that a [usage limit](appendix-a-glossary.md#ext-usage-limit) ended is over, so kiki may restart that agent under the checks for an idle one. Kiki can also do this by itself, as a [handoff](13-architecture/harness-adapter.md#at-a-usage-limit).

## Detaching

[`kk set <thread> --base trunk`](09-commands.md#kk-set) makes a child independent of its [parent](appendix-a-glossary.md#parent-thread). Its [base](appendix-a-glossary.md#base) becomes the [trunk](appendix-a-glossary.md#ext-trunk) [commit](appendix-a-glossary.md#ext-commit) beneath the whole chain, and it keeps all its [revisions](appendix-a-glossary.md#ext-revision). No files change.

The chain now includes revisions that the old parent also has. The row records `detached_from` and `detached_at_commit`, so those do not count as foreign. Say `ui` is detached from `api`, which has `r1` and `r2`. Now `ui` owns `r1`, `r2`, and its own `u1`. If `api` amends `r1`, [jj](appendix-a-glossary.md#ext-jj) rewrites `ui` too, and `ui` gets an ordinary [rewritten update](05-cascade.md#two-shapes-of-update). If `api` [lands](appendix-a-glossary.md#land), kiki sees that `ui`'s chain [has landed up to `r2`](07-publishing.md#noticing-a-landing) and moves only `u1`.

## Repair

[`kk inbox`](09-commands.md#kk-inbox) lists problems and the choices for each. Kiki never guesses. It does nothing until somebody who may choose picks one. The [owner](appendix-a-glossary.md#owner) may pick any. An [autonomous](appendix-a-glossary.md#autonomous) [agent](appendix-a-glossary.md#ext-agent) may repair only its [descendants](04-authority.md#what-an-agent-may-do), and only with choices that discard nothing.

Applying a choice is a step-by-step operation in the [operations journal](appendix-a-glossary.md#operations-journal). Kiki takes the [locks](appendix-a-glossary.md#thread-lock), waits for a [safe moment](appendix-a-glossary.md#safe-moment), and saves the files. It checks that what it showed is still true, or stops with [exit code](appendix-a-glossary.md#ext-exit-code) 4. Then it applies the choice and proves that nothing was lost. A copy that was not chosen stays in the recovery folder for as long as [trash](appendix-a-glossary.md#trash) does.

| Problem                                                                                                 | Choices                                                                                                                    |
| ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| [`diverged`](appendix-a-glossary.md#diverged)                                                           | Straighten the chain with the [jj](appendix-a-glossary.md#ext-jj) commands shown, or detach                                |
| [`recovery`](appendix-a-glossary.md#recovery)                                                           | Pick a copy, or restore the saved files as a new [revision](appendix-a-glossary.md#ext-revision)                           |
| [Workspace](appendix-a-glossary.md#workspace) folder is missing                                         | Restore it from the trash; make it again at the last [working revision](appendix-a-glossary.md#working-revision); or close |
| Workspace is missing in jj                                                                              | Copy the folder to a [recovery copy](appendix-a-glossary.md#recovery-copy), then add the workspace again                   |
| Terminal is missing                                                                                     | Make a new one and resume                                                                                                  |
| Two terminals                                                                                           | Pick which to end; the one that claimed the attempt is marked                                                              |
| [Bookmark](appendix-a-glossary.md#bookmark) moved by someone else                                       | Put it back, or leave it                                                                                                   |
| Creation failed                                                                                         | Adopt it as `active`, or clean it up                                                                                       |
| Two [harness](appendix-a-glossary.md#harness) processes for one [thread](appendix-a-glossary.md#thread) | End one; only the owner may                                                                                                |
| [Rex server](appendix-a-glossary.md#dedicated-rex-server) restarted                                     | [`kk resume --all`](09-commands.md#kk-resume)                                                                              |
| Rex server is not answering, or is the wrong one                                                        | Check it and try again, or start a new one                                                                                 |
| Operation is stuck                                                                                      | Try its next step again, or undo it                                                                                        |
| Late edit in trash                                                                                      | Restore the entry beside the workspace, or leave it                                                                        |
| Reopening failed and left edits                                                                         | Adopt the folder as `active`, or leave it                                                                                  |
| Folder both in place and in trash                                                                       | Look at both, then pick one; the other stays in the trash                                                                  |

Three problems can be found only by asking [Rex](appendix-a-glossary.md#rex) or [jj](appendix-a-glossary.md#ext-jj): a missing terminal, two terminals, and a workspace that is missing in jj. These are the deep checks. The [watcher](appendix-a-glossary.md#watcher) runs them on its timer and after each Rex event. It [saves what it finds](13-architecture/schema.md#tables), with the time of the check. [`kk ls`](09-commands.md#kk-ls) and the [attention list](appendix-a-glossary.md#attention-list) show those saved results and their age, so they stay fast. With no watcher running, they show nothing new. `kk inbox` runs the checks again, live, before it fixes anything ([D-0037](https://github.com/skeswa/kiki/blob/main/journal/decisions/0037-show-saved-deep-checks-in-kk-ls.md)).

Making a missing folder again cannot bring back edits that jj had not yet snapshotted. Repair says so first. Once you fix a `diverged` chain in jj, the next [catch-up](appendix-a-glossary.md#catch-up) clears the condition. A crashed harness is not a repair: use `kk resume`.

## Workspaces are not a sandbox

Separate folders stop [agents](appendix-a-glossary.md#ext-agent) from getting in each other's way by accident. They do not protect anything. Each agent runs as you. Unless its [harness](appendix-a-glossary.md#harness)'s [sandbox](appendix-a-glossary.md#ext-sandbox) stops it, it can read and change the other [workspaces](appendix-a-glossary.md#workspace), the shared [jj](appendix-a-glossary.md#ext-jj) store, and kiki's [database](appendix-a-glossary.md#ext-sqlite). See the [limits of authority](04-authority.md#limits).
