# Native evolution and workspace materialization

> Superseded in part by [D-0021](https://github.com/skeswa/kiki/blob/main/journal/decisions/0021-follow-finished-revisions.md).

[jj](https://docs.jj-vcs.dev/latest/) is the [version-control](../appendix-a-glossary.md#ext-version-control) tool kiki drives. When you rewrite a commit in jj, jj rewrites the commits built on top of it by itself. This note calls that "native evolution". A jj [workspace](../appendix-a-glossary.md#workspace) is a [working directory](../appendix-a-glossary.md#ext-working-directory) with its own files. Updating those files to match is called [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization). This note records why kiki treats the two as separate events.

## Decision

Kiki distinguishes [jj](../appendix-a-glossary.md#ext-jj) repository evolution from on-disk [workspace](../appendix-a-glossary.md#workspace) [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization).

### When an ancestor is rewritten

When an [ancestor](../appendix-a-glossary.md#ext-ancestor) revision is rewritten, [jj](../appendix-a-glossary.md#ext-jj) may immediately evolve descendant commits and the [working-copy commit](https://docs.jj-vcs.dev/latest/glossary/) recorded for another [workspace](../appendix-a-glossary.md#workspace). The other workspace's files can remain stale (out of date).

Kiki then does the following:

1. It compares before/after [operation views](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/op-log-watcher.md#pinned-reads-and-pinned-mutations) and the [follows](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows) edge's [last synchronized base](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#synchronized-base).
2. It records a [`NativeRewrite`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#nativerewrite) containing the exact `from_base_commit → to_base_commit` transition.
3. It waits for the managed [agent](../appendix-a-glossary.md#ext-agent)'s [safe boundary](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#safe-boundary).
4. It verifies that the current child still descends from `to_base_commit`.
5. It [materializes](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization) the child's current jj state.

It does not [rebase](../appendix-a-glossary.md#ext-rebase) history jj already evolved. It does not pin a child working-copy commit that may evolve again before the boundary.

### When a parent gains a new commit

A parent's persisted [workspace](../appendix-a-glossary.md#workspace) head may gain a new [commit](../appendix-a-glossary.md#ext-commit) that is not already an [ancestor](../appendix-a-glossary.md#ext-ancestor) of the following child. [jj](../appendix-a-glossary.md#ext-jj) has no knowledge of kiki's [follows edge](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows-edge). So kiki records a [`ParentAdvance`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#parentadvance) intent. It explicitly [rebases](../appendix-a-glossary.md#ext-rebase) the child's provably single-parent [owned stack](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#owned-stack) onto that exact commit at the child's [safe boundary](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#safe-boundary).

The [thread](../appendix-a-glossary.md#thread) [bookmark](../appendix-a-glossary.md#bookmark) is [checkpointed](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/03-threads.md#the-bookmark-is-a-checkpoint) separately. It is not treated as the [live head](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head), because jj does not move it merely when `jj new` creates a child. jj does move it when the commit it names is rewritten; [D-0005](https://github.com/skeswa/kiki/blob/main/journal/decisions/0005-track-checkpoint-through-native-successors.md) records how kiki tracks that.

## Why

The earlier design treated both cases as delayed explicit [rebases](../appendix-a-glossary.md#ext-rebase). That model conflicts with [jj](../appendix-a-glossary.md#ext-jj)'s native [descendant](../appendix-a-glossary.md#ext-ancestor) evolution. By the time the [op-log](https://docs.jj-vcs.dev/latest/operation-log/) watcher sees an ancestor rewrite, the repository may already contain successor [commits](../appendix-a-glossary.md#ext-commit) for every descendant [workspace](../appendix-a-glossary.md#workspace). Running another generic rebase is redundant at best and targets the wrong state at worst.

The revised model gives each layer one job:

- jj owns revisions, successor commits, operation history, and stale-workspace detection;
- kiki owns:
  - the [follows](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows) intent;
  - the classification of exact [base transitions](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#base-transition);
  - safe [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization);
  - edit recovery;
  - the explanation to the [agent](../appendix-a-glossary.md#ext-agent);
  - acknowledgement.

## Multi-hop consequence

A single [jj operation](../appendix-a-glossary.md#ext-operation) may logically evolve B and C in A→B→C, across several [follows edges](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows-edge) at once. Kiki records separate [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization) intents for every affected [workspace](../appendix-a-glossary.md#workspace). Each workspace moves on disk only at its own managed-agent boundary.

An explicit [`ParentAdvance`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#parentadvance) on B may likewise cause [jj](../appendix-a-glossary.md#ext-jj) to evolve C. C receives [`NativeRewrite`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#nativerewrite), not a second explicit [rebase](../appendix-a-glossary.md#ext-rebase).

## Direct jj limitation

Kiki remains an [ambient coordinator](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#ambient-coordinator): it watches and reacts, and does not stand between the human and [jj](../appendix-a-glossary.md#ext-jj). A human may run `jj` directly in a stale child [workspace](../appendix-a-glossary.md#workspace). That command may [materialize](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization) the new state before kiki's boundary.

Some materialization changes files without producing a new op-log head, so the watcher alone cannot observe it. (On jj 0.46.0 this holds for a clean [stale workspace](../appendix-a-glossary.md#ext-stale-workspace) in a non-colocated repository; a [colocated](https://docs.jj-vcs.dev/latest/git-compatibility/) repository records an operation for the same update. Either way an operation is not freshness evidence.)

The hard guarantee is therefore about kiki-controlled mutations for the managed [agent](../appendix-a-glossary.md#ext-agent). It is not about gatekeeping every same-[UID](../appendix-a-glossary.md#ext-uid) process (one run by the same user). Kiki [probes](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#workspace-probe) current workspace state at every boundary and informs the agent even when there was no new operation.

## Unsnapshotted edits

Unsnapshotted edits are file changes that [jj](../appendix-a-glossary.md#ext-jj) has not yet recorded in a commit.

`jj workspace update-stale` can preserve unsnapshotted edits in a [divergent](https://docs.jj-vcs.dev/latest/glossary/) or [conflicted](../appendix-a-glossary.md#ext-conflict) successor while placing a different clean successor on disk. Treating command success as successful recovery would therefore hide work from the managed [agent](../appendix-a-glossary.md#ext-agent). A [bookmark](../appendix-a-glossary.md#bookmark) on the affected commit becomes conflicted in the same step.

Immediately before [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization), kiki runs a non-mutating [`WorkspaceProbe`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#workspaceprobe).

- `FreshClean` and `FreshDirty` need no update for a [`NativeRewrite`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#nativerewrite).
- `StaleClean` may take the normal materialization path.
- Any dirty or indeterminate state that must be mutated [hard-pauses](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#hard-pause) the agent and runs [`WorkspaceRecovery`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#workspacerecovery) outside the source [workspace](../appendix-a-glossary.md#workspace). The [intent](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#sync-intent) enters `RecoveryRequired` in the [transaction](../appendix-a-glossary.md#ext-transaction) that records the bundle.

Recovery runs these steps:

1. It first saves a byte-and-hash [bundle](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#recovery-bundle) of changed and untracked non-ignored paths.
2. It then invokes jj's stale-workspace recovery.
3. It enumerates all divergent successors.
4. It verifies where the edits landed.
5. It selects a conflict-bearing result only when edit preservation can be proved.

The original design required a person to choose. The current [recovery steps](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#recovery-steps) also let an authorized script select a verified successor. Kiki never resumes the agent in a clean working tree that merely makes the edits harder to find.

## Later records

Added 2026-11-16. The reasoning above stands. Two later records refine what surrounds it:

- [D-0005](https://github.com/skeswa/kiki/blob/main/journal/decisions/0005-track-checkpoint-through-native-successors.md) tracks the checkpoint [bookmark](../appendix-a-glossary.md#bookmark) through [jj](../appendix-a-glossary.md#ext-jj)'s native rewrite successors. The same native evolution this note describes for commits also carries bookmarks.
- [D-0004](https://github.com/skeswa/kiki/blob/main/journal/decisions/0004-use-herdr-as-terminal-runtime.md) moved terminal hosting to [Herdr](../appendix-a-glossary.md#ext-herdr), and [D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md) supersedes it by moving terminal hosting to [Rex](../appendix-a-glossary.md#rex). The [safe boundary](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#safe-boundary) stays a [harness](../appendix-a-glossary.md#harness) proof; no terminal observation substitutes for it.

The jj 0.46.0 rerun also established that kiki must read every view at an exact [operation id](../appendix-a-glossary.md#ext-operation) with the [working copy](../appendix-a-glossary.md#ext-working-copy) ignored, and that [no supported command lists all operation heads](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/op-log-watcher.md#frontier-sampling-is-a-proof-requirement). The [Op-log watcher](../13-architecture/op-log-watcher.md) chapter carries those contracts.

## Implementation gate

The [CLI](../appendix-a-glossary.md#ext-cli) [proof of concept](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/15-build-sequencing.md#proof-of-concept) must validate these pieces before the production [`JjBackend`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/crates.md#where-each-named-module-lives) contract is frozen (no longer changed):

- [`WorkspaceProbe`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#workspaceprobe),
- `jj workspace update-stale`,
- divergent-successor enumeration,
- the [`OpFrontierSampler`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#frontier-sampler), and
- the `--no-integrate-operation` / `jj op integrate` flow.

It must validate them with:

- unsnapshotted edits,
- [conflicts](../appendix-a-glossary.md#ext-conflict),
- concurrent [operations](../appendix-a-glossary.md#ext-operation),
- [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) crashes,
- direct [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization) with no new op-log head, and
- multi-workspace [descendant](../appendix-a-glossary.md#ext-ancestor) evolution.
