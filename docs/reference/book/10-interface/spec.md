# Interface

A surface is a part of kiki that a person sees or types into. The interface surfaces in this chapter are [v1.x polish](../appendix-a-glossary.md#v1-x-polish) unless [Orientation](../01-orientation.md) says otherwise. That chapter is the only scope ledger (the one list of what ships when). This chapter is the v1 contract for each surface when it ships.

Kiki's [threads](../appendix-a-glossary.md#thread) live in a [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server) (see [Terminal runtime](../13-architecture/terminal-runtime.md)). [Rex](https://www.superlogical.com/rex/docs/installation) is a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer): a program that runs many terminals and keeps them alive while viewers come and go. A human looks at the threads through the [kiki client](../appendix-a-glossary.md#kiki-client), a full-screen text interface that [`kk attach`](../09-commands.md#kk-attach) opens in any terminal.

Every surface in this chapter is a view. Nothing in kiki needs one.

- kiki runs [headless](../appendix-a-glossary.md#headless): with no kiki client attached, no Rex app, no [overlay](../appendix-a-glossary.md#overlay-tui), no UI [pane](../appendix-a-glossary.md#ext-pane), and no desktop session (a signed-in graphical desktop). The Rex server runs with zero [clients](../appendix-a-glossary.md#ext-client-server).
- No command, [lifecycle](../03-threads.md#lifecycle-states) step, or safety proof waits for a surface in this chapter to exist or to be looked at.
- The [`kk`](../appendix-a-glossary.md#kk) command line and the [daemon](../appendix-a-glossary.md#ext-daemon)'s [gRPC](../appendix-a-glossary.md#ext-grpc) service (see [gRPC service · Surfaces](../13-architecture/grpc.md#surfaces)) are the complete surface. Anything the kiki client, the overlay, or the UI pane shows is also available from a command with `--json` (see [Commands · Output for scripts](../09-commands.md#output-for-scripts)).
- Approval cards are the human path to an approval, not the only path. An activated [automation policy](../appendix-a-glossary.md#automation-policy) rule can approve a plan with no card and no terminal. See [Approval without a card](#approval-without-a-card).

The work is split:

- Rex runs the terminals. It owns each [PTY](https://en.wikipedia.org/wiki/Pseudoterminal) (the pseudoterminal a program runs in), the terminal's screen state, its [scrollback](../appendix-a-glossary.md#ext-scrollback), and the layout of panes.
- Kiki draws everything a person sees: the terminals, the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the overlay, approval cards, and an optional Stack pane.

All of kiki's drawing is done by `kk` [processes](../appendix-a-glossary.md#ext-process) with [ratatui](https://ratatui.rs/), a library for text interfaces. The kiki client shows each terminal by drawing the byte [stream](../appendix-a-glossary.md#ext-event-stream) that Rex sends for it. It shows what the program printed. It never reads a meaning out of the screen of the [harness](../appendix-a-glossary.md#harness), which is the [agent](../appendix-a-glossary.md#ext-agent) program, and it never changes what the harness printed.

The [Rex app](../appendix-a-glossary.md#rex-app) is Rex's own graphical viewer. A person may point it at the dedicated server and look at the same terminals there. That is native Rex use. Kiki does not need the Rex app, does not draw in it, and never moves its view.

## Vocabulary

- **[Kiki client](../appendix-a-glossary.md#kiki-client)**: the full-screen text interface that `kk attach` opens (see [Commands](../09-commands.md#kk-attach)). It runs in the terminal where the command was typed. Several clients may be attached at once. Each has its own view. See [Kiki client](#kiki-client).
- **Terminal group**: the [thread](../appendix-a-glossary.md#thread)'s terminal home: one [Rex](../appendix-a-glossary.md#rex) session on the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server). A [Rex session](../appendix-a-glossary.md#rex-session) is Rex's container for a set of tabs (see [Terminal runtime · Topology](../13-architecture/terminal-runtime.md#topology)). In this book an unqualified "workspace" always means a [jj workspace](../appendix-a-glossary.md#workspace). See [terminal group](../appendix-a-glossary.md#terminal-group).
- **Role pane**: a [pane](../appendix-a-glossary.md#ext-pane) kiki provisions (sets up) in the terminal group's first tab. See [role pane](../appendix-a-glossary.md#role-pane).
  - There are three: the **[agent](../appendix-a-glossary.md#ext-agent) pane** (`agent`, required), the **shell pane** (`shell`), and the **UI pane** ([`ui`](../appendix-a-glossary.md#ui-role-pane)).
  - A role is bound to the [process identity](../13-architecture/terminal-runtime.md#identity) that claimed it through the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher). A process identity is the process id together with the process's start time and its group and session ids.
  - The role ends when that process ends.
  - A role never comes from a pane's position, title, or label.
- **User pane**: any other pane or tab in the terminal group. A person adds one with the client's split keys, with a `rex` command, or in the [Rex app](../appendix-a-glossary.md#rex-app). [`user`](../appendix-a-glossary.md#user-pane) is not a role; it is the absence of one. Kiki never recreates one. Close accounts for every [process](../appendix-a-glossary.md#ext-process) in it.
- **[Thread sidebar](../appendix-a-glossary.md#thread-sidebar)**: the left column of the kiki client.
  - It lists every thread's terminal group across all registered repos.
  - The user can hide it. Kiki draws it; Rex has no part in it.
  - See [Thread sidebar](#thread-sidebar).
- **[Terminal view](../appendix-a-glossary.md#terminal-view)**: the main region of the kiki client. It shows the panes of one tab of one thread's terminal group. See [Terminal view](#terminal-view).
- **[Client bar](../appendix-a-glossary.md#client-bar)**: the bottom line of the kiki client. It names the thread on screen, shows its state, and shows client toasts. See [Client bar](#client-bar).
- **Prefix key**: the key that tells the kiki client the next key is for the client and not for the program in the pane. It is set by `[ui] prefix_key` (see [Configuration · UI keys](../11-configuration.md#ui-keys)) and is `ctrl+g` by default.
- **[Thread list](../appendix-a-glossary.md#thread-list)**: the left column of the overlay, holding the Stack and Activity sections. It is part of the overlay's own drawing. It is not the thread sidebar and not the UI pane.
- **[Overlay](../appendix-a-glossary.md#overlay-tui)**: kiki's screen for browsing threads and acting on them. It is a [TUI](https://en.wikipedia.org/wiki/Text-based_user_interface) (text-based user interface).
  - It is opened by the prefix key and then `k` inside a kiki client, or by bare [`kk`](../appendix-a-glossary.md#kk) (inside a registered repo) in any terminal.
  - It is temporary. It goes away when the user switches threads, presses `q` or `esc`, or completes a verb. (A verb is a kiki action, such as publish or close.)
  - Whenever no overlay is available, bare `kk` prints the `kk ls` listing instead. That covers three cases: before the overlay ships, outside a registered repo, and when `kk` is not running on an interactive terminal (see [Commands](../09-commands.md)).
- **Shell pane**: the `shell` role pane: the user's `$SHELL` at the [jj](../appendix-a-glossary.md#ext-jj) workspace path. It sits beside the agent pane in the same tab (default position: below; configurable to the right). On by default. The full rules are in [Shell pane](#shell-pane).
- **UI pane**: the optional `ui` role pane: a narrow, navigation-only pane that keeps the Stack tree permanently visible. Off by default. The full rules are in [UI pane](#ui-pane).
- **Stack section**: the threads in the current repo, drawn as a tree that shows which thread [follows](../appendix-a-glossary.md#follows) which, in [`kk log`](../09-commands.md#kk-log) order. The cursor (the highlighted row) moves here to navigate.
- **Activity section**: the same threads, in one flat list, with the most recent agent event first. The cursor moves here to find what needs attention first. It appears in the overlay only. Outside the overlay, the thread sidebar does the job of showing what needs attention.
- **[Preview pane](../appendix-a-glossary.md#preview-pane)**: the right two-thirds of the overlay. It shows one of: the [transcript](../appendix-a-glossary.md#thread-transcript) tail (its newest messages), the [working-copy](../appendix-a-glossary.md#ext-working-copy) diff, or the [PR](../appendix-a-glossary.md#ext-pull-request) comments. The keys `t` / `d` / `c` choose which. It is a region of the overlay, not a terminal pane.
- **[Chord ribbon](../appendix-a-glossary.md#chord-ribbon)**: a one-line [keybinding](../appendix-a-glossary.md#ext-keybinding) hint at the bottom edge of the overlay. Toggled by `?`. It adapts to the current selection. For example, it hides `c` for a thread without a PR.
- **Inlined status**: the per-thread status block that the Stack section draws under the _current_ thread's [bookmark](../appendix-a-glossary.md#bookmark) line. It reuses `StatusRenderer --no-jj`, so its bytes are identical to those of [`kk status`](../09-commands.md#kk-status). There is a single source of truth. (See [`StatusRenderer`](../appendix-a-glossary.md#logrenderer-statusrenderer).)
- **Checkpoint lag**: a normal active-thread condition in which the tracked [checkpoint target](../appendix-a-glossary.md#checkpoint-target) is behind the jj workspace's saved [live head](../appendix-a-glossary.md#live-head). This is the `behind` relationship of `kk status`.
  - Detailed status labels it `checkpoint behind head`.
  - Compact TUI surfaces append `↑` to the bookmark.
  - The other relationships (`current`, `ahead`, `diverged`) are spelled out in the inlined status.
  - A freshly reopened thread reads `current` and shows no `↑`. So does a thread whose head is an empty commit on top of the checkpoint.
  - This is not dirty state (the `*` marker of the [context strip](#context-strip)), and it is not a [cascade](../appendix-a-glossary.md#cascade-reconciliation) conflict.
- **[Context strip](../appendix-a-glossary.md#context-strip)**: the bottom-most line of the overlay or the UI pane. One compressed sentence with TUI-specific content. It has two forms by context:
  - The overlay form carries repo + bookmark + cascade [glyph](../appendix-a-glossary.md#ext-glyph) + agent model + ctx % (how much of the [context window](../appendix-a-glossary.md#ext-context-window) is used) + last op age.
  - The UI-pane form is shorter: bookmark, cascade glyph, and agent dot. It has no dirty marker. The agent pane next to it already shows model and ctx.
  - [Context strip](#context-strip) below is the one full definition of both forms.
  - The context strip is a TUI footer, separate from the [`StatusRenderer`](../appendix-a-glossary.md#logrenderer-statusrenderer)-backed inlined status.
- **Toast**: a short message that goes away by itself.
  - It is used for cascade events, agent finish/error notifications, the close proposal after a PR merge, and config-set warnings.
  - It goes away after `[ui] toast_ttl_ms` milliseconds (default 4000).
  - It carries at most one optional named action. The action never performs or confirms anything consequential (see [Operations that require human approval](../04-authority.md#operations-that-require-human-approval)).
  - In the overlay it is a floating pill in the top-right corner. Outside the overlay, a kiki client shows it on the client bar (see [Toasts](#toasts)).
- **Card**: a centered [modal](../appendix-a-glossary.md#ext-modal) panel with title, body, and one or two action buttons. Used for spawn input (the details of a [new thread](../03-threads.md#creation)) and for a human's foreground approval.

### What the overlay may read

The [overlay](../appendix-a-glossary.md#overlay-tui) follows these rules about what it reads and with what [authority](../04-authority.md#sensitive-reads):

- It authenticates ordinary current-thread reads with the contextual [thread](../appendix-a-glossary.md#thread) [credential](../appendix-a-glossary.md#ext-credential) (the [`ThreadScoped<T>` credential](../appendix-a-glossary.md#threadscoped-credential) of the thread it runs in).
- It reads every other row from the [repo-summary stream](../13-architecture/grpc.md#repo-summaries). See [repo-summary read scope](../appendix-a-glossary.md#repo-summary-read-scope).
- It never treats cursor position as authority. Putting the cursor on a row grants no right to read more about it.
- Opening [transcript](../appendix-a-glossary.md#thread-transcript), diff, PR-comment, or detailed-audit content for a non-current thread enters the foreground approval flow before fetching content.
- The approved response is one [immutable](../appendix-a-glossary.md#ext-immutable) snapshot: a fixed copy that does not change (not a jj [snapshot](../appendix-a-glossary.md#ext-snapshot)). It is bound to the method (the request made), the target, the query, and the repository observation (the repository state kiki read).
- Refreshing that snapshot, changing tabs, expanding its range, or opening the full reader requires a new challenge (a saved request for one approval; see [Two-phase foreground approval](../04-authority.md#two-phase-foreground-approval)).
- While an approval card is shown, the overlay fetches no sensitive bytes ahead of time in the hope of approval.

## Native and custom surfaces

[Rex](../appendix-a-glossary.md#rex) runs the terminals and has no terminal client of its own. So kiki draws its own client. The decision is recorded in [Terminal runtime · Native and custom UI](../13-architecture/terminal-runtime.md#native-and-custom-ui) and in [D-0018](https://github.com/skeswa/kiki/blob/main/journal/decisions/0018-use-rex-as-terminal-runtime.md). This chapter specifies the result.

| Need                                                                                                                                                   | Surface                                                                                                             | Owner                               |
| ------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------- | ----------------------------------- |
| Running programs, terminal state, [scrollback](../appendix-a-glossary.md#ext-scrollback) storage, [pane](../appendix-a-glossary.md#ext-pane) layout    | the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server)                                          | Rex                                 |
| Showing panes and tabs, typing, mouse, resize, reading scrollback                                                                                      | the [kiki client](../appendix-a-glossary.md#kiki-client)'s [terminal view](../appendix-a-glossary.md#terminal-view) | kiki draws; Rex supplies the stream |
| A cross-repo list of [threads](../appendix-a-glossary.md#thread) with attention state                                                                  | the kiki client's [thread sidebar](../appendix-a-glossary.md#thread-sidebar)                                        | kiki                                |
| Ambient "something needs you" while heads-down                                                                                                         | the thread sidebar and client [toasts](../appendix-a-glossary.md#toast), plus OS notifications                      | kiki and the OS                     |
| Moving between threads                                                                                                                                 | the thread sidebar, the [overlay](../appendix-a-glossary.md#overlay-tui), and `kk switch`                           | each kiki client                    |
| The follows tree, stack-aware log, [transcript](../appendix-a-glossary.md#thread-transcript) and diff preview, [spawn](../03-threads.md#creation) form | the [`kk`](../appendix-a-glossary.md#kk) overlay                                                                    | kiki                                |
| Approval cards, when a human approves                                                                                                                  | the enrolled `ApprovalPresenter`, in its own foreground terminal                                                    | kiki, always                        |
| A permanently visible Stack tree                                                                                                                       | the optional UI pane                                                                                                | kiki                                |
| A graphical view of the same terminals                                                                                                                 | the [Rex app](../appendix-a-glossary.md#rex-app), pointed at the dedicated server                                   | Rex; optional                       |

The [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter) is the `kk` process that is allowed to show a plan to a person and confirm that person's approval.

Every row of this table is a way to look at kiki or to steer it by hand. None is needed for kiki to work. A host with no client attached draws none of them.

The terminal view relies on Rex behaviors that were measured once, on one Rex preview build on macOS. The [investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-27-rex-terminal-runtime.md) records them: typing through the control connection, the data stream, resizing as the owner of a block (Rex's name for one terminal), and reconnecting. These parts are not yet proven:

- painting a terminal's first screen and then following its stream with nothing lost or drawn twice;
- real [Claude Code](../appendix-a-glossary.md#ext-claude-code) and [Codex](../appendix-a-glossary.md#ext-codex) sessions in the terminal view: input, resize, [signals](../appendix-a-glossary.md#ext-signal), mouse, and copy;
- two kiki clients showing the same thread.

Each is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate) recorded in [Terminal runtime](../13-architecture/terminal-runtime.md#what-exists-what-kiki-builds-what-is-unproven), not an established fact. Where a gate fails, the surface that depends on it changes. The rules below do not.

Four rules follow:

- Kiki draws terminals; it does not run them. There is no kiki [PTY](../appendix-a-glossary.md#ext-pty), no kiki scrollback store, and no terminal state that lives only in a client. A client can exit at any moment and lose nothing.
- Nothing a client or Rex shows is an input to kiki. Labels, Rex's own program status, pane placement, and the pixels of a pane are only for people to look at. Kiki never reads a decision out of them.
- A key or click in the kiki client may open a kiki surface or move that client's view. It is never an approval. It never carries more authority than the `kk` process that drew it.
- A click, key binding, or action in the Rex app is native Rex use. It carries no kiki authority at all.

A fifth rule runs the other way: kiki never depends on a surface being there. A thread is created, [reconciled](../appendix-a-glossary.md#cascade-reconciliation), repaired, and closed the same way whether or not anyone is attached.

## Glyph language

A [glyph](../appendix-a-glossary.md#ext-glyph) is a small symbol that stands for a state. Each row shows at most two glyphs. [PR](../appendix-a-glossary.md#ext-pull-request) appears inline as `#NNNN` only if set.

| state                                                        | glyph | color  |
| ------------------------------------------------------------ | ----- | ------ |
| cascade in sync                                              | `──`  | dim    |
| cascade pending                                              | `↻`   | amber  |
| cascade [conflicted](../appendix-a-glossary.md#ext-conflict) | `✗`   | red    |
| [agent](../appendix-a-glossary.md#ext-agent) idle            | `○`   | dim    |
| agent working                                                | `●`   | amber  |
| agent finished                                               | `✓`   | green  |
| agent blocked                                                | `◐`   | red    |
| lifecycle in progress                                        | `…`   | amber  |
| lifecycle repair needed                                      | `!`   | red    |
| lifecycle closed                                             | `□`   | dim    |
| follows arrow                                                | `←●`  | dim    |
| current [thread](../appendix-a-glossary.md#thread) mark      | `▸`   | accent |

Cascade conflicted (`✗`) and agent blocked (`◐`) are different glyphs on purpose. A conflicted cascade and a blocked agent need different actions, and one row can show both.

The cascade indicator has the same three values as [`kk status`](../09-commands.md#kk-status): `in sync`, `pending`, and `conflicted`. A cascade is how a parent thread's change reaches the threads that follow it; see [cascade reconciliation](../appendix-a-glossary.md#cascade-reconciliation).

The lifecycle glyph can replace the agent glyph. The states named below are [thread lifecycle states](../appendix-a-glossary.md#thread-lifecycle-states):

- For `Creating | ClosePreflight | CloseCommit | DestroyCommit`, lifecycle `…` replaces the agent glyph.
- A `Closed` thread with a `Reopen` operation in progress also shows `…`, with words that say a reopen is running. This row appears in the default `kk ls` and in the [overlay](../appendix-a-glossary.md#overlay-tui) without asking for closed rows, because the thread is on its way back to `Active`.
- For `CreateFailed | CloseFailed | ProjectionDiverged | DestroyFailed`, `!` replaces it, and the exact lifecycle label appears in the detailed view.
- `□` identifies a closed row when closed rows are requested. `kk ls --all` and `kk log --all` request them on the command line. In the overlay, `a` turns them on and off (see [Keymap](#keymap)).
- `Destroyed` rows are hidden unless a future view made for destroyed threads requests them.
- Active rows use the normal [agent display states](../appendix-a-glossary.md#agent-display-states).

Because of this replacement rule, a row still shows at most two state glyphs.

The same glyphs appear in the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [client bar](../appendix-a-glossary.md#client-bar), the overlay, the UI [pane](../appendix-a-glossary.md#ext-pane), and `kk log`. [Rex](../appendix-a-glossary.md#rex) has its own idea of what a program is doing: a program can report a status to Rex, and the [Rex app](../appendix-a-glossary.md#rex-app) can show it. That report is not this table's agent state. Kiki's agent glyph comes from kiki's [`AgentStatus`](../appendix-a-glossary.md#agentstatus). Whatever a Rex app shows beside a terminal is a hint, and kiki never reads it.

Every state in this table must be distinguishable by glyph alone, not by color. Color only makes scanning faster. But [`NO_COLOR=1`](https://no-color.org/) and color-blind palettes must still convey the state. The output of the [`LogRenderer` and `StatusRenderer`](../appendix-a-glossary.md#logrenderer-statusrenderer) strips color when `NO_COLOR=1` is set in the environment. It relies on glyph + label to carry the meaning. See [Invariants](../02-invariants.md#state-is-distinguishable-without-color).

## Kiki client

The [kiki client](../appendix-a-glossary.md#kiki-client) is how a person looks at [threads](../appendix-a-glossary.md#thread) and types into them. `kk attach [<thread>]` opens it. It fills the terminal where the command was typed. That can be a local terminal window or an [SSH](https://en.wikipedia.org/wiki/Secure_Shell) session on the host.

The client is a [`kk`](../appendix-a-glossary.md#kk) process and nothing more. It holds no thread state. [Rex](../appendix-a-glossary.md#rex) keeps the terminals running, and [`kkd`](../appendix-a-glossary.md#kkd) (kiki's [daemon](../appendix-a-glossary.md#ext-daemon), or background program) keeps kiki's state. Closing a client, or losing its connection, stops nothing.

It has three regions:

1. Left: the [thread sidebar](#thread-sidebar).
2. Right: the [terminal view](#terminal-view), with a tab line above it when the thread has more than one tab.
3. Bottom: the one-line [client bar](#client-bar).

The [overlay](#overlay) opens over all three.

Which thread a new client shows first:

- `kk attach <thread>` shows that thread.
- `kk attach` with no thread shows the thread that had the most recent [agent](../appendix-a-glossary.md#ext-agent) event, across every registered repo.
- With no threads at all, the terminal view is empty and says how to create one (`kk new`).

A client does not nest. `kk attach` typed in a [pane](../appendix-a-glossary.md#ext-pane) of the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) refuses, and names [`kk switch`](../09-commands.md#kk-switch). `kkd` knows the pane from its `REX_BLOCK` [environment variable](../appendix-a-glossary.md#ext-environment-variable), checked as in [Each client has its own view](#each-client-has-its-own-view).

### Wireframe: a kiki client (thread sidebar · agent pane · shell pane · client bar)

```
 pi-extensions                      │ agent · codex-conv
   refactor        ↻  ●             │
 ▸ codex-conv      ↻  ●  ←● refactor│ > human
   agent-tui       ── ○             │   could you check whether a materialized intent
   session-recall  ✗  ◐             │   is dropped on a hook crash before
   minimal-foot    ── ✓             │   MarkDelivered?
                                    │
 kiki-docs                          │ ● working   2m 18s   esc to interrupt
   api-guide       ── ●             │
                                    │   reading kiki-core/cascade/intent_store.rs ...
 kiki-www                           │
   footer-year     … Creating       │
                                    │─ shell ──────────────────────────────────────────
                                    │ codex-conv $ jj st
                                    │ M  kiki-core/src/cascade/intent_store.rs
                                    │ Working copy : qxnopkyl 8a3c2d1e
                                    │ codex-conv $ _
 ──────────────────────────────────────────────────────────────────────────────────────
 pi-extensions/codex-conv  ↻ pending  ● working                              ctrl+g ?
```

How to read the wireframe:

- The left region is the [thread sidebar](../appendix-a-glossary.md#thread-sidebar). Threads are grouped by repo. `▸` marks the [thread](../appendix-a-glossary.md#thread) this client is showing.
- The right region is the thread's first tab. The [agent](../appendix-a-glossary.md#ext-agent) [pane](../appendix-a-glossary.md#ext-pane) is on top, showing the [harness](../appendix-a-glossary.md#harness). The [shell pane](../appendix-a-glossary.md#shell-pane) is below.
- The `footer-year` row shows a thread that is still `Creating`. Its lifecycle [glyph](../appendix-a-glossary.md#ext-glyph) and label stand where the [cascade](../appendix-a-glossary.md#cascade-reconciliation) and agent glyphs would be.
- The bottom line is the [client bar](../appendix-a-glossary.md#client-bar).

### How the client talks to Rex and to kkd

When it starts, the client asks [`kkd`](../appendix-a-glossary.md#kkd) to make sure the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) is running ([`EnsureTerminalServer`](../13-architecture/grpc.md#terminal-server)). It never starts a Rex server itself. Then it does two things:

- **It connects to the Rex server** as a [Rex](../appendix-a-glossary.md#rex) client, over the server's [socket](../appendix-a-glossary.md#ext-unix-socket). It attaches to the [Rex session](../appendix-a-glossary.md#rex-session) of the [thread](../appendix-a-glossary.md#thread) it shows. For each [pane](../appendix-a-glossary.md#ext-pane) on screen it opens a data connection and draws the bytes that arrive.
- **It registers with `kkd`** ([`AttachClient`](../13-architecture/grpc.md#switch-and-attach)). It tells `kkd` which pane it is focused on, and it listens for focus requests (requests to show another thread). See [Each client has its own view](#each-client-has-its-own-view).

The client reads thread state from `kkd`, with the same reads as the [overlay](../appendix-a-glossary.md#overlay-tui) (see [What the overlay may read](#what-the-overlay-may-read)). It reads nothing about thread state from Rex.

If `kkd` stops while a client is open, the terminals stay usable, because the client talks to Rex directly. The sidebar and the [client bar](../appendix-a-glossary.md#client-bar) show `kkd unreachable`, and every kiki verb fails until `kkd` is back.

If the Rex server stops, every terminal is gone. The client says so, keeps the sidebar and overlay available, and connects again when `kkd` reports a new server. The threads then read [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) until [`kk repair`](../09-commands.md#kk-repair) restarts them.

### Thread sidebar

The [thread sidebar](../appendix-a-glossary.md#thread-sidebar) is the list of threads that stays in view while a person works. Outside the [overlay](../appendix-a-glossary.md#overlay-tui) it does the Activity section's job of showing what needs attention. It is on by default (`[ui] sidebar`), and `[ui] sidebar_width` sets its width (default 34 columns). The prefix key and then `s` shows or hides it.

It lists the [terminal groups](../appendix-a-glossary.md#terminal-group) of every registered repo, grouped under each repo's directory name. Each row holds:

- the current-thread mark `▸`, on the [thread](../appendix-a-glossary.md#thread) this client is showing;
- the thread's [display name](../appendix-a-glossary.md#display-name);
- the state glyphs from [Glyph language](#glyph-language) ([v1.x](../appendix-a-glossary.md#v1-x-polish); the [acceptance slice](../appendix-a-glossary.md#acceptance-slice) shows names only):
  - for an `Active` thread, the [cascade](../appendix-a-glossary.md#cascade-reconciliation) [glyph](../appendix-a-glossary.md#ext-glyph) and the [agent](../appendix-a-glossary.md#ext-agent) glyph;
  - for a thread that is not `Active`, the [lifecycle](../appendix-a-glossary.md#thread-lifecycle-states) glyph and label;
- the follows arrow and the parent's name, when the thread follows another and the row has room (v1.x).

Every state is told apart by its glyph, not by color, as the glyph table requires.

Rules:

- **It is a view of kiki's state.** The rows come from [`kkd`](../appendix-a-glossary.md#kkd)'s [repo-summary stream](../13-architecture/grpc.md#repo-summaries) (see [repo-summary read scope](../appendix-a-glossary.md#repo-summary-read-scope)), not from [Rex](../appendix-a-glossary.md#rex). A thread appears here even when its terminal group is missing.
- **It is navigation only.** `enter` or a click on a row switches this client to that thread, under the [`kk switch`](../09-commands.md#kk-switch) contract. No other kiki verb has a key in the sidebar. It cannot [spawn](../03-threads.md#creation) a thread, publish, close, interrupt, or approve.
- **It moves only this client.** Other clients stay where they are.
- **It is never authority.** A row is what one client drew from a summary. [`kk ls`](../09-commands.md#kk-ls) and [`kk status`](../09-commands.md#kk-status) report kiki's state.

`Closed` threads have no row, as in `kk ls`. There is one exception. If a client is showing a thread when that thread closes, the thread keeps its row in that client, with the `□` glyph. This keeps a client from showing a thread it cannot name.

Sessions on the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) that have no current [binding](../appendix-a-glossary.md#terminal-binding) are not threads, so they have no row. Examples are a session a person made by hand with `rex`, and an [unbound container](../appendix-a-glossary.md#unbound-container). `kk repair` reports those that matter.

### Terminal view

The [terminal view](../appendix-a-glossary.md#terminal-view) shows one tab of the current [thread](../appendix-a-glossary.md#thread)'s [terminal group](../appendix-a-glossary.md#terminal-group). It draws each [pane](../appendix-a-glossary.md#ext-pane) where [Rex](../appendix-a-glossary.md#rex)'s layout places it, with a one-line title that names the role (`agent`, `shell`, [`ui`](../appendix-a-glossary.md#ui-role-pane)) or, for a user pane, its Rex label.

- **Drawing.** Each pane is a small [terminal emulator](../appendix-a-glossary.md#ext-terminal) inside the client. It is fed by Rex's data stream for that terminal. Colors, cursor, and full-screen programs work as the program intends.
- **Typing.** Keys go to the focused pane through Rex. The client sends them as key and paste events. The prefix key is the only key the client keeps for itself; pressing it twice sends it to the pane.
- **Size.** The client claims the panes it shows (tells Rex it will set their size), so each terminal takes the size the client gives it. When two clients show the same pane, Rex follows the one that claimed it last. The other client draws the pane at that size, cropped or with empty space around it, and marks the title `sized elsewhere`. Typing in a pane claims it.
- **[Scrollback](../appendix-a-glossary.md#ext-scrollback).** The prefix key and then `[` enters scroll mode for the focused pane. The client reads the terminal's history from Rex and pages through it. `q` or `esc` leaves scroll mode. A full-screen program has no history; scroll mode says so.
- **Copy.** In scroll mode, `space` starts a selection and `enter` copies it to the outer terminal's clipboard with the [OSC 52](https://en.wikipedia.org/wiki/ANSI_escape_code#OSC) [escape code](../appendix-a-glossary.md#ext-escape-code). The outer terminal is the one the client itself runs in. An outer terminal that does not support it copies nothing, and the client says so.
- **Redraw.** The prefix key and then `r` repaints the focused pane from Rex's current screen. It is the remedy if a pane ever looks wrong.
- **Tabs.** When the group has more than one tab, a tab line shows their labels. The prefix key and then `w` moves to the next tab.
- **Zoom.** The prefix key and then `z` lets the focused pane fill the terminal view. This is local to the client. It changes nothing in Rex.
- **Splits.** The prefix key and then `-` adds a pane below the focused one, and `|` adds one to its right. The new pane runs the user's [shell](../appendix-a-glossary.md#ext-shell) at the [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace) path. It is a [user pane](../appendix-a-glossary.md#user-pane): kiki does not track it or recreate it, and close accounts for its [processes](../appendix-a-glossary.md#ext-process). A pane goes away when its program exits.

The terminal view does not draw Rex's floating layers or blocks (terminals) that sit outside every tab. (See [Terminal runtime · Topology](../13-architecture/terminal-runtime.md#topology).) When the group has any, the [client bar](../appendix-a-glossary.md#client-bar) shows their count, so nothing in the group is hidden without a sign. [`kk status`](../09-commands.md#kk-status) lists every pane in the group.

Kiki never asks Rex to change which tab or pane a [Rex session](../appendix-a-glossary.md#rex-session) treats as focused. That state is shared by every viewer of the session, including a [Rex app](../appendix-a-glossary.md#rex-app). The client's tab, focused pane, and zoom are its own.

### Client bar

The [client bar](../appendix-a-glossary.md#client-bar) is the bottom line of the client:

`<repo>/<thread>  <cascade-glyph cascade-state>  <agent-glyph agent-state>  [+N hidden]            <prefix key> ?`

- The left part names the [thread](../appendix-a-glossary.md#thread) on screen and its two states, with the [glyphs](../appendix-a-glossary.md#ext-glyph) and words of [Glyph language](#glyph-language). For a thread that is not `Active`, the lifecycle glyph and label take the place of the [agent](../appendix-a-glossary.md#ext-agent) state.
- `+N hidden` appears when the group holds [panes](../appendix-a-glossary.md#ext-pane) the [terminal view](../appendix-a-glossary.md#terminal-view) does not draw.
- The right part reminds the user of the prefix key. The prefix key and then `?` lists the client's keys.
- A client toast takes over the bar for its lifetime (see [Toasts](#toasts)).

The client bar is not the [context strip](#context-strip). The context strip belongs to the [overlay](../appendix-a-glossary.md#overlay-tui) and the UI pane.

### Each client has its own view

Which [thread](../appendix-a-glossary.md#thread), tab, and [pane](../appendix-a-glossary.md#ext-pane) a client shows is that client's own state. It lives in the client process. This is what makes [caller-local focus](../appendix-a-glossary.md#caller-local-focus) work: `kk switch` moves the client that asked, and no other.

Three things can move a client:

- the client's own keys and clicks: the sidebar, the [overlay](../appendix-a-glossary.md#overlay-tui)'s `enter`, and the prefix-key verbs;
- `kk switch <thread>` typed in a pane that the client is focused on;
- `kk switch --all-clients <thread>`, which is the separate, explicit request to move every attached [kiki client](../appendix-a-glossary.md#kiki-client).

For a `kk switch` typed in a pane, [`kkd`](../appendix-a-glossary.md#kkd) works out the caller (see [Commands](../09-commands.md#kk-switch) and [Terminal runtime · Caller-local focus](../13-architecture/terminal-runtime.md#caller-local-focus)):

- The pane names itself through `REX_BLOCK`, an [environment variable](../appendix-a-glossary.md#ext-environment-variable) that [Rex](../appendix-a-glossary.md#rex) sets in every terminal. `kkd` checks that the [`kk`](../appendix-a-glossary.md#kk) process really runs in that pane.
- The caller is the one attached client that is focused on that pane. `kkd` passes the request to it, and the client moves itself.
- If no client is focused on the pane, or more than one is, the result is [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient). No one moves, and `kk switch` names `kk attach <thread>`.

An [agent](../appendix-a-glossary.md#ext-agent)'s [tool call](../appendix-a-glossary.md#ext-tool-call) never resolves a caller. The [harness](../appendix-a-glossary.md#harness) is started with every `REX_*` [environment variable](../appendix-a-glossary.md#ext-environment-variable) removed, so its commands name no pane.

Kiki's own terminal work moves no one. Provisioning, cleanup, and restart create and remove [Rex sessions](../appendix-a-glossary.md#rex-session); they never change a client's view. A client whose thread loses its [terminal group](../appendix-a-glossary.md#terminal-group) stays on that thread. Its [terminal view](../appendix-a-glossary.md#terminal-view) is empty and gives the reason: the terminal is missing, or the thread was closed. The person chooses where to go next. The one exception is the client that ran `kk close`, which follows the rule in [Threads · close](../03-threads.md#close).

Kiki never moves a [Rex app](../appendix-a-glossary.md#rex-app). A person using the Rex app navigates there by hand.

## Overlay

The [overlay](../appendix-a-glossary.md#overlay-tui) is kiki's interactive screen for browsing and acting on [threads](../appendix-a-glossary.md#thread). It opens in `NAVIGATE` mode (see [Overlay state machine](#overlay-state-machine)) in one of two ways:

- **The prefix key and then `k`**, inside a [kiki client](#kiki-client), opens the overlay over the client's whole screen. The client's own [`kk`](../appendix-a-glossary.md#kk) process draws it.
- **Bare `kk`** typed in a [pane](../appendix-a-glossary.md#ext-pane), or in any other terminal inside a registered repo, runs the overlay inline. The overlay fills that pane or terminal.

Either way the overlay is drawn by an ordinary `kk` process with its own terminal. It holds no authority the same command typed in a [shell](../appendix-a-glossary.md#ext-shell) would not hold.

The two forms differ in one way: how they find the current thread.

- Inside a client, the current thread is the one the client is showing.
- Run inline, the overlay finds the thread through the standard [CLI](../appendix-a-glossary.md#ext-cli) [context-resolution](../09-commands.md#context-resolution) chain.

Finding the thread this way serves reading and navigation only. Every mutation (change to kiki's state) that the overlay starts still needs the thread [credential](../appendix-a-glossary.md#ext-credential) and, where required, approval.

The overlay never runs inside the [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace) as a hidden process. The client's `kk` process was started in the user's own terminal, outside every thread. An inline overlay is the `kk` process the user typed, in a pane that close already accounts for.

Two fallbacks apply when the current thread cannot be found:

- If no current thread is found but the repo is registered, the cursor lands on the most-recently-active thread in the repo.
- If the repo has no threads, the overlay shows an empty-state placeholder ("no threads — press `n` to create one"), with `n` and `?` as the only active verbs.

`enter` on a thread row is `kk switch` for the caller's client, under the same contract (see [Commands](../09-commands.md#kk-switch)). These rules decide who the caller is and what happens:

- For an overlay opened inside a client, the caller is that client.
- For an inline overlay in a pane, the caller is the one attached client focused on that pane (see [Each client has its own view](#each-client-has-its-own-view)).
- An overlay running in a terminal that no kiki client shows has no caller client. There, `enter` moves no one and names `kk attach <thread>`.
- The overlay never moves every attached client.

The overlay is one screen, three regions stacked vertically:

1. Top: a single-line breadcrumb, `kiki · NAVIGATE · <repo>/<thread>`.
2. Middle: a fixed-width [thread list](../appendix-a-glossary.md#thread-list) on the left (Stack on top, Activity on bottom) and a flexible-width [preview pane](../appendix-a-glossary.md#preview-pane) on the right.
3. Bottom: a one-line [context strip](../appendix-a-glossary.md#context-strip). An optional [chord ribbon](../appendix-a-glossary.md#chord-ribbon) hovers above it when `?` is held.

### Wireframe: bare overlay open

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                               ?  esc

 STACK                              │  pi-extensions/codex-conv-tui
                                    │
 ● main             ──    in        │  bookmark    pi-extensions/codex-conv-tui
 │                                  │  cascade     ── in sync
 ●─pi/refactor      ↻   wrk       │  agent       ● working   2m 18s
 │                                  │  pr          #482 draft  ●●●●● ci green
 ●─pi/codex-conv ▸  ↻   ←●        │  follows     pi/refactor → main
 │                                  │  workspace   ~/code/pi-extensions-kiki-codex-conv
 ●─pi/agent-tui     ○     idle      │
                                    │  ─ preview ────────────────────────────────────
 ACTIVITY                           │
                                    │   t  transcript tail
 ● codex-conv     working   2m18s   │   d  working-copy diff
 ● refactor       working    34s    │   c  PR #482 comments
 ✗ session-recall conflicted        │
 ○ agent-tui      idle     1h12m    │
 ✓ minimal-foot   finished   8m     │
 ─────────────────────────────────────────────────────────────────────────────────────
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

### Wireframe: `t` opens transcript tail in the preview pane

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                              ?  esc

 STACK                              │  transcript · pi-extensions/codex-conv-tui · tail
                                    │
 ● main             ──    in        │  human  2m 18s ago
 │                                  │   could you check whether a materialized intent
 ●─pi/refactor      ↻   wrk       │   is dropped on a hook crash before MarkDelivered?
 │                                  │
 ●─pi/codex-conv ▸  ↻   ←●        │  agent  2m 04s ago
 │                                  │   reading kiki-core/cascade/intent_store.rs ...
 ●─pi/agent-tui     ○     idle      │   its saved payload stays deliverable until ack,
                                    │   so a crash before MarkDelivered re-enters the
 ACTIVITY                           │   same intent. Want me
                                    │   to add a regression test for that path?
 ● codex-conv     working   2m18s   │
 ● refactor       working    34s    │  human  18s ago
 ✗ session-recall conflicted        │   yes — match the testing.md cascade list
 ○ agent-tui      idle     1h12m    │
 ✓ minimal-foot   finished   8m     │  ── more above (T to open full reader) ─────────
 ─────────────────────────────────────────────────────────────────────────────────────
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

`T` (shift-t) goes from the preview of the tail to a full-screen [`kk thread transcript`](../09-commands.md#kk-thread-transcript) reader. `esc` returns to the [overlay](../appendix-a-glossary.md#overlay-tui).

The `d` preview below has two sources.

For the contextual [thread](../appendix-a-glossary.md#thread), pressing `d` is an explicit, human-invoked passthrough. (A passthrough runs the jj command directly, as if the person had typed it.)

- The overlay's [`kk`](../appendix-a-glossary.md#kk) process runs the diff in the caller's own [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace), exactly as `kk status --diff` does.
- It may snapshot the [working copy](../appendix-a-glossary.md#ext-working-copy) (see [Commands](../09-commands.md#kk-status)). A [snapshot](https://docs.jj-vcs.dev/latest/working-copy/) is jj recording the current files as a commit.
- Those two, the `kk status` body and this `d` diff, are the only human-invoked [CLI](../appendix-a-glossary.md#ext-cli) passthroughs.
- It runs only on that keypress, never on a timer or on cursor movement.

For any other thread, `d` keeps its approval rule. It renders from a [pinned read](../appendix-a-glossary.md#pinned-read) that ignores the working copy.

Everything else that the overlay and the UI [pane](../appendix-a-glossary.md#ext-pane) [poll](../appendix-a-glossary.md#ext-polling) (check again and again) uses pinned reads only.

### Wireframe: `d` shows working-copy diff

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                              ?  esc

 STACK                              │  diff · pi-extensions/codex-conv-tui · jj st --diff
                                    │
 ● main             ──    in        │  M  kiki-core/src/cascade/intent_store.rs +14 -2
 │                                  │  M  kkd/src/services/cascade.rs       +6  -0
 ●─pi/refactor      ↻   wrk       │  ?  tests/cascade/crash_before_md.rs  +88
 │                                  │  ─────────────────────────────────────────────
 ●─pi/codex-conv ▸  ↻   ←●        │  diff --git a/kiki-core/src/cascade/intent_store.rs
 │                                  │  +pub fn lookup_pending(&self) -> Option<Row> {
 ●─pi/agent-tui     ○     idle      │  +    self.rows
                                    │  +        .iter()
 ACTIVITY                           │  +        .find(|i| i.is_deliverable())
 ● codex-conv     working   2m18s   │  +}
 ● refactor       working    34s    │  …
 ✗ session-recall conflicted        │
 ○ agent-tui      idle     1h12m    │
 ✓ minimal-foot   finished   8m     │  ── jj st --diff (use `kk status --diff` to script)
 ─────────────────────────────────────────────────────────────────────────────────────
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

### Wireframe: `c` shows PR comments

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                              ?  esc

 STACK                              │  pr #482 · draft · pi-extensions/codex-conv-tui
                                    │
 ● main             ──    in        │  base  main
 │                                  │  ci    ●●●●● green   ci.yaml passed 1m ago
 ●─pi/refactor      ↻   wrk       │
 │                                  │  ─ comments ─────────────────────────────────
 ●─pi/codex-conv ▸  ↻   ←●        │
 │                                  │  @ogul  18m ago  on cascade/intent_store.rs:42
 ●─pi/agent-tui     ○     idle      │   nit: drop the lookup_pending wrapper, use
                                    │   the closure inline?
 ACTIVITY                           │
                                    │  @sandile  12m ago
 ● codex-conv     working   2m18s   │   prefer keeping the named fn so the test name
 ● refactor       working    34s    │   reads. ok to keep?
 ✗ session-recall conflicted        │
 ○ agent-tui      idle     1h12m    │  (no transcript leakage — comments are gh,
 ✓ minimal-foot   finished   8m     │   not the local transcript store)
 ─────────────────────────────────────────────────────────────────────────────────────
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

### Wireframe: chord ribbon visible (`?` toggled)

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                              ?  esc

 STACK                              │  pi-extensions/codex-conv-tui
                                    │  …
 ● main             ──    in        │
 │                                  │
 ●─pi/refactor      ↻   wrk       │
 │                                  │
 ●─pi/codex-conv ▸  ↻   ←●        │
 │                                  │
 ●─pi/agent-tui     ○     idle      │
                                    │
 ACTIVITY                           │
                                    │
 ● codex-conv     working   2m18s   │
 ● refactor       working    34s    │
 ✗ session-recall conflicted        │
 ○ agent-tui      idle     1h12m    │
 ✓ minimal-foot   finished   8m     │
 ── nav ↑↓ · ⏎ switch · space preview · t/d/c view · n new · N child · p publish · x
    close · i interrupt · a closed rows · T transcript reader · ? help · esc dismiss
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

The ribbon adapts to selection:

- Closed rows are hidden until `a` shows them. `a` is always in the ribbon.
- For a closed [thread](../appendix-a-glossary.md#thread), `i`, `p`, and `x` drop out, and `r` (reopen: see keymap below) appears.
- For a `Closed` thread with a reopen in progress, `i`, `p`, `x`, and `r` all drop out until the reopen finishes or fails.
- For a thread without a [PR](../appendix-a-glossary.md#ext-pull-request), `c` (preview comments) drops out independently.

### Wireframe: foreground approval card (`x` close on cursored thread)

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui                              ?  esc

 STACK                              │  pi-extensions/codex-conv-tui
                                    │
 ● main             ──    in        │  …
 │                                  │
 ●─pi/refactor      ↻   wrk       │   ╭─ Close pi-extensions/codex-conv-tui? ───╮
 │                                  │   │                                          │
 ●─pi/codex-conv ▸  ↻   ←●        │   │  Stops every process in the listed       │
 │                                  │   │  terminal group at freeze time: agent,   │
 ●─pi/agent-tui     ○     idle      │   │  shell, 1 user pane (5 found now).       │
                                    │   │  Forgets the jj workspace and removes    │
 ACTIVITY                           │   │  ~/code/pi-extensions-kiki-codex-conv.   │
                                    │   │  Tracked jj revisions are kept.          │
                                    │   │  PR #482 is left open (use --discard-pr).│
 ● codex-conv     working   2m18s   │   │  plan 7f3a91c2 · one use · expires 30s   │
 ● refactor       working    34s    │   │                                          │
 ✗ session-recall conflicted        │   │   ⏎  Close      esc  Cancel              │
 ○ agent-tui      idle     1h12m    │   ╰──────────────────────────────────────────╯
 ✓ minimal-foot   finished   8m     │
 ─────────────────────────────────────────────────────────────────────────────────────
 pi-extensions  pi/codex-conv*  ↻ pending  claude-opus-4-7  ctx ●●●●○ 78%  last op 12s
```

`i` (interrupt) shows the same shape; the body changes. `enter` confirms the [challenge](../04-authority.md#two-phase-foreground-approval) that the [daemon](../appendix-a-glossary.md#ext-daemon) issued, through the enrolled presenter. Then `kk` retries the exact operation with its one-use approval. No [chord](../appendix-a-glossary.md#ext-keybinding) fires a destructive verb in one keystroke.

A card is how a person approves. Whenever a card is shown, kiki draws it itself, and it is bound to one foreground terminal:

- The card is drawn by the [`kk`](../appendix-a-glossary.md#kk) process that is the enrolled [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter).
- That process draws it in the terminal it owns: the terminal a [kiki client](../appendix-a-glossary.md#kiki-client) runs in, or the [pane](../appendix-a-glossary.md#ext-pane) where `kk` was typed.
- A [toast](../appendix-a-glossary.md#toast), a sidebar row, the [Rex app](../appendix-a-glossary.md#rex-app), or a `kk` process that is not the presenter can never display or confirm an approval.

A close, destroy, or terminal-restart card says exactly what it covers:

- It lists the terminal containers it covers and the process inventory found at [preflight](../appendix-a-glossary.md#preflight).
- It states its scope: the approval covers every [process](../appendix-a-glossary.md#ext-process) in the listed terminal containers at [freeze](../appendix-a-glossary.md#freeze) time.
- A process that joins a listed container after the card was drawn and before the freeze is covered by that statement.
- The card also names any outside [holder](../appendix-a-glossary.md#holder) of the [workspace](../appendix-a-glossary.md#workspace) (a process elsewhere that uses its files) that the human is asked to accept.

An approval card needs a terminal its `kk` process owns in the foreground. A kiki client qualifies: it is a `kk` process running in the foreground of the terminal the user started it in. A `kk` typed in a pane qualifies too, because a pane's [PTY](../appendix-a-glossary.md#ext-pty) is the [controlling terminal](<https://en.wikipedia.org/wiki/Job_control_(Unix)>) of its child process. Where no such terminal exists, the card cannot be shown and the approval flow [fails closed](../appendix-a-glossary.md#fail-closed). ("Fails closed" means the action is refused, not allowed by default.)

#### Approval without a card

The card is the human path. It is not the only one.

An approval needs a card only when a person is the one approving. [`kkd`](../appendix-a-glossary.md#kkd) first checks the active [automation policy](../04-authority.md#automation-policy). The policy is a set of rules, activated ahead of time, that say which plans may run with no person asked.

- **A rule allows the plan.** `kkd` issues a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) and no card is drawn. [`kk`](../appendix-a-glossary.md#kk) prints the plan and the line "approved by rule `<name>`", then runs the operation. This works with no terminal and no [kiki client](../appendix-a-glossary.md#kiki-client). `kk <verb> --confirm` forces the card anyway.
- **No rule allows it, or a rule requires a human.** The card is shown as described above, when its `kk` process owns a foreground terminal.
- **A human is required and there is no terminal.** The flow [fails closed](../appendix-a-glossary.md#fail-closed). `kk` ends with [exit code](../09-commands.md#exit-codes) 3 and names the operation, the plan's [risk labels](../appendix-a-glossary.md#risk-label), and the reason.

A rule replaces only the `enter` on the card. The plan, its [digest](../appendix-a-glossary.md#ext-hash), the [freeze](../appendix-a-glossary.md#freeze), and every safety proof are the same on both paths. The card's contents are not lost either. The plan that `kk` prints includes the process inventory, the scope statement, and any outside holder. `--json` prints them for a script.

The [overlay](../appendix-a-glossary.md#overlay-tui) always takes the human path. A person is using it, so each of its verbs asks for the card, as `--confirm` does. That keeps the rule above: no single keystroke fires a destructive verb, even when a policy rule would allow the plan from the command line.

No surface in this chapter can create, widen, or activate a policy rule. [Authority](../04-authority.md#activating-a-policy) defines activation.

### Wireframe: spawn card (`n` for new thread, `N` for new-as-child-of-cursored)

```
 kiki · SPAWN · child of pi-extensions/codex-conv-tui                          esc

   ╭─ New thread ────────────────────────────────────────────────────────────────╮
   │                                                                              │
   │  name        pi/cascade-recovery_                                            │
   │  follows     pi-extensions/codex-conv-tui  (─ no follow)                     │
   │  agent       claude-code   (default — change in user config)                 │
   │  ui pane     ○  on   ●  off   (default: off, from [ui] ui_pane)             │
   │                                                                              │
   │   ⏎  Spawn      esc  Cancel                                                  │
   ╰──────────────────────────────────────────────────────────────────────────────╯
```

`n` works like `kk new` typed on the command line. It opens this card with `follows` set to the contextual [thread](../appendix-a-glossary.md#thread): the thread the [overlay](../appendix-a-glossary.md#overlay-tui) runs in. If the overlay has no contextual thread, `follows` starts at "── no follow". `N` opens the card with `follows` set to the cursored thread (the one under the cursor). In both cases the human can change the field, including to "── no follow", before submitting.

The `name` field is optional, as the name argument of `kk new [<name>]` is. Left empty, the thread gets the placeholder name `unnamed-<short-hex>` (see [Commands](../09-commands.md#kk-new)).

Submitting the [spawn](../03-threads.md#creation) form begins the one-shot approval flow required by [`kk new`](../09-commands.md#kk-new). It does not itself satisfy that flow. The flow has two phases:

1. The [daemon](../appendix-a-glossary.md#ext-daemon) returns a [canonical](../appendix-a-glossary.md#ext-canonical) plan (the one exact version that is approved). The plan names the base/head, follows choice, [workspace](../appendix-a-glossary.md#workspace), [harness](../appendix-a-glossary.md#harness), effective permission settings, ordered launch arguments, and initial-input [digest](../appendix-a-glossary.md#ext-hash).
2. The overlay displays that plan in an approval card and confirms it through its enrolled foreground presenter.

The same [two-phase](../04-authority.md#two-phase-foreground-approval) shape applies to publish, close, interrupt, reopen, and any cross-thread or consequential repair action. [`kk thread destroy`](../09-commands.md#kk-thread-destroy) has no overlay verb; it is [CLI](../appendix-a-glossary.md#ext-cli)-only.

## UI pane

The UI [pane](../appendix-a-glossary.md#ext-pane) is the optional [`ui` role pane](../appendix-a-glossary.md#ui-role-pane). It keeps the Stack tree permanently visible beside the [agent](../appendix-a-glossary.md#ext-agent). It is opt-in in two ways:

- via `[ui] ui_pane = true` in user config (see [Configuration · UI keys](../11-configuration.md#ui-keys)); or
- per [thread](../appendix-a-glossary.md#thread) via `kk new --ui-pane` / `--no-ui-pane` (see [Commands](../09-commands.md#kk-new)).

The [kiki client](../appendix-a-glossary.md#kiki-client)'s [thread sidebar](#thread-sidebar) is separate and is not controlled by these settings. The UI pane is most useful to a person who views a thread in the [Rex app](../appendix-a-glossary.md#rex-app), which has no thread sidebar.

The pane's direct [PTY](https://en.wikipedia.org/wiki/Pseudoterminal) child is the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher). The launcher claims the `ui` role and then replaces itself with the kiki UI process, `kk ui-pane`. `kk ui-pane` is a hidden, internal subcommand: only the `ui` pane launcher runs it, and [Commands](../09-commands.md#internal-commands) lists it as internal. That process reads through [pinned reads](../appendix-a-glossary.md#pinned-read) only and never snapshots a [working copy](../appendix-a-glossary.md#ext-working-copy). The pane is provisioned with an explicit [working directory](../appendix-a-glossary.md#ext-working-directory), and its launcher sets the thread's context variables, as for every [role pane](../appendix-a-glossary.md#role-pane).

What it shows:

- It renders the [overlay](../appendix-a-glossary.md#overlay-tui)'s Stack section, with the inlined status under the current thread.
- It renders in a narrow fixed-width pane (`[ui] ui_pane_width`, default 32 columns).
- It has no Activity section and no preview. The thread sidebar and the overlay cover those.

It is **navigation-only**:

- `j` / `k` / `↑` / `↓` move the cursor.
- `enter` switches the caller's client to the cursored thread under the [`kk switch`](../09-commands.md#kk-switch) contract.
- `?` toggles the [chord ribbon](../appendix-a-glossary.md#chord-ribbon) (showing only the navigation verbs).
- Mouse click on a row moves the cursor; scroll-wheel scrolls the tree.
- [Spawn](../03-threads.md#creation), publish, close, interrupt, reopen, and preview-toggle have no key here. Accidental focus on the UI pane cannot change state.
- Moving focus between panes is the kiki client's own pane navigation.

Kiki makes sure the UI pane exists when the [terminal group](../appendix-a-glossary.md#terminal-group) is provisioned: at `kk new`, at `kk reopen`, and by the [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) plan of `kk repair`. `kk switch` never creates it. The user may close the pane, or the UI process may exit so that [Rex](../appendix-a-glossary.md#rex) closes the pane. In either case kiki does not put it back until one of those events.

### Wireframe: a thread's tab with the UI pane (UI pane · agent pane; the thread sidebar sits to the left of the tab as above)

```
 ╭─ ui ────────────────────────╮ ╭─ agent · codex-conv ─────────────────────────────╮
 │                             │ │                                                  │
 │ STACK                       │ │ > human                                          │
 │                             │ │   could you check whether a materialized intent │
 │ ● main          ──    in    │ │   is dropped on a hook crash before              │
 │ │                           │ │   MarkDelivered?                                 │
 │ ●─pi/refactor   ↻  wrk    │ │                                                  │
 │ │                           │ │ ● working   2m 18s   esc to interrupt            │
 │ ●─pi/codex ▸    ↻  ←●     │ │                                                  │
 │ │                           │ │   reading kiki-core/cascade/intent_store.rs ...  │
 │ ●─pi/agent     ○     idle   │ │                                                  │
 │                             │ │                                                  │
 │ ─────────────────────────── │ │                                                  │
 │ ↑↓ ⏎ switch · ?             │ │                                                  │
 │ pi/codex  ↻ pending  ●      │ │                                                  │
 ╰─────────────────────────────╯ ╰──────────────────────────────────────────────────╯
```

The UI [pane](../appendix-a-glossary.md#ext-pane)'s [context strip](../appendix-a-glossary.md#context-strip) is shorter than the [overlay](../appendix-a-glossary.md#overlay-tui)'s: just [bookmark](../appendix-a-glossary.md#bookmark), [cascade](../appendix-a-glossary.md#cascade-reconciliation) [glyph](../appendix-a-glossary.md#ext-glyph), and [agent](../appendix-a-glossary.md#ext-agent) dot, with no dirty marker (see [Context strip](#context-strip)). Model and ctx-% are omitted because they are agent-pane state, and the agent pane already shows them. The per-row inlined status under the current [thread](../appendix-a-glossary.md#thread)'s bookmark line is unchanged from the overlay. It is the same `StatusRenderer --no-jj` output (see [`StatusRenderer`](../appendix-a-glossary.md#logrenderer-statusrenderer)).

## Shell pane

The [shell pane](../appendix-a-glossary.md#shell-pane) is the `shell` [role pane](../appendix-a-glossary.md#role-pane): the user's [shell](../appendix-a-glossary.md#ext-shell) at the [thread](../appendix-a-glossary.md#thread)'s [jj workspace](../appendix-a-glossary.md#workspace) path, in the same tab as the [agent](../appendix-a-glossary.md#ext-agent) [pane](../appendix-a-glossary.md#ext-pane). It exists so the user can interact directly with the same [jj](../appendix-a-glossary.md#ext-jj) workspace the agent is operating in. The user can run `jj`, [`gh`](../appendix-a-glossary.md#ext-gh), tests, or any other command there without leaving the thread's [terminal group](../appendix-a-glossary.md#terminal-group). The agent pane and the shell pane share a [working copy](../appendix-a-glossary.md#ext-working-copy). What one writes, the other sees.

The shell pane is on by default (`[ui] shell_pane = true`; see [Configuration · UI keys](../11-configuration.md#ui-keys)). It is opt-out, not opt-in, because direct shell access alongside the agent is an expected component of the kiki experience, not an extra. When opted out, the terminal group's first tab contains only the agent pane (and the UI pane, if that is enabled).

In kiki's vocabulary, **the** shell pane is the singular `shell` role pane kiki provisions. If the user splits a pane or opens a tab, that is a [user pane](../appendix-a-glossary.md#user-pane). Kiki does not recreate it and does not call it a shell pane.

### Launch

The [shell pane](../appendix-a-glossary.md#shell-pane) is created with the rest of the [terminal group](../appendix-a-glossary.md#terminal-group), in the one [Rex](../appendix-a-glossary.md#rex) call that provisions (sets up) that group, with a direct [argv](../appendix-a-glossary.md#ext-argv) command. ("Direct argv" means Rex starts the program itself from an exact list of arguments, with no [shell](../appendix-a-glossary.md#ext-shell) and no login wrapper in between.) It is never created by typing into another shell.

The [pane](../appendix-a-glossary.md#ext-pane)'s direct [PTY](../appendix-a-glossary.md#ext-pty) child is the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher). The launcher does four things in order:

1. It checks that it started in the [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace) path. Rex starts a program in the home directory when the requested directory is missing, and the launcher refuses to go on from the wrong place.
2. It reports to [`kkd`](../appendix-a-glossary.md#kkd) (see [gRPC service · Pane launcher](../13-architecture/grpc.md#pane-launcher)).
3. It claims the `shell` role for the [thread](../appendix-a-glossary.md#thread)'s [terminal binding](../appendix-a-glossary.md#terminal-binding).
4. It replaces itself with the user's shell, taken from `$SHELL` (fallback `/bin/sh`).

Rex has no way to give one terminal its own environment. (The environment is the set of [environment variables](https://en.wikipedia.org/wiki/Environment_variable) a [process](../appendix-a-glossary.md#ext-process) starts with.) So the launcher sets the thread-specific variables itself, just before it starts the shell. It receives them from `kkd` when it claims its role:

- the variables include `KIKI_THREAD_ID` and the thread's other context variables, so [`kk`](../appendix-a-glossary.md#kk) typed in the pane resolves the thread at the environment step of [context resolution](../09-commands.md#context-resolution);
- they include `REX_SERVER`, set to the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s address, so a `rex` command typed in the pane reaches kiki's server and not the user's own;
- no [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter) [credential](../appendix-a-glossary.md#ext-credential), reusable [Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential), or credential bytes of any kind are placed in it.

Everything else in the shell's environment comes from the Rex server:

- Every pane inherits the server's whole environment. Rex adds `REX_BLOCK`, which names the pane, and `REX_BIN_DIR`, and it puts its own directory first on `PATH`.
- `kkd` starts the server with a deliberately constructed environment: the user's login baseline (`HOME`, `USER`, `SHELL`, `PATH`, locale). It does not use the environment of whichever terminal first ran `kk`.
- So the shell does not inherit the environment of the terminal that ran `kk new`. A variable exported there is not in the pane.

The [agent](../appendix-a-glossary.md#ext-agent) pane differs in one respect. The [harness](../appendix-a-glossary.md#harness)'s [launch specification](../appendix-a-glossary.md#launch-specification) removes every `REX_*` variable from the harness's environment and keeps `KIKI_THREAD_ID`.

### Layout

The [shell pane](../appendix-a-glossary.md#shell-pane) lives in the same tab as the [agent](../appendix-a-glossary.md#ext-agent) [pane](../appendix-a-glossary.md#ext-pane). By default it sits in a horizontal split below the agent (the agent on top, the [shell](../appendix-a-glossary.md#ext-shell) on the bottom). Two [configuration keys](../11-configuration.md#ui-keys) set this:

- `[ui] shell_pane_position` (`below` | `right`, default `below`);
- `[ui] shell_pane_size_pct` (int, default `25`).

`shell_pane_size_pct` is read as "the percentage of the dimension the split divides". That dimension is height when `position = below` and width when `position = right`. So the same key gives the matching proportion either way:

- Under the default `below` + `25`, the agent occupies the top 75% of height and the shell the bottom 25%.
- Under `right` + `25`, the agent occupies 75% of width on the left and the shell 25% on the right.

Kiki provisions the shell pane in the agent's tab by design, so the user can see one while interacting with the other. After provisioning, the layout is the user's. A person may split, move, or resize panes with the kiki client, the `rex` command, or the [Rex app](../appendix-a-glossary.md#rex-app), and kiki does not put panes back.

The table shows the four layout combinations of `[ui] ui_pane` × `[ui] shell_pane`, with the default `shell_pane_position = below`. The [thread sidebar](../appendix-a-glossary.md#thread-sidebar) is outside the tab in every case:

| `ui_pane` | `shell_pane` | tab layout                                                                                                                    |
| --------- | ------------ | ----------------------------------------------------------------------------------------------------------------------------- |
| `true`    | `true`       | UI pane left (32 cols) · agent top-right (../appendix-a-glossary.md#75%) · shell bottom-right (../appendix-a-glossary.md#25%) |
| `false`   | `true`       | agent top (../appendix-a-glossary.md#75%) · shell bottom (../appendix-a-glossary.md#25%): full width                          |
| `true`    | `false`      | UI pane left (32 cols) · agent right (full height)                                                                            |
| `false`   | `false`      | agent only: full tab                                                                                                          |

Under `shell_pane_position = right`, the agent and shell sit side by side instead:

- The shell sits to the right of the agent, taking `shell_pane_size_pct` of width.
- The UI pane, when present, still occupies the leftmost 32 cols.

The UI pane's position is fixed. Only the shell pane's position is configurable.

The default layout (`ui_pane = false`, `shell_pane = true`) is the wireframe under [Kiki client](#kiki-client).

[`kk new`](../09-commands.md#kk-new), [`kk reopen`](../09-commands.md#kk-reopen), and [`kk switch`](../09-commands.md#kk-switch) target the agent pane, so a client that arrives at a [thread](../appendix-a-glossary.md#thread) lands where the [harness](../appendix-a-glossary.md#harness) is. Kiki does not otherwise move pane focus.

### Lifecycle

- **[`kk new`](../09-commands.md#kk-new)**: provisions the [shell pane](../appendix-a-glossary.md#shell-pane) with the [terminal group](../appendix-a-glossary.md#terminal-group) if `[ui] shell_pane = true`, before the [harness](../appendix-a-glossary.md#harness) starts.
- **[`kk reopen <thread>`](../09-commands.md#kk-reopen)**: as `kk new`. The [pane](../appendix-a-glossary.md#ext-pane) is provisioned fresh in a new terminal group. [Shell](../appendix-a-glossary.md#ext-shell) history, [scrollback](../appendix-a-glossary.md#ext-scrollback), and any processes that were running before close are not preserved. The user's shell starts cold, with nothing carried over.
- **[`kk repair`](../09-commands.md#kk-repair) terminal restart**: the [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) plan for a [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) [thread](../appendix-a-glossary.md#thread) makes sure the shell pane exists, as at creation, with its explicit [working directory](../appendix-a-glossary.md#ext-working-directory) and environment.
- **[`kk switch <thread>`](../09-commands.md#kk-switch)**: does nothing to the shell pane. Switch performs no terminal mutation and never re-creates a pane.
- **The shell exits or the user closes the pane**:
  - [Rex](../appendix-a-glossary.md#rex) closes a pane when its program exits, so typing `exit` removes the shell pane.
  - The role is bound to that shell process, so it ends with it.
  - Kiki raises no [projection issue](../appendix-a-glossary.md#projection-issue) and does not put the pane back until the next reopen or terminal restart.
  - A user who wants another shell splits one with the [kiki client](../appendix-a-glossary.md#kiki-client)'s split keys.
- **A split pane** is a user pane. It inherits the server's environment like every pane, but not the variables the shell pane's [launcher](../appendix-a-glossary.md#pane-launcher) set. So it has no `KIKI_THREAD_ID`. [`kk`](../appendix-a-glossary.md#kk) typed there resolves the thread through `REX_BLOCK`, its Rex pane identity, instead.
- **After a Rex server restart**:
  - The [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) restores nothing. The terminal group is gone, and the shell pane with it.
  - The thread reads [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing). The [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) plan provisions a fresh terminal group with real [role panes](../appendix-a-glossary.md#role-pane).
- **`kk close`**: ends the whole terminal group, and the shell pane goes with it. Kiki terminates every process running in the shell pane alongside the [agent](../appendix-a-glossary.md#ext-agent), under the approved plan, before the group is closed. See [Threads · close](../03-threads.md#close).

[`kkd`](../appendix-a-glossary.md#kkd) does not manage what runs in the shell pane:

- It does not track which commands run there.
- It does not surface the pane's state in the [overlay](../appendix-a-glossary.md#overlay-tui) or the [thread sidebar](../appendix-a-glossary.md#thread-sidebar).
- It does not log [audit rows](../appendix-a-glossary.md#ext-audit-log) for activity in it.

The user may do things there that kiki cares about, such as direct [jj operations](../appendix-a-glossary.md#ext-operation) or [gh](../appendix-a-glossary.md#ext-gh) interactions. Kiki learns of those through the existing [op-log watcher](../appendix-a-glossary.md#op-log-watcher) and GitHub [polling](../appendix-a-glossary.md#ext-polling), as if the user had run them anywhere else. This is the [ambient-coordinator](../appendix-a-glossary.md#ambient-coordinator) approach applied to the shell pane: kiki sets the pane up, then gets out of the way.

`kkd` does observe the shell pane's processes when it must prove something about the [workspace](../appendix-a-glossary.md#workspace). This happens at `kk close` and `kk thread destroy`:

1. [`ProcessSupervisor`](../appendix-a-glossary.md#processsupervisor) takes the direct child of every pane in the terminal group as a root. The shell pane and user panes are included.
2. It [freezes](../appendix-a-glossary.md#freeze) each root with its descendants (its [child processes](../appendix-a-glossary.md#ext-child-process), their children, and so on).
3. It verifies exit by OS process identity before the [jj](../appendix-a-glossary.md#ext-jj) workspace is forgotten or deleted.

A background job started from the shell pane is therefore part of the close plan. A job that cannot be accounted for stops the deletion. Such a job is never silently abandoned, and it is never silently killed outside the approved scope. When a job stops the deletion, kiki reports the pid ([process id](https://en.wikipedia.org/wiki/Process_identifier)), the command line, and the step that clears it.

### Authority

The [shell pane](../appendix-a-glossary.md#shell-pane) runs the user's [shell](../appendix-a-glossary.md#ext-shell) process at the user's [UID](../appendix-a-glossary.md#ext-uid) (the user's own account). Kiki puts context identifiers in its environment and no [credential](../appendix-a-glossary.md#ext-credential).

- When the user invokes [`kk`](../appendix-a-glossary.md#kk), context resolution names the [thread](../appendix-a-glossary.md#thread), and the [CLI](../appendix-a-glossary.md#ext-cli) loads only that thread's credential.
- [Consequential operations](../appendix-a-glossary.md#consequential-operation) enter the one-shot [approval flow](../09-commands.md#foreground-approval-flow). When a person approves, the `kk` process the user ran acts as the presenter in that [pane](../appendix-a-glossary.md#ext-pane).
- The CLI never loads reusable [Admin authority](../appendix-a-glossary.md#bootstrap-admin-credential) by itself.
- The pane's environment never supplies the presenter credential.

See [Authority](../04-authority.md#command-context-and-switch).

## Toasts

This section describes [overlay](../appendix-a-glossary.md#overlay-tui) toasts first. [Toasts](../appendix-a-glossary.md#toast) in the overlay are non-modal pills in its top-right corner, stacking downward. ("Non-modal" means they do not block the rest of the screen.) Each carries one line of summary text: [glyph](../appendix-a-glossary.md#ext-glyph), [thread](../appendix-a-glossary.md#thread) name, event, and elapsed time.

Two subtypes share the surface:

- **Notification toast**: no interactive action. The body may include hint text that names an overlay verb (e.g., "tap T to read transcript"). The overlay's normal [keymap](#keymap) handles that key; the toast does not intercept it.
- **Actionable toast**: carries exactly one named action.
  - The action is invoked by clicking the action label, or by pressing the named key while the toast is the most-recent unactioned toast.
  - That key is the _only_ keystroke a toast intercepts. Everything else passes through to the overlay.
  - The action never performs or confirms a [consequential operation](../04-authority.md#operations-that-require-human-approval).
  - At most it opens the overlay's approval card for a plan the [daemon](../appendix-a-glossary.md#ext-daemon) proposed, where the ordinary [two-phase](../04-authority.md#two-phase-foreground-approval) approval applies.
  - Dismissing or ignoring the toast changes nothing.

Dismissal rules (apply to both subtypes):

- it goes away by itself after the toast's TTL (time to live) runs out (default `[ui] toast_ttl_ms` = 4000ms; see [Configuration · UI keys](../11-configuration.md#ui-keys))
- click anywhere on the toast pill (excluding the action label, which runs the action) dismisses it
- moving the keyboard cursor onto the row that issued the toast, or clicking that row, dismisses the toast (treated as "user acknowledged")
- invoking the toast's action (actionable toasts only) dismisses the toast

Toast triggers (v1):

- [agent](../appendix-a-glossary.md#ext-agent) finish (`✓`), the goal-complete event: notification. Its default level is `soft`: a status mark plus a toast, and no OS notification. [Configuration](../11-configuration.md#event-keys) owns the per-event level table.
- agent error / blocked (`◐`): notification
- [cascade](../appendix-a-glossary.md#cascade-reconciliation) [conflict](../appendix-a-glossary.md#ext-conflict) on a non-current thread (`✗`): notification
- cascade [materialized](../appendix-a-glossary.md#materialization) for a child thread (`──`, only when ≥ 2 child reconciliations [coalesce](../appendix-a-glossary.md#coalescing), that is, combine into one): notification
- config-set warning about a setting that won't take effect until next `kk new` / `kk reopen`: notification
- close proposed after a [PR](../appendix-a-glossary.md#ext-pull-request) merge (`✓`), with a `review` action that opens the close plan's approval card ([v1.x](../appendix-a-glossary.md#v1-x-polish), with the GitHub integration, see [Publishing](../07-publishing.md)): actionable. Kiki never closes a thread by itself, and there is no grace period for undoing a close: nothing happens until someone runs the close and it is approved. The toast's action is the human path to that.

Overlay toasts are drawn only by the overlay. The UI [pane](../appendix-a-glossary.md#ext-pane) hosts none. Outside the overlay a toast appears on the [client bar](../appendix-a-glossary.md#client-bar), so kiki draws nothing over a live pane.

### Notifications outside the client

When no [overlay](../appendix-a-glossary.md#overlay-tui) is open, [attention events](../appendix-a-glossary.md#attention-event) travel on three channels:

- **The [thread sidebar](../appendix-a-glossary.md#thread-sidebar).** The [thread](../appendix-a-glossary.md#thread)'s row changes, so it shows the new [glyph](../appendix-a-glossary.md#ext-glyph). This is passive: it needs a client to be attached, with the sidebar shown, and someone looking.
- **A client [toast](../appendix-a-glossary.md#toast).** Every attached [kiki client](../appendix-a-glossary.md#kiki-client) shows the event's one-line summary on its [client bar](#client-bar) for `[ui] toast_ttl_ms`. If several arrive together, the bar shows the newest and a count. A client toast is a notification toast: it has no action and intercepts no key.
- **The configured notification transport** (the way a notice reaches the OS or a program).
  - `[notifications] os_provider` sets it: `auto | notify-rust | osascript | command | off`.
  - See [Configuration](../11-configuration.md#notification-keys) and [Observability](../12-observability.md#notification-transport).
  - The `command` value runs a program of the user's for each `loud` event. It is the transport for a host with no desktop and no attached client.

Whether an event uses each channel depends on its level (`loud | soft | silent`). [Configuration](../11-configuration.md#event-keys) owns the table of event keys, default levels, and what each level does on each surface. [Orientation](../01-orientation.md) lists which attention events the [acceptance slice](../appendix-a-glossary.md#acceptance-slice) raises.

A client toast is best-effort: kiki tries to show it and does not promise that anyone sees it. It reaches nobody when no client is attached, and kiki does not queue it for a client that attaches later. The same event is always written to the [`thread_events`](../13-architecture/schema.md#thread-events) table, where [`kk events`](../09-commands.md#kk-events) reads it.

Reaching nobody is acceptable because kiki's attention events are not tied to one caller. A [cascade](../appendix-a-glossary.md#cascade-reconciliation) conflict or a blocked [agent](../appendix-a-glossary.md#ext-agent) concerns the thread, not whoever ran a command. Nothing that must reach one specific person travels by toast.

A client toast or an OS notification carries the same one-line summary as an overlay toast, with its glyph and words. (The `command` provider passes the event as [JSON](../appendix-a-glossary.md#ext-json) instead.) None of them carries an action, intercepts a key, or displays or confirms an approval. Actionable toasts exist only in the overlay. Outside it, the notification names the event and the user acts through [`kk`](../appendix-a-glossary.md#kk).

Kiki sends nothing to the [Rex app](../appendix-a-glossary.md#rex-app). A person watching the Rex app gets the OS notification, if one is configured.

### Wireframe: conflicted-thread toast in overlay

```
 kiki · NAVIGATE · pi-extensions/codex-conv-tui     ┌─────────────────────────────┐
                                                    │ ✗ session-recall conflicted │
 STACK                                              │   tap T to read transcript  │
                                                    └─────────────────────────────┘
 ● main             ──    in
 │
 ●─pi/refactor      ↻   wrk
 │
 ●─pi/codex-conv ▸  ↻   ←●
 │
 ●─pi/agent-tui     ○     idle
 │
 ●─pi/session-recall ✗    conflict

 …
```

## Forms

[Spawn](../03-threads.md#creation) and approval cards are the only initial UI forms. Both:

- center on screen
- have a single labeled title row, a body, and one or two action buttons
- accept `enter` for the primary action and `esc` for cancel
- accept `tab` and `shift+tab` to move between fields, when there is more than one field

Forms are plain [ratatui](../appendix-a-glossary.md#ext-ratatui) widgets (screen elements) drawn by the [overlay](../appendix-a-glossary.md#overlay-tui)'s [`kk`](../appendix-a-glossary.md#kk) process. They are never separate [panes](../appendix-a-glossary.md#ext-pane), [Rex app](../appendix-a-glossary.md#rex-app) surfaces, or [toasts](../appendix-a-glossary.md#toast).

A form does not perform the operation. It starts an approval, in these steps:

1. Submitting a form calls [`BeginApproval`](../appendix-a-glossary.md#beginapproval). It does not perform the operation.
2. The approval card must display the daemon-returned [canonical](../appendix-a-glossary.md#ext-canonical) plan and [digest](../appendix-a-glossary.md#ext-hash) byte-for-byte.
3. Only an enrolled foreground [presenter](../appendix-a-glossary.md#approvalpresenter) may call [`ConfirmApproval`](../13-architecture/grpc.md#approval).
4. After that, the overlay retries the exact operation with the resulting approval id.

The overlay asks for the human path every time, so a policy rule never skips steps 2 and 3 here. The same operation run as a `kk` command can be approved by a rule with no form at all (see [Approval without a card](#approval-without-a-card)).

A changed plan dismisses the stale card and starts again. The overlay process draws the card, but authority stays in the [daemon](../appendix-a-glossary.md#ext-daemon)'s challenge and one-use [capability](../appendix-a-glossary.md#ext-capability). See [human approval](../appendix-a-glossary.md#human-approval).

## Overlay state machine

The [overlay](../appendix-a-glossary.md#overlay-tui) is a small [state machine](https://en.wikipedia.org/wiki/Finite-state_machine): at any moment it is in exactly one of these states.

- `NAVIGATE`: default state. The thread-list cursor moves through Stack and Activity rows.
- `PREVIEW`: right [pane](../appendix-a-glossary.md#ext-pane) stays on the [transcript](../appendix-a-glossary.md#thread-transcript) tail, diff, or [PR](../appendix-a-glossary.md#ext-pull-request) comments for the cursored [thread](../appendix-a-glossary.md#thread).
- `APPROVE`: a [sensitive read](../04-authority.md#sensitive-reads), [spawn](../03-threads.md#creation), or consequential verb waits on a foreground approval [challenge](../04-authority.md#two-phase-foreground-approval) issued by the [daemon](../appendix-a-glossary.md#ext-daemon).
- `SPAWN`: spawn form collects the thread name, follows target, [harness](../appendix-a-glossary.md#harness), and UI-pane choice.
- `VIEWER`: full-screen transcript reader opened by `T`.

Leaving and switching:

- `q` and `esc` leave the overlay from `NAVIGATE`. From sub-states they return to the prior overlay state.
- `enter` only switches threads from `NAVIGATE` on a [bookmark](../appendix-a-glossary.md#bookmark) row.
- Destructive actions are unavailable from the UI pane and from the [thread sidebar](../appendix-a-glossary.md#thread-sidebar).

Reading content:

- For the current thread, `space`, `t`, `d`, and `T` may enter `PREVIEW` or `VIEWER` directly under [`ThreadScoped<T>`](../appendix-a-glossary.md#threadscoped-credential).
- For another thread, those keys enter `APPROVE`. Success puts only the approved [immutable](../appendix-a-glossary.md#ext-immutable) snapshot (the fixed copy) in place and then enters the requested view.
- `c` follows the same rule, because PR comments exceed the [repo-summary scope](../appendix-a-glossary.md#repo-summary-read-scope).
- Cancellation returns to `NAVIGATE` without making the read.

## Keymap

Overlay (`NAVIGATE` mode):

| key       | verb                                                                                                                                                |
| --------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `↑` / `k` | move cursor up                                                                                                                                      |
| `↓` / `j` | move cursor down                                                                                                                                    |
| `tab`     | jump cursor between Stack and Activity                                                                                                              |
| `enter`   | switch the caller's client to the cursored [thread](../appendix-a-glossary.md#thread) (dismisses [overlay](../appendix-a-glossary.md#overlay-tui))  |
| `space`   | toggle [preview pane](../appendix-a-glossary.md#preview-pane) on the cursored thread                                                                |
| `t`       | preview-mode = [transcript](../appendix-a-glossary.md#thread-transcript) tail                                                                       |
| `d`       | preview-mode = working-copy diff                                                                                                                    |
| `c`       | preview-mode = [PR](../appendix-a-glossary.md#ext-pull-request) comments (preview only, not close)                                                  |
| `T`       | open full-screen transcript reader                                                                                                                  |
| `n`       | [spawn](../03-threads.md#creation) [modal](../appendix-a-glossary.md#ext-modal) (new thread; follows the contextual thread by default, as `kk new`) |
| `N`       | spawn modal (new thread, follows cursored)                                                                                                          |
| `p`       | publish cursored thread (`kk publish`)                                                                                                              |
| `x`       | close cursored thread (opens approval card)                                                                                                         |
| `i`       | interrupt cursored thread's [agent](../appendix-a-glossary.md#ext-agent) (opens approval card)                                                      |
| `r`       | reopen cursored thread (only meaningful when thread is closed; otherwise no-op)                                                                     |
| `a`       | show or hide closed rows (off when the overlay opens)                                                                                               |
| `?`       | toggle [chord ribbon](../appendix-a-glossary.md#chord-ribbon)                                                                                       |
| `q`       | dismiss overlay                                                                                                                                     |
| `esc`     | dismiss overlay                                                                                                                                     |
| click     | (mouse) move cursor to clicked row, or switch preview tab                                                                                           |
| scroll    | (mouse) scroll the focused region ([thread list](../appendix-a-glossary.md#thread-list) or preview)                                                 |

Note: `c` previews PR comments. Close is `x`. This choice gives the easy key to the frequent action (reading) and keeps closing on its own key.

Closed rows start hidden, as in `kk ls`. Pressing `a` adds them to the Stack and Activity sections with the `□` [glyph](../appendix-a-glossary.md#ext-glyph), the same rows `kk ls --all` lists. Pressing `a` again hides them. This is how the cursor reaches a closed thread so that `r` can reopen it. A `Closed` thread with a reopen in progress is shown either way, with `…`.

UI [pane](../appendix-a-glossary.md#ext-pane):

| key             | verb                                              |
| --------------- | ------------------------------------------------- |
| `↑` `↓` `j` `k` | move cursor                                       |
| `enter`         | switch the caller's client to the cursored thread |
| `?`             | toggle chord ribbon (read-only set)               |
| click           | move cursor to clicked row                        |
| scroll          | scroll the tree                                   |

The UI pane binds **no** verb that mutates state. Spawn, publish, close, interrupt, reopen, and preview-toggle are unbound. It binds no key for moving between panes; that is the [kiki client](../appendix-a-glossary.md#kiki-client)'s navigation.

Kiki client, after the prefix key (`[ui] prefix_key`, default `ctrl+g`):

| key             | verb                                                                                                 |
| --------------- | ---------------------------------------------------------------------------------------------------- |
| `k`             | open the overlay                                                                                     |
| `s`             | show or hide the [thread sidebar](../appendix-a-glossary.md#thread-sidebar)                          |
| `tab`           | move keyboard focus between the thread sidebar and the panes                                         |
| `↑` `↓` `←` `→` | focus the pane in that direction                                                                     |
| `w`             | show the next tab of this thread's [terminal group](../appendix-a-glossary.md#terminal-group)        |
| `z`             | let the focused pane fill the [terminal view](../appendix-a-glossary.md#terminal-view), or undo that |
| `-`             | split: add a user pane below the focused pane                                                        |
| `\|`            | split: add a user pane to the right of the focused pane                                              |
| `[`             | enter scroll mode for the focused pane                                                               |
| `r`             | repaint the focused pane from [Rex](../appendix-a-glossary.md#rex)                                   |
| `d`             | detach: leave the client; every thread keeps running                                                 |
| `?`             | list these keys                                                                                      |
| the prefix key  | send the prefix key itself to the focused pane                                                       |

Thread sidebar, when it has keyboard focus:

| key             | verb                                   |
| --------------- | -------------------------------------- |
| `↑` `↓` `j` `k` | move cursor                            |
| `enter`         | switch this client to the cursored row |
| `esc` / `tab`   | return keyboard focus to the panes     |

Scroll mode:

| key                   | verb                                       |
| --------------------- | ------------------------------------------ |
| `↑` `↓` `pgup` `pgdn` | scroll the pane's history                  |
| `space`               | start or restart a selection at the cursor |
| `enter`               | copy the selection and leave scroll mode   |
| `q` / `esc`           | leave scroll mode                          |

Without the prefix key, every key goes to the program in the focused pane. The prefix key is the only key the client keeps. None of the client's keys starts a [consequential operation](../appendix-a-glossary.md#consequential-operation); those are in the overlay, behind approval cards. A split adds a [shell](../appendix-a-glossary.md#ext-shell) for the user and is not a kiki operation.

Kiki binds no key in Rex. The generated Rex configuration defines no key bindings, so a [Rex app](../appendix-a-glossary.md#rex-app) on the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) keeps Rex's own keys.

## Context strip

One line at the bottom of the [overlay](../appendix-a-glossary.md#overlay-tui). The UI [pane](../appendix-a-glossary.md#ext-pane) has a shorter form, defined at the end of this section. The overlay's order, left to right:

`<repo>  <bookmark>[*][↑]  <cascade-glyph cascade-state>  <agent-model>  ctx ●●●●○ <pct>%  last op <duration>`

What each part means:

- `*` is the dirty marker for the current [working copy](../appendix-a-glossary.md#ext-working-copy), as of the last [pinned](../appendix-a-glossary.md#pinned-read) observation. The strip never [snapshots](../appendix-a-glossary.md#ext-snapshot) to compute it.
- `↑` means the bookmark's tracked [checkpoint target](../appendix-a-glossary.md#checkpoint-target) is behind the saved [live head](../appendix-a-glossary.md#live-head).
- `<cascade-glyph cascade-state>` is the three-valued indicator that the kiki [CLI](../appendix-a-glossary.md#ext-cli) also uses (see [Glyph language](#glyph-language)).
- `<agent-model>` is the [model](../appendix-a-glossary.md#ext-model) name that the [harness](../appendix-a-glossary.md#harness) reports.
- `ctx` is how much of the [context window](../appendix-a-glossary.md#ext-context-window) is used, as the harness reports it.
- `last op` is the duration since the last [jj](../appendix-a-glossary.md#ext-jj) op on the current [thread](../appendix-a-glossary.md#thread). An op is one recorded jj [operation](https://docs.jj-vcs.dev/latest/operation-log/).

The UI pane's [context strip](../appendix-a-glossary.md#context-strip) is a shortened form: `<bookmark>[↑]  <cascade-glyph cascade-state>  <agent-glyph>`. Its three parts are the [bookmark](../appendix-a-glossary.md#bookmark), the [cascade](../appendix-a-glossary.md#cascade-reconciliation) [glyph](../appendix-a-glossary.md#ext-glyph) with its word, and the [agent](../appendix-a-glossary.md#ext-agent) dot (the agent glyph alone, with no word). It has no dirty marker, because the UI pane uses [pinned reads](../appendix-a-glossary.md#pinned-read) only and the [shell pane](../appendix-a-glossary.md#shell-pane) beside it answers that question. Model and ctx are omitted because the agent pane next to it already shows them. This paragraph is the one definition of the UI-pane form; other sections point here.

The context strip is a TUI-specific footer and is **not** [`StatusRenderer`](../appendix-a-glossary.md#logrenderer-statusrenderer) output. What `StatusRenderer` produces is the _inlined status_ under the current thread's bookmark line in the Stack section. The inlined status must be byte-identical with `kk status --no-jj` for the same thread and operation. [Testing](../14-testing.md#statusrenderer) must hold a test that checks this rule.

## Degradation

Degradation means what each surface does when it cannot work in full.

The [overlay](../appendix-a-glossary.md#overlay-tui) needs room. If its terminal is narrower than `[ui] overlay_min_cols` (default 80; see [Configuration · UI keys](../11-configuration.md#ui-keys)) when the overlay starts, the overlay refuses to open. Run as bare [`kk`](../appendix-a-glossary.md#kk), it prints `kk ls` output instead, with a warning. Inside a client, the [client bar](../appendix-a-glossary.md#client-bar) says the terminal is too narrow. There is no half-overlay state.

The [kiki client](../appendix-a-glossary.md#kiki-client) adapts to its terminal. Below 100 columns it starts with the [thread sidebar](../appendix-a-glossary.md#thread-sidebar) hidden; the prefix key and then `s` still shows it. The [terminal view](../appendix-a-glossary.md#terminal-view) always gets the rest.

[Role panes](../appendix-a-glossary.md#role-pane) are not skipped for size. [`kkd`](../appendix-a-glossary.md#kkd) provisions a [terminal group](../appendix-a-glossary.md#terminal-group) whether or not any client is attached, so there is no terminal size to test at [thread](../appendix-a-glossary.md#thread) creation. A terminal with no viewer is 80 columns by 24 rows until a client claims it.

Each surface degrades on its own, and none of them changes thread state:

- **Thread sidebar hidden.** That is the user's choice. The overlay, `kk ls`, and notifications are unaffected.
- **Agent-only terminal group.** With the [shell](../appendix-a-glossary.md#ext-shell) and UI [panes](../appendix-a-glossary.md#ext-pane) off, the [agent](../appendix-a-glossary.md#ext-agent) pane is the group's only pane. If its [launcher](../appendix-a-glossary.md#pane-launcher) exits, [Rex](../appendix-a-glossary.md#rex) closes the pane and the tab. The [Rex session](../appendix-a-glossary.md#rex-session) stays, with nothing in it. A client showing that thread stays on it and shows an empty terminal view with the reason. The thread reads [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing), as for any ended `agent` role.
- **No client attached.** Nothing is drawn. Threads keep running, and the configured OS notification transport still fires. `kk ls`, `kk status`, and `kk log` work from any terminal.
- **No caller client.** `kk switch` typed where no single client is focused moves no one and names `kk attach <thread>`. `kk switch --all-clients` is the explicit way to move every attached client.
- **A pane sized by another client.** The pane is drawn at the other client's size, cropped or with empty space, and its title says `sized elsewhere`. Typing in it claims it.
- **A pane that looks wrong.** The prefix key and then `r` repaints it from Rex's current screen. Whether the first paint can ever be wrong is an open gate (see [Native and custom surfaces](#native-and-custom-surfaces)).
- **The outer terminal cannot copy.** Scroll mode still reads history. Copy reports that the terminal did not accept it.
- **`kkd` unreachable.** Terminals stay usable. The sidebar and client bar say `kkd unreachable`, rows keep their last state with a mark that it is stale (may be out of date), and kiki verbs fail.
- **Rex server restarted.**
  - The [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) restores nothing, so every terminal group is gone.
  - Affected threads show `!` with their lifecycle label in the sidebar, the overlay, and `kk ls`, with the reason `TerminalMissing`, until [`kk repair`](../09-commands.md#kk-repair) restarts them.
  - No surface shows an agent state for a thread that has no ready [incarnation](../appendix-a-glossary.md#incarnation) (running agent [process](../appendix-a-glossary.md#ext-process)).
- **A role pane moved to another thread's terminal group.** The thread shows `!` with the reason [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved). The terminal view shows the group as Rex has it, so the moved pane appears as a user pane where it now sits. Kiki does not treat the new place as the truth.
- **A row too narrow** for the full [glyph](../appendix-a-glossary.md#ext-glyph) + name + status. The sidebar, the overlay, and the UI pane shorten the name with a single-character ellipsis (no multi-character `…` wrap). Collapsed-summary lines from [`kk log`](../09-commands.md#kk-log) follow the existing [CLI](../appendix-a-glossary.md#ext-cli) rules.

## Mouse

Mouse capture is on by default (`[ui] mouse_enabled = true`). The following events are honored in v1:

- click on a [thread sidebar](../appendix-a-glossary.md#thread-sidebar) row → switches this client to that [thread](../appendix-a-glossary.md#thread)
- click on a [pane](../appendix-a-glossary.md#ext-pane) in the [terminal view](../appendix-a-glossary.md#terminal-view) → focuses that pane
- click or scroll inside a pane whose program asked for mouse events → goes to that program
- scroll wheel on a pane whose program did not ask for mouse events → enters scroll mode and scrolls its history
- click on an [overlay](../appendix-a-glossary.md#overlay-tui) thread-list row → moves the cursor and dismisses any overlay toast issued by that row; the UI pane has no toast surface
- click on a UI pane row → moves the cursor
- click on a preview-tab letter (`t` / `d` / `c`) in the [preview pane](../appendix-a-glossary.md#preview-pane) header → switches preview mode, equivalent to pressing the corresponding key
- click on a toast pill, anywhere except the action label → dismisses that toast
  - notification [toasts](../appendix-a-glossary.md#toast) have no action label and dismiss on any click
  - actionable toasts dismiss everywhere except the labeled action
- click on a toast's named action label (actionable toasts only) → invokes the action and dismisses the toast on completion
- scroll wheel on a focused overlay region → scrolls that region

Drag-resize of panes, right-click context menus, and hover/motion-driven UI are explicitly **out of v1 scope**. Text selection by mouse inside the terminal view is also out of v1 scope; scroll mode's keys select and copy. Holding the outer terminal's own selection modifier still selects text there, as in any full-screen program.

If `[ui] mouse_enabled = false`, kiki's own [processes](../appendix-a-glossary.md#ext-process) do not request mouse capture and fall back to keyboard-only behavior.

## Configuration

[Configuration](../11-configuration.md#ui-keys) owns the key tables, types, defaults, and reload behavior. This section only names what the surfaces above read.

`[ui]` keys referenced by this spec:

- `prefix_key` (string, default `"ctrl+g"`): the [kiki client](../appendix-a-glossary.md#kiki-client)'s prefix key
- `sidebar` (bool, default `true`): whether a kiki client starts with the [thread sidebar](../appendix-a-glossary.md#thread-sidebar) shown
- `sidebar_width` (int, default `34`): the thread sidebar's width in columns
- `ui_pane` (bool, default `false`): whether the UI [pane](../appendix-a-glossary.md#ext-pane) is provisioned
- `ui_pane_width` (int, default `32`): the UI pane's width in columns
- `shell_pane` (bool, default `true`)
- `shell_pane_position` (string, default `"below"`)
- `shell_pane_size_pct` (int, default `25`)
- `mouse_enabled` (bool, default `true`)
- `overlay_min_cols` (int, default `80`)
- `toast_ttl_ms` (int, default `4000`)
- `theme` (string, default `"soft-dark"`)

All `[ui]` keys are personal preference. They are valid in user and per-thread config. They are invalid in repo-shared config, where kiki warns about them and ignores them. (See [Configuration · Precedence](../11-configuration.md#precedence) for these layers.) Reload behavior:

- `prefix_key`, `sidebar`, `sidebar_width`, `mouse_enabled`, `toast_ttl_ms`, and `theme` are cosmetic and hot-reload (they take effect without a restart). `theme` styles kiki's own surfaces. Colors inside a pane are the program's.
- `overlay_min_cols` takes effect at the next [overlay](../appendix-a-glossary.md#overlay-tui) open.
- `ui_pane`, `ui_pane_width`, `shell_pane`, `shell_pane_position`, and `shell_pane_size_pct` take effect the next time a [terminal group](../appendix-a-glossary.md#terminal-group) is provisioned: `kk new`, `kk reopen`, or a `kk repair` terminal restart. They do not reshape a live terminal group, and `kk switch` never applies them.

Outside `[ui]`:

- `[notifications] os_provider` selects the attention transport; see [Notifications outside the client](#notifications-outside-the-client).
- `[terminal] rex_bin` names the [Rex](../appendix-a-glossary.md#rex) executable (see [Terminal keys](../11-configuration.md#terminal-keys)).
- `[paths] rex_dir` (see [Path keys](../11-configuration.md#path-keys)) holds the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s [socket](../appendix-a-glossary.md#ext-unix-socket), its state, and kiki's generated Rex configuration file.
  - [`kkd`](../appendix-a-glossary.md#kkd) regenerates that file before every server start. In v1 it defines no key bindings and no rules.
  - `kkd` always starts the server with session restore turned off, so it never brings back old [Rex sessions](../appendix-a-glossary.md#rex-session).
  - That file is kiki's. The user's own Rex configuration is never read or changed.
