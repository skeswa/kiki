# Transcript anchoring design note

> Transcripts come after v1, as [D-0020](https://github.com/skeswa/kiki/blob/main/journal/decisions/0020-build-v1-for-one-developer.md) says. The watcher this note names was replaced by [D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md).

The [thread transcript](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-transcript) is kiki's locally stored record of the conversation in a [thread](../appendix-a-glossary.md#thread). Each row is "anchored": tied to the piece of work it was about.

Transcript rows are anchored to [jj](https://docs.jj-vcs.dev/latest/) [change ids](https://docs.jj-vcs.dev/latest/glossary/), so local recall follows the user's mental model of work, not individual rewritten commit [hashes](../appendix-a-glossary.md#ext-hash). (In jj, a change keeps the same change id when it is rewritten, while each rewrite gets a new [commit id](../appendix-a-glossary.md#ext-commit).)

[`change_id`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/schema.md#transcript) is the primary alignment key (the main id that ties a row to its work). `commit_id` is captured as a historical snapshot. It is not kept current as the change is amended or [rebased](../appendix-a-glossary.md#ext-rebase).

## Live capture

While kiki is running, [JSONL](https://jsonlines.org/) entries are anchored to the [workspace](../appendix-a-glossary.md#workspace)'s current [`@`](../appendix-a-glossary.md#ext-working-copy-commit) as known by the [op-log](https://docs.jj-vcs.dev/latest/operation-log/) [watcher](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#op-log-watcher). (`@` is the workspace's current working-copy commit. The [op log](../appendix-a-glossary.md#ext-operation-log) is [jj](../appendix-a-glossary.md#ext-jj)'s record of every operation.)

## Backfill

[Backfill](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#backfill) means filling in rows for a time when kiki was not running.

If kiki was down while an [agent](../appendix-a-glossary.md#ext-agent) ran, restart-time [`@`](../appendix-a-glossary.md#ext-working-copy-commit) is the wrong anchor for old entries. [Backfill reconstructs](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/06-transcript.md#backfill) the anchor from per-workspace [jj](../appendix-a-glossary.md#ext-jj) op history (see the [operation-history cache](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#operation-history-cache)).

The per-workspace dimension is required because jj's [op log](../appendix-a-glossary.md#ext-operation-log) is shared by the whole repo, while each workspace has its own `@`.

If no reliable anchor exists for an entry, kiki records [`anchor_unknown=true`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#anchor-unknown-true). Anchor-aware queries (those that look rows up by anchor) skip those rows by default. Recent and search queries include them.
