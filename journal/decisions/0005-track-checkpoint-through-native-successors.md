# D-0005: Track the checkpoint bookmark through jj's native successors

- Recorded: 2026-11-16
- Decided by: agent, 2026-11-16, under the owner's instruction to resolve the checkpoint inconsistency explicitly without redefining the checkpoint bookmark as the live head; source: the 2026-10-30 jj experiments and the 2026-11-16 rerun on jj 0.46.0
- Topic: Checkpoint bookmark and projection audit
- Supersedes: the "kiki moves the bookmark only at explicit checkpoints" and fixed expected-target wording in [Thread head and lifecycle sagas](../../docs/reference/book/17-decisions/thread-head-and-sagas.md)
- Superseded by: [D-0021](0021-follow-finished-revisions.md), which simplifies tracking

## Decision

A [bookmark](../../docs/reference/book/appendix-a-glossary.md#bookmark) is [jj](https://docs.jj-vcs.dev/latest/)'s named pointer to a commit. Each kiki
[thread](../../docs/reference/book/appendix-a-glossary.md#thread) has one, used as a checkpoint: a saved point to reopen or
publish from.

The checkpoint bookmark stays a checkpoint. Kiki still _places_ it only at
explicit checkpoints, and it is still never the [live head](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head) or a
[follows](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows) target. What changes is the
[expected target](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#expected-bookmark-target) between placements. Kiki keeps
four facts apart:

1. **Placement history.** Each explicit checkpoint appends an [immutable](../../docs/reference/book/appendix-a-glossary.md#ext-immutable) row:
   the exact [commit](../../docs/reference/book/appendix-a-glossary.md#ext-commit), change, and operation where kiki put the bookmark.
2. **[Native successor](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#native-successor) tracking.** Sometimes jj itself
   carries the bookmark to a rewrite successor of the expected commit. When
   the operation's predecessor record proves that, kiki advances the expected
   target and appends a succession row. No issue is raised.
3. **External movement.** Any other change of target is a
   [projection](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#projection-divergence) issue for `kk repair`. That covers a
   different unrelated commit, a [conflicted](../../docs/reference/book/appendix-a-glossary.md#ext-conflict) bookmark, divergent successors,
   deletion, or a move without predecessor evidence.
4. **Head advance.** `jj new` or `jj commit` moves [`@`](../../docs/reference/book/appendix-a-glossary.md#ext-working-copy-commit) and leaves the bookmark
   behind. That is an ordinary relationship, not an issue.

Three refinements followed from probes on jj 0.46.0 the same day:

- `jj undo` of a tracked succession pops the expected target back instead of
  raising an issue.
- A `jj bookmark rename` proven in one local operation is normalized, not
  reported as a deletion.
- A [checkpoint targets](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#checkpoint-target) the live head or, when that head is the empty commit jj
  leaves after `jj commit`, its parent. It refuses to move the bookmark
  backward or sideways. The relationship vocabulary is
  `current | behind | ahead | diverged`.

For an active thread, a successor in a different change is accepted only when
it is the live head or lies on the validated [owned chain](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#owned-stack).
Such a successor is the result of `jj split` or of [squashing](../../docs/reference/book/appendix-a-glossary.md#ext-squash) the bookmarked
commit into its parent. For a closed thread only a same-change successor is
accepted, and the archived head advances with it.

## Why

[jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) [bookmarks](../../docs/reference/book/appendix-a-glossary.md#bookmark) follow rewrites. The first ordinary edit after `kk new` snapshots
the [working copy](../../docs/reference/book/appendix-a-glossary.md#ext-working-copy), rewrites the checkpointed commit, and moves the bookmark to
its successor with no bookmark command. Under the earlier fixed
`checkpoint_commit_id` rule that was [`BookmarkMoved`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#bookmarkmoved). So every [thread](../../docs/reference/book/appendix-a-glossary.md#thread) would
have entered repair on its first edit, and every closed thread on any [ancestor](../../docs/reference/book/appendix-a-glossary.md#ext-ancestor)
rewrite. Reproduced on jj 0.44.0 and 0.46.0.

## Alternatives and consequences

- **Require repair for every move.** Keeps the old wording and makes normal use
  unusable.
- **Let the [bookmark](../../docs/reference/book/appendix-a-glossary.md#bookmark) follow [`@`](../../docs/reference/book/appendix-a-glossary.md#ext-working-copy-commit).** Redefines the checkpoint as the [live head](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#live-head) and
  loses the reopen and publication meaning.
- **Same-change successors only, even when active.** Sends every `jj split` of a
  freshly created [thread](../../docs/reference/book/appendix-a-glossary.md#thread)'s first commit to repair, against the promise that
  direct [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) use stays ordinary.

Successor tracking depends on jj's operation predecessor record being readable
at an exact operation. Where it is missing, the move is external and goes to
repair.

## Links

- Contract: [Threads](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/03-threads.md#thread-identity), [Op-log watcher](../../docs/reference/book/13-architecture/op-log-watcher.md), [State schema](../../docs/reference/book/13-architecture/schema.md)
- Evidence: [Herdr foundations and jj integration](../../docs/research/herdr-jj.md), [2026-11-16 revalidation](../investigations/2026/2026-11-16-herdr-jj-revalidation.md)
- Related: [D-0004](0004-use-herdr-as-terminal-runtime.md)
