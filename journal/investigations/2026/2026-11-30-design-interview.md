# What should the first version of kiki be?

- Date: 2026-11-30
- Type: Investigation
- Topic: Product scope and architecture
- Related plan or decision: [D-0020](../../decisions/0020-build-v1-for-one-developer.md) to [D-0027](../../decisions/0027-start-turns-through-the-harness.md)

## Summary

The owner asked to be questioned about the whole design, one choice at a time.
Twenty questions later, the first version is much smaller. It serves one developer
on one Mac, with agents that work without supervision by default. It has no
daemon, no approval system, and no blocking of tool calls. Moving files to a trash
folder replaces most of the proof work around deletion.

Nothing has been built. Every claim about how Claude Code, Codex, or Rex.app
behaves comes from reading, and waits for the
[probe](../../../docs/reference/book/15-build-sequencing.md).

## What the owner chose

"Accepted" means the owner agreed to the agent's recommendation.

| #   | Question                                    | Choice                                                                                                                                                                                                |
| --- | ------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Who is v1 for?                              | Accepted: one developer, daily, on one Mac. Kiki never loses an uncommitted edit                                                                                                                      |
| 2   | What does a child follow?                   | Accepted: its parent's finished revisions, not the live working revision. Finished means below `@` and described                                                                                      |
| 3   | How does an agent learn that files changed? | Accepted: a repeatable note after a batch, "for now but this will need to ba based on real observations"                                                                                              |
| 4   | What comes first?                           | Accepted: a probe with pass marks, and no change to the book before it. Later the owner said "we now have enough information now to rewrite the docs", so the rewrite came first                      |
| 5   | Does v1 need its own terminal client?       | Accepted: Rex.app draws terminals; kiki has a small TUI                                                                                                                                               |
| 6   | What do approvals protect?                  | Accepted: two rules and one confirmation, "but it should be configurable (I should be able to opt in to the agent doing whatever it needs with no intervention)"                                      |
| 7   | What does that mode switch off?             | Accepted: kiki's rules and the harness's prompts, never the safety checks. Reach: descendants. Cap: five live agents per repo                                                                         |
| 8   | Is Codex in v1?                             | Accepted: both harnesses are hosted. Codex children update only when a turn ends                                                                                                                      |
| 9   | Is there a daemon?                          | The owner said "kk should still work fully without the TUI open". The agent read that as a small watcher with no state of its own, and the owner did not object                                       |
| 10  | Is an idle child woken?                     | The owner chose autonomous as the default for threads, and "B with narrow wake"                                                                                                                       |
| 11  | What may an autonomous agent do?            | Accepted: reviewed permission modes; unchecked modes only by name                                                                                                                                     |
| 12  | How does a thread end?                      | Accepted: kiki detects landings and trunk is a followed parent, plus "kiki should do automatic clean up"                                                                                              |
| 13  | How is cleanup safe?                        | Accepted: trash, 1 hour and 7 days, also for unlanded closes. "I mostly squash"                                                                                                                       |
| 14  | What makes agents finish revisions?         | Accepted: tell them, then ask at the end of a turn, "with a configurable attempts / timeout"                                                                                                          |
| 15  | How does a child's work get back?           | Accepted: folding, but "it should be the same command as close"                                                                                                                                       |
| 16  | What does close do with unlanded work?      | Accepted: default by who created the thread. "sometimes it will make sense to have folds introduce PRs as an intermediate step"; "we will often want some review or check opportunity at fold points" |
| 17  | What happens before a fold?                 | Accepted: checks, then `none`, `human`, or `pr` approval. PRs only where turned on                                                                                                                    |
| 18  | Which language?                             | The agent recommended TypeScript. The owner kept Rust                                                                                                                                                 |
| 19  | What becomes of the book?                   | The agent recommended a new short contract. The owner chose to rewrite in place                                                                                                                       |
| 20  | How does kiki start a turn?                 | Accepted: the harness's own route, with restart as the fallback, and "10 minutes (configurable)"                                                                                                      |

## Measured facts

The [evidence](../../evidence/design-interview/2026-11-30/README.md) holds the results.

- A child based on its parent's `@` goes stale whenever the parent's files are saved. Following jj's hint then removed an unsaved file from disk, with exit code 0.
- A child based on a finished revision did not go stale.
- **The agent's claim in question 2 that stale workspaces become rare was wrong.** In a chain A, B, C, moving B made C stale. The rewritten book treats a stale workspace as an ordinary case in stacks.
- The unsaved edits survived in a second copy of the commit. Editing that copy restored both files byte for byte, in one run.
- Merging a thread's tip into each new trunk commit detected a squash. It missed a squash in which the reviewer had changed the same line. Comparing revisions one at a time did not work.
- jj does not save a new file above 1 MiB. It warns and exits 0. Moving the workspace kept that file and an ignored file, even when the new base added files with the same names; jj then skipped those two.
- `jj commit` failed inside Codex's sandbox in every colocated setup tried.
- A Bun hook that opens SQLite took about 17 ms, and a jj read about 12 ms.

## Choices the agent made while writing it down

The owner has not reviewed these one by one:

- the names `proposed`, `arrived`, `landed`, and `folded`, and the command list;
- user-only configuration in v1, because a check command runs outside an agent's sandbox;
- at the end of a turn, an update holds its note for the next prompt and continues the turn only for conflicts, which applies question 10's rule to question 8;
- `kk sync`, so that an agent in a stale workspace has a safe command to run;
- hooks that fail let the agent continue, since nothing depends on blocking;
- one database, one Cargo package, and the paths listed in Configuration;
- transcripts, AI metadata, and MCP stay after v1, as before.

A full review of the rewritten book then found 35 problems. Fixing them added
more choices:

- a parent is woken when no helper is running or proposed any more. This widens the
  owner's answer to question 15, which named only the last helper that stops;
- while files are being moved, a prompt hook waits, and at its limit it refuses that
  one prompt. It is the only thing a kiki hook refuses;
- an agent cannot wait for a fold that needs its own safe moment. It waits for
  `ready` and then runs `kk sync`;
- a new file that jj does not save counts as unfinished work, and blocks closing;
- closing a root thread runs the `[arrive.trunk]` checks and a `human` approval if
  they are set, so that both targets pass the same gates;
- an agent's reach leaves out threads that the owner put on top of its helpers;
- a thread sent back by a failed check may push a repo over the agent cap;
- the read-only `gh` lookup is on by default.

### The owner's answers, 2026-11-30

The owner then answered six questions about these choices:

1. A parent may be woken a second time, when no helper is running or proposed: yes.
2. A hook may refuse one prompt while files are being moved: yes.
3. Closing a root thread runs the trunk checks, unless `--keep` is given: yes.
4. An agent may close a helper that the owner stacked a thread on: no.
5. The read-only `gh` lookup may stay on by default: yes.
6. Spending limits, a repo folder that moves, and reboots: "out of scope for now".

The owner also asked for the probe to be run.

## What is still unknown

The [build sequence](../../../docs/reference/book/15-build-sequencing.md) lists ten
observations with pass marks. The most important ones are:

- whether agents notice and use a changed file;
- whether background work can overwrite an update;
- whether a reviewed Codex agent can finish revisions;
- whether the owner prefers this to rebasing by hand.

Questions that were not reached. The owner put the first three out of scope for now:

- limits on spending;
- how the watcher should behave after a reboot, beyond what the book says;
- a repo folder that moves;
- more than one repo in one tree of threads.
