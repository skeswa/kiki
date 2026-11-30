# Thread head and lifecycle sagas

> Superseded in part by [D-0021](https://github.com/skeswa/kiki/blob/main/journal/decisions/0021-follow-finished-revisions.md) (what a child follows), [D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md) (how interrupted work is finished), and [D-0026](https://github.com/skeswa/kiki/blob/main/journal/decisions/0026-close-through-gates-and-trash.md) (closing).

A [thread](../appendix-a-glossary.md#thread) is kiki's unit of work: a named sequence of revisions in [jj](https://docs.jj-vcs.dev/latest/). This note records two decisions. The first is which commit counts as a thread's current tip. The second is how kiki runs multi-step actions, such as creating or closing a thread, so that a crash partway through does no harm.

## Decision

### The live head and the bookmark

An active [thread](../appendix-a-glossary.md#thread)'s [live head](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head) is the exact [commit](../appendix-a-glossary.md#ext-commit) at its managed [workspace](../appendix-a-glossary.md#workspace)'s [`@`](../appendix-a-glossary.md#ext-working-copy-commit), persisted as [`thread_head_commit_id`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/schema.md#threads-checkpoints-and-lifecycle). (`@` is [jj](../appendix-a-glossary.md#ext-jj)'s name for a workspace's current working-copy commit.)

Its [bookmark](../appendix-a-glossary.md#bookmark) is a human-facing checkpoint, reopen handle, and publication [projection](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection). Kiki moves that bookmark only at [explicit checkpoints](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/03-threads.md#what-a-checkpoint-does) such as activation, publish, detach, and close. It does not assume jj moves a bookmark when `jj new` creates a child [revision](../appendix-a-glossary.md#ext-revision).

### The owned stack

V1 defines the [thread](../appendix-a-glossary.md#thread)'s [owned stack](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#owned-stack) as the provable single-parent chain from its exact [synchronized base](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#synchronized-base) to `thread_head_commit_id`. A merge, multiple candidate roots, or foreign [topology](../appendix-a-glossary.md#ext-topology) becomes [`TopologyDiverged`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#topologydiverged) and requires a human decision.

### Lifecycle sagas

Thread creation, close, reopen, repair, and destroy are [durable](../appendix-a-glossary.md#ext-durable) [sagas](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#saga). A saga is a multi-step action where each step is written down before it runs. Every external step and [compensation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#compensation) (undo step) is [journaled](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#lifecycle-journal).

- Creation launches the [harness](../appendix-a-glossary.md#harness) last, after [credentials](../appendix-a-glossary.md#ext-credential) and isolated [hook](../appendix-a-glossary.md#ext-hook) settings are durable. It enters `Active` only after that [incarnation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#incarnation) proves exclusive boundary control in its [ready handshake](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#ready-handshake).
- Under the same rule, a thread being reopened remains [`Closed`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-lifecycle-states) until then.
- Close runs these steps:
  1. It [freezes](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#freeze) the complete managed [process tree](../appendix-a-glossary.md#ext-child-process).
  2. It proves the final plan still matches the [foreground approval](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/04-authority.md#two-phase-foreground-approval).
  3. It checkpoints the exact frozen commit without [snapshotting](../appendix-a-glossary.md#ext-snapshot).
  4. It reconciles child detaches.
  5. It closes the [thread](../appendix-a-glossary.md#thread)'s [terminal group](../appendix-a-glossary.md#terminal-group) only after those steps succeed.

Crash recovery continues from persisted saga state. It does not claim that [SQLite](https://www.sqlite.org/), [jj](../appendix-a-glossary.md#ext-jj), the filesystem, the terminal runtime, and a harness [process](../appendix-a-glossary.md#ext-process) share one [transaction](https://en.wikipedia.org/wiki/Database_transaction).

### Destroy

The optional abandonment mode below was removed by [D-0015](https://github.com/skeswa/kiki/blob/main/journal/decisions/0015-create-only-bookmarks-and-preserve-revisions.md).

Destroy removes kiki's thread identity and local [projections](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection) but preserves [jj](../appendix-a-glossary.md#ext-jj) [revisions](../appendix-a-glossary.md#ext-revision) by default. An optional mode abandons revisions. It is approved separately, and it names only the exact linear chain that was validated and that nothing refers to.

Once an irreversible destroy step is recorded, failure enters [`DestroyFailed`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-lifecycle-states). Recovery may finish that plan. It may not infer that the old active or closed [thread](../appendix-a-glossary.md#thread) still exists intact.

## Why

[Jj](../appendix-a-glossary.md#ext-jj) has no active [bookmark](../appendix-a-glossary.md#bookmark) that automatically follows ordinary child creation. (A bookmark does follow a rewrite of the commit it names; see the note below.) Treating the bookmark as a live [thread](../appendix-a-glossary.md#thread) tip can therefore make [follows](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows) classification and publication silently target an older commit. The [workspace](../appendix-a-glossary.md#workspace) view is already the authoritative live projection. Persisting its exact head makes that relationship explicit.

Likewise, cross-system “atomic spawn” and “atomic close” are not implementable promises. ("Atomic" means all-or-nothing.) A [durable](../appendix-a-glossary.md#ext-durable) [saga](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#saga) does three things:

- it exposes partial progress;
- it makes [compensation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#compensation) [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat); and
- it prevents a failed post-stop check from returning a thread whose [agent](../appendix-a-glossary.md#ext-agent) and [terminal group](../appendix-a-glossary.md#terminal-group) are gone to `Active`.

## Deliberate limits

Kiki does not do any of these:

- move the [bookmark](../appendix-a-glossary.md#bookmark) to follow [`@`](../appendix-a-glossary.md#ext-working-copy-commit) after every observed [jj operation](../appendix-a-glossary.md#ext-operation),
- maintain a hidden second bookmark,
- infer arbitrary [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph) ownership, or
- attempt universal automatic repair.

[Projection](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection) mismatches are repaired automatically only when the intended state is provable. Otherwise [`ProjectionDiverged`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection-divergence) and [`kk repair`](../09-commands.md#kk-repair) keep the choice with the human.

## Later records

Added 2026-11-16. Two numbered records supersede specific parts of this note. The decision itself (the [workspace](../appendix-a-glossary.md#workspace) [`@`](../appendix-a-glossary.md#ext-working-copy-commit) is the [live head](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head), the [bookmark](../appendix-a-glossary.md#bookmark) is a checkpoint, lifecycle work is a [durable](../appendix-a-glossary.md#ext-durable) [saga](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#saga)) stands.

- [D-0005](https://github.com/skeswa/kiki/blob/main/journal/decisions/0005-track-checkpoint-through-native-successors.md) supersedes the original wording that kiki "moves that bookmark only at explicit checkpoints" and the fixed [expected target](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#expected-bookmark-target) that followed from it. Kiki still _places_ the bookmark only at explicit checkpoints. Between placements [jj](../appendix-a-glossary.md#ext-jj) itself carries the bookmark to rewrite successors of the commit it names. (The first snapshot after creation does this.) Kiki tracks a [proven successor](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#native-successor) instead of raising a [projection issue](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection-issue). `jj new` still leaves the bookmark behind, which is the case this note reasoned from.
- [D-0004](https://github.com/skeswa/kiki/blob/main/journal/decisions/0004-use-herdr-as-terminal-runtime.md) superseded this note's [tmux](../appendix-a-glossary.md#ext-tmux) commitments by moving terminal hosting to [Herdr](../appendix-a-glossary.md#ext-herdr). [D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md) supersedes D-0004 in turn. Threads are now hosted in [terminal groups](../appendix-a-glossary.md#terminal-group) on a [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). The saga reasoning is unchanged and carries one more consequence. A terminal runtime's close reply is not proof that [processes](../appendix-a-glossary.md#ext-process) exited, so close verifies exit by OS process identity before it forgets the jj workspace.

Round 3 review notes, added 2026-11-16. These notes point forward to the current contract. They do not change the reasoning above.

- **The base is not on the [owned chain](../appendix-a-glossary.md#owned-chain).** This note describes the [owned stack](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#owned-stack) as the chain "from its exact synchronized base to `thread_head_commit_id`". Read that as starting just after the base. A bookmark that lands on the base itself is [`BookmarkMoved`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#bookmarkmoved). See [Checkpoint target and relationship](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/op-log-watcher.md#checkpoint-target-and-relationship).
- **Who moves the bookmark.** Checkpoints only move the bookmark forward along the owned chain. Approved [repair plans](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#repair-plan) ([`adopt-bookmark`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#adopt-bookmark), [`choose-bookmark-target`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#choose-bookmark-target), [`restore-bookmark`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#restore-bookmark), [`unhide-checkpoint`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#unhide-checkpoint), and the repo-level [`reanchor-history`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#reanchor-history)) are also placements, and some of them may move it backward. Kiki never places it off the owned chain.
- **Close order.** The close list above is a summary. The current order adds a [holder scan](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#holder), a [final proof](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#final-proof), and termination of the frozen processes with [verified exit](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#verified-exit) before the terminal group's close request. The [`close-without-terminal`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#close-without-terminal) and [`restart-terminal`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#restart-terminal) plans are journaled the same way. See the step lists in [State schema](../13-architecture/schema.md).
