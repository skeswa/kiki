# Invariants

An [invariant](appendix-a-glossary.md#ext-invariant) is a promise that always holds. These are the promises v1 relies on. They cut across the whole book. Each chapter's local details should be read in light of them.

## Identity is stable

Every [thread](appendix-a-glossary.md#thread) has one stable ID: [`thread_id`](13-architecture/schema.md#threads-checkpoints-and-lifecycle). A thread is kiki's unit of work. It is a themed sequence of [revisions](appendix-a-glossary.md#ext-revision) in [jj](https://docs.jj-vcs.dev/latest/), the [version-control](appendix-a-glossary.md#ext-version-control) tool kiki drives.

A thread's [live head](appendix-a-glossary.md#live-head) is the current `@` of its managed [workspace](appendix-a-glossary.md#workspace). In jj, `@` names the [working-copy commit](https://docs.jj-vcs.dev/latest/glossary/): the change being edited right now. kiki saves that head as `thread_head_commit_id`.

Everything else is a [projection](appendix-a-glossary.md#projection): an outward reflection of the thread, not the thread itself. [Bookmark](appendix-a-glossary.md#bookmark) names, workspace paths, [terminal groups](appendix-a-glossary.md#terminal-group), and [harness](appendix-a-glossary.md#harness) sessions are all projections. Projections may change. The `thread_id` must not.

This identity is state that other things depend on. [Credentials](appendix-a-glossary.md#ext-credential), [audit rows](appendix-a-glossary.md#ext-audit-log), [transcript](appendix-a-glossary.md#thread-transcript) rows, [PR](https://docs.github.com/en/pull-requests) links, [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states), and [follows](appendix-a-glossary.md#follows) links all join (connect) through it.

Code should treat a jj bookmark like a bookmark left in a book. It marks a checkpoint or a publication point, not the page you are actually on. A bookmark is not identity. It is also not the live source of truth for a running thread.

## External projections fail loud

[Projections](appendix-a-glossary.md#projection) can change, so kiki observes them instead of assuming it still owns them. kiki must classify each of these cases explicitly, by naming which case it is:

- a missing, [conflicted](appendix-a-glossary.md#ext-conflict), or externally moved [bookmark](appendix-a-glossary.md#bookmark), or a checkpoint whose [commit](appendix-a-glossary.md#ext-commit) was [abandoned](appendix-a-glossary.md#checkpointabandoned);
- a missing [jj](appendix-a-glossary.md#ext-jj) [workspace](appendix-a-glossary.md#workspace) record;
- a mismatched workspace path;
- a missing [terminal group](appendix-a-glossary.md#terminal-group);
- a surviving [orphaned](appendix-a-glossary.md#orphan) process.

kiki may repair a projection automatically only when it can prove what the correct result is. Otherwise the [thread](appendix-a-glossary.md#thread) enters [`ProjectionDiverged`](03-threads.md#projection-divergence-and-repair). It then waits for [`kk repair`](09-commands.md#kk-repair) or another explicit choice. A human makes that choice, or a caller that an activated [automation policy](appendix-a-glossary.md#automation-policy) allows. kiki never guesses. See [projection divergence](appendix-a-glossary.md#projection-divergence).

A broken projection does not erase the abilities kiki can still prove:

- **Only the bookmark is bad.** Checkpoint, publish, close, and detach are blocked. Kiki keeps tracking an unambiguous workspace [head](appendix-a-glossary.md#thread-head), and [follows](appendix-a-glossary.md#follows) [classification](05-cascade.md#classification) keeps working. On a closed thread, an abandoned checkpoint blocks only [`kk reopen`](09-commands.md#kk-reopen).
- **The terminal group or its `agent` role is missing, or a recorded [process](appendix-a-glossary.md#ext-process) or a [harness remnant](appendix-a-glossary.md#harness-remnant) survives where none should.** kiki can still observe the head. A missing terminal group or `agent` role blocks [boundary mutation](appendix-a-glossary.md#boundary-mutation) (changes made at a [safe boundary](appendix-a-glossary.md#safe-boundary)). A surviving recorded process or harness remnant ([`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess)) blocks exactly three things: replacement (starting a new agent or terminal group for the workspace), [materialization](appendix-a-glossary.md#materialization), and deletion.
- **The workspace's identity or path is ambiguous.** Only this case suspends both head observation and boundary mutation.

An in-flight (unfinished) [lifecycle journal](appendix-a-glossary.md#lifecycle-journal) may own a temporary projection change. If so, that change fails or resumes the journal. It does not create a competing [state machine](https://en.wikipedia.org/wiki/Finite-state_machine).

## Lifecycle work is recoverable

Creating, closing, reopening, repairing, and destroying a [thread](appendix-a-glossary.md#thread) each touch five systems: [SQLite](https://www.sqlite.org/), [jj](appendix-a-glossary.md#ext-jj), the filesystem, the terminal runtime, and a [harness](appendix-a-glossary.md#harness) process. No single [transaction](https://en.wikipedia.org/wiki/Database_transaction) can cover all five.

These operations are therefore [durable](appendix-a-glossary.md#ext-durable) [sagas](appendix-a-glossary.md#saga). A saga is a multi-step job that records its progress as it goes. It is not an [atomic](appendix-a-glossary.md#ext-atomic) transaction across systems.

- If a step crashes, or a [compensating](appendix-a-glossary.md#compensation) cleanup step fails, kiki must leave behind a persisted journal and a [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states) that reflects the completed steps.
- Restart recovery or an explicit command can then continue from that record.
- A reopened thread stays `Closed` until the replacement [incarnation's](appendix-a-glossary.md#incarnation) [ready handshake](appendix-a-glossary.md#ready-handshake) commits.
- No recovery path may leave a thread that looks `Active` after its managed [agent](appendix-a-glossary.md#ext-agent) and [terminal group](appendix-a-glossary.md#terminal-group) were already destroyed.

### Locks and their order

Kiki uses two kinds of [lock](appendix-a-glossary.md#ext-lock). Both live in the memory of [`kkd`](appendix-a-glossary.md#kkd), kiki's background program. Crash recovery comes from the [journals](appendix-a-glossary.md#lifecycle-journal), never from a lock.

- **The lifecycle lock.** Each [thread](appendix-a-glossary.md#thread) has one [reconciliation lock](appendix-a-glossary.md#reconciliation-lock). It makes [cascade reconciliation](appendix-a-glossary.md#cascade-reconciliation) for that thread run one step at a time. The [lifecycle lock](appendix-a-glossary.md#lifecycle-lock) is that same lock, held for the whole length of a lifecycle operation, such as close, detach, reopen, or a repair. It is not a second lock. So a lifecycle operation and a reconciliation of the same thread can never run at the same moment.
- **The repo jj lock.** Each repo has one [repo jj lock](appendix-a-glossary.md#repo-jj-lock). `kkd` holds it around every [unpinned](#the-commands-that-are-not-pinned) working-copy command it runs. `kkd` also holds it around every integration (merging) of [operation](appendix-a-glossary.md#ext-operation) [heads](appendix-a-glossary.md#ext-head). It is held from the [frontier](appendix-a-glossary.md#operation-frontier) sample (a reading of the newest operations) that the step depends on until the re-sample. For a working-copy command, that first sample shows a single head. A [deliberate integration](appendix-a-glossary.md#deliberate-integration) starts from a sample with several heads. The lock is short and innermost: it is taken last. It is never held across a wait: not for a human, not for an [agent](appendix-a-glossary.md#ext-agent), and not for a [hook](appendix-a-glossary.md#ext-hook).

Locks are always taken in one order:

1. the parent thread's lock;
2. the child thread's lock;
3. the repo jj lock.

A step that needs only some of these takes them in the same order and skips the rest. One fixed order means two operations can never each hold a lock the other is waiting for.

## The terminal runtime is a projection, not an authority

Kiki hosts each [thread](appendix-a-glossary.md#thread)'s terminals in a [terminal group](appendix-a-glossary.md#terminal-group) on a [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) (see [Terminal runtime](13-architecture/terminal-runtime.md)). [Rex](appendix-a-glossary.md#rex) is a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer): a program that runs and arranges many terminals. A terminal group is one [Rex session](appendix-a-glossary.md#rex-session). Rex is the terminal's owner and never the thread's. Five consequences hold everywhere.

**Identities stay separate.**

- These are distinct recorded facts:
  - `thread_id`;
  - the [server instance](appendix-a-glossary.md#server-instance);
  - the [terminal binding](appendix-a-glossary.md#terminal-binding);
  - Rex's session, window, and block ids (a window is a tab; a block is the terminal behind a [pane](appendix-a-glossary.md#ext-pane));
  - a pane's role;
  - an [OS](appendix-a-glossary.md#ext-os) [process identity](https://en.wikipedia.org/wiki/Process_identifier);
  - a [harness](appendix-a-glossary.md#harness) [incarnation](appendix-a-glossary.md#runtime-agent-incarnation).
- A Rex id is a locator: it helps find a terminal, and it is valid only within one server instance. An id alone proves nothing: a restarted server can bring the same ids back with different programs.
- A window can be moved between Rex sessions. Kiki treats a [role pane](appendix-a-glossary.md#role-pane) found in a different Rex session than its binding names as [drift](appendix-a-glossary.md#drift) ([`TerminalMoved`](appendix-a-glossary.md#terminalmoved)), never as the new truth.
- Restored or recurring ids, labels, [working directories](appendix-a-glossary.md#ext-working-directory), and pane placement never bind a thread (tie it to a terminal). They never authorize a mutation. They never prove that files are safe to delete.

**A runtime reply is not an outcome.**

- A successful create, input, focus, or close reply proves that Rex accepted a request. It proves nothing more.
- Readiness is proved only by the [launch gate](appendix-a-glossary.md#launch-gate) and [ready handshake](appendix-a-glossary.md#ready-handshake).
- Delivery is proved only by the [cascade](appendix-a-glossary.md#cascade-reconciliation) protocol.
- Process exit is proved only by [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor) against OS process identities.
- Screen idleness, Rex's program status, anything a [Rex app](appendix-a-glossary.md#rex-app) shows, queued terminal input, and Rex's own [agent](appendix-a-glossary.md#ext-agent) [hook](appendix-a-glossary.md#ext-hook) prove none of these.

**Restore is reconciliation.**

- Restore (a server [rebuilding its old sessions](appendix-a-glossary.md#cold-restore) after a restart) is disabled on the dedicated server. After a restart, a server that [`kkd`](appendix-a-glossary.md#kkd) started is empty.
- A restarted server is reconciled, never trusted. Anything a server restored is a set of empty containers, even when its ids match recorded ones. Kiki never adopts or reuses one. See [remnant container](appendix-a-glossary.md#remnant-container).
- Kiki, not the runtime, issues each incarnation's [credential](appendix-a-glossary.md#ext-credential), launch settings, gate, and handshake.
- The runtime never relaunches an agent on the dedicated server.
- Kiki distinguishes client reconnect, pane exit, server restart, and live handoff (moving running programs to a new server process). None of them can make a thread `Active`.

**Absence from the terminal is not absence from the machine.**

- A [process](appendix-a-glossary.md#ext-process) can outlive its pane, its terminal group, and the terminal server. This is true under any terminal host.
- Kiki scans for surviving recorded processes and [harness remnants](appendix-a-glossary.md#harness-remnant) before it starts a replacement agent.
- Kiki scans for every [holder](appendix-a-glossary.md#holder) of the [workspace](appendix-a-glossary.md#workspace) before it deletes one. A holder is a process that still has the workspace open.
- Kiki ends processes itself, by verified identity, before it asks the terminal to close anything. It rechecks the files afterwards.
- Kiki keeps the files when it finds any of these: an unknown writer, an unstable process set, or drift after the [final proof](appendix-a-glossary.md#final-proof).

**Navigation is caller-local.**

- [`kk switch`](09-commands.md#kk-switch) moves the invoking [kiki client](appendix-a-glossary.md#kiki-client) and no other. See [caller-local focus](appendix-a-glossary.md#caller-local-focus).
- Each kiki client's view is that client's own state. Kiki never changes Rex's shared focus, and it never moves a Rex app.
- Kiki never substitutes a change that moves every attached client unless the user asked for exactly that by name.

Rex's events are lost across a reconnect, and any same-user connection can change its labels. After any gap, kiki takes an authoritative [snapshot of the server's state](13-architecture/terminal-runtime.md#observation-and-presentation), reconciles, and [republishes its labels](12-observability.md#rules-for-publishing). Kiki's journals and [jj](appendix-a-glossary.md#ext-jj)'s [operation history](https://docs.jj-vcs.dev/latest/operation-log/) remain the [durable](appendix-a-glossary.md#ext-durable) record.

## Workspaces are cooperative isolation

Each [thread](appendix-a-glossary.md#thread) gets its own [workspace](appendix-a-glossary.md#workspace) so threads do not trample each other's files during normal use. That isolation is cooperative: it works among programs that mean no harm. It is not security. It should not be documented, tested, or presented as filesystem security.

Any process running as the same user can read sibling workspaces, `~/.config/kiki`, and shared [jj](appendix-a-glossary.md#ext-jj) repository state. v1 accepts that fact.

[Credential](appendix-a-glossary.md#ext-credential) scoping exists to shrink the damage an accident can do. It does not exist to defeat an adversary (attacker) who already has the user's privileges.

## Cascade materializes only at safe boundaries

A cascade is how a change in a parent [thread](appendix-a-glossary.md#thread) reaches the child threads that [follow](appendix-a-glossary.md#follows) it. See [cascade reconciliation](appendix-a-glossary.md#cascade-reconciliation). To [materialize](appendix-a-glossary.md#materialization) means to update a [workspace](appendix-a-glossary.md#workspace)'s files on disk to match the [commit](appendix-a-glossary.md#ext-commit) [jj](appendix-a-glossary.md#ext-jj) already recorded for it.

### When jj has already rewritten the child

When a parent [commit](appendix-a-glossary.md#ext-commit) is rewritten, [jj](appendix-a-glossary.md#ext-jj) may immediately evolve the [descendant](appendix-a-glossary.md#ext-ancestor) commits on its own. It rewrites them to match, in repository state (the stored history, not the files on disk). kiki must not redundantly rebase history that jj already evolved. ([Rebase](https://git-scm.com/docs/git-rebase) means moving commits onto a new base.)

Instead, kiki does two things:

1. It records the exact [transition](appendix-a-glossary.md#base-transition), from the [last synchronized base](appendix-a-glossary.md#synchronized-base) to the evolved base.
2. It [materializes](appendix-a-glossary.md#materialization) the child's current jj state only at a [safe boundary](appendix-a-glossary.md#safe-boundary). There are three: an [agent](appendix-a-glossary.md#ext-agent) boundary, [agent quiescence](appendix-a-glossary.md#agent-quiescence), or a moment when the [thread](appendix-a-glossary.md#thread) has no live [incarnation](appendix-a-glossary.md#incarnation) and the check for leftover harness [processes](appendix-a-glossary.md#ext-process) has passed.

Agent quiescence is a moment when the [harness](appendix-a-glossary.md#harness) [adapter](appendix-a-glossary.md#ext-adapter) proves the agent is idle. This is distinct from the [process quiescence proof](appendix-a-glossary.md#process-quiescence-proof) that close uses.

kiki does not pin the child's [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit) as the target. That commit may legitimately evolve again before the boundary.

### When the parent's head advances

The other case is a head advance. Suppose a parent's saved [live head](appendix-a-glossary.md#live-head) advances by adding a new revision, and that exact new head is not already an [ancestor](appendix-a-glossary.md#ext-ancestor) of the child. kiki then performs an explicit [rebase](appendix-a-glossary.md#ext-rebase) ([`ParentAdvance`](appendix-a-glossary.md#parentadvance)) of the child's [owned stack](appendix-a-glossary.md#owned-stack) at the same kind of [safe boundary](appendix-a-glossary.md#safe-boundary).

In v1, an owned stack must be a provable single-parent chain from the [synchronized base](appendix-a-glossary.md#synchronized-base) to the child's live head. If the [topology](appendix-a-glossary.md#ext-topology) (the shape of the commit graph) is ambiguous, merged, or foreign (from outside the thread's chain), kiki stops and marks the [thread](appendix-a-glossary.md#thread) [`TopologyDiverged`](appendix-a-glossary.md#topologydiverged).

Waiting is acceptable. Either kind of [reconciliation](appendix-a-glossary.md#cascade-reconciliation) may wait for a safe boundary. Either may also wait for [`kkd`](appendix-a-glossary.md#kkd), the kiki [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>), to become reachable.

Two things are not acceptable:

- kiki must not [materialize](appendix-a-glossary.md#materialization) or explicitly rebase the [managed workspace](appendix-a-glossary.md#workspace) while its [agent](appendix-a-glossary.md#ext-agent) is mid-edit.
- kiki must not silently drop pending reconciliation.

### What the guarantee covers

This guarantee covers changes that kiki controls for the managed [agent](appendix-a-glossary.md#ext-agent), and only those. A human may run [`jj`](appendix-a-glossary.md#ext-jj) directly in a [stale](https://docs.jj-vcs.dev/latest/working-copy/) child [workspace](appendix-a-glossary.md#workspace) and explicitly update it before kiki's boundary.

Depending on the repository, that command may or may not record a new [operation](appendix-a-glossary.md#ext-operation) in the op-log (jj's [operation log](https://docs.jj-vcs.dev/latest/operation-log/)). Its success also does not prove that edits were preserved. So kiki [probes](appendix-a-glossary.md#workspaceprobe) the workspace again at the next boundary instead of relying on events from its [watcher](appendix-a-glossary.md#op-log-watcher) alone.

kiki is an [ambient coordinator](appendix-a-glossary.md#ambient-coordinator). It does not gate (stand in the way of) direct human commands.

### Unsnapshotted edits must not vanish

Unsnapshotted edits are file changes [jj](appendix-a-glossary.md#ext-jj) has not yet recorded. kiki must not make them disappear from the visible working tree (the files on disk).

Immediately before reconciliation, kiki proves the [stale workspace](appendix-a-glossary.md#ext-stale-workspace) is clean (it holds no such edits). If it cannot, it [hard-pauses](appendix-a-glossary.md#hard-pause) and enters explicit recovery. Recovery follows these rules:

- It runs outside the source [workspace](appendix-a-glossary.md#workspace).
- It preserves and lists [divergent](https://docs.jj-vcs.dev/latest/glossary/) successors.
- It verifies where the edits landed.
- It resumes only after verifying that the selected result retains the edits. When several successors qualify, the caller names one in the [recovery plan](05-cascade.md#recovery-steps).

See [`WorkspaceRecovery`](appendix-a-glossary.md#workspacerecovery).

### Delivery at the pre-tool boundary

Delivery rides on the [harness](appendix-a-glossary.md#harness)'s pre-tool boundary. That is the [hook](appendix-a-glossary.md#pretooluse) that fires before an [agent](appendix-a-glossary.md#ext-agent)'s [tool call](appendix-a-glossary.md#ext-tool-call) runs.

For every v1 [adapter](appendix-a-glossary.md#ext-adapter), [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) and [Codex](https://github.com/openai/codex) alike, kiki exclusively owns that boundary in the managed session (the harness run that kiki started). It re-proves that exclusive ownership for every [process](appendix-a-glossary.md#ext-process) [incarnation](appendix-a-glossary.md#incarnation). It must not [race](appendix-a-glossary.md#ext-race-condition) user-defined pre-tool handlers.

A batch is the set of tool calls the harness dispatches together. See [tool batch](appendix-a-glossary.md#tool-batch). The rules for a batch are:

- If one tool in a dispatched batch triggers reconciliation, kiki [durably](appendix-a-glossary.md#ext-durable) binds (records as final) [`Block`](appendix-a-glossary.md#batch-admission) and the complete batch identity before it changes the [workspace](appendix-a-glossary.md#workspace).
- A managed tool needs an affirmative `PassThrough` decision for its batch. On admission (decision) [timeout](appendix-a-glossary.md#ext-timeout) the hook denies the call, even if there is no [barrier marker](appendix-a-glossary.md#barrier-marker). Before changing files the adapter must also prove that no earlier or overlapping batch can still write.
- Before binding `Block`, kiki writes the [thread](appendix-a-glossary.md#thread)'s durable barrier marker, a small file that keeps the block in force. Every call in the triggering batch stays blocked. Kiki removes the marker when the barrier lifts.
- [Soft delivery](appendix-a-glossary.md#soft-pause) goes to an agent process that keeps running. It requires the exact batch to complete and a [harness receipt](appendix-a-glossary.md#delivery-receipt) showing the saved [payload](appendix-a-glossary.md#byte-stable-payload) (message bytes) reached at least one blocked call. Only a later turn in the conversation that received those bytes can acknowledge.
- Kiki keeps the receipt with the acknowledged [intent](appendix-a-glossary.md#intent) so a [daemon](appendix-a-glossary.md#ext-daemon) restart preserves the evidence.
- Another concurrent `PreToolUse` event from the same batch is never acknowledgement evidence.

### Batches differ by harness

What counts as a [batch](appendix-a-glossary.md#tool-batch), and how its completion is proved, is an adapter/version proof: each adapter proves it for each harness version.

- **[Claude Code](appendix-a-glossary.md#ext-claude-code)** dispatches tools in parallel. Its batch closes with an explicit completion signal.
- **[Codex](appendix-a-glossary.md#ext-codex)** dispatches tools serially, one at a time. That serial behavior is itself proven, so each Codex batch is a single [tool call](appendix-a-glossary.md#ext-tool-call).

A denied Codex call never runs and fires no post-tool event. The completion report that survives a crash is therefore the next [hook](appendix-a-glossary.md#ext-hook) event of the turn to arrive. The serial proof shows that this event cannot come before the blocked call is resolved. See [how a Codex call is blocked](13-architecture/harness-adapter.md#blocking-a-call-and-proving-the-batch-completed).

Each soft-delivery [adapter](appendix-a-glossary.md#ext-adapter) must prove this [receipt](appendix-a-glossary.md#delivery-receipt) and turn relationship on the installed [harness](appendix-a-glossary.md#harness) version. Codex reads the result saved for its single blocked call.

If a safe batch boundary cannot be proved, a replacement process receives the saved [payload](appendix-a-glossary.md#byte-stable-payload) as its first startup message. It must prove it processed that message before acknowledgement. See [`RestartStartup` delivery proof](appendix-a-glossary.md#restartstartup-delivery-proof).

## Cascade delivery is crash-safe

[Cascade](appendix-a-glossary.md#cascade-reconciliation) delivery must be [idempotent](https://en.wikipedia.org/wiki/Idempotence) and crash-safe. Idempotent means running it twice has the same effect as running it once.

The system should prefer a rare duplicate delivery over silently dropping a cascade. When optional [transcript](appendix-a-glossary.md#thread-transcript) projection (writing these deliveries into the transcript) ships, it must remain idempotent too.

The implementation therefore stores four things on one [durable](appendix-a-glossary.md#ext-durable) [`sync_intent`](appendix-a-glossary.md#sync-intent):

- reconciliation state;
- the [byte-stable delivery payload](appendix-a-glossary.md#byte-stable-payload);
- acknowledgement;
- recovery state.

It may work out UI state (what the screens show) from those rows. It must not maintain a second progress protocol that can disagree with them.

## Operation history is a DAG

[jj](appendix-a-glossary.md#ext-jj) records every repository [operation](appendix-a-glossary.md#ext-operation) in a log, the [operation log](https://docs.jj-vcs.dev/latest/operation-log/). That history is a [DAG](appendix-a-glossary.md#ext-dag): a [directed acyclic graph](https://en.wikipedia.org/wiki/Directed_acyclic_graph), not a straight line. An operation may have multiple parents, and [heads](appendix-a-glossary.md#ext-head) may temporarily diverge (there may be several at once). A head is an operation with nothing after it yet.

### Kiki reads without changing

Kiki observes that history without changing it. This takes care, for two reasons:

- Most [jj](appendix-a-glossary.md#ext-jj) commands that look read-only [snapshot](https://docs.jj-vcs.dev/latest/working-copy/) the [working copy](appendix-a-glossary.md#ext-working-copy). A snapshot records the current files into the [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit).
- Any command that loads the repository without naming an operation merges [divergent heads](https://docs.jj-vcs.dev/latest/technical/concurrency/) as a [side effect](appendix-a-glossary.md#ext-side-effect).

So kiki follows two rules:

- Every kiki read names one exact [operation id](appendix-a-glossary.md#ext-operation) and ignores the working copy. See [pinned read](appendix-a-glossary.md#pinned-read).
- Every [bookmark](appendix-a-glossary.md#bookmark), [rebase](appendix-a-glossary.md#ext-rebase), or other repository mutation names the exact head it builds on.

### The commands that are not pinned

A closed list of commands is not pinned that way:

- **The [boundary snapshot](appendix-a-glossary.md#boundary-snapshot) and `jj workspace update-stale` in a [managed workspace](appendix-a-glossary.md#workspace).** Both act on the [working copy](appendix-a-glossary.md#ext-working-copy). A lifecycle [preview](appendix-a-glossary.md#preflight) only probes files and pins (names exactly) an existing clean head. Dirty tracked edits are changes jj has not recorded yet. They require a separate, explicitly requested and approved [snapshot](09-commands.md#kk-thread-snapshot) at a [safe boundary](appendix-a-glossary.md#safe-boundary) before close, detach, or publish can build a fresh plan. A [cascade](appendix-a-glossary.md#cascade-reconciliation) may also snapshot a [`FreshDirty`](appendix-a-glossary.md#workspaceprobe) workspace during [`ParentAdvance`](appendix-a-glossary.md#parentadvance) at its held boundary.
- **[Deliberate integration](appendix-a-glossary.md#deliberate-integration) of divergent operation heads.** This is what kiki does when a step needs one view and there are several.
- **The human-invoked passthroughs.** They hand a command straight to jj. They are the body of [`kk status`](09-commands.md#kk-status), and the [overlay](appendix-a-glossary.md#overlay-tui)'s diff preview for the caller's own [thread](appendix-a-glossary.md#thread). The [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli) runs these in the caller's own workspace as an explicit human request, exactly as if the human had typed the [jj](appendix-a-glossary.md#ext-jj) command.

The first two entries are the commands [`kkd`](appendix-a-glossary.md#kkd) runs. They run under strict conditions:

- The working-copy commands run only under the thread's [lock](appendix-a-glossary.md#ext-lock): the [reconciliation lock](appendix-a-glossary.md#reconciliation-lock), or the same lock held as the [lifecycle lock](appendix-a-glossary.md#lifecycle-lock). See [Locks and their order](#locks-and-their-order).
- The working-copy commands and integration both run under the [repo jj lock](appendix-a-glossary.md#repo-jj-lock). It is taken last and held only from the [frontier](appendix-a-glossary.md#operation-frontier) sample to the fresh sample.
- The working-copy commands run only after a frontier sample shows a single head. (The operation frontier is the current set of operation heads.)
- The working-copy commands are followed by a fresh sample.
- Integration also runs under the thread lock of the step that needs the single view.
- Kiki [attributes](13-architecture/op-log-watcher.md#op-attribution) every [operation](appendix-a-glossary.md#ext-operation) any of these commands writes: it records which command caused it. One command can write more than one.

The passthroughs are direct human jj use that happens to be spelled `kk`. `kkd` never runs them, so they take none of `kkd`'s locks. Kiki treats the operations they write like any other human jj command. No background renderer (screen-drawing code), [watcher](appendix-a-glossary.md#op-log-watcher), or [polling](appendix-a-glossary.md#ext-polling) path runs them either.

### Everything else is pinned

Everything else is [pinned](13-architecture/op-log-watcher.md#pinned-reads-and-pinned-mutations) (tied to one exact operation), including the workspace-shaping commands:

- `jj workspace add` names the exact [head](appendix-a-glossary.md#ext-head) it builds on. It is the one pinned command that must not ignore the [working copy](appendix-a-glossary.md#ext-working-copy), because its job is to write a new one.
- `jj workspace forget`, [bookmark](appendix-a-glossary.md#bookmark) placement, [rebase](appendix-a-glossary.md#ext-rebase), and push name an exact head and ignore the working copy.

A pinned mutation does not [snapshot](appendix-a-glossary.md#ext-snapshot) the human's own working copy. It can still leave two operation heads when another operation lands at the same moment. That is one more reason kiki treats several heads as normal.

### Working with several heads

With several [heads](appendix-a-glossary.md#ext-head), kiki evaluates each head's view (the repository as that head shows it), or it [integrates them deliberately](appendix-a-glossary.md#deliberate-integration) and attributes that operation. It never lets a status query do it by accident.

Listing the complete set of heads without [side effects](appendix-a-glossary.md#ext-side-effect) has no supported [jj](appendix-a-glossary.md#ext-jj) interface yet. So the [frontier sampler](appendix-a-glossary.md#frontier-sampler) is a versioned [adapter](appendix-a-glossary.md#ext-adapter) and a standing (ongoing) [proof requirement](13-architecture/op-log-watcher.md#frontier-sampling-is-a-proof-requirement).

[Restart catch-up](13-architecture/op-log-watcher.md#daemon-restart-catch-up) (reading the operations kiki missed while it was down) therefore stores normalized parent edges: one row for each link from an operation to a parent. It traverses every unprocessed [ancestor](appendix-a-glossary.md#ext-ancestor) reachable from the observed [frontier](appendix-a-glossary.md#operation-frontier), in [topological order](https://en.wikipedia.org/wiki/Topological_sorting) (parents before children).

A singular parent column (room for only one parent) is not an acceptable approximation. Neither is a "last [cursor](appendix-a-glossary.md#ext-cursor) to head" scan, which reads forward from one saved position. Either one can silently skip a [workspace](appendix-a-glossary.md#workspace) transition.

## Human prose is owned by humans

[Revision](appendix-a-glossary.md#ext-revision) descriptions, [bookmark](appendix-a-glossary.md#bookmark) names, and [PR](https://docs.github.com/en/pull-requests) descriptions that a human wrote must not be silently overwritten.

See [who owns what](08-metadata.md#ownership-ledger). kiki may draft. kiki may refresh when explicitly asked. It must preserve deliberate user prose unless the user opts back into regeneration.

## Transcript storage and egress are explicit

kiki stores [thread transcripts](appendix-a-glossary.md#thread-transcript) locally. Transcripts must not feed externally visible artifacts such as [PR](appendix-a-glossary.md#ext-pull-request) descriptions, [auto-describe](appendix-a-glossary.md#auto-describe) output, or [auto-renames](appendix-a-glossary.md#auto-rename). See the [no-publication rule](appendix-a-glossary.md#no-publication-rule).

Some flows do send data out. Egress means data leaving the machine. Two flows may leave the machine for the configured provider:

- a [catch-up](appendix-a-glossary.md#catch-up) sent to a hosted [harness](appendix-a-glossary.md#harness) (one whose model runs on the provider's computers);
- a transcript-derived [MCP](https://modelcontextprotocol.io/) result returned to a hosted model.

Before that happens, kiki must disclose the boundary (say that data will leave the machine) and obtain a [grant](appendix-a-glossary.md#provider-egress-consent) (permission). The grant is remembered, revocable, and bound to the [thread](appendix-a-glossary.md#thread), the provider, and the purpose. A person gives it. On a host with no human, an activated [automation policy](appendix-a-glossary.md#automation-policy) rule can give it, and only a rule that names both the purpose and the provider. A wildcard (`*`) rule or a plain config key never can.

This is a confidentiality rule. Treat it accordingly.

## Authority is explicit

Some [daemon](appendix-a-glossary.md#ext-daemon) actions are high-stakes: destructive actions, cross-thread actions, [sensitive reads](04-authority.md#sensitive-reads), and externally visible actions. Each one requires a one-shot approval. That approval:

- is bound to the [method](13-architecture/grpc.md#surfaces) (the daemon call), target, arguments, and rendered plan (the plan as shown);
- is single-use, and is [claimed](04-authority.md#claiming-an-approval) into a [durable](appendix-a-glossary.md#ext-durable) operation journal before any external effect;
- comes from exactly one of two sources.

The two sources are:

- **A human.** A [human approval](appendix-a-glossary.md#human-approval) is issued through a [begin/display/confirm exchange](04-authority.md#two-phase-foreground-approval) that kiki saves, with an enrolled interactive [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter).
- **An activated policy.** A [policy approval](appendix-a-glossary.md#policy-approval) is issued by [`kkd`](appendix-a-glossary.md#kkd) when a rule in the activated [automation policy](appendix-a-glossary.md#automation-policy) allows the exact plan.

With no activated policy, or no matching rule, only a human can approve. A caller with no terminal then [fails closed](appendix-a-glossary.md#fail-closed).

Unattended approval has no other source. There is no `--yes`, no piped confirmation, no approval by [environment variable](appendix-a-glossary.md#ext-environment-variable), and no reusable approval [token](appendix-a-glossary.md#ext-credential). Editing a config file approves nothing: a policy takes effect only when the enrolled presenter or the Admin credential [activates](04-authority.md#activating-a-policy) it.

A reusable [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential) must not be loaded automatically by every [`kk`](appendix-a-glossary.md#kk) [subprocess](appendix-a-glossary.md#ext-child-process). It cannot replace confirmation for an operational call.

### Policy replaces confirmation, never proof

An [automation policy](appendix-a-glossary.md#automation-policy) replaces one thing: the human's confirm step. It replaces nothing else.

- [Preflight](appendix-a-glossary.md#preflight), the [canonical](appendix-a-glossary.md#ext-canonical) plan, the [plan digest](appendix-a-glossary.md#close-plan-fingerprint), and the [drift](appendix-a-glossary.md#approval-drift) and expiry checks all still run.
- [Freeze](appendix-a-glossary.md#freeze), [holder](appendix-a-glossary.md#holder) scans, the [final proof](appendix-a-glossary.md#final-proof), and [verified exit](appendix-a-glossary.md#verified-exit) all still run.
- A policy can never make a plan run that a safety proof refuses.

The choices that used to need a human's informed consent are [risk labels](appendix-a-glossary.md#risk-label) on the plan. A rule approves a plan only when it accepts every label the plan carries.

[Thread-scoped credentials](appendix-a-glossary.md#threadscoped-credential) may operate on their own [thread](appendix-a-glossary.md#thread). They may also read the narrow same-repo summary surface (the [repo-summary read scope](appendix-a-glossary.md#repo-summary-read-scope)). They must not read sibling [transcripts](appendix-a-glossary.md#thread-transcript), inspect sibling diffs, or mutate (change) sibling threads.

See [Authority](04-authority.md) for the full model.

## kiki runs headless

kiki is fully operable [headless](appendix-a-glossary.md#headless). That word covers two separate properties.

**No UI is required.** This is a v1 [invariant](appendix-a-glossary.md#ext-invariant).

- No command, lifecycle step, or safety proof needs an attached [kiki client](appendix-a-glossary.md#kiki-client), a [Rex app](appendix-a-glossary.md#rex-app), the [overlay](appendix-a-glossary.md#overlay-tui), the UI [pane](appendix-a-glossary.md#ext-pane), or a desktop session.
- The [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) runs with zero clients. Threads are created, run, closed, and repaired the same way whether or not anyone is watching.
- The [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli) and the [gRPC](appendix-a-glossary.md#ext-grpc) service are the complete surface. The kiki client, its overlay and [thread sidebar](appendix-a-glossary.md#thread-sidebar), and the UI pane are views. Anything they show is also available from a command with `--json`.
- Without a terminal, `kk` [never prompts](09-commands.md#no-prompt-without-a-flag). Every question it can ask has a flag or argument that answers it. A command that is missing an answer fails and names the flag.

**No human is required, when a policy says so.** An activated [automation policy](appendix-a-glossary.md#automation-policy) can stand in for the human's confirmation, as [Authority is explicit](#authority-is-explicit) states. Events that would call for a person's attention still surface as events and states that a script can read with [`kk events`](09-commands.md#kk-events) and `--json` output.

One thing stays outside kiki's reach. kiki never answers a [harness](appendix-a-glossary.md#harness)'s own permission prompt. On a host with no human, the operator sets the harness's own permission settings. A waiting prompt shows as `blocked` on harness versions with proven [permission-prompt detection](12-observability.md#detecting-a-permission-prompt).

See [Automation policy](04-authority.md#automation-policy) for the rules.

## State is distinguishable without color

Every state kiki surfaces in any UI must be distinguishable without color. [Glyphs](appendix-a-glossary.md#ext-glyph) and labels carry the signal. Color is an accelerator (it helps you read faster), never the only signal.

kiki honors [`NO_COLOR=1`](https://no-color.org/) by emitting no [ANSI color sequences](https://en.wikipedia.org/wiki/ANSI_escape_code). The shared [`LogRenderer` and `StatusRenderer`](appendix-a-glossary.md#logrenderer-statusrenderer) projections (data turned into text) must produce output that can be told apart without color. This rule covers every state in the [cascade](appendix-a-glossary.md#cascade-reconciliation), [agent](appendix-a-glossary.md#agent-display-states), and [lifecycle](appendix-a-glossary.md#thread-lifecycle-states) vocabularies (lists of state names).
