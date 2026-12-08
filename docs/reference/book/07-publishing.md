# Arriving

Finished work **[arrives](appendix-a-glossary.md#arrive)** when it reaches its [thread](appendix-a-glossary.md#thread)'s [base](appendix-a-glossary.md#base). It can **[fold](appendix-a-glossary.md#fold)** into a [parent thread](appendix-a-glossary.md#parent-thread), or **[land](appendix-a-glossary.md#land)** on [trunk](appendix-a-glossary.md#ext-trunk). This chapter owns the [gates](appendix-a-glossary.md#gate) on the way, how a fold works, and how kiki notices a landing. [Closing a thread](03-threads.md#closing-a-thread) decides which way a thread goes. Nothing here is built yet.

## Proposed work

[`kk close`](09-commands.md#kk-close) proposes work when it [folds](appendix-a-glossary.md#fold), opens a [pull request](appendix-a-glossary.md#ext-pull-request), or must pass a [trunk](appendix-a-glossary.md#ext-trunk) [gate](appendix-a-glossary.md#gate). It does not wait for gates. The [thread](appendix-a-glossary.md#thread) becomes `proposed`, and its row records one exact tip. Gates then judge that tip and no other.

```mermaid
flowchart TD
  A[Finished tip] --> B{On its base's newest tip?}
  B -- no --> U[Base update]
  U -- clean --> B
  U -- conflicts --> X[active, with the reason]
  B -- yes --> P[proposed: tip recorded]
  P --> C{Checks}
  C -- fail --> X
  C -- pass --> D{Approval}
  D -- rejected --> X
  D -- given --> E{Anything moved?}
  E -- tip changed --> B
  E -- base moved --> U
  E -- no --> R[Arrive, or keep for you to land]
```

- **Up to date first.** A child must sit on its [base](appendix-a-glossary.md#base)'s newest [finished tip](appendix-a-glossary.md#finished-tip), with no [conflicts](appendix-a-glossary.md#ext-conflict). If the [base update](appendix-a-glossary.md#base-update) leaves conflicts, the child's [agent](appendix-a-glossary.md#ext-agent) must fix them first.
- **The tip changes.** All gates run again on the new tip. An old [approval](appendix-a-glossary.md#approval) is dropped.
- **The base moves and the [rebase](appendix-a-glossary.md#ext-rebase) is clean.** [Checks](appendix-a-glossary.md#check) run again. An approval is kept, since what was approved did not change.
- **The base moves and the rebase conflicts.** The thread goes back to `active`. All gates run again later.
- **The target folds, [lands](appendix-a-glossary.md#land), or closes.** The thread goes back to `active` with that reason.
- **New [unfinished work](appendix-a-glossary.md#unfinished-work) appears.** It never [arrives](appendix-a-glossary.md#arrive) with this tip. [Cleanup](appendix-a-glossary.md#cleanup) later finds it and [makes the thread `active`](03-threads.md#cleanup-and-trash).

A [proposed](appendix-a-glossary.md#proposed) thread keeps its folder and frees its place under the [agent cap](appendix-a-glossary.md#agent-cap). Only a failed check [wakes](appendix-a-glossary.md#wake) its agent. The [owner](appendix-a-glossary.md#owner) can refuse a proposal with [`kk approve <thread> --reject -m <why>`](09-commands.md#kk-approve).

**Trying again.** A thread sent back by a failed check or a conflict still wants to arrive. When it has a new finished tip and its turn ends, kiki proposes that tip by itself. No new `kk close` is needed. `kk close --cancel` drops the wish. A pull request is pushed only once for each close.

## Checks

A check is a command with a [timeout](appendix-a-glossary.md#ext-timeout). You list checks in your own [configuration](11-configuration.md#gates), under `[arrive.parent]` for [folds](appendix-a-glossary.md#fold) and `[arrive.trunk]` for [trunk](appendix-a-glossary.md#ext-trunk). The default is none. A review by an [agent](appendix-a-glossary.md#ext-agent) is just another check, such as `codex review`.

[Checks](appendix-a-glossary.md#check) run in order, in a separate [jj](appendix-a-glossary.md#ext-jj) [workspace](appendix-a-glossary.md#workspace) at the [proposed](appendix-a-glossary.md#proposed) tip. An optional `setup` command runs first. Kiki moves that folder to the [trash](appendix-a-glossary.md#trash) afterwards. With `in_place = true`, checks run in the [thread](appendix-a-glossary.md#thread)'s own workspace, only while its agent is idle and its `@` is empty. [Base updates](appendix-a-glossary.md#base-update) to the thread wait. If a turn starts or a file that jj tracks changes meanwhile, the result does not count, and the checks run again.

[Catch-up](appendix-a-glossary.md#catch-up) starts each check as a detached [process](appendix-a-glossary.md#ext-process), and waits for nothing. It holds the thread [lock](appendix-a-glossary.md#thread-lock) only to start it. A [hook](appendix-a-glossary.md#ext-hook) starts due checks only for its own thread. A command starts only those it was asked for. The [watcher](appendix-a-glossary.md#watcher) starts the rest. The `arrival_checks` row records its process id and start time. The check leaves its [exit code](appendix-a-glossary.md#ext-exit-code) in a result file, and the next catch-up collects it. A check whose process is gone with no result is run again. After three tries without a usable result, that counts as one failed attempt. A result counts only for the exact tip it ran on.

When a check exits with anything but 0:

1. The thread goes back to `active` and [still wants to arrive](#proposed-work). It counts under [the cap](appendix-a-glossary.md#agent-cap) again. If that puts the repo over, kiki starts no new agent until it is under.
2. The last 200 lines of output go to the child's agent as a [wake](appendix-a-glossary.md#wake).
3. After `check_attempts` failures (default 2), kiki stops proposing. The thread shows `blocked`, and the [parent](appendix-a-glossary.md#parent-thread) or the [owner](appendix-a-glossary.md#owner) is told. A new [`kk close`](09-commands.md#kk-close) resets the count.

A check runs code that agents wrote, outside any agent [sandbox](appendix-a-glossary.md#ext-sandbox), with your permissions. Kiki sets `KIKI_THREAD` for it, so a `kk` command inside a check counts as [the agent's](04-authority.md#who-is-calling). Code that wants to can undo that. See the [limits](04-authority.md#limits).

## Approval

[Approval](appendix-a-glossary.md#approval) comes after the [checks](appendix-a-glossary.md#check) pass. There are three kinds:

| Setting | Meaning                                                                                                                                           |
| ------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| `none`  | Passing the checks is enough. This is the default                                                                                                 |
| `human` | The [owner](appendix-a-glossary.md#owner) runs [`kk approve`](09-commands.md#kk-approve), or approves in the [TUI](appendix-a-glossary.md#kk-tui) |
| `pr`    | The [pull request](appendix-a-glossary.md#ext-pull-request) is the approval; [trunk](appendix-a-glossary.md#ext-trunk) only for now               |

An approval names the exact tip it was shown. If the tip changed, `kk approve` refuses with [exit code](appendix-a-glossary.md#ext-exit-code) 4 and shows the new one. Approving the same tip twice has no extra effect.

A rejection makes the [thread](appendix-a-glossary.md#thread) `active` and drops the wish to [arrive](appendix-a-glossary.md#arrive). Its reason reaches the child as a [note](appendix-a-glossary.md#note) with the next [prompt](appendix-a-glossary.md#ext-prompt). It does not [wake](appendix-a-glossary.md#wake) the [agent](appendix-a-glossary.md#ext-agent).

## Folding into a parent

A [fold](appendix-a-glossary.md#fold) puts the child's [finished revisions](appendix-a-glossary.md#finished-revision) into the [parent](appendix-a-glossary.md#parent-thread)'s chain. Only the [owner](appendix-a-glossary.md#owner) or the parent's [agent](appendix-a-glossary.md#ext-agent) may start it. The agent may fold only [threads it started](04-authority.md#what-an-agent-may-do).

```text
before                        after

@  parent's unfinished work   @  parent's unfinished work
│ ○  h2  child's tip          ○  h2  the parent's new finished tip
│ ○  h1                       ○  h1
├─╯                           ○  p1
○  p1  parent's finished tip
```

The parent's files change, so a fold needs a [safe moment](appendix-a-glossary.md#safe-moment) of the parent. Running [`kk sync`](09-commands.md#kk-sync) there gives one. When the parent's agent runs [`kk close`](09-commands.md#kk-close), it returns once the child is `proposed`, with [exit code](appendix-a-glossary.md#ext-exit-code) 0, and says so. [Gates](appendix-a-glossary.md#gate) go on in the background. A [note](appendix-a-glossary.md#note) tells the parent when the child folded or failed.

The agent must not wait for that fold, because its wait would hold off the safe moment. [`kk wait`](09-commands.md#kk-wait) refuses with exit code 4. It may use `kk wait --for ready`, which returns when the gates have passed, and then `kk sync`.

The steps are in the [operations journal](appendix-a-glossary.md#operations-journal):

1. Take the parent's [lock](appendix-a-glossary.md#thread-lock), then the child's, and no others. [Catch up](appendix-a-glossary.md#catch-up).
2. Check again. The tip must be the [proposed](appendix-a-glossary.md#proposed) one, its gates must have passed, and it must sit on the parent's [finished tip](appendix-a-glossary.md#finished-tip). If the parent has finished something new, stop. The child's [base update](appendix-a-glossary.md#base-update) must end before a new fold operation opens.
3. Save the parent's files, as any [update](05-cascade.md#saving-before-moving) does.
4. Move the parent's unfinished part, and at least its `@`, onto the child's tip.
5. [Prove](05-cascade.md#proving-nothing-was-lost) that every saved file was kept.
6. Move the parent's [bookmark](appendix-a-glossary.md#bookmark). Record the fold and the parent's note in one [transaction](appendix-a-glossary.md#ext-transaction).
7. Clean up the child, which deletes its bookmark.

Kiki refuses to start a fold while the parent is `proposed`, [`diverged`](appendix-a-glossary.md#diverged), `updating`, in [`recovery`](appendix-a-glossary.md#recovery), or has no [workspace](appendix-a-glossary.md#workspace). It also refuses while the child has [unsaved files](03-threads.md#finished-revisions). The parent's own unsaved files are copied in step 3 and checked in step 5.

**[Conflicts](appendix-a-glossary.md#ext-conflict).** The child is up to date, so finished work cannot conflict here. Only the parent's [unfinished work](appendix-a-glossary.md#unfinished-work) can. [jj](appendix-a-glossary.md#ext-jj) stores that conflict in the parent's [revisions](appendix-a-glossary.md#ext-revision), and the parent is told as after any [update](05-cascade.md#conflicts).

**Several [helpers](appendix-a-glossary.md#helper).** A parent takes one fold at a time. Say `api` has helpers `tests` and `docs`, both proposed. `tests` folds. Now `docs` is behind, so it gets an ordinary base update and its [checks](appendix-a-glossary.md#check) run again. Then it folds. If its update conflicts, it goes back to `active` and fixes that first.

**After a crash**, catch-up looks at jj before it repeats a step:

| What it finds                                         | What it does                                         |
| ----------------------------------------------------- | ---------------------------------------------------- |
| The parent's `@` is not above the child's tip         | Nothing moved; check again from step 1               |
| It is above the tip, but no fold is recorded          | Prove the saved files, then go on                    |
| The proof fails                                       | The parent goes to `recovery`                        |
| The fold is recorded, but the child is not cleaned up | Go on with [cleanup](appendix-a-glossary.md#cleanup) |

While the parent is in `recovery`, the child is not cleaned up.

**Undoing a fold.** Kiki records the jj operations of the fold. Close prints the revision ids of the parent's old tip and the child's tip, so you can undo it by hand in jj. It prints no undo command until a [probe](appendix-a-glossary.md#probe) shows that one is safe.

## Landing on trunk

By default, you [land](appendix-a-glossary.md#land) work yourself with [jj](appendix-a-glossary.md#ext-jj) or [`gh`](appendix-a-glossary.md#ext-gh), and kiki [notices](#noticing-a-landing). You need not close the [thread](appendix-a-glossary.md#thread) first. Kiki never moves [trunk](appendix-a-glossary.md#ext-trunk) and never [merges](appendix-a-glossary.md#ext-merge).

Closing a [root thread](appendix-a-glossary.md#root-thread) runs the `[arrive.trunk]` checks and a `human` [approval](appendix-a-glossary.md#approval), if you set them. Then kiki keeps the [revisions](appendix-a-glossary.md#ext-revision) and [bookmark](appendix-a-glossary.md#bookmark) for you to land. With none set, or with `--keep`, it goes straight there. With `approval = "pr"` or `--pr`, kiki opens a [pull request](appendix-a-glossary.md#ext-pull-request) instead.

When a thread lands:

- **The thread** becomes `arrived`, with `landed`, if nothing newer is left. [Cleanup](03-threads.md#cleanup-and-trash) follows by itself.
- **Newer work**, finished or unfinished, keeps the thread `active`. Its [base](appendix-a-glossary.md#base) becomes the trunk [commit](appendix-a-glossary.md#ext-commit), and only the newer revisions move there, as an ordinary [base update](appendix-a-glossary.md#base-update). A wish to [arrive](appendix-a-glossary.md#arrive) is dropped.
- **Children** now have trunk as their base. Only their own revisions move onto the trunk commit (measured clean). The thread's folder stays until all of them have moved.
- **The landed revisions** stay in jj. Kiki does not abandon them.

A child moves first to the trunk commit that holds the work. If it is not [pinned](appendix-a-glossary.md#pinned-thread), ordinary [trunk updates](05-cascade.md#trunk) bring it further.

## Pull requests

Kiki opens a [pull request](appendix-a-glossary.md#ext-pull-request) only if you turned that on. `[github] prs = true` must be set by you, in your own file. Then either of these asks for one:

- `approval = "pr"` under that repo's `[arrive.trunk]`, when a [root thread](appendix-a-glossary.md#root-thread) is closed with no flag; or
- `--pr`, typed by the [owner](appendix-a-glossary.md#owner).

With `approval = "human"` and `--pr`, the owner approves before anything is pushed.

1. Refuse if the [thread](appendix-a-glossary.md#thread) has an unlanded [parent](appendix-a-glossary.md#parent-thread). Pull requests into a parent's branch wait for a [probe](15-build-sequencing.md#observations).
2. Refuse if the [bookmark](appendix-a-glossary.md#bookmark) is gone, or if somebody else moved it.
3. Refuse if a [revision](appendix-a-glossary.md#ext-revision) to be pushed has no description, since [jj](appendix-a-glossary.md#ext-jj) will not push it. The message names the revision.
4. Push the thread's bookmark to the [remote](appendix-a-glossary.md#ext-remote). If the remote branch moved, jj refuses. The thread goes back to `active`.
5. Ask GitHub for a pull request with this branch. If there is one, use it. This also covers a lost reply.
6. Otherwise run `gh pr create`, with a title and body made from the revision descriptions.

The thread stays `proposed` until the landing is noticed. While its pull request is open, kiki does not move it onto newer [trunk](appendix-a-glossary.md#ext-trunk), so reviewers see a stable branch.

If the tip changes later, the thread goes back to `active`. Closing it again runs all [gates](appendix-a-glossary.md#gate) and updates the same pull request. If kiki learns that it was closed without merging, the thread goes back to `active` with that reason.

Kiki never [merges](appendix-a-glossary.md#ext-merge), comments, edits your words, or shows results from [CI](appendix-a-glossary.md#ext-ci).

## Noticing a landing

With a [squash](appendix-a-glossary.md#ext-squash) [merge](appendix-a-glossary.md#ext-merge), the [thread](appendix-a-glossary.md#thread)'s own [commits](appendix-a-glossary.md#ext-commit) never reach [trunk](appendix-a-glossary.md#ext-trunk). So kiki also looks for their content. After a fetch moves trunk, it tries these in order for each thread with unlanded finished work. Closed threads are included, and [parents](appendix-a-glossary.md#parent-thread) go first. All of this comes before trunk updates, because moving a thread onto its own squash would empty its [revisions](appendix-a-glossary.md#ext-revision).

1. **[Ancestor](appendix-a-glossary.md#ext-ancestor).** The tip is an ancestor of trunk.
2. **[Merge test](appendix-a-glossary.md#landing-detection).** Kiki takes each new trunk commit, oldest first, and merges the tip into it. No difference and no [conflict](appendix-a-glossary.md#ext-conflict) means the commit already holds the work.
3. **GitHub lookup.** For a thread whose [bookmark](appendix-a-glossary.md#bookmark) was pushed, kiki asks [`gh`](appendix-a-glossary.md#ext-gh) once for a merged [pull request](appendix-a-glossary.md#ext-pull-request). Its head commit must be exactly the tip, and its merge commit must be in the fetched trunk.
4. **You say so.** [`kk close <thread> --landed [--as <commit>]`](09-commands.md#kk-close), [owner](appendix-a-glossary.md#owner) only. The commit must be on trunk. The default is trunk's newest commit. Kiki refuses if the thread's parent has not [landed](appendix-a-glossary.md#land).

Kiki never reads commit messages to guess. A [`diverged`](appendix-a-glossary.md#diverged) thread is skipped until it is repaired. If `gh` is missing or offline, step 3 waits for the next time trunk moves.

Steps 1 to 3 try the thread's [finished revisions](appendix-a-glossary.md#finished-revision) too, newest first. This covers an [agent](appendix-a-glossary.md#ext-agent) that finished `r3` before kiki saw that `r2` had landed. A revision with no net change over the [base](appendix-a-glossary.md#base) never counts, since it would match anything.

Kiki remembers the last trunk commit it tested for each thread, so a crash skips none. The test merge is a temporary commit, made and abandoned under the repo [lock](appendix-a-glossary.md#thread-lock), and recorded in the [operations journal](appendix-a-glossary.md#operations-journal). No [workspace](appendix-a-glossary.md#workspace) changes.

**What the merge test got right and wrong** (measured on [jj](appendix-a-glossary.md#ext-jj) 0.46.0, 2026-11-30):

| Trunk commit                                     | Result             | Right? |
| ------------------------------------------------ | ------------------ | ------ |
| A plain squash of the thread                     | Landed             | Yes    |
| The squash, plus an edit in another file         | Landed             | Yes    |
| An unrelated commit                              | Not landed         | Yes    |
| A later commit that changes the same line        | Conflict, no match | No     |
| A squash in which the reviewer changed that line | Conflict, no match | No     |

Row four is why each new commit is tested. Row five needs step 3 or 4. The [evidence](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md) has the runs.

### A worked example

The [thread](appendix-a-glossary.md#thread) `api` sits on [trunk](appendix-a-glossary.md#ext-trunk) [commit](appendix-a-glossary.md#ext-commit) `t0`. It has `r1` ("Add a client") and `r2` ("Add retries"). Its child `ui` has `u1`, on `r2`. You [squash-merge](appendix-a-glossary.md#ext-squash) `api` on GitHub as `s1`. A teammate then [lands](appendix-a-glossary.md#land) `s2`, which edits a line that `r2` changed. You run `jj git fetch`.

```text
trunk:   t0 ── s1 ── s2          s1 is r1 and r2 as one commit
thread:  t0 ── r1 ── r2 ── u1    r1, r2: api    u1: ui
```

1. Kiki sees trunk move from `t0` to `s2`. The new commits are `s1` and `s2`.
2. `r2` is not an [ancestor](appendix-a-glossary.md#ext-ancestor) of trunk.
3. Kiki [merges](appendix-a-glossary.md#ext-merge) `r2` into `s1`. Nothing differs, so `api` landed as `s1`. It never needs `s2`, where the same test would [conflict](appendix-a-glossary.md#ext-conflict).
4. `api` becomes `arrived`, `landed`. Its [agent](appendix-a-glossary.md#ext-agent) has no newer work.
5. `ui` now has trunk as its [base](appendix-a-glossary.md#base). At its next [safe moment](appendix-a-glossary.md#safe-moment) for trunk updates, only `u1` moves, first to `s1` and then to `s2`. The two may be one move. Its agent gets a [note](appendix-a-glossary.md#note).
6. An hour after `api` is idle and `ui` has moved off, kiki cleans up `api`. Its folder is in the [trash](appendix-a-glossary.md#trash) for 7 days. `r1` and `r2` stay in [jj](appendix-a-glossary.md#ext-jj).

Now suppose `api`'s agent had already finished `r3` and left an edit in `@`. `r3` does not match `s1`, but `r2` does. So `api` stays `active` on `s1`. Only `r3` and `@` move there, and nothing is cleaned up.

## What kiki sends to GitHub

| When                                                                                                              | What is sent                                                                                                                                  | How to turn it off                  |
| ----------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------- |
| A [pull request](appendix-a-glossary.md#ext-pull-request) you asked for                                           | The [bookmark](appendix-a-glossary.md#bookmark), its [commits](appendix-a-glossary.md#ext-commit), and a title and body from the descriptions | `[github] prs = false`, the default |
| [Landing lookup](appendix-a-glossary.md#landing-detection), after [trunk](appendix-a-glossary.md#ext-trunk) moves | The branch name or commit id of a [thread](appendix-a-glossary.md#thread) whose bookmark was already pushed                                   | `[github] lookup = false`           |

The lookup is the one network call that is on by default, and it only reads. Nothing else goes out. Kiki uses the login that [`gh`](appendix-a-glossary.md#ext-gh) already has, and stores none of its own. [Agent](appendix-a-glossary.md#ext-agent) conversations are never sent. With both settings off, kiki never calls `gh`.
