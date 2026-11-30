# Orientation

This chapter defines what kiki is. Later chapters define how it behaves.

## The workflow kiki automates

Kiki automates this setup for parallel [coding agent](appendix-a-glossary.md#ext-agent) work:

- one [jj](appendix-a-glossary.md#ext-jj) [repo](appendix-a-glossary.md#ext-repository), [colocated](appendix-a-glossary.md#ext-colocated-repository) with [Git](appendix-a-glossary.md#ext-git) (both tools share one checkout; jj is a [version-control](appendix-a-glossary.md#ext-version-control) tool like Git);
- a jj [workspace](appendix-a-glossary.md#ext-workspace) per line of work, so parallel edits never collide. A workspace is a separate copy of the files with its own current position in history;
- a persistent terminal per workspace, so every line of work keeps its own terminal. By hand, this is usually a [tmux](https://github.com/tmux/tmux) session;
- an agent, [Claude Code](appendix-a-glossary.md#ext-claude-code) or [Codex](appendix-a-glossary.md#ext-codex), alive in a [pane](appendix-a-glossary.md#ext-pane) of each terminal;
- at most one chain of [revisions](appendix-a-glossary.md#ext-revision) in flight (under way) per workspace, named by a single [bookmark](appendix-a-glossary.md#ext-bookmark) (jj's named pointer to a commit).

```mermaid
flowchart LR
    repo["~/code/app/<br/>the repo — shared jj repository state"]
    subgraph auth ["bookmark: auth"]
        direction LR
        wsA["jj workspace<br/>~/code/app-auth/"] --- sA["terminal"] --- pA["agent pane"]
    end
    subgraph billing ["bookmark: billing"]
        direction LR
        wsB["jj workspace<br/>~/code/app-billing/"] --- sB["terminal"] --- pB["agent pane"]
    end
    subgraph search ["bookmark: search"]
        direction LR
        wsC["jj workspace<br/>~/code/app-search/"] --- sC["terminal"] --- pC["agent pane"]
    end
    repo --- wsA
    repo --- wsB
    repo --- wsC
```

The workspaces separate file edits. The [terminal multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer) keeps terminals running, and the agents work in those terminals.

Managing the connections between these tools takes repeated work:

- Find the workspace that contains a particular change.
- Check whether an agent is working or waiting for a permission prompt, a question that asks you to allow an action.
- Visit the terminals to see all work in progress.
- Create a workspace, terminal, bookmark, and agent session for each new task.
- Keep workspaces current as their parent revisions change, including any
  [rebases](appendix-a-glossary.md#ext-rebase) and
  [conflicts](appendix-a-glossary.md#ext-conflict).
- Find the relevant chain in a `jj log` (the command that prints the history) that includes every workspace's revisions.
- Rebuild this view when moving to another machine, because the terminal and
  filesystem state are local.

Kiki records each workspace, terminal, agent, and bookmark together as a named,
persistent [thread](appendix-a-glossary.md#thread).

For the terminal, kiki standardizes on [Rex](appendix-a-glossary.md#rex), a terminal multiplexer. It runs one [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server), with one [Rex session](appendix-a-glossary.md#rex-session) per thread. kiki calls that Rex session a **[terminal group](appendix-a-glossary.md#terminal-group)**. You see the terminals through the [kiki client](appendix-a-glossary.md#kiki-client), a full-screen terminal UI that [`kk attach`](09-commands.md#kk-attach) opens in your own terminal.

A [daemon](appendix-a-glossary.md#ext-daemon), or background program, watches the registered threads and handles this bookkeeping:

| Friction                                                                | What kiki does                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            | Where                                                            |
| ----------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Where is that work?                                                     | Threads are named and listed from anywhere. [`kk ls`](09-commands.md#kk-ls) works across every registered repo. The [TUI](appendix-a-glossary.md#ext-tui) (kiki's interactive text screen) shows the same tree interactively.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             | [Commands](09-commands.md), [Interface](10-interface/)           |
| Who needs me right now?                                                 | Every thread's agent shows a [display state](appendix-a-glossary.md#agent-display-states): `idle`, `working`, `finished`, or `blocked`. kiki shows it in listings, the kiki client's [thread sidebar](appendix-a-glossary.md#thread-sidebar), the [overlay](appendix-a-glossary.md#overlay-tui)'s Activity section, and [OS](appendix-a-glossary.md#ext-os) notifications. With no UI attached, the same states reach a script through [`kk events`](09-commands.md#kk-events) and [`--json` output](09-commands.md#output-for-scripts).                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | [Interface](10-interface/), [Observability](12-observability.md) |
| What is in flight?                                                      | `kk log` renders in full your thread and its follows-ancestors (the threads it follows, directly or through another thread) and collapses everything else to one line each. `--wide` adds [PR](appendix-a-glossary.md#ext-pull-request), [CI](appendix-a-glossary.md#ext-ci), and agent state for a one-screen bird's-eye view.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                           | [Commands](09-commands.md#kk-log)                                |
| Starting another task                                                   | [`kk new <name>`](09-commands.md#kk-new) creates the workspace, initial [change](appendix-a-glossary.md#ext-change), bookmark checkpoint, [hooks](appendix-a-glossary.md#ext-hook), terminal group, and agent through one [durable](appendix-a-glossary.md#ext-durable), crash-recoverable [saga](appendix-a-glossary.md#saga). Inside a thread, branching off the current thread is the default.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         | [Threads](03-threads.md)                                         |
| Updating [stale workspaces](appendix-a-glossary.md#ext-stale-workspace) | A thread can [follow](appendix-a-glossary.md#follows) another thread. kiki [classifies](05-cascade.md#classification) every parent change: it works out which kind of change happened. It rebases or [materializes](appendix-a-glossary.md#materialization) the child at a [safe agent boundary](appendix-a-glossary.md#safe-boundary). It does not guess at textual conflicts or ambiguous revision [topology](appendix-a-glossary.md#ext-topology). It stops and reports them as states and [events](appendix-a-glossary.md#ext-event-stream) for a human, or for a script running kiki [headless](appendix-a-glossary.md#headless), to resolve. A root thread does not follow the moving [trunk](appendix-a-glossary.md#ext-trunk) (the main line) in v1. Catching it up to `main` remains a direct `jj rebase`, which kiki then cascades through every following [descendant](appendix-a-glossary.md#ext-ancestor). When a parent lands (is merged), the v1.x GitHub integration moves each child onto the exact merged trunk commit. | [Cascade](05-cascade.md)                                         |
| `jj log` stops scaling                                                  | [Stack-aware collapse](appendix-a-glossary.md#stack-aware-collapse). The chain you are working on renders revision by revision. Sibling and unrelated threads compress to one summary line apiece.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        | [Commands](09-commands.md#kk-log)                                |
| Naming work that keeps changing shape                                   | `kk new` without a name gives the thread the placeholder `unnamed-<short-hex>` (a short code of digits and the letters a to f). Deriving a name from the [first prompt](appendix-a-glossary.md#ext-prompt) is v1.x. v1.x metadata evolution also lets kiki rename threads and describe revisions as the work reveals its shape. It never overwrites prose a human wrote.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  | [Metadata Evolution](08-metadata.md)                             |
| A second machine                                                        | Planned after v1. A user-defined [profile](appendix-a-glossary.md#profile) can span [hosts](appendix-a-glossary.md#execution-host). Each host runs its own threads and checks which devices can reach them.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               | [Remote access](13-architecture/remote-access.md)                |

[Follows relationships](appendix-a-glossary.md#follows-edge) can connect the threads into a tree:

```mermaid
flowchart BT
    main["main — the trunk, and it keeps moving"]
    auth["thread auth<br/>workspace + terminal group + agent + bookmark"]
    authui["thread auth-ui"]
    authe2e["thread auth-e2e"]
    billing["thread billing<br/>an unrelated thread: same repo, same daemon"]
    auth -- "based on" --> main
    billing -- "based on" --> main
    authui -- "follows auth —<br/>kept converged on its live head" --> auth
    authe2e -- "follows auth-ui —<br/>stacks go as deep as the work does" --> authui
```

The table names the mechanisms. Whether each surface ships in the [acceptance slice](appendix-a-glossary.md#acceptance-slice) or as [v1.x polish](appendix-a-glossary.md#v1-x-polish) is recorded once, in the [scope ledger](#v1-contract) below (the list of what ships when). The [storyboard](10-interface/storyboard.md) walks through the workflow.

## The tool

kiki ([`kk`](appendix-a-glossary.md#kk)) coordinates agentic coding work: work done by AI [coding agents](appendix-a-glossary.md#ext-agent). It gives a developer one named unit for a line of work, the [thread](appendix-a-glossary.md#thread). A thread is:

- a chain of [jj](appendix-a-glossary.md#ext-jj) [revisions](appendix-a-glossary.md#ext-revision);
- its own [workspace](appendix-a-glossary.md#workspace);
- its own [terminal group](appendix-a-glossary.md#terminal-group);
- its own agent.

A thread can be paused, resumed, archived, and stacked on top of related work. [Publishing to GitHub](07-publishing.md) and recall backed by a [transcript](appendix-a-glossary.md#thread-transcript) (a saved record of the conversation) build on that unit once the coordination core is proven.

Kiki tracks work that would otherwise require checking terminals and revision histories by hand:

- threads branch from threads;
- children [follow](appendix-a-glossary.md#follows) their parents' live changes;
- enough state survives on disk that you can always see what needs you.

## Principles

- **kiki coordinates in the background.** You may always use `jj`, `gh` (the [GitHub command-line tool](appendix-a-glossary.md#ext-gh)), and [Rex](appendix-a-glossary.md#rex) directly. Native Rex use means the `rex` command and the [Rex app](appendix-a-glossary.md#rex-app) on the [dedicated server](appendix-a-glossary.md#dedicated-rex-server). kiki watches and reacts; it does not stand in the way. The book calls this posture the [ambient coordinator](appendix-a-glossary.md#ambient-coordinator).
- **The terminal is Rex's; the thread is kiki's.** Rex owns the terminals: their [panes](appendix-a-glossary.md#ext-pane), their state and [scrollback](appendix-a-glossary.md#ext-scrollback), and their layout. The [kiki client](appendix-a-glossary.md#kiki-client) draws what you see from Rex's [streams](appendix-a-glossary.md#ext-event-stream). Neither one decides which [thread](appendix-a-glossary.md#thread) a terminal belongs to, whether an [agent](appendix-a-glossary.md#ext-agent) is ready, or whether files are safe to delete.
- **kiki runs [headless](appendix-a-glossary.md#headless).** No command needs an attached terminal client, the [overlay](appendix-a-glossary.md#overlay-tui), or a desktop session. The [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli) and the [daemon](appendix-a-glossary.md#ext-daemon)'s service are the complete surface, and the interactive screens are views of it. By default kiki stops and asks a human before a [consequential step](04-authority.md#operations-that-require-human-approval), such as a destructive one. An [automation policy](appendix-a-glossary.md#automation-policy) that the owner has activated can approve the same step with no human present. The cases that would interrupt a person then surface as events and states instead. See [Automation policy](04-authority.md#automation-policy).
- **Workspaces separate edits.** Separate [workspaces](appendix-a-glossary.md#workspace) prevent accidents between parallel agents. They are not a security [sandbox](<https://en.wikipedia.org/wiki/Sandbox_(computer_security)>) against [processes](appendix-a-glossary.md#ext-process) running as your user account.
- **Your words are yours.** kiki may draft names, descriptions, and PR text (a PR is a [pull request](appendix-a-glossary.md#ext-pull-request)), but it must not silently overwrite something a human wrote.
- **Transcript data stays out of what kiki publishes.** Transcript data, when transcript capture ships, is stored locally and never feeds anything kiki publishes. The one exception is explicit: a [reopen catch-up](appendix-a-glossary.md#catch-up) you ask for may send selected rows to the configured model provider, and only after you consent. See [thread transcript](appendix-a-glossary.md#thread-transcript).
- **Workspace changes wait for a safe boundary.** [jj](appendix-a-glossary.md#ext-jj) may rewrite a child thread's commits in the repository immediately. But kiki changes the child's files, and informs its agent, only at a safe moment. A safe moment is an agent tool boundary or a moment the [harness](appendix-a-glossary.md#harness) (the program that runs the agent) proves the agent idle. It is never mid-edit. Explicit [rebases](appendix-a-glossary.md#ext-rebase) for a parent's new [commits](appendix-a-glossary.md#ext-commit) wait for the same moment. See [safe boundary](appendix-a-glossary.md#safe-boundary).

## v1 contract

v1 is done when kiki can create, switch, coordinate, archive, reopen, repair, and inspect [threads](appendix-a-glossary.md#thread) safely. It deliberately proves the coordination core before adding publishing, conversational memory, or a rich UI. That proving set is called the **[acceptance slice](appendix-a-glossary.md#acceptance-slice)**.

This chapter is the book's single scope ledger: the one list of what ships when.

- When another chapter needs to say whether a feature ships in the acceptance slice or as [v1.x polish](appendix-a-glossary.md#v1-x-polish), it links here.
- No other chapter keeps a competing list.
- Promoting or demoting a feature is an edit to this chapter alone.

The acceptance slice includes:

- [`kk init`](09-commands.md#kk-init), [`kk repo unregister`](09-commands.md#repo-registry), [`kk new`](09-commands.md#kk-new), [`kk attach`](09-commands.md#kk-attach), [`kk switch`](09-commands.md#kk-switch), [`kk ls`](09-commands.md#kk-ls), [`kk close`](09-commands.md#kk-close), [`kk reopen`](09-commands.md#kk-reopen), and [`kk repair`](09-commands.md#kk-repair)
- [`kk log`](09-commands.md#kk-log), [`kk status`](09-commands.md#kk-status), [`kk thread snapshot`](09-commands.md#kk-thread-snapshot), [`kk thread detach`](09-commands.md#kk-thread-detach), [`kk thread audit`](09-commands.md#one-thread), and [`kk audit log`](09-commands.md#a-repo-the-user-or-everything), which needs approval
- [headless](appendix-a-glossary.md#headless) operation without a UI, as an [invariant](02-invariants.md#kiki-runs-headless):
  - a full thread lifecycle with zero attached clients (no [kiki client](appendix-a-glossary.md#kiki-client) and no [Rex app](appendix-a-glossary.md#rex-app))
  - [no prompt](09-commands.md#no-prompt-without-a-flag) (no question to the user) without a terminal
- the scripting surface: [`kk daemon install`](09-commands.md#kk-daemon-install), [`--json`](09-commands.md#output-for-scripts) on every read command and on every command's final result, [`kk events`](09-commands.md#kk-events), and the fixed [exit codes](09-commands.md#exit-codes)
- [`kk prompt`](09-commands.md#kk-prompt) to submit a later user turn to the same running [agent](appendix-a-glossary.md#ext-agent). Each supported [harness](appendix-a-glossary.md#harness) version needs a real harness proof (a harness is the program that runs the agent)
- two headless additions that land at Stage 2 of [Build Sequencing](15-build-sequencing.md): [`kk wait`](09-commands.md#kk-wait), and the [`command` notification provider](11-configuration.md#the-command-provider) that runs a program for each [`loud` event](12-observability.md#attention-events)
- unattended approval (approval with no person present): the [automation policy](04-authority.md#automation-policy) engine with its [risk labels](appendix-a-glossary.md#risk-label), [`PolicyApproval`](appendix-a-glossary.md#policy-approval), [automation credentials](appendix-a-glossary.md#automation-credential), and [`kk automation`](09-commands.md#kk-automation). These are in the slice, at Stage 1 of [Build Sequencing](15-build-sequencing.md), because kiki's own [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) need unattended approvals
- the minimum configuration support: [`kk config get|show`](09-commands.md#kk-config) to inspect settings, and the [configuration](11-configuration.md#sections) needed to:
  - select the harness
  - select the [Rex](appendix-a-glossary.md#rex) executable and the dedicated server's directory
  - relocate state or workspaces
  - set per-event notification behavior
- per-repo registration, [durable](appendix-a-glossary.md#ext-durable) lifecycle [sagas](appendix-a-glossary.md#saga), and restart recovery
- a per-user [daemon](appendix-a-glossary.md#ext-daemon), [`kkd`](appendix-a-glossary.md#kkd)
  - It is started under the user's [service manager](appendix-a-glossary.md#ext-service-manager), the system program that runs background services.
  - On a [host with no user service manager](09-commands.md#hosts-with-no-user-service-manager), it is run as `kkd --foreground` under the operator's own supervisor.
- stable thread identity, a [workspace](appendix-a-glossary.md#workspace) [`@`](appendix-a-glossary.md#ext-working-copy-commit) as the live [thread head](appendix-a-glossary.md#thread-head), and a [bookmark](appendix-a-glossary.md#bookmark) as a [projection](appendix-a-glossary.md#projection) for checkpoints and publication, tracked through [jj](appendix-a-glossary.md#ext-jj)'s [native rewrite successors](appendix-a-glossary.md#native-successor)
- a deliberately linear [owned-stack](appendix-a-glossary.md#owned-stack) [contract](03-threads.md#v1-owned-stack-contract) that stops at ambiguous [topology](appendix-a-glossary.md#ext-topology)
- the lifecycle of each jj workspace, and the lifecycle of each [terminal group](appendix-a-glossary.md#terminal-group) on one [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server). This includes [failure states](03-threads.md#lifecycle-states) for close and for creation that can be recovered from
- journaled terminal [provisioning](13-architecture/terminal-runtime.md#provisioning) (creating terminals and writing down each step) through the gated [pane launcher](appendix-a-glossary.md#pane-launcher), so a lost reply or crash never yields two agents
- terminal restore [as reconciliation](02-invariants.md#the-terminal-runtime-is-a-projection-not-an-authority): [server-instance](appendix-a-glossary.md#server-instance) tracking, resync from a fresh [snapshot of the terminal server](13-architecture/terminal-runtime.md#observation-and-presentation) after events are lost, and no thread reported `Active` from a restored [pane](appendix-a-glossary.md#ext-pane)
- [process supervision](13-architecture/terminal-runtime.md#process-supervision):
  - the fixed-point [quiescence proof](appendix-a-glossary.md#process-quiescence-proof)
  - [verified resume](appendix-a-glossary.md#verified-resume)
  - [verified exit](appendix-a-glossary.md#verified-exit) before deletion
  - [orphan](appendix-a-glossary.md#orphan) detection before replacement, [materialization](appendix-a-glossary.md#materialization), or deletion
- the [kiki client](appendix-a-glossary.md#kiki-client)'s [terminal view](appendix-a-glossary.md#terminal-view), which `kk attach` opens to show a thread's panes and take input for them
- the list of thread names in the kiki client's [thread sidebar](appendix-a-glossary.md#thread-sidebar)
- the [runtime label](appendix-a-glossary.md#runtime-label) kiki publishes to Rex
- [attention](appendix-a-glossary.md#attention-event) notifications for the events the acceptance slice can raise
  - These events are:
    - a blocked or crashed agent
    - a [conflicted](appendix-a-glossary.md#ext-conflict) [cascade](appendix-a-glossary.md#cascade-reconciliation)
    - an [exhausted](appendix-a-glossary.md#exhausted-intent) delivery
    - a followed parent abandoned
    - a failed lifecycle operation
    - a [projection issue](appendix-a-glossary.md#projection-issue)
  - An agent reporting its goal complete is also in the slice, as a quieter `soft` event: a status mark plus a [toast](appendix-a-glossary.md#toast) in each attached kiki client.
  - An agent is `blocked` in two ways: it crashed, or it is waiting on a [permission prompt](12-observability.md#detecting-a-permission-prompt).
  - Crash detection ships for every supported harness.
  - Permission-prompt detection depends on the [harness adapter](appendix-a-glossary.md#ext-adapter)'s `attention_events` [capability](appendix-a-glossary.md#capabilities), which needs a named harness event and a passing proof step. For a harness without that proof, permission-prompt detection is v1.x.
- [caller-local](appendix-a-glossary.md#caller-local-focus) `kk switch`, which moves only the kiki client that issued it and needs no runtime feature, plus the explicitly global [`kk switch --all-clients`](09-commands.md#moving-every-client)
- the pluggable [harness boundary](13-architecture/harness-adapter.md) (the place where support for one more harness can be added), with the `claude-code` and `codex` adapters implemented
  - Each adapter must pass its proofs first (see [Build Sequencing](15-build-sequencing.md)).
  - If the [session-start hook](13-architecture/harness-adapter.md#the-session-start-hook) proof fails for a harness, that harness is unsupported.
  - If the [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) delivery proof fails for a harness, that harness ships managed sessions without cascade delivery, so its threads cannot follow. That scope cut is recorded as a new [decision record](https://github.com/skeswa/kiki/blob/main/journal/decisions/README.md).
- these parts of the cascade:
  - exclusive managed-[hook](appendix-a-glossary.md#ext-hook) [setup](13-architecture/harness-adapter.md#exclusive-hook-boundary-and-settings-ownership)
  - [delivery](05-cascade.md#delivery-protocol) that is aware of [tool batches](appendix-a-glossary.md#tool-batch)
  - reconciliation/materialization
  - acknowledgement
  - conflict recovery
- broad [projection-divergence](appendix-a-glossary.md#projection-divergence) detection, narrow automatic repair, and explicit repair through `kk repair` for ambiguous cases, where a caller picks the plan and kiki never guesses
- scoped and unscoped operational [audit](12-observability.md#audit), stored in [SQLite](appendix-a-glossary.md#ext-sqlite)
- the [two-phase](appendix-a-glossary.md#ext-two-phase), one-shot [human-approval](appendix-a-glossary.md#human-approval) path that [consequential operations](04-authority.md#operations-that-require-human-approval) need, with a [policy approval](04-authority.md#policyapproval) as the unattended form of the same one-shot approval

The Rex-backed items above are adopted as contract ([D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md)), not yet proven. None of them waits on a change to Rex. Rex is closed source and in preview, so kiki cannot fork it, and every claim must be measured again when the pinned Rex version changes.

Two other chapters track this:

- [Terminal runtime](13-architecture/terminal-runtime.md#what-exists-what-kiki-builds-what-is-unproven) separates what Rex provides today, what kiki's adapter and client build, and which [gates](appendix-a-glossary.md#acceptance-gate) (tests that must pass first) are still open.
- [Build Sequencing](15-build-sequencing.md) orders the proofs.

## v1.x polish

These deepen v1 but must not block the [acceptance slice](appendix-a-glossary.md#acceptance-slice) unless explicitly promoted:

- [GitHub publishing](07-publishing.md) through [`gh`](appendix-a-glossary.md#ext-gh) that understands stacked threads, with authentication checked when publishing, not at registration
- [transcript](appendix-a-glossary.md#thread-transcript) [capture](06-transcript.md#capture), human transcript reads, consented opt-in [reopen catch-up](appendix-a-glossary.md#catch-up), same-thread MCP consent, and provider-consent management (MCP is the [Model Context Protocol](appendix-a-glossary.md#ext-mcp))
- [overlay TUI](appendix-a-glossary.md#overlay-tui), the `shell` and [`ui`](appendix-a-glossary.md#ui-role-pane) [role panes](appendix-a-glossary.md#role-pane), the state [glyphs](appendix-a-glossary.md#ext-glyph) in the [thread sidebar](appendix-a-glossary.md#thread-sidebar) beyond its list of [thread](appendix-a-glossary.md#thread) names, and the full [notification vocabulary](12-observability.md#attention-events)
- deriving a placeholder thread name from the [first prompt](appendix-a-glossary.md#ext-prompt). In the acceptance slice, a thread created without a name is `unnamed-<short-hex>`
- tracking [who owns each piece of metadata](08-metadata.md#ownership-ledger), followed by running AI [auto-describe](appendix-a-glossary.md#auto-describe) and [auto-rename](appendix-a-glossary.md#auto-rename)
- PR merge [polling](appendix-a-glossary.md#ext-polling), comments, CI presentation (showing check results), and auto-archive (a PR is a [pull request](appendix-a-glossary.md#ext-pull-request); CI is [continuous integration](appendix-a-glossary.md#ext-ci))
- narrow same-thread read-only transcript MCP reads, after the human transcript surface is stable
- full layered configuration changes through [`set|unset|edit`](11-configuration.md#commands), repo-shared and per-thread [layers](11-configuration.md#precedence), and feature-specific sections
- additional harness/version diagnostics and non-core [op-log](appendix-a-glossary.md#ext-operation-log) compatibility cases
- additional commands: [`kk publish`](09-commands.md#kk-publish), [`kk thread transcript`](09-commands.md#kk-thread-transcript), [`kk thread comments`](09-commands.md#kk-thread-comments), [`kk thread destroy`](09-commands.md#kk-thread-destroy), [`kk thread interrupt`](09-commands.md#kk-thread-interrupt), [`kk thread restart --harness`](09-commands.md#kk-thread-restart), [`kk thread describe --refresh`](09-commands.md#kk-thread-describe), [`kk doctor`](09-commands.md#kk-doctor), and [`kk privacy consent`](09-commands.md#kk-privacy-consent)
- [automation policy](appendix-a-glossary.md#automation-policy) rules for `publish` and for [provider-egress consent](appendix-a-glossary.md#provider-egress-consent) (`consent:<purpose>`). Each arrives with the feature it gates
- navigation with a [prefix key](11-configuration.md#ui-keys) (a key you press before a command key) and the overlay entry point inside the [kiki client](appendix-a-glossary.md#kiki-client). Until the overlay ships, and whenever no overlay is available, bare [`kk`](appendix-a-glossary.md#kk) prints the [`kk ls`](09-commands.md#kk-ls) listing

## Out of scope for v1

- filesystem [sandboxing](appendix-a-glossary.md#ext-sandbox) or security isolation between [threads](appendix-a-glossary.md#thread)
- resource caps (usage limits) for [agents](appendix-a-glossary.md#ext-agent)
- [harness](appendix-a-glossary.md#harness) [adapters](appendix-a-glossary.md#ext-adapter) beyond `claude-code` and `codex`
- broad [MCP](appendix-a-glossary.md#ext-mcp) substrate for cross-thread agent messaging or [spawning](appendix-a-glossary.md#ext-fork)
- [webhooks](appendix-a-glossary.md#ext-webhook) (messages GitHub sends when something happens); later GitHub integration may [poll](appendix-a-glossary.md#ext-polling) instead
- terminal multiplexing itself: [Rex](appendix-a-glossary.md#rex) owns the terminals, their state, and their layout. kiki does not fork Rex or link its code. The [kiki client](appendix-a-glossary.md#kiki-client) only draws Rex's [streams](appendix-a-glossary.md#ext-event-stream) and sends input
- terminal runtimes other than Rex
- [follows](appendix-a-glossary.md#follows) [graph surgery](05-cascade.md#detach-and-graph-surgery) (changing which thread follows which): [`kk thread attach` and `kk thread reparent`](09-commands.md#deferred-thread-management-commands)
- remote terminal hosting, Windows, and live terminal-server handoff (moving running programs to a new server process). The [Roadmap](16-roadmap.md) says what evidence each one waits for

## Non-goals

v1 leaves these problems alone:

- kiki does not [sandbox](appendix-a-glossary.md#ext-sandbox) [agents](appendix-a-glossary.md#ext-agent) from each other. Per-thread [workspaces](appendix-a-glossary.md#workspace) provide cooperative separation only.
- kiki does not manage CPU, memory, token, or model spend. (A token is a small piece of text that a [model](appendix-a-glossary.md#ext-model) reads or writes.)
- kiki does not block direct use of [`jj`](appendix-a-glossary.md#ext-jj), [`gh`](appendix-a-glossary.md#ext-gh), or [Rex](appendix-a-glossary.md#rex).
- kiki does not mirror the full `jj` [CLI](appendix-a-glossary.md#ext-cli) surface. When users need arbitrary jj behavior, they should run `jj`.
- kiki does not publish local [transcript](appendix-a-glossary.md#thread-transcript) prose, summarize it into [PRs](appendix-a-glossary.md#ext-pull-request), or feed it into [auto-describe](appendix-a-glossary.md#auto-describe) or [auto-rename](appendix-a-glossary.md#auto-rename). Consented [reopen catch-up](appendix-a-glossary.md#catch-up) is model input, not publication.
- kiki does not answer a [harness](appendix-a-glossary.md#harness)'s own permission prompt, with or without an [automation policy](appendix-a-glossary.md#automation-policy). On a [headless](appendix-a-glossary.md#headless) host the operator sets the harness's own permission settings.
- kiki does not defend against an actively malicious same-UID process that can read files and invoke [`kk`](appendix-a-glossary.md#kk). A same-[UID](appendix-a-glossary.md#ext-uid) process is one that runs as the same user account.
