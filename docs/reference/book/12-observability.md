# Observability

Observability means how you find out what kiki is doing and what it needs from you.

kiki should make important state visible without turning every event into an interruption. The system has four observability surfaces:

- command output, for explicit inspection. Every read command can print [JSON](appendix-a-glossary.md#ext-json) for a script, and [`kk events`](09-commands.md#kk-events) prints changes as they happen (see [Observing a headless host](#observing-a-headless-host));
- [durable](appendix-a-glossary.md#ext-durable) lifecycle, cascade, and audit state, for diagnosis;
- notifications for [acceptance-slice](appendix-a-glossary.md#acceptance-slice) events that need attention: OS-native, a [toast](appendix-a-glossary.md#toast) in each attached [kiki client](appendix-a-glossary.md#kiki-client), or a program you configure;
- the kiki client's [thread sidebar](appendix-a-glossary.md#thread-sidebar), which lists the threads of every registered repo.

Some terms used here:

- A [thread](appendix-a-glossary.md#thread) is one line of work with its own [agent](appendix-a-glossary.md#ext-agent), files, and terminals.
- A [terminal group](appendix-a-glossary.md#terminal-group) is the set of terminals that belongs to one thread.
- [Rex](appendix-a-glossary.md#rex) is the [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer) that hosts those terminals.
- The kiki client is the full-screen terminal screen that `kk attach` opens. It shows a thread's terminals and the thread sidebar.
- A toast is a small message that pops up briefly and then goes away.
- A [cascade](appendix-a-glossary.md#cascade-reconciliation) is kiki updating a thread after the work it builds on has changed.
- "Durable" state is state kiki has saved to its database, so it survives a restart.

The thread sidebar, the deferred [overlay](appendix-a-glossary.md#overlay-tui), and the optional [`ui` pane](appendix-a-glossary.md#ui-role-pane) all show the same durable state. They never become new authorities, meaning new sources of truth.

None of those three views is required. kiki runs [headless](appendix-a-glossary.md#headless): with no kiki client attached, no [Rex app](appendix-a-glossary.md#rex-app), no overlay, and no desktop session. Anything a view shows is also available from a command. [Observing a headless host](#observing-a-headless-host) says how.

[Audit logs](appendix-a-glossary.md#ext-audit-log) are separate. They answer what happened and who invoked it. [Notifications](#notification-transport) answer what needs the human right now.

## Attention events

An [attention event](appendix-a-glossary.md#attention-event) is something that happened in a [thread](appendix-a-glossary.md#thread) that a person may need to know about. The table lists each event, the tier it ships in, and what kiki does about it by default.

The scope ledger in [Orientation](01-orientation.md#v1-contract) decides which events are in the [acceptance slice](appendix-a-glossary.md#acceptance-slice). They are:

- a blocked or crashed [agent](appendix-a-glossary.md#ext-agent);
- a [conflicted](appendix-a-glossary.md#ext-conflict) [cascade](appendix-a-glossary.md#cascade-reconciliation);
- an exhausted delivery;
- a followed parent abandoned;
- a failed lifecycle operation;
- a [projection issue](appendix-a-glossary.md#projection-issue).

The rest of the vocabulary is [v1.x](appendix-a-glossary.md#v1-x-polish), except where the table says otherwise.

The default notification vocabulary is:

| Event                                                                                                                      | Tier             | Default level | What kiki does                                                                                                                                                                                                  |
| -------------------------------------------------------------------------------------------------------------------------- | ---------------- | ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Agent hit a [permission prompt](#detecting-a-permission-prompt)                                                            | acceptance slice | `loud`        | Notification; mark the agent `blocked` until acknowledged. Needs the [adapter](appendix-a-glossary.md#ext-adapter) proof described below                                                                        |
| Agent crashed                                                                                                              | acceptance slice | `loud`        | Notification; mark the agent `blocked`. [`kk repair`](09-commands.md#kk-repair) offers [`restart-agent`](appendix-a-glossary.md#restart-agent)                                                                  |
| Cascade reconciliation exposed textual conflicts                                                                           | acceptance slice | `loud`        | Notification; mark the cascade `conflicted`                                                                                                                                                                     |
| Lifecycle operation failed                                                                                                 | acceptance slice | `loud`        | Notification; the thread shows its failed state ([`CreateFailed`](appendix-a-glossary.md#thread-lifecycle-states), `CloseFailed`, a failed reopen or restart)                                                   |
| Projection issue opened                                                                                                    | acceptance slice | `loud`        | Notification; the thread shows [`ProjectionDiverged`](appendix-a-glossary.md#projection-divergence) with the reason, and points to `kk repair`                                                                  |
| Delivery attempts exhausted                                                                                                | acceptance slice | `loud`        | Notification; the agent stays [hard-paused](appendix-a-glossary.md#hard-pause) until [`retry-delivery`](appendix-a-glossary.md#retry-delivery) or [`discard-delivery`](appendix-a-glossary.md#discard-delivery) |
| Follows parent abandoned                                                                                                   | acceptance slice | `loud`        | Notification and warning; the child shows [topology](appendix-a-glossary.md#ext-topology) divergence, and an explicit lifecycle decision is required                                                            |
| Agent reports [goal complete](13-architecture/harness-adapter.md#agent-display-states)                                     | acceptance slice | `soft`        | Status mark ([`finished`](appendix-a-glossary.md#agent-display-states)), plus a [toast](appendix-a-glossary.md#toast) in each attached [kiki client](appendix-a-glossary.md#kiki-client)                        |
| Follows parent merged                                                                                                      | v1.x             | `loud`        | Notification once remote merge observation ships; warning if reconciliation or detach fails                                                                                                                     |
| PR check failed                                                                                                            | v1.x             | `loud`        | Notification and warning once GitHub [polling](appendix-a-glossary.md#ext-polling) ships                                                                                                                        |
| External branch [force-push](appendix-a-glossary.md#ext-force-push) detected                                               | v1.x             | `loud`        | Warning; explicit reconciliation required once remote observation ships                                                                                                                                         |
| Agent silent beyond the silence threshold                                                                                  | v1.x             | `silent`      | Dim status only; never `blocked`. The threshold is a deferred [`[notifications]`](11-configuration.md#event-keys) key                                                                                           |
| [Auto-rename](appendix-a-glossary.md#auto-rename) or [auto-describe](appendix-a-glossary.md#auto-describe) write completed | v1.x             | `silent`      | No notification; visible in audit once metadata execution ships                                                                                                                                                 |

In the table, a "follows parent" is the thread that another thread [follows](appendix-a-glossary.md#follows) (tracks). A PR is a GitHub [pull request](https://docs.github.com/en/pull-requests).

Some notes on the rows:

- **Projection issue.** One case is quiet. A closed thread's [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) issue is common after a squash-merged pull request. It is reported on `kk ls --all` and `kk repair`, and it is not a loud attention event.
- **Exhausted delivery.** See [exhausted intent](appendix-a-glossary.md#exhausted-intent).
- **Follows parent abandoned.** The parent's [live head](appendix-a-glossary.md#live-head) or [owned revisions](appendix-a-glossary.md#owned-stack) were abandoned locally. Kiki sees this in [jj](appendix-a-glossary.md#ext-jj)'s [operation log](appendix-a-glossary.md#ext-operation-log), so the event needs no remote polling.
- **Acceptance-slice list.** The acceptance-slice rows match the scope ledger in [Orientation](01-orientation.md#v1-contract): the events listed above, plus goal complete at `soft`.
- **Goal complete.** At `soft`, the event is a status mark plus a toast in each attached kiki client. No OS notification is sent.

These defaults are configurable under `[notifications]`. [Configuration](11-configuration.md#notification-keys) owns the key for each event and the table of what `loud`, `soft`, and `silent` do on each surface.

### Detecting a permission prompt

Kiki cannot see a permission prompt by looking at the terminal. It learns of one only from the [harness](appendix-a-glossary.md#harness).

- The harness adapter must declare the capability `attention_events`. The capability names the harness event that fires when the [agent](appendix-a-glossary.md#ext-agent) waits on a permission prompt.
- The capability counts only after a [proof step](13-architecture/harness-adapter.md#the-permission-prompt-signal) shows that the named event fires for a real prompt.
- For a harness without that proof, permission-prompt detection is [v1.x](appendix-a-glossary.md#v1-x-polish). Kiki then raises no "permission prompt" event for that harness.
- Crash detection does not depend on this. A harness that exits or crashes under a live [launcher](appendix-a-glossary.md#pane-launcher) still shows `blocked`, on every harness.

See [Harness adapter](13-architecture/harness-adapter.md#capabilities).

### Permission prompts when no human is present

A permission prompt is the [harness](appendix-a-glossary.md#harness)'s own question, such as "may I run this command?". It is not a kiki approval, and the two never mix.

- Kiki never answers a harness's permission prompt. No kiki setting, approval, or [automation policy](appendix-a-glossary.md#automation-policy) rule answers one. The policy approves kiki's own operations only.
- On a host with no human, the operator decides ahead of time what the [agent](appendix-a-glossary.md#ext-agent) may do. They do that in the harness's own permission settings, so that the agent does not stop to ask.
- If a prompt appears anyway, the agent waits. Where the [adapter](appendix-a-glossary.md#ext-adapter) proves `attention_events`, the "permission prompt" event fires, the agent shows `blocked`, and the event appears in [`kk events`](09-commands.md#kk-events). With the [`command` provider](#choosing-a-provider) set, the operator's program is told too.
- A person can answer later. They connect to the host over [SSH](appendix-a-glossary.md#ext-ssh), run [`kk attach`](09-commands.md#kk-attach), and answer the prompt in the agent's [pane](appendix-a-glossary.md#ext-pane).

## Notification transport

The transport is the channel kiki uses to put a notification in front of you.

Every attention event is written to [`thread_events`](13-architecture/schema.md#thread-events), where [`kk events`](09-commands.md#kk-events) reads it. Beyond that record, kiki has two ways to get your attention:

- **A toast in each attached [kiki client](appendix-a-glossary.md#kiki-client).** The client draws the toast itself. [Rex](appendix-a-glossary.md#rex) has no toast [API](appendix-a-glossary.md#ext-api), and kiki sends nothing to Rex or to a [Rex app](appendix-a-glossary.md#rex-app) for this.
- **The configured transport**, `[notifications] os_provider`: an OS-native notification, or a program that kiki runs for each event. Stage 2 of the [build sequence](15-build-sequencing.md) adds the program form, for hosts with no desktop.

Once the [overlay](appendix-a-glossary.md#overlay-tui) ships, it draws [toasts](appendix-a-glossary.md#toast) too (see [Interface](10-interface/spec.md#toasts)). The [thread sidebar](appendix-a-glossary.md#thread-sidebar) and the optional [`ui`](appendix-a-glossary.md#ui-role-pane) [pane](appendix-a-glossary.md#ext-pane) stay passive: they only draw state.

- They reflect lifecycle and [cascade](appendix-a-glossary.md#cascade-reconciliation) changes.
- They never host kiki toasts or toast actions.

If no kiki client is attached and no overlay is open, a `loud` [attention event](appendix-a-glossary.md#attention-event) still uses the configured transport. A `soft` event then shows only its status mark.

### Choosing a provider

The cross-platform default is the `notify-rust` crate, a [Rust](https://www.rust-lang.org/) library for desktop notifications. On macOS, `notify-rust` requires a [signed](https://en.wikipedia.org/wiki/Code_signing) application bundle. So on macOS kiki falls back to running the command `osascript -e 'display notification ...'`. (`osascript` is the macOS command that runs [AppleScript](https://en.wikipedia.org/wiki/AppleScript).)

The transport is configurable under `[notifications]`:

- `os_provider`: `auto | notify-rust | osascript | command | off` (default `auto`).
- `auto` depends on whether the host has a desktop session: a logged-in graphical session where the operating system can draw a notification.
  - With a desktop session, it resolves to `notify-rust` on Linux and to `osascript` on macOS.
  - With no desktop session, it resolves to `command` when `[notifications] command` is set, and to `off` otherwise.
- `command` runs a program you name in `[notifications] command`, once for each `loud` event.
  - [`kkd`](appendix-a-glossary.md#kkd) writes the event to the program's [standard input](appendix-a-glossary.md#ext-standard-streams) as [JSON](appendix-a-glossary.md#ext-json).
  - `kkd` gives the program a short time to finish and never retries. A failed run loses that one notification and nothing else: the [durable](appendix-a-glossary.md#ext-durable) state and `kk events` still carry the event.
  - It is the provider for a host with no desktop and no attached client. The program can post to a chat channel, page someone, or write to a log collector.
  - Only the user config file can set the program, because the key makes `kkd` run it.
  - A run of the program is not a record and not an action, in the same way a [toast](appendix-a-glossary.md#toast) is not.
  - [Configuration](11-configuration.md#the-command-provider) owns the key and its exact rules.
- `off` disables notifications through this transport entirely. An attached [kiki client](appendix-a-glossary.md#kiki-client) still draws its toast.

### Limits of a toast

A [toast](appendix-a-glossary.md#toast) in a [kiki client](appendix-a-glossary.md#kiki-client) has these semantics, and kiki does not present it as more:

- **About a [thread](appendix-a-glossary.md#thread), not a caller.** Every attached client draws the toast, whichever thread it is showing.
  - Kiki-originated [attention events](appendix-a-glossary.md#attention-event) are about a thread, not about whoever ran a command, so this is acceptable.
  - The toast text names the thread.
- **Best-effort.**
  - With no client attached, nothing is shown.
  - Kiki does not queue a toast for a client that attaches later, and does not retry it. It also does not fall back to another provider for a toast that was not shown.
- **Not a record.** A shown toast proves nothing about delivery to a human.
  - The thread's [durable](appendix-a-glossary.md#ext-durable) state, its blocked mark, [cascade](appendix-a-glossary.md#cascade-reconciliation) state, or [projection issue](appendix-a-glossary.md#projection-issue), is what persists.
  - `kk status`, `kk ls`, and `kk events` show that state whether or not any toast appeared.
- **Not an action.** A toast in a kiki client carries no approval and no authority. Acting on the event goes through the ordinary command and approval flow.

### Per-event behavior

Per-event behavior (`loud | soft | silent`) is independent of transport. It is configured per-event under `[notifications]`.

- `loud` sends the event through the configured transport, shows a [toast](appendix-a-glossary.md#toast), and sets the status mark.
- `soft` shows a toast and sets the status mark. It sends nothing through the transport.
- `silent` sets the status mark only.

The status mark is [durable](appendix-a-glossary.md#ext-durable) state, so no level turns it off. See [Configuration](11-configuration.md#notification-keys) for the full table.

## Observing a headless host

A [headless](appendix-a-glossary.md#headless) host is a machine where kiki runs with no UI attached, and often with no person present. A build server and a cloud machine reached only over [SSH](appendix-a-glossary.md#ext-ssh) are examples. Often no [kiki client](appendix-a-glossary.md#kiki-client) is attached, so there is no sidebar to glance at, and there is no desktop to show a notification. Everything kiki knows is still reachable from the command line.

[Commands](09-commands.md) owns each command named here. This section says what each one is for.

- **Read state with `--json`.** Every read command takes `--json`: [`kk ls`](09-commands.md#kk-ls), [`kk status`](09-commands.md#kk-status), [`kk log`](09-commands.md#kk-log), [`kk thread audit`](09-commands.md#kk-audit), [`kk automation status`](09-commands.md#kk-automation-status), and the rest. Every other command takes it for its final result, for example [`kk new`](09-commands.md#kk-new), [`kk close`](09-commands.md#kk-close), and [`kk repair`](09-commands.md#kk-repair). The flag changes only how the output is drawn. It never changes what the command does. See [Output for scripts](09-commands.md#output-for-scripts).
- **Follow changes with [`kk events`](09-commands.md#kk-events).** It prints the [daemon](appendix-a-glossary.md#ext-daemon)'s [event stream](appendix-a-glossary.md#ext-event-stream): state changes, [attention events](appendix-a-glossary.md#attention-event), and [cascade](appendix-a-glossary.md#cascade-reconciliation) progress.
  - `--thread <t>` follows one [thread](appendix-a-glossary.md#thread). Without it, the command follows the whole repo.
  - `--follow` keeps the stream open.
  - [`--since <cursor>`](appendix-a-glossary.md#ext-cursor) starts after an event the script already saw, so a script that reconnects misses nothing.
  - `--json` prints one [JSON](appendix-a-glossary.md#ext-json) object per event.
- **Block until something happens with [`kk wait`](09-commands.md#kk-wait).** `kk wait [<thread>] --for <state>` returns when the thread reaches the named state: [`quiescent`](appendix-a-glossary.md#agent-quiescence), `goal-complete`, `blocked`, `conflicted`, `closed`, or [`issue`](appendix-a-glossary.md#projection-issue). `--timeout <dur>` sets how long to wait. `kk wait` ships in Stage 2 of the [build sequence](15-build-sequencing.md); the other commands here are Stage 1.
- **Branch on the exit code.** Every [`kk`](appendix-a-glossary.md#kk) command ends with one of a small, fixed set of [exit codes](09-commands.md#exit-codes), so a script can tell what happened without reading text:

  | Code | Meaning                                       |
  | ---- | --------------------------------------------- |
  | `0`  | success                                       |
  | `1`  | the operation failed                          |
  | `2`  | usage error                                   |
  | `3`  | an approval was needed and none was available |
  | `4`  | refused by a precondition or a safety proof   |
  | `5`  | the daemon is unreachable or not installed    |
  | `6`  | [timeout](appendix-a-glossary.md#ext-timeout) |

  Code `3` is the one a headless operator meets first. It means no person was there to confirm and no activated [automation policy](appendix-a-glossary.md#automation-policy) rule allowed the plan. The message names the operation, the plan's [risk labels](appendix-a-glossary.md#risk-label), and the reason.

- **Get told with the `command` provider.** A `loud` attention event can run a program of yours. See [Choosing a provider](#choosing-a-provider).

`kk` never asks a question when it has no terminal. Where it would have prompted, it fails and names the flag that answers the question.

A typical script puts these together: `kk new` with a prompt, then `kk wait --for goal-complete`, then `kk status --json` to read the result, then `kk close`. The approvals in that script come from the activated policy; see [Configuration · Automation keys](11-configuration.md#automation-keys).

## Runtime label

The [runtime label](appendix-a-glossary.md#runtime-label) is the one thing kiki publishes to [Rex](appendix-a-glossary.md#rex) for display. Rex lets a client set a label on a [session and on a block](13-architecture/terminal-runtime.md#topology) (Rex's word for one terminal). Kiki uses that so a person who looks at the [dedicated server](appendix-a-glossary.md#dedicated-rex-server) with a `rex` command or a [Rex app](appendix-a-glossary.md#rex-app) can tell which [Rex session](appendix-a-glossary.md#rex-session) belongs to which [thread](appendix-a-glossary.md#thread).

The label is not kiki's [thread list](appendix-a-glossary.md#thread-list). That is the [kiki client](appendix-a-glossary.md#kiki-client)'s [thread sidebar](#the-thread-sidebar-is-drawn-by-the-kiki-client), described below.

### What kiki publishes

- **The session label ([acceptance slice](appendix-a-glossary.md#acceptance-slice)).** [`kkd`](appendix-a-glossary.md#kkd), kiki's background [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>), publishes one label per [terminal group](appendix-a-glossary.md#terminal-group), on its [Rex](appendix-a-glossary.md#rex) session. The label holds the repo directory name, the [thread](appendix-a-glossary.md#thread)'s [display name](appendix-a-glossary.md#display-name), and a short [provisioning tag](appendix-a-glossary.md#provisioning-tag).
- **The block labels (acceptance slice).** Each [role pane](appendix-a-glossary.md#role-pane)'s block is labelled with its role name: `agent`, `shell`, or [`ui`](appendix-a-glossary.md#ui-role-pane).
- **Nothing else.** Kiki publishes no state words, no status, and no notices to Rex. The earlier design published state tokens into the runtime's own sidebar; there are none now. Kiki also prints no status [escape sequences](appendix-a-glossary.md#ext-escape-code) in v1.

### Rules for publishing

- **Only to bound groups.** Kiki publishes only to a [terminal group](appendix-a-glossary.md#terminal-group) with a current [binding](appendix-a-glossary.md#terminal-binding) (kiki's record tying the group to a [thread](appendix-a-glossary.md#thread)). An [unbound container](appendix-a-glossary.md#unbound-container) or a [remnant container](appendix-a-glossary.md#remnant-container) keeps whatever label it had and receives nothing from kiki.
- **One-way.** Publishing is one-way. Kiki never reads a label back, and nothing a user or another process writes into one changes kiki's state.
  - Any process on the server's [socket](appendix-a-glossary.md#ext-unix-socket) can change a label.
  - Two [Rex](appendix-a-glossary.md#rex) sessions may carry the same label (measured). A label is a hint for people and never identifies a thread.
  - [`kkd`](appendix-a-glossary.md#kkd) republishes the labels after each state change, on every display-name change, and after every [resync](13-architecture/terminal-runtime.md#observation-and-presentation) (each time it gets back in step with the server). So an overwritten or lost value is put right.
- **Rex's own indicators are only hints.** Rex keeps a program status for each terminal, and any program in the terminal can set it (measured). A [Rex app](appendix-a-glossary.md#rex-app) may show that status, or an [agent](appendix-a-glossary.md#ext-agent) state of its own.
  - It is not kiki's [agent display state](appendix-a-glossary.md#agent-display-states), and the two can disagree.
  - Kiki never reads it as its own state.
  - Kiki's commands are the ones backed by [durable](appendix-a-glossary.md#ext-durable) state.
- **A label is not proof.** A labelled [Rex session](appendix-a-glossary.md#rex-session) is not evidence that a thread is `Active`.
  - Rex keeps a session, with no windows, after its last program exits. Such a session can still carry kiki's label while its thread is [`ProjectionDiverged { reason: TerminalMissing }`](appendix-a-glossary.md#projection-divergence).
  - `kk ls` and the attention notification carry the state until a [repair plan](appendix-a-glossary.md#repair-plan) binds a terminal group again.

### The thread sidebar is drawn by the kiki client

The [thread sidebar](appendix-a-glossary.md#thread-sidebar) is the ambient cross-repo view of [threads](appendix-a-glossary.md#thread). It is a region of the [kiki client](appendix-a-glossary.md#kiki-client), and the client draws it. It does not come from [Rex](appendix-a-glossary.md#rex).

- The client reads its rows from [`kkd`](appendix-a-glossary.md#kkd)'s [repo-summary data](13-architecture/grpc.md#repo-summaries), the same data `kk ls` prints. So a thread has a row even when its [terminal group](appendix-a-glossary.md#terminal-group) is missing.
- In the [acceptance slice](appendix-a-glossary.md#acceptance-slice) a row shows the thread's name. The state [glyphs](appendix-a-glossary.md#ext-glyph) on a row are [v1.x](appendix-a-glossary.md#v1-x-polish). An unacknowledged attention event then shows through the [agent display state](appendix-a-glossary.md#agent-display-states) `blocked`.
- The user can hide the sidebar, and it exists only while a client is attached. So no [attention event](appendix-a-glossary.md#attention-event) relies on it alone.
- [Interface](10-interface/spec.md#thread-sidebar) owns its layout and keys. `[ui] sidebar` and `[ui] sidebar_width` configure it (see [Configuration](11-configuration.md#ui-keys)).

The sidebar renders what `kkd` already made [durable](appendix-a-glossary.md#ext-durable). An attention event that fails to appear there is a presentation fault, never a lost event.

## CI and PR comments

[CI](appendix-a-glossary.md#ext-ci) is [continuous integration](https://en.wikipedia.org/wiki/Continuous_integration): the automated checks that run on a [pull request](https://docs.github.com/en/pull-requests) (PR).

CI and PR comment observation are deferred [v1.x](appendix-a-glossary.md#v1-x-polish) surfaces. CI status changes on a PR are informational. kiki surfaces them once [polling](appendix-a-glossary.md#ext-polling) ships. It does not automatically attempt fixes.

PR review comments later become visible through [`kk thread comments`](09-commands.md#kk-thread-comments) and an [overlay](appendix-a-glossary.md#overlay-tui) preview. They remain read-only GitHub data. Feeding review comments into an [agent](appendix-a-glossary.md#ext-agent) as task context is future work.

## Parent lifecycle events

A [thread](appendix-a-glossary.md#thread) can [follow](appendix-a-glossary.md#follows) a parent thread, which means it builds on the parent's work. This section says what kiki does when the parent changes.

### The parent's head advances

In the [acceptance slice](appendix-a-glossary.md#acceptance-slice), when a parent [thread](appendix-a-glossary.md#thread)'s head advances, kiki creates a [`ParentAdvance`](appendix-a-glossary.md#parentadvance) reconciliation targeting the exact [recorded commit](appendix-a-glossary.md#ext-commit). [Rebase](appendix-a-glossary.md#ext-rebase) and [workspace](appendix-a-glossary.md#workspace) [materialization](appendix-a-glossary.md#materialization) occur only at the child's [safe boundary](appendix-a-glossary.md#safe-boundary): a point where changing the child's files cannot [race](appendix-a-glossary.md#ext-race-condition) its [agent](appendix-a-glossary.md#ext-agent).

### The parent is merged

Once GitHub [polling](appendix-a-glossary.md#ext-polling) ships, a [merged parent](05-cascade.md#parent-merged) creates the same shape of [intent](appendix-a-glossary.md#sync-intent), targeting the exact merged default-branch commit. Local reconciliation may complete at the [safe boundary](appendix-a-glossary.md#safe-boundary).

Remote [force-push](appendix-a-glossary.md#ext-force-push) (overwriting the branch on the remote) and PR-base mutation (changing which branch the PR merges into), however, remain a named pending plan. They wait for a separate one-shot approval of that exact plan. A human gives it through the [two-phase](appendix-a-glossary.md#ext-two-phase) [foreground approval flow](09-commands.md#foreground-approval-flow). An activated [automation policy](04-authority.md#automation-policy) rule that covers the plan can give it in the human's place. The child detaches only after the approved remote updates succeed.

### The parent's bookmark or revisions go away

Deleting or moving only a parent's checkpoint [bookmark](appendix-a-glossary.md#bookmark) creates a [projection-repair condition](03-threads.md#projection-divergence-and-repair). It does not change the pinned [follows edge](appendix-a-glossary.md#follows-edge): the recorded parent-child link.

If the parent's [live head](appendix-a-glossary.md#live-head) or owned revisions are abandoned, kiki shows [topology](appendix-a-glossary.md#ext-topology) [divergence](appendix-a-glossary.md#topologydiverged) and waits for an explicit decision. A person makes it, or an operator's script does through the same commands. It does not guess a new head or parent.

## Audit

The audit record is kiki's log of every attempt to call its [daemon](appendix-a-glossary.md#ext-daemon) that kiki can parse, and what happened to each one.

kiki inserts every parseable daemon transport attempt (each request that reaches `kkd` and that it can read) into exactly one authoritative [SQLite](https://www.sqlite.org/) audit table. Each row records:

- request id;
- timestamp;
- method or path;
- [credential](appendix-a-glossary.md#ext-credential) and approval identity when identifiable;
- [declared scope](04-authority.md#credential-and-capability-classes);
- compact argument summary;
- outcome.

An approval that came from the [automation policy](appendix-a-glossary.md#automation-policy) is marked as such. A [`PolicyApproval`](appendix-a-glossary.md#policy-approval) is the approval [`kkd`](appendix-a-glossary.md#kkd) issues when an activated policy rule allows a plan, in place of a human's confirmation. Each one writes an [audit row](appendix-a-glossary.md#ext-audit-log) that also records:

- the name of the rule that allowed the plan;
- the [digest](appendix-a-glossary.md#ext-hash) of the active policy;
- the [principal](appendix-a-glossary.md#ext-principal): who asked, as the policy saw them;
- the operation;
- the plan's [risk labels](appendix-a-glossary.md#risk-label).

So an audit reader can always tell a human's approval from a rule's, and can tell which rule and which version of the policy it was. [Authority](04-authority.md#policyapproval) owns the capability.

### Which table a row goes to

[Unregister](09-commands.md#repo-registry) and calls blocked by its fence (the block on new work for a repo being removed) use `user_audit_log`. For other calls, once a valid target repo is resolved, the authoritative row belongs to that repo database's [`audit_log`](13-architecture/schema.md#publishing-config-credentials-and-approvals). Some requests belong to the [per-user database](13-architecture/schema.md#tables)'s `user_audit_log` instead:

- [bootstrap](04-authority.md#admin) and [approval-presenter](appendix-a-glossary.md#approvalpresenter) enrollment;
- [automation policy](appendix-a-glossary.md#automation-policy) activation ([`kk automation apply`](09-commands.md#kk-automation-apply)) and revoke;
- [automation credential](appendix-a-glossary.md#automation-credential) create, rotate, and revoke;
- registry-wide calls;
- registration before a repo exists;
- unknown-repo targets;
- failures before repo resolution.

kiki represents an unidentified caller with empty (null) credential/approval ids and a safe [fingerprint](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of the identity that caller presented, never raw [credential](appendix-a-glossary.md#ext-credential) bytes. A request is not mirrored across the two tables.

### Reading and trusting the tables

The table is [append-only](https://en.wikipedia.org/wiki/Append-only) through the [daemon](appendix-a-glossary.md#ext-daemon) [API](appendix-a-glossary.md#ext-api): rows can be added but not changed. Even so, kiki does not claim it is tamper-proof against a [process](appendix-a-glossary.md#ext-process) running as the same user (same [UID](https://en.wikipedia.org/wiki/User_identifier)).

- Reading a [thread](appendix-a-glossary.md#thread)'s own non-sensitive slice uses [thread-scoped authority](appendix-a-glossary.md#threadscoped-credential).
- Repo-wide, cross-thread, or detailed-argument reads require a method-bound one-shot approval (good for one method, once). That is a [human approval](appendix-a-glossary.md#human-approval), or a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) from an activated rule that lists the `audit-log` or `sensitive-read` operation.

Audit entries are operational records, not [transcript](appendix-a-glossary.md#thread-transcript) entries. A future export command may produce [JSONL](https://jsonlines.org/), but an exported file is never a second authority.

### Commands

`kk thread audit` renders the redacted current-thread slice. `kk audit log` queries a repo or the user-level log that belongs to no one repo (`user_audit_log`). It is approval-gated because it crosses [threads](appendix-a-glossary.md#thread) or exposes detailed arguments. [Commands](09-commands.md#kk-audit) owns the exact flags and output.
