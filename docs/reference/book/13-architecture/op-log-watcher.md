# Op-log watcher

[jj](https://docs.jj-vcs.dev/latest/) records every change to a repository as an _operation_ in its [operation log](https://docs.jj-vcs.dev/latest/operation-log/) ("op log"). The [op-log watcher](../appendix-a-glossary.md#op-log-watcher) is the part of [`kkd`](../appendix-a-glossary.md#kkd), kiki's background program, that reads this log. Through it, `kkd` sees what happens in jj.

The watcher detects external operations. These are operations kiki did not run itself: a human's, an [agent](../appendix-a-glossary.md#ext-agent)'s through Bash (a [shell](../appendix-a-glossary.md#ext-shell)), or another tool's. It feeds what it finds to two consumers:

- the cascade orchestrator, which runs [cascade reconciliation](../appendix-a-glossary.md#cascade-reconciliation) (keeping a child [thread](../appendix-a-glossary.md#thread) in step with its parent);
- the [transcript](../appendix-a-glossary.md#thread-transcript) [backfill](../appendix-a-glossary.md#backfill) path, which imports messages written while kiki was not watching.

## Mechanism

An operation _head_ is an operation that has no later operation built on it. Usually there is one head. When two [jj](../appendix-a-glossary.md#ext-jj) commands run at the same time, there can be several ([jj concurrency](https://docs.jj-vcs.dev/latest/technical/concurrency/)). The set of current heads is the [operation frontier](../appendix-a-glossary.md#operation-frontier).

- **Sampling.** An [`OpFrontierSampler`](../appendix-a-glossary.md#frontier-sampler) reads the complete current set of operation heads without loading the repository.
  - It is a versioned [adapter](../appendix-a-glossary.md#ext-adapter).
  - For the supported jj range, it lists the main repository's operation-head store, `<main workspace>/.jj/repo/op_heads/heads/`. That directory holds one file per head.
  - A [workspace](../appendix-a-glossary.md#workspace) added later (not the main one) has no store of its own. Its `.jj/repo` is a file that names the main repository's directory. The sampler follows that pointer to the real directory before it watches or reads anything.
  - A sample must be an antichain: a set in which no head is an [ancestor](../appendix-a-glossary.md#ext-ancestor) of another. jj replaces one head with another in more than one step, so a listing taken in the middle can show an old head beside its own child. The sampler checks every listing. If it is not an antichain, the sampler reads again. It keeps retrying for at most [`[timeouts] frontier_retry`](../11-configuration.md#timeout-keys) (default `2s`) and then reports `Unavailable`. It never returns a listing that is not an antichain.
- **Change detection.** `fsnotify` (a [file-change notification](https://en.wikipedia.org/wiki/Inotify) library) watches that real `heads/` directory. It only says that something changed.
  - A watch on its parent `op_heads/` directory does not see head changes.
  - Every wake-up reruns the sampler. So does a periodic timer that covers missed events.
  - The event itself carries no meaning.
- **Debounce.** The watcher waits 250ms per repo before it triggers [cascade](../appendix-a-glossary.md#cascade-reconciliation) evaluation. This wait (a debounce) lets a burst of changes finish first.
- **Per-op evaluation.** For each operation, the watcher compares the before and after commits of each managed workspace. It checks which commits are really built on which, for the affected [follows](../appendix-a-glossary.md#follows) edges (the links from a child thread to its parent).
  - A live parent's exact workspace `@`/`thread_head_commit_id` (its [thread head](../appendix-a-glossary.md#thread-head)) drives [follows classification](../05-cascade.md#classification). Its [bookmark](../appendix-a-glossary.md#bookmark) does not. ([`@`](https://docs.jj-vcs.dev/latest/glossary/) is jj's name for a workspace's working-copy commit.)
  - Bookmark changes feed [Checkpoint tracking](#checkpoint-tracking) and the [projection audit](#projection-audit-detect-broadly-repair-narrowly) only.
  - The cost is O([threads](../appendix-a-glossary.md#thread) × ancestry-depth) per op. That means the work grows with the number of threads times the length of their chains of commits ([big O notation](https://en.wikipedia.org/wiki/Big_O_notation)). That is acceptable in practice for v1.

### Frontier sampling is a proof requirement

[jj](../appendix-a-glossary.md#ext-jj) 0.46.0 has no supported interface that lists, without a [side effect](../appendix-a-glossary.md#ext-side-effect), every operation head. No command flag, [template](../appendix-a-glossary.md#ext-jj-template) keyword, or `jj debug` subcommand does it. The sampler therefore depends on jj's internal store layout (how jj arranges its own files).

Only one part of kiki has that dependency: the [adapter](../appendix-a-glossary.md#ext-adapter):

- The adapter checks the pinned jj version and the store's `op_heads/type` marker before it trusts a listing.
- It reports `Unavailable` for a layout it does not recognize.
- While sampling is unavailable, the watcher is degraded (it cannot do its full job) and says so.
- While sampling is unavailable, [`RefreshToFrontier`](../appendix-a-glossary.md#refreshtofrontier) [fails closed](../appendix-a-glossary.md#fail-closed) (it refuses instead of guessing). Every lifecycle command that depends on it refuses too.

Two items remain open in the implementation gate, the tests that must pass before this part is accepted. They are a stable sampler, and the sampler's behavior while jj replaces one head with another. The gate has pass/fail criteria. One of them is a read taken while jj replaces one head with another: the sampler must return an antichain or retry within `frontier_retry`. If no supported sampler passes, kiki reads the operation store through jj-lib (jj's own library) instead, and that choice is recorded as a [decision](https://github.com/skeswa/kiki/blob/main/journal/decisions/README.md). If that fails too, the work stops. [Build sequencing](../15-build-sequencing.md) owns the step.

`jj op log` [polling](../appendix-a-glossary.md#ext-polling) is not a fallback. kiki does not use it to discover the [frontier](../appendix-a-glossary.md#operation-frontier). Three measured behaviors rule it out:

1. With more than one head, `jj op log` merges them. It writes a new "reconcile divergent operations" operation as a side effect, even under `--ignore-working-copy`.
2. Without `--ignore-working-copy`, it also [snapshots](https://docs.jj-vcs.dev/latest/working-copy/) the [working copy](../appendix-a-glossary.md#ext-working-copy). (A snapshot records the files on disk into a commit.)
3. It can only ever print one head. So it cannot report the state it just destroyed.

### Pinned reads and pinned mutations

A _pinned_ [jj](../appendix-a-glossary.md#ext-jj) command names the exact operation it should run against. A [pinned read](../appendix-a-glossary.md#pinned-read) lets kiki look at the repository without changing it. (A mutation is a change.)

Kiki never observes a managed repository through an unpinned jj command.

- Every read names an exact [operation id](../appendix-a-glossary.md#ext-operation) and ignores the [working copy](../appendix-a-glossary.md#ext-working-copy).
- So does every repository mutation that does not have to write a working copy.
- The only unpinned jj commands are those on the closed list in [Invariants](../02-invariants.md#operation-history-is-a-dag): the working-copy commands, [deliberate integration](../appendix-a-glossary.md#deliberate-integration), and the human passthroughs. (A passthrough is a jj command that `kk` runs for a person.) That list is stated once, there.

The detailed rules:

- **Reads.** Every read names an exact operation and ignores the working copy: `jj --at-op=<op_id> --ignore-working-copy …`.
  - `<op_id>` is a full id the sampler returned, or an [ancestor](../appendix-a-glossary.md#ext-ancestor) already recorded in [`op_history`](schema.md#operation-history-cache).
  - Such a read does not snapshot and does not merge heads.
  - It works in a [stale workspace](https://docs.jj-vcs.dev/latest/working-copy/) (one whose files are behind the repository). It works while several heads exist.
- **`--at-op=@` is not a pin.**
  - With one head, it still [snapshots the working copy](../appendix-a-glossary.md#ext-snapshot) unless `--ignore-working-copy` is also given.
  - With several heads, it fails.
  - Kiki does not use it.
- **Unpinned commands are mutations.**
  - Any jj command that loads the repository without `--at-op` merges the heads when there are several.
  - `status`, `log`, `diff`, `show`, `evolog`, `op log`, `op show`, `bookmark list`, `workspace list`, and `file list` also snapshot the working copy of the [workspace](../appendix-a-glossary.md#workspace) they run in.
  - An unpinned `jj workspace add` or `jj workspace forget` run from the main workspace snapshots the human's main working copy.
  - Kiki treats every unpinned command as a mutation of a managed repository, whatever its name suggests.
- **Pinned mutations.** These run at `--at-op=<head> --ignore-working-copy`: [bookmark](../appendix-a-glossary.md#bookmark) moves, [rebases](../appendix-a-glossary.md#ext-rebase), abandons, pushes, the `jj new` and `jj edit` equivalents, and `jj workspace forget`.
  - `<head>` is the exact head the plan was validated against.
  - The result is a child of that head.
- **`jj workspace add` is pinned without the working-copy flag.**
  - It runs at `--at-op=<head>` and without `--ignore-working-copy`. It must write the new working copy, and jj refuses it otherwise.
  - It creates the workspace and its initial [working-copy commit](../appendix-a-glossary.md#ext-working-copy-commit) in one command, as two operations.
  - It snapshots no other working copy.
- **A pinned mutation can fork the [frontier](../appendix-a-glossary.md#operation-frontier).**
  - If another operation lands between validation and the mutation, the result is a second head.
  - Pinning prevents a silent merge and a silent snapshot. It does not stop two commands from running at the same time.
  - The next sample shows both heads. [Checkpoint tracking](#checkpoint-tracking) counts a [placement](../appendix-a-glossary.md#checkpoint-placement) only in the operations built on it, for exactly this reason.
- **Working-copy commands.** The [boundary snapshot](../appendix-a-glossary.md#boundary-snapshot) and `jj workspace update-stale` in a managed workspace must act on that workspace's working copy. So they cannot be pinned.
  - [`kkd`](../appendix-a-glossary.md#kkd) runs each under the [thread](../appendix-a-glossary.md#thread)'s [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock), only after a sample shows exactly one head. It [attributes](#op-attribution) the resulting operations (records them as kiki's own).
  - It also holds the per-repo [repo jj lock](../appendix-a-glossary.md#repo-jj-lock) around the command, from the single-head sample to the sample taken afterward. Two threads of one repo have different reconciliation locks, so only this [lock](../appendix-a-glossary.md#ext-lock) stops their unpinned commands from running at the same time.
  - It samples again afterward and reads the actual result from the resulting exact operation.
  - It never assumes the command acted on the view it sampled first.
  - The rule that there must be exactly one head applies to these commands only.
  - [Cascade](../05-cascade.md#boundary-snapshot) defines the boundary snapshot.
- **Deliberate integration.** This is what kiki does when there are several heads and a step needs one view.
  - Under the owning lock and the repo jj lock, kiki runs one chosen command that loads the repository, with `--ignore-working-copy`. It samples again. It requires a single head whose parents are the heads it sampled.
  - Integrating a [planned `--no-integrate-operation` result](../05-cascade.md#inspecting-a-planned-result-and-recovery) with `jj op integrate` is the same act and follows the same rule. (Such a result is an operation that jj wrote but has not yet joined to its history.)
  - An integration operation is attributed but never skipped. Its merged view can differ from every parent, so it is classified like any other operation with several parents.
- **The repo jj lock.** There is one [repo jj lock](../appendix-a-glossary.md#repo-jj-lock) per repository.
  - `kkd` holds it around every unpinned working-copy command and every operation-head integration, from the frontier sample that the step depends on to the sample taken afterward.
  - It is short and innermost (always taken last). `kkd` never holds it across a wait: not for an [agent](../appendix-a-glossary.md#ext-agent), a human, a [hook](../appendix-a-glossary.md#ext-hook), or a deadline.
  - Lock order is fixed: the parent thread's lock, then the child thread's lock, then the repo jj lock. The [lifecycle lock](../appendix-a-glossary.md#lifecycle-lock) is a thread's reconciliation lock held for the length of a lifecycle operation, so it takes the same place in that order. [Invariants](../02-invariants.md#locks-and-their-order) defines both locks.
  - Human passthroughs and direct jj use do not take it. Sampling again afterward is what catches them.
- **Human passthroughs.** These are the body of [`kk status`](../09-commands.md#kk-status), and the [overlay](../appendix-a-glossary.md#overlay-tui)'s `d` diff for the thread the caller is in.
  - The [`kk`](../appendix-a-glossary.md#kk) [CLI](../appendix-a-glossary.md#ext-cli) runs them in that thread's workspace, at the human's explicit request.
  - `kkd` never runs them.
  - They may snapshot, like any direct jj use.
  - The status header, `kk status --no-jj`, `kk ls`, the watcher, and every background renderer (code that draws output) use pinned reads only.

## Operation-DAG cache

[jj](../appendix-a-glossary.md#ext-jj)'s operations form a [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph): a graph where an operation can have more than one parent and there are no cycles. kiki keeps its own copy of the parts it needs. This copy is the [operation-history cache](../appendix-a-glossary.md#operation-history-cache). It has four tables (see [State schema](schema.md#operation-history-cache)):

- Each observed operation node (one operation in the graph) is saved in `op_history(repo_id, op_id, committed_at, observed_at, processed_at?)`.
- The parents of each operation are in `op_history_parents(repo_id, op_id, parent_op_id)`, with one row for every parent edge (a link from an operation to one parent).
- Per-view [workspace](../appendix-a-glossary.md#workspace) state lives in `op_workspace_heads(repo_id, op_id, workspace_id, change_id, commit_id)`.
- `op_watch_frontier(repo_id, op_id, observed_at)` stores the current known antichain of operation heads. (An antichain is a set in which no member is an [ancestor](../appendix-a-glossary.md#ext-ancestor) of another.)

A single `parent_op_id` column, or a single "last operation seen" [cursor](../appendix-a-glossary.md#ext-cursor), is not an acceptable implementation of this contract.

### Why the cache is per workspace

The **per-workspace** part of [`op_workspace_heads`](schema.md#operation-history-cache) is essential. [jj](../appendix-a-glossary.md#ext-jj)'s [op log](../appendix-a-glossary.md#ext-operation-log) is shared by the whole repo, but each workspace has its own [`@`](../appendix-a-glossary.md#ext-working-copy-commit). Two examples:

- One operation may change only [workspace](../appendix-a-glossary.md#workspace) A's working-copy commit.
- An [ancestor](../appendix-a-glossary.md#ext-ancestor) rewrite may evolve A, B, and C together, while each workspace retains a distinct `@`.

A [cache](../appendix-a-glossary.md#ext-cache) with only one entry per repo cannot answer either of these questions: “what was workspace B's `@` at this op?” or “which managed workspaces evolved in this op?”

[Transcript](../appendix-a-glossary.md#thread-transcript) [backfill](../appendix-a-glossary.md#backfill) uses this table to anchor rows (to tie each message to a point in repo history):

- It joins (combines the matching rows of) `op_workspace_heads` and `op_history`.
- It may use `committed_at <= entry.timestamp` only after it restricts candidates to one operation-ancestry path that was observed for that workspace.
- Two operations are incomparable when neither is an ancestor of the other. If incomparable candidates have no single latest one by ancestry, the transcript row is `anchor_unknown` (see [`anchor_unknown=TRUE`](../appendix-a-glossary.md#anchor-unknown-true)).
- [Wall-clock](../appendix-a-glossary.md#ext-system-clock) order must not choose between branches of the operation graph.

An `op_workspace_heads` row is inserted only when an op produces a _new_ `@` for the workspace in question, relative to at least one parent view. The transcript lookup picks the latest row at or before the timestamp. That rule handles gaps only on the one ancestry path described above. Timestamps are never used to order or choose between incomparable [jj operations](../appendix-a-glossary.md#ext-operation).

### Updating the thread head

Sometimes a stable [workspace](../appendix-a-glossary.md#workspace) id and [canonical](../appendix-a-glossary.md#ext-canonical) path identify exactly one managed workspace. (A canonical path is a path written in its one standard form.) Whenever they do, two writes occur in the same per-repo [transaction](https://en.wikipedia.org/wiki/Database_transaction): the insertion of a new workspace [`@`](../appendix-a-glossary.md#ext-working-copy-commit), and the update of [`threads.thread_head_commit_id`](schema.md#threads) (the [thread head](../appendix-a-glossary.md#thread-head)).

- The row update follows the [unmerged-frontier](#unmerged-frontier) rule. It is written from a view (the repository as one operation shows it) that every current head agrees on.
- This remains true when the [thread](../appendix-a-glossary.md#thread) is [`ProjectionDiverged`](../appendix-a-glossary.md#projection-divergence) only because of a [bookmark](../appendix-a-glossary.md#bookmark) issue, [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing), or [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess). Those issues do not make `@` ambiguous and must not pause [follows classification](../05-cascade.md#classification).
- A missing workspace record/directory or ambiguous path turns off head updates until repair.

The persisted value is not copied to the bookmark.

- Kiki places the bookmark only at an explicit [placement](../appendix-a-glossary.md#checkpoint-placement): creation, publish, close, detach, or an applied bookmark [repair plan](../appendix-a-glossary.md#repair-plan) ([`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark), [`adopt-bookmark`](../appendix-a-glossary.md#adopt-bookmark), [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target), [`unhide-checkpoint`](../appendix-a-glossary.md#unhide-checkpoint), or the repo-level [`reanchor-history`](../appendix-a-glossary.md#reanchor-history)). Each is [journaled](../appendix-a-glossary.md#lifecycle-journal).
- Between placements, the [expected bookmark target](../appendix-a-glossary.md#expected-bookmark-target) is `bookmark_expected_commit_id`. It follows [jj](../appendix-a-glossary.md#ext-jj)'s own rewrite successors under [Checkpoint tracking](#checkpoint-tracking).
- The expected target is never advanced because `@` advanced.

## Operation-DAG frontier

[Jj operations](../appendix-a-glossary.md#ext-operation) form a [DAG](../appendix-a-glossary.md#ext-dag). They may have multiple concurrent heads, or an integration operation (one that merges heads) with multiple parents. The watcher therefore does not keep a scalar [cursor](../appendix-a-glossary.md#ext-cursor) (a single "last seen" position). It maintains the current observed head [frontier](../appendix-a-glossary.md#operation-frontier) plus per-node `processed_at`:

1. Sample the complete current head set through the [`OpFrontierSampler`](../appendix-a-glossary.md#frontier-sampler) and compare it with the [durable](../appendix-a-glossary.md#ext-durable) [`op_watch_frontier`](schema.md#operation-history-cache). Save newly observed heads before interpreting them.
2. Discover every operation reachable from a current head whose `op_history.processed_at` is null or absent, including every parent edge.
3. Process the operations you found in layers, each parent before its children ([topological order](https://en.wikipedia.org/wiki/Topological_sorting)). Two operations that are [incomparable](#why-the-cache-is-per-workspace) (neither is built on the other) stay unordered. `committed_at` never creates an order between them.
4. For an operation with multiple parents, query each parent's [workspace](../appendix-a-glossary.md#workspace) views. If the result differs from more than one parent, classify it against two things. One is the durable follows anchors, the commits saved for each [follows edge](../appendix-a-glossary.md#follows-edge). The other is the normalized trigger set, the [operations that triggered the intent](schema.md#metadata-and-cascade). If there is no single coherent [base transition](../appendix-a-glossary.md#base-transition), record [`TopologyDiverged`](../appendix-a-glossary.md#topologydiverged) rather than choosing a preferred parent.
5. Mark every completely interpreted node processed, and replace `op_watch_frontier` with the final sampled set of heads (an [antichain](#mechanism)). Do both in the same per-repo [transaction](../appendix-a-glossary.md#ext-transaction) as the resulting `op_history`, `op_history_parents`, `op_workspace_heads`, head-[cache](../appendix-a-glossary.md#ext-cache), [attribution](#op-attribution), and [intent](../appendix-a-glossary.md#sync-intent) changes.

Crash safety:

- A crash before the interpretation transaction leaves reachable nodes unprocessed. kiki safely processes them again from the persisted or freshly sampled `op_watch_frontier`.
- Unique keys make replay [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat).
- When kiki merges operation heads, it may [coalesce](../appendix-a-glossary.md#coalescing) (combine) the trigger ids into one intent. It does so only before [materialization](../appendix-a-glossary.md#materialization), that is, before any file changes. It never rewrites the operation DAG into a false linear “through” range, a straight line from one operation to another.

[`RefreshToFrontier(repo_id)`](../appendix-a-glossary.md#refreshtofrontier) is the synchronous form of this algorithm: the caller waits for it to finish.

- It repeatedly samples the head set and processes the discovered DAG.
- It returns a pinned frontier/view only when the sampled head set is the same before and after the final saving transaction.
- Detach, parent-close [preflight](../appendix-a-glossary.md#preflight), close's [post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck), and any repair that depends on [topology](../appendix-a-glossary.md#ext-topology) (how the commits connect) must call it.
- If no intent exists, that is not evidence that kiki is up to date.

### Unmerged frontier

Several heads can persist until some [jj](../appendix-a-glossary.md#ext-jj) command merges them. Kiki does not merge them by observing.

- **Every head is processed.** Every head's ancestry is processed as above. Some values depend on one view (the repository as one operation shows it): a [workspace](../appendix-a-glossary.md#workspace)'s [`@`](../appendix-a-glossary.md#ext-working-copy-commit), a [bookmark](../appendix-a-glossary.md#bookmark) target, the expected [checkpoint target](../appendix-a-glossary.md#checkpoint-target). Such a value is worked out for each head and is never mixed across heads.
- **Row [caches](../appendix-a-glossary.md#ext-cache) wait for agreement.** A row cache that holds a single value ([`threads.thread_head_commit_id`](schema.md#threads), `threads.bookmark_expected_commit_id`) is written only from a view every current head agrees on. While heads disagree about a [thread](../appendix-a-glossary.md#thread):
  - its cache keeps the last agreed value;
  - status prints "frontier unmerged" in place of that thread's [checkpoint relationship](../appendix-a-glossary.md#checkpoint-relationship);
  - no [projection issue](../appendix-a-glossary.md#projection-issue) is raised from one head's view alone.
- **Callers that need one view.** Some callers of [`RefreshToFrontier`](../appendix-a-glossary.md#refreshtofrontier) need one view: a checkpoint, publish, detach, close, or an explicit [rebase](../appendix-a-glossary.md#ext-rebase). Such a caller requests [deliberate integration](../appendix-a-glossary.md#deliberate-integration), then classifies the integration operation. If heads still disagree after retrying for [`[timeouts] frontier_retry`](../11-configuration.md#timeout-keys), the caller fails without changing anything.
- **kiki's own forks.** A kiki mutation can itself leave two heads. The [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal) that made a placement owns the first integration operation after it. Under [classifier rule 0](#the-classifier), it works out the checkpoint target again in the merged view and places again [deterministically](../appendix-a-glossary.md#ext-deterministic). It does not raise an issue against its own placement.
- **External merges.** When an external command merges the heads first, the merge is an ordinary multi-parent operation and step 4 applies. Two heads that each rewrote the same commit merge into divergent successors (two visible versions of one change) and a [conflicted](../appendix-a-glossary.md#ext-conflict) bookmark. Kiki reports that outcome and does not choose a side.

## Op attribution

Attribution means knowing which operations kiki itself wrote. [jj](../appendix-a-glossary.md#ext-jj) offers no way to set an operation's description from the command line. So kiki does not mark its operations in their text. It attributes them two ways:

1. Every jj command [`kkd`](../appendix-a-glossary.md#kkd) runs carries, in its configuration, an operation user name and host name set for that one run. jj records these on each operation the command writes.
2. `kkd` records, in [`op_attribution`](schema.md#metadata-and-cascade), every [operation id](../appendix-a-glossary.md#ext-operation) each command wrote. These are the operations that are reachable from the sample taken after the command, are not reachable from the head seen before the command, and carry that run's operation user.

One command can write several operations. For example, `jj workspace add` writes two. Each is recorded.

Attribution suppresses one thing only. The watcher does not open a new [cascade intent](../appendix-a-glossary.md#sync-intent) in reaction to an operation that the handler which started it already accounted for.

- Classification still runs on every operation, kiki's included.
- The checkpoint classifier, the workspace-head [cache](../appendix-a-glossary.md#ext-cache), and the [projection](../appendix-a-glossary.md#projection) audit read attributed operations exactly as they read external ones.
- A kiki [rebase](../appendix-a-glossary.md#ext-rebase) that carries [bookmarks](../appendix-a-glossary.md#bookmark) therefore appends a [succession row](schema.md#threads-checkpoints-and-lifecycle) (a record that the bookmark moved to a rewritten commit) for every [thread](../appendix-a-glossary.md#thread) whose bookmark it carried.

External ops (`op_id` not in `op_attribution`) go through reconciliation [classification](../05-cascade.md#classification). Classification is based on state, not command name:

- if the exact evolved parent [base](../appendix-a-glossary.md#base) (the new version of the commit the child builds on) is already an [ancestor](../appendix-a-glossary.md#ext-ancestor) of the managed child's current repository commit, record [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite). The record holds the exact old-base → evolved-base ids. The child's before/after commits are evidence, not the pinned target;
- if the parent's exact [live head](../appendix-a-glossary.md#live-head) advances to a new tip not already in the child's ancestry, record [`ParentAdvance`](../appendix-a-glossary.md#parentadvance) with that exact destination commit;
- if the new [topology](../appendix-a-glossary.md#ext-topology) is ambiguous, moves backward, is [conflicted](../appendix-a-glossary.md#ext-conflict), or does not fit the [follows edge](../appendix-a-glossary.md#follows-edge), record [`TopologyDiverged`](../appendix-a-glossary.md#topologydiverged).

Bookmark changes are kept apart from follows classification:

- Moving, deleting, or recreating the parent bookmark never creates `ParentAdvance`.
- A bookmark change is classified only by [Checkpoint tracking](#checkpoint-tracking). Follows edges continue to use pinned commits and observed live heads.
- The two classifications are independent.
- For example, `jj abandon` deletes a bookmark on the abandoned commit by default. So one external operation can produce both [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing) for the bookmark and `TopologyDiverged` for the abandoned head or owned revision.
- Neither result hides or outranks the other.

### Linear owned-stack validation

In v1, kiki [rebases](../appendix-a-glossary.md#ext-rebase) a child only when the child's [owned stack](../appendix-a-glossary.md#owned-stack) is a simple straight line of [commits](../appendix-a-glossary.md#ext-commit). This section says how kiki checks that.

The classifier checks the [v1 owned-stack contract](../03-threads.md#v1-owned-stack-contract) against one [pinned](#pinned-reads-and-pinned-mutations) operation view. It does so before recording a rebasable [`ParentAdvance`](../appendix-a-glossary.md#parentadvance), and again immediately before executing it.

Let `B` be the exact last-synchronized base, `H` the child's exact [live head](../appendix-a-glossary.md#live-head), and `S` the [revisions](../appendix-a-glossary.md#ext-revision) reachable from `H` after excluding [ancestors](../appendix-a-glossary.md#ext-ancestor) of `B`. Kiki requires:

1. `B` is an ancestor of `H`.
2. `S` has exactly one root (first commit) and that root's only parent is `B`.
3. Every revision in `S` has one parent and forms one uninterrupted chain to `H`; merges, multiple roots, and [conflicted](../appendix-a-glossary.md#ext-conflict) [topology](../appendix-a-glossary.md#ext-topology) fail validation.
4. Every descendant of `S` outside that chain belongs to a registered [follows](../appendix-a-glossary.md#follows) child, and that child passes this same check, and so do its own children. Any unregistered or ambiguous descendant is foreign topology (commits that kiki does not own).

What follows from the check:

- The explicit rebase names the exact validated members of `S`. It never uses a selector that means "all descendants" at the moment jj runs.
- Failure of any condition records [`TopologyDiverged`](../appendix-a-glossary.md#topologydiverged) on the [intent](../appendix-a-glossary.md#sync-intent), with the pinned evidence.
- Kiki does not choose a likely root, silently take in a revision, or perform a partial rebase.
- The discrepancy may concern a missing/moved external [projection](../appendix-a-glossary.md#projection) rather than revision ancestry. In that case kiki records `ProjectionDiverged` as described below.

A single external op may rewrite the commits of several [workspaces](../appendix-a-glossary.md#workspace) in A→B→C. The watcher records a separate [base-transition](../appendix-a-glossary.md#base-transition) intent for every affected workspace. It does not assume repository evolution occurred one hop at a time.

#### Operations do not prove freshness

The watcher detects changes in the repository, not every file [materialization](../appendix-a-glossary.md#materialization) (the update of a [workspace](../appendix-a-glossary.md#workspace)'s files on disk). A direct `jj workspace update-stale` may or may not produce an operation:

- In a non-colocated repository, updating a clean [stale workspace](../appendix-a-glossary.md#ext-stale-workspace) changes its files and leaves the head set unchanged.
- In a [colocated](https://docs.jj-vcs.dev/latest/git-compatibility/) repository ([jj](../appendix-a-glossary.md#ext-jj) 0.46's default for `jj git init`), the same update writes a "reset git head" operation.
- Updating a dirty stale workspace writes a [snapshot](../appendix-a-glossary.md#ext-snapshot) operation and an operation that reconciles it with the rewrite.

The presence or absence of an operation therefore proves nothing about freshness (whether the files match the repository). [`WorkspaceProbe`](../appendix-a-glossary.md#workspaceprobe) at the next managed boundary is the authority on current freshness.

#### kiki's own explicit advance

An explicit advance is a [rebase](../appendix-a-glossary.md#ext-rebase) that kiki starts to move a child onto its parent's new tip. For one, the watcher opens no new [cascade intent](../appendix-a-glossary.md#sync-intent), because the operation is [attributed](#op-attribution).

- Workspace heads and [checkpoint tracking](#checkpoint-tracking) are still classified from it.
- Its reconciliation handler compares the starting and resulting operation views before completing the intent.
- Any other [workspace](../appendix-a-glossary.md#workspace) [jj](../appendix-a-glossary.md#ext-jj) evolved receives a [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite) intent in the same [durable](../appendix-a-glossary.md#ext-durable) result-recording step.

See [Cascade](../05-cascade.md) and [Native evolution](../17-decisions/native-evolution.md).

## Checkpoint tracking

A [bookmark](https://docs.jj-vcs.dev/latest/bookmarks/) is [jj](../appendix-a-glossary.md#ext-jj)'s named pointer to a commit. jj moves a bookmark along with the commit it names.

- Some actions replace the commit with a successor (its rewritten version) and carry the bookmark to it, with no bookmark command. They are a [snapshot](../appendix-a-glossary.md#ext-snapshot), `jj describe`, a [rebase](../appendix-a-glossary.md#ext-rebase), a [squash](../appendix-a-glossary.md#ext-squash) into the commit, and an [ancestor](../appendix-a-glossary.md#ext-ancestor) rewrite made from another [workspace](../appendix-a-glossary.md#workspace).
- The first ordinary edit after [thread](../appendix-a-glossary.md#thread) creation does exactly this.
- `jj new` and `jj commit` do not. They move [`@`](../appendix-a-glossary.md#ext-working-copy-commit) and leave the bookmark behind.

Kiki therefore keeps four facts apart ([D-0005](https://github.com/skeswa/kiki/blob/main/journal/decisions/0005-track-checkpoint-through-native-successors.md)):

1. **Placement.** Where an explicit checkpoint put the bookmark. Each placement appends an [immutable](../appendix-a-glossary.md#ext-immutable) (never changed) [`thread_checkpoints`](schema.md#threads-checkpoints-and-lifecycle) row and sets `checkpoint_commit_id`, `checkpoint_change_id`, and `checkpoint_op_id`.
2. **Native successor tracking.** jj carried the bookmark to a proven rewrite successor, or back to an earlier one (see [native successor](../appendix-a-glossary.md#native-successor)). Kiki appends a `thread_checkpoint_successions` row and updates `bookmark_expected_commit_id`. No issue is raised.
3. **External movement.** Any other change of target is a [projection issue](../appendix-a-glossary.md#projection-issue).
4. **Head advance.** `@` moved and the bookmark stayed. That is the ordinary `current` or `behind` [relationship](#the-relationship), never an issue.

### Checkpoint target and relationship

Every checkpoint places the [bookmark](../appendix-a-glossary.md#bookmark) by one rule (the [checkpoint target](../appendix-a-glossary.md#checkpoint-target) rule). The rule uses the [thread](../appendix-a-glossary.md#thread)'s **[owned chain](../appendix-a-glossary.md#owned-chain)**: the single-parent line of [commits](../appendix-a-glossary.md#ext-commit) that starts just after the thread's (evolved) base and ends at the [live head](../appendix-a-glossary.md#live-head). The base itself is not on the owned chain.

1. The target is the thread's live head.
2. The head may be empty (it changes no files) and undescribed (it has no message). Kiki then walks back along the owned chain to the nearest commit that is not both empty and undescribed. That commit is the target.
3. If the walk reaches the [expected target](../appendix-a-glossary.md#expected-bookmark-target) (`bookmark_expected_commit_id`) first, the bookmark stays where it is. There is nothing new to checkpoint.
4. If the walk leaves the owned chain without finding either one, the [checkpoint](../appendix-a-glossary.md#checkpoint-placement) refuses with "nothing to checkpoint".

[jj](../appendix-a-glossary.md#ext-jj) leaves an empty, undescribed commit as [`@`](../appendix-a-glossary.md#ext-working-copy-commit) after `jj commit` and after `jj workspace add`. A second `jj new` stacks another one on top. Such commits carry no work, and jj refuses to push them.

Creation is the one exception. It places the bookmark on the new thread's first commit, which is empty. That commit's parent is the base, and the base is not on the owned chain.

#### Who may move the bookmark where

- **Checkpoints only move forward.** A [checkpoint](../appendix-a-glossary.md#checkpoint-placement) (creation, publish, close, or detach) only moves the [bookmark](../appendix-a-glossary.md#bookmark) forward along the [owned chain](#checkpoint-target-and-relationship). It never moves it backward or sideways, and it never passes `--allow-backwards`. So a checkpoint refuses when its target is neither equal to nor a [descendant](../appendix-a-glossary.md#ext-ancestor) of `bookmark_expected_commit_id`.
- **Adopt and choose.** The approved [repair plans](../appendix-a-glossary.md#repair-plan) [`adopt-bookmark`](../appendix-a-glossary.md#adopt-bookmark) and [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target) may place the bookmark on the [live head](../appendix-a-glossary.md#live-head) or on any commit on the validated owned chain. That includes a commit behind the [expected target](../appendix-a-glossary.md#expected-bookmark-target). These plans may pass `--allow-backwards`.
- **Restore.** [`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark) puts the bookmark back on the expected target. [jj](../appendix-a-glossary.md#ext-jj) may see that as a backward move, so the plan may pass `--allow-backwards`. It still needs no approval in the thread's own context; applied to a different thread, it needs a one-shot approval. It is offered only while the expected target is visible.
- **Unhide.** [`unhide-checkpoint`](../appendix-a-glossary.md#unhide-checkpoint) may also pass the flag.
- **Never off the chain.** Kiki never places the bookmark on a commit that is off the owned chain. v1 has no plan for that. First, someone fixes the shape of the commits with jj, for example with a [rebase](../appendix-a-glossary.md#ext-rebase) that puts the commit on the chain. Then an adopt or choose plan is applied.

[Threads](../03-threads.md#who-may-move-the-bookmark-where) owns this rule. [Commands](../09-commands.md#bookmark-plans) owns the table of plans.

#### The relationship

The [checkpoint relationship](../appendix-a-glossary.md#checkpoint-relationship) shown by status is `current | behind | ahead | diverged`. It is defined purely by comparing `bookmark_expected_commit_id` with the [live head](../appendix-a-glossary.md#live-head), tested on the [owned chain](#checkpoint-target-and-relationship):

- `current`: the [expected target](../appendix-a-glossary.md#expected-bookmark-target) equals the head, or equals the commit the [checkpoint target](../appendix-a-glossary.md#checkpoint-target) rule picks. In the second case every commit above the expected target is empty and undescribed, so there is nothing new to checkpoint. It is the state right after `jj commit` and right after [`kk reopen`](../09-commands.md#kk-reopen);
- `behind`: the head is any other [descendant](../appendix-a-glossary.md#ext-ancestor) of the expected target;
- `ahead`: the head is an ancestor of the expected target, for example after `jj edit` of an earlier commit;
- `diverged`: anything else, for example after `jj rebase -r` moved the bookmarked commit somewhere else.

Notes on this test:

- This test, and the successor tests below, need only the owned chain: a single-parent path that starts just after the [thread](../appendix-a-glossary.md#thread)'s (evolved) base and ends at its head. The base is excluded. A commit on that path is "on the validated path" in the rules below.
- The [owned-stack contract](#linear-owned-stack-validation) has a condition about foreign descendants (commits on top that kiki does not own). It applies only to explicit [rebase](../appendix-a-glossary.md#ext-rebase) plans. An unregistered descendant does not change a relationship or block successor tracking.
- Unresolved [bookmark](../appendix-a-glossary.md#bookmark) issues are reported separately, by name, beside the relationship. They do not change it.
- While the [frontier](../appendix-a-glossary.md#operation-frontier) is [unmerged](#unmerged-frontier) and its heads disagree about the thread, status prints "frontier unmerged" instead of a relationship.
- `ahead` and `diverged` are not issues, but a checkpoint cannot move forward from them. Publish, close, and detach stay blocked for such a thread until [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target) is applied. That plan is offered for a thread with no open issue whose relationship is `ahead` or `diverged`.

`jj workspace add` at a checkpoint creates a new empty [working-copy commit](../appendix-a-glossary.md#ext-working-copy-commit) whose parent is the checkpoint. A reopened thread's live head is that new [commit](../appendix-a-glossary.md#ext-commit). So a freshly reopened thread reads `current`. The rule for a `Closed` thread ([`bookmark_expected_commit_id == thread_head_commit_id`](#closed-threads)) is about the archived head, which is the close checkpoint's target.

### The classifier

The classifier decides, for each operation, what happened to each [thread](../appendix-a-glossary.md#thread)'s [bookmark](../appendix-a-glossary.md#bookmark). The numbered rules below are tried in order.

- The classifier runs for each thread and each processed operation `O`, kiki's own operations included.
- It runs in the same per-repo [transaction](../appendix-a-glossary.md#ext-transaction) that records `O`'s `op_workspace_heads` rows.
- It reads only `O`'s exact view (the repository as `O` shows it).
- [Placements](../appendix-a-glossary.md#checkpoint-placement) and [successions](schema.md#threads-checkpoints-and-lifecycle) (recorded rewrites) both count only for operations built on them.

Let `E` be the [expected target](../appendix-a-glossary.md#expected-bookmark-target) in `O`'s parent view. To find it, take the commit of the latest placement whose `placed_op_id` is an [ancestor](../appendix-a-glossary.md#ext-ancestor) of `O`. Then apply every succession row of that placement whose `op_id` is an ancestor of `O`. One case reaches further back: a `Reverted` row can return to a row of an earlier placement (see the undo rule under rule 5). Then `E` is the commit that earlier row recorded.

0. If an unfinished [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal) owns a bookmark change in `O`, the journal decides. This covers the journal's own placement and the first integration operation after it. This is the existing rule under [Projection audit](#projection-audit-detect-broadly-repair-narrowly).
1. Read the bookmark at `O`: whether it is present, whether it is [conflicted](../appendix-a-glossary.md#ext-conflict), and its target set. If it is absent, also read every bookmark name `O` changed relative to its parent view, local and remote.
2. The bookmark is conflicted, or names more than one target: [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted). This test comes first, because [jj](../appendix-a-glossary.md#ext-jj) can mark a bookmark conflicted while it still names `E` as its only target. That happens after a fetch that deleted the tracked remote bookmark while the local one had moved. It also happens after one of two divergent successors was abandoned. A conflicted bookmark is conflicted, not unchanged and not moved.
3. The target is exactly `E`: nothing changes. `jj new` and `jj commit` end here. [`@`](../appendix-a-glossary.md#ext-working-copy-commit) advanced and was recorded in `op_workspace_heads`; the bookmark did not move. After `jj commit` the relationship is still `current`, because the new head is empty and undescribed on top of the expected target. Once that head has content or a description, it is `behind`. If the thread has an open bookmark issue, reaching this rule resolves it automatically. The reason is that a later operation shows the bookmark unconflicted on the expected target, which is the proven expected state.
4. The bookmark is absent. First test for a rename. It is a rename only when all of these hold in this one operation `O`:
   - the thread's bookmark name is gone, meaning it has no local target and no tracked remote bookmark of that name remains;
   - exactly one local bookmark name is new at `O`. It is not conflicted. Its single target is exactly `E`, or a successor of `E` that rule 5 accepts in `O` itself;
   - `O` changes no [remote](../appendix-a-glossary.md#ext-remote) bookmark and no `@git` bookmark (jj's record of the branch in Git), and is not an import or a fetch;
   - no other thread holds the new name.

   Then kiki adopts the new name as the thread's bookmark name in the same transaction and appends a `thread_bookmark_renames` row.
   - A rename appends no placement row.
   - It appends a succession row only when the target also moved to a proven successor in `O`, exactly as rule 5 would.
   - When metadata ownership (the record of who may rewrite a name or description) ships, the adopted name is marked human-owned, as [Metadata](../08-metadata.md#bookmark-names) requires.

   Anything less certain is [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing), or [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) as defined below:
   - several new names;
   - a new name on a different target;
   - a name another thread holds;
   - a new name that appears in a later operation;
   - the old name still present anywhere in `O`'s view;
   - a rename of a [published](../07-publishing.md) thread, whose tracked remote bookmark keeps the old name.

   `E` may be [hidden](https://docs.jj-vcs.dev/latest/glossary/) (no longer visible in the repository) at `O`. That is the usual result of `jj abandon`. It is also the usual result of a fetch that finds a merged [pull request](../appendix-a-glossary.md#ext-pull-request)'s branch deleted and abandons the now-unreachable commit.

   **`CheckpointAbandoned`** means that three things are true: the bookmark is absent, the expected target is hidden at the observed operation, and rule 5 accepts no visible successor. When that holds here, the issue kiki raises is `CheckpointAbandoned`, not `BookmarkMissing`. It is a bookmark issue like the other three. Because its expected target is hidden by definition, [`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark) is never offered for it.

5. The bookmark names a single, unconflicted target `N ≠ E`.
   - **Undo.** kiki decides from evidence in the repository at `O`, not from the name of the command that wrote `O`. The rule holds whoever made the move. It treats the move as an undo when both of these hold:
     - **(a) An earlier row recorded exactly `N` as this thread's expected target.** The row may be any `thread_checkpoints` row (its placed commit) or any `thread_checkpoint_successions` row (its `to_commit_id`) of this thread, on `O`'s ancestry. It does not have to belong to the current placement. `N` is visible at `O`.
     - **(b) No successor recorded after that row is still visible at `O`.** The successors are the `to_commit_id` commits of every later succession row that had not already been reverted.

     A real `jj undo`, `jj redo`, `jj op revert`, or `jj op restore` hides the later successors, so it passes (b). This evidence rule needs a proof test on the pinned jj version (see [Testing](../14-testing.md#checkpoints-and-bookmark-tracking)).

     Then the expected target goes back to `N`. Kiki appends a succession row of kind `Reverted` that names the earlier row it returns to. Every placement and succession row recorded after that earlier row then counts as reverted in the views of operations built on `O`. The rows themselves are not edited. No issue is raised.
     - This covers the undo of a tracked rewrite, where `E` is hidden at `O`.
     - It also covers the undo of a placement, where `E` stays visible. That includes a human `jj undo` of kiki's own placement operation: the bookmark returns to the earlier expected target, and so does kiki's record. Test (b) looks at later succession rows only. A later placement moved the bookmark and rewrote no commit, so its placed commit does not have to be hidden.
     - A move back to an earlier recorded target while a later recorded successor is still visible fails (b) and falls to rule 6 as [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved). A hand-made `jj bookmark set --allow-backwards` usually ends there, because it hides nothing.

   - **[Native successor](../appendix-a-glossary.md#native-successor).** Otherwise `N` is a native successor only if all of these hold:
     - **Predecessor evidence.** An operation's [predecessor](https://docs.jj-vcs.dev/latest/glossary/) record lists `E` among the predecessors of `N`. The record may be `O`'s own. It may also be that of an ancestor of `O` that is not already an ancestor of the operation that established `E`. Kiki reads it at the exact operation, for example with `jj --at-op=<O> --ignore-working-copy evolog`. The entries of that command name each [commit](../appendix-a-glossary.md#ext-commit), the operation that wrote it, and its predecessors. A description, a matching tree, or a matching [change id](../appendix-a-glossary.md#ext-change) is not evidence.
     - **The old target is hidden.** `E` is no longer visible at `O`.
     - **The change is not [divergent](https://docs.jj-vcs.dev/latest/glossary/).** `N`'s change id has exactly one visible commit at `O`.
     - **Same change, or a proven place on the thread.** If `N` has the change id of `E`, the successor is accepted with kind `SameChange`. `N` may instead have a different change id. Two examples are the "remaining" commit of `jj split`, and the parent that a [squash](../appendix-a-glossary.md#ext-squash) of the bookmarked commit folded into. Then the successor is accepted with kind `PredecessorOtherChange` only when both of these hold:
       - the thread's lifecycle, or its `projection_resume_lifecycle` (the state it returns to after repair), is `Active`; and
       - `N` is that thread's exact [live head](../appendix-a-glossary.md#live-head) at `O` or lies on its [owned chain](#checkpoint-target-and-relationship).

       The owned chain starts just after the base. So a successor that lands on the base, on a parent thread's commit, or on [trunk](../appendix-a-glossary.md#ext-trunk) is not accepted. It is `BookmarkMoved` under rule 6.
   - **Squash variants.** A squash of the bookmarked commit can go into a commit other than its parent: its child, or an earlier commit on the chain. Such a squash abandons `E` and moves the bookmark to `E`'s parent, while a different commit records `E` as a predecessor. For an `Active` thread, kiki accepts `N` with kind `PredecessorOtherChange` when all of these hold:
     - `E` is hidden at `O`;
     - `N` lies on the validated path (so `N` is not the base); and
     - a commit on that path, or the live head, records `E` as a predecessor under the evidence rule above.

     The row names that evidence commit. When `E` was the first commit of the chain, its parent is the base, and the move is `BookmarkMoved`.

   On acceptance, kiki appends the succession row and updates `bookmark_expected_commit_id` and `bookmark_expected_op_id`. `checkpoint_commit_id` and the placement history do not change.

6. Anything else is `BookmarkMoved`:
   - a target with no predecessor evidence;
   - a move to an unrelated commit;
   - a backward or sideways move that is not an undo under rule 5;
   - a different-change successor that is off the owned chain (the base, a parent thread's commit, and trunk are all off it); and
   - any different-change successor of a closed thread.

#### Closed threads

A closed [thread](../appendix-a-glossary.md#thread) has no [workspace](../appendix-a-glossary.md#workspace). Its checkpointed commit can still be rewritten when an [ancestor](../appendix-a-glossary.md#ext-ancestor) is rewritten from another workspace.

- [The classifier](#the-classifier) accepts only `SameChange` and `Reverted` [successions](schema.md#threads-checkpoints-and-lifecycle) for it.
- The same [transaction](../appendix-a-glossary.md#ext-transaction) moves the archived `thread_head_commit_id` to `N`. So the closed [invariant](../appendix-a-glossary.md#ext-invariant) `bookmark_expected_commit_id == thread_head_commit_id` keeps holding.

#### Additional rules

- **Several operations.** Operations are classified one at a time in [topological order](../appendix-a-glossary.md#ext-topological-order). So a chain `E → … → N` across several unprocessed operations is proved one step per operation. A step's operation may carry no predecessor record: it was written by an older [jj](../appendix-a-glossary.md#ext-jj), or its record was discarded. Such a step has no evidence and falls to [rule 6](#the-classifier).
- **Multi-parent operations.** Compute `E` for each parent. (`E` is the expected target.) If the parents agree, or only one parent's side changed the [bookmark](../appendix-a-glossary.md#bookmark), classify the merged view by rules 2–6. If both sides rewrote `E`, jj produces divergent successors and a [conflicted](../appendix-a-glossary.md#ext-conflict) bookmark, and rule 2 applies.
- **Unmerged heads.** [Unmerged frontier](#unmerged-frontier) applies. Placement and succession rows count only for the operations built on them. The row [cache](../appendix-a-glossary.md#ext-cache) moves only when every head agrees. No issue is raised from one head's view.
- **An unresolved bookmark issue pauses successor tracking.** While [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing), [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved), [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted), or [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) is unresolved for a [thread](../appendix-a-glossary.md#thread), the classifier records later observations on that issue and does not move the [expected target](../appendix-a-glossary.md#expected-bookmark-target). The issue ends in one of two ways: rule 3 resolves it automatically, or an applied [`kk repair` bookmark plan](../09-commands.md#bookmark-plans) sets the target again.
  - Every applied plan is a placement that appends a [`thread_checkpoints`](schema.md#threads-checkpoints-and-lifecycle) row. The row's `reason` names the plan.
  - [`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark) (`RepairRestore`) recreates or moves the bookmark to the expected target, `bookmark_expected_commit_id`. It never moves it to the older placed commit. It needs no approval in the thread's own context, and a one-shot approval when applied to a different thread.
  - [`adopt-bookmark`](../appendix-a-glossary.md#adopt-bookmark) (`RepairAdopt`) places it at the single observed target. It is offered for `BookmarkMoved` when that target is the [live head](../appendix-a-glossary.md#live-head) or on the [owned chain](../appendix-a-glossary.md#owned-chain). It needs a one-shot approval.
  - [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target) (`RepairChoose`) places it at the live head or at an on-chain commit the caller names with `--target <commit>`. It is offered for any bookmark issue. It needs a one-shot approval.
  - [`unhide-checkpoint`](../appendix-a-glossary.md#unhide-checkpoint) (`RepairUnhide`) is described in the next rule.
- **Restore never targets a hidden [commit](../appendix-a-glossary.md#ext-commit).** A restore plan is offered only while the expected target is visible in the pinned view (not [hidden](https://docs.jj-vcs.dev/latest/glossary/)). Placing a bookmark on a hidden commit makes it visible again beside its successor and can create a [divergent change](https://docs.jj-vcs.dev/latest/glossary/). When the expected target is hidden, the plans are:
  - `choose-bookmark-target`, which is always the way out when the expected target is hidden; and
  - for `CheckpointAbandoned`, the `unhide-checkpoint` plan. It first makes the abandoned commit visible again and then places the bookmark on it. It is offered only when unhiding would not create a divergent change. It needs a one-shot approval.
- **The target becomes hidden under an open issue.** Tracking is paused while a bookmark issue is open. If the expected target later becomes hidden, the open issue stays as it is, and its record notes that the target is now hidden. No second issue is added. `restore-bookmark` is withdrawn, and `choose-bookmark-target` is the way out.
- **A closed thread with `CheckpointAbandoned`.** This is common after a squash-merged [pull request](../appendix-a-glossary.md#ext-pull-request) and a fetch.
  - It is reported on `kk ls --all` and `kk repair`. It is not a loud [attention event](../appendix-a-glossary.md#attention-event).
  - The thread stays `Closed`. It does not move to `ProjectionDiverged`.
  - It blocks only `kk reopen`.
  - It has three exits: `unhide-checkpoint` followed by reopen; `choose-bookmark-target` onto a visible commit of the thread's archived owned chain, followed by reopen; or destroy when destroy ships.

- **A dirty stale update can conflict the bookmark.** Sometimes `jj workspace update-stale` leaves a [workspace](../appendix-a-glossary.md#workspace)'s unsnapshotted edits in a second divergent successor. Then a bookmark on that workspace's commit becomes conflicted across both successors. That is `BookmarkConflicted`. It is evidence for the edit-recovery path in [Cascade](../05-cascade.md#unsnapshotted-edit-recovery), not a reason to pick a successor.

A [checkpoint placement](../appendix-a-glossary.md#checkpoint-placement) names the commit jj already records. Close, detach, and publish [probe](../appendix-a-glossary.md#workspaceprobe) every affected workspace and require a clean pinned head. The caller prepares dirty tracked files (with edits that jj has not recorded) in a [separate approved snapshot operation](../09-commands.md#kk-thread-snapshot).

### Operation history rewritten

`jj op abandon` rewrites operation history. So does anything else that rewrites the ancestry of the operation head. It can discard operations kiki recorded, and it gives every later operation a new id. (`jj util gc` is not a cause. It only removes operations that are already unreachable.)

The watcher checks each recorded operation, not only the heads. History was rewritten when any recorded operation that was an [ancestor](../appendix-a-glossary.md#ext-ancestor) of the last recorded [frontier](../appendix-a-glossary.md#operation-frontier) is no longer reachable from the current frontier. [jj](../appendix-a-glossary.md#ext-jj)'s constant root operation (the first one, the same in every repo) is never counted.

This catches an ordinary `jj op abandon` in the middle of the log. On jj 0.46.0, that command keeps the older [operation ids](../appendix-a-glossary.md#ext-operation) and changes the newer ones. So some recorded operations still exist, and a test that asks only "does any head descend from any recorded operation?" would miss it.

[Predecessor evidence](#the-classifier) and operation ancestry for the lost operations are then gone. Kiki cannot classify what happened to each thread across the gap.

There are two cases:

- **Nothing a [thread](../appendix-a-glossary.md#thread) depends on changed.** This is the case when every thread's observed [bookmark](../appendix-a-glossary.md#bookmark) equals its [cached](../appendix-a-glossary.md#ext-cache) `bookmark_expected_commit_id`, and every [managed workspace](../appendix-a-glossary.md#workspace)'s [`@`](../appendix-a-glossary.md#ext-working-copy-commit) equals its cached `thread_head_commit_id`. Kiki [re-anchors](../appendix-a-glossary.md#re-anchoring) silently:
  - it records an [`op_history_anchors`](schema.md#operation-history-cache) row (a new starting point) naming the sampled heads;
  - from then on, it evaluates placements and successions relative to that anchor, with the cached [expected targets](../appendix-a-glossary.md#expected-bookmark-target) as its starting values.
- **Otherwise** kiki raises exactly one repo-level issue, [`OperationHistoryRewritten`](../appendix-a-glossary.md#operationhistoryrewritten). The issue records each thread whose bookmark or head differs, with its observed bookmark state.
  - Before approval, kiki raises no per-thread bookmark issue for the gap. Without the discarded record, it cannot tell a [native successor](../appendix-a-glossary.md#native-successor) from an external move.
  - While the issue is unresolved, checkpoint, publish, close, detach, and explicit [rebase](../appendix-a-glossary.md#ext-rebase) are blocked for the listed threads.
  - Between detection and approval, no anchor row exists. Bookmark classification is paused in that repo, because it needs operation ancestry that the rewrite removed. It resumes from the anchor recorded on approval. Workspace heads are still read from the current frontier.
  - The way out is the repo-level plan [`reanchor-history`](../appendix-a-glossary.md#reanchor-history). [`kk repair --repo`](../09-commands.md#repository-operation-history) diagnoses repo-level issues for the caller's repo. `kk repair --repo --apply <plan-id>` applies one. The plan needs a one-shot approval with repo scope. (`kk repair --all` covers every thread in the caller's repo. It never crosses repos.)

`reanchor-history` works per thread. The plan lists every affected thread with its observed bookmark state. On approval, kiki records the new anchor. Then, for each listed thread:

- **The bookmark is usable.** It is present, it is not [conflicted](../appendix-a-glossary.md#ext-conflict), and it is on the [live head](../appendix-a-glossary.md#live-head) or on the [owned chain](#checkpoint-target-and-relationship). Kiki records a fresh placement (`reason = Reanchor`) at the observed commit, against the current operation. The bookmark does not move. `Reanchor` is not excused from the placement rules.
- **Every other listed thread.** Kiki raises the matching per-thread issue at the new anchor: [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing), [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted), or [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved). The ordinary bookmark plans then fix it.

## Projection audit: detect broadly, repair narrowly

A [projection](../appendix-a-glossary.md#projection) is something outside kiki's database that should match a [thread](../appendix-a-glossary.md#thread)'s record: its [bookmark](../appendix-a-glossary.md#bookmark), its [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace) record, its path, or its [terminal group](../appendix-a-glossary.md#terminal-group). Not every projection failure is represented by a [jj operation](../appendix-a-glossary.md#ext-operation). So the [op-log watcher](../appendix-a-glossary.md#op-log-watcher) feeds a second check, the projection audit.

The audit runs:

- at [daemon](../appendix-a-glossary.md#ext-daemon) boot, after op-log [catch-up](#daemon-restart-catch-up);
- for every [`kk ls`](../09-commands.md#kk-ls);
- before switch/lifecycle commands;
- after relevant filesystem or terminal-runtime notifications.

The audit compares stable database identity with what it observes:

- jj workspace records, [canonical](../appendix-a-glossary.md#ext-canonical) paths (paths in their one standard form), and bookmark targets;
- two terminal inputs defined in [Terminal runtime](terminal-runtime.md): [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime) snapshots of the current [server instance](../appendix-a-glossary.md#server-instance), and [`ProcessSupervisor`](../appendix-a-glossary.md#processsupervisor) survivor scans of recorded [process](../appendix-a-glossary.md#ext-process) identities.

Bookmark targets are judged by [Checkpoint tracking](#checkpoint-tracking), not by equality with the last placement.

At minimum the audit records these [durable](../appendix-a-glossary.md#ext-durable) [`thread_projection_issues`](schema.md#threads-checkpoints-and-lifecycle):

- [`WorkspaceDirectoryMissing`](../appendix-a-glossary.md#workspacedirectorymissing)
- [`WorkspaceRecordMissing`](../appendix-a-glossary.md#workspacerecordmissing)
- [`WorkspacePathMismatch`](../appendix-a-glossary.md#workspacepathmismatch)
- [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing)
- [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved)
- [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted)
- [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) (see [the classifier](#the-classifier), rule 4)
- [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing)
- [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess)

### Terminal and process issues

[`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) covers every way a [thread](../appendix-a-glossary.md#thread) can lose its bound terminal:

- the recorded [server instance](../appendix-a-glossary.md#server-instance) is gone;
- the [terminal group](../appendix-a-glossary.md#terminal-group) is gone;
- the `agent` role's [pane launcher](../appendix-a-glossary.md#pane-launcher) ended;
- a [cold restore](../appendix-a-glossary.md#cold-restore) replaced every [process](../appendix-a-glossary.md#ext-process);
- an unrequested live handoff (running processes moved to a new server process) was observed.

A [harness](../appendix-a-glossary.md#harness) that exits under a live `agent` launcher is not `TerminalMissing`. It retires that [incarnation](../appendix-a-glossary.md#incarnation), and the same launcher awaits the next [gate](../appendix-a-glossary.md#launch-gate).

[`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) is a standing issue. An [orphan](../appendix-a-glossary.md#orphan) is one of two things:

- **A survivor.** A recorded process identity that is alive with no current [binding](../appendix-a-glossary.md#terminal-binding), and that is not a member of a container on the current server instance. (Here a container is a [Rex session](../appendix-a-glossary.md#rex-session) and what is in it.)
- **A [harness remnant](../appendix-a-glossary.md#harness-remnant).** Any [descendant](../appendix-a-glossary.md#ext-child-process) of a live `agent` launcher, other than the launcher itself, while no incarnation is live. A remnant need not have been recorded before.

Rules for `OrphanedProcess`:

- The [orphan scan](../appendix-a-glossary.md#orphan-scan) raises it. The scan runs at these times:
  - at [`kkd`](../appendix-a-glossary.md#kkd) start, before any thread is reported `Active`;
  - whenever the `server_instance_id` changes;
  - before provisioning a replacement terminal group or opening a gate for a replacement incarnation;
  - before any step that forgets or deletes a [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace).
- It blocks exactly replacement, [materialization](../appendix-a-glossary.md#materialization), and deletion.
- The plan that resolves it is [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans). It needs a one-shot approval.
  - For a remnant, the plan runs [freeze](../appendix-a-glossary.md#freeze) discovery, which starts from the launcher and finds and stops the processes that belong to it. For a survivor, it uses the recorded identities.
  - It records the processes it finds as `FreezeDiscovery` rows in [`process_records`](schema.md#terminals-and-processes), under the approval.
  - It terminates them with [verified exit](../appendix-a-glossary.md#verified-exit).

Members of terminal containers are not orphans:

- An [unbound container](../appendix-a-glossary.md#unbound-container) is a terminal container on the current server instance with no current binding. That includes a group whose binding ended because its `agent` launcher died while the group itself survived.
- Its member processes are terminal members, not orphans. The same holds for a recorded role process that is a [pane](../appendix-a-glossary.md#ext-pane) member on the current instance, except a harness remnant under a live `agent` launcher.
- [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) and [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) list unbound and [remnant](../appendix-a-glossary.md#remnant-container) containers with their processes and remove them. Before either plan may run, no recorded process may survive outside the listed containers.
- After an observed server handoff, kiki does not prove the identity of the processes that moved. The new peer is a server `kkd` did not start. Kiki ends the old [`terminal_servers`](schema.md#tables) row, which ends its bindings and raises `TerminalMissing`, and records the new peer as `Unverified`. It provisions nothing there. The fix is [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server), and after it `restart-terminal` for each thread.

An unrecorded same-[UID](../appendix-a-glossary.md#ext-uid) [holder](../appendix-a-glossary.md#holder) of the workspace (a process of the same OS user that kiki never recorded) is treated differently:

- It is not a standing issue and never blocks an `Active` thread's [boundaries](../appendix-a-glossary.md#safe-boundary).
- It matters only to an operation that deletes the workspace. There, it makes the scan's result `Unknown` unless the approved plan names that exact holder identity as accepted.

A [Rex](../appendix-a-glossary.md#rex) session or pane that exists, or that a server restored, is never evidence that either issue is resolved. [Terminal runtime](terminal-runtime.md#runtime-changes-are-reconciliation) defines the cases.

### Detection and repair

Detection:

- Detection records expected and observed values before it notifies anyone.
- It moves an `Active` or `Closed` [thread](../appendix-a-glossary.md#thread) that is otherwise coherent (consistent) to [`ProjectionDiverged`](../appendix-a-glossary.md#projection-divergence). It keeps the prior lifecycle as the repair target, the state to return to.
- There is one exception. A `Closed` thread with [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) stays `Closed`. The issue is recorded and reported on `kk ls --all` and `kk repair`, and it blocks only `kk reopen`.
- Audits take the [lifecycle state](../appendix-a-glossary.md#thread-lifecycle-states) into account. A closed thread is expected to lack a [workspace](../appendix-a-glossary.md#workspace) and a [terminal binding](../appendix-a-glossary.md#terminal-binding), but it still requires its checkpoint [bookmark](../appendix-a-glossary.md#bookmark).
- A surviving recorded [process](../appendix-a-glossary.md#ext-process) is an [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) for a closed thread too. It moves that thread from `Closed` to `ProjectionDiverged`, with `Closed` as the repair target.

Automatic resolution:

- The audit may fix something automatically only when there is one possible fix and every identity stays the same. The book calls such a fix a [unique, identity-preserving normalization](../03-threads.md#what-kiki-repairs-by-itself). Two examples:
  - a path is spelled differently, but the stable [jj](../appendix-a-glossary.md#ext-jj) workspace id leads to the same filesystem object;
  - one exact operation proves an external `jj bookmark rename` under [classifier rule 4](#the-classifier).
- [Native successor](../appendix-a-glossary.md#native-successor) tracking is not a repair. It is the proven expected state, recorded as it happens.
- The same holds for the undo rule, and for the automatic resolution of a bookmark issue once the bookmark is again unconflicted on the [expected target](../appendix-a-glossary.md#expected-bookmark-target).

Explicit repair:

- Each of these requires an explicit [`kk repair`](../09-commands.md#kk-repair) choice recorded in the issue and [lifecycle journals](../appendix-a-glossary.md#lifecycle-journal):
  - recreating a workspace directory, reattaching a workspace record, or repointing a moved directory ([`recreate-workspace`](../appendix-a-glossary.md#recreate-workspace), [`reattach-workspace`](../appendix-a-glossary.md#reattach-workspace), [`repoint-workspace`](../appendix-a-glossary.md#repoint-workspace));
  - restoring, adopting, choosing, or unhiding a bookmark target ([`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark), [`adopt-bookmark`](../appendix-a-glossary.md#adopt-bookmark), [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target), [`unhide-checkpoint`](../appendix-a-glossary.md#unhide-checkpoint)), which is also how a [conflicted](../appendix-a-glossary.md#ext-conflict) bookmark is resolved;
  - provisioning a replacement [terminal group](../appendix-a-glossary.md#terminal-group) ([`restart-terminal`](../appendix-a-glossary.md#restart-terminal));
  - restarting an [agent](../appendix-a-glossary.md#ext-agent) ([`restart-agent`](../appendix-a-glossary.md#restart-agent));
  - terminating [orphans](../appendix-a-glossary.md#orphan) ([`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans)).
- [Commands](../09-commands.md#every-issue-and-its-plan) owns the table that maps each issue to its plan and approval.
- Kiki never takes missing state to mean a successful close.
- A missing terminal group or ended `agent` role is never reported as a live `Active` agent.

### What each issue still allows

[Projection divergence](../appendix-a-glossary.md#projection-divergence) does not stop all observation. For each issue, the audit works out what kiki may still do (its capabilities):

| Issue                                                                                                                                                                                                                                                                       | Safe observation while unresolved                                                                                                                                                                                                                                                 | Mutations blocked                                                                                                                                                                                                                                                                                                                                                                              |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing) / [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved) / [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted) / [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) | keep recording the exact history of the workspace's [`@`](../appendix-a-glossary.md#ext-working-copy-commit); keep classifying it as a [follows](../appendix-a-glossary.md#follows) parent; record later [bookmark](../appendix-a-glossary.md#bookmark) observations on the issue | checkpoint, publish, close, detach until the bookmark plan is resolved; [native successor](../appendix-a-glossary.md#native-successor) tracking for that [thread](../appendix-a-glossary.md#thread)                                                                                                                                                                                            |
| [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing)                                                                                                                                                                                                              | continue exact workspace-`@` history and follows-parent classification                                                                                                                                                                                                            | delivery at an agent [boundary](../appendix-a-glossary.md#safe-boundary); [workspace](../appendix-a-glossary.md#workspace) [materialization](../appendix-a-glossary.md#materialization); lifecycle mutation except an approved [`restart-terminal`](../appendix-a-glossary.md#restart-terminal), [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal), or destroy plan |
| [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess)                                                                                                                                                                                                              | continue exact workspace-`@` history and follows-parent classification                                                                                                                                                                                                            | activating the [launch gate](../appendix-a-glossary.md#launch-gate) of a replacement [incarnation](../appendix-a-glossary.md#incarnation); workspace materialization; forgetting or deleting the workspace                                                                                                                                                                                     |
| uniquely identified [`WorkspacePathMismatch`](../appendix-a-glossary.md#workspacepathmismatch)                                                                                                                                                                              | continue observation through the stable workspace id while the automatic fix of the path is saved                                                                                                                                                                                 | path-dependent workspace mutation                                                                                                                                                                                                                                                                                                                                                              |
| [`WorkspaceDirectoryMissing`](../appendix-a-glossary.md#workspacedirectorymissing) / [`WorkspaceRecordMissing`](../appendix-a-glossary.md#workspacerecordmissing) / ambiguous path                                                                                          | no workspace-head observation is claimed                                                                                                                                                                                                                                          | all workspace and follows-source mutation                                                                                                                                                                                                                                                                                                                                                      |

An unresolved issue may still block a thread from acting as a [cascade](../appendix-a-glossary.md#cascade-reconciliation) child, even while its exact head safely acts as a follows source (a parent for other threads). A closed thread has no checkpoint, publish, close, or detach to block. For a closed thread, `CheckpointAbandoned` blocks only `kk reopen`.

Code that uses the audit must ask for the specific capability it needs. It must not decide only from `lifecycle == Active`.

### Mismatches owned by a lifecycle saga

Lifecycle [sagas](../appendix-a-glossary.md#saga) (multi-step operations such as create and close) own their expected temporary mismatches.

- The audit consults the exact lifecycle operation and completed-step journal before raising an issue. So a [bookmark](../appendix-a-glossary.md#bookmark) move during checkpoint is not taken for a problem. Neither is a missing [terminal group](../appendix-a-glossary.md#terminal-group) after the journaled terminal-group close request.
- An unexpected mismatch first fails that operation.
- [Compensation](../appendix-a-glossary.md#compensation) (undoing the operation's steps) then does one of two things. It restores the operation's coherent `Active` or `Closed` target. Or it records a normal [projection issue](../appendix-a-glossary.md#projection-issue) with that stable resume lifecycle and enters `ProjectionDiverged`.
- A temporary state (such as `CloseCommit`) never becomes the state a [projection](../appendix-a-glossary.md#projection) issue returns to.
- On the other hand, a mismatch that no journal expected cannot be ignored as lifecycle activity.

## Daemon-restart catch-up

On [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) restart, the watcher runs an op-log [catch-up](#daemon-restart-catch-up) _before_ the [transcript](../appendix-a-glossary.md#thread-transcript) JSONL [backfill](../appendix-a-glossary.md#backfill). ([JSONL](https://jsonlines.org/) is a file format with one [JSON](../appendix-a-glossary.md#ext-json) record per line.)

Catch-up applies the [operation-DAG frontier algorithm](#operation-dag-frontier) from every [durable](../appendix-a-glossary.md#ext-durable) frontier member to the complete current head set. Then it queries each registered [workspace](../appendix-a-glossary.md#workspace)'s view at each discovered op:

```
jj -R <workspace_root> --at-op=<op_id> --ignore-working-copy log -r '@' --no-graph -T 'change_id ++ " " ++ commit_id ++ "\n"'
```

About this command:

- `<op_id>` is always a full [operation id](../appendix-a-glossary.md#ext-operation), never [`@`](../appendix-a-glossary.md#ext-working-copy-commit).
- The command neither snapshots nor merges heads.
- It succeeds in a [stale workspace](../appendix-a-glossary.md#ext-stale-workspace) and while several heads exist.
- The `-R <workspace_root>` is required, because [jj](../appendix-a-glossary.md#ext-jj) resolves `@` from the selected workspace. There is no `jj log --workspace` flag to rely on.
- A workspace that jj has forgotten has no `@` in later views, and the query fails for it. That is [`WorkspaceRecordMissing`](../appendix-a-glossary.md#workspacerecordmissing) evidence, not an empty head.

The rest of the catch-up pass:

- The same pass reads each [thread](../appendix-a-glossary.md#thread)'s [bookmark](../appendix-a-glossary.md#bookmark) at each discovered operation and runs [the classifier](#the-classifier).
- A recorded operation that was an [ancestor](../appendix-a-glossary.md#ext-ancestor) of the last recorded [frontier](../appendix-a-glossary.md#operation-frontier) may no longer be reachable from the current frontier. If any is not, catch-up applies [Operation history rewritten](#operation-history-rewritten) before anything else.
- [`kkd`](../appendix-a-glossary.md#kkd) inserts a row for each `(op_id, workspace_id)` pair where `@` differs from the workspace's previous row. The insert is [idempotent](../appendix-a-glossary.md#ext-idempotent) on the unique key: repeating it adds no second row.

## Retention

Retention means how long kiki keeps the [cache](../appendix-a-glossary.md#operation-history-cache) rows, and how many there can be.

- There are at most `op-log-size × workspace-count` workspace-view rows.
- The parent-edge rows and the small [frontier](../appendix-a-glossary.md#operation-frontier) add `O(op-log-size)` state.
- Kiki keeps the rows for as long as the [repo is registered](../09-commands.md#repo-registry).

## Tests

The watcher is tested inside the whole system, by [fast end-to-end tests](../14-testing.md#what-a-fast-end-to-end-test-runs) that change a real [jj](../appendix-a-glossary.md#ext-jj) repository. The _logic_ of interpreting operations, in `AncestryQuery` and `OpAttribution`, is complicated enough that it [may also have unit tests](../14-testing.md#when-a-unit-test-is-allowed).
