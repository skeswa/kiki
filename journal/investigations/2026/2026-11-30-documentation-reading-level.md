# Can a high-school reader follow every section of the docs?

- Date: 2026-11-30
- Type: Outcome
- Topic: Reading level and links
- Request: “Ensure that all of our docs target a high school reading level and aggressively use links othet documents to explain terms, phrases, and concepts that require prior context, knowledge or experience”

## Summary

Every current document now passes a reading check, and every section links its
special terms at first use. The [glossary](../../../docs/reference/book/appendix-a-glossary.md)
gained about 120 entries, most of them for industry words. The work was meant to
change wording and links only, not any rule.

The review also found places where the book may contradict itself. Those were
left as they were, and they are listed below for the owner to decide.

## What was done

1. A script wrapped known words in links, about 8,000 of them. With link markup
   removed, the text of every file except the glossary matched the starting text
   exactly.
2. Eight reviewers (the lead [agent](../../../docs/reference/book/appendix-a-glossary.md#ext-agent)
   and seven others) read the chapters and the dated records. They split hard
   sentences, explained jargon, and fixed links that had the wrong sense.
3. The linking rule was added to [AGENTS.md](../../../AGENTS.md#documentation-language).

Retained evidence, published probes, and the two dated research reports keep
their bytes, as the [placement rules](../../README.md) require. Dated records got
links, short explanations, and shorter sentences. Their header lines, which
record who decided what, did not change.

## Checks

- The `plain-docs` checker finds no hard or long sentence in a current document,
  with two exceptions. One is a table of quoted test names in
  [Build sequencing](../../../docs/reference/book/15-build-sequencing.md). The
  other is the header lines of some decision records.
- A script compared each book chapter before and after the hand edits. Every
  heading and code block matched. No number was lost, and no code name was lost
  except for two rewordings that were then checked by hand.
- 195 outside links were opened and worked. Links added later were opened one at a
  time.
- No link on the built site points to a missing section.
- `mise run check` passed.

The scripts measure sentences, words, and links. They cannot prove that the text
is clear or that every sentence means exactly what it did. Each reviewer read
their own changes against the starting text. No second reader checked all of them.

## Possible contradictions to resolve

These come from reading, not from tests. Each one needs a check before any change.

| Where                                                                                                                                                                                   | Question                                                                                                                                                                                                                                                                                                                                                                                                                        |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Daemon](../../../docs/reference/book/13-architecture/daemon.md), [Harness adapter](../../../docs/reference/book/13-architecture/harness-adapter.md)                                    | When `kkd` cannot be reached, a hook blocks whether or not the marker exists ([D-0013](../../decisions/0013-prove-admission-and-delivery.md)). Other passages still say the marker is what tells the hook to block, or that a call may run until `kkd` returns. [Testing](../../../docs/reference/book/14-testing.md) and [Build sequencing](../../../docs/reference/book/15-build-sequencing.md) step 2a have similar wording. |
| [Daemon](../../../docs/reference/book/13-architecture/daemon.md), [gRPC](../../../docs/reference/book/13-architecture/grpc.md), [Commands](../../../docs/reference/book/09-commands.md) | Does the `REX_BLOCK` check accept a member of the same OS session, or only a descendant process?                                                                                                                                                                                                                                                                                                                                |
| [Commands](../../../docs/reference/book/09-commands.md), [Authority](../../../docs/reference/book/04-authority.md)                                                                      | Do `retry-close` and `retry-destroy` need an approval when applied to a different thread?                                                                                                                                                                                                                                                                                                                                       |
| [Commands](../../../docs/reference/book/09-commands.md)                                                                                                                                 | The `kk init` approval binds a “derived repo id”, but the repo has no id yet. Unregister gives two lists of what its approval covers.                                                                                                                                                                                                                                                                                           |
| [Commands](../../../docs/reference/book/09-commands.md), [Storyboard](../../../docs/reference/book/10-interface/storyboard.md)                                                          | Does `kk publish --downstack` publish ancestors or descendants?                                                                                                                                                                                                                                                                                                                                                                 |
| [Threads](../../../docs/reference/book/03-threads.md), [Invariants](../../../docs/reference/book/02-invariants.md)                                                                      | Does an owned stack start at the owned-stack base or at the synchronized base? A root thread has no synchronized base.                                                                                                                                                                                                                                                                                                          |
| [Op-log watcher](../../../docs/reference/book/13-architecture/op-log-watcher.md)                                                                                                        | The issue tables leave out `TerminalMoved`, which [State schema](../../../docs/reference/book/13-architecture/schema.md) lists.                                                                                                                                                                                                                                                                                                 |
| [State schema](../../../docs/reference/book/13-architecture/schema.md)                                                                                                                  | The per-repo `credentials` table has no `credential_hash` column. `prompt_requests` lists no columns.                                                                                                                                                                                                                                                                                                                           |
| [Terminal runtime](../../../docs/reference/book/13-architecture/terminal-runtime.md)                                                                                                    | Every recorded process is a root, but a root whose parent is not the server is unknown. The harness's parent is the launcher.                                                                                                                                                                                                                                                                                                   |
| [Daemon](../../../docs/reference/book/13-architecture/daemon.md)                                                                                                                        | “It runs after the preflight and before nothing else changes” looks like a slip. “The session's socket” looks left over from Herdr.                                                                                                                                                                                                                                                                                             |
| [Crates](../../../docs/reference/book/13-architecture/crates.md)                                                                                                                        | The text names two paths that read a secret from disk, and then lists more. “Fifth client” does not match the list.                                                                                                                                                                                                                                                                                                             |
| [Configuration](../../../docs/reference/book/11-configuration.md)                                                                                                                       | Can environment variables or `--config` set the keys that only the user's config file may set?                                                                                                                                                                                                                                                                                                                                  |
| Home page, [Publishing](../../../docs/reference/book/07-publishing.md)                                                                                                                  | The home page says “auto-archive” and shows close folding work into main. The book says kiki proposes a close, and close does not merge.                                                                                                                                                                                                                                                                                        |
| [Storyboard](../../../docs/reference/book/10-interface/storyboard.md)                                                                                                                   | Act 4 only runs `jj describe`, but the story then says files changed.                                                                                                                                                                                                                                                                                                                                                           |

“Floating layer” (a Rex term) and what it means to “quarantine” a causal chain
are not defined anywhere in the book.

## Evidence and reproduction

Compare the revisions with `jj diff --from 0966cf59 --to @`. For a later checkout,
use this review's last revision in place of `@`. Run `mise run check` to repeat the
repository checks. The scripts used to add links and compare text were temporary
and were not kept.

An earlier pass looked at a different question: see the
[documentation writing review](2026-11-17-documentation-writing-review.md).
