# Abstract

kiki ([`kk`](appendix-a-glossary.md#kk)) helps one developer run several AI [coding agents](appendix-a-glossary.md#ext-agent) in one
[repo](appendix-a-glossary.md#ext-repository) at the same time. Each line of work becomes a named [thread](appendix-a-glossary.md#thread):

- a [workspace](appendix-a-glossary.md#workspace), its own folder of files, made by the
  [version-control](appendix-a-glossary.md#ext-version-control) tool [jj](appendix-a-glossary.md#ext-jj);
- a [terminal group](appendix-a-glossary.md#terminal-group), hosted by [Rex](appendix-a-glossary.md#rex);
- a conversation in [Claude Code](appendix-a-glossary.md#claude-code) or [Codex](appendix-a-glossary.md#codex);
- a chain of [revisions](appendix-a-glossary.md#ext-revision), the saved steps of the work.

<TreeOfWork />

You can do this by hand. You make a folder for each task, start a terminal in it, and run an agent
there. Then `auth` changes a file that `auth-tests` builds on. Now you must
[rebase](appendix-a-glossary.md#ext-rebase) one folder, tell its agent, and remember the rest. Kiki does that part.

A thread can start from another thread. The child follows its parent's
[finished revisions](appendix-a-glossary.md#finished-revision): the ones that are described and no longer being edited.
When the parent finishes one, kiki waits for a [safe moment](appendix-a-glossary.md#safe-moment) in the child. It saves
the child's work, moves it onto the new revision, checks that every edit survived, and gives the
child's agent a short [note](appendix-a-glossary.md#note). This is the [cascade](05-cascade.md).

When work is done, [`kk close`](09-commands.md#kk-close) runs your [checks](appendix-a-glossary.md#check). A helper's work then
[folds](appendix-a-glossary.md#fold) into its parent. Work that [lands](appendix-a-glossary.md#land) on [trunk](appendix-a-glossary.md#ext-trunk), the repo's main
line, is noticed, and kiki cleans up after it. Folders go to a [trash](appendix-a-glossary.md#trash), where they wait for
7 days.

Agents work [without supervision](04-authority.md#modes) by default, within limits. Kiki needs no
screen open and has no server to install. Its main promise is this:
**kiki never loses an uncommitted edit.** Its one limit is ignored files, which the trash deletes after 7
days. [Invariants](02-invariants.md#no-edit-is-lost) says
exactly what that covers, and which gaps are untested.

Nothing here is built yet. The [build sequence](15-build-sequencing.md) begins with a
[probe](15-build-sequencing.md#the-probe) that tests the riskiest parts.
