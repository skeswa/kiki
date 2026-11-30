# Harness adapter

A [harness](../appendix-a-glossary.md#harness) is an [agent](../appendix-a-glossary.md#ext-agent) runtime: the program that runs a coding agent, such as [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) or [Codex](https://github.com/openai/codex). The [harness adapter](../appendix-a-glossary.md#ext-adapter) is the seam (the meeting point in the code) between [`kkd`](../appendix-a-glossary.md#kkd) (kiki's background program) and an agent runtime.

- v1 ships two adapters: `claude-code` and `codex`. Other harnesses are deferred.
- The seam lets the [cascade](../appendix-a-glossary.md#cascade-reconciliation) orchestrator (the part of `kkd` that carries parent changes to child threads) work the same way with every harness. Both v1 adapters satisfy the same [trait](../appendix-a-glossary.md#ext-rust) pair, prove the same capabilities, and speak the same delivery protocol.
- The adapters differ only in how each proves its boundaries. (A boundary here is a point where one [tool batch](../appendix-a-glossary.md#tool-batch) has ended and kiki can act.)
- Those proofs are per adapter/version: each adapter needs its own proof for each harness version. They are never assumed from the other harness's behavior.

## Trait pair

A [trait](https://doc.rust-lang.org/book/ch10-02-traits.html) is [Rust](../appendix-a-glossary.md#ext-rust)'s way to describe a set of functions that a type must provide.

```
trait Harness {
    fn name(&self) -> &str;
    fn capabilities(&self) -> Capabilities;
    fn launch_spec(&self, opts: SpawnOpts) -> Result<LaunchSpec>;
    fn audit_exclusivity(&self, spec: &LaunchSpec) -> Result<ExclusivityProof>;
    fn map_event(&self, event: &HookEvent) -> Result<BoundaryIdentity>;
    fn delivery_receipt(&self, session: &HarnessSessionId, batch: &ToolBatchId) -> Result<ReceiptOutcome>;
    fn status_inputs(&self, event: &HookEvent) -> Vec<StatusInput>;
}

// A `kkd` type. It is not part of `kiki-core`.
struct RunningAgent {
    thread_id: ThreadId,
    agent_session_id: AgentSessionId,
    harness_session_id: HarnessSessionId,
    process: ProcessIdentity,
    launcher: ProcessIdentity,
}

impl RunningAgent {
    fn enqueue_context(&self, msg: ContextMessage) -> Result<()>;
    fn restart_with_message(&self, msg: String) -> Result<()>;
    fn terminate(&self) -> Result<()>;
    fn status(&self) -> AgentStatus;
}
```

### What each part is for

The `Harness` [trait](../appendix-a-glossary.md#ext-rust) lives in [`kiki-core`](crates.md#why-four-crates). It does no I/O (input or output, such as file or network access) of its own beyond reading the [harness](../appendix-a-glossary.md#harness)'s files. Its methods are:

- **`launch_spec`** turns [spawn](../appendix-a-glossary.md#ext-fork) options into the exact command to run (see the next section).
- **`audit_exclusivity`** reads the effective settings of one planned launch (the settings that will really apply). It proves that kiki's [hook](../appendix-a-glossary.md#ext-hook) is the only matching pre-tool hook, or it fails. See [Exclusive hook boundary](#exclusive-hook-boundary-and-settings-ownership).
- **`map_event`** maps one harness hook event onto kiki's protocol terms. It returns the [incarnation](../appendix-a-glossary.md#incarnation), the [model turn](../appendix-a-glossary.md#model-turn) identity, and the [tool batch](../appendix-a-glossary.md#tool-batch) identity. It also says which protocol entry point the event is: session start, [`PreToolUse`](../appendix-a-glossary.md#pretooluse), `PostToolBatch`, or turn completion. An event the [adapter](../appendix-a-glossary.md#ext-adapter) cannot map with proof returns an error, and the caller treats the batch as [unknown](#the-admission-cache).
- **`delivery_receipt`** reads the harness result for a blocked call. It matches the saved bytes and identifies the conversation that received them. Every adapter that uses [soft delivery](../appendix-a-glossary.md#soft-pause) (delivery inside the running process) must prove this capability.
- **`status_inputs`** turns a harness event into the facts that feed [`AgentStatus`](../appendix-a-glossary.md#agentstatus) and the display states: a turn started, a turn completed, or an [attention event](../appendix-a-glossary.md#attention-event) such as a permission prompt.

`HookEvent`, `BoundaryIdentity`, `ExclusivityProof`, `ReceiptOutcome`, and `StatusInput` are this chapter's names for those inputs and results.

`RunningAgent` is a [`kkd`](../appendix-a-glossary.md#kkd) type, not a `kiki-core` type. It needs the database, the [pane launcher](../appendix-a-glossary.md#pane-launcher)'s stream, and [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor), and `kiki-core` does no I/O.

### The adapter never starts a process

The [adapter](../appendix-a-glossary.md#ext-adapter) never starts a [process](../appendix-a-glossary.md#ext-process).

- `launch_spec` resolves the options into a [`LaunchSpec`](../appendix-a-glossary.md#launch-specification): [argv](../appendix-a-glossary.md#ext-argv) (the command line), environment, [working directory](../appendix-a-glossary.md#ext-working-directory), and settings paths.
- [`kkd`](../appendix-a-glossary.md#kkd) calls it.
- The `agent` [pane launcher](../appendix-a-glossary.md#pane-launcher) receives the result through its [gate](../appendix-a-glossary.md#launch-gate) and executes exactly that.
- `RunningAgent` is `kkd`'s handle for one [incarnation](../appendix-a-glossary.md#runtime-agent-incarnation) (one run of a [harness](../appendix-a-glossary.md#harness) process), built from recorded identities. It is not a child-process object owned by the adapter.

### Two session ids

- `agent_session_id` identifies one [process](../appendix-a-glossary.md#ext-process) that kiki manages, called an [incarnation](../appendix-a-glossary.md#incarnation). It changes on every restart.
  - It is the same value the protocol calls `incarnation_id`. The two names never mean different things, and the column names stay as they are.
- `harness_session_id` identifies the [harness](../appendix-a-glossary.md#harness) conversation. It may be reused by `--resume`, the option that continues an earlier conversation.

This split is required for delivery safety:

- Starting a replacement process retires the previous incarnation. It also clears that incarnation's [`delivered_intent_id`](schema.md#terminals-and-processes) without acknowledging (marking as received) the delivery.
- A pending payload (a prepared message still waiting) is tied through [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) to the new incarnation and a one-use `startup_delivery_id`.
- The first [model turn](../appendix-a-glossary.md#model-turn) of the new incarnation must prove it came from that startup input before it can acknowledge delivery.

`restart_with_message` follows that path, which carries proof. It does not simply add text to the start of the conversation with no record. Kiki persists the replacement incarnation and startup id before launch. The mechanism is the same for both harnesses:

1. The [launch specification](../appendix-a-glossary.md#launch-specification) makes the saved payload the mandatory first harness input. It also carries the `startup_delivery_id` in the [launcher](../appendix-a-glossary.md#pane-launcher) environment that the harness and its [hooks](../appendix-a-glossary.md#ext-hook) inherit.
2. The session-start hook reports that exact id with [`ReportHarnessReady`](grpc.md#harness-startup). This is the acceptance [handshake](../appendix-a-glossary.md#ready-handshake).
3. The first pre-tool hook call of a model turn in that incarnation is the acknowledgement. [`kkd`](../appendix-a-glossary.md#kkd) ties it to the startup id through the incarnation, so no [tool batch](../appendix-a-glossary.md#tool-batch) is made up for the startup input.

Each harness must prove all three facts for its pinned version (the exact version kiki supports), in its own proof-of-concept step (see [Build Sequencing](../15-build-sequencing.md#proof-of-concept)). The proof is required for both [adapters](../appendix-a-glossary.md#ext-adapter). It is not an optional extra.

If the proof fails for a harness, `restart_startup_delivery` is false for it. That harness then ships managed sessions without [cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery, so its [threads](../appendix-a-glossary.md#thread) cannot follow other threads. That scope cut is recorded as a new [decision record](https://github.com/skeswa/kiki/blob/main/journal/decisions/README.md).

### Process identities

`process` is the [harness](../appendix-a-glossary.md#harness) process. It is the child of the [thread](../appendix-a-glossary.md#thread)'s `agent` [pane launcher](../appendix-a-glossary.md#pane-launcher).

1. The launcher creates that [child](../appendix-a-glossary.md#ext-child-process) held before exec (the child exists but has not started running the harness program).
2. The launcher reports the child's pid ([process id](https://en.wikipedia.org/wiki/Process_identifier)) through [`ReportHarnessStarted`](grpc.md#pane-launcher).
3. [`kkd`](../appendix-a-glossary.md#kkd) verifies through the [OS](../appendix-a-glossary.md#ext-os) that the reported process is the launcher's child, and records its identity on [`agent_sessions`](schema.md#terminals-and-processes).
4. Only then does the launcher release the child (let it run the harness program).

`ReportHarnessStarted` is [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat).

- A repeat from the same launcher, for the same [incarnation](../appendix-a-glossary.md#incarnation) and the same child identity, is accepted, changes nothing (a "no-op"), and gets the same answer. So a launcher whose reply was lost can send the report again.
- A launcher that already holds a recorded child ignores a [gate](../appendix-a-glossary.md#launch-gate) specification that is delivered again. It does not create a second child. It reports the existing child again.
- A report that names a different child for an incarnation that already has one is refused.

The harness identity is therefore recorded before the harness runs. The [ready handshake](../appendix-a-glossary.md#ready-handshake) records readiness, not the pid.

The launcher's own identity is recorded on `terminal_panes`. Neither identity stands in for the other. Both are `(pid, start_time)` identities read from the OS rather than bare pids.

### Terminate and restart

`terminate` and `restart_with_message` ask `kkd` to act. They are not a second way to control processes.

- `terminate` retires the [incarnation](../appendix-a-glossary.md#incarnation) by terminating the [harness](../appendix-a-glossary.md#harness)'s whole [process tree](../appendix-a-glossary.md#ext-child-process) through [`ProcessSupervisor`](../appendix-a-glossary.md#processsupervisor). The tree is recorded, stopped, re-verified, and killed by exact identity. The [launcher](../appendix-a-glossary.md#pane-launcher) is left alive.
- [Hard-pause](../appendix-a-glossary.md#hard-pause) is the same operation.
- `restart_with_message` does that, then records a replacement [`agent_sessions`](schema.md#terminals-and-processes) row, and activates a new one-use [gate](../appendix-a-glossary.md#launch-gate) that the same accepted launcher awaits.
- A replacement incarnation needs no terminal provisioning (setting up).

A hard pause is journaled (each step is recorded first), so a crash in the middle of one cannot be misread.

- `agent_sessions` carries `pause_state: None | Stopping | Stopped | Killed`.
- [`kkd`](../appendix-a-glossary.md#kkd) writes `Stopping` before it [signals](../appendix-a-glossary.md#ext-signal) anything, `Stopped` once the whole recorded tree is stopped and re-verified, and `Killed` once every recorded identity is verified gone.
- Recovery after a `kkd` crash rolls a hard pause forward to the kill. It never resumes a harness that was being retired.

Before a replacement incarnation's gate is activated, kiki takes an inventory rooted at the `agent` launcher. The inventory must show no process other than the launcher itself in its descendant, [session](../appendix-a-glossary.md#ext-session), and [process-group](https://en.wikipedia.org/wiki/Process_group) sets. A tool process that the retired harness started, and that is still running, raises [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) with [harness-remnant](../appendix-a-glossary.md#harness-remnant) evidence. That issue blocks replacement, [materialization](../appendix-a-glossary.md#materialization), and deletion: the gate is not activated, nothing is written into the [workspace](../appendix-a-glossary.md#workspace), and nothing is deleted.

### The launcher outlives incarnations

The [launcher](../appendix-a-glossary.md#pane-launcher) outlives [incarnations](../appendix-a-glossary.md#incarnation).

- A [harness](../appendix-a-glossary.md#harness) exit retires the incarnation without acknowledgement and makes `status` report `Crashed`. It does not end the `agent` role or change the [thread](../appendix-a-glossary.md#thread)'s lifecycle.
- Only the launcher's own exit, or the loss of its [binding](../appendix-a-glossary.md#terminal-binding) or [server instance](../appendix-a-glossary.md#server-instance), ends the role.

A crashed harness under a live launcher is restarted by the [`kk repair`](../09-commands.md#a-crashed-harness-restart-agent) plan [`restart-agent`](../appendix-a-glossary.md#restart-agent). This is the explicit restart path.

- It starts a replacement incarnation on the live launcher after the [remnant](../appendix-a-glossary.md#harness-remnant) check, with a fresh [gate](../appendix-a-glossary.md#launch-gate), and with [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) if an [intent](../appendix-a-glossary.md#sync-intent) is pending.
- It acts on the caller's own thread, and needs no approval when it runs in that thread's context.

Kiki's own protocol restarts are a [cascade](../appendix-a-glossary.md#cascade-reconciliation) [hard restart](../05-cascade.md#hard-restart-fallback) or a `RestartStartup` replacement. They are daemon-initiated steps of the delivery protocol, and they need no [`HumanApproval`](../appendix-a-glossary.md#human-approval) either. A requested interruption or close does need a one-shot approval (usable one time). That is a `HumanApproval` or, when the activated [automation policy](../appendix-a-glossary.md#automation-policy) allows the plan, a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval). See [Authority](../04-authority.md#policyapproval).

### Credential rotation

The [thread](../appendix-a-glossary.md#thread) [credential](../appendix-a-glossary.md#ext-credential) (see [`ThreadScoped<T>` credential](../appendix-a-glossary.md#threadscoped-credential)) is rotated (replaced with a new one) when an [incarnation](../appendix-a-glossary.md#incarnation) ends, and at reopen or terminal restart.

- Its file path is stable, and its contents are replaced [atomically](../appendix-a-glossary.md#ext-atomic).
- The [launcher](../appendix-a-glossary.md#pane-launcher) re-reads it after [`ReportHarnessExit`](grpc.md#pane-launcher).
- [`kk`](../appendix-a-glossary.md#kk) and [`kk-hook`](../appendix-a-glossary.md#kk-hook) read it on every invocation.

The launcher's own calls do not depend on that credential staying the same. After [`kkd`](../appendix-a-glossary.md#kkd) accepts a launcher's claim, it authenticates that launcher's calls by the accepted peer process identity `(pid, start_time)`. So rotating the thread credential when an incarnation ends does not close `SuperviseLauncher` (the launcher's open connection to `kkd`), and it does not reject `ReportHarnessExit`.

### Agent status

[`AgentStatus`](../appendix-a-glossary.md#agentstatus) is `Running | Quiescent | Stuck(duration) | Crashed`. The [cascade](../appendix-a-glossary.md#cascade-reconciliation) orchestrator uses `status` and [`capabilities`](#capabilities) to decide two things: whether [soft-pause](../appendix-a-glossary.md#soft-pause) can work, and whether pending reconciliation may [materialize](../appendix-a-glossary.md#materialization) the [managed workspace](../appendix-a-glossary.md#workspace).

`AgentStatus` is derived only from these sources:

- the [harness](../appendix-a-glossary.md#harness)'s own [hooks](../appendix-a-glossary.md#ext-hook) and lifecycle events, mapped by the [adapter](../appendix-a-glossary.md#ext-adapter)'s `status_inputs`;
- the [pane launcher](../appendix-a-glossary.md#pane-launcher)'s exit report;
- [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor).

The terminal runtime never feeds it.

- [Rex](../appendix-a-glossary.md#rex) keeps a program status for each terminal. Any program in the terminal can set it by printing an [escape sequence](../appendix-a-glossary.md#ext-escape-code) (measured). That status, and any [agent](../appendix-a-glossary.md#ext-agent) state a [Rex app](../appendix-a-glossary.md#rex-app) shows, is a hint. Kiki never reads it as its own state, and kiki prints no status sequences in v1.
- Three things prove nothing: Rex's program status, a Rex notice event, and input that Rex accepted for a terminal. None of them is evidence of `Quiescent`, of [quiescence](../appendix-a-glossary.md#agent-quiescence) (idleness) for soft-pause, of delivery, or of acknowledgement.
- The adapter never delivers a payload by sending terminal input.

## Agent display states

[`AgentStatus`](../appendix-a-glossary.md#agentstatus) is the set of words the [cascade](../appendix-a-glossary.md#cascade-reconciliation) orchestrator uses. The places a human looks at show a simpler, four-value view of it. Those places are [`kk ls`](../09-commands.md#kk-ls), [`kk log --wide`](../09-commands.md#kk-log), and the [TUI](../appendix-a-glossary.md#ext-tui) [glyph](../appendix-a-glossary.md#ext-glyph) table in [Interface](../10-interface/spec.md). The view also uses two session signals the [harness](../appendix-a-glossary.md#harness) already emits:

| display state | source                                                                                                                                                                                                                                                                                       |
| ------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `working`     | `Running`                                                                                                                                                                                                                                                                                    |
| `idle`        | `Quiescent`, most recent turn not completed (or no turn yet)                                                                                                                                                                                                                                 |
| `finished`    | `Quiescent`, most recent turn completed (the harness's turn-completion signal: [Codex](../appendix-a-glossary.md#ext-codex)'s `Stop` lifecycle event; for [Claude Code](../appendix-a-glossary.md#ext-claude-code), the proof named as an [open gate](#the-open-gate-for-claude-code) below) |
| `blocked`     | `Crashed`, or an unacknowledged [attention event](../appendix-a-glossary.md#attention-event) such as a permission prompt, where `attention_events` is proved (see [Observability](../12-observability.md))                                                                                   |

`Stuck(duration)` alone is not `blocked`. A silent [agent](../appendix-a-glossary.md#ext-agent) keeps its `working` or `idle` state and is rendered dim. The silence threshold (how long counts as silent) is a deferred [`[notifications]` key](../11-configuration.md#notification-keys).

### Without a quiescence proof

[Quiescence](../appendix-a-glossary.md#agent-quiescence) means that the agent is proved idle. A [harness](../appendix-a-glossary.md#harness) version with `quiescence_detection: false` never reports `Quiescent`. For such a version:

- [`kk ls`](../09-commands.md#kk-ls) shows `working` whenever the harness is alive and not `blocked`.
- It never shows `idle` or `finished`.
- A child [thread](../appendix-a-glossary.md#thread) with tracked edits (edits to files that jj records) needs [separately approved preparation](../09-commands.md#kk-thread-snapshot) before a parent's close. A [snapshot](../appendix-a-glossary.md#boundary-snapshot) needs a proven [safe boundary](../appendix-a-glossary.md#safe-boundary).

### The permission-prompt signal

A permission prompt is the harness asking a person "may I do this?". It can show `blocked` only when the [adapter](../appendix-a-glossary.md#ext-adapter) proves the `attention_events` capability.

- The capability names the exact [harness](../appendix-a-glossary.md#harness) event that says "the agent is waiting on a person", and a proof step shows that event fires for the pinned version.
- For a harness version without that proof, permission-prompt detection is [v1.x](../appendix-a-glossary.md#v1-x-polish). Crash detection still gives `blocked` for that version.

**Kiki never answers the prompt.** A permission prompt is the harness's own question to a person. It is not a kiki approval.

- No adapter method, [hook](../appendix-a-glossary.md#ext-hook) answer, or terminal input from kiki answers one. The adapter never sends terminal input at all.
- [`kk-hook`](../appendix-a-glossary.md#kk-hook)'s non-blocking answer at the pre-tool boundary (just before a tool runs) leaves the harness's own permission decision in place. Its blocking answer is about [cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery, not about permission.
- An [automation policy](../appendix-a-glossary.md#automation-policy) approves kiki's own operations only. No rule and no [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) answers a harness prompt.

On a [headless](../appendix-a-glossary.md#headless) host, where no human is present, this looks as follows:

- The operator sets the harness's own permission settings ahead of time, so that the [agent](../appendix-a-glossary.md#ext-agent) does not stop to ask. Those settings stay the harness's, and kiki writes none of them.
  - The settings must reach the managed process through a source that kiki's launch isolation leaves in place. See [Exclusive hook boundary and settings ownership](#exclusive-hook-boundary-and-settings-ownership).
  - For [Claude Code](../appendix-a-glossary.md#ext-claude-code), the isolation excludes other [`PreToolUse`](../appendix-a-glossary.md#pretooluse) hooks. It does not exclude the harness's permission settings.
  - For [Codex](../appendix-a-glossary.md#ext-codex), the generated `CODEX_HOME` (Codex's settings directory) replaces the user layer, the settings the user made. So permission settings in the user's real `~/.codex/` do not apply. The operator can set [Codex launch arguments](../11-configuration.md#sections) in the kiki user config. This works with an empty [workspace](../appendix-a-glossary.md#workspace). Prove on each supported version that the saved arguments take effect on create, reopen, and replacement, with exactly kiki’s hooks active. A conflicting or unsupported setting fails launch before the [first prompt](../appendix-a-glossary.md#ext-prompt).
- If a prompt appears anyway, the agent waits. Where `attention_events` is proved, the `agent_blocked` event still fires, the [thread](../appendix-a-glossary.md#thread) shows `blocked`, and the event appears in [`kk events`](../09-commands.md#kk-events).
- A human can answer later. They connect over Secure Shell ([SSH](../appendix-a-glossary.md#ext-ssh)), run [`kk attach`](../09-commands.md#kk-attach), and answer in the agent's [pane](../appendix-a-glossary.md#ext-pane).
- See [Observability](../12-observability.md).

### The open gate for Claude Code

A stop [hook](../appendix-a-glossary.md#ext-hook) runs when the agent finishes a turn. Kiki installs no [Claude Code](../appendix-a-glossary.md#ext-claude-code) stop hook unless that hook is promoted (added to the planned scope) with specified, tested behavior. Until then, Claude Code's `finished` state and its `quiescence_detection` capability rest on an adapter/version proof that this chapter does not yet name. That proof is an open gate.

A Claude Code version without the proof:

- reports `quiescence_detection: false`;
- shows `working` whenever the [harness](../appendix-a-glossary.md#harness) is alive and not blocked, and never `idle` or `finished`;
- cannot use [agent quiescence](../appendix-a-glossary.md#agent-quiescence) as a [cascade](../appendix-a-glossary.md#cascade-reconciliation) boundary.

Lifecycle [preflights](../appendix-a-glossary.md#preflight) do not depend on that proof. [`kk close`](../09-commands.md#preflight-a-quiet-agent) preflight proceeds for such a version and warns that a working [agent](../appendix-a-glossary.md#ext-agent) will make the [approval drift](../appendix-a-glossary.md#approval-drift).

### Display only

The [four-value view](#agent-display-states) of the agent's state is for display only.

- The [cascade](../appendix-a-glossary.md#cascade-reconciliation) orchestrator makes its choices from [`AgentStatus`](../appendix-a-glossary.md#agentstatus) and [`Capabilities`](#capabilities), never from display states.
- Renderers (the code that draws the output) compute what to show from those values. They do not keep a state model of their own.

## Capabilities

[Capabilities](../appendix-a-glossary.md#capabilities) say what a [harness](../appendix-a-glossary.md#harness) can prove. They are a typed [struct](../appendix-a-glossary.md#ext-rust):

```
struct Capabilities {
    soft_pause: bool,
    session_resume: bool,
    structured_tool_hooks: bool,
    parallel_batch_boundary: bool,
    exclusive_pre_tool_use: bool,
    restart_startup_delivery: bool,
    mcp_client: bool,
    quiescence_detection: bool,
    attention_events: bool,
    follow_up_prompt: bool,
}
```

These fields say which behavior is proved. They do not say which settings produce it. Each one is true only when the [adapter](../appendix-a-glossary.md#ext-adapter) has proved the behavior for the pinned harness version.

- **`follow_up_prompt`** requires a structured harness interface for the exact live [incarnation](../appendix-a-glossary.md#incarnation). That interface accepts literal text as a new user turn only when the incarnation is ready. It ties the text to a request id, and supplies a receipt that can be checked after a lost reply. `RunningAgent` uses this interface for [`kk prompt`](../09-commands.md#kk-prompt). A [pane](../appendix-a-glossary.md#ext-pane) input [API](../appendix-a-glossary.md#ext-api), a check that the screen is idle, and a [session-start hook](../appendix-a-glossary.md#ext-hook) cannot establish this proof.
- **`soft_pause`** is true when the harness can be held at a tool boundary without ending its process. The pre-tool hook can block a [tool call](../appendix-a-glossary.md#ext-tool-call), return kiki's payload to the [model](../appendix-a-glossary.md#ext-model) as that call's result, and let the model carry on in the same [process](../appendix-a-glossary.md#ext-process).
- **`session_resume`** is true when a new process can continue an earlier harness conversation from its `harness_session_id`. A replacement incarnation then keeps the conversation. When it is false, every replacement starts a new conversation.
- **`mcp_client`** is true when the harness can connect to an [MCP](https://modelcontextprotocol.io/) server named in its launch-scoped configuration (settings made for that one launch). Only the [v1.x](../appendix-a-glossary.md#v1-x-polish) same-thread [transcript](../appendix-a-glossary.md#thread-transcript) tools need it. Nothing in the [acceptance slice](../appendix-a-glossary.md#acceptance-slice) depends on it.
- **`quiescence_detection`** is true when the adapter can prove the [agent](../appendix-a-glossary.md#ext-agent) is idle between turns (see [agent quiescence](../appendix-a-glossary.md#agent-quiescence)).
- **`attention_events`** is true when the adapter names a harness event that reports a permission prompt, and a proof step shows it fires. See [The permission-prompt signal](#the-permission-prompt-signal).

- **`exclusive_pre_tool_use`** means that kiki's hook is the only pre-tool hook. It may be satisfied by isolated launch settings ([Claude Code](../appendix-a-glossary.md#ext-claude-code)), a launch-scoped harness home ([Codex](../appendix-a-glossary.md#ext-codex)), or the [ownership-tracked fallback](#claude-code). A managed v1 process cannot start when it is false.
- **`structured_tool_hooks`** is true only when one of these holds:
  - in the pinned harness version, the pre-tool hook runs before every tool that can observe or mutate (change) [workspace](../appendix-a-glossary.md#workspace) files; or
  - the launch-scoped configuration disables the tools that the hook does not cover.

  If a harness's file-touching tools can bypass the pre-tool boundary, kiki has no safe way to hold that harness while it keeps running (no safe soft [barrier](../appendix-a-glossary.md#delivery-barrier)).

- **`parallel_batch_boundary`.** Without it, [soft delivery](../appendix-a-glossary.md#softbatch-delivery-proof) is disabled. (The next section says what it requires.)
  - Kiki may then fall back only when `restart_startup_delivery` is proved. That proof shows three things:
    1. the tagged payload is the mandatory first input;
    2. the session-start hook reports its one-use id; and
    3. the first pre-tool hook call of a [model turn](../appendix-a-glossary.md#model-turn) in that incarnation acknowledges it.
  - Otherwise the harness ships managed sessions without [cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery, and its [threads](../appendix-a-glossary.md#thread) cannot follow.
- **`restart_startup_delivery`** is true when the harness passes the [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) proof described under [Two session ids](#two-session-ids).
- **`enqueue_context`** is the `RunningAgent` method that hands a prepared payload to the delivery protocol. With `soft_pause` true, the payload waits on its [intent](../appendix-a-glossary.md#sync-intent) and the pre-tool hook delivers it at the next tool boundary. For a harness without `soft_pause`, `enqueue_context` leaves the prepared payload on its intent. The `RestartStartup` fallback described above then delivers it.
- The [daemon](../appendix-a-glossary.md#ext-daemon) checks `capabilities` for every new incarnation. It does not assume a prior process's result remains valid.

### What `parallel_batch_boundary` requires

A [tool batch](../appendix-a-glossary.md#tool-batch) is the group of [tool calls](../appendix-a-glossary.md#ext-tool-call) a model sends out together in one [model turn](../appendix-a-glossary.md#model-turn) (one model response). `parallel_batch_boundary` does not require that the [harness](../appendix-a-glossary.md#harness) dispatches (starts) tools in parallel. It requires that nobody can doubt where one batch ends and the next begins.

- **[Claude Code](../appendix-a-glossary.md#ext-claude-code)** satisfies it with an explicit signal that a batch of calls, started at the same time, has finished.
- **A serial dispatcher** (a harness that runs one call at a time) satisfies it degenerately (as the simplest special case). This holds when the [integration gate](../15-build-sequencing.md#acceptance-integration-gate) proves the pinned version never runs two tool calls of one model turn concurrently. Each batch then contains exactly one call and closes when that call resolves (gets its result).

How resolution is proved is the [adapter](../appendix-a-glossary.md#ext-adapter)'s obligation:

- An executed call resolves with its post-tool event (the harness's report after a tool runs).
- A denied call never executes and never produces a post-tool event.
- So the harness itself must signal completion. That signal must survive a crash of the [hook](../appendix-a-glossary.md#ext-hook) that answered the call.
- Under the serial proof, that signal is the next hook event that belongs to a turn. It can only arrive after the blocked call resolved.

The proof holds only for the version tested. A version that begins running calls at the same time, with no boundary it can prove, loses the capability and drops to [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof).

## ContextMessage

A [`ContextMessage`](../appendix-a-glossary.md#contextmessage) is the message kiki delivers to a [thread](../appendix-a-glossary.md#thread)'s [agent](../appendix-a-glossary.md#ext-agent) during a [cascade](../appendix-a-glossary.md#cascade-reconciliation).

```
struct ContextMessage {
    kind: ContextMessageKind,
    text: String,
    structured: Option<JsonValue>,
}
```

`ContextMessageKind` and `JsonValue` are this chapter's names for the message kind and the structured payload type. `ContextMessageKind` includes at least `RebaseAlert`, `ParentMerged`, `ConflictNoticed`, and `UserNote`.

The `structured` field carries diffs (the changed lines), file lists, etc., so that the agent can better understand what changed.

## Hook

A [hook](../appendix-a-glossary.md#ext-hook) is a command the [harness](../appendix-a-glossary.md#harness) runs at a set moment, such as just before a [tool call](../appendix-a-glossary.md#ext-tool-call) ([Claude Code hooks](https://docs.claude.com/en/docs/claude-code/hooks)). [`kk-hook`](../appendix-a-glossary.md#kk-hook) is the pre-tool [sidecar](../appendix-a-glossary.md#ext-sidecar) through which both v1 harnesses receive [cascade](../appendix-a-glossary.md#cascade-reconciliation) deliveries. A sidecar is a small helper program that runs beside the main one.

- [Claude Code](../appendix-a-glossary.md#ext-claude-code) invokes it through its `PreToolUse` hook.
- [Codex](../appendix-a-glossary.md#ext-codex) invokes it through its lifecycle-hook system. Codex's `PreToolUse` event covers [shell](../appendix-a-glossary.md#ext-shell), `apply_patch` (Codex's file-editing tool), and [MCP](https://modelcontextprotocol.io/) tool calls.
- `PreToolUse` and `PostToolBatch` are kiki's names for the entry points of its own protocol, not the event names of any harness (see [PreToolUse / PostToolBatch hooks](../appendix-a-glossary.md#pretooluse-posttoolbatch-hooks)). Each [adapter](../appendix-a-glossary.md#ext-adapter) maps its own events onto them.
- A `PostToolBatch` report says only that the triggering [tool batch](../appendix-a-glossary.md#tool-batch) has finished. It never acknowledges delivery.

The sidecar stays small for [latency](../appendix-a-glossary.md#ext-latency) reasons:

- `kk-hook` is a [stateless](../appendix-a-glossary.md#ext-stateless) one-call client. Each run connects to [`kkd`](../appendix-a-glossary.md#kkd), makes one call, prints the answer, and exits. It keeps nothing between runs. There is no separate hook-side helper process.
- The fast path is a call with no pending work. Its round-trip target is <5ms typical, imperceptible to [agents](../appendix-a-glossary.md#ext-agent).
- The slow path ([rebase](../appendix-a-glossary.md#ext-rebase) plus writing the payload) holds the tool batch for at most the [slow-path bound](../appendix-a-glossary.md#slow-path-bound), `[timeouts] slow_path` (default `30s`).

The hook has two separate time limits:

- **[`hook_connect`](../11-configuration.md#timeout-keys) (default `1s`)** covers connection and admission (`kkd`'s answer on whether the call may run). Expiry denies the tool even when the [barrier marker](../appendix-a-glossary.md#barrier-marker) is absent.
- **`[timeouts] slow_path` (default `30s`)** applies once `kkd` has admitted the call into a reconciliation. The hook waits up to that long. If it expires, or the reconciliation's owner crashes, the answer is a generic message that blocks the call ("kiki is reconciling; try again"). It is never "continue".

Each adapter pins the harness-side hook [timeout](../appendix-a-glossary.md#ext-timeout) in its generated configuration above `slow_path` plus a margin. So the harness cannot cut off a healthy hook in the middle of a reconciliation. Because the pin is written at launch, a changed `slow_path` reaches a running harness only with its next [incarnation](../appendix-a-glossary.md#incarnation).

The hook's exact behavior lives in [Cascade](../05-cascade.md). The steps are:

- the lookup of unresolved [intents](../appendix-a-glossary.md#sync-intent);
- the boundary [probe](../appendix-a-glossary.md#workspaceprobe);
- the batch [barrier](../appendix-a-glossary.md#delivery-barrier);
- the decision step; and
- [`MarkDelivered`](../05-cascade.md#marking-delivery), after [stdout](../appendix-a-glossary.md#ext-standard-streams) is written.

The adapter's obligations for soft delivery ([`SoftBatch`](../appendix-a-glossary.md#softbatch-delivery-proof)):

- The adapter must attach three stable identities to each soft-delivery call: its runtime incarnation, its [model turn](../appendix-a-glossary.md#model-turn), and its tool batch.
- It [durably](../appendix-a-glossary.md#ext-durable) records the `Block` decision before reconciliation may change files.
- Concurrent `PreToolUse` calls (made at the same time) in one batch all receive a blocking response when any one of them triggers reconciliation.
- Only a matching `PostToolBatch` can complete `SoftBatch`. [Acknowledgement](../05-cascade.md#receipts-for-every-soft-delivery) also requires a matching harness-side receipt and a later turn in the conversation that received it.

[`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) works differently. The session-start hook reports the exact `startup_delivery_id`, and the first pre-tool hook call of a model turn in the replacement incarnation acknowledges it. Kiki never makes up a tool batch for startup input.

## Hook degradation

This section says what the [hook](../appendix-a-glossary.md#ext-hook) does when it cannot reach [`kkd`](../appendix-a-glossary.md#kkd).

An admission [timeout](../appendix-a-glossary.md#ext-timeout) denies the call. A tool can run only after `kkd` returns [`PassThrough`](../appendix-a-glossary.md#batch-admission) ("let it run") for its [batch](../appendix-a-glossary.md#tool-batch). Before changing files, the [adapter](../appendix-a-glossary.md#ext-adapter) also proves no earlier or overlapping batch can still write. The [marker](../appendix-a-glossary.md#barrier-marker) (a small file) records an existing block for recovery.

- When `kkd` records a `Block` decision for a [thread](../appendix-a-glossary.md#thread)'s batch, it first writes the marker [durably](../appendix-a-glossary.md#ext-durable) at `~/.config/kiki/repos/<repo_id>/barriers/<thread_id>`. It does this before it changes any [workspace](../appendix-a-glossary.md#workspace) file.
- `kkd` removes the marker when the [barrier](../appendix-a-glossary.md#delivery-barrier) lifts. After a crash, recovery removes it only after the reconciliation it guards is resolved.
- The hook learns the marker's absolute path the same way it learns the error-log path: `kkd` writes it into the per-thread [harness](../appendix-a-glossary.md#harness) config when it spawns (starts) the thread.
- The hook only checks whether the file exists. It never writes or removes it.

The limits are:

- [`[timeouts] hook_connect`](../11-configuration.md#timeout-keys) (default `1s`) covers connecting to `kkd` and being admitted. It covers nothing else.
- On expiry, the hook checks the marker.
  - **Marker present.** The hook answers with the generic message that blocks the call ("kiki is reconciling; try again"). The [tool call](../appendix-a-glossary.md#ext-tool-call) does not run.
  - **Marker absent.** Deny the tool. A sibling (another call in the same batch) can reach the [daemon](../appendix-a-glossary.md#ext-daemon) a moment later.
- Either way, the hook then appends one structured record to `~/.config/kiki/repos/<repo_id>/errors/<thread_id>.log`.

**A hook process that dies before answering.** The marker cannot cover a [`kk-hook`](../appendix-a-glossary.md#kk-hook) process that is killed or crashes before it prints an answer. That case is covered by a proof for each pinned harness version: the harness must not run the tool as if the hook had allowed it. If the proof fails, that harness version is unsupported for [cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery.

Pass-through ends at admission. Once `kkd` has admitted a call into a reconciliation, the hook waits up to `[timeouts] slow_path`. If that expires, or the reconciliation's owner crashes, the hook answers with the same generic blocking message ("kiki is reconciling; try again"). It never answers "continue" for an admitted call.

### The admission cache

[`kkd`](../appendix-a-glossary.md#kkd) [caches](../appendix-a-glossary.md#ext-cache) the first admission decision for the lifetime of each [batch](../appendix-a-glossary.md#tool-batch). So every sibling [hook](../appendix-a-glossary.md#ext-hook) call (a call in the same batch) gets the same result. `kkd` owns that cache. It lives in `kkd`'s memory and is keyed by [incarnation](../appendix-a-glossary.md#incarnation) and batch. [`kk-hook`](../appendix-a-glossary.md#kk-hook) holds no cache, and no other hook-side process exists.

- A cached [`PassThrough`](../appendix-a-glossary.md#batch-admission) defers intents discovered later in that batch.
- A `Block(intent_id)` decision is also [durable](../appendix-a-glossary.md#ext-durable) on the [intent](../appendix-a-glossary.md#sync-intent), so it [fails closed](../appendix-a-glossary.md#fail-closed) (the call stays blocked) even after a restart. While `kkd` is down, the [barrier marker](../appendix-a-glossary.md#barrier-marker) keeps the call blocked.
- After a `kkd` restart the in-memory cache is gone. The rule is then: the first pre-tool call from an incarnation that was already running before this `kkd` start is an unknown in-flight batch. The one exception is a hook payload that proves the call is the first call of a new [model turn](../appendix-a-glossary.md#model-turn).
- For an unknown in-flight batch, `kkd` can no longer prove that reconciliation is safe in that batch. `kkd`, not the hook, then does three things in order:
  1. It answers the unknown call with a block.
  2. It [hard-pauses](../appendix-a-glossary.md#hard-pause) the old incarnation without changing the [workspace](../appendix-a-glossary.md#workspace).
  3. It starts a replacement before reconsidering pending work.
- The blocked decision's durable [`SoftBatch`](../appendix-a-glossary.md#softbatch-delivery-proof) proof remains embedded in [`sync_intents`](schema.md#metadata-and-cascade). After a reconnect, that proof is the one kiki trusts.
- If `kkd` cannot prove that a blocked batch completed, it blocks the call and takes [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) recovery. It does not pass through a tool against newly [materialized](../appendix-a-glossary.md#materialization) files.

### The error log

`~/.config/kiki/repos/<repo_id>/errors/<thread_id>.log` is the one place for all client-side errors (errors in the hook) that cannot reach [`kkd`](../appendix-a-glossary.md#kkd).

- It is created only when needed, at the first failure.
- The [hook](../appendix-a-glossary.md#ext-hook) learns its absolute path when the [thread](../appendix-a-glossary.md#thread) is spawned (started). At that time `kkd` writes it into the per-thread [harness](../appendix-a-glossary.md#harness) config alongside the [credential](../appendix-a-glossary.md#ext-credential) path.
- The source repo's filesystem is never touched.

### During a daemon outage

Tool admission pauses until the [daemon](../appendix-a-glossary.md#ext-daemon) can decide the batch. A pending transition (a parent's change that a child has not received) remains recoverable from the [intent](../appendix-a-glossary.md#sync-intent) or from [jj](../appendix-a-glossary.md#ext-jj) history.

Two cases:

- The [watcher](../appendix-a-glossary.md#op-log-watcher) saw the trigger op (the jj [operation](../appendix-a-glossary.md#ext-operation) that caused the transition) before the outage. The `sync_intent` and its [trigger rows](schema.md#metadata-and-cascade) are already in [sqlite](../appendix-a-glossary.md#ext-sqlite); they survive the daemon stop.
- The trigger op happened during the outage. The trigger lives in jj's [op log](https://docs.jj-vcs.dev/latest/operation-log/) (the original record). On [`kkd`](../appendix-a-glossary.md#kkd) restart, op-log [catch-up](op-log-watcher.md#daemon-restart-catch-up) goes through the missed ops in order, fills [`op_history`](schema.md#operation-history-cache), and compares the repository before and after each one. So it creates the same intent, with the same exact [base transition](../appendix-a-glossary.md#base-transition), as the live watcher would.

Either way, the next successful [PreToolUse](../appendix-a-glossary.md#pretooluse) call and answer after `kkd` returns selects the oldest unresolved intent and probes the [workspace](../appendix-a-glossary.md#workspace) immediately (see [`WorkspaceProbe`](../appendix-a-glossary.md#workspaceprobe)).

- [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite) needs no file update for `FreshClean | FreshDirty` and may update `StaleClean`.
- [`ParentAdvance`](../appendix-a-glossary.md#parentadvance) may change files only from `FreshClean`.
- Any dirty or unclear state that requires a file change enters [`RecoveryRequired`](../appendix-a-glossary.md#workspacerecovery) and [hard-pauses](../appendix-a-glossary.md#hard-pause) for edit-preserving recovery.
- The successful path persists the result, synthetic payload, anchor, and `Materialized` state on the intent in one [transaction](../appendix-a-glossary.md#ext-transaction).

[Cascade](../appendix-a-glossary.md#cascade-reconciliation) delivery is deferred, not dropped, and outage edits are not silently hidden.

### The deferred window

The deferred window is the time when an update is owed but not yet delivered. In it, [jj](../appendix-a-glossary.md#ext-jj) repository state may already contain evolved [descendants](../appendix-a-glossary.md#ext-ancestor) (rewritten later commits) while the [workspace](../appendix-a-glossary.md#workspace) files remain [stale](../appendix-a-glossary.md#ext-stale-workspace) (older than that state).

- Before a [barrier](../appendix-a-glossary.md#delivery-barrier) is activated, the [agent](../appendix-a-glossary.md#ext-agent)'s [tool call](../appendix-a-glossary.md#ext-tool-call) may therefore run against the last [materialized](../appendix-a-glossary.md#materialization) files until [`kkd`](../appendix-a-glossary.md#kkd) returns.
- Once reconciliation begins and files may change, all calls in that batch are blocked instead.
- When `kkd` returns, it may observe a non-empty `~/.config/kiki/repos/<repo_id>/errors/<thread_id>.log` for a [thread](../appendix-a-glossary.md#thread). If so, it shows a single notification per thread summarizing the gap.

## Exclusive hook boundary and settings ownership

A [harness](../appendix-a-glossary.md#harness) may run all matching [hooks](../appendix-a-glossary.md#ext-hook) concurrently (at the same time). So v1 never claims that [`kk-hook`](../appendix-a-glossary.md#kk-hook) runs first, and it does not chain user pre-tool hooks. Instead, kiki requires that its hook is the only pre-tool hook.

- Every managed process [incarnation](../appendix-a-glossary.md#incarnation) starts only after the [adapter](../appendix-a-glossary.md#ext-adapter) proves that kiki is the sole matching pre-tool hook for that exact launch. This covers initial creation, reopen, explicit restart, crash recovery, and [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) fallback.
- A settings [fingerprint](https://en.wikipedia.org/wiki/Cryptographic_hash_function) from an older incarnation may feed a [cache](../appendix-a-glossary.md#ext-cache). It is not proof for a new one.
- This restriction covers only sessions that kiki manages. It does not modify user-global configuration. It does not disable hooks in unmanaged sessions of either harness.
- If an adapter cannot prove exclusive pre-tool control, the attempted incarnation fails before the [agent](../appendix-a-glossary.md#ext-agent) receives a prompt.

### Rex's own integrations

[Rex](../appendix-a-glossary.md#rex) ships its own [agent](../appendix-a-glossary.md#ext-agent) integration. Its manual says that `rex skill setup` installs a Rex skill and a [session-start hook](../appendix-a-glossary.md#ext-hook) into [Claude Code](../appendix-a-glossary.md#ext-claude-code) and [Codex](../appendix-a-glossary.md#ext-codex). (This comes from the manual; kiki has not measured it.)

- Kiki never runs `rex skill setup`: not against launch-scoped settings, not against a generated `CODEX_HOME`, and not against a [workspace](../appendix-a-glossary.md#workspace) settings file.
- A user may have run it for their own Rex use, so its hook entries can be present in the user's own [harness](../appendix-a-glossary.md#harness) configuration.
- The exclusive-hook proof therefore audits the effective settings of each launch for any Rex hook entry. It treats a matching pre-tool entry as a failed proof, like any other hook that is not kiki's.
- Kiki does not depend on Rex's skill, on its hook, or on any agent state Rex shows.

Rex also has a resume protocol. The manual says what happens with restore on. After a server restart, Rex starts Claude Code again when a trust rule in `init.lua` allows it. It uses that hook and an [escape sequence](../appendix-a-glossary.md#ext-escape-code). On kiki's server this is disabled in two ways.

- [`kkd`](../appendix-a-glossary.md#kkd) always starts the server with `--restore=false`, so the server restores nothing.
- The [`init.lua` that kiki generates](../11-configuration.md#the-generated-rex-configuration-file) defines no resume trust rules.

So Rex never starts or restarts a harness on kiki's server. Only the `agent` [pane launcher](../appendix-a-glossary.md#pane-launcher) does, through its gate. That no program is relaunched after a server restart is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate).

The harness [launch specification](../appendix-a-glossary.md#launch-specification) removes every `REX_*` variable from the harness's [environment](https://en.wikipedia.org/wiki/Environment_variable). Rex sets `REX_BLOCK` and `REX_BIN_DIR` for every program it starts (measured), and the launcher inherits them.

- So the agent and its tools hold no Rex server address and no block identity. A [`kk switch`](../09-commands.md#kk-switch) from an agent's [tool call](../appendix-a-glossary.md#ext-tool-call) therefore ends with [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient).
- The harness keeps `KIKI_THREAD_ID`. The launcher receives the [thread](../appendix-a-glossary.md#thread) context variables through its gate and sets them when it starts the harness.
- Rex's own hook scripts get no Rex address or block id from the environment.
- Like the rest of [kiki's trust model](../04-authority.md), this is a good habit among cooperating programs, not a security boundary. The harness still runs as the same user.

A harness version that provides exclusive hook control but no clear [batch boundary](#capabilities) delivers [cascades](../appendix-a-glossary.md#cascade-reconciliation) only when it also proves `restart_startup_delivery`.

### The session-start hook

Both generated [harness](../appendix-a-glossary.md#harness) configurations declare a [session-start hook](../appendix-a-glossary.md#ext-hook) that runs [`kk-hook`](../appendix-a-glossary.md#kk-hook). It carries the [ready handshake](../appendix-a-glossary.md#ready-handshake) ([`ReportHarnessReady`](grpc.md#harness-startup)), so no [thread](../appendix-a-glossary.md#thread) can reach [`Active`](../appendix-a-glossary.md#thread-lifecycle-states) without it.

A proof step for each pinned harness version shows that the hook fires:

- exactly once per [incarnation](../appendix-a-glossary.md#incarnation);
- before any tool runs;
- on a fresh start and on a resume.

If the proof fails for a harness version, that version is unsupported. There is no fallback for it.

### Claude Code

The preferred mechanism is a settings file that kiki generates for each launch, under `~/.config/kiki/repos/<repo_id>/harness/<thread_id>/`. Kiki passes it with [harness](../appendix-a-glossary.md#harness) arguments that isolate the managed process from project, local-project, and user [`PreToolUse`](../appendix-a-glossary.md#pretooluse) definitions.

- The generated file declares kiki's `PreToolUse`, its [session-start hook](../appendix-a-glossary.md#ext-hook), its batch-completion entry point where supported, and absolute credential/error-log paths.
- It pins the harness-side hook [timeout](../appendix-a-glossary.md#ext-timeout) above [`[timeouts] slow_path`](../11-configuration.md#timeout-keys) plus a margin.
- An adapter/version combination is accepted only after an integration test proves that no independently discovered user or project `PreToolUse` hook runs in that managed process.
- Unrelated hook events may remain enabled only when the same test proves two things about them. They cannot [race](../appendix-a-glossary.md#ext-race-condition) [workspace](../appendix-a-glossary.md#workspace) reconciliation (run at a moment that breaks it). And they cannot bring back a matching `PreToolUse` hook.

If [Claude Code](../appendix-a-glossary.md#ext-claude-code) cannot accept a fully isolated launch-scoped settings source, the fallback is a structural merge into `<workspace>/.claude/settings.local.json`. (A structural merge adds entries to the file's data and keeps the rest.)

1. Kiki records the prior bytes and content [hash](../appendix-a-glossary.md#ext-hash) outside the workspace.
2. Kiki installs a uniquely identified fragment (its own entries).
3. Kiki restores the prior bytes only when the current file still matches the hash that kiki recorded after the merge.

Rules for the fallback:

- Concurrent human edits cause an ownership conflict and require explicit repair. Kiki never overwrites them.
- The fallback must also prove that inherited/global `PreToolUse` hooks are excluded. It is not enough that kiki's hook appears in the local file.

Kiki never writes, replaces, or deletes `<workspace>/.claude/settings.json`; it may be tracked project configuration.

### Codex

[Codex](../appendix-a-glossary.md#ext-codex) resolves its configuration, [hooks](../appendix-a-glossary.md#ext-hook), trust store (its list of hooks allowed to run), sessions, and authentication (login) from one root directory selected by `CODEX_HOME`.

- The [adapter](../appendix-a-glossary.md#ext-adapter) launches every managed [incarnation](../appendix-a-glossary.md#incarnation) with `CODEX_HOME` pointed at the same launch-scoped directory, `~/.config/kiki/repos/<repo_id>/harness/<thread_id>/`.
- Kiki generates that home per incarnation. It contains a `config.toml` ([TOML](https://toml.io/) is a configuration file format) that:
  - enables the lifecycle-hook feature (hooks that run at set points in a session);
  - declares kiki's [`PreToolUse`](../appendix-a-glossary.md#pretooluse), session-start (`SessionStart`), and turn-lifecycle hooks with absolute credential/error-log paths;
  - pins the harness-side hook [timeout](../appendix-a-glossary.md#ext-timeout) above [`[timeouts] slow_path`](../11-configuration.md#timeout-keys) plus a margin;
  - pre-trusts exactly those hooks in the generated trust store.
- The launch-scoped home _is_ the user layer for that process. So the user's real `~/.codex/` configuration and hooks are left out by how the launch is built. They are not merely overridden.

Two obligations follow from moving the home.

1. **Authentication.** `CODEX_HOME` also moves authentication. So the adapter must provision [credentials](../appendix-a-glossary.md#ext-credential) into the generated home explicitly (a copied auth file or a configured API-key source) before the [launch gate](../appendix-a-glossary.md#launch-gate) opens. A launch that would fall back to the user's real home for auth is a failed isolation proof.
2. **Workspace-local configuration.** Workspace-local `.codex/` configuration can still be discovered from the [working directory](../appendix-a-glossary.md#ext-working-directory).
   - Codex's trust rules leave non-managed project hooks untrusted by default. The generated trust store grants nothing beyond kiki's own hooks.
   - But kiki does not assume that exclusion. The [integration gate](../15-build-sequencing.md#acceptance-integration-gate) must prove it for each pinned version.
   - A version fails the gate if a [workspace](../appendix-a-glossary.md#workspace) `.codex/` hook, plugin hook, or managed-policy hook can run in the managed process without kiki's grant.

There is no workspace-merge fallback for Codex.

- Kiki never writes, replaces, or deletes anything under `<workspace>/.codex/`.
- If launch-scoped `CODEX_HOME` isolation is unavailable or its proof fails, the attempted incarnation fails before the [agent](../appendix-a-glossary.md#ext-agent) receives a prompt.

## Codex boundary mapping

The [Codex](../appendix-a-glossary.md#ext-codex) [adapter](../appendix-a-glossary.md#ext-adapter) maps Codex's events onto the [model turns](../appendix-a-glossary.md#model-turn) and [tool batches](../appendix-a-glossary.md#tool-batch) used by kiki's [delivery protocol](../05-cascade.md#delivery-protocol). Each mapping below has its own proof requirements.

### Identifying model steps

[Codex](../appendix-a-glossary.md#ext-codex)'s [hook](../appendix-a-glossary.md#ext-hook) events carry `session_id`, turn-scoped `turn_id`, and per-call `tool_use_id`.

- A Codex turn spans the whole agentic loop for one user input (the model calls tools again and again until it is done). Many sequential model steps share one `turn_id`.
- So `turn_id` is not the protocol's `model_turn_id`.
- The [model](../appendix-a-glossary.md#ext-model) step stands in for it. A model step is one response from the model. Kiki can tell steps apart only because calls are proved to run one at a time ("serial dispatch").

The serial-dispatch proof has two parts. The [integration gate](../15-build-sequencing.md#acceptance-integration-gate) must prove that the pinned version:

1. never runs two [tool calls](../appendix-a-glossary.md#ext-tool-call) of one turn concurrently; and
2. requests a new tool only after the model has consumed the previous call's result.

Once both are proved:

- each `tool_use_id` names a distinct model step;
- the [durably](../appendix-a-glossary.md#ext-durable) recorded order in which hooks arrive is step order;
- the [adapter](../appendix-a-glossary.md#ext-adapter) uses `tool_use_id` as `tool_batch_id` (a batch of one);
- the adapter uses the recorded serial order as its [model-turn](../appendix-a-glossary.md#model-turn) identity. As a cross-check, `turn_id` must never go backward.

The proof holds only for the version tested. It must cover tool calls that [subagents](../appendix-a-glossary.md#ext-subagent) (helper agents) make. A version that runs calls at the same time, or whose subagents do, without a clear boundary loses `parallel_batch_boundary` and runs with [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) delivery only.

### Blocking a call and proving the batch completed

A blocked call is expressed through the [hook](../appendix-a-glossary.md#ext-hook)'s deny decision. The deny reason is returned to the [model](../appendix-a-glossary.md#ext-model) as the tool result.

- **Deny fidelity.** The [integration gate](../15-build-sequencing.md#acceptance-integration-gate) must prove that the saved payload reaches the model [byte-identically](../appendix-a-glossary.md#byte-stable-payload) (every byte the same) through the deny reason. If the harness shortens or reformats it and loses anything, soft delivery fails.
- **No post-tool event.** Denial also means the tool never executes. So a blocked batch never produces a post-tool event.
- **Not the hook's own RPC.** After a hook writes to [stdout](../appendix-a-glossary.md#ext-standard-streams), it makes an [RPC](https://en.wikipedia.org/wiki/Remote_procedure_call). That call cannot be the completion proof either. The call is best-effort (it may never happen), and it dies with the hook.

The [harness](../appendix-a-glossary.md#harness) itself supplies the report that survives a crash:

1. Under the [serial-dispatch proof](#identifying-model-steps), the next hook event that belongs to a turn of the same [incarnation](../appendix-a-glossary.md#incarnation) can only arrive after the blocked call resolved. That event is a [`PreToolUse`](../appendix-a-glossary.md#pretooluse) with a `tool_use_id` later in that order, or the turn's `Stop`.
2. So the [transaction](../appendix-a-glossary.md#ext-transaction) that admits that event [durably](../appendix-a-glossary.md#ext-durable) records the blocked batch's `batch_completed_at`.
3. That arrival is the [Codex](../appendix-a-glossary.md#ext-codex) [adapter](../appendix-a-glossary.md#ext-adapter)'s `PostToolBatch` report. Like every `PostToolBatch`, it never acknowledges by itself.

[`structured_tool_hooks`](#capabilities) requires the same coverage proof as everywhere else. Either every workspace-observing tool in the pinned version fires `PreToolUse`, or the generated config disables the ones that do not.

### The delivery receipt

[`MarkDelivered`](../05-cascade.md#marking-delivery) remains the ordinary [RPC](../appendix-a-glossary.md#ext-rpc) that the hook makes, if it can, after it writes its answer. For [Codex](../appendix-a-glossary.md#ext-codex) it is never acknowledgement evidence.

- It proves the [hook](../appendix-a-glossary.md#ext-hook) wrote the deny. It does not prove that the [harness](../appendix-a-glossary.md#harness) applied it.
- A hook may exceed the harness-side [timeout](../appendix-a-glossary.md#ext-timeout), or the harness may reject its output. Such a hook writes to [stdout](../appendix-a-glossary.md#ext-standard-streams) and nobody reads it, while the [model](../appendix-a-glossary.md#ext-model) receives a substituted result.

The evidence that counts, that the model consumed (received) the payload, is the **delivery receipt** (see [delivery receipt](../appendix-a-glossary.md#delivery-receipt)).

- Codex [durably](../appendix-a-glossary.md#ext-durable) persists every [tool call](../appendix-a-glossary.md#ext-tool-call)'s result, a deny reason included, in its session record under the launch-scoped `CODEX_HOME`. It does so because resume must rebuild exactly what the model saw.
- The [transaction](../appendix-a-glossary.md#ext-transaction) that records completion therefore acknowledges only when the session record's result for the blocked `tool_use_id` is the byte-identical saved payload.
- The receipt also enforces, while kiki runs, what the [deny-fidelity](#blocking-a-call-and-proving-the-batch-completed) proof showed at the gate.

What happens for each receipt outcome:

1. **A matching receipt.** The transaction acknowledges, as above.
2. **A contrary receipt.** The record shows a generic or substituted result. This means the model consumed something else and the tool did not run.
   - The prepared payload is tied to the batch that is arriving and sent there with every byte the same. This is the protocol's ordinary [redelivery step](../05-cascade.md#receipts-for-every-soft-delivery).
   - That retry has a limit, and the limit is durable. The transaction that ties the payload to the new batch counts the attempt on the [intent](../appendix-a-glossary.md#sync-intent) itself. So a [daemon](../appendix-a-glossary.md#ext-daemon) restart cannot forget a contrary receipt and start the retry again.
3. **A second contrary receipt for the same intent.** This proves that, on this version, the deny reason cannot carry this payload.
   - The intent switches over to [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof).
   - `RestartStartup` delivery is the mandatory first input of a replacement process. It does not use the hook output at all.
4. **A receipt not yet readable.**
   - When no further delivery is pending, acknowledgement is deferred to a later boundary.
   - Otherwise the intent [fails closed](../appendix-a-glossary.md#fail-closed) into `RestartStartup` within [`[timeouts] slow_path`](../11-configuration.md#timeout-keys). This prefers a rare duplicate delivery over a wrong acknowledgement.

Delivery failure never repeats without end past those four outcomes.

- Delivery retries are limited by `[cascade] delivery_attempts` (default `3`). `RestartStartup` attempts may keep failing their handshake or their first-turn acknowledgement. Kiki then records [exhaustion](../appendix-a-glossary.md#exhausted-intent) on the intent, in the same transaction that abandons the last attempt. It then:
  - leaves the intent unacknowledged;
  - keeps the [agent](../appendix-a-glossary.md#ext-agent) [hard-paused](../appendix-a-glossary.md#hard-pause);
  - raises a loud [attention event](../appendix-a-glossary.md#attention-event) for the human.
- Restart recovery returns to that exhausted state and shows the blocked [thread](../appendix-a-glossary.md#thread) again. It never makes a fresh attempt for that intent.
- The only exits are the two [`kk repair` plans](../09-commands.md#exhausted-delivery) defined in [Cascade](../05-cascade.md#repairing-an-exhausted-intent):
  - a journaled retry that allows one fresh, limited cycle of attempts; or
  - a one-shot-approved discard that acknowledges without delivery proof.

### Supporting version proofs

Three more properties must be proved for each version at the [integration gate](../15-build-sequencing.md#acceptance-integration-gate):

1. A call held by a [barrier](../appendix-a-glossary.md#delivery-barrier) never ends up running its tool because of a failure. [`kk-hook`](../appendix-a-glossary.md#kk-hook) answers an admitted call with a generic message that blocks the call when `slow_path` expires or the reconciliation's owner crashes. The proof also covers a `kk-hook` process that dies before it writes an answer: the pinned version must not run the tool as if the [hook](../appendix-a-glossary.md#ext-hook) had allowed it.
2. The generated config pins the harness-side hook [timeout](../appendix-a-glossary.md#ext-timeout) above [`[timeouts] slow_path`](../11-configuration.md#timeout-keys) plus a margin. So the harness cannot cut off a healthy hook in the middle of a reconciliation.
3. The pinned version's session record [durably](../appendix-a-glossary.md#ext-durable) contains each tool result as returned to the [model](../appendix-a-glossary.md#ext-model), deny results included. So [receipts](#the-delivery-receipt) exist to be read.

A payload delivered on a turn's final [tool call](../appendix-a-glossary.md#ext-tool-call) stays `Delivered` (not yet acknowledged) until the next turn's first [`PreToolUse`](../appendix-a-glossary.md#pretooluse). `Stop` completes the batch but never acknowledges.

### Lifecycle events and the startup handshake

The `Stop` lifecycle event is the turn-completion signal behind the `finished` [display state](#agent-display-states) and [quiescence](../appendix-a-glossary.md#agent-quiescence) (idle) detection.

`SessionStart` is [Codex](../appendix-a-glossary.md#ext-codex)'s [session-start hook](../appendix-a-glossary.md#ext-hook). It fires on fresh starts and on resumes, and it tells them apart. The [adapter](../appendix-a-glossary.md#ext-adapter) uses it for the [ready handshake](../appendix-a-glossary.md#ready-handshake) and, together with the mandatory tagged first input, for the [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) acceptance handshake:

1. Kiki starts or resumes the [harness](../appendix-a-glossary.md#harness) session (`codex resume <harness_session_id>`) with the saved payload as the first input. The [launch specification](../appendix-a-glossary.md#launch-specification) carries the one-use `startup_delivery_id` in the [launcher](../appendix-a-glossary.md#pane-launcher) environment.
2. The `SessionStart` hook reports that id with [`ReportHarnessReady`](grpc.md#harness-startup).
3. The first pre-tool hook call of a [model turn](../appendix-a-glossary.md#model-turn) in that [incarnation](../appendix-a-glossary.md#incarnation) is the acknowledgement.

This is exactly what the protocol requires of every adapter.

## Per-thread harness selection

- Default per-repo via [`agent.default_harness`](../11-configuration.md#sections).
- Override per-thread via [`kk new <name> --harness <name>`](../09-commands.md#kk-new) and `--harness-arg "..."`.
- A [thread](../appendix-a-glossary.md#thread) cannot change [harness](../appendix-a-glossary.md#harness) while it exists; [`kk thread restart <thread> --harness <new>`](../09-commands.md#kk-thread-restart) is the explicit path (terminates the current [agent](../appendix-a-glossary.md#ext-agent) and respawns).
- v1:
  - The `Harness` [trait](../appendix-a-glossary.md#ext-rust) is the point in the code where harnesses plug in, and the `claude-code` and `codex` [adapters](../appendix-a-glossary.md#ext-adapter) ship.
  - `kk new --harness <other>` errors with `"unsupported harness in v1"`.
  - `kk new` (no `--harness`) defaults to `agent.default_harness` (initially `claude-code`).
  - If that harness's binary is missing, `kk new` errors at [spawn](../appendix-a-glossary.md#ext-fork) time with `"<harness> not on PATH — install it or pass --harness <other>"`.
  - [`kk init`](../09-commands.md#what-it-does-not-check) does not check for any harness binary ahead of time; the architecture is BYO-harness (bring your own harness).

`kk thread restart --harness <new>` is not part of the [acceptance slice](../appendix-a-glossary.md#acceptance-slice) (the first version's scope) unless promoted in [Orientation](../01-orientation.md). This chapter reserves the meaning now, so that a future implementation does not mutate a thread's harness identity in place.

## Capture

Capture means reading what was said in a [harness](../appendix-a-glossary.md#harness) session into the [thread transcript](../appendix-a-glossary.md#thread-transcript). The capture-side abstraction is a separate [trait](../appendix-a-glossary.md#ext-rust), `TranscriptAdapter`:

```
trait TranscriptAdapter {
    fn discover(&self, session_id: SessionId) -> PathBuf;
    fn tail(&self, from_offset: u64) -> impl Iterator<Item = JsonlEntry>;
    fn project(&self, entry: &JsonlEntry) -> Option<(Author, Direction, String, DedupKey)>;
    fn position(&self) -> u64;
}
```

- Writing transcript rows for [cascade](../appendix-a-glossary.md#cascade-reconciliation) messages is NOT part of this trait. It is also NOT part of the [`MarkDelivered`](../05-cascade.md#marking-delivery) [transaction](../appendix-a-glossary.md#ext-transaction) in the [acceptance slice](../appendix-a-glossary.md#acceptance-slice).
- When transcript capture ships in [v1.x](../appendix-a-glossary.md#v1-x-polish), [`kkd`](../appendix-a-glossary.md#kkd) projects the [durable](../appendix-a-glossary.md#ext-durable) delivery event (turns it into transcript rows). It does so separately and [idempotently](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat), independent of the harness. If that projection fails, the failure cannot [roll back](../appendix-a-glossary.md#ext-rollback) delivery.
- Its first `TranscriptAdapter` implementations are:
  - `ClaudeCodeAdapter`, over [Claude Code](../appendix-a-glossary.md#ext-claude-code)'s session [JSONL](https://jsonlines.org/);
  - `CodexAdapter`, over [Codex](../appendix-a-glossary.md#ext-codex)'s rollout JSONL (its session record) under the launch-scoped `CODEX_HOME`. This makes discovery [deterministic](../appendix-a-glossary.md#ext-deterministic) rather than a search of the user's real session directory.
- Each writes a different projector (the code that turns entries into rows) and reuses the rest.

## Spawn lifecycle

[`kk new`](../09-commands.md#kk-new) performs the [durable](../appendix-a-glossary.md#ext-durable) creation [saga](../appendix-a-glossary.md#saga) defined in [Threads](../03-threads.md#creation). A saga is a multi-step operation that kiki records step by step, so it can retry or undo.

- For the [harness](../appendix-a-glossary.md#harness) portion, [credentials](../appendix-a-glossary.md#ext-credential) and exclusive settings must exist before the external process receives an [initial prompt](../appendix-a-glossary.md#ext-prompt).
- No step below needs an attached [kiki client](../appendix-a-glossary.md#kiki-client), a [Rex app](../appendix-a-glossary.md#rex-app), or a human. The harness runs in its [pane](../appendix-a-glossary.md#ext-pane) whether or not anyone is viewing it.
- Reopen, explicit restart, and recovery reuse the same [gate and ready proof](../appendix-a-glossary.md#launch-gate) for each [incarnation](../appendix-a-glossary.md#incarnation), even though they have different [lifecycle journals](../appendix-a-glossary.md#lifecycle-journal).

The creation order is:

1. Resolve name/prompt/follows/harness/pane options.
   - Initial prompt comes from `-m "<prompt>"` (winning if both are supplied) or [stdin](../appendix-a-glossary.md#ext-standard-streams).
   - With neither, the [spawn](../appendix-a-glossary.md#ext-fork) proceeds without a first-turn prompt and the placeholder name is `unnamed-<short-hex>`.
2. Insert the `Creating` [sqlite](../appendix-a-glossary.md#ext-sqlite) [thread row](schema.md#threads) and lifecycle journal. The stable `thread_id` ties every later step to this thread.
3. `jj workspace add` at the exact selected base under `<workspaces_root>/<repo>-kiki-<slug>/`.
   - The command is [pinned](op-log-watcher.md#pinned-reads-and-pinned-mutations) to the sampled operation head (the newest jj [operation](../appendix-a-glossary.md#ext-operation) kiki read). It does not ignore the [working copy](../appendix-a-glossary.md#ext-working-copy), because it must write the new one.
   - It creates the [workspace](../appendix-a-glossary.md#workspace) and its initial [working-copy commit](../appendix-a-glossary.md#ext-working-copy-commit) in one command.
4. Read that workspace's exact `@` with a [pinned read](../appendix-a-glossary.md#pinned-read) and persist it as `thread_head_commit_id`.
5. Create the thread [bookmark](../appendix-a-glossary.md#bookmark) at that exact [commit](../appendix-a-glossary.md#ext-commit).
   - Persist the same commit as `checkpoint_commit_id` and as `bookmark_expected_commit_id`, and append the placement row to [`thread_checkpoints`](schema.md#threads-checkpoints-and-lifecycle).
   - Kiki never assumes the bookmark followed a later `jj new` (the jj command that starts a new commit).
6. Write the `ThreadScoped<thread_id>` credential to `~/.config/kiki/repos/<repo_id>/credentials/<thread_id>` (mode [`0600`](../appendix-a-glossary.md#ext-file-permissions)).
7. Generate and validate the launch-scoped isolated settings: [Claude Code](../appendix-a-glossary.md#ext-claude-code)'s generated settings file or [Codex](../appendix-a-glossary.md#ext-codex)'s generated `CODEX_HOME`.
   - If Claude Code cannot accept isolated launch settings, perform the [ownership-tracked `settings.local.json` merge](#claude-code) and persist enough recovery data to restore it safely before continuing.
   - The Codex [adapter](../appendix-a-glossary.md#ext-adapter) has no workspace-merge fallback and fails the incarnation instead.
8. Run the [orphan](../appendix-a-glossary.md#orphan) scan for the thread, then provision its [terminal group](../appendix-a-glossary.md#terminal-group) through [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime), following the journaled protocol in [Terminal runtime](terminal-runtime.md#provisioning).
   - First persist the `provision_id`, intended roles, exact workspace path, current [`server_instance_id`](../appendix-a-glossary.md#server-instance), and the [hash](../appendix-a-glossary.md#ext-hash) of the [provision nonce](../appendix-a-glossary.md#provision-nonce).
   - Then create the [Rex](../appendix-a-glossary.md#rex) session with one `session.create` call that names every [role pane](../appendix-a-glossary.md#role-pane). The call is [atomic](../appendix-a-glossary.md#ext-atomic) at the runtime: it makes all the panes or none.
   - Every role pane's direct command is the [pane launcher](../appendix-a-glossary.md#pane-launcher), started by [argv](../appendix-a-glossary.md#ext-argv) with an explicit [working directory](../appendix-a-glossary.md#ext-working-directory), with no [shell](../appendix-a-glossary.md#ext-shell) and no login program in between.
   - The argv carries the `provision_id`, the role, and the [nonce](../appendix-a-glossary.md#ext-nonce). Rex has no per-terminal environment option, so the launcher inherits the [environment that `kkd` built for the server](daemon.md#the-dedicated-rex-server). The thread context variables are not passed in this call.
   - Nothing is typed into a shell, and no harness [process](../appendix-a-glossary.md#ext-process) starts in this step.
9. Each launcher checks its working directory, reports its [Rex session](../appendix-a-glossary.md#rex-session) and block ids, then blocks (waits) on its gate.
   - Rex silently starts a program in the home directory when the planned directory is missing. So a launcher whose working directory is not the planned one claims no role and exits.
   - [`kkd`](../appendix-a-glossary.md#kkd) accepts a report only from a process whose parent is the current server instance and which a fresh `terminal.process` query names as the reported block's `child`.
   - Each report is handled when it arrives, in one [transaction](../appendix-a-glossary.md#ext-transaction) per report. There is no table of pending reports. The transaction accepts that launcher for `(provision_id, role)` and records its OS-read process identity.
   - The [terminal binding](../appendix-a-glossary.md#terminal-binding) becomes `Bound` in the transaction that accepts the `agent` claim. `agent` is the only [required role](../appendix-a-glossary.md#required-role).
   - `kkd` waits up to [`[timeouts] launcher_report`](../11-configuration.md#timeout-keys) (default `10s`) for the reports. A `shell` or [`ui`](../appendix-a-glossary.md#ui-role-pane) launcher that has not reported by then is recorded as absent and raises a warning. It does not fail provisioning. A missing `agent` report does.
   - Reports are [idempotent](../appendix-a-glossary.md#ext-idempotent). A repeat of an accepted report from the same peer process identity `(pid, start_time)` gets the same answer again.
   - A different process that asks for a role already taken is refused and must exit. That covers a duplicate launcher from a repeated create call, which exits without starting anything.
   - A group whose launchers are all refused is left empty: Rex closes each block when its program exits, but it keeps the session. That session is an [unbound container](../appendix-a-glossary.md#unbound-container), and kiki's cleanup removes it.
10. In a second transaction, which requires the `Bound` binding, record the process incarnation and activate its one-use launch gate while the thread remains `Creating`.
    - `kkd` resolves `SpawnOpts { thread_id, resume_harness_session_id: Option<HarnessSessionId>, initial_prompt: Option<String>, harness_args }` through `Harness::launch_spec` and delivers the result on the launcher's [supervision stream](grpc.md#pane-launcher) (its open connection to `kkd`). The result carries the thread context variables, such as `KIKI_THREAD_ID`, and removes every `REX_*` variable.
    - The launcher creates the harness child held before exec, and reports its pid through `ReportHarnessStarted`. It releases the child only after `kkd` has verified and recorded the child's identity on [`agent_sessions`](schema.md#terminals-and-processes).
    - A repeated `ReportHarnessStarted` for the same incarnation and child changes nothing. A launcher that already holds a recorded child ignores a gate specification that is delivered again, and reports the existing child.
    - The harness then runs in the pane's foreground.
    - The launcher does not replace itself. It stays alive across incarnations as the pane's direct child, because Rex closes a block when its program exits. It reports the harness's exit.
    - [`kk-hook`](../appendix-a-glossary.md#kk-hook) sends the [ready handshake](../appendix-a-glossary.md#ready-handshake) from the harness's [session-start hook](../appendix-a-glossary.md#ext-hook) event, with the incarnation id and the settings and hook fingerprints.
    - The transaction that commits the handshake re-reads the launcher's OS identity and the open [`terminal_servers`](schema.md#tables) row. Only that transaction completes the saga and enters `Active`.
    - The handshake must arrive within `[timeouts] ready_handshake` (default `60s`), counted from the launch. If the time runs out, the result is `CreateFailed`. In a restart it is that restart's failure instead.
    - Any other launch or handshake failure also becomes `CreateFailed`.

### Journaling and idempotence

Every step of the [creation order](#spawn-lifecycle) is [journaled](../appendix-a-glossary.md#lifecycle-journal) (recorded).

- Steps 1–7 are [idempotent](https://en.wikipedia.org/wiki/Idempotence) (safe to repeat).
- Step 8 is not idempotent at the runtime, because a lost reply may have created a [terminal group](../appendix-a-glossary.md#terminal-group). So recovery reads a fresh [snapshot of the server](daemon.md#the-dedicated-rex-server) and [launcher](../appendix-a-glossary.md#pane-launcher) reports before it issues any new call.
- The single accepted `agent` launcher per `(provision_id, role)` in step 9, and its one [gate](../appendix-a-glossary.md#launch-gate) claim, guarantee that a duplicate group can never yield a duplicate [harness](../appendix-a-glossary.md#harness).
- Failure before step 10 cannot expose a partly configured [agent](../appendix-a-glossary.md#ext-agent).
- Failure afterward leaves a creation state that kiki can recover. Kiki does not claim [atomicity](../appendix-a-glossary.md#ext-atomic) (all or nothing) across separate systems.

### Automatic compensation

Automatic [compensation](../appendix-a-glossary.md#compensation) (kiki undoing its own steps) is limited. It may close the provisioned group and remove the new [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace) only while all of these hold:

- the [launch gate](../appendix-a-glossary.md#launch-gate) was never activated;
- [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) shows the group contains nothing but kiki's own blocked [launchers](../appendix-a-glossary.md#pane-launcher);
- the workspace still equals its initial [materialization](../appendix-a-glossary.md#materialization).

Otherwise the [saga](../appendix-a-glossary.md#saga) stops in `CreateFailed` with its [projections](../appendix-a-glossary.md#projection) intact. Cleanup is then an approved [repair plan](../appendix-a-glossary.md#repair-plan) that uses the close machinery: [freeze](../appendix-a-glossary.md#freeze), [loss inventory](../appendix-a-glossary.md#loss-inventory), [final proof](../appendix-a-glossary.md#final-proof), termination, [verified exit](../appendix-a-glossary.md#verified-exit).

### What does not count as a step

A successful `session.create` reply, a visible prompt, and [Rex](../appendix-a-glossary.md#rex) or a [Rex app](../appendix-a-glossary.md#rex-app) showing an [agent](../appendix-a-glossary.md#ext-agent) in the [pane](../appendix-a-glossary.md#ext-pane) are not steps in this sequence. They complete none of its steps.
