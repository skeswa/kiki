# Orientation

This chapter says what kiki is, what the first version must do, and what it leaves out. Later chapters say how it behaves.

## The workflow kiki automates

Suppose you want three [coding agents](appendix-a-glossary.md#ext-agent) to work in one [repo](appendix-a-glossary.md#ext-repository) called `app`. With [jj](appendix-a-glossary.md#ext-jj), a [version-control](appendix-a-glossary.md#ext-version-control) tool, you might set it up like this:

```mermaid
flowchart LR
    repo["~/code/app<br/>the repo"]
    subgraph auth ["auth"]
        direction LR
        wsA["~/code/app-auth/"] --- sA["terminal"] --- pA["agent"]
    end
    subgraph tests ["auth-tests, built on auth"]
        direction LR
        wsB["~/code/app-auth-tests/"] --- sB["terminal"] --- pB["agent"]
    end
    subgraph billing ["billing"]
        direction LR
        wsC["~/code/app-billing/"] --- sC["terminal"] --- pC["agent"]
    end
    repo --- wsA
    repo --- wsB
    repo --- wsC
```

Separate folders stop the agents from overwriting each other. They also give you a second job: looking after the folders. Kiki takes over that job.

| The chore                                 | What kiki does                                                                                                                                                      | Where                                                |
| ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------- |
| Set up a task                             | [`kk new auth`](09-commands.md#kk-new) makes the folder, terminal, agent, and [bookmark](appendix-a-glossary.md#bookmark)                                           | [Threads](03-threads.md#creating-a-thread)           |
| Find a task                               | [`kk ls`](09-commands.md#kk-ls) lists them all, and [`kk switch`](09-commands.md#kk-switch) shows one                                                               | [Commands](09-commands.md)                           |
| See who needs you                         | An [attention list](appendix-a-glossary.md#attention-list) and notifications                                                                                        | [Observability](12-observability.md)                 |
| Bring `auth-tests` up to date with `auth` | A [base update](appendix-a-glossary.md#base-update) at a [safe moment](appendix-a-glossary.md#safe-moment), then a [note](appendix-a-glossary.md#note) to the agent | [Cascade](05-cascade.md)                             |
| Catch up after the main line moves        | The same, when the agent is idle                                                                                                                                    | [Trunk](05-cascade.md#trunk)                         |
| Bring a helper's work back                | [`kk close`](09-commands.md#kk-close) checks it and [folds](appendix-a-glossary.md#fold) it into its parent                                                         | [Arriving](07-publishing.md)                         |
| Clean up after a merge                    | Kiki notices the [landing](appendix-a-glossary.md#landing-detection) and moves the folder to [trash](appendix-a-glossary.md#trash)                                  | [Cleanup and trash](03-threads.md#cleanup-and-trash) |

Together, [threads](appendix-a-glossary.md#thread) form a tree. The arrows point at what each one is built on:

```mermaid
flowchart BT
    main["trunk: the main line"]
    auth["thread auth"]
    tests["thread auth-tests"]
    docs["thread auth-docs<br/>a helper that auth's agent started"]
    billing["thread billing"]
    auth --> main
    billing --> main
    tests --> auth
    docs --> auth
```

The [storyboard](10-interface/storyboard.md) walks through a whole day.

## The tool

kiki is one program, [`kk`](appendix-a-glossary.md#kk). It gives you one unit for a line of work, the [thread](appendix-a-glossary.md#thread), which has four parts:

- a [workspace](appendix-a-glossary.md#workspace): a [jj workspace](appendix-a-glossary.md#ext-workspace) folder of its own;
- a [terminal group](appendix-a-glossary.md#terminal-group): one [Rex session](appendix-a-glossary.md#rex-session) on a [server only kiki uses](appendix-a-glossary.md#dedicated-rex-server);
- an [agent](appendix-a-glossary.md#ext-agent) conversation in a [harness](appendix-a-glossary.md#harness), the program that runs the agent: [Claude Code](appendix-a-glossary.md#claude-code) or [Codex](appendix-a-glossary.md#codex);
- a chain of [revisions](appendix-a-glossary.md#ext-revision).

Any of those may be renamed or replaced. The thread stays the same thread, because it has a [permanent id](02-invariants.md#identity-is-stable).

You see the threads in three ways: commands such as [`kk ls`](09-commands.md#kk-ls), a small [TUI](appendix-a-glossary.md#kk-tui) (a screen drawn in the terminal), and [Rex.app](appendix-a-glossary.md#rex-app). Rex.app draws the terminals themselves (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)).

Two things keep kiki up to date. Every command, and every [hook](appendix-a-glossary.md#ext-hook) that a harness runs, starts with a [catch-up](appendix-a-glossary.md#catch-up). A catch-up compares the world with kiki's records and finishes any interrupted work. A small background loop, the [watcher](appendix-a-glossary.md#watcher), only runs catch-ups and sends notifications. Stopping it loses promptness and nothing else.

## Principles

- **Never lose an edit.** Kiki saves before it moves files, and proves afterward that each edit is still there. The one limit is ignored files, such as `.env`: they go to the [trash](appendix-a-glossary.md#trash) with their folder, and are deleted with it after 7 days. Some gaps are untested. See [No edit is lost](02-invariants.md#no-edit-is-lost).
- **Offer only finished work.** A child never sees its parent's half-written code. A parent offers a [revision](appendix-a-glossary.md#ext-revision) by describing it and moving on. See [Finished revisions](03-threads.md#finished-revisions).
- **Agents act on their own, within limits.** An [autonomous](appendix-a-glossary.md#autonomous) agent may run the threads it started. Safety checks cannot be switched off. See [Authority](04-authority.md).
- **Coordinate, and stay out of the way.** You may always use [jj](appendix-a-glossary.md#ext-jj), [gh](appendix-a-glossary.md#ext-gh) (GitHub's command-line tool), and [Rex](appendix-a-glossary.md#rex) directly. Kiki notices what you did.
- **Prefer a move that can be undone.** A folder goes to trash, and [revisions](appendix-a-glossary.md#ext-revision) stay in jj.
- **Have one way to recover.** [Catch-up](appendix-a-glossary.md#catch-up) is used after a crash, a reboot, and on an ordinary Tuesday.
- **Stay on this machine.** One thing uses the network by default: a [read-only lookup](02-invariants.md#nothing-leaves-the-machine-unless-you-turn-it-on) for a branch that was already pushed.
- **Work with no screen open.** Every action in the [TUI](appendix-a-glossary.md#kk-tui) is also a command.
- **Say what is not proven.** A claim that comes from reading is marked until a [probe](appendix-a-glossary.md#probe) tests it.

## What v1 must do

The [first version](appendix-a-glossary.md#v1) is for **one developer, every day, on their own Macs** ([D-0020](https://github.com/skeswa/kiki/blob/main/journal/decisions/0020-build-v1-for-one-developer.md)). The [owner](appendix-a-glossary.md#owner) has three: a laptop and two home Macs ([D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md)). It succeeds when that person runs three or more related [agents](appendix-a-glossary.md#ext-agent) in one [repo](appendix-a-glossary.md#ext-repository) for two weeks, and never manages [workspaces](appendix-a-glossary.md#workspace) by hand.

This section and the next two are the book's only list of what ships when. Other chapters link here and keep no list of their own.

### Host threads

Build [Stage 1](15-build-sequencing.md#stage-1-one-hosted-thread):

- Register a [repo](appendix-a-glossary.md#ext-repository) with [`kk init`](09-commands.md#kk-init), list repos, and remove one with [`kk repo unregister`](09-commands.md#kk-repo).
- [Create a thread](03-threads.md#creating-a-thread) with [`kk new`](09-commands.md#kk-new). A lost reply or a crash must never start two [agents](appendix-a-glossary.md#ext-agent).
- Run [Claude Code](appendix-a-glossary.md#claude-code) and [Codex](appendix-a-glossary.md#codex) in [terminals](appendix-a-glossary.md#terminal-group) on a [dedicated Rex server](13-architecture/terminal-runtime.md#the-dedicated-server).
- Run each thread under one of your [accounts](13-architecture/harness-adapter.md#accounts) for its harness, and sign in to one with [`kk account`](09-commands.md#kk-account).
- See threads with [`kk ls`](09-commands.md#kk-ls), [`kk log`](09-commands.md#kk-log), [`kk status`](09-commands.md#kk-status), and the [TUI](10-interface/spec.md), and show one in [Rex.app](appendix-a-glossary.md#rex-app) with [`kk switch`](09-commands.md#kk-switch).
- [Close](09-commands.md#kk-close), [reopen](09-commands.md#kk-reopen), [restart](09-commands.md#kk-restart), and [repair](09-commands.md#kk-repair) a thread, with a 7-day [trash](appendix-a-glossary.md#trash).
- Find [unsaved files](02-invariants.md#unsaved-files), which jj will not save, such as very large new ones. A thread that has one cannot be closed, folded, or cleaned up.
- Run the [watcher](appendix-a-glossary.md#watcher) and send [notifications](12-observability.md#notifications).
- Give scripts [`--json` output](09-commands.md#output-for-scripts), fixed [exit codes](09-commands.md#exit-codes), [`kk events`](09-commands.md#kk-events), and no questions when there is no terminal.
- Run on each of your Macs by itself. Each Mac has its own [database](appendix-a-glossary.md#ext-sqlite), threads, terminals, and logins, and knows nothing of the others. A home Mac must work with nobody at its screen: you reach it over [SSH](appendix-a-glossary.md#ext-ssh), start threads, and log out. You see its terminals in [Rex.app](appendix-a-glossary.md#rex-app) on the laptop (not yet tested; see the [home Mac probes](15-build-sequencing.md#home-mac-probes)).

### Keep threads up to date

Build [Stage 2](15-build-sequencing.md#stage-2-base-updates):

- Finish work with [`kk done`](09-commands.md#kk-done) or a plain `jj commit`, and ask an agent once if it forgets.
- [Update a child](05-cascade.md) when its [base](appendix-a-glossary.md#base) moves, including in [stacks](05-cascade.md#stacks), where a workspace becomes [stale](appendix-a-glossary.md#ext-stale-workspace) as a matter of course.
- [Save](05-cascade.md#saving-before-moving) before moving and [prove](05-cascade.md#proving-nothing-was-lost) afterward. If the proof fails, keep a [recovery copy](appendix-a-glossary.md#recovery-copy) and ask.
- Tell the [agent](appendix-a-glossary.md#ext-agent) with a [note](05-cascade.md#notes) that is safe to repeat.
- Follow [trunk](05-cascade.md#trunk) after you fetch, unless the thread is [pinned](appendix-a-glossary.md#pinned-thread).
- Let an agent update itself with [`kk sync`](09-commands.md#kk-sync), and let you take a thread off its parent with [`kk detach`](09-commands.md#kk-detach).

Every child may update when a turn ends, while idle, or when its agent runs [`kk sync`](09-commands.md#kk-sync). Claude Code children may also update between steps. Codex children do not (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)).

### Let agents work alone

Build [Stage 3](15-build-sequencing.md#stage-3-autonomy):

- Two [modes](04-authority.md#modes), [autonomous](appendix-a-glossary.md#autonomous) (the default) and [guarded](appendix-a-glossary.md#guarded), and three [permission settings](04-authority.md#permission-settings).
- At most five live [agents](appendix-a-glossary.md#ext-agent) in one [repo](appendix-a-glossary.md#ext-repository), unless the [owner](appendix-a-glossary.md#owner) allows more. See [the agent cap](04-authority.md#the-agent-cap).
- [`kk prompt`](09-commands.md#kk-prompt) and [`kk wait`](09-commands.md#kk-wait), so that one agent can direct its [helpers](appendix-a-glossary.md#helper).
- [Waking](13-architecture/harness-adapter.md#starting-a-turn) an idle agent through its [harness](appendix-a-glossary.md#harness), never by typing (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)).
- Moving a thread to another account when its account reaches a [usage limit](13-architecture/harness-adapter.md#at-a-usage-limit) (documented, not yet tested; see the [account probes](15-build-sequencing.md#account-probes)).
- [Checks](07-publishing.md#checks) and [approval](07-publishing.md#approval) before work leaves a thread, whether for a parent or for [trunk](appendix-a-glossary.md#ext-trunk), and [folding](07-publishing.md#folding-into-a-parent).

### Finish the job

Build [Stage 4](15-build-sequencing.md#stage-4-landing-and-cleanup):

- [Notice a landing](07-publishing.md#noticing-a-landing) on [trunk](appendix-a-glossary.md#ext-trunk), including a [squash](appendix-a-glossary.md#ext-squash) (a merge that makes one commit of many). [`kk landed`](09-commands.md#kk-landed) covers what kiki cannot see.
- Move the landed thread's children onto trunk, and [clean up](03-threads.md#cleanup-and-trash) by itself.
- List an unlanded thread that nobody has touched for [21 days](11-configuration.md#cleanup), and never clean it up automatically.
- Open a [pull request](07-publishing.md#pull-requests) to trunk, only where the [owner](appendix-a-glossary.md#owner) turned that on.

## After v1

These wait until [v1](appendix-a-glossary.md#v1) has been used for real work. The [roadmap](16-roadmap.md) says why, and what each one needs first.

- build servers, Linux, and starting by itself after a reboot;
- viewing over [SSH](appendix-a-glossary.md#ext-ssh) (logging in to another machine), and the full terminal client;
- [remote access](13-architecture/remote-access.md), which shows one machine's threads on another;
- policy rules that approve work for scripts;
- [transcripts](06-transcript.md), the stored text of conversations;
- [names and descriptions written by AI](08-metadata.md);
- [MCP](appendix-a-glossary.md#ext-mcp), a standard way for agents to call tools;
- [pull requests](appendix-a-glossary.md#ext-pull-request) into a parent thread's branch, and moving a thread to a different parent.

## Out of scope

Kiki does not plan to do these:

- **[Sandboxing](appendix-a-glossary.md#ext-sandbox).** A [workspace](appendix-a-glossary.md#workspace) keeps edits apart by habit, not by force. It does not stop a program from reading another folder.
- **Defense against a hostile program running as you.** Such a program can already do what you can.
- **Windows.**
- **Being a terminal.** [Rex](appendix-a-glossary.md#rex) owns terminals. Kiki neither copies nor replaces it.
- **Being jj.** Use `jj` for what [`kk`](appendix-a-glossary.md#kk) does not cover.
- **Answering a [harness](appendix-a-glossary.md#harness)'s permission prompt.** Kiki chooses the starting [permission setting](appendix-a-glossary.md#permission-setting) and stops there.
- **Merging, or showing [CI](appendix-a-glossary.md#ext-ci) results** (the checks a server runs). GitHub does both.
- **Chat between [agents](appendix-a-glossary.md#ext-agent).** A parent gets its child's [result](03-threads.md#finishing-work), and may [prompt](09-commands.md#kk-prompt) it.

Limits on spending, reboots beyond [`kk restart --all`](09-commands.md#kk-restart), and a repo folder that moves are also out of scope for now.

## What is not proven yet

Nothing is built. What this book says about [Claude Code](appendix-a-glossary.md#claude-code), [Codex](appendix-a-glossary.md#codex), and [Rex.app](appendix-a-glossary.md#rex-app) was read, and has not been tested. Some [jj](appendix-a-glossary.md#ext-jj) and [Rex](appendix-a-glossary.md#rex) facts were measured, and the chapters give their dates.

Ten [observations](15-build-sequencing.md#observations), each with a pass mark, come before the cascade is built. Four matter most:

1. Does an [agent](appendix-a-glossary.md#ext-agent) notice that a file it read has changed, and use the new one?
2. Can a background command, your editor, or another terminal write during an update without kiki seeing it?
3. Can a reviewed Codex agent finish [revisions](appendix-a-glossary.md#ext-revision) with nobody watching? Measured on 2026-11-30, `jj commit` failed inside Codex's normal [sandbox](appendix-a-glossary.md#ext-sandbox) in every [colocated](appendix-a-glossary.md#ext-colocated-repository) repo tried (one where jj and [Git](appendix-a-glossary.md#ext-git) share a folder). Every `kk` command also needs to write kiki's database and locks, so the probe covers them all.
4. Does the owner like this better than rebasing by hand?

If agents cannot be updated safely between steps, every agent updates only [when its turn ends](15-build-sequencing.md#what-each-result-changes). If edits can be lost, the design stops.
