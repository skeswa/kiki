# Threads

A [thread](appendix-a-glossary.md#thread) is kiki's unit of work. [Bookmarks](appendix-a-glossary.md#bookmark), jj [workspaces](appendix-a-glossary.md#workspace), [terminal groups](appendix-a-glossary.md#terminal-group), and [agent](appendix-a-glossary.md#ext-agent) [processes](appendix-a-glossary.md#ext-process) all hang off that unit. ([jj](https://docs.jj-vcs.dev/latest/) is the [version-control](appendix-a-glossary.md#ext-version-control) tool kiki drives.)

In this book an unqualified "workspace" is always a [jj workspace](https://docs.jj-vcs.dev/latest/working-copy/). The per-thread terminal home is a **terminal group**: one [Rex](appendix-a-glossary.md#rex) session on kiki's [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) (see [Terminal runtime](13-architecture/terminal-runtime.md)). The word "session" has several meanings here (an [OS session](appendix-a-glossary.md#ext-session), a [harness](appendix-a-glossary.md#harness) session, a [Rex session](appendix-a-glossary.md#rex-session)), so this book always writes "Rex session" for the terminal one.

## Thread identity

Each [thread](appendix-a-glossary.md#thread) has a stable [sqlite](appendix-a-glossary.md#ext-sqlite) [`thread_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle). That id never changes. It is the join key (the shared value that connects records) for [credentials](appendix-a-glossary.md#ext-credential), [audit rows](appendix-a-glossary.md#ext-audit-log), [transcript](appendix-a-glossary.md#thread-transcript) rows, [PR](https://docs.github.com/en/pull-requests) links, [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states), and [follows](appendix-a-glossary.md#follows) links.

A [projection](appendix-a-glossary.md#projection) is an external object that stands in for the thread. Mutable projections include:

- [jj](appendix-a-glossary.md#ext-jj) workspace path: a [workspace](appendix-a-glossary.md#workspace) is a separate jj [working copy](appendix-a-glossary.md#ext-working-copy) with its own files
- jj bookmark name: a [bookmark](appendix-a-glossary.md#bookmark) is a named pointer to a [commit](appendix-a-glossary.md#ext-commit), like a git branch
- [terminal group](appendix-a-glossary.md#terminal-group): the thread's [Rex](appendix-a-glossary.md#rex) session and its [role panes](appendix-a-glossary.md#role-pane), which keep running when no [client](appendix-a-glossary.md#ext-client-server) is attached
- harness session id: the [harness](appendix-a-glossary.md#harness) is the program that runs the [coding agent](appendix-a-glossary.md#ext-agent) ([Claude Code](https://docs.claude.com/en/docs/claude-code/overview) or [Codex](https://github.com/openai/codex))

```mermaid
flowchart TD
    tid(["thread_id<br/>stable identity — never changes"])
    subgraph projections ["mutable projections — each can move, break, or be recreated without changing which thread this is"]
        direction LR
        ws["jj workspace<br/>files, live @"] ~~~ bm["jj bookmark<br/>checkpoint"] ~~~ tm["terminal group<br/>terminal home"] ~~~ hs["harness session<br/>the agent"]
    end
    tid --> projections
```

### The live head

An active [thread](appendix-a-glossary.md#thread)'s [live head](appendix-a-glossary.md#live-head) is the exact `@` [commit](appendix-a-glossary.md#ext-commit) of its [managed workspace](appendix-a-glossary.md#workspace). In [jj](appendix-a-glossary.md#ext-jj), `@` names the [working-copy commit](https://docs.jj-vcs.dev/latest/glossary/), the page you are on right now.

Kiki stores the last `@` it observed as [`thread_head_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle). That stored value is a [cache](appendix-a-glossary.md#ext-cache) of a fact that lives in the workspace, not a second source of truth. Every [watcher](appendix-a-glossary.md#op-log-watcher) or lifecycle [transaction](appendix-a-glossary.md#ext-transaction) that observes a new `@` updates the cache. It records the exact jj [operation](https://docs.jj-vcs.dev/latest/operation-log/) view the value was read from.

### The bookmark is a checkpoint

The [thread bookmark](appendix-a-glossary.md#bookmark) has a different job. It is the [durable](appendix-a-glossary.md#ext-durable) checkpoint kiki uses for [publication](07-publishing.md) and for recreating a [workspace](appendix-a-glossary.md#workspace) after close.

Think of the bookmark as a bookmark left between pages, while [`@`](appendix-a-glossary.md#ext-working-copy-commit) is the page you are reading now. The bookmark is never the [live head](appendix-a-glossary.md#live-head). It is never a [follows](appendix-a-glossary.md#follows) synchronization target: it is never what another thread is kept in step with.

Kiki places the bookmark only at an explicit checkpoint (a [checkpoint placement](appendix-a-glossary.md#checkpoint-placement)):

- successful creation, after the initial working-copy commit is known;
- publish, immediately before pushing;
- close, before forgetting the workspace;
- detach, so the newly independent [thread](appendix-a-glossary.md#thread) has a reopenable checkpoint;
- an applied bookmark [repair plan](appendix-a-glossary.md#repair-plan). The plan may restore the [expected target](appendix-a-glossary.md#expected-bookmark-target), adopt or choose another exact [commit](appendix-a-glossary.md#ext-commit) on the [owned chain](appendix-a-glossary.md#owned-chain), or make a hidden expected target visible again. [Who may move the bookmark where](#who-may-move-the-bookmark-where) gives the limits.

The two commits are easy to confuse and must not be:

```mermaid
flowchart LR
    m1(("○")) --> m2(("○")) --> m3(("○"))
    m3 --> r1(("●")) --> r2(("●")) --> r3(("●")) --> r4(("●"))
    main(["main"]) -.- m3
    bm(["bookmark — the checkpoint<br/>placed only at explicit moments;<br/>jj carries it to rewrite successors,<br/>so it ordinarily trails the head"]) -.- r2
    head(["@ — the live head<br/>(thread_head_commit_id)"]) -.- r4
```

### What a checkpoint does

At a checkpoint, kiki does all of the following in one [journaled](appendix-a-glossary.md#lifecycle-journal) lifecycle action:

1. It pins (names) one exact [operation](appendix-a-glossary.md#ext-operation).
2. It reads the exact [workspace](appendix-a-glossary.md#workspace) [`@`](appendix-a-glossary.md#ext-working-copy-commit) in that operation.
3. It chooses the [checkpoint target](appendix-a-glossary.md#checkpoint-target) by the rule below.
4. It stores the head as `thread_head_commit_id`, and the target as [`checkpoint_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle) and `bookmark_expected_commit_id`.
5. It appends an [immutable](appendix-a-glossary.md#ext-immutable) [placement](appendix-a-glossary.md#checkpoint-placement) row (one that never changes).
6. It moves the [bookmark](appendix-a-glossary.md#bookmark) to that exact target.

The bookmark move follows strict rules:

- It is [pinned](13-architecture/op-log-watcher.md#pinned-reads-and-pinned-mutations) to that exact operation id and passes `--ignore-working-copy`. So it cannot [snapshot](https://docs.jj-vcs.dev/latest/working-copy/) the managed [working copy](appendix-a-glossary.md#ext-working-copy). (A snapshot is [jj](appendix-a-glossary.md#ext-jj) recording the current files into the working-copy commit.)
- It can still leave two operation [heads](appendix-a-glossary.md#ext-head) when some other operation lands at the same moment. The journal that made the placement then owns the first [integration](appendix-a-glossary.md#deliberate-integration) (merging) of those heads. For an existing managed bookmark it re-places [deterministically](appendix-a-glossary.md#ext-deterministic). [Initial creation](#the-order-of-steps) stops on a competing claim to the name.
- `--at-op=@` ("at the latest operation") is not an acceptable substitute. It snapshots, and it fails when operation heads have [diverged](https://docs.jj-vcs.dev/latest/technical/concurrency/).
- Kiki then verifies the resulting bookmark target and operation.
- Kiki never resolves `@` a second time inside the mutating command (the one that moves the bookmark).

**The checkpoint target.** The target is normally the [live head](appendix-a-glossary.md#live-head). An empty, undescribed head is skipped:

1. When the head is not both empty and undescribed, the target is the head.
2. Otherwise kiki walks back from the head along the [owned chain](appendix-a-glossary.md#owned-stack), one parent at a time. The target is the nearest commit that is not both empty and undescribed.
3. If the walk reaches the [expected target](appendix-a-glossary.md#expected-bookmark-target) first, the bookmark stays where it is. Nothing is placed.
4. If the walk leaves the owned chain without finding either, the checkpoint refuses with "nothing to checkpoint".

The reason for this rule is that jj leaves an empty, undescribed commit behind after `jj commit`, and creates one whenever a workspace is added. A bookmark on it would publish or reopen onto nothing.

Creation is the one exception. It places the bookmark on the new [thread](appendix-a-glossary.md#thread)'s first commit, which is empty. No earlier commit of the thread exists yet.

**Preparing a checkpoint.** Close, detach, and publish [probe](appendix-a-glossary.md#workspaceprobe) the workspace without writing to jj. They pin a clean head, or they say what to do next. For fresh tracked edits (changes jj has not recorded yet), the caller can request [`kk thread snapshot`](09-commands.md#kk-thread-snapshot), then run the original command again. A stale or uncertain workspace takes the ordinary [reconciliation](appendix-a-glossary.md#cascade-reconciliation) or [recovery](appendix-a-glossary.md#workspacerecovery) path.

### Who may move the bookmark where

One rule says where each kind of move may put the [bookmark](appendix-a-glossary.md#bookmark). The rest of the book repeats this rule and does not add to it.

- **A checkpoint only moves the bookmark forward.** Creation, publish, close, and detach move it forward along the [owned chain](appendix-a-glossary.md#owned-stack). A checkpoint never moves the bookmark backward or sideways, and it never passes [jj](appendix-a-glossary.md#ext-jj)'s `--allow-backwards` flag.
- **[`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark) and [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target) may place it anywhere on the chain.** These approved [repair plans](appendix-a-glossary.md#repair-plan) may place the bookmark on the [live head](appendix-a-glossary.md#live-head) or on any commit on the validated owned chain. That includes a commit behind the [expected target](appendix-a-glossary.md#expected-bookmark-target). These plans may pass `--allow-backwards`.
- **[`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) puts it back on the expected target.** jj may see that as a backward move, so this plan may pass `--allow-backwards`. It still needs no approval in the [thread](appendix-a-glossary.md#thread)'s own context; applied to a different thread, it needs a one-shot approval. It is offered only while the expected target is visible.
- **[`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) may also pass the flag.** It makes a hidden expected target visible again and places the bookmark on it.
- **Kiki never places the bookmark off the owned chain.** v1 has no plan for that. The shape is first fixed with jj, for example with a [rebase](appendix-a-glossary.md#ext-rebase) that puts the commit on the chain. Then an adopt or choose plan is applied.

A checkpoint therefore refuses when its target is neither the expected target nor a [descendant](appendix-a-glossary.md#ext-ancestor) of it. That happens in two common cases:

- the human has moved [`@`](appendix-a-glossary.md#ext-working-copy-commit) to an earlier commit with `jj edit`;
- the human has moved `@` onto another line with `jj new <elsewhere>`, or has moved the bookmarked commit somewhere else with `jj rebase -r`.

Placing the bookmark there would move it backward or sideways and strand the later revisions (leave them behind with no bookmark). Kiki reports the relationship as [`ahead` or `diverged`](appendix-a-glossary.md#checkpoint-relationship) and stops. Publish, close, and detach stay blocked until `choose-bookmark-target` is applied. A backward move is never a [side effect](appendix-a-glossary.md#ext-side-effect) of close, publish, or detach.

The plans themselves are listed in [Bookmark plans](#bookmark-plans) below.

### What happens to the bookmark between checkpoints

A [bookmark](appendix-a-glossary.md#bookmark) can change between checkpoints. Kiki distinguishes five cases:

| What happened                                                                                                                                                                                                                                                                                                    | What jj does to the bookmark                                                      | What kiki records                                                                                                                                                                                                                                                                     |
| ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Native successor.** The checkpointed commit is rewritten: a [working-copy snapshot](appendix-a-glossary.md#ext-snapshot), `jj describe`, a [rebase](appendix-a-glossary.md#ext-rebase), an [ancestor](appendix-a-glossary.md#ext-ancestor) rewrite from another [workspace](appendix-a-glossary.md#workspace). | carries the bookmark to the successor [commit](appendix-a-glossary.md#ext-commit) | advances [`bookmark_expected_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle); appends a succession row with the [operation](appendix-a-glossary.md#ext-operation)'s predecessor evidence (its record of which commit was rewritten into which); no issue     |
| **Head advance.** `jj new` or `jj commit` gives [`@`](appendix-a-glossary.md#ext-working-copy-commit) a new revision.                                                                                                                                                                                            | leaves the bookmark where it was                                                  | nothing changes for the bookmark; the relationship stays `current` while the new head is empty and undescribed, then reads `behind`                                                                                                                                                   |
| **Explicit placement.** One of the checkpoints listed above.                                                                                                                                                                                                                                                     | kiki moves it                                                                     | a new [immutable](appendix-a-glossary.md#ext-immutable) [placement](appendix-a-glossary.md#checkpoint-placement) row; `checkpoint_commit_id` and `bookmark_expected_commit_id` both become the placed commit                                                                          |
| **External movement.** Anything else: `jj bookmark move`, a target with no predecessor evidence, divergent successors, a [conflicted](appendix-a-glossary.md#ext-conflict) bookmark, deletion, an abandoned checkpoint commit.                                                                                   | whatever the command did                                                          | a `BookmarkMoved`, [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted), [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing), or [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) [projection issue](appendix-a-glossary.md#projection-issue) |
| **Undo.** `jj undo` or an operation restore reverts recorded operations and returns the bookmark to a commit that an earlier row recorded as this [thread](appendix-a-glossary.md#thread)'s expected target.                                                                                                     | puts the bookmark back on the earlier commit                                      | pops (moves) the expected target back to that commit and marks the reverted rows `Reverted`; no issue                                                                                                                                                                                 |

The undo rule covers the thread's whole placement and succession history, not only the current placement. So it also covers a human `jj undo` of kiki's own placement operation. The expected target pops back to the commit the earlier row recorded, and the reverted placement row is marked `Reverted`.

Kiki decides this from evidence, not from the command name. So the rule holds whoever made the move. The expected target pops back when both of these hold at the observed operation:

- the bookmark is exactly on a commit that an earlier placement or succession row recorded as this thread's expected target; and
- no successor recorded after that row is still visible.

A real `jj undo` or `jj op restore` hides the later successors. A move back to an earlier recorded target while a later recorded successor is still visible is [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved). This rule needs a proof test on the pinned [jj](appendix-a-glossary.md#ext-jj) version.

Two stored values come out of this, and they mean different things:

- `checkpoint_commit_id` is the commit where kiki last _placed_ the bookmark. It is kept as history.
- `bookmark_expected_commit_id` is where kiki expects the bookmark _now_. It is the placed commit carried forward through every [native successor](appendix-a-glossary.md#native-successor) kiki has proved. See [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target).

The [projection](appendix-a-glossary.md#projection) audit compares the observed bookmark with the expected target, never with the placement.

#### When a native successor is accepted

A [native successor](appendix-a-glossary.md#native-successor) is accepted only when all of this holds in one exact operation:

- the [bookmark](appendix-a-glossary.md#bookmark) has a single, unconflicted target;
- that target records the previous expected commit as a [predecessor](https://docs.jj-vcs.dev/latest/glossary/);
- the previous expected commit is no longer visible;
- the [change](appendix-a-glossary.md#ext-change) is not [divergent](https://docs.jj-vcs.dev/latest/glossary/).

The conflict test comes first. A [conflicted](appendix-a-glossary.md#ext-conflict) bookmark is [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted) even when one of its targets is the expected commit.

Which successors count depends on the change and the [thread](appendix-a-glossary.md#thread)'s state:

- A successor in the same change (one that keeps the change id) is always acceptable.
- A successor in a different change is what `jj split` produces, or what [squashing](appendix-a-glossary.md#ext-squash) the bookmarked commit into its parent produces. For an active thread it is accepted only when it is the [live head](appendix-a-glossary.md#live-head) or lies on the validated [owned chain](appendix-a-glossary.md#owned-chain).
- The base is not on the owned chain. The chain starts just after the base. So a successor that lands on the base, on a parent thread's commit, or on [trunk](appendix-a-glossary.md#ext-trunk) is [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved). Squashing a thread's only commit into the base is one way to get there.
- For a closed thread only a same-change successor, or an undo under the undo rule above, is accepted. The archived `thread_head_commit_id` advances with it, so the two stay equal.
- Everything else is external movement.

Three cases need their own rules:

- **A deleted bookmark.** When the bookmark name is gone and the [expected target](appendix-a-glossary.md#expected-bookmark-target) is still visible, the issue is [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing).
- **An abandoned checkpoint.** [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) means three things hold at the observed operation: the bookmark is absent, the expected target is hidden, and no visible successor is accepted by the rule above. `jj abandon` of the bookmarked [commit](appendix-a-glossary.md#ext-commit) does this. It hides the commit and deletes the bookmark that sat on it. A [fetch](appendix-a-glossary.md#ext-remote) that finds a merged [pull request](appendix-a-glossary.md#ext-pull-request)'s branch deleted can do the same. A bookmark that is still present, on a commit kiki does not accept, is `BookmarkMoved`, even when the expected target is hidden; [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target) is its exit.
- **A rename.** A `jj bookmark rename` is the one name change kiki normalizes (corrects in its records) on its own. It does so when one exact [operation](appendix-a-glossary.md#ext-operation) shows all of this:
  - The thread's bookmark name is gone.
  - Exactly one new local name, used by no other thread, is on one of these commits:
    - the expected target;
    - a successor of it that the rule above accepts in the same operation.

  Kiki then adopts the new name as the thread's bookmark [projection](appendix-a-glossary.md#projection) and journals the normalization. Any less certain disappearance is `BookmarkMissing`.

Successor tracking pauses while a bookmark [issue](appendix-a-glossary.md#projection-issue) is open. Suppose the expected target becomes hidden during that pause. The open issue then stays as it is, and kiki adds no second issue. [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) is withdrawn, and [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target) is the exit.

#### Classification and status

[Classification](13-architecture/op-log-watcher.md#the-classifier) (deciding which of the five cases above happened) runs on every [operation](appendix-a-glossary.md#ext-operation), kiki's own included. When a kiki [rebase](appendix-a-glossary.md#ext-rebase) carries a [bookmark](appendix-a-glossary.md#bookmark), kiki records that succession like any other.

An open bookmark issue resolves by itself when a later operation shows the bookmark unconflicted on the [expected target](appendix-a-glossary.md#expected-bookmark-target). No [repair plan](appendix-a-glossary.md#repair-plan) ever places a bookmark on a commit that is not visible. [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) is offered only while the expected target is visible. [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) first makes the hidden [commit](appendix-a-glossary.md#ext-commit) visible again and only then places the bookmark.

Status must show the relationship between the expected target and the [live head](appendix-a-glossary.md#live-head) (the [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship)):

- `current`: the expected target equals the head, or equals the commit the [checkpoint target](appendix-a-glossary.md#checkpoint-target) rule picks for that head. The second case is an empty, undescribed head, or a run of them, sitting above the expected target;
- `behind`: the head is any other [descendant](appendix-a-glossary.md#ext-ancestor);
- `ahead`: the head is an ancestor;
- `diverged`.

These tests need only a single-parent path between the two commits. The stricter [owned-stack conditions](#v1-owned-stack-contract) below apply to explicit rebases.

A [thread](appendix-a-glossary.md#thread) that reads `ahead` or `diverged` may have no open issue at all. Its exit is still [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target), as [Who may move the bookmark where](#who-may-move-the-bookmark-where) says.

Kiki must not "helpfully" place the bookmark after each jj operation. Tracking a [native successor](appendix-a-glossary.md#native-successor) is not a placement. It never moves the bookmark. It only records where [jj](appendix-a-glossary.md#ext-jj) moved it.

## Creation

[`kk new`](09-commands.md#kk-new) is a [durable](appendix-a-glossary.md#ext-durable) creation [saga](appendix-a-glossary.md#saga). A saga is a multi-step operation with a journal. Like a checklist that survives a power cut, it records each step so a crash never loses track of what was done.

`kk new` creates:

- a [sqlite](appendix-a-glossary.md#ext-sqlite) [thread](appendix-a-glossary.md#thread) row
- a [jj](appendix-a-glossary.md#ext-jj) [workspace](appendix-a-glossary.md#workspace)
- an initial jj working-copy [change](appendix-a-glossary.md#ext-change), plus a [bookmark](appendix-a-glossary.md#bookmark) checkpoint at its exact [commit](appendix-a-glossary.md#ext-commit)
- a [terminal group](appendix-a-glossary.md#terminal-group), one [Rex](appendix-a-glossary.md#rex) session on kiki's [dedicated server](appendix-a-glossary.md#dedicated-rex-server), rooted in the jj workspace
- an `agent` [role pane](appendix-a-glossary.md#role-pane) whose direct [child process](appendix-a-glossary.md#ext-child-process) is the kiki [pane launcher](appendix-a-glossary.md#pane-launcher), which hosts the [harness](appendix-a-glossary.md#harness) process
- a [v1.x](appendix-a-glossary.md#v1-x-polish) `shell` role pane in the same [Rex window](appendix-a-glossary.md#rex-session), when that UI feature is enabled
- a v1.x optional [`ui`](appendix-a-glossary.md#ui-role-pane) role pane, when that UI feature is enabled
- a per-thread [hook](appendix-a-glossary.md#ext-hook) [credential](appendix-a-glossary.md#ext-credential) and hook configuration, installed before the harness can run

### How the saga recovers

The [saga](appendix-a-glossary.md#saga) starts by inserting a `Creating` [thread](appendix-a-glossary.md#thread) row and a step journal.

Every external step and every [compensation](appendix-a-glossary.md#compensation) (undo step) is exactly-once in effect. One of two things makes that true. Either the step itself is safe to repeat, or a journal and a single-claim gate (a check that lets one caller through, once) make a repeat harmless. Terminal provisioning is an example of the second kind.

- On [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) restart, kiki resumes the journal, or compensates completed steps in reverse order.
- A failure becomes `CreateFailed`, and kiki keeps the journal and the diagnostic (the error details).
- Kiki never reports a failed thread as absent merely because best-effort cleanup ran.

### The order of steps

The normative (required) order is:

1. **Allocate identities.** Allocate the stable [thread](appendix-a-glossary.md#thread), [workspace](appendix-a-glossary.md#workspace), and [bookmark](appendix-a-glossary.md#bookmark) identities and the terminal [`provision_id`](13-architecture/schema.md#terminals-and-processes). Persist (save) the exact chosen [base](appendix-a-glossary.md#base) and any follows [anchors](#recorded-anchors).
2. **Create the workspace.** Create the [jj](appendix-a-glossary.md#ext-jj) workspace at that exact base.
3. **Record the head.** Read the new workspace's exact [`@`](appendix-a-glossary.md#ext-working-copy-commit) and persist it as `thread_head_commit_id`. (`jj workspace add` creates the workspace and its initial working-copy commit in one [pinned](13-architecture/op-log-watcher.md#pinned-reads-and-pinned-mutations) command.)
4. **Create the bookmark.** Check for name collisions during [preflight](appendix-a-glossary.md#preflight) and recheck at placement. Prove the chosen local name is absent on the agreed [frontier](appendix-a-glossary.md#operation-frontier). Before calling `jj bookmark create` for the exact initial head, journal the invocation identity (a unique mark for this one run), name, target and starting [operation](appendix-a-glossary.md#ext-operation). Verify that the [attributed](13-architecture/op-log-watcher.md#op-attribution) operation (the one traced to this run) introduced that name, and persist the placement. On retry, only that operation proves this journal created it. A pre-existing name, a competing creation on another head, or ambiguous attribution stops creation. Preserve the foreign bookmark (one this journal did not create) even if it names the same commit. [Compensation](appendix-a-glossary.md#compensation) may remove only a placement still proved to belong to this journal.
   - The bookmark is deliberately created **after** the initial working-copy change, because a bookmark does not follow a later `jj new`.
   - The next [working-copy snapshot](appendix-a-glossary.md#ext-snapshot) rewrites that commit and the bookmark follows it. That is [native successor](appendix-a-glossary.md#native-successor) tracking, not [drift](appendix-a-glossary.md#drift).
5. **Issue the [credential](appendix-a-glossary.md#ext-credential).** Issue the [thread-scoped credential](appendix-a-glossary.md#threadscoped-credential) and install the launch-scoped [harness](appendix-a-glossary.md#harness) configuration.
6. **Provision the [terminal group](appendix-a-glossary.md#terminal-group).** Run the [orphan scan](13-architecture/terminal-runtime.md#orphans) for the thread's workspace path. Then provision the terminal group with the journaled [provisioning protocol](13-architecture/terminal-runtime.md#provisioning).
   - One `session.create` call to Rex names every [role pane](appendix-a-glossary.md#role-pane). The runtime creates all of them or none. The call is still not safe to repeat, because a lost reply may have created a [Rex](appendix-a-glossary.md#rex) session.
   - Every role pane's direct child is a [pane launcher](appendix-a-glossary.md#pane-launcher). It is started by direct [argv](appendix-a-glossary.md#ext-argv) (an exact argument list, not a [shell](appendix-a-glossary.md#ext-shell) command line) with an explicit [working directory](https://en.wikipedia.org/wiki/Working_directory). Rex has no per-terminal [environment](https://en.wikipedia.org/wiki/Environment_variable) option, so the launcher inherits the [dedicated server](appendix-a-glossary.md#dedicated-rex-server)'s environment. It receives the thread's context variables through its gate and sets them for the program it starts.
   - Before a launcher claims its role, it checks that its working directory is the planned one. Rex starts a program in the home directory, with no error, when the requested directory is missing. On a mismatch the launcher claims nothing and exits.
   - Each launcher's report is accepted only after [`kkd`](appendix-a-glossary.md#kkd) verifies its process identity from the OS.
   - Each launcher blocks on its gate. No harness runs yet.
   - A lost reply or a crash here is reconciled from launcher reports and a fresh [snapshot of the terminal server](13-architecture/terminal-runtime.md#observation-and-presentation). It is never repaired by blindly repeating the create call.
7. **Open the launch gate.** Open the [launch gate](appendix-a-glossary.md#launch-gate) as the last external step.
   - The `agent` launcher cannot start the harness until two database [transactions](appendix-a-glossary.md#ext-transaction) have committed.
     - The first accepted exactly one launcher for this provision (this one attempt to create the terminals), recorded its process identity, and marked the [terminal binding](appendix-a-glossary.md#terminal-binding) `Bound`.
     - The second recorded the new [incarnation](appendix-a-glossary.md#incarnation) and activated its one-use gate, which is stored in the database.
   - The thread stays `Creating` during this.
   - The launcher then creates the harness as its [child process](appendix-a-glossary.md#ext-child-process). The child is held until `kkd` has verified and recorded the child's process identity. The launcher then releases it with the already validated settings.
   - The launcher stays alive as the role's supervisor.
   - [`kk-hook`](appendix-a-glossary.md#kk-hook) reports the [ready handshake](appendix-a-glossary.md#ready-handshake) from the harness's [session-start](13-architecture/harness-adapter.md#the-session-start-hook) event.
   - `harness_started_at` was recorded when the child was verified. The handshake transaction re-reads the launcher's identity and the [server instance](appendix-a-glossary.md#server-instance), records readiness, completes the [saga](appendix-a-glossary.md#saga), and moves the thread to `Active`.
   - A start or handshake failure becomes `CreateFailed`. So does a launch that reaches no ready handshake within [`[timeouts] ready_handshake`](11-configuration.md#timeout-keys).
   - Kiki may crash while the authorized process exists but before the handshake. The recorded [process](appendix-a-glossary.md#ext-process) identities then let restart recovery adopt or terminate exactly that process.
   - Recovery never infers success from an activated gate, a Rex reply, or a visible [pane](appendix-a-glossary.md#ext-pane).

### When a step fails

If a step fails, kiki records the error before attempting reverse-order [compensation](appendix-a-glossary.md#compensation).

Automatic compensation may close the provisioned group and remove the new [workspace](appendix-a-glossary.md#workspace) only while all three of these hold:

- the [launch gate](appendix-a-glossary.md#launch-gate) was never activated;
- [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor) shows the group holds nothing but kiki's own blocked [launchers](appendix-a-glossary.md#pane-launcher);
- the workspace still equals its initial [materialization](appendix-a-glossary.md#materialization).

Things change once a [harness](appendix-a-glossary.md#harness) may have run, or the human has opened a [pane](appendix-a-glossary.md#ext-pane) in the visible `Creating` group. The [saga](appendix-a-glossary.md#saga) then stops in `CreateFailed` with every [projection](appendix-a-glossary.md#projection) intact. Cleanup is the approved [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create) [repair plan](appendix-a-glossary.md#repair-plan), which uses the close machinery. A failed reopen's counterpart is [`cleanup-failed-reopen`](appendix-a-glossary.md#cleanup-failed-reopen).

[`kk repair`](09-commands.md#kk-repair) applies that plan. `CreateFailed` has no retry plan: nothing resumes a failed creation into `Active`. `cleanup-failed-create` is the only repair plan, and it ends the [thread](appendix-a-glossary.md#thread) as `Destroyed`. Once [`kk thread destroy`](09-commands.md#kk-thread-destroy) ships, destroy is also possible. After that, `kk new` is run again. `kk repair` may also resume a cleanup that stopped part way, from the recorded step. It never infers completion from the mere presence or absence of one projection.

### Options and results

When run inside an existing [thread](appendix-a-glossary.md#thread), [`kk new`](09-commands.md#kk-new) [follows](appendix-a-glossary.md#follows) the current thread by default. `--no-follow` suppresses that default. `--follows <parent>` selects an explicit parent. A request to follow is refused, with that reason, when the new thread's [harness](appendix-a-glossary.md#harness) failed its [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) proof (see [Cascade](05-cascade.md#creating-a-follows-edge)).

Successful creation leaves all required v1 [projections](appendix-a-glossary.md#projection) and an `Active` row. Unsuccessful creation leaves a `CreateFailed` row that [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create) can clean up, even when [compensation](appendix-a-glossary.md#compensation) removed every external projection. It is not retried; `kk new` is run again. This is a [saga](appendix-a-glossary.md#saga) guarantee, not cross-system [atomicity](appendix-a-glossary.md#ext-atomic).

`kk new [<name>]` takes an optional name. In the [acceptance slice](appendix-a-glossary.md#acceptance-slice), a thread created without a name is called `unnamed-<short-hex>`, even when it has an [initial prompt](appendix-a-glossary.md#ext-prompt). Deriving a placeholder name from the prompt is [v1.x](appendix-a-glossary.md#v1-x-polish) work. The placeholder is kiki-owned metadata and follows the [metadata ownership rules](08-metadata.md#ownership-ledger).

`kk new --harness <name>` selects the harness for the thread. v1 accepts `claude-code` and `codex`. An unsupported harness name returns a clear error.

The follows graph is a [DAG](appendix-a-glossary.md#ext-dag): a [graph with no cycles](https://en.wikipedia.org/wiki/Directed_acyclic_graph). kiki rejects a [follows edge](appendix-a-glossary.md#follows-edge) that would introduce a cycle.

### Recorded anchors

Creating a [thread](appendix-a-glossary.md#thread) records its exact [owned-stack base](appendix-a-glossary.md#owned-stack-base). Creating a [follows edge](appendix-a-glossary.md#follows-edge) also records the parent's exact [`thread_head_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle). That value is used as the child's initial [synchronized base](appendix-a-glossary.md#synchronized-base).

The owned-stack base stays on the thread when a follows edge is [detached](#detach-checkpoint). It advances only when a completed reconciliation records a new synchronized base.

Those anchors (saved reference points) let later [classification](05-cascade.md#classification), which reads the repository at one exact [operation](appendix-a-glossary.md#ext-operation), tell three cases apart:

- jj-native [successor](appendix-a-glossary.md#native-successor) evolution (jj itself rewrote the commit);
- a new live parent head that requires an explicit advance;
- [topology](appendix-a-glossary.md#ext-topology) divergence (a changed history shape) from outside kiki.

[Bookmark](appendix-a-glossary.md#bookmark) names remain handles (names for people to use), not synchronization targets. Every [reconciliation](appendix-a-glossary.md#cascade-reconciliation) pins exact [commit](appendix-a-glossary.md#ext-commit) and operation ids before it starts.

### V1 owned-stack contract

An [owned stack](appendix-a-glossary.md#owned-stack) is the set of revisions a [thread](appendix-a-glossary.md#thread) owns. It is strictly the single-parent linear chain that runs from just after the exact [synchronized base](appendix-a-glossary.md#synchronized-base) through the thread's exact [live head](appendix-a-glossary.md#live-head).

Immediately before an explicit [parent advance](appendix-a-glossary.md#parentadvance) (moving the stack onto the parent's new head), kiki proves all of the following:

- the recorded base is an [ancestor](appendix-a-glossary.md#ext-ancestor) of the live head;
- exactly one child of that base sits on the path to the head;
- every revision on the path has exactly one parent and one successor on the path, except at the two ends;
- every descendant outside the path is accounted for by a valid registered follows child and its own linear chain.

[Merge commits](appendix-a-glossary.md#ext-merge), multiple candidate roots, [conflicts](appendix-a-glossary.md#ext-conflict), or descendants outside the registered follows graph make the [topology](appendix-a-glossary.md#ext-topology) ambiguous. Kiki records [`TopologyDiverged`](appendix-a-glossary.md#topologydiverged). It does not make up an owned [revset](https://docs.jj-vcs.dev/latest/revsets/) (a [jj](appendix-a-glossary.md#ext-jj) expression selecting a set of revisions) and does not attempt a [rebase](appendix-a-glossary.md#ext-rebase). The rebase source is the exact validated chain, never an open-ended descendants revset.

V1 ownership is deliberately structural: it depends only on the shape of the chain. Every revision on that exact validated chain is part of the thread's owned stack. Kiki does not persist or infer a separate “root change” identity.

- So a revision that someone else inserts in line on the path is included.
- A user who does not want later follows reconciliation to move that chain must [detach](#detach-checkpoint) before introducing such topology.
- Split, [squash](appendix-a-glossary.md#ext-squash), and abandon need no update to a list of members. They either leave one valid chain or cause validation to report an error.

Users may [spawn](appendix-a-glossary.md#ext-fork) any number of sibling threads. v1 does not rate-limit human-created threads.

## Workspace layout

Each [thread](appendix-a-glossary.md#thread)'s [jj](appendix-a-glossary.md#ext-jj) [workspace](appendix-a-glossary.md#workspace) lives on disk as a sibling of the registered repo. The default path is `<parent>/<repo>-kiki-<slug>/`:

- `<parent>` is the directory containing the repo;
- `<repo>` is the repo's directory name;
- `<slug>` is the thread's [bookmark](appendix-a-glossary.md#bookmark) slug.

So a thread `cascade-recovery` in `~/code/kiki` [materializes](appendix-a-glossary.md#materialization) at `~/code/kiki-kiki-cascade-recovery/`.

You can override this default via `[paths] workspaces_root` (see [Configuration](11-configuration.md#path-keys)). When set, kiki uses `<workspaces_root>/<repo>-kiki-<slug>/`.

Sibling-of-repo is the default for two reasons. It matches the way people naturally type `jj workspace add ../<name>`. And it keeps the workspace discoverable next to the repo without nesting one [working copy](appendix-a-glossary.md#ext-working-copy) inside another.

Per-thread files live in these places:

- **[Hook](appendix-a-glossary.md#ext-hook) [credential](appendix-a-glossary.md#ext-credential).** `~/.config/kiki/repos/<repo_id>/credentials/<thread_id>`, with mode [`0600`](appendix-a-glossary.md#ext-file-permissions) ([readable only by the owning user](https://en.wikipedia.org/wiki/File-system_permissions)).
- **Launch-scoped [harness](appendix-a-glossary.md#harness) settings.** Under `~/.config/kiki/repos/<repo_id>/harness/<thread_id>/`. This is [Claude Code](appendix-a-glossary.md#ext-claude-code)'s generated settings file or [Codex](appendix-a-glossary.md#ext-codex)'s generated `CODEX_HOME`.
- **Client error logs.** `~/.config/kiki/repos/<repo_id>/errors/<thread_id>.log`.

Two rules limit what kiki writes inside a workspace:

- If the Claude Code [adapter](appendix-a-glossary.md#ext-adapter) cannot use isolated launch settings, it may merge a hash-owned fragment (text whose [hash](appendix-a-glossary.md#ext-hash) kiki recorded, so kiki can recognize it) into `<workspace>/.claude/settings.local.json`. It stores the prior bytes and restoration metadata outside the workspace. It never writes tracked `<workspace>/.claude/settings.json`.
- The Codex adapter never writes anything under `<workspace>/.codex/`.

## Workspace isolation

Giving each thread its own [workspace](appendix-a-glossary.md#workspace) prevents accidental file interference during normal cooperative use. They do not prevent a same-[UID](appendix-a-glossary.md#ext-uid) process (one running as the same OS user) from reading or writing sibling workspaces, `~/.config/kiki`, or shared [jj](appendix-a-glossary.md#ext-jj) repository state.

All workspaces share jj repository state. So a rewrite of an [ancestor](appendix-a-glossary.md#ext-ancestor) commit in one workspace may immediately evolve (rewrite to match) another [thread](appendix-a-glossary.md#thread)'s recorded [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit). That other workspace's files stay [stale](https://docs.jj-vcs.dev/latest/working-copy/) in the meantime. This is expected.

Kiki surfaces the thread as [cascade](appendix-a-glossary.md#cascade-reconciliation)-pending (an update is waiting). It first [probes](appendix-a-glossary.md#workspaceprobe) for unsnapshotted edits (file changes jj has not yet recorded). It then [materializes](appendix-a-glossary.md#materialization) the thread's current evolved jj state at the managed [agent](appendix-a-glossary.md#ext-agent)'s next [safe boundary](appendix-a-glossary.md#safe-boundary). See [Cascade](05-cascade.md).

## Detach checkpoint

[`kk thread detach [<thread>]`](09-commands.md#kk-thread-detach) makes a [following](appendix-a-glossary.md#follows) [thread](appendix-a-glossary.md#thread) independent. With no argument it acts on the [contextual thread](09-commands.md#context-resolution) (the one the command is run in). It is a journaled [checkpoint](#what-a-checkpoint-does) operation, not a bare edge deletion. Under the thread's [lifecycle lock](appendix-a-glossary.md#lifecycle-lock) it:

1. synchronously (before going on) advances the repository [watcher](appendix-a-glossary.md#op-log-watcher) to the complete current [operation frontier](appendix-a-glossary.md#operation-frontier) (jj's newest operations) and pins the resulting view;
2. compares the parent's exact head in that view with the edge's [last synchronized base](appendix-a-glossary.md#synchronized-base), and creates any missing reconciliation [intent](appendix-a-glossary.md#intent);
3. requires every resulting or already-pending transition to be reconciled first. Pending parent work is discarded only with `--discard-pending`, which needs a [one-shot approval](04-authority.md#policyapproval);
4. checkpoints the child, in four parts:
   - it requires a clean, freshly verified [workspace](appendix-a-glossary.md#workspace) and names any preparation the caller needs;
   - it reads the child's exact [live head](appendix-a-glossary.md#live-head) from the resulting pinned view;
   - it validates the single-parent path from its base;
   - it checkpoints its [bookmark](appendix-a-glossary.md#bookmark) to the [checkpoint target](appendix-a-glossary.md#checkpoint-target) for that head, without [snapshotting](appendix-a-glossary.md#ext-snapshot) the [working copy](appendix-a-glossary.md#ext-working-copy);
5. deletes the [follows edge](appendix-a-glossary.md#follows-edge) only after the checkpoint is verified, while keeping the child's exact [owned-stack base](appendix-a-glossary.md#owned-stack-base) anchor for later status, reopen, and destroy safety.

The checkpoint and the edge deletion are separate effects: one external, one in the database. So the [lifecycle journal](appendix-a-glossary.md#lifecycle-journal) makes both [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat).

Suppose kiki crashes after the bookmark move but before the edge deletion. Recovery retries the exact same checkpoint and then removes the edge. It never assumes that the absence of a pending intent proves that the watcher had caught up.

## Close

[`kk close`](09-commands.md#kk-close) archives a [thread](appendix-a-glossary.md#thread) without deleting tracked [jj](appendix-a-glossary.md#ext-jj) work.

Close has to be careful because it deletes a directory. A [process](appendix-a-glossary.md#ext-process) that is still running could write a file there after kiki looked. So close first pauses every process in the thread's [terminal group](appendix-a-glossary.md#terminal-group), checks the files several times, and deletes only when every check agrees.

### The two phases

Close runs in two journaled phases.

**1. [Preflight](appendix-a-glossary.md#preflight)** observes the [repo](appendix-a-glossary.md#ext-repository) and [workspace](appendix-a-glossary.md#workspace) without changing either. It does these things:

- It catches up the [watcher](appendix-a-glossary.md#op-log-watcher) using [pinned reads](appendix-a-glossary.md#pinned-read) of the complete [frontier](appendix-a-glossary.md#operation-frontier). If the [heads](appendix-a-glossary.md#ext-head) need [integration](appendix-a-glossary.md#deliberate-integration) (merging), preflight stops and reports it.
- It classifies the closing [thread](appendix-a-glossary.md#thread)'s link to its own parent and every link from a child. It records the exact frontier, the edge identities, and the pending [intent](appendix-a-glossary.md#intent) IDs in the proposed plan. Pending work must finish through its normal protocol, or the caller must explicitly request an eligible discard.
- It requires [agent quiescence](appendix-a-glossary.md#agent-quiescence) where the [harness adapter](appendix-a-glossary.md#ext-adapter) can prove it. If the [agent](appendix-a-glossary.md#ext-agent) is working, preflight says so and stops. The caller then waits and runs the close again. A person can also interrupt the agent in its [pane](appendix-a-glossary.md#ext-pane), and a script can wait with [`kk wait --for quiescent`](09-commands.md#kk-wait).
- For a [harness](appendix-a-glossary.md#harness) version that cannot prove quiescence, preflight proceeds. It warns that a working agent will make the [approval drift](appendix-a-glossary.md#approval-drift).
- It requires a clean pinned head (a head fixed to one operation, with no unrecorded edits) for every checkpoint the plan covers. It reports any workspace needing separate preparation.
- It inventories loss-sensitive files, every [process](appendix-a-glossary.md#ext-process) in the [terminal group](appendix-a-glossary.md#terminal-group), and every other [holder](appendix-a-glossary.md#holder) of the workspace.
- It then produces the exact [close-plan fingerprint](appendix-a-glossary.md#close-plan-fingerprint) that is presented for [one-shot approval](04-authority.md#policyapproval).

**2. Commit** does the work, in this order:

1. **Freeze.** It [freezes](appendix-a-glossary.md#freeze) (pauses) every process in the terminal group and establishes the [process quiescence proof](appendix-a-glossary.md#process-quiescence-proof).
2. **Post-freeze recheck.** It repeats the frontier refresh and the checks that prevent lost work, against the frozen workspace (the [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck)).
3. **Holder scan.** It scans for [holders](appendix-a-glossary.md#holder) of the workspace outside the frozen set.
4. **Checkpoint.** It checkpoints the parent [bookmark](appendix-a-glossary.md#bookmark) to the exact approved [checkpoint target](appendix-a-glossary.md#checkpoint-target).
5. **Settle [follows links](appendix-a-glossary.md#follows-edge).** It carries out the approved child checkpoints and detaches. It ends the closing thread's own live subscription (its link to its parent). It journals the exact edge and intent outcomes.
6. **Final proof.** It runs the [final proof](appendix-a-glossary.md#final-proof). Nothing is terminated before it.
7. **Kiki-side termination with [verified exit](appendix-a-glossary.md#verified-exit).** Kiki itself terminates the frozen processes while they are still stopped, and verifies their exit.
8. **Terminal-container close request.** It asks the runtime to close the terminal group, with [Rex](appendix-a-glossary.md#rex)'s `session.destroy`. This is cleanup, not the step that ends the processes.
9. **Post-exit filesystem recheck.** It rechecks the filesystem.
10. **Workspace forget.** It forgets the [jj](appendix-a-glossary.md#ext-jj) workspace (removes jj's record of it).
11. **Directory delete.** It deletes the [materialized](appendix-a-glossary.md#materialization) workspace directory and marks the thread closed.

This one list is the order for every close. [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal) uses the same list, preceded by its own preflight inventory and approval.

The sections below give the rules for each part.

### The approval and its fingerprint

Entering [`CloseCommit`](#lifecycle-states) [claims](04-authority.md#claiming-an-approval) the approval and, in the same [atomic](appendix-a-glossary.md#ext-atomic) step, creates a [durable](appendix-a-glossary.md#ext-durable) record of the lifecycle operation, containing the approved [plan fingerprint](appendix-a-glossary.md#close-plan-fingerprint). This happens before any process is [frozen](appendix-a-glossary.md#freeze).

The [fingerprint](https://en.wikipedia.org/wiki/Cryptographic_hash_function) covers:

- the exact [thread head](appendix-a-glossary.md#thread-head);
- the operation evidence relevant to this [thread](appendix-a-glossary.md#thread) and its child edges;
- the [workspace](appendix-a-glossary.md#workspace) state: its inventory (file list) and byte fingerprint;
- the set of terminal containers the plan lists;
- the identity of each role's [pane launcher](appendix-a-glossary.md#pane-launcher);
- the set of [holders](appendix-a-glossary.md#holder) outside those containers, with any holders the caller accepts by name with `--accept-holder <pid>` (see [accepted holder](appendix-a-glossary.md#accepted-holder));
- the expected [projections](appendix-a-glossary.md#projection);
- the children: every [child-edge](appendix-a-glossary.md#follows-edge) decision;
- the [checkpoint target](appendix-a-glossary.md#checkpoint-target);
- the security-relevant flags.

The fingerprint does not cover the list of [processes](appendix-a-glossary.md#ext-process) inside each container. Those processes are covered by container scope instead. The plan card (the plan as shown to the approver) says that the approval covers every process in the listed containers, and kiki records the exact processes at freeze time. Suppose a process joins a listed container between [preflight](appendix-a-glossary.md#preflight) and the freeze. It is covered, and it is terminated under that container-scope statement. It is not [drift](appendix-a-glossary.md#approval-drift).

Unrelated operations elsewhere in the repo do not invalidate the fingerprint merely because the global [frontier](appendix-a-glossary.md#operation-frontier) changed. The [synchronous refresh](appendix-a-glossary.md#refreshtofrontier) determines whether they changed any plan input.

### Freezing the processes

Freezing covers every [process](appendix-a-glossary.md#ext-process) in the [terminal group](appendix-a-glossary.md#terminal-group), not just the [agent](appendix-a-glossary.md#ext-agent) [pane](appendix-a-glossary.md#ext-pane)'s foreground [process group](https://en.wikipedia.org/wiki/Process_group). It covers [`user` panes](appendix-a-glossary.md#user-pane) the same as [role panes](appendix-a-glossary.md#role-pane). That includes extra windows, blocks (terminals) that sit outside any window, floating layers, and a window that someone moved into the [thread](appendix-a-glossary.md#thread)'s [Rex](appendix-a-glossary.md#rex) session.

The proof belongs to [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor), which reads the [OS](appendix-a-glossary.md#ext-os). The terminal runtime contributes only the list of pane root processes. Its replies prove nothing.

The supervisor works in this order:

1. It records every pane root and every process identity kiki recorded for the [binding](appendix-a-glossary.md#terminal-binding), as `(pid, start_time, session_id, process_group_id)`.
2. It records each process's prior stop state before [signalling](<https://en.wikipedia.org/wiki/Signal_(IPC)>) it.
3. It stops the known members.
4. It repeatedly discovers and stops new [descendants](appendix-a-glossary.md#ext-child-process) (child processes, their children, and so on), [session](appendix-a-glossary.md#ext-session) members, and process-group members. Discovery may grow the set on every round.
5. The proof holds only when two consecutive complete samples are identical and every member is observed stopped. The set must stop changing within [`[timeouts] freeze_stabilize`](11-configuration.md#timeout-keys), or the result is `Unknown`.
6. Kiki then lists same-[UID](appendix-a-glossary.md#ext-uid) processes whose [cwd](https://en.wikipedia.org/wiki/Working_directory), root, mapped file, or open [file descriptor](https://en.wikipedia.org/wiki/File_descriptor) refers to the [workspace](appendix-a-glossary.md#workspace). Any [holder](appendix-a-glossary.md#holder) (such a process) outside the proven-frozen set makes [quiescence](appendix-a-glossary.md#process-quiescence-proof) `Unknown`.
7. Kiki arms (starts) a filesystem watch, which reports file changes. It stays armed through the checkpoint and the child work.

#### Fencing the terminal

The terminal server is itself a parent that can start a new process in the [group](appendix-a-glossary.md#terminal-group) at any moment. A user splitting a [pane](appendix-a-glossary.md#ext-pane) is enough. Kiki therefore guards against terminal changes until the freeze ends:

- Where the runtime offers a [mutation fence](appendix-a-glossary.md#mutation-fence) (a guard that blocks such changes), kiki uses it. [Rex](appendix-a-glossary.md#rex) offers none in the supported version.
- Otherwise kiki records the group's layout revision (a number that changes with the layout) and its full block list with the [frozen set](appendix-a-glossary.md#frozen-set). It reads them again afterwards and treats any change as [drift](appendix-a-glossary.md#approval-drift). The block list matters because a block created outside any window does not change the layout revision.

#### What counts as drift

Any of these takes the [verified-resume](appendix-a-glossary.md#verified-resume) path when the [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck) or the final proof finds it:

- a filesystem event;
- [fingerprint](appendix-a-glossary.md#ext-hash) drift;
- a membership change;
- a new [holder](appendix-a-glossary.md#holder);
- a terminal change.

A **membership change** means one of three things: the set of containers ([Rex](appendix-a-glossary.md#rex) sessions) changed, a role [launcher](appendix-a-glossary.md#pane-launcher)'s identity changed, or the holders outside the listed containers changed. Before the freeze, a new process inside a listed container is not a membership change. After the freeze, each listed container must hold exactly the [processes](appendix-a-glossary.md#ext-process) recorded at freeze.

Two limits apply:

- A process may detach from every tracked relationship and acquire the [workspace](appendix-a-glossary.md#workspace) only after those proofs. That case is outside the documented guarantee, which is [cooperative](02-invariants.md#workspaces-are-cooperative-isolation) and is not security.
- A [supervisor](appendix-a-glossary.md#processsupervisor) that cannot list identities and open holders, reach a fixed point, or prove stopped state returns `Unknown` and may not delete the workspace.

The full algorithm is in [Terminal runtime · Process supervision](13-architecture/terminal-runtime.md#process-supervision).

### The post-freeze recheck

The [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck) binds its decision to the exact approved [fingerprint](appendix-a-glossary.md#ext-hash). “Still safe, but different” is [approval drift](appendix-a-glossary.md#approval-drift), not permission to improvise.

On drift, kiki does the following:

1. It resumes the [processes](appendix-a-glossary.md#ext-process) that were running before the freeze. It leaves processes that were already stopped untouched.
2. It verifies three things:
   - every member still has its recorded identity;
   - the [terminal group](appendix-a-glossary.md#terminal-group) still has every [role pane](appendix-a-glossary.md#role-pane) that was live at freeze time;
   - the [agent](appendix-a-glossary.md#ext-agent) [launcher](appendix-a-glossary.md#pane-launcher) answers.
3. It returns to `Active` with the original verified [binding](appendix-a-glossary.md#terminal-binding). It checks prior readiness when that applies, and it keeps `Crashed` if the [harness](appendix-a-glossary.md#harness) had already exited. A reused [PID](appendix-a-glossary.md#ext-process) (process id) with a different start time fails the proof.
4. It presents a fresh plan for a new approval.

The set of roles that had already ended before the freeze is part of the frozen record. [Verified resume](appendix-a-glossary.md#verified-resume) proves only the roles that were live at freeze time. So a [pane](appendix-a-glossary.md#ext-pane) the user closed earlier does not fail the resume.

An unsafe or indeterminate (unclear) recheck follows the same verified-resume path. So does any single step that runs longer than [`[timeouts] frozen_step`](11-configuration.md#timeout-keys) while the processes are frozen, as long as termination has not begun.

If resume fails, or kiki cannot prove restoration, the [workspace](appendix-a-glossary.md#workspace) remains present and the lifecycle becomes [`CloseFailed`](#lifecycle-states). A dead or partially resumed terminal group must never be labeled `Active`.

The exit from `CloseFailed` is the [`retry-close`](appendix-a-glossary.md#retry-close) [repair plan](appendix-a-glossary.md#repair-plan). It continues the same close journal from its recorded step:

- When the close stopped before a valid final proof, it retries the verified resume. The [thread](appendix-a-glossary.md#thread) returns to `Active` only when that resume is proved.
- Otherwise it re-proves the [frozen set](appendix-a-glossary.md#frozen-set) and the approved fingerprint and carries the close forward to `Closed`.

### Checkpoint, child work, and the final proof

After the exact post-freeze recheck succeeds, kiki records it and runs the [holder scan](appendix-a-glossary.md#holder). It then checkpoints the parent [bookmark](appendix-a-glossary.md#bookmark) to the approved [checkpoint target](appendix-a-glossary.md#checkpoint-target), using the [exact-commit move that takes no snapshot](#what-a-checkpoint-does). On entering `Closed`, the archived [`thread_head_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle) is that target, so the two are equal.

While the parent stays frozen, each automatic child checkpoint/detach applies the approved result of the synchronous protocol in [Detach checkpoint](#detach-checkpoint). Each one verifies the [edge](appendix-a-glossary.md#follows-edge) deletion.

The closing [thread](appendix-a-glossary.md#thread) and every affected child need a clean pinned head at approval. A new tracked edit invalidates the plan. Kiki releases the [locks](appendix-a-glossary.md#ext-lock) before the caller prepares the affected [workspace](appendix-a-glossary.md#workspace) and begins a fresh close.

Kiki then runs the **[final proof](appendix-a-glossary.md#final-proof)**. It runs immediately before the first step that cannot be resumed from. The final proof checks:

- process membership, as defined below;
- the generation of the armed [filesystem watch](#freezing-the-processes);
- the workspace [fingerprint](appendix-a-glossary.md#ext-hash);
- the external-holder set;
- the [terminal group](appendix-a-glossary.md#terminal-group)'s [pane](appendix-a-glossary.md#ext-pane) set.

The final proof also does three more things:

- It re-asserts that every member is still stopped.
- It confirms from a fresh observation that each listed terminal container still holds the recorded [launcher](appendix-a-glossary.md#pane-launcher), if it had one, and exactly the [processes](appendix-a-glossary.md#ext-process) recorded at freeze.
- It journals the filesystem generation and fingerprint it saw.

### Ending the frozen processes

Only after every child step and that final proof succeed does kiki end the frozen [processes](appendix-a-glossary.md#ext-process). It does so itself.

The reason is this. A stopped process cannot act on a [hangup](<https://en.wikipedia.org/wiki/Signal_(IPC)>) (the signal sent when its terminal closes), and a hangup can wake it. A process that woke with a handler could write after the final proof. So kiki does not let the terminal's close be what ends them.

Kiki takes each frozen identity in turn and:

1. confirms it is still stopped and still the recorded process;
2. kills it;
3. verifies it is gone, waiting up to [`[timeouts] verified_exit`](11-configuration.md#timeout-keys).

It then asks the runtime to close the [terminal group](appendix-a-glossary.md#terminal-group), with [Rex](appendix-a-glossary.md#rex)'s `session.destroy`. That request is cleanup. Its reply is a request acknowledgement, not an outcome. Rex sends its own hangup when it destroys a [Rex session](appendix-a-glossary.md#rex-session), but it gives no receipt, and a process that moved to its own [OS session](appendix-a-glossary.md#ext-session) survives it. See [verified exit](appendix-a-glossary.md#verified-exit).

The approval covers every process in the listed terminal containers at freeze time, and the rendered plan says so beside the [preflight](appendix-a-glossary.md#preflight) inventory. A process that joined a listed container between preflight and the freeze is covered, not [drift](appendix-a-glossary.md#approval-drift).

### The post-exit recheck and deletion

Last, the [post-exit filesystem recheck](appendix-a-glossary.md#post-exit-filesystem-recheck) confirms that the [workspace](appendix-a-glossary.md#workspace)'s generation and [fingerprint](appendix-a-glossary.md#ext-hash) still equal the values the final proof journaled. The [holder scan](appendix-a-glossary.md#holder) runs once more.

Kiki forgets the [jj](appendix-a-glossary.md#ext-jj) workspace and deletes its directory only after all three of these hold:

- every frozen identity is verified gone;
- the recheck matches;
- no holder remains other than those the approved plan accepted by name.

Otherwise the files stay and the lifecycle becomes [`CloseFailed`](#lifecycle-states).

### Failures during commit

**A child checkpoint/detach failure** happens before the [terminal group](appendix-a-glossary.md#terminal-group) is closed.

- Kiki [compensates](appendix-a-glossary.md#compensation) (undoes) the deletion of an [edge](appendix-a-glossary.md#follows-edge) only when the exact [topology](appendix-a-glossary.md#ext-topology) from before the detach can still be restored.
- It resumes the parent's prior process states.
- It returns `Active` only after proving both restoration and a usable terminal group with a responsive (answering) [agent](appendix-a-glossary.md#ext-agent) [launcher](appendix-a-glossary.md#pane-launcher).
- If an edge cannot be restored exactly, or resume cannot be proved, the parent remains frozen with its [workspace](appendix-a-glossary.md#workspace) present and becomes [`CloseFailed`](#lifecycle-states). It is never left dead.

**A failure after termination has begun** likewise becomes `CloseFailed`. This covers a failure while verifying exit, requesting the group close, rechecking the files, forgetting, or deleting. It also covers a step that runs past its time limit. Once termination has begun, kiki never resumes the [processes](appendix-a-glossary.md#ext-process). Completed steps are recorded and remaining data is preserved where possible.

### Recovery after a daemon restart

On [daemon](appendix-a-glossary.md#ext-daemon) restart, [`CloseCommit`](#lifecycle-states) recovery consults the [journal](appendix-a-glossary.md#lifecycle-journal). What it does depends on how far the close got:

- **Before a valid [final proof](appendix-a-glossary.md#final-proof).** It attempts a [verified resume](appendix-a-glossary.md#verified-resume).
- **After a valid final proof.** It validates again the frozen process set, the approved [fingerprint](appendix-a-glossary.md#ext-hash), and the child-step journal, or it stops in `CloseFailed`.
- **After termination has begun.** It re-runs exit verification. It re-reads the [workspace](appendix-a-glossary.md#workspace) fingerprint against the journaled value, because the filesystem watch does not survive a crash. It then completes the [idempotent](appendix-a-glossary.md#ext-idempotent) forget/delete sequence.

Three more rules apply:

- A crash in the middle of a freeze is recovered from the write-ahead [process rows](13-architecture/schema.md#terminals-and-processes). Every [process](appendix-a-glossary.md#ext-process) kiki stopped is on record and is resumed. ([Write-ahead](https://en.wikipedia.org/wiki/Write-ahead_logging) means the row is written before the action.)
- If the terminal server itself restarted while the [thread](appendix-a-glossary.md#thread) was in `CloseCommit`, the [frozen set](appendix-a-glossary.md#frozen-set) is checked against the [OS](appendix-a-glossary.md#ext-os) by recorded identity, never against whatever the restarted server shows.
- Recovery never guesses `Active` from a leftover directory or a visible [pane](appendix-a-glossary.md#ext-pane).

### Settings files and other leftovers

Launch-scoped [harness](appendix-a-glossary.md#harness) settings live outside the [workspace](appendix-a-glossary.md#workspace) and cannot block close by themselves. That includes a [Codex](appendix-a-glossary.md#ext-codex) thread's generated `CODEX_HOME`.

- If the [Claude Code](appendix-a-glossary.md#ext-claude-code) [adapter](appendix-a-glossary.md#ext-adapter) had to merge kiki's fragment into `<workspace>/.claude/settings.local.json`, close may remove or restore only that hash-owned fragment (the one whose [hash](appendix-a-glossary.md#ext-hash) kiki recorded).
- A file changed since installation belongs to the user, so close stops for repair.
- Kiki never writes or allowlists tracked `<workspace>/.claude/settings.json`, and it never touches `<workspace>/.codex/`.
- The [hook](appendix-a-glossary.md#ext-hook) [credential](appendix-a-glossary.md#ext-credential) and the per-thread error log live under `~/.config/kiki/repos/<repo_id>/`. They are revoked or removed independently.
- User-created untracked or ignored files that would be deleted still require explicit handling (see [loss inventory](appendix-a-glossary.md#loss-inventory)).

### Pull requests and child threads

Plain [`kk close`](09-commands.md#kk-close) leaves any open [PR](appendix-a-glossary.md#ext-pull-request) untouched. `kk close --discard-pr` is the explicit PR-closing path.

Close ends every live [follows link](appendix-a-glossary.md#follows-edge) touching the closing [thread](appendix-a-glossary.md#thread). If B follows A, include B's incoming [transition](appendix-a-glossary.md#base-transition) and any [materialized](appendix-a-glossary.md#materialization) but unacknowledged [delivery](05-cascade.md#delivery-protocol) in B's close plan.

Kiki waits outside the [lifecycle lock](appendix-a-glossary.md#lifecycle-lock) for normal reconciliation and delivery. `--discard-pending` may mark an exact `Detected` [intent](appendix-a-glossary.md#sync-intent) `Superseded` (replaced) only before a [barrier](appendix-a-glossary.md#delivery-barrier) is bound or files change. Kiki records the close approval and the discard reason. A materialized delivery must finish its normal protocol or its existing eligible repair before close proceeds. [Recovery bundles](appendix-a-glossary.md#recovery-bundle) and unresolved edit loss still block close.

Kiki acquires ancestor [locks](appendix-a-glossary.md#ext-lock) (those of the threads this one follows) first, then the closing thread and each affected child. (See [Locks and their order](02-invariants.md#locks-and-their-order).) After the [freeze](appendix-a-glossary.md#freeze), it rechecks the [frontier](appendix-a-glossary.md#operation-frontier) before cutting the edges. A new relevant transition requires a fresh plan. Kiki journals the cut at that frontier. It keeps the [owned-stack base](appendix-a-glossary.md#owned-stack-base) and former parent for history and navigation, and it deletes the settled edge (one whose work is done). Recovery replays that cut once. A [rollback](appendix-a-glossary.md#ext-rollback) before termination must restore the exact edges and pending outcomes or enter `CloseFailed`.

Children of a closed thread auto-[detach](#detach-checkpoint), with notification. [Preflight](appendix-a-glossary.md#preflight) and the [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck) both do the following:

1. synchronously (before going on) process the complete current op frontier;
2. compare the parent's exact [live head](appendix-a-glossary.md#live-head) with every edge's [last synchronized base](appendix-a-glossary.md#synchronized-base);
3. create any missing intent.

Every resulting transition must be reconciled or explicitly discarded as part of the approved plan. Auto-detach must not silently erase a parent change merely because the [watcher](appendix-a-glossary.md#op-log-watcher) was late and had not recorded it yet.

Close preserves tracked work and does not silently delete local files that [jj](appendix-a-glossary.md#ext-jj) does not track.

### What close removes from the terminal

After the frozen-workspace proof succeeds, close removes the entire [terminal group](appendix-a-glossary.md#terminal-group). Every [pane](appendix-a-glossary.md#ext-pane) goes with it:

- the [agent](appendix-a-glossary.md#ext-agent) pane;
- the [shell pane](appendix-a-glossary.md#shell-pane);
- the optional [`ui`](appendix-a-glossary.md#ui-role-pane) pane;
- any extra panes or windows the user added to the group or moved into it.

Any [process](appendix-a-glossary.md#ext-process) running in the shell pane dies alongside the agent. Examples are a long test, a `tail -f`, or a debugger. Long-running work that needs to outlive `kk close` belongs outside the [thread](appendix-a-glossary.md#thread)'s terminal group.

A `kk close` typed inside the group it closes is itself a member of the [frozen set](appendix-a-glossary.md#frozen-set). That is safe. The approval was [claimed](04-authority.md#claiming-an-approval) and the journal written before the freeze, and the [daemon](appendix-a-glossary.md#ext-daemon) needs nothing more from that process.

- On an aborted close, it resumes with everything else and reports the outcome.
- On a completed close, it ends with the group, and `kk ls` and the journal carry the result.

After close, when `kk close` ran outside the closed group, the invoking client moves to the parent thread's terminal group. This happens when that thread is `Active` with a bound terminal group. It uses the same [caller-local](appendix-a-glossary.md#caller-local-focus) navigation as [`kk switch`](09-commands.md#kk-switch). Every other [kiki client](appendix-a-glossary.md#kiki-client) that was viewing the closed group sees that the group is gone and chooses its own next view. Kiki does not steer those clients, and it never moves a [Rex app](appendix-a-glossary.md#rex-app).

### The close flow as a diagram

```mermaid
flowchart TD
    A[kk close requested] --> B[Preflight: no destructive mutation]
    B --> R[Refresh op frontier\nreclassify child edges]
    R --> C{Loss policy satisfied\nand child choices resolved?}
    C -- no --> D[Abort and report\nthread remains Active]
    C -- yes --> AP[Approve exact close-plan fingerprint]
    AP --> E[Claim approval and persist\nCloseCommit journal]
    E --> F[Freeze every process in the terminal group\nto a fixed point; fence terminal mutation]
    F --> G[Post-freeze loss-prevention recheck,\nthen holder scan]
    G --> K{Exact approved fingerprint\nand safe to delete?}
    K -- no --> L{Verified resume succeeds?}
    L -- yes --> A1[Thread returns Active]
    L -- no --> A2[Workspace preserved\nthread becomes CloseFailed]
    K -- yes --> P[Checkpoint parent bookmark to the approved\ncheckpoint target without snapshotting]
    P --> M[Checkpoint and detach\napproved children]
    M --> X{All child steps verified?}
    X -- no --> L
    X -- yes --> FP{Final proof: all still stopped,\nno drift?}
    FP -- no --> L
    FP -- yes --> Q[Kiki terminates frozen processes with verified exit,\nthen terminal-container close request]
    Q --> V{Every frozen identity verified gone,\nfilesystem unchanged, no unaccepted holder?}
    V -- no --> A2
    V -- yes --> H[jj workspace forget]
    H --> I[Delete materialized workspace dir]
    I --> J[Mark thread Closed]
```

## Lifecycle states

This diagram shows every [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states) a [thread](appendix-a-glossary.md#thread) can be in, and what moves it from one state to another.

```mermaid
stateDiagram-v2
    [*] --> Creating: kk new
    Creating --> Active: ready handshake\ncompletes saga
    Creating --> CreateFailed: step or compensation fails
    CreateFailed --> Destroyed: cleanup-failed-create
    Active --> ClosePreflight: kk close
    ClosePreflight --> Active: preflight fails / user cancels\n(no mutation)
    ClosePreflight --> CloseCommit: exact plan approved\nand claimed
    CloseCommit --> Active: recheck fails and\nverified resume succeeds
    CloseCommit --> CloseFailed: resume or commit step fails
    CloseFailed --> Active: retry-close proves\nverified resume
    CloseFailed --> CloseCommit: retry-close continues\nthe close journal
    CloseCommit --> Closed: forget workspace\ndelete materialized dir
    Closed --> Closed: kk reopen journal runs\nprojections remain archived
    Closed --> Active: reopen ready handshake\ncompletes saga
    Closed --> ProjectionDiverged: reopen compensation cannot\nrestore Closed invariants
    Active --> ProjectionDiverged: projection audit finds\nmissing or conflicting state
    Closed --> ProjectionDiverged: checkpoint bookmark missing,\nconflicted, or moved externally
    ProjectionDiverged --> Active: an applied repair plan restores\nprior Active invariants
    ProjectionDiverged --> Closed: an applied repair plan restores\nprior Closed invariants
    ProjectionDiverged --> CloseCommit: approved close-without-terminal\nrepair plan
    CloseCommit --> ProjectionDiverged: close-without-terminal aborts\nbefore the final proof
    ProjectionDiverged --> DestroyCommit: approved destroy preflight
    Active --> DestroyCommit: approved destroy preflight
    Closed --> DestroyCommit: approved destroy preflight
    DestroyCommit --> Active: pre-irreversible abort\nverified resume
    DestroyCommit --> Closed: pre-irreversible abort\nclosed invariants restored
    DestroyCommit --> ProjectionDiverged: pre-irreversible abort\nprior issue unchanged
    DestroyCommit --> DestroyFailed: irreversible step or cleanup fails
    DestroyFailed --> DestroyCommit: retry-destroy resumes\nthe exact plan
    DestroyCommit --> Destroyed: approved cleanup complete
    Destroyed --> [*]
```

Each failed state has one named [repair plan](appendix-a-glossary.md#repair-plan):

| Failed state or outcome   | Plan                                                                      |
| ------------------------- | ------------------------------------------------------------------------- |
| `CreateFailed`            | [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create)   |
| a failed reopen           | [`cleanup-failed-reopen`](appendix-a-glossary.md#cleanup-failed-reopen)   |
| a failed terminal restart | [`cleanup-failed-restart`](appendix-a-glossary.md#cleanup-failed-restart) |
| `CloseFailed`             | [`retry-close`](appendix-a-glossary.md#retry-close)                       |
| `DestroyFailed`           | [`retry-destroy`](appendix-a-glossary.md#retry-destroy)                   |

[Commands](09-commands.md#kk-repair) owns the full table of issues, plans, and approvals.

## Projection divergence and repair

`ProjectionDiverged` is the [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states). It is the state of a [thread](appendix-a-glossary.md#thread) whose [durable](appendix-a-glossary.md#ext-durable) identity disagrees with one or more external [projections](appendix-a-glossary.md#projection) and needs repair. See [projection divergence](appendix-a-glossary.md#projection-divergence).

Projection audits run at these times:

- at [daemon](appendix-a-glossary.md#ext-daemon) boot;
- at every [`kk ls`](09-commands.md#kk-ls);
- before [`kk switch`](09-commands.md#kk-switch) or a lifecycle operation;
- after relevant [jj](appendix-a-glossary.md#ext-jj) or filesystem events;
- after every terminal-runtime [resync](13-architecture/terminal-runtime.md#observation-and-presentation) (reading its full state again): a reconnect, a reported event loss, or a changed [server instance](appendix-a-glossary.md#server-instance).

V1 records at least these reasons, each with expected and observed values. Each reason names the [repair plans](appendix-a-glossary.md#repair-plan) that resolve it:

| Reason                                                                          | What it means                                                                                                                                                                                                                                                                                                                                                                                                 | Plans                                                                                                                                                                                           |
| ------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [`WorkspaceDirectoryMissing`](appendix-a-glossary.md#workspacedirectorymissing) | the [workspace](appendix-a-glossary.md#workspace) directory is gone from disk                                                                                                                                                                                                                                                                                                                                 | [`recreate-workspace`](appendix-a-glossary.md#recreate-workspace), which recreates the directory from the checkpoint; or, once `kk thread destroy` ships, destroy                               |
| [`WorkspaceRecordMissing`](appendix-a-glossary.md#workspacerecordmissing)       | jj no longer has a record of the workspace                                                                                                                                                                                                                                                                                                                                                                    | [`reattach-workspace`](appendix-a-glossary.md#reattach-workspace), which recreates the jj workspace record                                                                                      |
| [`WorkspacePathMismatch`](appendix-a-glossary.md#workspacepathmismatch)         | the workspace is not at the recorded path                                                                                                                                                                                                                                                                                                                                                                     | kiki corrects the path by itself only when the stable jj workspace id uniquely identifies the same filesystem object; otherwise [`repoint-workspace`](appendix-a-glossary.md#repoint-workspace) |
| [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing)                     | the [bookmark](appendix-a-glossary.md#bookmark) name is gone and the [expected target](appendix-a-glossary.md#expected-bookmark-target) is still visible                                                                                                                                                                                                                                                      | [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) or [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target)                                                      |
| [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved)                         | the bookmark changed target without [native-successor](appendix-a-glossary.md#native-successor) evidence                                                                                                                                                                                                                                                                                                      | `restore-bookmark`, [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark), or `choose-bookmark-target`                                                                                      |
| [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted)               | the bookmark has several targets, usually from divergent successors                                                                                                                                                                                                                                                                                                                                           | `restore-bookmark` or `choose-bookmark-target`                                                                                                                                                  |
| [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned)             | the bookmark is absent, the expected target is hidden, and no visible successor is accepted                                                                                                                                                                                                                                                                                                                   | [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) or `choose-bookmark-target`                                                                                                     |
| [`TerminalMissing`](appendix-a-glossary.md#terminalmissing)                     | the server instance, the [terminal group](appendix-a-glossary.md#terminal-group), or the [agent](appendix-a-glossary.md#ext-agent) role is gone or unproven; kiki never silently claims an agent is live                                                                                                                                                                                                      | [`restart-terminal`](appendix-a-glossary.md#restart-terminal) or [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal); or, once `kk thread destroy` ships, destroy         |
| [`TerminalMoved`](appendix-a-glossary.md#terminalmoved)                         | a [role pane](appendix-a-glossary.md#role-pane)'s block is in a different [Rex](appendix-a-glossary.md#rex) session than the one its binding names, because someone moved its window. Kiki never adopts the new location. The issue clears by itself when the block is seen back in the bound [Rex session](appendix-a-glossary.md#rex-session)                                                               | [`restart-terminal`](appendix-a-glossary.md#restart-terminal)                                                                                                                                   |
| [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess)                     | a recorded [process](appendix-a-glossary.md#ext-process) is alive without a current binding and outside every container on the current server instance, or a [harness remnant](appendix-a-glossary.md#harness-remnant) survives under a live `agent` [launcher](appendix-a-glossary.md#pane-launcher). It blocks exactly replacement, [materialization](appendix-a-glossary.md#materialization), and deletion | [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans)                                                                                                                                 |

One more issue is raised for the whole repo, not for one thread. [`OperationHistoryRewritten`](appendix-a-glossary.md#operationhistoryrewritten) is resolved by the repo-level [`reanchor-history`](appendix-a-glossary.md#reanchor-history) plan. See [Commands](09-commands.md#repository-operation-history).

### A crashed harness is not a missing terminal

[`TerminalMissing`](appendix-a-glossary.md#terminalmissing) is about the terminal, not the [harness](appendix-a-glossary.md#harness).

Suppose a harness exits while its `agent` [launcher](appendix-a-glossary.md#pane-launcher) is alive. That retires the [incarnation](appendix-a-glossary.md#incarnation) and shows the [agent](appendix-a-glossary.md#ext-agent) as `blocked`. The [thread](appendix-a-glossary.md#thread)'s lifecycle does not change.

A replacement incarnation starts on the same launcher through a fresh [gate](appendix-a-glossary.md#launch-gate). That happens for one of two reasons:

- the [cascade](appendix-a-glossary.md#cascade-reconciliation)'s [delivery protocol](05-cascade.md#delivery-protocol) requires one;
- a caller applies the [`restart-agent`](appendix-a-glossary.md#restart-agent) [repair plan](appendix-a-glossary.md#repair-plan).

A replacement's gate opens only when an inventory rooted at the launcher shows no process left over from the retired harness. `TerminalMissing` is raised only when the launcher, its binding, or its [server instance](appendix-a-glossary.md#server-instance) is gone.

Whether the [Rex](appendix-a-glossary.md#rex) session still exists does not decide this. A [Rex session](appendix-a-glossary.md#rex-session) stays, with no windows, after its last program exits. So a [terminal group](appendix-a-glossary.md#terminal-group) can be empty, and an empty group with no live `agent` role is `TerminalMissing`. The [dedicated server](appendix-a-glossary.md#dedicated-rex-server) also keeps nothing across a restart. After any server restart every thread reads `TerminalMissing` until it is repaired.

### What kiki repairs by itself

Automatic repair is limited to normalization: correcting a record so that it still names the same thing. There must be exactly one possible result. For example, a saved path may be stale as text. Kiki may replace it with the [canonical](appendix-a-glossary.md#ext-canonical) (true, full) path of the same uniquely identified [workspace](appendix-a-glossary.md#workspace).

Kiki does not recreate, move, or adopt [revisions](appendix-a-glossary.md#ext-revision) merely because one outcome looks likely. Every resolution, with the approval that allowed it, is written to the [projection-issue](appendix-a-glossary.md#projection-issue) row and the [lifecycle journal](appendix-a-glossary.md#lifecycle-journal) before the [thread](appendix-a-glossary.md#thread) returns to `Active`.

### What still works while a projection is broken

A broken [projection](appendix-a-glossary.md#projection) blocks only the operations that depend on it. It does not erase facts kiki can still prove. This per-issue rule prevents an unrelated [bookmark](appendix-a-glossary.md#bookmark) problem from silently stopping all work in the [follows](appendix-a-glossary.md#follows) graph.

- **The [workspace](appendix-a-glossary.md#workspace) is still identified.** Suppose the stable [jj](appendix-a-glossary.md#ext-jj) workspace id and [canonical](appendix-a-glossary.md#ext-canonical) path still identify exactly one workspace. Kiki then keeps observing its [`@`](appendix-a-glossary.md#ext-working-copy-commit), keeps updating `thread_head_commit_id`, and keeps classifying that [thread](appendix-a-glossary.md#thread) as a follows parent. This holds even if its bookmark is missing, [conflicted](appendix-a-glossary.md#ext-conflict), or moved, or its [terminal group](appendix-a-glossary.md#terminal-group) is missing.
- **An unrecorded holder.** A workspace [holder](appendix-a-glossary.md#holder) that kiki never recorded (an editor, a file watcher) is not a [projection issue](appendix-a-glossary.md#projection-issue). It never blocks an `Active` thread. It matters only to an operation that deletes the workspace. There the plan must name it as accepted, or the result is `Unknown`.
- **[`TerminalMissing`](appendix-a-glossary.md#terminalmissing).** The thread cannot admit [agent](appendix-a-glossary.md#ext-agent) [boundaries](appendix-a-glossary.md#safe-boundary) (let an agent's tools through) or [materialize](appendix-a-glossary.md#materialization) files, and lifecycle mutation is limited to its approved plans. Its unambiguous repository head remains observable.
- **[`TerminalMoved`](appendix-a-glossary.md#terminalmoved).** It blocks exactly what `TerminalMissing` blocks. The thread's unambiguous repository head remains observable.
- **[`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess).** It blocks exactly three things: replacement, materialization, and deletion. The thread's unambiguous repository head remains observable.
- **A missing workspace directory or record, or an ambiguous path mismatch.** This disables head observation and all workspace mutation until repair.

### Repair rules

The issue records whether the thread was `Active` or `Closed` before the problem, when its state was still coherent (consistent). A repair returns to that state only after proving its [invariants](appendix-a-glossary.md#ext-invariant). Every repair is a named [plan](appendix-a-glossary.md#repair-plan). The rules for each group of plans follow.

#### Bookmark plans

There are four per-thread [bookmark](appendix-a-glossary.md#bookmark) plans and one repo-level plan. [Commands](09-commands.md#bookmark-plans) owns the table. This is the same table:

| Plan                                                                       | Offered for                                                                                                                                                                                                                                                                           | Target                                                              | Approval                                                                                                       |
| -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark)              | [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing), [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved), [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted), only while the [expected target](appendix-a-glossary.md#expected-bookmark-target) is visible | the expected target                                                 | none in the [thread](appendix-a-glossary.md#thread)'s own context; one-shot when applied to a different thread |
| [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark)                  | `BookmarkMoved`, when the single observed target is the [live head](appendix-a-glossary.md#live-head) or on the [owned chain](appendix-a-glossary.md#owned-stack)                                                                                                                     | the observed target                                                 | one-shot                                                                                                       |
| [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target)  | any bookmark issue: `BookmarkMissing`, `BookmarkMoved`, `BookmarkConflicted`, [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned). Also a thread with no open issue whose [relationship](appendix-a-glossary.md#checkpoint-relationship) is `ahead` or `diverged`     | the live head, or a commit on the owned chain that the caller names | one-shot                                                                                                       |
| [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint)            | `CheckpointAbandoned`, only when unhiding would not create a [divergent](https://docs.jj-vcs.dev/latest/glossary/) change                                                                                                                                                             | the expected target, made visible again                             | one-shot                                                                                                       |
| [`reanchor-history`](appendix-a-glossary.md#reanchor-history) (repo level) | [`OperationHistoryRewritten`](appendix-a-glossary.md#operationhistoryrewritten)                                                                                                                                                                                                       | each listed thread's observed bookmark commit                       | one-shot, repo scope                                                                                           |

These rules apply to every bookmark plan:

- Each applied plan is an explicit [placement](appendix-a-glossary.md#checkpoint-placement). It appends a placement row and resets the expected target.
- The target must be the live head or a commit on the validated owned chain. A commit behind the expected target is allowed for `adopt-bookmark` and `choose-bookmark-target`. See [Who may move the bookmark where](#who-may-move-the-bookmark-where).
- A target off the owned chain is never placed. v1 has no plan for it. The shape is first fixed with [jj](appendix-a-glossary.md#ext-jj), and then an adopt or choose plan is applied.
- `choose-bookmark-target` is the exit whenever the expected target is hidden. It is also the exit for `ahead` and `diverged`.

**On a closed thread**, three more rules apply:

- Adoption must validate the retained linear owned chain and every [follows](appendix-a-glossary.md#follows) child. A closed thread has no live head, so the target is a commit on that retained chain.
- It must then update [`checkpoint_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle), `bookmark_expected_commit_id`, and the archived `thread_head_commit_id` to that exact [commit](appendix-a-glossary.md#ext-commit).
- A commit off the retained chain is not adoptable.

**A closed thread with `CheckpointAbandoned`** is common. It is the usual result of a [squash](appendix-a-glossary.md#ext-squash)-merged [pull request](appendix-a-glossary.md#ext-pull-request) followed by a [fetch](appendix-a-glossary.md#ext-remote). Kiki treats it quietly:

- The thread stays `Closed`. It does not move to `ProjectionDiverged`.
- It is reported on [`kk ls --all`](09-commands.md#kk-ls) and [`kk repair`](09-commands.md#kk-repair).
- It is not a loud [attention event](appendix-a-glossary.md#attention-event).
- It blocks only [`kk reopen`](09-commands.md#kk-reopen).
- It has three exits: `unhide-checkpoint` followed by reopen; `choose-bookmark-target` onto a visible commit of the thread's archived owned chain, followed by reopen; or [destroy](#destroy) when that ships.

#### Workspace plans

- [`recreate-workspace`](appendix-a-glossary.md#recreate-workspace) resolves [`WorkspaceDirectoryMissing`](appendix-a-glossary.md#workspacedirectorymissing). It recreates the [workspace](appendix-a-glossary.md#workspace) directory from the checkpoint.
- [`reattach-workspace`](appendix-a-glossary.md#reattach-workspace) resolves [`WorkspaceRecordMissing`](appendix-a-glossary.md#workspacerecordmissing). It recreates the [jj](appendix-a-glossary.md#ext-jj) workspace record.
- [`repoint-workspace`](appendix-a-glossary.md#repoint-workspace) resolves a [`WorkspacePathMismatch`](appendix-a-glossary.md#workspacepathmismatch) that kiki could not correct by itself. It points the [thread](appendix-a-glossary.md#thread) at the path the caller gives with `--path <path>`.

#### Closing without a terminal

[`TerminalMissing`](appendix-a-glossary.md#terminalmissing) may use an approved [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal) repair. It uses the same order as ordinary close. Nothing is terminated before the final proof.

Its [preflight](appendix-a-glossary.md#preflight) does three things:

- It runs the [orphan scan](appendix-a-glossary.md#orphan-scan). No recorded [process](appendix-a-glossary.md#ext-process) may survive outside the listed containers.
- It lists every [remnant](appendix-a-glossary.md#remnant-container) or [unbound container](appendix-a-glossary.md#unbound-container) for the [thread](appendix-a-glossary.md#thread), together with its processes. An unbound container is a terminal container on the current [server instance](appendix-a-glossary.md#server-instance) with no current binding. That includes a group whose binding ended because its `agent` [launcher](appendix-a-glossary.md#pane-launcher) died while the group itself survived, such as a [Rex](appendix-a-glossary.md#rex) session left with no windows. A remnant container is found only on a server that ran with restore on, which [`kkd`](appendix-a-glossary.md#kkd) never starts. Kiki ties an unbound container to a thread in two ways only:
  - by kiki's record of a [binding](appendix-a-glossary.md#terminal-binding) that ended on the same server instance; or
  - by OS evidence that its processes hold the thread's [workspace](appendix-a-glossary.md#workspace).

  The processes inside such a container are terminal members, not [orphans](appendix-a-glossary.md#orphan).

- It performs the same [workspace loss inventory](appendix-a-glossary.md#loss-inventory) and exact checkpoint plan as ordinary close. This inventory needs no [safe boundary](appendix-a-glossary.md#safe-boundary).

[Claiming](04-authority.md#claiming-an-approval) the approval moves the thread directly from `ProjectionDiverged` to [`CloseCommit`](#lifecycle-states). As journaled `CloseCommit` steps, kiki then:

1. [freezes](appendix-a-glossary.md#freeze) the processes in the listed remnant and unbound containers;
2. runs the [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck);
3. runs the [holder scan](appendix-a-glossary.md#holder);
4. places the checkpoint;
5. performs each child step;
6. runs the [final proof](appendix-a-glossary.md#final-proof): each listed container holds exactly the processes recorded at freeze;
7. terminates those processes itself, with [verified exit](appendix-a-glossary.md#verified-exit);
8. sends the terminal-container close request for each listed container;
9. runs the [post-exit filesystem recheck](appendix-a-glossary.md#post-exit-filesystem-recheck);
10. forgets the [jj](appendix-a-glossary.md#ext-jj) workspace;
11. deletes the directory.

A failure before the final proof takes [verified resume](appendix-a-glossary.md#verified-resume) of the frozen processes. The thread then goes back to `ProjectionDiverged`, with its files and its `TerminalMissing` issue as they were. A failure after termination has begun is `CloseFailed`, as in ordinary close.

A `TerminalMissing` thread that is not closed this way must have its [terminal group](appendix-a-glossary.md#terminal-group) restarted, and a ready [incarnation](appendix-a-glossary.md#incarnation) verified, before it returns to `Active`.

#### A moved window

A person can move a window from one [Rex](appendix-a-glossary.md#rex) session to another, with Rex's `session.transfer_window` or by dragging a tab in a [Rex app](appendix-a-glossary.md#rex-app). The blocks (terminals) keep their ids and their programs keep running. Two rules cover this:

- **A window moved into a [thread](appendix-a-glossary.md#thread)'s [Rex session](appendix-a-glossary.md#rex-session) holds [`user` panes](appendix-a-glossary.md#user-pane).** Close accounts for them like any other `user` [pane](appendix-a-glossary.md#ext-pane).
- **A [role pane](appendix-a-glossary.md#role-pane) found in another Rex session raises [`TerminalMoved`](appendix-a-glossary.md#terminalmoved) on its own thread.** The issue blocks [boundary mutation](appendix-a-glossary.md#boundary-mutation) (changes made at a [safe boundary](appendix-a-glossary.md#safe-boundary)) exactly as [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) does. It clears by itself when kiki observes the block back in the bound Rex session. Otherwise the fix is [`restart-terminal`](appendix-a-glossary.md#restart-terminal), below. Kiki never adopts the new location.

#### Restarting the terminal

A terminal restart is the approved [`restart-terminal`](appendix-a-glossary.md#restart-terminal) plan. It resolves both [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) and [`TerminalMoved`](appendix-a-glossary.md#terminalmoved). It is a journaled lifecycle operation with its own step list.

- It uses a new [`provision_id`](13-architecture/schema.md#terminals-and-processes), a rotated [credential](appendix-a-glossary.md#ext-credential), regenerated launch settings, a new [gate](appendix-a-glossary.md#launch-gate), and a new [ready handshake](appendix-a-glossary.md#ready-handshake).
- It never reuses or adopts a container the runtime restored, a recurring id, or a label.
- It runs in this order:
  1. [Preflight](appendix-a-glossary.md#preflight) inventory and plan. Preflight runs the [orphan scan](appendix-a-glossary.md#orphan-scan) and stops if a recorded [process](appendix-a-glossary.md#ext-process) survives outside the listed containers. The plan lists every remnant or [unbound container](appendix-a-glossary.md#unbound-container) tied to the [thread](appendix-a-glossary.md#thread), with its processes. For `TerminalMoved`, it also lists each moved block by id, with its processes.
  2. The approval is [claimed](04-authority.md#claiming-an-approval) with the operation [journal](appendix-a-glossary.md#lifecycle-journal).
  3. Kiki [freezes](appendix-a-glossary.md#freeze) the processes in the listed containers.
  4. Kiki proves that each listed container holds exactly the processes recorded at freeze. Then it terminates them with [verified exit](appendix-a-glossary.md#verified-exit) and requests each container's close. It ends the processes of a moved block the same way, and it never closes the other thread's [Rex](appendix-a-glossary.md#rex) session.
  5. Kiki runs the [holder scan](appendix-a-glossary.md#holder) and the orphan scan again. It stops on any holder the plan did not accept by name.
  6. Only then does it provision a fresh [terminal group](appendix-a-glossary.md#terminal-group).

Two failure rules apply:

- **The freeze returns `Unknown`.** If kiki cannot prove that the remnant processes are frozen, it takes [verified resume](appendix-a-glossary.md#verified-resume) and the plan stops.
- **A failure after provisioning.** `TerminalMissing` stays open and the thread stays `ProjectionDiverged`. This includes a launch that reaches no ready handshake within [`[timeouts] ready_handshake`](11-configuration.md#timeout-keys). The half-made group is removed by the [`cleanup-failed-restart`](appendix-a-glossary.md#cleanup-failed-restart) plan, under the same limits as [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create).

#### Resolving an orphaned process

[`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess) resolves only by the [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans) plan, under a [one-shot approval](04-authority.md#policyapproval). An [orphan](appendix-a-glossary.md#orphan) is one of two things:

- **A survivor.** A recorded [process](appendix-a-glossary.md#ext-process) identity that is alive with no current binding, and that is not a member of a container on the current [server instance](appendix-a-glossary.md#server-instance).
- **A [harness remnant](appendix-a-glossary.md#harness-remnant).** Any [descendant](appendix-a-glossary.md#ext-child-process) (child process, or a child of one, and so on) of a live `agent` [launcher](appendix-a-glossary.md#pane-launcher), other than the launcher itself, while no [incarnation](appendix-a-glossary.md#incarnation) is live. A remnant need not have been recorded before.

The plan finds its targets in one of two ways. For a survivor it uses the recorded identities. For a remnant it runs [freeze](appendix-a-glossary.md#freeze) discovery (a repeated search for child processes) rooted at the launcher. It records the discovered processes as [`FreezeDiscovery`](13-architecture/schema.md#terminals-and-processes) rows under the approval. It then terminates them with [verified exit](appendix-a-glossary.md#verified-exit). Kiki signals only processes that are on record in one of those two ways.

#### Restarting a crashed agent

A [harness](appendix-a-glossary.md#harness) that crashed under a live [launcher](appendix-a-glossary.md#pane-launcher) is restored by the [`restart-agent`](appendix-a-glossary.md#restart-agent) plan.

- The plan starts a replacement [incarnation](appendix-a-glossary.md#incarnation) on the same launcher, through a fresh [gate](appendix-a-glossary.md#launch-gate).
- When a [cascade intent](appendix-a-glossary.md#sync-intent) is pending, the saved [payload](appendix-a-glossary.md#byte-stable-payload) (message) is delivered first.
- It is an ordinary same-thread operation. It needs no approval in that [thread](appendix-a-glossary.md#thread)'s context.

### Divergence during a lifecycle operation

Lifecycle [sagas](appendix-a-glossary.md#saga) own their expected temporary [projection](appendix-a-glossary.md#projection) differences.

- An unexpected mismatch during `Creating`, `CloseCommit`, or an in-progress reopen is first attached to that [lifecycle journal](appendix-a-glossary.md#lifecycle-journal) and fails it. Kiki does not invent a [`projection_resume_lifecycle`](13-architecture/schema.md#threads-checkpoints-and-lifecycle) (a state to return to) for a transitional (in-between) state.
- A failed creation becomes `CreateFailed` and a failed close becomes `CloseFailed`. Neither becomes `ProjectionDiverged`.
- A reopen is different, because the [thread](appendix-a-glossary.md#thread) was coherently (fully) `Closed` when it began.
  - If [compensation](appendix-a-glossary.md#compensation) restores the closed projections, the thread stays `Closed`.
  - If it cannot, kiki records the unresolved [projection issue](appendix-a-glossary.md#projection-issue) with `Closed` as its resume target and enters `ProjectionDiverged`.
- An older state, `Orphaned`, covered only a missing directory. That case is now `ProjectionDiverged { reason: WorkspaceDirectoryMissing }`.

An active thread with a diverged projection cannot enter ordinary close until repair establishes a coherent (consistent) [workspace](appendix-a-glossary.md#workspace) and process state. The approved [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal) plan above is the explicit exception. [Destroy](#destroy) remains available only when its stricter [preflight](appendix-a-glossary.md#preflight) below succeeds.

## Reopen

[`kk reopen <thread>`](09-commands.md#kk-reopen) is a [durable](appendix-a-glossary.md#ext-durable) [saga](appendix-a-glossary.md#saga) that restores a closed [thread](appendix-a-glossary.md#thread). Like creation, it does not claim cross-system [atomicity](appendix-a-glossary.md#ext-atomic) (all or nothing).

The thread stays `Closed` while its `Reopen` lifecycle operation is in progress. Ordinary closed rows are hidden, but this one is not. A `Closed` thread with a `Reopen` operation in progress appears in the default [`kk ls`](09-commands.md#kk-ls) and in the [overlay](appendix-a-glossary.md#overlay-tui), with the `…` [glyph](appendix-a-glossary.md#ext-glyph).

Reopen restores the archived checkpoint as an independent thread. When its former parent advances later, that creates no [delivery](05-cascade.md#delivery-protocol) for it. Native [jj](appendix-a-glossary.md#ext-jj) rewrites still carry the checkpoint under the ordinary [successor rules](#when-a-native-successor-is-accepted). The approved plan pins the exact [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target), [workspace](appendix-a-glossary.md#workspace) identity and path, [harness](appendix-a-glossary.md#harness), settings strategy, and [catch-up](appendix-a-glossary.md#catch-up) choice.

The normative (required) order is:

1. **Verify the [bookmark](appendix-a-glossary.md#bookmark).** Refresh the complete [operation frontier](appendix-a-glossary.md#operation-frontier). Verify the bookmark names exactly [`bookmark_expected_commit_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle), the placement carried through its proven [native successors](appendix-a-glossary.md#native-successor). An open bookmark issue, [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) included, blocks reopen here. Create the claimed `Reopen` [journal](appendix-a-glossary.md#lifecycle-journal) while the thread remains `Closed`.
2. **Recreate the workspace.** Recreate the jj workspace on that exact [commit](appendix-a-glossary.md#ext-commit). jj gives the new workspace a fresh, empty [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit) whose parent is the checkpoint. Persist that `@` as the candidate [live head](appendix-a-glossary.md#live-head). A reopened thread therefore reads `current` until it gains content.
3. **Reissue the [credential](appendix-a-glossary.md#ext-credential).** Reissue the [thread-scoped credential](appendix-a-glossary.md#threadscoped-credential) and reinstall the isolated per-thread [hook](appendix-a-glossary.md#ext-hook) configuration.
4. **Provision the terminal group.** Run the [orphan scan](appendix-a-glossary.md#orphan-scan). Then provision a new [terminal group](appendix-a-glossary.md#terminal-group) and the enabled [role panes](appendix-a-glossary.md#role-pane) with the same [journaled protocol](13-architecture/terminal-runtime.md#provisioning) as creation, without starting the harness. This is always a new [Rex](appendix-a-glossary.md#rex) session. Reopen never reuses an old one, an old id, or a label.
5. **Open the gate.** As in creation, accept the blocked `agent` [launcher](appendix-a-glossary.md#pane-launcher) and mark the [binding](appendix-a-glossary.md#terminal-binding) `Bound` in one [transaction](appendix-a-glossary.md#ext-transaction). Then record the new [incarnation](appendix-a-glossary.md#incarnation) and activate its [gate](appendix-a-glossary.md#launch-gate) in a second transaction. The thread remains `Closed` during both. Require the same [ready handshake](appendix-a-glossary.md#ready-handshake) as creation, tied to the settings.
6. **Become active.** In the ready-handshake transaction, record readiness and the exact live head, complete the reopen journal, and move `Closed → Active`.

### When reopen fails

Every step is [exactly-once in effect](#how-the-saga-recovers). Every step records the stable external identity needed to recognize or [compensate](appendix-a-glossary.md#compensation) it after restart. A [daemon](appendix-a-glossary.md#ext-daemon) restart resumes the exact [journal](appendix-a-glossary.md#lifecycle-journal).

If a step or handshake fails, reverse compensation removes only reopen-created [projections](appendix-a-glossary.md#projection) and revokes the new [credential](appendix-a-glossary.md#ext-credential). It works within the same limits as creation. Once the [gate](appendix-a-glossary.md#launch-gate) was activated, or the group holds anything but kiki's blocked [launchers](appendix-a-glossary.md#pane-launcher), kiki stops and leaves cleanup to the approved [`cleanup-failed-reopen`](appendix-a-glossary.md#cleanup-failed-reopen) plan.

The [thread](appendix-a-glossary.md#thread) remains `Closed` only if compensation proves the original closed [invariants](appendix-a-glossary.md#ext-invariant):

- no [workspace](appendix-a-glossary.md#workspace);
- no [terminal group](appendix-a-glossary.md#terminal-group);
- no surviving recorded [process](appendix-a-glossary.md#ext-process);
- the [bookmark](appendix-a-glossary.md#bookmark) still on its [expected target](appendix-a-glossary.md#expected-bookmark-target).

If that proof fails, the journal records the mismatch and the thread becomes [`ProjectionDiverged`](#projection-divergence-and-repair) with `Closed` as its repair target. It is never mislabeled as an ordinary archive or a live thread.

### Catch-up

When the [v1.x](appendix-a-glossary.md#v1-x-polish) [transcript](appendix-a-glossary.md#thread-transcript) feature ships, `kk reopen --catch-up` may preview and compose a short message from non-[synthesized](appendix-a-glossary.md#synthesized-true) rows (rows kiki did not compose). It may do so only after the user has opted into [provider egress](appendix-a-glossary.md#provider-egress) (sending data to the [model](appendix-a-glossary.md#ext-model) provider).

The [catch-up](appendix-a-glossary.md#catch-up) is recorded as kiki-authored synthesized content. It is stored locally, but it may be sent to the configured model provider. It must not be described as local-only execution.

## Destroy

[`kk thread destroy <thread>`](09-commands.md#kk-thread-destroy) is an approved, journaled destruction of kiki's [thread](appendix-a-glossary.md#thread) record and local [projections](appendix-a-glossary.md#projection). It preserves every [jj](appendix-a-glossary.md#ext-jj) [revision](appendix-a-glossary.md#ext-revision).

Deleting the local [bookmark](appendix-a-glossary.md#bookmark), [workspace](appendix-a-glossary.md#workspace), [transcript](appendix-a-glossary.md#thread-transcript), and thread identity is still consequential. But “destroy thread” is not implicit permission to abandon history.

### Destroy states

Before this deferred command ships, the lifecycle [schema](appendix-a-glossary.md#ext-schema) and shared vocabulary must include `DestroyCommit` and `DestroyFailed` as shown in [Lifecycle states](#lifecycle-states) above. The rules are:

- [Claiming](04-authority.md#claiming-an-approval) an approved plan enters `DestroyCommit`.
- The first irreversible step is terminating [processes](appendix-a-glossary.md#ext-process). When there is nothing to terminate, it is [bookmark](appendix-a-glossary.md#bookmark) deletion.
- A [drift](appendix-a-glossary.md#approval-drift) or failure before the first irreversible step may cancel only after restoring and verifying the prior `Active`, `Closed`, or `ProjectionDiverged` [invariants](appendix-a-glossary.md#ext-invariant).
- Any failure after the first irreversible step enters `DestroyFailed`.
- From `DestroyFailed`, the [`retry-destroy`](appendix-a-glossary.md#retry-destroy) [repair plan](appendix-a-glossary.md#repair-plan) may only finish that exact plan. It may not relabel the [thread](appendix-a-glossary.md#thread) `Active` or `Closed`.

This required [migration](https://en.wikipedia.org/wiki/Schema_migration) prevents a partially destroyed thread from hiding behind an unrelated existing [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states).

### Destroy preflight

[Preflight](appendix-a-glossary.md#preflight) first refreshes the complete [operation frontier](appendix-a-glossary.md#operation-frontier). It then pins all of the following into the approval [digest](appendix-a-glossary.md#plan-digest) (a [hash](appendix-a-glossary.md#ext-hash) of the plan):

- the [thread](appendix-a-glossary.md#thread)'s retained [owned-stack base](appendix-a-glossary.md#owned-stack-base);
- exact head;
- [checkpoint](appendix-a-glossary.md#checkpoint-placement);
- [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target);
- [bookmark](appendix-a-glossary.md#bookmark);
- [workspace](appendix-a-glossary.md#workspace) and terminal [projections](appendix-a-glossary.md#projection);
- [follows edges](appendix-a-glossary.md#follows-edge);
- [descendants](appendix-a-glossary.md#ext-ancestor);
- [PR](appendix-a-glossary.md#ext-pull-request) link;
- unresolved recovery data.

Destroy always refuses while the thread has a follows child or an unresolved sync/recovery [intent](appendix-a-glossary.md#sync-intent). The user must reconcile and detach children first.

A transitional `Creating` thread, or failed-creation cleanup, uses its lifecycle [compensation](appendix-a-glossary.md#compensation) plan instead. It does not assume a complete [owned stack](appendix-a-glossary.md#owned-stack) exists.

### Abandoning revisions

Destroy preserves every [jj](appendix-a-glossary.md#ext-jj) [revision](appendix-a-glossary.md#ext-revision). Only the [thread](appendix-a-glossary.md#thread)'s own verified [bookmark](appendix-a-glossary.md#bookmark) is removed. A user who wants to abandon [commits](appendix-a-glossary.md#ext-commit) can use jj directly. Other bookmarks may point to any commit on the thread's chain.

### The order of destroy steps

Active destroy uses the same proven [process quiescence](appendix-a-glossary.md#process-quiescence-proof) and [workspace](appendix-a-glossary.md#workspace) inventory machinery as close.

The approval covers deletion of the named workspace paths. An omitted untracked path remains protected.

Kiki then, in journaled order:

1. [freezes](appendix-a-glossary.md#freeze) an active [terminal group](appendix-a-glossary.md#terminal-group), and every listed remnant or [unbound container](appendix-a-glossary.md#unbound-container), and runs the [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck) against the approved [digest](appendix-a-glossary.md#plan-digest);
2. runs the [holder scan](appendix-a-glossary.md#holder);
3. runs the [final proof](appendix-a-glossary.md#final-proof), terminates the frozen [processes](appendix-a-glossary.md#ext-process) with [verified exit](appendix-a-glossary.md#verified-exit), requests the close of each container, and runs the [post-exit filesystem recheck](appendix-a-glossary.md#post-exit-filesystem-recheck). This is the same order as close, and all of it happens before any [jj](appendix-a-glossary.md#ext-jj) mutation;
4. deletes the local [thread bookmark](appendix-a-glossary.md#bookmark) by name (bookmarks are deleted, not “abandoned”);
5. forgets and deletes the workspace [projections](appendix-a-glossary.md#projection) and revokes [credentials](appendix-a-glossary.md#ext-credential);
6. [tombstones](appendix-a-glossary.md#ext-tombstone) the [thread](appendix-a-glossary.md#thread) row (marks it as permanently gone) and deletes [transcript](appendix-a-glossary.md#thread-transcript) rows unless `--keep-log` was approved.

### Drift, failures, and what destroy leaves alone

- [Digest](appendix-a-glossary.md#plan-digest) [drift](appendix-a-glossary.md#approval-drift) found before any process is terminated resumes the original active [terminal group](appendix-a-glossary.md#terminal-group) and requires a fresh approval.
- Terminating [processes](appendix-a-glossary.md#ext-process) is destroy's first irreversible step. A failure at or after it becomes a repairable failed lifecycle operation. That includes a failure after [bookmark](appendix-a-glossary.md#bookmark) deletion. It never returns to `Active` or `Closed` by inference (by guessing from what is left).
- Remote bookmarks and [PRs](appendix-a-glossary.md#ext-pull-request) are untouched. Changing them is a separate plan, with effects that others can see.
- Destroy does not automatically delete the [recovery bundles](appendix-a-glossary.md#recovery-bundle) (saved copies that guard against loss) under the repo's centralized `recovery/` directory. It prints their paths so the user can handle them manually.

`--keep-log` retains [transcript](appendix-a-glossary.md#thread-transcript) rows for explicit destroyed-thread views.
