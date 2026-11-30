# Appendix B: User Stories

A [user story](https://en.wikipedia.org/wiki/User_story) is a short statement of what a user wants and why. The stories here are part of the book's contract with the implementer. They keep the use cases that gave the normative (binding) chapters their shape:

- what the engineer is trying to do;
- what friction kiki is meant to remove;
- where the v1 limit was drawn on purpose.

Read these before the [invariants](02-invariants.md). A story and a normative chapter may appear to pull in different directions. When they do, the invariant and the behavioral chapter govern the implementation. The story still matters. It names the user need that the implementation must satisfy without violating the stricter rule.

Each story is one short sentence. The bullets under a story are part of that story: they carry its conditions and details. A note such as "(v1.x)" or "(Out of v1.)" says when the story ships; [Orientation](01-orientation.md) holds the full scope list.

## Setup and lifecycle

1. As a developer, I want to install kiki as a single distribution, so that getting started is one command.
   - The distribution carries [`kk`](appendix-a-glossary.md#kk) (the command-line tool), [`kkd`](appendix-a-glossary.md#kkd) (the background [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>)), and [`kk-hook`](appendix-a-glossary.md#kk-hook) (the helper that [agent](appendix-a-glossary.md#ext-agent) [hooks](appendix-a-glossary.md#ext-hook) call).
2. As a developer, I want to run `kk init` in a git+[jj](https://docs.jj-vcs.dev/latest/) repository to opt that repo into kiki management, so that I am explicit about which repos [`kkd`](appendix-a-glossary.md#kkd) watches.
3. As a developer, I want kk to check only what local coordination needs at [`kk init`](09-commands.md#kk-init), so that a missing GitHub login does not block local work.
   - The notable local check is that jj is initialized.
   - [Harness](appendix-a-glossary.md#harness) binaries (the agent programs, such as [Claude Code](appendix-a-glossary.md#ext-claude-code)) are checked at `kk new`.
   - [`gh`](https://cli.github.com/) and GitHub authentication are checked only when needed, at [`kk publish`](09-commands.md#kk-publish), or on request via [`kk doctor --github`](09-commands.md#kk-doctor).
4. As a developer, I want kkd to start automatically the first time I invoke `kk`, so that I never have to think about daemon lifecycle.
5. As a developer, I want kkd to recover from crashes by reading its [sqlite](https://www.sqlite.org/) state on restart, so that my [threads](appendix-a-glossary.md#thread) survive daemon issues.
6. As a developer, I want `kk` to bootstrap `kkd` as a [launchd](https://en.wikipedia.org/wiki/Launchd) user agent, so that `kkd` does not depend on my terminal.
   - `kkd` is not a child of my terminal.
   - `kkd` comes back after a reboot.
   - Quitting my terminal application does not take my [agents](appendix-a-glossary.md#ext-agent) with it.
   - On Linux, the equivalent is a [systemd](https://en.wikipedia.org/wiki/Systemd) user unit.
   - `kkd` starts the terminal server from there.
7. As a developer, I want `kk init` to NOT create a starter thread by itself, so that I am explicit about when threads are created.

## Thread creation

8. As a developer, I want [`kk new <name>`](09-commands.md#kk-new) to [spawn](03-threads.md#creation) a [thread](appendix-a-glossary.md#thread), so that I start a new line of work instantly.
   - The thread has its own [jj workspace](appendix-a-glossary.md#workspace) (its own copy of the files).
   - It has its own [terminal group](appendix-a-glossary.md#terminal-group) (its own set of terminal [panes](appendix-a-glossary.md#ext-pane)).
   - It has its own managed [agent](appendix-a-glossary.md#ext-agent), which is [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) by default.
9. As a developer, I want `kk new` (no name) to make a placeholder name from my [initial prompt](appendix-a-glossary.md#ext-prompt), so that I do not have to choose a name first. ([v1.x](appendix-a-glossary.md#v1-x-polish).)
   - The name argument of `kk new [<name>]` is optional. In the [acceptance slice](appendix-a-glossary.md#acceptance-slice), a thread created with a prompt and no name is called `unnamed-<short-hex>`.
   - Making the name from the prompt is the v1.x part.
10. As a developer, I want `kk new <name> --follows <parent>` to create a child thread linked to a parent, so that I can stack work on top of a work-in-progress feature.
    - This is the [follows](appendix-a-glossary.md#follows) link.
11. As a developer, I want `kk new <name> --no-follow` to create a snapshot fork, so that I can branch off the current state without inheriting future changes.
    - A snapshot fork is a thread that starts from the current state and has no live link to it.
    - This matters when the default would otherwise be to follow the current thread.
12. As a developer, I want `kk new --harness <name>` to override the default agent [harness](appendix-a-glossary.md#harness) for a single thread, so that I can pick the right one per task.
    - For example, Claude Code for one thread and [Codex](https://github.com/openai/codex) for its sibling.
    - (v1: `claude-code` and `codex` are accepted. Any other harness name errors with `"unsupported harness in v1"` until further [adapters](appendix-a-glossary.md#ext-adapter) are added.)
13. As a developer, I want each thread to live in its own [jj](appendix-a-glossary.md#ext-jj) workspace, so that each agent's work stays in its own lane.
    - Agents in different threads do not accidentally interfere with each other's files during normal cooperative work.
    - (This is a cooperative isolation property, not filesystem access control. See [Trust model](#trust-model-and-auditability): same-UID [processes](appendix-a-glossary.md#ext-process), meaning processes that run as the same user account, can still reach sibling workspaces.)
14. As a developer, I want to spawn N sibling threads off the same starting point in parallel, so that several agents can share migration work.
    - Migration work means making one change in many places. The agents work simultaneously.
    - For example, one thread per caller of a function I'm refactoring.

    14a. As a developer, I want the active workspace's `@` to be the thread's [live head](appendix-a-glossary.md#live-head), so that ordinary `jj new` cannot silently leave kiki following or publishing the wrong [commit](appendix-a-glossary.md#ext-commit).
    - `@` is jj's name for the [working-copy commit](https://docs.jj-vcs.dev/latest/glossary/).
    - The thread's [bookmark](appendix-a-glossary.md#bookmark) stays an explicit [projection](appendix-a-glossary.md#projection) (an outside stand-in for the thread) used for checkpoints and publication.

    14b. As a developer, I want thread creation to recover [durably](appendix-a-glossary.md#ext-durable) from a [daemon](appendix-a-glossary.md#ext-daemon) crash at any external step, so that “atomic spawn” does not depend on impossible cross-system [rollback](appendix-a-glossary.md#ext-rollback).
    - Kiki starts the harness only after [credentials](appendix-a-glossary.md#ext-credential) and isolated [hook](appendix-a-glossary.md#ext-hook) configuration are ready.

## Switching and orientation

15. As a developer, I want [`kk switch <thread>`](09-commands.md#kk-switch) to move my own [kiki client](appendix-a-glossary.md#kiki-client) to that [thread](appendix-a-glossary.md#thread)'s [agent](appendix-a-glossary.md#ext-agent) [pane](appendix-a-glossary.md#ext-pane), so that switching is instant.
    - The switch does not change any terminal or [daemon](appendix-a-glossary.md#ext-daemon) state.
    - It never restarts, recreates, or repairs anything as a [side effect](appendix-a-glossary.md#ext-side-effect).

    15a. As a developer, I want `kk attach [<thread>]` to open the [kiki client](appendix-a-glossary.md#kiki-client) on kiki's [dedicated terminal server](appendix-a-glossary.md#dedicated-rex-server), so that any terminal can become a view of my threads.
    - It does not touch a [Rex](appendix-a-glossary.md#rex) server I use for other work.
    - The kiki client is a full-screen view that [`kk`](appendix-a-glossary.md#kk) draws in my own terminal. It works over [SSH](appendix-a-glossary.md#ext-ssh) and needs no [Rex app](appendix-a-glossary.md#rex-app).
    - It asks kkd to make sure the server is running.
    - It then connects to the dedicated server and shows the thread's panes.
    - It never starts a server itself. See [`kk attach`](09-commands.md#kk-attach).

    15b. As a developer with several clients attached, I want `kk switch` to move only the client that invoked it, so that nobody's view moves unless they or I asked for exactly that.
    - Examples of several clients: two monitors, or a second person looking on.
    - Each kiki client keeps its own view, so this needs no feature from the terminal server.
    - When kiki cannot tie the command to exactly one attached client, `kk switch` moves no one and reports [`NoCallerClient`](appendix-a-glossary.md#nocallerclient).
    - `kk switch --all-clients` is offered as a separately named operation.

    15c. As a developer, I want a `kk switch` that has no identifiable viewer to move no one and say so, so that automation cannot pull my view away.
    - Examples: a `kk switch` run by an agent, a script, or a pane nobody is looking at.

16. As a developer, I want a prefix key in the kiki client that opens the kk [overlay](appendix-a-glossary.md#overlay-tui) inside the client, so that I never have to leave my current view. ([v1.x](appendix-a-glossary.md#v1-x-polish), with the overlay.)
    - The key is `[ui] prefix_key`, and its default is `ctrl+g`.
    - Kiki defines no key bindings in its generated [Rex](appendix-a-glossary.md#rex) configuration.
    - The overlay is for fast switching and for [creating threads](03-threads.md#creation).
17. As a developer, I want [`kk`](09-commands.md#kk) with no arguments to open the interactive [TUI](https://en.wikipedia.org/wiki/Text-based_user_interface) (text-based user interface), so that I can browse and act on threads visually. (v1.x.)
    - Until the overlay ships, and whenever no overlay is available, bare `kk` prints the `kk ls` listing.
18. As a developer, I want [`kk ls`](09-commands.md#kk-ls) to list active threads and threads in progress or needing repair, so that such work cannot disappear from the default view.
    - This covers threads that are creating, failed, closing, or [projection-diverged](appendix-a-glossary.md#projection-divergence).
    - Each row carries a [lifecycle](appendix-a-glossary.md#thread-lifecycle-states) label.
    - The labels remain distinct without color.
19. As a developer, I want `kk ls --all` to include closed threads, so that I can find archived work.
20. As a developer, I want the kiki client's [thread sidebar](appendix-a-glossary.md#thread-sidebar) to list every thread across my registered repos, so that I notice what needs me while I focus elsewhere.
    - Each entry names the repo and the thread.
    - In v1.x, each entry also carries lifecycle, [cascade](appendix-a-glossary.md#cascade-reconciliation), agent, and follows [glyphs](appendix-a-glossary.md#ext-glyph) that are distinguishable without color.
    - I understand that the sidebar is kiki's own and I can hide it with `[ui] sidebar = false`.
    - Kiki also publishes a [runtime label](appendix-a-glossary.md#runtime-label) on each thread's [Rex session](appendix-a-glossary.md#rex-session), for people who look at the server with a Rex app. That label is one-way: kiki republishes it and never reads it back.
    - `kk ls` is the same list as a command.
21. As a developer, I want `kk` invocations inside a thread's [terminal group](appendix-a-glossary.md#terminal-group) to know which thread I am in, so that I need not name the thread.
    - A pane on some other Rex server is never mistaken for a thread.
    - Kiki looks in this order:
      1. an explicit target for the command (skip this step when selecting the caller’s [credential](appendix-a-glossary.md#ext-credential));
      2. then `KIKI_THREAD_ID` on the panes kiki provisions;
      3. then the Rex block identity (`REX_BLOCK`) of a pane I added myself, which kkd verifies;
      4. then cwd (the [working directory](https://en.wikipedia.org/wiki/Working_directory)).
22. As a developer, I want `kk` invocations outside any registered repo to show threads across all registered repos, so that I get the full picture from anywhere.

## Cascade coordination

A cascade is how a change in a parent [thread](appendix-a-glossary.md#thread) reaches the threads that [follow](appendix-a-glossary.md#follows) it. See [cascade reconciliation](appendix-a-glossary.md#cascade-reconciliation).

23. As a developer working in thread A, I want [jj](appendix-a-glossary.md#ext-jj)'s native evolution of [descendant](appendix-a-glossary.md#ext-ancestor) thread B to be [materialized](appendix-a-glossary.md#materialization) safely for B's [agent](appendix-a-glossary.md#ext-agent), so that refactoring naturally flows downstream.
    - Downstream means to the threads that depend on the change.
    - Materializing means updating B's files on disk to match what jj already recorded.
    - Kiki does not redundantly [rebase](appendix-a-glossary.md#ext-rebase) work jj already evolved.
24. As a developer in thread B, a child of A, I want my agent told when A's revisions are amended, so that B's files and agent context change together.
    - The signal is clear: "your base changed, here is the diff".
    - The signal arrives at the next tool boundary (the point just before the agent's next [tool calls](appendix-a-glossary.md#ext-tool-call)).
    - The repository may evolve immediately; only B's files and agent context wait for that boundary.
25. As a developer, I want kiki to update an agent's files ONLY at a tool boundary or at [quiescence](appendix-a-glossary.md#agent-quiescence), so that what the agent believes always matches the disk.
    - Quiescence means the agent is proven idle.
    - This covers two updates: materializing evolved state, and performing an explicit follows rebase.
    - Kiki never does either while the managed agent is mid-edit.
    - I understand that a direct human `jj` command in a stale child [workspace](appendix-a-glossary.md#workspace) is an explicit escape hatch (a way around the rule). It may materialize the workspace earlier.
    - At the next boundary kiki must probe the actual files and recover edits that [jj](appendix-a-glossary.md#ext-jj) has not [snapshotted](appendix-a-glossary.md#ext-snapshot), rather than assume the [op log](appendix-a-glossary.md#ext-operation-log) tells the whole story.
26. As a developer, I want a textual [conflict](appendix-a-glossary.md#ext-conflict) to mark the thread "conflicted" and send a notification, so that I resolve it on purpose and no agent state is corrupted.
27. As a developer in a child thread B that follows parent A, I want B to pick up A's newly added [live-head](appendix-a-glossary.md#live-head) commits automatically, so that stacked work stays coordinated.
    - B picks them up through an explicit [`ParentAdvance`](appendix-a-glossary.md#parentadvance) reconciliation, done at a [safe boundary](appendix-a-glossary.md#safe-boundary).
    - Kiki does not assume that A's [bookmark](appendix-a-glossary.md#bookmark) automatically followed `jj new`.
28. As a developer, I want [`kk thread detach`](09-commands.md#kk-thread-detach) to run its safety steps first and only then break the live-follow link, so that detach cannot silently discard a parent advance.
    - The steps, in order:
      1. catch up with the operation [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph) (the graph of [jj operations](appendix-a-glossary.md#ext-operation)), and wait until that is done;
      2. report any parent transition that the [watcher](appendix-a-glossary.md#op-log-watcher), running behind, had not recorded yet;
      3. checkpoint my exact child head;
      4. only then break the live-follow link.
    - `kk thread detach [<thread>]` acts on the contextual thread (the one the command runs in) when no target is given.
    - Pending parent work is discarded only with `--discard-pending`, which needs approval.
    - This is the v1 escape hatch for changing the graph of threads by hand. `kk thread attach` and `kk thread reparent` are out of v1.
29. As a developer, I want `kk thread attach <child> --to <parent>` to re-establish a [follows link](appendix-a-glossary.md#follows-edge), so that I can turn the live link back on after a messy moment. (Out of v1.)
30. As a developer, I want `kk thread reparent <child> --onto <new-parent>` to move a thread under a different parent, so that I can correct stack relationships when I realize the [topology](appendix-a-glossary.md#ext-topology) was wrong. (Out of v1.)
31. As a developer, I want kk to refuse cyclic follows links, so that the graph of links stays a DAG (a graph with no loops).
32. As a developer, I want the [v1.x](appendix-a-glossary.md#v1-x-polish) GitHub integration to handle a merged parent in three ordered steps, so that stacked work survives the parent's merge.
    - Kiki does not silently reuse an older publish approval.
    - The steps are:
    1. Move the child locally onto the exact merged default-branch commit.
    2. Then present a one-shot-approved remote force-push/PR-base plan.
    3. Detach only after local and remote state agree.
33. As a developer, I want kk to go from [soft-pause](appendix-a-glossary.md#soft-pause) to [SIGINT](appendix-a-glossary.md#ext-signal)+resume only when the safety contract requires it, so that disruption is rare.
    - Avoiding disruption never comes before edit safety or delivery safety.
    - SIGINT is the interrupt [signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>); this is the [hard escalation](appendix-a-glossary.md#hard-escalation).
    - The cases that require it are:
      - dirty or indeterminate files before mutation;
      - divergent [successors](appendix-a-glossary.md#native-successor) (one commit rewritten in more than one way);
      - ambiguous [topology](appendix-a-glossary.md#ext-topology) (an unclear commit graph);
      - a [delivery barrier](appendix-a-glossary.md#delivery-barrier) that cannot be proved;
      - my explicit v1.x `kk thread interrupt`.
34. As a developer, I want `kk thread interrupt [<thread>]` as the explicit human escape hatch to hard-stop and redirect an agent, so that I can rescue a stuck thread. (v1.x.)
    - The thread may be stuck or off track.
    - Without a target, [`kk thread interrupt`](09-commands.md#kk-thread-interrupt) acts on the contextual thread.

    34a. As a developer, I want kiki to block every [tool call](appendix-a-glossary.md#ext-tool-call) in a dispatched [tool batch](appendix-a-glossary.md#tool-batch) when one call triggers reconciliation, so that a sibling call from the same batch cannot see new files before the agent receives the explanation.
    - Kiki acknowledges delivery only after that batch closes and a later [model turn](appendix-a-glossary.md#model-turn) begins.
    - ([Claude Code](appendix-a-glossary.md#ext-claude-code)'s parallel batch is the hard case. [Codex](appendix-a-glossary.md#ext-codex), once its dispatch is proven serial (one call at a time), makes each batch a single call.)

    34b. As a developer, I want v1 managed sessions to reserve the pre-tool boundary exclusively for kiki, so that the [safe boundary](appendix-a-glossary.md#safe-boundary) does not depend on [hook](appendix-a-glossary.md#ext-hook) configuration order.
    - This applies to Claude Code and Codex alike.
    - Kiki gives a clear startup diagnostic when the user hooks in effect would [race](appendix-a-glossary.md#ext-race-condition) the boundary.

## Ambient coordinator

Kiki is an [ambient coordinator](appendix-a-glossary.md#ambient-coordinator): it watches and reacts to the tools you already use, and does not stand in front of them.

35. As a developer, I want to run [`jj`](appendix-a-glossary.md#ext-jj) directly and have kk react to my ops, so that kk adds to my normal jj workflow and is not invasive.
    - This holds inside or outside any [thread](appendix-a-glossary.md#thread)'s [workspace](appendix-a-glossary.md#workspace).
    - An "op" is a jj [operation](https://docs.jj-vcs.dev/latest/operation-log/): one recorded change to the repository.
36. As a developer, I want kk to detect when an [agent](appendix-a-glossary.md#ext-agent) runs `jj` via Bash and react as it does for a human, so that the abstraction does not leak.
    - That is, who ran the command makes no difference.
37. As a developer, I want kk to tell two external events on a parent apart, so that neither event silently changes my follows base.
    - Deletion or movement of a parent's checkpoint [bookmark](appendix-a-glossary.md#bookmark) is bookmark drift (a mismatch with kiki's records). It enters [projection](appendix-a-glossary.md#projection-divergence) repair, where `kk repair` offers the bookmark plans named in story 40a.
    - External `jj abandon` of the parent's [live head](appendix-a-glossary.md#live-head) or owned revisions is ancestry destruction. It stops as [topology divergence](appendix-a-glossary.md#topologydiverged).
38. As a developer, I want kk to never react a second time to its own jj ops, so that the system cannot fall into self-triggered loops.
    - Kiki tells its own ops apart by [op attribution](13-architecture/op-log-watcher.md#op-attribution).
39. As a developer, I want kk to follow jj's operation history carefully, so that a burst of ops stays quiet and no branch of the operation [DAG](appendix-a-glossary.md#ext-dag) is lost. Kk does three things:
    - It walks jj's complete operation-head [frontier](appendix-a-glossary.md#operation-frontier) (all the newest operations).
    - It keeps concurrent operations that have no order between them, instead of ordering them by timestamp.
    - It [coalesces](appendix-a-glossary.md#coalescing) compatible triggers that come in quick succession into one [cascade](appendix-a-glossary.md#cascade-reconciliation) per thread.
40. As a developer, I want kk to detect when something other than kk [force-pushes](appendix-a-glossary.md#ext-force-push) a thread's branch, so that local and [remote](appendix-a-glossary.md#ext-remote) state never differ without my knowing.
    - Examples: a manual `git push --force`, etc.
    - Kk surfaces a "remote diverged" warning that requires explicit reconciliation.

    40a. As a developer, I want kiki to follow my checkpoint bookmark through jj's own [rewrite successors](appendix-a-glossary.md#native-successor) and detect [projection](appendix-a-glossary.md#projection) failures, so that an ordinary edit never sends a thread to repair.
    - An unrelated bookmark or terminal problem does not silently stop follows coordination.
    - Kiki detects each of these:
      - missing, externally moved, or [conflicted](appendix-a-glossary.md#ext-conflict) bookmarks;
      - missing jj workspace records;
      - path mismatches;
      - missing [terminal groups](appendix-a-glossary.md#terminal-group) or agents;
      - orphaned processes.
    - It repairs only provably unambiguous cases automatically.
    - Otherwise it guides me through [`kk repair`](09-commands.md#kk-repair), which names one plan per problem.
    - For a bookmark problem there are four plans:
      - [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) puts the bookmark back on the target kiki expects. It needs no approval in the thread's own context, and it is offered only while that target is visible.
      - [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark) accepts where the bookmark was moved to, when that commit is my live head or on my thread's own chain.
      - [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target) lets me pick the live head or a commit on my thread's own chain. It is the way out whenever the [expected target](appendix-a-glossary.md#expected-bookmark-target) is hidden.
      - [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) makes an abandoned checkpoint commit visible again.
    - The last three need a one-shot approval. Kiki never places the bookmark on a commit outside my thread's own chain.
    - If jj's operation history itself was rewritten, the repo-level [`reanchor-history`](appendix-a-glossary.md#reanchor-history) plan (`kk repair --repo`) [re-anchors](appendix-a-glossary.md#re-anchoring) every affected thread under one approval.
    - For a workspace problem the plans are [`recreate-workspace`](appendix-a-glossary.md#recreate-workspace) (the directory is missing), [`reattach-workspace`](appendix-a-glossary.md#reattach-workspace) (jj's workspace record is missing), and [`repoint-workspace`](appendix-a-glossary.md#repoint-workspace) (the path does not match).
    - It continues safe live-head observation when the workspace itself is still uniquely identified.

    40b. As a developer, I want kiki to look for leftover processes before it starts a replacement agent, so that two writers never share a workspace.
    - It looks for processes it recorded that outlived their [pane](appendix-a-glossary.md#ext-pane), terminal group, or terminal server.
    - It looks for tool processes that a dead [harness](appendix-a-glossary.md#harness) left under its [launcher](appendix-a-glossary.md#pane-launcher).
    - Such a process is an [orphan](appendix-a-glossary.md#orphan), and the issue it raises is [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess).
    - While one survives, kiki blocks replacement, [materialization](appendix-a-glossary.md#materialization), and deletion for that thread.
    - It offers the [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans) plan, which terminates exactly those processes with [verified exit](appendix-a-glossary.md#verified-exit) under a one-shot approval. Otherwise it leaves the thread blocked.

    40c. As a developer, I want a process kiki did not start that merely holds my workspace never to block my active thread, so that kiki never acts against a stranger's process on a guess.
    - It never [signals](appendix-a-glossary.md#ext-signal) such a process on a guess.
    - It never unknowingly deletes files that such a process is using.
    - An editor is an example of such a [holder](appendix-a-glossary.md#holder).
    - The process matters only when kiki is about to delete that workspace.
    - There, I want the files kept unless I approved a plan that names that exact process as [accepted](appendix-a-glossary.md#accepted-holder).
    - I want to be told its pid ([process id](https://en.wikipedia.org/wiki/Process_identifier)), its command line, and what clears it.

## AI auto-evolution

41. As a developer, I want kk to track who owns each revision description and [bookmark](appendix-a-glossary.md#bookmark) name, so that kiki can prove it never overwrites human prose.
    - The [invariant](appendix-a-glossary.md#ext-invariant) is "never overwrite human-authored prose". It is proven with the [v1.x](appendix-a-glossary.md#v1-x-polish) metadata feature.
    - The tracking comes before background AI evolution writes either one.
    - The proof ships with that feature. It adds no work to the initial coordination slice.
42. As a developer, I want kk to eventually auto-evolve bookmark names and revision descriptions as work takes shape, so that my history tells its own story. (v1.x execution.)
43. As a developer, I want [auto-rename](appendix-a-glossary.md#auto-rename) and [auto-describe](appendix-a-glossary.md#auto-describe) to fire at two kinds of moment, so that the AI loop never [races](appendix-a-glossary.md#ext-race-condition) my [agent](appendix-a-glossary.md#ext-agent). (v1.x execution.)
    - They fire when the [thread](appendix-a-glossary.md#thread)'s agent has been [quiescent](appendix-a-glossary.md#agent-quiescence) (idle) for a length of time I can configure,
    - OR after specific events (`jj split`, `jj squash`).
44. As a developer, I want kk to NEVER silently overwrite a description I or my agent typed, so that my prose and intent stay intact and kk remains trustworthy.
45. As a developer, I want kk to NEVER re-rename a bookmark I renamed manually, so that my deliberate naming sticks for the rest of the thread's life.
46. As a developer, I want [`kk thread describe --refresh`](09-commands.md#kk-thread-describe) to opt a revision back into auto-describe, so that I have an explicit escape hatch when I want kiki to take over again. (v1.x, with auto-describe.)
47. As a developer, I want auto-describe to use a fast, cheap model (e.g., Haiku-class), so that the cost of automatic AI stays modest.
48. As a developer, I want auto-describe to discard its model output if the input state changed during model [latency](appendix-a-glossary.md#ext-latency), so that descriptions never describe stale content.
    - Kiki checks this with an input-hash recheck: it [hashes](https://en.wikipedia.org/wiki/Cryptographic_hash_function) the input again and compares.
49. As a developer, I want auto-rename's prompt to include sibling bookmark names, so that I never end up with two threads colliding on the same name.
    - With those names in the prompt, the [model](appendix-a-glossary.md#ext-model) picks a distinct slug (a short name).
50. As a developer, I want a [squash](appendix-a-glossary.md#ext-squash) of a kk-owned revision and a human-owned one to be marked human-owned, so that ownership defaults to the safer side.

## Publishing

Publishing means opening a [pull request](https://docs.github.com/en/pull-requests) (PR) on GitHub for a [thread](appendix-a-glossary.md#thread).

51. As a developer, I want the first [v1.x](appendix-a-glossary.md#v1-x-polish) [`kk publish`](09-commands.md#kk-publish) flow to open `$EDITOR` with prepared text, so that manual publishing does not wait for or silently call a model.
    - `$EDITOR` is the [environment variable](appendix-a-glossary.md#ext-environment-variable) that names the text editor I chose.
    - The text comes only from explicit command input and metadata that is not from the [transcript](appendix-a-glossary.md#thread-transcript).
    - Opt-in AI prefill is added later, together with the [metadata](08-metadata.md) execution loop.
52. As a developer, I want `kk publish --no-edit` to skip the editor, so that low-stakes PRs are one command.
    - This does not change what text may leave my machine (the [egress](appendix-a-glossary.md#provider-egress) boundary).
    - It uses the exact generated non-transcript draft shown in the approved plan.
    - That draft is [deterministic](appendix-a-glossary.md#ext-deterministic) in the first release, or AI-assisted after that feature ships.
53. As a developer, once AI publishing assistance ships, I want `kk publish --no-ai` to force the manual non-model drafting path, so that I can write sensitive PRs without model involvement.
    - The flag is not part of the first manual publishing release.
54. As a developer, I want `kk publish -m "<title>"` to set the title inline, so that I can fast-path simple cases.
55. As a developer, I want `kk publish --ready` to open the PR as ready-for-review, so that I do not hold up reviewers by marking the work unfinished.
    - The default is draft.
56. As a developer, I want `kk publish` from a child thread whose parent is unpublished to automatically publish [ancestors](appendix-a-glossary.md#ext-ancestor) first (top-down), so that the PR stack is wired up correctly.
57. As a developer, I want each thread in a stack publish to open its own editor session, so that I can review and edit each PR title/description.
    - The sessions open top-down, so I edit each one as it is published.
58. As a developer, I want `kk publish --downstack` to publish the current thread plus all unpublished descendants, so that I can land a feature tree in one command.
    - Descendants are the threads stacked on the current one.
59. As a developer, I want a thread's PR base to have a sensible default, so that stack relationships carry over correctly to GitHub.
    - When the thread is stacked, the default is the parent thread's branch.
    - Otherwise, the default is the repo's default branch, resolved from `gh repo view`.
60. As a developer, I want PR descriptions to belong to humans after creation, so that my reviewer-facing prose is stable.
    - Kk does not silently overwrite them.
    - `kk publish --refresh` is the opt-in way to write one again.
61. As a developer, I want a child thread to be reconciled locally when its parent merges, so that stacked PRs survive the merge.
    - The child is moved onto the exact merged default-branch commit.
    - Kiki never changes the [remote](appendix-a-glossary.md#ext-remote) before that exact change is approved.
    - The child then receives an exact one-shot approval plan for `--force-with-lease` and the PR-base update.
    - The plan comes before those remote mutations occur.
62. As a developer, I want the v1.x [`kk thread comments`](09-commands.md#kk-thread-comments) command to list a thread's PR review comments read-only inside the thread context, so that I can respond with full context.

## Closing and reopening

63. As a developer, I want [`kk close`](09-commands.md#kk-close) to refuse while my [agent](appendix-a-glossary.md#ext-agent) is working and otherwise to close in checked steps, so that a close that fails is safe.
    - A failed or [drifted](appendix-a-glossary.md#drift) close (one where something changed after approval) never leaves a dead [thread](appendix-a-glossary.md#thread) labeled Active and never reuses stale approval.
    - The steps, in order:
      1. [Freeze](appendix-a-glossary.md#freeze) and [prove quiescent](appendix-a-glossary.md#process-quiescence-proof) (accounted for and stopped) every [process](appendix-a-glossary.md#ext-process) in the thread's [terminal group](appendix-a-glossary.md#terminal-group): the agent, the [shell](appendix-a-glossary.md#ext-shell), and any [panes](appendix-a-glossary.md#ext-pane) or windows I added.
      2. Rerun the [loss](appendix-a-glossary.md#loss-inventory)-prevention and [operation-frontier](appendix-a-glossary.md#operation-frontier) checks against the exact approved plan.
      3. If safety or the approval [fingerprint](appendix-a-glossary.md#ext-hash) changed, resume the original process states.
      4. Otherwise, checkpoint the exact [head](appendix-a-glossary.md#thread-head) and reconcile/detach children.
      5. After that, terminate the frozen processes, close the terminal group, forget the workspace, and remove the directory.
    - I want the approval card to list the processes it found.
    - I want the card to say plainly that it covers every process in the listed terminal containers at freeze time.
    - When an [automation policy](appendix-a-glossary.md#automation-policy) rule approves the close and no card is drawn, I want the plan that [`kk`](appendix-a-glossary.md#kk) prints to carry the same list and the same statement (story 149).

    63a. As a developer, I want `kk close` to terminate the frozen processes itself and verify each exit, so that no job can be writing into a directory kiki is deleting.
    - Kiki verifies each exit by OS [process identity](13-architecture/terminal-runtime.md#identity).
    - This covers a background job that ignored the [hangup](appendix-a-glossary.md#ext-hangup) [signal](appendix-a-glossary.md#ext-signal) (the "your terminal is closing" notice).
    - It treats the terminal server's "closed" reply as cleanup and never as proof.
    - It forgets and deletes the [jj workspace](appendix-a-glossary.md#workspace) only after that [verified exit](appendix-a-glossary.md#verified-exit) and a final filesystem recheck.
    - If exit cannot be verified, I want the files kept and the failure reported.

64. As a developer, I want a close to leave each client's view in the right place, so that I keep working without switching by hand.
    - Nobody else's view is moved on my behalf.
    - A `kk close` run from outside the closed thread moves my own client to the parent thread, when that thread is active with a bound terminal group.
    - A `kk close` typed inside the thread ends with it and leaves the result in `kk ls`.
    - Every other [kiki client](appendix-a-glossary.md#kiki-client) that was showing the closed terminal group stays on that thread, with an empty [terminal view](appendix-a-glossary.md#terminal-view) that says the thread was closed, until its user moves. Kiki never moves a [Rex app](appendix-a-glossary.md#rex-app).
65. As a developer, I want [`kk reopen <thread>`](09-commands.md#kk-reopen) to restore an archived thread through a [journal](appendix-a-glossary.md#lifecycle-journal) that survives a restart, so that a crash leaves a recorded state I can repair.
    - The crash may come while kiki recreates the workspace, the [credential](appendix-a-glossary.md#ext-credential), the terminal group, or the [harness](appendix-a-glossary.md#harness).
    - The [launcher](appendix-a-glossary.md#pane-launcher) must report ready before the thread becomes Active.

    65a. As a developer whose machine rebooted or whose terminal server restarted, I want a restarted server to be reconciled and never trusted, so that a pane that merely reappeared is never mistaken for a managed agent.
    - Kiki's [dedicated server](appendix-a-glossary.md#dedicated-rex-server) runs with restore turned off, so it comes back empty. Each thread then reads `TerminalMissing` until I repair it.
    - Layouts found on a server that ran with restore on are [remnant containers](appendix-a-glossary.md#remnant-container). [`kkd`](appendix-a-glossary.md#kkd) never starts such a server.
    - No agent is resumed by the terminal runtime.
    - No thread is reported Active.
    - No restored container is ever reused.
    - Each affected thread shows [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) until I run `kk repair`.
    - `kk repair` offers two plans:
      - [`restart-terminal`](appendix-a-glossary.md#restart-terminal) restarts the agent in a fresh terminal group with a fresh credential, launch settings, gate, and [ready handshake](appendix-a-glossary.md#ready-handshake); or
      - [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal) closes the thread without one.
    - In both cases it lists and closes the restored shells itself under my approval. It does not ask me to clean them up first.

    65b. As a developer whose agent crashed while its pane is still there, I want the thread to stay Active with the agent shown as blocked, so that recovering from a harness crash is a small job and not a terminal repair.
    - `kk repair`'s [`restart-agent`](appendix-a-glossary.md#restart-agent) plan starts a fresh [incarnation](appendix-a-glossary.md#incarnation) (a new agent process) in the same pane without an approval prompt.
    - It does so once nothing the dead agent started is still running.

    65c. As a developer whose `kk new` or `kk reopen` failed after the agent could have run or the workspace changed, I want kiki to stop and leave everything in place, so that automatic [rollback](appendix-a-glossary.md#ext-rollback) never deletes work.
    - Kiki offers cleanup as an approved [repair plan](appendix-a-glossary.md#repair-plan) with the same safeguards as close: [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create) after a failed `kk new`, and [`cleanup-failed-reopen`](appendix-a-glossary.md#cleanup-failed-reopen) after a failed `kk reopen`.
    - A close or destroy that failed partway is finished with [`retry-close`](appendix-a-glossary.md#retry-close) or [`retry-destroy`](appendix-a-glossary.md#retry-destroy).

66. As a developer, I want parent close to finish with every child before the parent's terminal group closes, so that a slow [watcher](appendix-a-glossary.md#op-log-watcher) or failed detach loses nothing.
    - Neither one can erase a parent advance.
    - Neither one can leave a parent that cannot be resumed.
    - The steps, in order:
      1. refresh every child edge, and wait until that is done;
      2. require a choice for any newly discovered transition;
      3. while the parent is frozen, checkpoint and detach each child;
      4. only then close the parent's terminal group.
67. As a developer, I want a merged [PR](appendix-a-glossary.md#ext-pull-request) to propose closing its thread and never to close anything by itself, so that finishing is one keypress away.
    - Kiki never stops processes or deletes a workspace unasked.
    - The proposal is a notification with an action that opens the ordinary close approval card.
    - Merge [polling](appendix-a-glossary.md#ext-polling), notification, state updates, and the close proposal all ship with the [v1.x](appendix-a-glossary.md#v1-x-polish) GitHub integration rather than the coordination [acceptance slice](appendix-a-glossary.md#acceptance-slice).
68. As a developer, I want a PR closed without a merge to notify me but NOT archive its thread by itself, so that I can decide whether to continue.
69. As a developer, I want [`kk thread destroy`](09-commands.md#kk-thread-destroy) to preserve [jj](appendix-a-glossary.md#ext-jj) [revisions](appendix-a-glossary.md#ext-revision), so that ordinary cleanup never means losing history.
    - It never expands a guessed `jj abandon` [revset](appendix-a-glossary.md#ext-revset).
    - It deletes the local thread [projections](appendix-a-glossary.md#projection) through a [journal](appendix-a-glossary.md#lifecycle-journal) bound to that one method.
    - Other [bookmarks](appendix-a-glossary.md#bookmark) on the tip and on earlier commits survive destroy.
70. As a developer, I want plain `kk close` to leave any open PR untouched, so that GitHub-visible state is preserved unless I deliberately change it.
    - `kk close --discard-pr` is the explicit "also close the PR" option.

## Observability and notifications

71. As a developer, I want [acceptance-slice](appendix-a-glossary.md#acceptance-slice) attention notifications only for events the coordination core can raise by itself, so that the core does not promise remote [polling](appendix-a-glossary.md#ext-polling) it lacks.
    - The events are: a blocked or crashed [agent](appendix-a-glossary.md#ext-agent), a [conflicted](appendix-a-glossary.md#ext-conflict) [cascade](appendix-a-glossary.md#cascade-reconciliation), an exhausted delivery, a followed parent abandoned, a failed lifecycle operation, and a [projection issue](appendix-a-glossary.md#projection-issue). This is the list in [Orientation](01-orientation.md).
    - A permission prompt is one way an agent becomes blocked. Detecting it depends on the [harness adapter](appendix-a-glossary.md#ext-adapter)'s `attention_events` proof (see [The permission-prompt signal](13-architecture/harness-adapter.md#the-permission-prompt-signal)). For a [harness](appendix-a-glossary.md#harness) without that proof, permission-prompt detection is [v1.x](appendix-a-glossary.md#v1-x-polish); a crash still shows as blocked.
    - An agent reporting its goal complete is also in the acceptance slice, and it is quieter. By default (`soft`) it is a status mark plus a [toast](appendix-a-glossary.md#toast) in each attached [kiki client](appendix-a-glossary.md#kiki-client). It sends no OS notification.
    - Merge and PR-check notifications are added by the v1.x GitHub integration.
72. As a developer, I want notifications to be configurable per-event-type, so that I can choose what is worth interrupting me.
    - Each event has a level: `loud`, `soft`, or `silent`. [Configuration](11-configuration.md#event-keys) lists the event keys and their defaults.
73. As a developer, I want [CI](https://en.wikipedia.org/wiki/Continuous_integration) status changes on a [PR](appendix-a-glossary.md#ext-pull-request) to notify me but NOT start any fix by themselves, so that kk does not assume what to do.
74. As a developer, I want the [TUI](appendix-a-glossary.md#ext-tui) to show a tree of [threads](appendix-a-glossary.md#thread) (parent-child via [follows](appendix-a-glossary.md#follows)), so that I can visualize my work structure. (v1.x, with the [overlay](appendix-a-glossary.md#overlay-tui).)
    - In the acceptance slice, [`kk log`](09-commands.md#kk-log) shows the same tree as text.
75. As a developer, I want [`kk status`](09-commands.md#kk-status) to distinguish the live [workspace](appendix-a-glossary.md#workspace) [head](appendix-a-glossary.md#thread-head) from its [bookmark](appendix-a-glossary.md#bookmark) checkpoint, so that ordinary bookmark lag is never mistaken for lost work.
    - It shows where kiki last [placed the checkpoint](appendix-a-glossary.md#checkpoint-placement).
    - It shows the [target it now expects](appendix-a-glossary.md#expected-bookmark-target) after [jj](appendix-a-glossary.md#ext-jj)'s own rewrites.
    - It shows whether the head is `current`, `behind`, `ahead`, or `diverged` relative to that target. This is the [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship).
    - A head that is only an empty commit on top of the checkpoint reads `current`. That is the case right after `jj commit` or `kk reopen`.
    - v1.x may add PR state.

## Configuration

76. As a developer, I want layered [TOML](https://toml.io/) configuration, so that team defaults can be committed while personal overrides stay personal.
    - The layers (see [Precedence](11-configuration.md#precedence)) are: defaults -> repo-shared-committed -> user-global -> repo-local (kept outside the repository) -> per-thread -> env -> [CLI](appendix-a-glossary.md#ext-cli) flags.
    - (The full set of layers is [v1.x](appendix-a-glossary.md#v1-x-polish). The [acceptance slice](appendix-a-glossary.md#acceptance-slice) ships only the minimal configuration that [Orientation](01-orientation.md) lists.)
77. As a developer, I want [`kk config get|set|unset|edit|show`](09-commands.md#kk-config) commands, so that I can manage config without hand-editing files.
    - (`get` and `show` are in the acceptance slice. `set`, `unset`, and `edit` are v1.x.)
    - `kk config show` prints the merged configuration with the layer each value came from.
78. As a developer, I want `kk config get <key>` to show which layer the effective value came from, so that "why is my config not taking effect" is fast to debug.
79. As a developer, I want unknown config keys to produce warnings (not errors), so that old configs survive kk upgrades.
80. As a developer, I want an opt-in `Kk-Auto: true` description [trailer](08-metadata.md#trailers) (a labeled last line), so that I can audit which descriptions were AI-written. (v1.x, with [auto-describe](appendix-a-glossary.md#auto-describe).)

## Pluggable UI architecture

81. As a future local UI author, I want a stable [gRPC](https://grpc.io/) contract over a [unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket), so that I can build another same-host UI without modifying kkd.
    - The contract exposes [daemon](appendix-a-glossary.md#ext-daemon) state and behavior. See [gRPC service](13-architecture/grpc.md).
    - After v1, a user can open their own profile from another authorized device. The [execution host](appendix-a-glossary.md#execution-host) checks each request and keeps the [thread](appendix-a-glossary.md#thread)’s [workspace](appendix-a-glossary.md#workspace), [harness](appendix-a-glossary.md#harness) login, and history. See [Remote access through profiles](13-architecture/remote-access.md).
82. As a future UI author, I want the server to send a [stream](13-architecture/grpc.md#streaming-events) of events for thread state changes, so that my UI reacts in real time without [polling](appendix-a-glossary.md#ext-polling).
83. As a developer, I want [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli), `kk` [TUI](appendix-a-glossary.md#ext-tui), and [`kk-hook`](appendix-a-glossary.md#kk-hook) to be pure clients of the same gRPC [API](appendix-a-glossary.md#ext-api), so that UIs and the daemon can change independently.
    - None of them uses privileged internals.

## Cross-repo

84. As a developer, I want one kkd per user, not per repo, so that I have one simple picture: one [daemon](appendix-a-glossary.md#ext-daemon), one [credential](appendix-a-glossary.md#ext-credential) surface, one set of [CLI](appendix-a-glossary.md#ext-cli) verbs.
    - Each [`kk`](appendix-a-glossary.md#kk) [TUI](appendix-a-glossary.md#ext-tui) run still covers only one repo.
    - The cross-repo view ships as `kk ls` with the `repo` column.
85. As a developer, I want [`kk init`](09-commands.md#kk-init) in each repo to be the per-repo opt-in, so that it is clear what kkd manages.
86. As a developer, I want [`kk ls`](09-commands.md#kk-ls) outside a registered repo to list [threads](appendix-a-glossary.md#thread) across ALL registered repos with a `repo` column, so that I get the full picture.
87. As a developer, I want `kk ls` inside a registered repo to default to that repo, so that the default matches what I most likely want.
    - Repo scope and lifecycle scope are never mixed up.
    - `--all-repos` widens the repo scope to every registered repo.
    - `--all` widens the lifecycle scope to include closed threads.
    - The two flags compose independently.

## Hooks and harness integration

A [harness](appendix-a-glossary.md#harness) is the [agent](appendix-a-glossary.md#ext-agent) program kiki runs, such as [Claude Code](appendix-a-glossary.md#ext-claude-code) or [Codex](appendix-a-glossary.md#ext-codex). A [hook](appendix-a-glossary.md#ext-hook) is a command the harness runs at a set moment, such as before each [tool call](appendix-a-glossary.md#ext-tool-call); see [Claude Code hooks](https://docs.claude.com/en/docs/claude-code/hooks).

88. As a developer, I want kk to launch its managed Claude session with isolated hook settings for that launch only, so that my non-kk Claude Code work is unaffected.
    - The tracked `.claude/settings.json` is never overwritten.
89. As a developer, I want kiki to refuse a managed session when it cannot prove that it alone controls the pre-tool boundary, so that user hooks cannot [race](appendix-a-glossary.md#ext-race-condition) [workspace](appendix-a-glossary.md#workspace) reconciliation.
    - Such a session is unsafe, because user hooks could run at the same time.
    - Kiki preserves unrelated hook types only when the harness can isolate them.
90. As a developer, I want any fallback merge into `.claude/settings.local.json` to leave my own content intact, so that nothing user-owned is overwritten or deleted.
    - The merge preserves the bytes already there through an ownership record based on a [hash](appendix-a-glossary.md#ext-hash) of the content.
    - On close, kiki restores only its own fragment.
91. As a developer, I want kk to launch its managed Codex session under a `CODEX_HOME` generated for that launch, so that my non-kk Codex work is unaffected.
    - Nothing under `<workspace>/.codex/` is ever written.
    - Kiki's hooks are pre-trusted there.
    - My own `~/.codex/` configuration is excluded by the way this is set up.

    91a. As a developer on a harness version that cannot prove its batch boundary, I want kk to fall back to a restart+resume that carries its own [proof](appendix-a-glossary.md#restartstartup-delivery-proof) for context delivery, so that delivery can continue at the cost of restarting the agent.
    - Examples of such a version: a Codex version that changed how it dispatches calls, or a Claude Code version without a clear batch-completion signal.
    - A version that cannot supply the restart proofs either is unsupported for managed execution. Kiki does not silently come close instead.

92. As a developer, I want the [`kk-hook`](appendix-a-glossary.md#kk-hook) [sidecar](appendix-a-glossary.md#ext-sidecar) to add [latency](appendix-a-glossary.md#ext-latency) too small to notice to each agent tool call, so that the hook never feels in the way.
    - The target is under 5ms in the typical case.

## Trust model and auditability

93. As a developer, I want risky operations to require a one-use [approval](appendix-a-glossary.md#human-approval), so that a buggy [hook](appendix-a-glossary.md#ext-hook) or [agent](appendix-a-glossary.md#ext-agent) invoking [`kk`](appendix-a-glossary.md#kk) cannot inherit reusable human authority.
    - Risky operations are those that destroy something, reach another thread, make a [sensitive read](04-authority.md#sensitive-reads), or are visible outside the machine.
    - The approval is bound to the exact method and target.
    - By default it is issued through an interactive foreground flow, where I confirm the plan myself.
    - The only other source is an [automation policy](appendix-a-glossary.md#automation-policy) rule that I wrote and activated (stories 144 to 149). Such a rule issues a one-use [`PolicyApproval`](appendix-a-glossary.md#policy-approval) for the exact plan.
    - There is no `--yes` flag, no piped confirmation, no approval from an [environment variable](appendix-a-glossary.md#ext-environment-variable), and no reusable approval token.
94. As a developer, I want each [thread](appendix-a-glossary.md#thread)'s [`kk-hook`](appendix-a-glossary.md#kk-hook) to get a [`ThreadScoped`](appendix-a-glossary.md#threadscoped-credential) [credential](appendix-a-glossary.md#ext-credential) bound to that thread's id, so that a faulty hook cannot change any other thread's state.
95. As a developer, I want every request to the [daemon](appendix-a-glossary.md#ext-daemon) that can be parsed recorded exactly once in [SQLite](https://www.sqlite.org/), so that I can search what happened.
    - Kiki does not need to invent a repo for first-time setup requests or for requests it could not route.
    - This covers every attempt: accepted or rejected, [gRPC](appendix-a-glossary.md#ext-grpc) or [MCP](https://modelcontextprotocol.io/).
    - Resolved-repo attempts go in that repo's audit table.
    - Unscoped or unresolved attempts go in the user-level table.
96. As a developer, I want [`kk audit log`](09-commands.md#kk-audit), and `kk thread audit` for one thread's part, to show the [audit trail](appendix-a-glossary.md#ext-audit-log).
    - I understand that [append-only](appendix-a-glossary.md#ext-append-only) (rows are added, never changed) is enforced by daemon [APIs](appendix-a-glossary.md#ext-api) and is not tamper-proof against my [UID](appendix-a-glossary.md#ext-uid) (my own user account).
97. As a developer, I want the trust model to state its protections and limits.
    - One-shot approvals reduce accidental agent authority.
    - [Policy activation](04-authority.md#activating-a-policy) is good hygiene of the same kind. It keeps an agent from granting itself authority by editing a config file. It is not a security boundary.
    - They do not defend against an actively malicious same-UID process that can impersonate user interaction or modify local state.

## Thread transcript

The [thread transcript](appendix-a-glossary.md#thread-transcript) is kiki's stored record of the conversation in a [thread](appendix-a-glossary.md#thread).

98. As a developer, I want kkd to save a thread's conversation to a [durable](appendix-a-glossary.md#ext-durable) on-disk log, so that I can look back at more than what was committed.
    - It captures each conversational text event written by a human, an agent, or kk.
    - Each event is bound to the [jj](appendix-a-glossary.md#ext-jj) [change](appendix-a-glossary.md#ext-change) id that was [`@`](appendix-a-glossary.md#ext-working-copy-commit) at capture time.
99. As a developer, I want the thread transcript to live in `~/.config/kiki/repos/<repo_id>/state.db`, so that its text does not enter the repo or anything kiki publishes.
    - That text may hold dead ends, tool errors, or quoted file contents.
    - The file is centralized under `~/.config/kiki/`, never pushed, and never inside the source repo's filesystem.
    - [Provider egress](appendix-a-glossary.md#provider-egress) has its own consent and remains explicit. (Provider egress means sending text to the company that hosts the [model](appendix-a-glossary.md#ext-model).)
100.  As a developer, I want `kk thread transcript [<change>]` to print messages for a change, so that I can recall context as a human reader.
      - `--search <query>` gives full-text search.
      - `--range <from>..<to>` gives spans.
      - `--recent <n>` gives the tail of the thread. See [`kk thread transcript`](09-commands.md#kk-thread-transcript).
101.  As a developer, I want my [agent](appendix-a-glossary.md#ext-agent) to be able to read its own thread's log mid-task, so that it can recall what happened earlier without my copying it over.
      - The agent reads it through a kiki-hosted [MCP](https://modelcontextprotocol.io/) server.
      - This follows the [v1.x](appendix-a-glossary.md#v1-x-polish) human transcript surface and is not acceptance work.
102.  As a developer, I do NOT want my agent to read another thread's log via MCP in v1, so that sharing waits for the [v2 design](16-roadmap.md#v2-mcp-substrate) and its safeguards.
      - Those safety mechanisms are [causal-chain](appendix-a-glossary.md#causal-chain) detection, depth caps, and an [audit trail](appendix-a-glossary.md#ext-audit-log).
103.  As a developer, I want the v1.x [`kk reopen --catch-up`](09-commands.md#kk-reopen) flow to send the resumed agent a brief [catch-up](appendix-a-glossary.md#catch-up) made from the transcript, so that it need not start cold.
      - The flow previews the catch-up first.
      - It sends the catch-up after first-use consent.
      - Provider egress is never mislabeled as local-only.
104.  As a developer, I want [auto-describe](appendix-a-glossary.md#auto-describe) and [PR](appendix-a-glossary.md#ext-pull-request) drafting to NOT read from the locally stored transcript, so that private recall text cannot silently leak into what is published.
      - This is the [no-publication rule](appendix-a-glossary.md#no-publication-rule).
105.  As a developer, I want [`kk thread destroy`](09-commands.md#kk-thread-destroy) to delete the thread transcript by default, so that destroy means destroy unless I say otherwise.
      - It also deletes the local [bookmark](appendix-a-glossary.md#bookmark) and the thread's other local [projections](appendix-a-glossary.md#projection).
      - The thread's jj [revisions](appendix-a-glossary.md#ext-revision) are still kept by default (story 69).
      - `--keep-log` is the explicit way to keep the transcript.
106.  As a developer, I want transcript capture to go through a [`TranscriptAdapter`](appendix-a-glossary.md#transcriptadapter) [trait](appendix-a-glossary.md#ext-rust) (a Rust interface), so that all [harnesses](appendix-a-glossary.md#harness) share one path.
      - Both v1 harnesses, [Claude Code](appendix-a-glossary.md#ext-claude-code) and [Codex](appendix-a-glossary.md#ext-codex), use it.
      - Later harnesses can be added without touching the log [schema](appendix-a-glossary.md#ext-schema) or the read [API](appendix-a-glossary.md#ext-api).
107.  As a developer, I do NOT want low-level agent output captured in the initial transcript release, so that the log is a readable story rather than a wordy [event stream](appendix-a-glossary.md#ext-event-stream).
      - Left out are token-streaming deltas (the small pieces of a reply as it is generated), structured [tool-call](appendix-a-glossary.md#ext-tool-call) inputs and outputs, and extended-thinking blocks (the [model](appendix-a-glossary.md#ext-model)'s recorded reasoning).

## Revision and status view (`kk log`, `kk status`)

108. As a developer, I want [`kk log`](09-commands.md#kk-log) to be the revision view I use every day, so that I see what I am working on without drowning in everyone else's history.
     - It is like `jj log`, but it knows about the stack. See [stack-aware collapse](appendix-a-glossary.md#stack-aware-collapse).
     - My current [thread](appendix-a-glossary.md#thread)'s [revisions](appendix-a-glossary.md#ext-revision) are shown in detail.
     - Unrelated threads collapse to one-line summaries.
109. As a developer, I want `kk log` to expand the whole [follows](appendix-a-glossary.md#follows)-stack of the current thread by default, so that stacked work reads as one chain.
     - I should not have to switch threads to see what I am building on.
     - The stack is the current thread plus every [ancestor](appendix-a-glossary.md#ext-ancestor) thread up to [trunk](appendix-a-glossary.md#ext-trunk).
110. As a developer, I want sibling and unrelated threads to render as collapsed one-liners, so that scanning is cheap and the screen stays useful.
     - Each one-liner shows the [bookmark](appendix-a-glossary.md#bookmark), an optional [PR](appendix-a-glossary.md#ext-pull-request) number, a status [glyph](appendix-a-glossary.md#ext-glyph), and the thread's last revision description.
111. As a developer, I want `kk log --no-stack` to expand only the current thread, so that I have a focused view when the stack is irrelevant to what I'm reading.
     - The [ancestor](appendix-a-glossary.md#ext-ancestor) threads collapse.
112. As a developer, I want `kk log --all` to include closed/archived threads as collapsed lines, so that I can find archived work without leaving the log.
113. As a developer, I want `kk log --wide` (`-w`) to switch collapsed lines to a richer format, so that I get a one-screen status view when I want one.
     - The richer format includes PR draft/ready state, [CI](appendix-a-glossary.md#ext-ci) roll-up, and [agent](appendix-a-glossary.md#ext-agent) state.
114. As a developer, I want `kk log -r <revset>` to pass through to a [jj](appendix-a-glossary.md#ext-jj) [revset](https://docs.jj-vcs.dev/latest/revsets/), so that I have one explicit escape hatch for "I know exactly what I want."
     - A revset is an expression in jj's query language for picking revisions.
     - Results are drawn with kk decoration ([PR](appendix-a-glossary.md#ext-pull-request) badges, thread coloring).
     - Collapse logic is disabled.
115. As a developer, I want `kk log -r` combined with `--no-stack`/`--all`/`--wide` to error rather than silently ignore the conflicting flag, so that it stays clear which flag wins.
116. As a developer, I want `kk log` to still render something useful when no thread can be resolved, so that the command is always useful from anywhere in a registered repo.
     - "No thread can be resolved" means none is found from an explicit target, the environment, [Rex](appendix-a-glossary.md#rex) block identity, or [cwd](appendix-a-glossary.md#ext-working-directory).
     - In that case `kk log` renders the trunk in detail with all repo threads as collapsed lines.
     - It adds a header that says the view is limited.
117. As a developer, I want `kk log` invoked outside any registered repo to error with a pointer to `kk ls` (the cross-repo view), so that `kk log` and `kk ls` stay distinct concepts.
118. As a developer, I want [`kk status`](09-commands.md#kk-status) to print a small kk header followed by literal `jj st` output, so that I can read both without learning a new listing.
     - I get the thread context plus the file listing I already know how to read.
     - The `jj st` output covers the [working copy](appendix-a-glossary.md#ext-working-copy).
     - No background [process](appendix-a-glossary.md#ext-process) ever [snapshots](appendix-a-glossary.md#ext-snapshot) my files.
     - The header shows thread, PR, CI, agent state, and follows summary.
     - (`kk status` is in the [acceptance slice](appendix-a-glossary.md#acceptance-slice). Its PR and CI fields are [v1.x](appendix-a-glossary.md#v1-x-polish); until those integrations ship, the header leaves them out.)
     - The `jj st` part is run by the [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli) in my own contextual [workspace](appendix-a-glossary.md#workspace), exactly as if I had typed it. It is never run by the [daemon](appendix-a-glossary.md#ext-daemon).
     - The header comes from [pinned reads](appendix-a-glossary.md#pinned-read) that do not touch the working copy.
119. As a developer, I want `kk status --diff` (`-p`) to append the working-copy patch (the line-by-line changes), so that I can review changes without dropping to `jj diff`.
     - `--diff --stat` appends a diffstat (a count of changes per file) instead.
     - Both go through the same explicit, human-invoked passthrough in my own contextual workspace.
120. As a developer, I want `kk status --no-jj` to print only the kk header, without the working-copy section, so that I can use the thread context in scripts.
     - The [overlay](appendix-a-glossary.md#overlay-tui) and UI [pane](appendix-a-glossary.md#ext-pane) can then reuse the same renderer cheaply.
121. As a developer, I want the cascade-state indicator in `kk status` to be three-valued, with no count, so that I can read the most common signal at a glance.
     - The values are `in sync`, `pending`, and `conflicted`.
     - The noisy detail ("how many [cascades](appendix-a-glossary.md#cascade-reconciliation) behind") then doesn't keep distracting me.
122. As a developer, I want `kk` to remain pure [porcelain](appendix-a-glossary.md#porcelain), so that anything jj can do, I do via `jj` directly.
     - I do not have to learn a near-copy of jj that might slowly stop matching it.
     - Porcelain here means a thin, human-friendly layer on top of another tool.
     - `kk log` and `kk status` take on no jj flags beyond `-r <revset>`.

## Interactive overlay TUI (`kk` / overlay keybinding)

The [overlay](appendix-a-glossary.md#overlay-tui) is kiki's interactive screen. [Interface](10-interface/spec.md#overlay) specifies it. Stories 123 to 129 are all v1.x: the overlay is [v1.x polish](appendix-a-glossary.md#v1-x-polish).

123. As a developer, I want the overlay TUI to be a [thread list](appendix-a-glossary.md#thread-list) beside a [preview pane](appendix-a-glossary.md#preview-pane), so that one panel answers my two main questions. (v1.x.)
     - The thread list is on the left and the preview pane on the right.
     - The questions are "where am I in the work?" and "who needs me?" I get both answers without leaving navigation.
     - The thread list shows two sections.
     - On top is a Stack section: the same stack-aware log as `kk log`, with the current [thread](appendix-a-glossary.md#thread)'s status inlined under its [bookmark](appendix-a-glossary.md#bookmark) line.
     - Below it is an Activity section: the same threads, flat-listed by most-recent [agent](appendix-a-glossary.md#ext-agent) event.
124. As a developer, I want to move a cursor over log lines and press `enter` to switch to that thread, so that the most common action is the cheapest keystroke. (v1.x.)
     - j/k or the arrow keys move the cursor.
     - Switching dismisses the overlay.
125. As a developer, I want `space` to preview the cursored thread in the right [pane](appendix-a-glossary.md#ext-pane) without changing my active thread, so that I can peek before committing to a switch. (v1.x.)
     - The preview is the [transcript](appendix-a-glossary.md#thread-transcript) tail, the diff, or the comments, toggleable via `t`/`d`/`c`.
126. As a developer, I want verbs that destroy or create to be available only in the overlay TUI, so that a stray keypress or click elsewhere can't take action. (v1.x.)
     - The verbs are `n` [spawn](03-threads.md#creation), `N` spawn-as-child-of-cursored, `p` publish, `x` close, `i` interrupt, and `r` reopen.
     - `n` follows the thread the overlay runs in by default, the same as `kk new` typed there.
     - `a` shows or hides closed rows, so that `r` can reach a closed thread.
     - They are not available in the UI pane or the [thread sidebar](appendix-a-glossary.md#thread-sidebar).
     - (`c` is reserved for the PR-comments preview in story 125; close binds to `x` to avoid the collision.)
127. As a developer, I want consequential overlay verbs (`x`, `i`) to open an approval card from the [daemon](appendix-a-glossary.md#ext-daemon) first, so that hitting the wrong key does not cost me work. (v1.x.)
     - The confirmation is bound to the exact plan.
     - The card is drawn only by kiki's own foreground [presenter](appendix-a-glossary.md#approvalpresenter).
     - Inside the [kiki client](appendix-a-glossary.md#kiki-client), that is the client's own [`kk`](appendix-a-glossary.md#kk) process, in the terminal it owns.
     - It is never drawn by a [Rex](appendix-a-glossary.md#rex) notice, a [Rex app](appendix-a-glossary.md#rex-app), or a Rex key binding.
128. As a developer, I want `t` and `T` to be two depths of the same transcript view, so that a quick look and a full read share one letter. (v1.x.)
     - Lowercase `t` in the overlay shows a preview of the transcript's newest messages in the right pane, alongside `d` diff and `c` [PR](appendix-a-glossary.md#ext-pull-request) comments.
     - Shift-`T` opens a full-screen [`kk thread transcript`](09-commands.md#kk-thread-transcript) reader for the cursored thread.
129. As a developer, I want `?` to toggle the [chord ribbon](appendix-a-glossary.md#chord-ribbon) listing the keys active for the current selection, so that I can find the actions without memorizing them. (v1.x.)

## Thread sidebar and UI pane (opt-in)

The [thread sidebar](appendix-a-glossary.md#thread-sidebar) is the part of the [kiki client](appendix-a-glossary.md#kiki-client) that lists every [thread](appendix-a-glossary.md#thread). The UI [pane](appendix-a-glossary.md#ext-pane) is kiki's own optional [`ui` role pane](appendix-a-glossary.md#ui-role-pane). Stories 130 to 137 are all [v1.x](appendix-a-glossary.md#v1-x-polish). The [acceptance slice](appendix-a-glossary.md#acceptance-slice) provisions the [agent](appendix-a-glossary.md#ext-agent) pane only, and its thread sidebar shows only the list of thread names.

130. As a developer, I want to opt into a UI pane in every thread's [terminal group](appendix-a-glossary.md#terminal-group), so that I always see the Stack tree without opening the [overlay](appendix-a-glossary.md#overlay-tui). (v1.x.)
     - I opt in with `[ui] ui_pane = true` in my user-global config. See [UI keys](11-configuration.md#ui-keys).
     - The tree appears alongside the list the thread sidebar gives me.
     - The UI pane sits left of the agent and is `[ui] ui_pane_width` columns wide.
131. As a developer, I want `kk new <name> --ui-pane` / `--no-ui-pane` to override my UI-pane default per thread, so that one-off threads can opt in or out without changing global config. (v1.x.)
132. As a developer, I want each view to show one consistent thing, so that I know what a view means wherever I see it. (v1.x.)
     - Kiki does not draw the same thing in two places.
     - The UI pane renders the same Stack tree and inlined status the overlay does.
     - The thread sidebar carries the cross-repo list and attention state.
133. As a developer, I want the UI pane restricted to navigation-only keys, so that accidental focus on the UI pane cannot change state. (v1.x.)
     - The keys are j/k/arrows/enter/?, plus mouse click-to-focus and scroll.
     - Verbs that destroy or create have no key here.
134. As a developer, I want the [role panes](appendix-a-glossary.md#role-pane) (agent, [shell](appendix-a-glossary.md#ext-shell), and UI) to be set up with the terminal group, so that they are reliably present. (v1.x.)
     - This happens during [`kk new`](09-commands.md#kk-new)'s recoverable creation [saga](appendix-a-glossary.md#saga).
     - The saga does not assume that a database [transaction](appendix-a-glossary.md#ext-transaction) can include terminal-runtime operations.
     - Navigation does not change my layout.
     - Each pane is launched by direct [argv](appendix-a-glossary.md#ext-argv) with an explicit [working directory](appendix-a-glossary.md#ext-working-directory). Its [launcher](appendix-a-glossary.md#pane-launcher) sets the thread's context variables.
     - Kiki makes sure the panes exist again only at `kk reopen` and at a `kk repair` terminal restart.
     - It never does so at `kk switch`.
135. As a developer, I want kk to NOT put back a shell or UI pane I closed on purpose, so that my layout choices are honored. (v1.x.)
     - It comes back only when the thread is reopened or its terminal is restarted.
     - If I want another shell, I add one with the kiki client's split keys. Kiki treats it as a [`user` pane](appendix-a-glossary.md#user-pane).
136. As a developer, I want role panes set up whether or not any client is attached, so that thread creation never depends on the window I used. (v1.x.)
     - A client's size makes no difference either.
     - With no viewer, a [Rex](appendix-a-glossary.md#rex) terminal is 80 columns by 24 rows. A pane takes the size of the kiki client that shows it.
137. As a developer, I want a later change to `[ui] ui_pane` to take effect when a terminal group is next set up, so that existing threads stay unchanged. (v1.x.)
     - I am not surprised by an existing thread that stays unchanged.
     - A terminal group is provisioned at `kk new`, `kk reopen`, or a terminal restart.
     - The change does not reshape live terminal groups.
     - A warning from `kk config set` makes the delay visible.

## Shell pane (opt-out)

Stories 137a and 137b are [v1.x](appendix-a-glossary.md#v1-x-polish): the `shell` [role pane](appendix-a-glossary.md#role-pane) is v1.x polish. In the [acceptance slice](appendix-a-glossary.md#acceptance-slice), close already treats every [pane](appendix-a-glossary.md#ext-pane) in the [terminal group](appendix-a-glossary.md#terminal-group) the way story 137b describes.

137a. As a developer, I want every [thread](appendix-a-glossary.md#thread)'s terminal group to come up with a [shell pane](appendix-a-glossary.md#shell-pane) by default, so that direct [`jj`](appendix-a-glossary.md#ext-jj) / [`gh`](appendix-a-glossary.md#ext-gh) / test invocations live alongside the [agent](appendix-a-glossary.md#ext-agent). (v1.x.)

- The shell pane sits alongside the agent pane in the same [Rex](appendix-a-glossary.md#rex) window.
- Without it, I would have to open a separate terminal and `cd` into the [workspace](appendix-a-glossary.md#workspace) each time.
- The pane is positioned below the agent in the default layout, or to the right via `[ui] shell_pane_position`.
- Its [cwd](appendix-a-glossary.md#ext-working-directory) is set to the jj workspace.
- `KIKI_THREAD_ID` is set explicitly.
- No approval, Admin, or [automation credential](appendix-a-glossary.md#automation-credential) is in its environment.
- The rest of its environment comes from my login baseline rather than from whichever terminal ran `kk new`.
- The [shell](appendix-a-glossary.md#ext-shell) process is taken from my `$SHELL`.

137b. As a developer, I want the shell pane to end with the terminal group at `kk close`, so that it is clear exactly what a close ends. (v1.x.)

- The agent ends with it, and so do any other panes or windows I added.
- The close plan lists the [processes](appendix-a-glossary.md#ext-process) found in them. Kiki [freezes](appendix-a-glossary.md#freeze) them, terminates them, and verifies that they are gone.
- This teaches me not to leave long-running jobs in the thread's panes expecting them to survive.

## Stated non-goals

138. As a developer, I do NOT want kk to manage or cap my [agent](appendix-a-glossary.md#ext-agent)'s resource use (CPU, RAM, tokens), so that those decisions stay in my hands.
     - Tokens are the units of text a [model](appendix-a-glossary.md#ext-model) reads and writes.
139. As a developer, I do NOT want kk to refuse [`jj`](appendix-a-glossary.md#ext-jj), [`gh`](appendix-a-glossary.md#ext-gh), or native [Rex](appendix-a-glossary.md#rex) operations I run directly, so that kk only adds to my tools.
     - Native Rex operations are the `rex` command and the [Rex app](appendix-a-glossary.md#rex-app) on kiki's [dedicated server](appendix-a-glossary.md#dedicated-rex-server).
140. As a developer, I do NOT want kk to show CPU/RSS (processor and memory use) for agent [processes](appendix-a-glossary.md#ext-process).
     - That is what Activity Monitor and htop are for.
     - Duplicating them poorly clutters kk.
141. As a developer, I do NOT expect per-thread [workspace](appendix-a-glossary.md#workspace) isolation to act as a security boundary in v1.
     - A security boundary here would mean filesystem ACLs (access control lists) or [sandboxing](<https://en.wikipedia.org/wiki/Sandbox_(computer_security)>).
     - That is a future-version concern.
     - v1 promises only cooperative separation.

## Headless operation

kiki must be fully operable [headless](appendix-a-glossary.md#headless). That word covers two things:

- **No UI.** Nothing needs an attached [kiki client](appendix-a-glossary.md#kiki-client), a [Rex app](appendix-a-glossary.md#rex-app), the [overlay](appendix-a-glossary.md#overlay-tui), the UI [pane](appendix-a-glossary.md#ext-pane), or a desktop session.
- **No human.** An activated [automation policy](appendix-a-glossary.md#automation-policy) can stand in for the person who would confirm an approval.

The operator in these stories runs kiki on a machine like a build server, a container, or a cloud host reached over [SSH](appendix-a-glossary.md#ext-ssh). Stories 142 to 154 and 156 to 158 are in the [acceptance slice](appendix-a-glossary.md#acceptance-slice). Stories 142 to 152 and 156 to 158 are built in Stage 1 of the [build sequence](15-build-sequencing.md), because kiki's own [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) need them. Stories 153 and 154 are built in Stage 2. Story 155 is [v1.x](appendix-a-glossary.md#v1-x-polish). Running with no UI is a v1 [invariant](02-invariants.md#kiki-runs-headless).

142. As an operator, I want kiki to work fully with no UI attached, so that it runs the same on a server as on my laptop.
     - This covers every kiki command, [lifecycle](03-threads.md#lifecycle-states) step, and safety proof.
     - The terminal server runs with zero clients attached.
     - A [thread](appendix-a-glossary.md#thread) is created, reconciled, repaired, and closed the same way whether or not anyone is watching.
     - The kiki client, its overlay and [thread sidebar](appendix-a-glossary.md#thread-sidebar), and the UI pane are views. Anything they show, I can also get from a command with `--json`.
143. As an operator, I want `kk daemon install` to install and start [`kkd`](appendix-a-glossary.md#kkd) without asking me anything, so that a setup script can bring up a new machine.
     - A first install needs no [credential](appendix-a-glossary.md#ext-credential). It creates the Admin bootstrap credential and prints the path of its file.
     - A later run that changes an existing installation needs my confirmation at a foreground terminal, or `--admin-credential-file <path>`.
     - The interactive first-run question stays for people at a terminal (story 4).
     - On a host with no user [service manager](appendix-a-glossary.md#ext-service-manager), such as many containers and [CI](appendix-a-glossary.md#ext-ci) runners, I run `kkd --foreground` under my own supervisor. `kkd` then starts the terminal server as a detached process. On its first start it creates the Admin bootstrap credential and logs its path.
     - The same proof gate applies there: the terminal server and the [agents](appendix-a-glossary.md#ext-agent) must outlive a `kkd` crash. A platform that fails that proof is unsupported.
     - See [`kk daemon install`](09-commands.md#kk-daemon-install).
144. As an operator of a machine with no human, I want to activate my [automation policy](appendix-a-glossary.md#automation-policy) with the [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential), so that nobody has to be at a keyboard.
     - I write the rules in the `[automation]` section of my user config file. See [Configuration · Automation keys](11-configuration.md#automation-keys).
     - I run `kk automation apply --admin-credential-file <path>`.
     - On a machine with a person, the same command instead shows the full policy, and how it differs from the active one, in a foreground terminal for me to confirm.
     - The Admin credential is still never loaded automatically and never given to an agent.
     - No approval presenter needs to be enrolled on such a machine.
     - See [Authority · Activating a policy](04-authority.md#activating-a-policy).
145. As a developer, I want an edit to `[automation]` to do nothing until I activate it, so that no agent or stray script can grant itself authority.
     - `kkd` evaluates only the stored copy of the policy that was activated.
     - `kk automation status` shows the active policy, its [digest](appendix-a-glossary.md#ext-hash), who activated it and when, and whether the file now differs from it.
     - `kk automation revoke` clears the active policy. It only removes authority, so it needs no approval.
     - Only my user config file can hold the policy. A repository, a thread, the environment, and `--config` cannot set it.
     - A policy rule can never approve activating a policy.
146. As an operator, I want a named [automation credential](appendix-a-glossary.md#automation-credential) for my scripts, so that a script can ask for approvals without holding Admin or a thread's credential.
     - I create it with `kk automation credential create <name>`. Creating or rotating one needs the same gate as activation: a person's foreground confirmation, or the Admin credential.
     - `kk automation credential revoke <name>` needs no approval, and any credential of mine may call it. `list` shows what exists.
     - The credential lives at `~/.config/kiki/automation/<name>.cred`, readable only by me, outside every [managed workspace](appendix-a-glossary.md#workspace).
     - kiki never puts it into a [harness](appendix-a-glossary.md#harness), a [hook](appendix-a-glossary.md#ext-hook), or a pane's environment.
     - My script presents it with `KIKI_AUTOMATION_CREDENTIAL_FILE` or `--automation-credential-file <path>`.
     - By itself it can only read repo summaries, read each thread's status and non-sensitive state, and ask for approvals. Everything consequential it does goes through the policy.
     - Even an ordinary change to a thread, such as a checkpoint, needs a rule when my script makes it, because the script is not that thread. The rule names the [`thread-op`](appendix-a-glossary.md#thread-op) operation.
     - It can never confirm a human's approval, and it is never accepted in place of Admin.
     - See [`kk automation`](09-commands.md#kk-automation).
147. As an operator, I want to script a whole thread lifecycle with that credential, so that work can start, run, and finish with no person present.
     - The script runs `kk init`, then `kk new <name> -m "<prompt>"`, waits for the agent, reads the result, and runs `kk close`.
     - Each step that needs an approval gets one from a rule that names my credential and that operation. [`kk`](appendix-a-glossary.md#kk) prints the plan and "approved by rule `<name>`", and does not prompt.
     - `kk init` run with an automation credential needs a rule that allows `init`.
     - The [first prompt](appendix-a-glossary.md#ext-prompt) is given with `kk new -m`.
148. As an operator, I want the rules for unattended approval to be fully configurable, so that I decide exactly how much kiki may do without me.
     - A rule names who is asking (`principals`), which repos, which `operations`, and which [risk labels](appendix-a-glossary.md#risk-label) it will `accept`.
     - A rule either allows the plan or requires a human. A rule that requires a human wins over any rule that allows.
     - Only a rule that allows uses `accept`. A rule that requires a human matches whatever risk labels the plan has.
     - A plan that no rule matches needs a human, as it does with no policy at all.
     - An agent gets authority from the policy through rules that match its thread credential, including the wildcard [principal](appendix-a-glossary.md#ext-principal). An agent can never confirm a human's approval.
     - I may use `*` for principals, repos, operations, and accepted risks. This lets any matching local caller do every operation that a policy may cover, except [provider consent](appendix-a-glossary.md#provider-egress-consent). Consent names a purpose and a provider.
149. As an operator, I want a policy rule to replace only the human's confirmation and never a safety check, so that unattended does not mean unsafe.
     - The plan, its digest, the [drift](appendix-a-glossary.md#drift) and expiry checks, the [freeze](appendix-a-glossary.md#freeze), the [holder scan](appendix-a-glossary.md#holder), the [final proof](appendix-a-glossary.md#final-proof), and [verified exit](appendix-a-glossary.md#verified-exit) all still run.
     - A plan that a safety proof refuses is refused under any rule, even one that accepts every label.
     - The plan that `kk` prints carries what the approval card would have shown, including its risk labels.
     - A [`PolicyApproval`](appendix-a-glossary.md#policy-approval) is single-use and bound to the exact plan, like a human's approval.
150. As an operator, I want `kk` never to prompt when it has no terminal, so that a script fails fast and never hangs on a question nobody will answer.
     - Every question `kk` can ask has a flag or argument that answers it.
     - Without a terminal, `kk` fails and names the missing flag.
     - When an approval is needed and no rule allows the plan, `kk` refuses. The message names the operation, the plan's risk labels, and the reason: no rule matched, or a named rule requires a human.
151. As an operator, I want every `kk` command to end with a documented [exit code](appendix-a-glossary.md#ext-exit-code), so that my script can branch on what happened without reading text.
     - `0` is success, `1` the operation failed, and `2` a usage error.
     - `3` means an approval was needed and none was available.
     - `4` means a precondition or a safety proof refused.
     - `5` means the [daemon](appendix-a-glossary.md#ext-daemon) is unreachable or not installed.
     - `6` means a [timeout](appendix-a-glossary.md#ext-timeout).
     - See [Commands · Exit codes](09-commands.md#exit-codes).
152. As an operator, I want `--json` output and a live [event stream](appendix-a-glossary.md#ext-event-stream), so that I can watch a headless host with scripts.
     - `--json` works on every read command and on every command's final result. It changes only how the output is drawn. See [Output for scripts](09-commands.md#output-for-scripts).
     - [`kk events`](09-commands.md#kk-events) prints the event stream for one thread or for the whole repo.
     - `--follow` keeps the stream open, and `--since <cursor>` resumes after the last event my script saw. The [cursor](appendix-a-glossary.md#ext-cursor) is a bookmark for that place in the stream.
     - This is the command-line form of the event stream in story 82.
153. As an operator, I want `kk wait [<thread>] --for <state>` to block until a thread reaches a state, so that a script can wait for an agent without [polling](appendix-a-glossary.md#ext-polling) (checking again and again). (Stage 2.)
     - The states are `quiescent`, `goal-complete`, `blocked`, `conflicted`, `closed`, and `issue`.
     - `--timeout <dur>` limits the wait. The command exits `0` when the state is reached and `6` on timeout.
     - See [`kk wait`](09-commands.md#kk-wait).
154. As an operator, I want a `loud` [attention event](appendix-a-glossary.md#attention-event) to run a program I name, so that a machine with no desktop can still reach me. (Stage 2.)
     - I set `[notifications] command` to the program and its arguments. Only my user config file can set it, because it makes `kkd` run a program.
     - `kkd` runs it once for each `loud` event, with the event as [JSON](appendix-a-glossary.md#ext-json) on [standard input](appendix-a-glossary.md#ext-standard-streams), with a short timeout, and never retries.
     - With `os_provider = "auto"` on a host with no desktop session, kiki uses the command when one is set and sends nothing otherwise.
     - See [Configuration · The `command` provider](11-configuration.md#the-command-provider).
155. As an operator, I want to allow [transcript-egress consent](appendix-a-glossary.md#provider-egress-consent) in my policy, so that a feature that uses a provider can run with no person present. (v1.x, with those features.)
     - The consent lets kiki send [transcript](appendix-a-glossary.md#thread-transcript) text to a named provider for a named purpose.
     - The rule must name `consent:<purpose>` and list the providers. A `*` in `operations` never matches consent.
     - A plain configuration key still cannot grant consent.
156. As an operator, I want kiki never to answer a harness's own permission prompt, so that what my agent may do stays set in the harness and not in kiki.
     - On a headless host I set the harness's own permission settings ahead of time.
     - If a prompt still appears, the agent waits and the blocked-agent event fires. It shows in `kk events` and reaches my notification command.
     - I can answer later by running `kk attach` over SSH.
157. As an operator, I want every approval a rule gives to be recorded, so that I can later see what ran without me and why it was allowed.
     - Each `PolicyApproval` writes an [audit row](appendix-a-glossary.md#ext-audit-log) with the rule name, the policy digest, the principal, the operation, and the risk labels.
     - Policy activation and revoke are audited at the user level. So are automation credential create, rotate, and revoke.
     - An audit reader can always tell a person's approval from a rule's.
158. As a developer who activated no policy, I want kiki to behave exactly as it did before, so that headless support costs me nothing.
     - A person confirms each approval at a foreground terminal.
     - A caller with no terminal is refused.
