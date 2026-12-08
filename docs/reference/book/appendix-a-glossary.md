# Appendix A: Glossary

This appendix defines the terms in kiki's reference. When two pages disagree about a word, this definition wins.

## How to use this glossary

Chapters link here the first time each section uses a special term.

- **Kiki's own terms** come first, grouped by topic. Each entry links to the chapter that holds the full rules.
- **[Outside terms](#outside-terms)** come last. Kiki did not invent them, so each links to an outside page.
- **Words in `code font`** are exact names.

Older records in the project journal use terms that are no longer here. Their links lead to the glossary as it was then.

## Threads and revisions

- <a id="thread"></a>**Thread**: one named line of work. It joins a [workspace](#workspace), a [terminal group](#terminal-group), an [agent](#ext-agent) conversation, and a chain of [revisions](#ext-revision). Its `thread_id` never changes; everything else about it may. See [Threads](03-threads.md#identity).
- <a id="workspace"></a>**Workspace**: the folder where one thread's files live. It is a [jj](#ext-jj) workspace: an extra [working directory](#ext-working-directory) on the same repository. See [Workspaces](03-threads.md#workspaces).
- <a id="working-revision"></a>**Working revision**: the revision an agent is editing now, which jj calls [`@`](#ext-working-copy-commit). It may be half done. See [Revisions](03-threads.md#the-working-revision).
- <a id="finished-revision"></a>**Finished revision**: a revision below `@` that has a description and content, and no [conflicts](#ext-conflict). Only finished revisions are offered to [children](#parent-thread). See [Finished revisions](03-threads.md#finished-revisions).
- <a id="finished-tip"></a>**Finished tip**: the newest [finished revision](#finished-revision) with no unfinished one beneath it. See [Finished revisions](03-threads.md#finished-revisions).
- <a id="unfinished"></a>**Unfinished work**: anything with content above the [finished tip](#finished-tip).<a id="unfinished-work"></a> Kiki shows it as `unfinished, N files`. See [Finishing work](03-threads.md#finishing-work).
- <a id="owned-chain"></a>**Owned chain**: the straight line of revisions from just after a thread's [base](#base) up to `@`. See [The owned chain](03-threads.md#the-owned-chain).
- <a id="base"></a>**Base**: the commit a thread sits on: its [parent thread](#parent-thread)'s [finished tip](#finished-tip), or a commit on [trunk](#ext-trunk). See [Parents and bases](03-threads.md#parents-and-bases).
- <a id="parent-thread"></a>**Parent and child**: a child thread sits on its parent's finished work. See [Parents and bases](03-threads.md#parents-and-bases).
- <a id="descendant"></a>**Descendant**: a child of a thread, or a child of one of its children, and so on. For processes, see [process descendant](#ext-process-descendant).
- <a id="root-thread"></a>**Root thread**: a thread whose [base](#base) is [trunk](#ext-trunk).
- <a id="pinned-thread"></a>**Pinned thread**: a thread that does not receive updates from trunk. See [Trunk](05-cascade.md#trunk).
- <a id="stacked-child"></a>**Stacked child**: a child that builds on its parent and [lands](#land) by itself. The [owner](#owner) usually makes these.
- <a id="helper"></a>**Helper**: a child that an agent made to do part of its job. It [folds](#fold) into its parent when closed. See [Closing a thread](03-threads.md#closing-a-thread).
- <a id="bookmark"></a>**Bookmark**: the jj [bookmark](#ext-bookmark) kiki makes for a thread. It marks the [finished tip](#finished-tip) and is never the thread's identity. See [The bookmark](03-threads.md#the-bookmark).
- <a id="slug"></a>**Slug**: the short form of a thread's name that is safe in folder names, such as `auth-ui`.
- <a id="condition"></a>**Condition**: something true about a thread now, such as `behind` or `conflicted`. Several can be true at once. See [Conditions](03-threads.md#conditions).
- <a id="diverged"></a>**Diverged**: the thread's revisions no longer form one straight chain, so kiki stops moving them. See [Conditions](03-threads.md#conditions).
- <a id="agent-display-states"></a>**Agent display state**: what kiki shows for an agent: `idle`, `working`, `finished`, `blocked`, or `stopped`. See [Agent display](03-threads.md#agent-display).

## Cascade

- <a id="cascade"></a>**Cascade**: how a change in a [base](#base) reaches the threads that sit on it. See [Cascade](05-cascade.md).
- <a id="base-update"></a>**Base update**: moving one thread onto the newest version of its base. See [Cascade](05-cascade.md#what-starts-an-update).
- <a id="safe-moment"></a>**Safe moment**: a time when no tool is known to be running, so kiki may change a thread's files. It is like waiting for someone to put down their pen. See [Safe moments](05-cascade.md#safe-moments).
- <a id="behind"></a>**Behind**: a [base update](#base-update) is waiting for a safe moment.
- <a id="conflicted"></a>**Conflicted**: the thread's revisions hold jj [conflicts](#ext-conflict) that its agent must fix. See [Conflicts](05-cascade.md#conflicts).
- <a id="recovery"></a>**Recovery**: an update could not prove that every edit was kept, so the thread waits for a choice. See [Proving nothing was lost](05-cascade.md#proving-nothing-was-lost).
- <a id="recovery-copy"></a>**Recovery copy**: the copy of edited files that kiki saves before a risky update. See [Saving before moving](05-cascade.md#saving-before-moving).
- <a id="swap-move"></a>**Swap move**: how kiki moves a thread's files. jj works on an [APFS clone](#ext-apfs-clone) of the folder, and then each changed file trades places with the live one. See [Moving](05-cascade.md#moving).
- <a id="note"></a>**Note**: a short message from kiki to an agent about something that changed. It may be repeated safely. See [Notes](05-cascade.md#notes).
- <a id="wake"></a>**Wake**: starting a turn in an agent that is not working. See [Starting a turn](13-architecture/harness-adapter.md#starting-a-turn).

## Ending a thread

- <a id="arrive"></a>**Arrive**: finished work reaches its [base](#base): it [folds](#fold) or [lands](#land). See [Arriving](07-publishing.md).
- <a id="fold"></a>**Fold**: a child's revisions become part of its parent thread. See [Folding into a parent](07-publishing.md#folding-into-a-parent).
- <a id="land"></a>**Land**: a thread's work becomes part of [trunk](#ext-trunk). See [Landing on trunk](07-publishing.md#landing-on-trunk).
- <a id="landing-detection"></a>**Landing detection**: how kiki notices that trunk holds a thread's work, even after a [squash](#ext-squash). See [Noticing a landing](07-publishing.md#noticing-a-landing).
- <a id="proposed"></a>**Proposed**: a thread whose [gates](#gate) are running on one exact tip. See [Proposed work](07-publishing.md#proposed-work).
- <a id="gate"></a>**Gate**: something that must pass before work arrives: a [check](#check) or an [approval](#approval).
- <a id="check"></a>**Check**: a command that passes or fails on proposed work, such as your tests. See [Checks](07-publishing.md#checks).
- <a id="approval"></a>**Approval**: a yes to proposed work: `none`, `human`, or `pr`. See [Approval](07-publishing.md#approval).
- <a id="cleanup"></a>**Cleanup**: ending a thread's terminals and moving its folder to the [trash](#trash). See [Cleanup and trash](03-threads.md#cleanup-and-trash).
- <a id="trash"></a>**Trash**: where cleaned-up workspace folders wait, 7 days by default, before they are deleted. See [Cleanup and trash](03-threads.md#cleanup-and-trash).

## Authority

- <a id="owner"></a>**Owner**: the person using kiki. A command counts as the owner's when it does not come from inside an agent. See [Who is calling](04-authority.md#who-is-calling).
- <a id="autonomous"></a>**Autonomous**: the default mode. The agent may also manage the threads it started, with nobody asked. See [Modes](04-authority.md#modes).
- <a id="guarded"></a>**Guarded**: the mode in which an agent may act only on its own thread. See [Modes](04-authority.md#modes).
- <a id="permission-setting"></a>**Permission setting**: how the [harness](#harness) treats risky tools: `ask`, `reviewed`, or `unchecked`. See [Permission settings](04-authority.md#permission-settings).
- <a id="agent-cap"></a>**Agent cap**: the most agents that may be live in one repo, five by default. See [The agent cap](04-authority.md#the-agent-cap).

## The program

- <a id="kk"></a>**`kk`**: kiki's one program. It runs commands, the [TUI](#kk-tui), [hooks](#hook-entry), and the [watcher](#watcher). See [Commands](09-commands.md).
- <a id="catch-up"></a>**Catch-up**: the step every command starts with. It compares the outside world with what kiki last saw, and finishes interrupted work. Running it twice does no harm. See [Catch-up](13-architecture/op-log-watcher.md#what-catch-up-does).
- <a id="watcher"></a>**Watcher**: `kk watch`, a small background loop that only [catches up](#catch-up) and sends notifications. See [The watcher](13-architecture/op-log-watcher.md#the-watcher).
- <a id="operations-journal"></a>**Operations journal**: the saved list of steps for each action, so an interrupted one can be finished or undone. See [Finishing interrupted work](13-architecture/op-log-watcher.md#finishing-interrupted-work).
- <a id="thread-lock"></a>**Thread lock**: a file [lock](#ext-lock) that lets one process change a thread at a time. See [Locks](13-architecture/op-log-watcher.md#locks).
- <a id="repo-lock"></a>**Repo lock**: a file [lock](#ext-lock) held for a short set of jj commands in one repo. See [Locks](13-architecture/op-log-watcher.md#locks).
- <a id="hook-entry"></a>**Hook entry**: the hidden `kk hook` command that a harness runs at its [hooks](#ext-hook). See [Hooks never block](13-architecture/harness-adapter.md#hooks-never-block).
- <a id="kk-launch"></a>**`kk launch`**: the hidden command that starts one agent in a thread's terminal, once. See [Launching an agent once](13-architecture/terminal-runtime.md#launching-an-agent-once).
- <a id="session-row"></a>**Session**: one run of a harness for a thread, saved with its [process id](#ext-process) and start time. See [State schema](13-architecture/schema.md#tables).
- <a id="event-list"></a>**Event list**: the one saved record of what happened and who did it. See [The record of what happened](04-authority.md#the-record-of-what-happened).

## Harnesses and terminals

- <a id="harness"></a>**Harness**: the program that runs a [coding agent](#ext-agent). V1 hosts [Claude Code](#claude-code) and [Codex](#codex). See [Harness adapter](13-architecture/harness-adapter.md).
- <a id="adapter-kiki"></a>**Harness adapter**: the part of kiki that knows one harness. See [What an adapter does](13-architecture/harness-adapter.md#what-an-adapter-does).
- <a id="claude-code"></a>**Claude Code**: Anthropic's [harness](#harness). See [Claude Code](13-architecture/harness-adapter.md#claude-code).
- <a id="codex"></a>**Codex**: OpenAI's [harness](#harness). See [Codex](13-architecture/harness-adapter.md#codex).
- <a id="account"></a>**Account**: one login to a [harness](#harness)'s service, such as one Claude subscription. A thread runs under one account at a time. It is not a profile, which is a list of machines. See [Accounts](13-architecture/harness-adapter.md#accounts).
- <a id="account-folder"></a>**Account folder**: the settings folder that holds one [account](#account)'s login. Kiki points the harness at it and never opens the login. See [The account folder](13-architecture/harness-adapter.md#the-account-folder).
- <a id="handoff"></a>**Handoff**: moving a thread to another [account](#account) by restarting its harness there, with the same conversation. A [usage limit](#ext-usage-limit) can start one. See [At a usage limit](13-architecture/harness-adapter.md#at-a-usage-limit).
- <a id="hook-trust"></a>**Hook trust**: your one-time yes, given in [Codex](#codex)'s `/hooks`, that lets Codex run kiki's hooks under one [account](#account). See [Hook trust](13-architecture/harness-adapter.md#hook-trust).
- <a id="rex"></a>**Rex**: the [terminal multiplexer](#ext-terminal-multiplexer) that hosts every thread's terminals. See [Terminal runtime](13-architecture/terminal-runtime.md).
- <a id="rex-app"></a>**Rex.app**: Rex's Mac app. It draws the terminals in v1. See [Showing a thread](13-architecture/terminal-runtime.md#showing-a-thread).
- <a id="dedicated-rex-server"></a>**Dedicated Rex server**: a Rex server that kiki starts for its own threads, apart from your own. See [The dedicated server](13-architecture/terminal-runtime.md#the-dedicated-server).
- <a id="rex-session"></a>**Rex session**: Rex's container for windows and terminals. Each thread has one. See [One session per thread](13-architecture/terminal-runtime.md#one-session-per-thread).
- <a id="terminal-group"></a>**Terminal group**: all of one thread's terminals, held in one [Rex session](#rex-session).
- <a id="agent-terminal"></a>**Agent terminal**: the terminal in which a thread's agent runs.

## Interface

- <a id="kk-tui"></a>**TUI**: kiki's own text screen: the thread tree, the attention list, and approvals. It draws no terminals. See [Interface specification](10-interface/spec.md).
- <a id="thread-tree"></a>**Thread tree**: the list of threads, each child under its parent. See [Thread tree](10-interface/spec.md#thread-tree).
- <a id="thread-selector"></a>**Thread selector**: a word that names several threads at once, such as `cart::` for `cart` and every thread below it, `children`, or a state word. See [Naming several threads](09-commands.md#naming-several-threads).
- <a id="attention-list"></a>**Attention list**: the threads that need you now. See [Attention list](10-interface/spec.md#attention-list).
- <a id="attention-event"></a>**Attention event**: something you may need to know about, such as a blocked agent. See [Attention events](12-observability.md#attention-events).

## Scope

- <a id="v1"></a>**V1**: the first version. [Orientation](01-orientation.md#what-v1-must-do) holds the only list of what it does.
- <a id="after-v1"></a>**After v1**: planned for later. See [After v1](01-orientation.md#after-v1).
- <a id="probe"></a>**Probe**: a small experiment that tests a claim before kiki relies on it. See [The probe](15-build-sequencing.md#the-probe).
- <a id="observation"></a>**Observation**: one test in the probe, with a pass mark set in advance. See [Observations](15-build-sequencing.md#observations).

## Testing terms

- <a id="fixture"></a>**Fixture**: a prepared test setup: files, programs, or data in a known state before a test runs. See [Testing](14-testing.md).
- <a id="fake"></a>**Fake**: a stand-in for a real part that the test fully controls. See [Fakes](14-testing.md#fakes).
- <a id="scripted-harness"></a>**Scripted harness**: a fake harness: a small program that follows a fixed list of steps and runs the real hooks. See [Fakes](14-testing.md#fakes).
- <a id="live-test"></a>**Live test**: a test against a real outside program, such as Claude Code or Rex. See [Live tests](14-testing.md#live-tests).

## Outside terms

These terms come from the wider industry, not from kiki. Each entry gives a short plain definition and a link to an outside reference.

### Version control

- <a id="ext-jj"></a>**jj (Jujutsu)**: the [version-control](#ext-version-control) tool that kiki drives. Like [Git](#ext-git), it records the history of a project's files. It can share a repository with Git. [jj documentation](https://docs.jj-vcs.dev/latest/)
- <a id="ext-git"></a>**Git**: the most widely used [version-control](#ext-version-control) tool. [jj](#ext-jj) can store its history in a Git repository and exchange work with [Git remotes](#ext-remote). [Git](https://git-scm.com/)
- <a id="ext-commit"></a>**Commit**: one saved snapshot of the project's files, with a message and a pointer to the commit or commits before it. Each commit has a commit id that changes whenever the commit is rewritten. [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-change"></a>**Change**: in [jj](#ext-jj), one piece of work as it evolves over time. A change keeps the same change id while its commit is rewritten, so a change id is a stable name for "this piece of work". [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-revision"></a>**Revision**: [jj](#ext-jj)'s word for a commit. This book uses "revision" and "commit" for the same thing. [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-working-copy"></a>**Working copy**: the actual files on disk that you edit, as opposed to the history stored in the repository. [jj working copy](https://docs.jj-vcs.dev/latest/working-copy/)
- <a id="ext-working-copy-commit"></a>**Working-copy commit (`@`)**: the commit that [jj](#ext-jj) keeps in step with the files on disk. jj writes it as `@`. It is the "page you are on right now". [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-snapshot"></a>**Snapshot**: the act of [jj](#ext-jj) reading the files on disk and recording their current content into the [working-copy commit](#ext-working-copy-commit). Most jj commands snapshot first, even ones that look read-only. [jj working copy](https://docs.jj-vcs.dev/latest/working-copy/)
- <a id="ext-workspace"></a>**Workspace (jj)**: one [working copy](#ext-working-copy) attached to a repository. A repository can have several workspaces. Each has its own directory of files and its own [`@`](#ext-working-copy-commit), and all of them share one history. [jj working copy](https://docs.jj-vcs.dev/latest/working-copy/)
- <a id="ext-stale-workspace"></a>**Stale workspace**: a [workspace](#workspace) whose files on disk are behind, because its [working-copy commit](#ext-working-copy-commit) was changed from another workspace. `jj workspace update-stale` brings the files up to date. [jj working copy](https://docs.jj-vcs.dev/latest/working-copy/)
- <a id="ext-bookmark"></a>**Bookmark (jj's meaning)**: a named pointer to a commit, like a [Git](#ext-git) branch. It does not move forward on its own when you add new [commits](#ext-commit). For kiki's use of it, see [Bookmark](#bookmark). [jj bookmarks](https://docs.jj-vcs.dev/latest/bookmarks/)
- <a id="ext-operation"></a>**Operation**: one recorded action that changed a [jj](#ext-jj) repository, such as a commit, a [rebase](#ext-rebase), or a [bookmark](#bookmark) move. Each has an operation id. [jj operation log](https://docs.jj-vcs.dev/latest/operation-log/)
- <a id="ext-operation-log"></a>**Operation log (op log)**: [jj](#ext-jj)'s record of every operation on a repository. It lets jj undo actions and show the repository as it was at an earlier operation. [jj operation log](https://docs.jj-vcs.dev/latest/operation-log/)
- <a id="ext-rebase"></a>**Rebase**: moving a commit, or a chain of [commits](#ext-commit), so that it builds on a different parent commit. The content of the work stays; its starting point changes. [jj command reference](https://docs.jj-vcs.dev/latest/cli-reference/)
- <a id="ext-revset"></a>**Revset**: a short expression in [jj](#ext-jj)'s query language that selects a set of revisions, such as "all ancestors of this commit". [jj revsets](https://docs.jj-vcs.dev/latest/revsets/)
- <a id="ext-conflict"></a>**Conflict**: what happens when two versions of the same content cannot be combined automatically. [jj](#ext-jj) records the conflict inside the commit and lets work continue until someone resolves it. [jj conflicts](https://docs.jj-vcs.dev/latest/conflicts/)
- <a id="ext-colocated-repository"></a>**Colocated repository**: a checkout where [jj](#ext-jj) and [Git](#ext-git) share one directory: `.jj/` and `.git/` sit side by side, and both tools see the same history. [jj and Git](https://docs.jj-vcs.dev/latest/git-compatibility/)
- <a id="ext-gh"></a>**GitHub CLI (`gh`)**: GitHub's command-line program for working with [pull requests](#ext-pull-request) and other GitHub features. [GitHub CLI](https://cli.github.com/)
- <a id="ext-pull-request"></a>**Pull request (PR)**: a request on GitHub to merge one branch into another, with a place for review and discussion. [GitHub pull requests](https://docs.github.com/en/pull-requests)
- <a id="ext-ci"></a>**Continuous integration (CI)**: a service that automatically builds and tests each proposed change. [Continuous integration](https://en.wikipedia.org/wiki/Continuous_integration)
- <a id="ext-version-control"></a>**Version control**: a system that records every change to a set of files, so you can look back, undo, and combine the work of many people. [Version control](https://en.wikipedia.org/wiki/Version_control)
- <a id="ext-repository"></a>**Repository (repo)**: a project folder together with its full recorded history. [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-ancestor"></a>**Ancestor and descendant**: two directions in a chain of [commits](#ext-commit). A commit's ancestors are the earlier commits it was built on. Its descendants are the later commits built on it. [Reachability](https://en.wikipedia.org/wiki/Reachability)
- <a id="ext-head"></a>**Head**: a newest commit: one that nothing else is built on yet. [jj](#ext-jj) uses the same word for its newest [operations](#ext-operation). [jj glossary](https://docs.jj-vcs.dev/latest/glossary/)
- <a id="ext-trunk"></a>**Trunk**: the main line of a project, usually a branch named `main`. Other work starts from it and merges back into it. [Branching](<https://en.wikipedia.org/wiki/Branching_(version_control)>)
- <a id="ext-merge"></a>**Merge**: combining two lines of work into one. A merge commit is a commit that has two or more parents. [Merge](<https://en.wikipedia.org/wiki/Merge_(version_control)>)
- <a id="ext-squash"></a>**Squash**: folding one [commit](#ext-commit)'s changes into another commit, so the two become one. [jj command reference](https://docs.jj-vcs.dev/latest/cli-reference/)
- <a id="ext-remote"></a>**Remote**: a copy of the repository kept somewhere else, often on GitHub. To fetch is to download its new work. To push is to upload yours. `origin` is the usual name for the main remote. [Working with remotes](https://git-scm.com/book/en/v2/Git-Basics-Working-with-Remotes)
- <a id="ext-git-worktree"></a>**Git worktree**: [Git](#ext-git)'s version of a [jj](#ext-jj) [workspace](#workspace): an extra folder of working files that shares one repository. [git-worktree](https://git-scm.com/docs/git-worktree)
- <a id="ext-topology"></a>**Topology**: the shape of a graph: which items connect to which. In this book it usually means the shape of the commit history. [Graph](<https://en.wikipedia.org/wiki/Graph_(discrete_mathematics)>)
- <a id="ext-topological-order"></a>**Topological order**: a way to list linked items so that each one comes after everything it depends on. [Topological sorting](https://en.wikipedia.org/wiki/Topological_sorting)
- <a id="ext-jj-template"></a>**Template (jj)**: a short expression that tells [jj](#ext-jj) what to print for each item, such as a [commit id](#ext-commit) and its description. [jj templates](https://docs.jj-vcs.dev/latest/templates/)
- <a id="ext-force-push"></a>**Force-push**: a push that overwrites a branch on the [remote](#ext-remote) instead of only adding to it. [git push](https://git-scm.com/docs/git-push)

### Terminals

- <a id="ext-terminal-multiplexer"></a>**Terminal multiplexer**: a program that runs many terminal sessions inside one window and keeps them running when you disconnect. [tmux](#ext-tmux) is a well-known example. [Terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer)
- <a id="ext-rex"></a>**Rex**: a [terminal multiplexer](#ext-terminal-multiplexer) made by Superlogical. It is the one kiki uses. It is free, closed source, and still in preview. For kiki's use of it, see [Rex](#rex). [Rex](https://www.superlogical.com/rex/docs/installation)
- <a id="ext-pane"></a>**Pane**: one rectangular terminal inside a multiplexer window. Several panes can share the screen side by side. [Rex](#rex) calls the terminal behind a pane a block. [Terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer)
- <a id="ext-tab"></a>**Tab**: one screenful of [panes](#ext-pane) inside a multiplexer. You switch between tabs the way you do in a web browser. [Rex](#rex) calls a tab a window. [Terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer)
- <a id="ext-pty"></a>**PTY (pseudoterminal)**: the operating-system object that connects a program to a terminal window. The program reads and writes the PTY as if a person were typing at a real terminal. [Pseudoterminal](https://en.wikipedia.org/wiki/Pseudoterminal)
- <a id="ext-tui"></a>**TUI (text-based user interface)**: an interactive screen drawn with text characters inside a terminal. [Text-based user interface](https://en.wikipedia.org/wiki/Text-based_user_interface)
- <a id="ext-terminal"></a>**Terminal**: a text window where you type commands and see what programs print. The program that draws it on a modern screen is a terminal emulator. [Terminal emulator](https://en.wikipedia.org/wiki/Terminal_emulator)
- <a id="ext-shell"></a>**Shell**: the program in a terminal that reads the commands you type and runs them. Examples are bash, zsh, and fish. [Shell](<https://en.wikipedia.org/wiki/Shell_(computing)>)
- <a id="ext-tmux"></a>**tmux**: a widely used [terminal multiplexer](#ext-terminal-multiplexer). kiki does not use it; this book mentions it for comparison. [tmux](https://github.com/tmux/tmux/wiki)
- <a id="ext-herdr"></a>**Herdr**: the [terminal multiplexer](#ext-terminal-multiplexer) that kiki planned to use before it chose [Rex](#rex). Older records still name it. [Herdr](https://github.com/herdrdev/herdr)
- <a id="ext-scrollback"></a>**Scrollback**: the older output that has scrolled off the top of a terminal, kept so you can scroll back to it. [Terminal emulator](https://en.wikipedia.org/wiki/Terminal_emulator)
- <a id="ext-escape-code"></a>**Escape code (ANSI escape sequence)**: a run of special characters that tells a terminal to do something, such as change color or move the cursor, instead of printing text. [ANSI escape code](https://en.wikipedia.org/wiki/ANSI_escape_code)
- <a id="ext-keybinding"></a>**Keybinding and chord**: a keybinding links a key press to an action. A chord is a keybinding that uses several keys, pressed together or one after another. [Keyboard shortcut](https://en.wikipedia.org/wiki/Keyboard_shortcut)
- <a id="ext-glyph"></a>**Glyph**: one drawn symbol, such as a letter, a dot, or an icon. [Glyph](https://en.wikipedia.org/wiki/Glyph)
- <a id="ext-modal"></a>**Modal**: a box on the screen that takes over input until you deal with it. [Modal window](https://en.wikipedia.org/wiki/Modal_window)

### Operating system

- <a id="ext-daemon"></a>**Daemon**: a program that runs in the background, without a window, and waits to do work for other programs. It is like a waiter who stands by until someone asks for something. [Daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>)
- <a id="ext-process"></a>**Process**: one running instance of a program. The operating system gives each process a number called a process id (pid). [Process identifier](https://en.wikipedia.org/wiki/Process_identifier)
- <a id="ext-process-group"></a><a id="ext-session"></a>**Process group and session**: two ways the operating system bundles related [processes](#ext-process). A process group is a set of processes that can be signalled together, such as one [shell](#ext-shell) command and its helpers. A session is a set of process groups, usually everything started from one terminal. This OS session is unrelated to a [Rex](#rex) session or a [harness](#harness) session. [Process group](https://en.wikipedia.org/wiki/Process_group)
- <a id="ext-signal"></a>**Signal**: a short message the operating system delivers to a [process](#ext-process), for example to stop it, continue it, or kill it. [Signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>)
- <a id="ext-file-descriptor"></a>**File descriptor**: a number a [process](#ext-process) uses to refer to a file, [socket](#ext-unix-socket), or terminal it has open. [File descriptor](https://en.wikipedia.org/wiki/File_descriptor)
- <a id="ext-environment-variable"></a>**Environment variable**: a named value handed to a program when it starts, such as `HOME` or `PATH`. [Environment variable](https://en.wikipedia.org/wiki/Environment_variable)
- <a id="ext-unix-socket"></a>**Unix socket**: a special file that two programs on the same machine use to talk to each other. Its full name is Unix domain socket. [Unix domain socket](https://en.wikipedia.org/wiki/Unix_domain_socket)
- <a id="ext-os"></a>**Operating system (OS)**: the software that runs the computer itself and shares its hardware among programs. Examples are macOS and Linux. [Operating system](https://en.wikipedia.org/wiki/Operating_system)
- <a id="ext-child-process"></a><a id="ext-process-descendant"></a>**Parent and child process**: a process that starts another is its parent; the new one is its child. A process tree is a process with all its children, their children, and so on. It works like a family tree. A process's descendants are all the processes below it in that tree. [Child process](https://en.wikipedia.org/wiki/Child_process)
- <a id="ext-fork"></a>**Fork, exec, and spawn**: how Unix programs start other programs. To fork is to make a copy of the current process. To exec is to replace the program a [process](#ext-process) is running with another. To spawn is to start a new [child process](#ext-child-process). [Fork–exec](https://en.wikipedia.org/wiki/Fork–exec)
- <a id="ext-zombie"></a>**Zombie process**: a [process](#ext-process) that has ended but is still listed because its parent has not yet collected its result. [Zombie process](https://en.wikipedia.org/wiki/Zombie_process)
- <a id="ext-exit-code"></a>**Exit code**: the number a program hands back when it ends. Zero means success; any other number means some kind of failure. [Exit status](https://en.wikipedia.org/wiki/Exit_status)
- <a id="ext-standard-streams"></a>**Standard streams (stdin, stdout, stderr)**: the three channels every program starts with: one for input, one for normal output, and one for error messages. [Standard streams](https://en.wikipedia.org/wiki/Standard_streams)
- <a id="ext-argv"></a>**Argv (command-line arguments)**: the list of words that make up a command, such as `["jj", "log", "-n", "5"]`. Passing the list directly avoids mistakes a [shell](#ext-shell) could make when it splits one long string. [Arguments](https://en.wikipedia.org/wiki/Command-line_interface#Arguments)
- <a id="ext-working-directory"></a>**Working directory (cwd)**: the folder a [process](#ext-process) is "standing in". It is where relative file paths start. This is not the same as a [jj](#ext-jj) [working copy](#ext-working-copy). [Working directory](https://en.wikipedia.org/wiki/Working_directory)
- <a id="ext-file-permissions"></a>**File permissions**: the rules that say which users may read, change, or run a file. They are often written as a number: `0600` lets only the owner read and write the file, and `0700` lets only the owner use a folder. [File-system permissions](https://en.wikipedia.org/wiki/File-system_permissions)
- <a id="ext-uid"></a>**UID (user id)**: the number the operating system uses to identify a user account. [User identifier](https://en.wikipedia.org/wiki/User_identifier)
- <a id="ext-root"></a>**Root (superuser)**: the administrator account that may do almost anything on a Unix machine. In [jj](#ext-jj), "root" can also mean the first commit, so check the context. [Superuser](https://en.wikipedia.org/wiki/Superuser)
- <a id="ext-symlink"></a>**Symbolic link (symlink)**: a small file that points to another file or folder. It is like a road sign: opening it takes you to the real place. [Symbolic link](https://en.wikipedia.org/wiki/Symbolic_link)
- <a id="ext-launchd"></a>**launchd**: the macOS program that starts background services and keeps them running. [Launchd](https://en.wikipedia.org/wiki/Launchd)
- <a id="ext-systemd"></a>**systemd**: the program that does the same job on most Linux systems. [Systemd](https://en.wikipedia.org/wiki/Systemd)
- <a id="ext-xdg"></a>**XDG base directories**: a shared rule for where Linux programs keep their settings, data, and [cache](#ext-cache) files. [XDG Base Directory Specification](https://specifications.freedesktop.org/basedir-spec/latest/)
- <a id="ext-sandbox"></a>**Sandbox**: a closed-off place where a program can run with limited access, so it cannot harm the rest of the machine. [Sandbox](<https://en.wikipedia.org/wiki/Sandbox_(computer_security)>)
- <a id="ext-system-clock"></a>**Wall clock and monotonic clock**: two ways a computer tells time. The wall clock shows the date and time, and it can jump when someone resets it. A monotonic clock only moves forward, so it is safer for measuring how long something took. [System time](https://en.wikipedia.org/wiki/System_time)
- <a id="ext-peer-credentials"></a>**Peer credentials**: what the operating system reports about the process at the other end of a [Unix socket](#ext-unix-socket), such as its user and process id. Despite the name, they are not secrets. [unix(7)](https://man7.org/linux/man-pages/man7/unix.7.html)
- <a id="ext-service-manager"></a>**Service manager**: the part of the operating system that starts background programs and keeps them running: [launchd](#ext-launchd) on macOS, and usually [systemd](#ext-systemd) on Linux. A service definition (or unit) is the file that tells it what to run. [systemd](https://en.wikipedia.org/wiki/Systemd)
- <a id="ext-hangup"></a>**Hangup (`SIGHUP`)**: the [signal](#ext-signal) a process gets when its terminal closes. [SIGHUP](https://en.wikipedia.org/wiki/SIGHUP)
- <a id="ext-container"></a>**Container (software)**: a closed-off space where a program runs with its own view of the machine. A terminal container in this book is a different thing: a [Rex session](#rex-session). [Containerization](<https://en.wikipedia.org/wiki/Containerization_(computing)>)
- <a id="ext-gui"></a>**GUI (graphical user interface)**: a program you use through windows, buttons, and icons. [Graphical user interface](https://en.wikipedia.org/wiki/Graphical_user_interface)
- <a id="ext-apfs-clone"></a>**APFS clone**: a copy of a file or folder on Apple's file system (APFS) that shares the original's disk space until one side changes. Making one is fast, like a photocopy that only prints the pages you later edit. macOS makes one with `clonefile`. [Apple File System: Clones](https://en.wikipedia.org/wiki/Apple_File_System#Clones)
- <a id="ext-copy-on-write"></a>**Copy-on-write**: sharing one copy of data until somebody changes it, and only then making a private copy of the changed part. An [APFS clone](#ext-apfs-clone) works this way. [Copy-on-write](https://en.wikipedia.org/wiki/Copy-on-write)
- <a id="ext-exfat"></a>**exFAT**: a simple file system that many USB drives and memory cards use. It cannot make an [APFS clone](#ext-apfs-clone). [exFAT](https://en.wikipedia.org/wiki/ExFAT)

### Software building blocks

- <a id="ext-rpc"></a><a id="ext-grpc"></a>**RPC and gRPC**: a remote procedure call (RPC) is one program asking another program to run a named function and send back the result. gRPC is a widely used system for defining and making such calls. [Remote procedure call](https://en.wikipedia.org/wiki/Remote_procedure_call), [gRPC](https://grpc.io/)
- <a id="ext-sqlite"></a>**SQLite**: a small database that lives in a single file and needs no separate server. This book also writes it as "sqlite". [SQLite](https://www.sqlite.org/)
- <a id="ext-transaction"></a>**Transaction**: a group of database changes that either all happen or all do not happen. A crash cannot leave it half done. [Database transaction](https://en.wikipedia.org/wiki/Database_transaction)
- <a id="ext-hash"></a><a id="ext-fingerprint"></a>**Hash, fingerprint, digest**: a short, fixed-size value computed from some data. If the data changes at all, the value changes too, so comparing two hashes shows whether two things are identical. [Cryptographic hash function](https://en.wikipedia.org/wiki/Cryptographic_hash_function)
- <a id="ext-nonce"></a>**Nonce**: a random value with a strictly limited use, usually a single use, so that an old message cannot be replayed. It is like a numbered ticket that is torn up after one use. [Cryptographic nonce](https://en.wikipedia.org/wiki/Cryptographic_nonce)
- <a id="ext-idempotent"></a>**Idempotent**: safe to repeat. Doing an idempotent step twice has the same effect as doing it once. It is like pressing an elevator button twice. [Idempotence](https://en.wikipedia.org/wiki/Idempotence)
- <a id="ext-dag"></a>**DAG (directed acyclic graph)**: a set of items joined by one-way arrows that never loop back. An item can have several parents, so a DAG can branch and merge, unlike a straight line. [Directed acyclic graph](https://en.wikipedia.org/wiki/Directed_acyclic_graph)
- <a id="ext-race-condition"></a>**Race condition**: a bug where the result depends on which of two things happens first, and the order is not controlled. Two people saving over the same essay is a race: the last save wins. [Race condition](https://en.wikipedia.org/wiki/Race_condition)
- <a id="ext-client-server"></a>**Client and server**: two roles. A server waits for requests and answers them. A client sends the requests. In this book the server is often [Rex](#rex). [Client–server model](https://en.wikipedia.org/wiki/Client–server_model)
- <a id="ext-cli"></a>**CLI (command-line interface)**: a program you use by typing commands. [Command-line interface](https://en.wikipedia.org/wiki/Command-line_interface)
- <a id="ext-api"></a>**API (application programming interface)**: the set of requests one program lets other programs make of it. [API](https://developer.mozilla.org/en-US/docs/Glossary/API)
- <a id="ext-protobuf"></a>**Protocol Buffers (protobuf)**: a compact format for messages between programs. [gRPC](#ext-grpc) uses it. [Protocol Buffers overview](https://protobuf.dev/overview/)
- <a id="ext-json"></a>**JSON**: a plain-text format for data, made of names and values, such as `{"name": "auth"}`. [JSON](https://en.wikipedia.org/wiki/JSON)
- <a id="ext-jsonl"></a>**JSONL (JSON Lines)**: a text file or stream with one [JSON](#ext-json) value on each line. [JSON Lines](https://jsonlines.org/)
- <a id="ext-toml"></a>**TOML**: a plain-text format for settings files, made of lines such as `name = "value"`. [TOML](https://toml.io/en/)
- <a id="ext-uuid"></a>**UUID**: a 128-bit id, so large that two made at random are almost certain to differ. [Universally unique identifier](https://en.wikipedia.org/wiki/Universally_unique_identifier)
- <a id="ext-serialize"></a>**Serialize**: this word has two meanings. To serialize data is to turn it into bytes that can be saved or sent. To serialize actions is to make them run one at a time. [Serialization](https://en.wikipedia.org/wiki/Serialization)
- <a id="ext-schema"></a>**Schema**: the agreed shape of some data: for a database, its tables, their columns, and the rules between them. [Database schema](https://en.wikipedia.org/wiki/Database_schema)
- <a id="ext-migration"></a>**Migration**: a scripted change that moves a database from one [schema](#ext-schema) to the next. [Schema migration](https://en.wikipedia.org/wiki/Schema_migration)
- <a id="ext-primary-key"></a>**Primary key and foreign key**: a primary key is the column, or set of columns, that names one row of a table. A foreign key is a column that holds another table's key, so it links the two rows. [Foreign key](https://en.wikipedia.org/wiki/Foreign_key)
- <a id="ext-database-index"></a>**Index (database)**: a lookup list that the database keeps so it can find rows quickly. An index can also enforce a rule, such as "no two rows may share this value". [Database index](https://en.wikipedia.org/wiki/Database_index)
- <a id="ext-tuple"></a>**Tuple**: a fixed, ordered group of values, such as `(repo, thread, number)`. [Tuple](https://en.wikipedia.org/wiki/Tuple)
- <a id="ext-atomic"></a>**Atomic**: all or nothing. No one can see an atomic change half done, and a crash cannot leave it half done. It is like a light switch: on or off, never in between. For a database, see [transaction](#ext-transaction). [Atomicity](<https://en.wikipedia.org/wiki/Atomicity_(database_systems)>)
- <a id="ext-durable"></a>**Durable**: saved so that it survives a crash or a restart. [Durability](<https://en.wikipedia.org/wiki/Durability_(database_systems)>)
- <a id="ext-write-ahead"></a>**Write-ahead**: writing down what you are about to do before you do it, so that a crash leaves a record to recover from. It is like writing down a chess move before you make it. [Write-ahead logging](https://en.wikipedia.org/wiki/Write-ahead_logging)
- <a id="ext-two-phase"></a>**Two-phase**: done in two steps: first everything is prepared and checked, and only then is it made final. It is like a wedding: both people say "I do" before anyone is married. [Two-phase commit protocol](https://en.wikipedia.org/wiki/Two-phase_commit_protocol)
- <a id="ext-rollback"></a>**Rollback**: undoing an unfinished change so the data returns to its earlier state. [Atomicity](<https://en.wikipedia.org/wiki/Atomicity_(database_systems)>)
- <a id="ext-lock"></a>**Lock (mutex)**: a guard that lets only one holder at a time use something, so two pieces of work cannot interfere. It is like the key to a one-person restroom: whoever holds it goes in, and everyone else waits. [Lock](<https://en.wikipedia.org/wiki/Lock_(computer_science)>)
- <a id="ext-cas"></a>**Compare-and-swap (CAS)**: changing a value only if it still holds what you last saw. If someone else changed it first, your change fails instead of wiping out theirs. It is like saying "sell me this at the price I saw"; if the price has changed, no sale. [Compare-and-swap](https://en.wikipedia.org/wiki/Compare-and-swap)
- <a id="ext-toctou"></a>**Check-then-use gap (TOCTOU)**: the risk that something changes between the moment you check it and the moment you use it. [Time-of-check to time-of-use](https://en.wikipedia.org/wiki/Time-of-check_to_time-of-use)
- <a id="ext-lease"></a>**Lease**: permission to hold something for a limited time. When the time runs out, the hold ends unless it is renewed. It is like a library loan. [Lease](<https://en.wikipedia.org/wiki/Lease_(computer_science)>)
- <a id="ext-timeout"></a>**Timeout**: a limit on how long a program waits before it gives up. [Timeout](<https://en.wikipedia.org/wiki/Timeout_(computing)>)
- <a id="ext-retry"></a>**Retry and backoff**: a retry is another attempt after a failure. Backoff means waiting longer before each new attempt. [Exponential backoff](https://en.wikipedia.org/wiki/Exponential_backoff)
- <a id="ext-polling"></a>**Polling**: asking again and again whether something has changed, instead of waiting to be told. It is like asking "are we there yet?" every minute. [Polling](<https://en.wikipedia.org/wiki/Polling_(computer_science)>)
- <a id="ext-cache"></a>**Cache**: a saved copy kept close by so that it need not be fetched or worked out again. A cache can go out of date. It is like milk in the fridge: quicker than the store, but it can go bad. [Cache](<https://en.wikipedia.org/wiki/Cache_(computing)>)
- <a id="ext-event-stream"></a>**Event and stream**: an event is a record that something happened. A stream is a series of items, such as events, that arrive over time. [Stream](<https://en.wikipedia.org/wiki/Stream_(computing)>)
- <a id="ext-cursor"></a>**Cursor (in a list or stream)**: a [bookmark](#bookmark) for your place in a long list, so you can ask for what comes after it. [Cursor](<https://en.wikipedia.org/wiki/Cursor_(databases)>)
- <a id="ext-state-machine"></a>**State machine**: a way to describe something that is always in exactly one named state, with fixed rules for moving between states. A traffic light is one: it is red, yellow, or green, and it changes in a fixed order. [Finite-state machine](https://en.wikipedia.org/wiki/Finite-state_machine)
- <a id="ext-invariant"></a>**Invariant**: a rule that must be true at all times, whatever else happens. [Invariant](<https://en.wikipedia.org/wiki/Invariant_(mathematics)>)
- <a id="ext-stateless"></a>**Stateless**: keeping no memory between one request and the next. It is like a vending machine: it does not remember you. [Stateless protocol](https://en.wikipedia.org/wiki/Stateless_protocol)
- <a id="ext-side-effect"></a>**Side effect**: any lasting change an action makes beyond giving back an answer, such as writing a file. [Side effect](<https://en.wikipedia.org/wiki/Side_effect_(computer_science)>)
- <a id="ext-deterministic"></a>**Deterministic**: always giving the same result from the same input. [Deterministic algorithm](https://en.wikipedia.org/wiki/Deterministic_algorithm)
- <a id="ext-latency"></a>**Latency**: the delay between asking for something and getting it. [Latency](<https://en.wikipedia.org/wiki/Latency_(engineering)>)
- <a id="ext-adapter"></a>**Adapter**: a piece of code that lets one program work with another by translating between them. [Adapter pattern](https://en.wikipedia.org/wiki/Adapter_pattern)
- <a id="ext-sidecar"></a>**Sidecar**: a small helper program that runs next to a main program. [Sidecar pattern](https://learn.microsoft.com/en-us/azure/architecture/patterns/sidecar)
- <a id="ext-rust"></a>**Rust**: the programming language planned for kiki. A crate is one Rust package. A trait is a Rust interface: a list of functions that a type promises to provide. A struct groups named values, and an enum is a value that is one of a fixed set of choices. [Rust](https://www.rust-lang.org/), [crates](https://doc.rust-lang.org/book/ch07-01-packages-and-crates.html), [traits](https://doc.rust-lang.org/book/ch10-02-traits.html)
- <a id="ext-tokio"></a>**tokio**: a [Rust](#ext-rust) library for programs that do many things at once, such as serving several clients. [Tokio](https://tokio.rs/)
- <a id="ext-tonic"></a>**tonic**: a [Rust](#ext-rust) library for [gRPC](#ext-grpc). [tonic](https://github.com/hyperium/tonic)
- <a id="ext-ratatui"></a>**ratatui**: a [Rust](#ext-rust) library for drawing a [TUI](#ext-tui). [Ratatui](https://ratatui.rs/)
- <a id="ext-mise"></a>**mise**: the tool this repository uses to install exact tool versions and run project tasks. [mise](https://mise.jdx.dev/)
- <a id="ext-bun"></a>**Bun**: a program that runs JavaScript and TypeScript. This repository's documentation tools use it. [Bun](https://bun.com/)
- <a id="ext-vitepress"></a>**VitePress**: the tool that turns these Markdown files into a website. [VitePress](https://vitepress.dev/)
- <a id="ext-append-only"></a>**Append-only**: new items can be added, but existing ones are never changed. It is like a diary written in ink. [Append-only](https://en.wikipedia.org/wiki/Append-only)
- <a id="ext-immutable"></a>**Immutable**: never changed after it is made. [Immutable object](https://en.wikipedia.org/wiki/Immutable_object)
- <a id="ext-canonical"></a>**Canonical**: written in one agreed standard form, so that two copies can be compared. The canonical text on a subject is the one that counts. [Canonical form](https://en.wikipedia.org/wiki/Canonical_form)
- <a id="ext-tombstone"></a>**Tombstone**: a mark left behind to show that something was deleted. [Tombstone](<https://en.wikipedia.org/wiki/Tombstone_(data_store)>)
- <a id="ext-webhook"></a>**Webhook**: a web address that one program calls to tell another that something happened. [Webhook](https://en.wikipedia.org/wiki/Webhook)

### Networks and security

- <a id="ext-ssh"></a>**SSH (Secure Shell)**: an encrypted way to log in to another computer and run commands there. [Secure Shell](https://en.wikipedia.org/wiki/Secure_Shell)
- <a id="ext-tailscale"></a>**Tailscale**: a service that joins your own machines into one private network. [What is Tailscale?](https://tailscale.com/kb/1151/what-is-tailscale)
- <a id="ext-websocket"></a>**WebSocket**: a connection that stays open so both ends can send messages at any time. [WebSocket](https://en.wikipedia.org/wiki/WebSocket)
- <a id="ext-relay"></a>**Relay**: a program in the middle that passes messages between two others. [Proxy server](https://en.wikipedia.org/wiki/Proxy_server)
- <a id="ext-loopback"></a>**Loopback (localhost)**: a network address that always means "this same computer". It is like mailing a letter to yourself. [Localhost](https://en.wikipedia.org/wiki/Localhost)
- <a id="ext-credential"></a>**Credential and token**: a credential is a secret that proves who is asking, such as a password. A token is a credential made by a program, usually a long random string. [Access token](https://en.wikipedia.org/wiki/Access_token)
- <a id="ext-refresh-token"></a>**Refresh token**: a long-lived [credential](#ext-credential) that a program trades for a fresh short-lived one. Some services replace it at each trade, so an older copy stops working. [Refresh tokens](https://oauth.net/2/refresh-tokens/)
- <a id="ext-api-key"></a>**API key**: a secret string that a program sends with each request, so that the service knows whom to bill. [API key](https://en.wikipedia.org/wiki/API_key)
- <a id="ext-keychain"></a>**Keychain (macOS)**: the Mac's locked store for passwords and other secrets. It unlocks when you log in at the screen, and a program then reads its own items. [What is Keychain Access?](https://support.apple.com/guide/keychain-access/what-is-keychain-access-kyca1083/mac)
- <a id="ext-principal"></a>**Principal**: the person or program that a request comes from, once its identity is checked. [Principal](<https://en.wikipedia.org/wiki/Principal_(computer_security)>)
- <a id="ext-capability"></a>**Capability (security)**: a permission to do one kind of thing. Whoever holds it may do that thing and nothing more. [Capability-based security](https://en.wikipedia.org/wiki/Capability-based_security)
- <a id="ext-least-privilege"></a>**Least privilege**: the rule that everyone gets only the permissions they need. [Principle of least privilege](https://en.wikipedia.org/wiki/Principle_of_least_privilege)
- <a id="ext-audit-log"></a>**Audit log**: a lasting record of who did what and when, so actions can be checked later. [Audit trail](https://en.wikipedia.org/wiki/Audit_trail)
- <a id="ext-replay-attack"></a>**Replay attack**: copying a real, approved message and sending it again to repeat its effect. It is like photocopying a signed check and cashing the copy. [Replay attack](https://en.wikipedia.org/wiki/Replay_attack)

### Testing

- <a id="ext-regression"></a>**Regression**: something that used to work and broke after a change. A regression test checks that it stays fixed. [Regression testing](https://en.wikipedia.org/wiki/Regression_testing)
- <a id="ext-end-to-end"></a>**End-to-end test**: a test of the whole system working together, the way a user would use it. It is like riding a bicycle instead of spinning one wheel. Kiki's fast ones may use [fakes](#fake) for outside programs, such as a [model](#ext-model). For kiki's rules, see [End-to-end first](14-testing.md#end-to-end-first). [System testing](https://en.wikipedia.org/wiki/System_testing)
- <a id="ext-integration-test"></a>**Integration test**: a test that checks that several parts work together. An [end-to-end test](#ext-end-to-end) is the widest kind. [Integration testing](https://en.wikipedia.org/wiki/Integration_testing)
- <a id="ext-unit-test"></a>**Unit test**: a test of one small piece of code by itself. Kiki keeps these for [really complicated logic](14-testing.md#when-a-unit-test-is-allowed). [Unit testing](https://en.wikipedia.org/wiki/Unit_testing)
- <a id="ext-smoke-test"></a>**Smoke test**: a short test that checks only whether the main thing works at all, like turning on a lamp to see that it lights. [Smoke testing](<https://en.wikipedia.org/wiki/Smoke_testing_(software)>)
- <a id="ext-test-double"></a>**Test double**: a stand-in for a real part during a test. [Fakes](#fake) and mocks are kinds of test double. [Test double](https://en.wikipedia.org/wiki/Test_double)

### Coding agents

- <a id="ext-harness"></a>**Harness (agent harness)**: the program that runs an AI [coding agent](#ext-agent): it talks to the [model](#ext-model), runs the tools the model asks for, and shows the conversation. [Claude Code](#ext-claude-code) and [Codex](#ext-codex) are harnesses. For kiki's use of the word, see [Harness](#harness). [Claude Code overview](https://docs.claude.com/en/docs/claude-code/overview)
- <a id="ext-claude-code"></a>**Claude Code**: Anthropic's coding-agent [harness](#harness). [Claude Code overview](https://docs.claude.com/en/docs/claude-code/overview)
- <a id="ext-codex"></a>**Codex**: OpenAI's coding-agent [harness](#harness), a command-line program. [Codex](https://github.com/openai/codex)
- <a id="ext-hook"></a>**Hook**: a point where a program stops and runs an outside command that you configured, then uses the command's answer. [Agent](#ext-agent) [harnesses](#harness) offer hooks around [tool calls](#ext-tool-call), for example "before any tool runs". [Claude Code hooks](https://docs.claude.com/en/docs/claude-code/hooks)
- <a id="ext-mcp"></a>**MCP (Model Context Protocol)**: a standard way for an AI [agent](#ext-agent) to connect to outside tools and data sources. [Model Context Protocol](https://modelcontextprotocol.io/)
- <a id="ext-agent"></a>**Coding agent**: an AI program that reads, writes, and runs code to finish a task you give it. [Claude Code overview](https://docs.claude.com/en/docs/claude-code/overview)
- <a id="ext-model"></a>**Model (language model)**: the AI itself: a large program trained on text that reads input and writes a reply. A [harness](#ext-harness) is the program around it. [Large language model](https://en.wikipedia.org/wiki/Large_language_model)
- <a id="ext-prompt"></a>**Prompt**: the text you give a model to act on. A terminal's input line is also called a prompt; check the context. [Prompt engineering](https://en.wikipedia.org/wiki/Prompt_engineering)
- <a id="ext-tool-call"></a>**Tool call**: a model's request for the [harness](#harness) to do something for it, such as read a file or run a command. [Tool use](https://docs.claude.com/en/docs/agents-and-tools/tool-use/overview)
- <a id="ext-subagent"></a>**Subagent**: a second [agent](#ext-agent) that a main agent starts to handle part of a job. [Subagents](https://docs.claude.com/en/docs/claude-code/sub-agents)
- <a id="ext-context-window"></a>**Context window and compaction**: the context window is the most text a model can consider at once. Compaction is shortening the earlier conversation so it fits. [Context windows](https://platform.claude.com/docs/en/build-with-claude/context-windows)
- <a id="ext-token"></a>**Token (language model)**: a small piece of text that a model reads or writes. Use and cost are counted in tokens. For the secret kind, see [credential and token](#ext-credential). [Tokens](https://platform.claude.com/docs/en/about-claude/glossary#tokens)
- <a id="ext-usage-limit"></a>**Usage limit**: the amount of work that a subscription allows in a period, such as five hours or one week. When it runs out, the [model](#ext-model) service refuses requests until the period ends. [Usage limits](https://code.claude.com/docs/en/errors#youve-hit-your-session-limit)
- <a id="ext-pi"></a>**Pi**: an open-source coding-agent [harness](#harness). Kiki does not host it. [Pi](https://github.com/earendil-works/pi)
