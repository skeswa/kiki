# Abstract

kiki ([`kk`](appendix-a-glossary.md#kk)) coordinates several AI (artificial intelligence) [coding agents](appendix-a-glossary.md#ext-agent) working on separate lines of
work. It groups a [jj](appendix-a-glossary.md#ext-jj)
[workspace](appendix-a-glossary.md#ext-workspace), persistent terminals, and a
coding agent into a named [thread](appendix-a-glossary.md#thread). The agent
can run in [Claude Code](appendix-a-glossary.md#ext-claude-code) or
[Codex](appendix-a-glossary.md#ext-codex). A background
[daemon](appendix-a-glossary.md#ext-daemon) tracks the threads and coordinates
updates between related work.

<TreeOfWork />

For example, an authentication refactor (cleaning up the sign-in code) may need a separate test effort while
another agent investigates an unrelated bug. You can set this up by hand:

- Give each line of work its own jj workspace so its edits stay separate.
- Keep a persistent terminal for each workspace. This may be a
  [tmux](https://github.com/tmux/tmux) session or a workspace in another
  [terminal multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer).
- Run an agent in each terminal.
- Name each chain of [revisions](appendix-a-glossary.md#ext-revision) (saved versions) with a
  [bookmark](appendix-a-glossary.md#ext-bookmark), jj's named pointer to a [commit](appendix-a-glossary.md#ext-commit).

You then have to remember which workspace contains each change, which agent
is waiting for an answer, and which revision chains depend on one another.
Starting another line of work repeats the setup. When `main` or a parent
revision changes, you must also update the affected workspaces and explain
the changes to their agents. Switching among these tasks takes time away
from the work itself.

Kiki stores those relationships as threads. Each thread has its own workspace,
[terminal group](appendix-a-glossary.md#terminal-group), agent, and bookmark.
You create a thread with [one command](09-commands.md#kk-new) and can list it
from any directory.

The terminals run in [Rex](appendix-a-glossary.md#rex), a terminal
multiplexer. Kiki uses one
[dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server)
(a Rex [server](appendix-a-glossary.md#ext-client-server) that kiki starts for its own use), with
one [Rex session](appendix-a-glossary.md#rex-session) per thread. You watch and type into those terminals through
the [kiki client](appendix-a-glossary.md#kiki-client), a full-screen view
that [`kk attach`](09-commands.md#kk-attach) opens in your own terminal.

A thread's [live head](appendix-a-glossary.md#live-head) is the
revision at its workspace's [`@`](appendix-a-glossary.md#ext-working-copy-commit), jj's name for
the commit you are editing right now.
Its bookmark points to a saved
[checkpoint](appendix-a-glossary.md#checkpoint-placement). These pointers can differ.

Threads can [follow](appendix-a-glossary.md#follows) other threads. When a
parent changes, kiki waits for the child's agent to reach a
[safe boundary](appendix-a-glossary.md#safe-boundary) between actions. It then
updates the child's files and tells the agent what changed. Kiki calls this
a [cascade](appendix-a-glossary.md#cascade-reconciliation). If jj already
rewrote the child's history, kiki applies that repository state to the files.
If the parent added a new revision, kiki may need to
[rebase](appendix-a-glossary.md#ext-rebase) the child's chain first.

You still use jj, Rex, [gh](appendix-a-glossary.md#ext-gh) (GitHub's
command-line tool), and the agent [harness](appendix-a-glossary.md#harness)
(the program that runs the agent)
directly. Kiki tracks their state and coordinates related threads. This book
defines the rules and implementation for that coordination.
