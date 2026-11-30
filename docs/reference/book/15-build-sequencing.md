# Build Sequencing

This chapter says in what order to build kiki, and what each step has to prove before the next one starts.

The riskiest v1 assumption is the [cascade](appendix-a-glossary.md#cascade-reconciliation) path. (The cascade is how kiki carries a parent [thread](appendix-a-glossary.md#thread)'s changes into the threads that [follow](appendix-a-glossary.md#follows) it.) That path crosses four hard pieces:

- [jj](https://docs.jj-vcs.dev/latest/)'s native [descendant](appendix-a-glossary.md#ext-ancestor) evolution: jj rewrites a child [commit](appendix-a-glossary.md#ext-commit) by itself when its ancestor changes;
- stale-workspace [materialization](appendix-a-glossary.md#materialization): updating a [workspace](appendix-a-glossary.md#workspace)'s files after its commit changed;
- explicit parent-tip advance: kiki rebases the child when its parent's newest commit moves on;
- each [harness](appendix-a-glossary.md#harness)'s tool boundary: [Claude Code](https://docs.claude.com/en/docs/claude-code/overview)'s parallel batch and [Codex](https://github.com/openai/codex)'s proven-serial [hook](appendix-a-glossary.md#ext-hook) coverage. (A harness is the coding-agent program.)

Validate that path before investing in the full [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>). A demo with one hook at a time is not sufficient evidence for Claude Code. And Claude Code's proofs are not evidence for Codex.

The second risk is the terminal runtime. Kiki hosts threads in [Rex](appendix-a-glossary.md#rex), a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer). Rex does not itself provide these four things (see [Terminal runtime](13-architecture/terminal-runtime.md)):

- [idempotent](https://en.wikipedia.org/wiki/Idempotence) provisioning (setup that is safe to repeat),
- a terminal client, so kiki draws its own view, the [kiki client](appendix-a-glossary.md#kiki-client),
- [caller-local focus](appendix-a-glossary.md#caller-local-focus), which kiki builds into that client, or
- proof that [processes](appendix-a-glossary.md#ext-process) exited.

Those are kiki contracts (promises kiki must keep) with their own proofs. The implementation therefore starts with one managed thread. It then proves restart, reconciliation, and safe close. Only then does it build follows and cascade on top.

The cascade proof of concept below needs no daemon and no terminal runtime. Three of its proofs are entry gates for Stage 1, because Stage 1 cannot bring a thread to `Active` (see [lifecycle states](appendix-a-glossary.md#thread-lifecycle-states)) without them:

- the launch-isolation and session-start proofs of step 2, for Claude Code;
- the same pair of proofs in step 2a, for Codex;
- step 13, the [frontier sampler](appendix-a-glossary.md#frontier-sampler).

The rest of the proof of concept runs in parallel with the stages from the first day. That includes the Codex boundary proofs in step 2a.

## Proof of concept

Before committing to the full architecture, build a one-shot proof of concept (PoC). Each numbered step is one thing to build or prove.

1. Create two [jj](appendix-a-glossary.md#ext-jj) [workspaces](appendix-a-glossary.md#workspace) that share a parent [revision](appendix-a-glossary.md#ext-revision). (A jj workspace is an extra [working directory](appendix-a-glossary.md#ext-working-directory) attached to the same repository.)
2. Launch a [Claude Code](appendix-a-glossary.md#ext-claude-code) [agent](appendix-a-glossary.md#ext-agent) in the [descendant](appendix-a-glossary.md#ext-ancestor) workspace with a generated, launch-scoped settings source (settings for that one launch only).
   - Prove that kiki is the only matching [`PreToolUse`](appendix-a-glossary.md#pretooluse) [hook](appendix-a-glossary.md#ext-hook), even when user-global, project, and project-local [fixtures](appendix-a-glossary.md#fixture) define competing `PreToolUse` hooks. (A hook is a program the [harness](appendix-a-glossary.md#harness) runs at a set moment; this one runs before each [tool call](appendix-a-glossary.md#ext-tool-call). A fixture is a prepared test setup.)
   - Prove that the tracked `.claude/settings.json` is untouched.
   - If launch isolation is unavailable, exercise the ownership-tracked `.claude/settings.local.json` [fallback](13-architecture/harness-adapter.md#claude-code) instead. Prove that inherited hooks are excluded, and that the file is restored safely when it conflicts with someone's edit.
   - Prove that the generated settings declare kiki's session-start hook. Prove that it fires exactly once per [incarnation](appendix-a-glossary.md#incarnation) (one launch of the harness [process](appendix-a-glossary.md#ext-process)), before any tool, on a fresh start and on a resume. If either fails, the pinned Claude Code version is unsupported, and that is recorded as a new decision record.
   - Prove that the generated settings pin the harness-side hook [timeout](appendix-a-glossary.md#ext-timeout) above [`[timeouts] slow_path`](11-configuration.md#timeout-keys) plus a margin.
   - Prove that when the `kk-hook` process dies before it answers, the pinned Claude Code version does not run the tool as if the hook had allowed it. If this fails, that version is unsupported for [cascade](appendix-a-glossary.md#cascade-reconciliation) delivery.
   - Also establish, or record as unavailable, a proof of turn completion and [agent quiescence](appendix-a-glossary.md#agent-quiescence) (the agent is idle) for the pinned Claude Code version. This is a proof that does not depend on a stop hook.
   - Without it, three things follow:
     - the [adapter](appendix-a-glossary.md#ext-adapter) reports [`quiescence_detection: false`](13-architecture/harness-adapter.md#without-a-quiescence-proof);
     - [`kk ls`](09-commands.md#kk-ls) shows `working` whenever the harness is alive and not blocked (never `idle` or `finished`);
     - cascade delivery relies on tool boundaries alone.
   - Establish, or record as unavailable, the [`attention_events`](13-architecture/harness-adapter.md#the-permission-prompt-signal) proof: name the harness event that reports a permission prompt and show that it fires. Without it, permission-prompt detection for this harness is [v1.x](appendix-a-glossary.md#v1-x-polish). Crash detection still gives `blocked`.

   2a. Launch a [Codex](appendix-a-glossary.md#ext-codex) agent the same way, under a generated [`CODEX_HOME`](13-architecture/harness-adapter.md#codex) with kiki's hooks pre-trusted and authentication provisioned.
   - This step has two parts. The launch-isolation proof (the first one below) and the session-start proof are Stage 1 entry gates. Every other proof in this step is a Codex boundary proof. The boundary proofs run in parallel with Stages 1 and 2.
   - Prove that hook fixtures from the user-global `~/.codex/`, the workspace `.codex/`, plugins, and managed policy do not execute in the managed process.
   - Prove the pinned version dispatches tools serially ([subagents](appendix-a-glossary.md#ext-subagent) included) and requests a new tool only after the [model](appendix-a-glossary.md#ext-model) has taken in the previous call's result.
   - Prove it fires `PreToolUse` for every workspace-observing tool (one that reads the workspace), or that the generated config disables the rest.
   - Prove it returns a deny payload to the model byte-identically while the denied tool never executes.
   - Prove it emits `Stop` on turn completion.
   - Prove that a denied call fires no post-tool event. So the next turn-scoped hook event must report the blocked single-call batch's completion. The hook that printed the deny must not report it with its own [RPC](https://en.wikipedia.org/wiki/Remote_procedure_call) (a call to `kkd`), which a crash could lose.
   - Prove that a [barrier](appendix-a-glossary.md#delivery-barrier)-covered call never fails open: it is never let through because of an error. [`kk-hook`](appendix-a-glossary.md#kk-hook) answers an admitted call with a generic blocking deny when `slow_path` expires or the reconciliation's owner crashes. A `kk-hook` process that dies before it answers must not let the tool run either. The pinned Codex version must not run the tool as if the hook had allowed it. If this fails, that version is unsupported for cascade delivery. While [`kkd`](appendix-a-glossary.md#kkd) is unreachable, a hook that finds the [thread](appendix-a-glossary.md#thread)'s [barrier marker](appendix-a-glossary.md#barrier-marker) answers with the generic blocking deny.
   - Prove that the session record [durably](appendix-a-glossary.md#ext-durable) contains each tool result as returned to the model. Then acknowledgement can require the byte-identical [delivery receipt](appendix-a-glossary.md#delivery-receipt) (the same bytes the model saw). A contrary receipt (one that shows another result) redelivers on the arriving batch.
   - Prove that the generated config pins the harness-side hook timeout above `[timeouts] slow_path` (the [slow-path bound](appendix-a-glossary.md#slow-path-bound), default `30s`) plus a margin.
   - Prove that acknowledgement depends on a serially later (next in line) [`tool_use_id`](13-architecture/harness-adapter.md#identifying-model-steps), not on Codex's `turn_id`, which spans many model steps.
   - Prove that the generated config declares the `SessionStart` hook. Prove that it fires exactly once per incarnation, before any tool, on a fresh start and on a resume. If either fails, the pinned Codex version is unsupported, and that is recorded as a new decision record.
   - Establish, or record as unavailable, the `attention_events` proof, as in step 2.
   - A failed isolation proof marks the version unsupported. A failed boundary proof drops that version to [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) delivery, which step 15 proves regardless.

3. Amend the ancestor revision from the parent workspace. Prove that jj evolves the descendant in repository state while leaving its files stale.
4. Prove that kiki can classify that exact [base transition](appendix-a-glossary.md#base-transition) as [`NativeRewrite`](appendix-a-glossary.md#nativerewrite) without pinning the volatile (often-changing) child tip. Then use [`WorkspaceProbe`](appendix-a-glossary.md#workspaceprobe) to distinguish [`FreshClean`](05-cascade.md#workspace-probe), `FreshDirty`, `StaleClean`, `StaleDirty`, and `Unknown` at a PreToolUse boundary.
5. Prove that the parent workspace's [`@`](appendix-a-glossary.md#ext-working-copy-commit) (its current working-copy commit) advances independently of its [bookmark](appendix-a-glossary.md#bookmark).
   - Persist that exact [live head](appendix-a-glossary.md#live-head), and classify [`ParentAdvance`](appendix-a-glossary.md#parentadvance) from it.
   - Explicitly [rebase](appendix-a-glossary.md#ext-rebase) only a validated single-parent child chain.
   - Prove that merge, multiple-root, and foreign-descendant fixtures stop as [`TopologyDiverged`](appendix-a-glossary.md#topologydiverged).
6. Prove that A→B→C repository evolution can affect multiple descendant commits at once, while B and C [materialize](appendix-a-glossary.md#materialization) independently at their own boundaries.
7. Prove clean native materialization, and direct human materialization that creates no new [op-log](https://docs.jj-vcs.dev/latest/operation-log/) head. For unsnapshotted edits:
   - create an external [recovery bundle](appendix-a-glossary.md#recovery-bundle),
   - list every divergent successor (competing new version of the commit), and
   - prove that kiki never resumes on a clean tree that hides the edits.
8. Evaluate `--no-integrate-operation` plus `jj op integrate` as the mechanism for a planned rebase. Together they let kiki inspect the rebase [before it takes effect](05-cascade.md#inspecting-a-planned-result-and-recovery). Include conflicts, concurrent operations, and crash recovery.
   - It passes when all of these hold on the pinned jj version:
     - a rebase run with `--no-integrate-operation` leaves the operation heads and every workspace's files unchanged until `jj op integrate` runs;
     - a rebase that produces conflicts can be inspected at its own [operation id](appendix-a-glossary.md#ext-operation) before it is integrated;
     - an external operation that lands in between yields two heads after integration, never a silent merge and never a lost operation;
     - a crash between the rebase and the integration leaves an operation that kiki can find by id and then integrate or leave unintegrated.
   - If any of these fails, the mechanism is not used. The planned rebase then runs as an ordinary pinned mutation, as [Reading and changing jj](14-testing.md#reading-and-changing-jj-at-an-exact-operation) describes, and the choice is written down as a decision record.
9. Make one assistant response issue at least three parallel tools. Run every order, so that each logical tool's hook takes a turn arriving first with pending work.
   - Prove that the first [admission](appendix-a-glossary.md#batch-admission) (decision to block or let pass) fixes `Block`.
   - Prove that every call in the batch is blocked.
   - Prove that exactly one materialization occurs.
   - Prove that concurrent hooks receive a byte-identical payload.
   - Also prove that a first-admission `PassThrough` defers work detected later in that batch.
10. For every [soft-delivery](appendix-a-glossary.md#softbatch-delivery-proof) adapter, prove that all writers have stopped at the boundary. Prove that a receipt for the exact payload belongs to the later [model turn](appendix-a-glossary.md#model-turn)'s conversation. [D-0013](https://github.com/skeswa/kiki/blob/main/journal/decisions/0013-prove-admission-and-delivery.md) records why. Test a timeout before admission on one sibling and generic denials on all siblings. Use `RestartStartup` if the installed version fails these proofs.
    - Exercise duplicate, missing, stale, reordered, and crash-interrupted completion events.
    - If the adapter cannot prove model-turn and batch identity, demonstrate the hard-restart fallback before allowing any replacement-process tool.
11. Prove that one [`sync_intent`](appendix-a-glossary.md#sync-intent) owns reconciliation, the embedded payload, the delivery barrier, and acknowledgement, through crash injection at every transition. (Crash injection means killing a program at a chosen step.) It must be possible to rebuild in-memory batch state, and that state must never be the authority.
12. Prove that the agent receives a synthetic result (one kiki wrote, in place of the tool's), re-reads the affected files, and continues coherently.
13. Prove the [operation-frontier](appendix-a-glossary.md#operation-frontier) sampler ([`OpFrontierSampler`](appendix-a-glossary.md#frontier-sampler)) on the pinned jj version. This step is a Stage 1 entry gate. It passes when all of these hold:
    - The sampler lists every operation head for one, two, and three heads, from the main workspace and from an added workspace.
    - A sample creates no operation, merges no heads, and snapshots nothing. That holds while another process is writing.
    - A sample taken while jj replaces one head with another returns an antichain: a set in which no head is an ancestor of another. If the sample is not an antichain, the sampler retries within `[timeouts] frontier_retry` (default `2s`). It never returns a set that contains both a head and its ancestor.
    - Every read kiki needs works at an exact operation id with the [working copy](appendix-a-glossary.md#ext-working-copy) ignored, in a [stale workspace](appendix-a-glossary.md#ext-stale-workspace) and with several heads.

    If no supported sampler passes, the outcome is to read the operation store through jj-lib (jj's own [Rust](appendix-a-glossary.md#ext-rust) library), and that choice is recorded as a decision. If that fails too, stop: the build does not go on.

14. Prove `RestartStartup` delivery for Claude Code. This proof is required. It does not depend on any other proof failing first. Prove all three facts on the pinned version:
    - The [launch specification](appendix-a-glossary.md#launch-specification) makes the saved payload the mandatory first harness input, and it carries the startup delivery id in the [launcher](appendix-a-glossary.md#pane-launcher) environment.
    - The session-start hook reports that exact id with [`ReportHarnessReady`](13-architecture/grpc.md#harness-startup).
    - The first pre-tool hook call of a model turn in that incarnation arrives only after the model has taken in the startup input, so it can serve as the acknowledgement.

15. Prove the same three facts for Codex, on a fresh start and on `codex resume`.

If step 14 or step 15 fails for a harness, that harness ships managed sessions without cascade delivery, so its threads cannot follow other threads. That scope cut is a new decision record.

The PoC needs no [daemon](appendix-a-glossary.md#ext-daemon), no terminal runtime, no [TUI](https://en.wikipedia.org/wiki/Text-based_user_interface), and no polished [CLI](appendix-a-glossary.md#ext-cli). [Shell](appendix-a-glossary.md#ext-shell) scripts are enough. It should demonstrate safe cascade reconciliation and context delivery for each harness.

Failure of exclusive hook isolation makes the affected harness version unsupported. Failure of batch-boundary identification blocks soft cascade delivery. v1 must then use hard restart with `RestartStartup` delivery for that version, as proved in step 14 or 15.

## First commit

Scaffold the [Rust](https://www.rust-lang.org/) [workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html):

- `kiki-core` library;
- [`kkd`](appendix-a-glossary.md#kkd) [daemon](appendix-a-glossary.md#ext-daemon) binary;
- [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli) binary;
- [`kk-hook`](appendix-a-glossary.md#kk-hook) [sidecar](appendix-a-glossary.md#ext-sidecar) binary.

Get [gRPC](https://grpc.io/) working [end-to-end](appendix-a-glossary.md#ext-end-to-end) over a [unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket), with a ping/pong call and one [fast end-to-end test](14-testing.md#what-a-fast-end-to-end-test-runs). The test starts the whole daemon on a temporary directory and runs the real `kk`. Measure its time against the [speed rules](14-testing.md#speed-rules). Every later item adds its fast tests to this suite.

## Implementation sequence

There are three stages, in order.

- Each stage ends at a gate with observable acceptance criteria.
- A later stage does not start on a failed gate. It either fixes the proof or narrows the contract in the owning chapter first.
- The stages build the [acceptance slice](appendix-a-glossary.md#acceptance-slice) in [Orientation](01-orientation.md). They are an order of work, not a second scope list.

Every stage runs against one explicitly pinned [Rex](appendix-a-glossary.md#rex) build and one pinned [jj](https://docs.jj-vcs.dev/latest/) version.

- The Rex candidate is version `0.1.0-preview.25`, which uses control [API](appendix-a-glossary.md#ext-api) revision 24.
- Rex is closed-source and in preview. It has no stable release, and kiki cannot read or fork it. So every claim this book makes about Rex was measured on that one build, and every claim is measured again whenever the pinned version changes.
- Pin exactly one build per stage. Results from one build are not evidence for another.
- So the [acceptance gate](appendix-a-glossary.md#acceptance-gate) re-runs every stage gate on the build it pins. A stage gate passed on an earlier build does not count there.
- Kiki needs no change to Rex. The open risk at a stage exit is kiki's own: the [kiki client](appendix-a-glossary.md#kiki-client)'s first-paint gate. See [Upstream dependencies](#upstream-dependencies).

### Stage 1: one managed thread

Build the smallest [end-to-end](appendix-a-glossary.md#ext-end-to-end) path: [`kk init`](09-commands.md#kk-init), [`kk new <name>`](09-commands.md#kk-new), [`kk attach`](09-commands.md#kk-attach), and the read-only [`kk ls`](09-commands.md#kk-ls). That path needs more than it looks like, and all of it belongs to this stage:

- the approval broker (the part of kiki that [handles approvals](04-authority.md#two-phase-foreground-approval)) that `kk init` and `kk new` require;
- the [automation policy](appendix-a-glossary.md#automation-policy) engine, [`PolicyApproval`](04-authority.md#policyapproval), [automation credentials](appendix-a-glossary.md#automation-credential), and [`kk automation`](09-commands.md#kk-automation). They are here because kiki's own end-to-end tests need unattended approvals: those tests present an automation credential and rely on an activated policy;
- [`kk daemon install`](09-commands.md#kk-daemon-install), the [exit codes](09-commands.md#exit-codes), [`--json`](09-commands.md#output-for-scripts) on every command this stage ships, and [`kk events`](09-commands.md#kk-events) with the [`StreamRepoEvents`](13-architecture/grpc.md#streaming-events) call behind every [summary](appendix-a-glossary.md#repo-summary-read-scope) view, including a [thread](appendix-a-glossary.md#thread) filter;
- the attach half of [`TerminalClient`](appendix-a-glossary.md#terminalclient): `kk attach` opens the [kiki client](appendix-a-glossary.md#kiki-client), with its [terminal view](appendix-a-glossary.md#terminal-view) and the list of thread names in its [thread sidebar](appendix-a-glossary.md#thread-sidebar);
- the minimal [`ConfigLoader`](11-configuration.md#precedence);
- [`kkd`](appendix-a-glossary.md#kkd) bootstrapped under the user's [service manager](appendix-a-glossary.md#ext-service-manager), or run as `kkd --foreground` on a host that has none;
- the inventory half of [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor), for the [orphan scan](appendix-a-glossary.md#orphan-scan) and launcher verification;
- [`kk-hook`](appendix-a-glossary.md#kk-hook), with two jobs only: the session-start ready report, and a [pre-tool hook](appendix-a-glossary.md#ext-hook) that always passes through (no [cascade](appendix-a-glossary.md#cascade-reconciliation) exists yet);
- both [harness adapters](appendix-a-glossary.md#ext-adapter)' [`launch_spec`](13-architecture/harness-adapter.md#what-each-part-is-for), and the exclusive-hook proof for each;
- the Stage 1 subset of the op-log watcher:
  - [`OpFrontierSampler`](appendix-a-glossary.md#frontier-sampler),
  - the op-DAG [cache](appendix-a-glossary.md#ext-cache) (kiki's stored copy of [jj](appendix-a-glossary.md#ext-jj)'s operation graph),
  - classifier rules 0–6 (the checkpoint and bookmark rules in [Op-log watcher](13-architecture/op-log-watcher.md)),
  - [attribution](13-architecture/op-log-watcher.md#op-attribution) (recognition) of kiki's own operations,
  - the ancestry query (which commits sit below which) for the [owned chain](appendix-a-glossary.md#owned-stack),
  - detection of rewritten operation history, with silent [re-anchoring](appendix-a-glossary.md#re-anchoring), and
  - restart [catch-up](13-architecture/op-log-watcher.md#daemon-restart-catch-up) for bookmarks and rewrites, so that a gate that restarts `kkd` in Stage 1 or Stage 2 needs nothing from Stage 3; and
- the part of the [projection](appendix-a-glossary.md#projection) audit that raises [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) and the bookmark issues, plus the orphan scan that raises [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess).

Repairing those issues is Stage 2.

Stage 1 has three entry gates from the proof of concept: the launch-isolation and session-start proofs of step 2, the same two proofs of step 2a, and step 13. It does not start until they pass. The [Codex](appendix-a-glossary.md#ext-codex) boundary proofs in step 2a are not entry gates. They run in parallel with Stages 1 and 2.

1. Start, find, and verify the [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) with kiki's generated configuration, restore turned off, and a constructed environment. Record the [server instance](appendix-a-glossary.md#server-instance).
2. Create the jj [workspace](appendix-a-glossary.md#workspace) and the initial working-copy change. Persist the [live head](appendix-a-glossary.md#live-head) and place the checkpoint [bookmark](appendix-a-glossary.md#bookmark) at that exact [commit](appendix-a-glossary.md#ext-commit).
3. Prepare the thread [credential](appendix-a-glossary.md#ext-credential) and the isolated launch settings.
4. Provision the [terminal group](appendix-a-glossary.md#terminal-group) through the journaled protocol, with the [pane launcher](appendix-a-glossary.md#pane-launcher) as the direct child of the `agent` [pane](appendix-a-glossary.md#ext-pane).
5. Open the [launch gate](appendix-a-glossary.md#launch-gate), start the [harness](appendix-a-glossary.md#harness) as the launcher's child, and enter [`Active`](appendix-a-glossary.md#thread-lifecycle-states) only on the [ready handshake](appendix-a-glossary.md#ready-handshake).
6. Track the checkpoint bookmark through [native successors](appendix-a-glossary.md#native-successor) as the [agent](appendix-a-glossary.md#ext-agent) edits.

Stage 1 gate:

- **Isolation.** The dedicated server is kept apart from the user's own [Rex](appendix-a-glossary.md#rex).
  - The dedicated server uses its own [socket](appendix-a-glossary.md#ext-unix-socket), state directory, and configuration file.
  - The user's own Rex server, its configuration, its saved state, and its terminals are byte-identical and undisturbed before and after.
  - A pane's [environment](https://en.wikipedia.org/wiki/Environment_variable) carries no redirected base-directory variables and nothing from the terminal that first ran [`kk`](appendix-a-glossary.md#kk).
  - jj, git, and the user's [shell](appendix-a-glossary.md#ext-shell) inside a thread read the user's ordinary configuration.
- **Configuration.** A [generated configuration](11-configuration.md#the-generated-rex-configuration-file) that was damaged or edited by hand is written again before the server starts.
  - Restore is turned off by a command-line flag, so no configuration file can turn it on.
  - In no run does Rex restore a session, start a program again, or start a server through its own autostart.
  - A socket path longer than the platform allows fails before the start, with an error that names the limit.
  - A Rex version or [API](appendix-a-glossary.md#ext-api) revision outside the pinned range fails lifecycle commands with an error that names the found and required versions, and corrupts nothing.
- **Placement.** On macOS, quitting the terminal application that first ran `kk` leaves `kkd`, the server, and every agent running.
- **The server outlives `kkd`.** `kkd` starts the Rex server as its own service-manager unit, not as a child inside `kkd`'s unit. That is a separate [launchd](appendix-a-glossary.md#ext-launchd) job on macOS and a separate transient [systemd](appendix-a-glossary.md#ext-systemd) user unit on Linux.
  - Under each real service manager, kill `kkd`, restart it, and upgrade it, each in turn.
  - Each time, the server and every agent keep running, with the same [process](appendix-a-glossary.md#ext-process) identities.
  - When `kkd` comes back it finds the same [server instance](appendix-a-glossary.md#server-instance).
  - A [Rex app](appendix-a-glossary.md#rex-app) that was viewing the server quits, and separately updates itself. The server and every agent keep running.
  - Two more placement modes must pass the same proof. Both are unproven gates, and a mode that fails is unsupported:
    - a host with no user service manager, such as many containers and [CI](appendix-a-glossary.md#ext-ci) runners. `kkd --foreground` runs under the operator's own supervisor and starts the Rex server as a detached process in its own OS session;
    - macOS over [SSH](appendix-a-glossary.md#ext-ssh) with no [GUI](appendix-a-glossary.md#ext-gui) (graphical desktop) login, where `kkd` and the server use launchd's per-user domain, not the GUI domain.
- **Server start record.** `kkd` writes a [`terminal_servers`](13-architecture/schema.md#tables) row in state `Starting` before it [spawns](appendix-a-glossary.md#ext-fork) a server. It moves the row to `Open` once it has read the server's peer identity (which process is at the other end of the socket). Killing `kkd` between those two points leaves a state that the next start recovers from. It never leaves two servers.
- **Approvals.** `kk init` and `kk new` each run only after a one-shot approval of their plan. That is a [human approval](appendix-a-glossary.md#human-approval) through the enrolled presenter, or a [policy approval](appendix-a-glossary.md#policy-approval) from a matching rule. A replayed or expired approval is refused and changes nothing. A caller with no terminal is refused with exit code 3 when no rule matches, and nothing changes.
- **Automation policy.** An activated policy can stand in for the human's confirmation, and for nothing else.
  - A matching `allow` rule lets `kk init` and `kk new` run with no terminal and no prompt. `kk` prints the plan and the rule's name.
  - A matching [`require-human`](appendix-a-glossary.md#require-human) rule beats any `allow` rule, and it matches whatever labels the plan carries. An `allow` rule does not match a plan that carries a [risk label](appendix-a-glossary.md#risk-label) the rule does not accept.
  - An edited [`[automation]`](11-configuration.md#automation-keys) section changes nothing until [`kk automation apply`](09-commands.md#kk-automation-apply) [activates](04-authority.md#activating-a-policy) it. That takes a foreground presenter confirmation or the [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential).
  - A `PolicyApproval` is single-use and bound to the [plan digest](appendix-a-glossary.md#close-plan-fingerprint). One that is replayed, expired, or [drifted](appendix-a-glossary.md#drift) is refused.
  - A plan that a safety proof refuses is still refused under `accept = ["*"]`.
  - Each `PolicyApproval` writes one [audit row](appendix-a-glossary.md#ext-audit-log) with the rule name, policy [digest](appendix-a-glossary.md#ext-hash), [principal](appendix-a-glossary.md#ext-principal), operation, and risk labels.
- **Headless first run.** On a machine with no human, no desktop session, and no enrolled presenter, this sequence succeeds from flags alone: `kk daemon install`; `kk automation apply --admin-credential-file <path>`; [`kk automation credential create <name> --admin-credential-file <path>`](09-commands.md#kk-automation-credential); then `kk init` and `kk new` with the automation credential.
  - `kk daemon install` asks no question. This first install needs no credential, creates the Admin bootstrap credential, and prints its path.
  - `kk init` begins its approval with the automation credential, not Admin, and needs an `init` rule.
  - An operation with no matching rule [fails closed](appendix-a-glossary.md#fail-closed) (it is refused) with exit code 3.
- **No UI.** The whole Stage 1 path runs with zero attached kiki clients, no Rex app, and no desktop session. The Rex server starts and serves with no client. See [headless](appendix-a-glossary.md#headless).
- **No prompt without a terminal.** With no terminal, `kk` never prompts. A command that would ask a question fails, changes nothing, and names the flag that answers it.
- **Scripting surface.** Every Stage 1 command prints its final result as [JSON](appendix-a-glossary.md#ext-json) under `--json`, and the flag changes rendering (how the result is printed) only.
  - Each exit code from `0` to `5` is observed in its own case. Code `6` is observed with [`kk wait`](09-commands.md#kk-wait) in Stage 2.
  - `kk events` prints one thread's events and the repo-wide events, replays from `--since <cursor>` (a [saved place](appendix-a-glossary.md#ext-cursor) in the stream) with no gap, and keeps printing under `--follow`.
- **Launcher verification.** A launcher report is refused when its caller is not a child of the current server process, or when Rex does not name the caller as the reported block's `child`. A report left over from a previous server lifetime binds nothing and closes nothing, whatever Rex id it names.
  - A launcher that finds itself outside its planned [working directory](appendix-a-glossary.md#ext-working-directory) claims nothing and exits. Rex starts a program in the home directory, with no error, when the requested directory is missing.
  - A repeat of an accepted report from the same process identity gets the same answer. A different process that asks for a role already taken is refused and exits.
  - `agent` is the only [required role](appendix-a-glossary.md#required-role). A `shell` or [`ui`](appendix-a-glossary.md#ui-role-pane) launcher that does not report within [`[timeouts] launcher_report`](11-configuration.md#timeout-keys) is recorded as absent with a warning, and provisioning still succeeds.
- **Gated launch.** With crash injection at every creation step, the harness never runs before these are [durable](appendix-a-glossary.md#ext-durable): the journal, credential, exclusive settings, live head, checkpoint, and [terminal binding](appendix-a-glossary.md#terminal-binding).
  - The thread is `Creating` or `CreateFailed` until the matching ready handshake.
  - The ready handshake comes from `kk-hook` at the harness's session-start hook. It reaches `Active` for real [Claude Code](appendix-a-glossary.md#ext-claude-code) and for real Codex.
  - A handshake that does not arrive within `[timeouts] ready_handshake` ends in `CreateFailed`.
  - Each launch proves that kiki's hook is the only matching pre-tool hook. A competing hook [fixture](appendix-a-glossary.md#fixture) fails the launch before the agent receives a prompt.
  - A Rex success reply, a visible pane, or an activated gate alone never produces `Active`.
- **Duplicate provisioning.** Provisioning is one create call that makes every pane or none. The candidate build has no working request key, so a repeated call can make a second [Rex session](appendix-a-glossary.md#rex-session). Drop the reply to the create call, and crash `kkd` before it and after it, each in turn.
  - Recovery ends with exactly one bound terminal group and exactly one harness process for the thread.
  - If a second group was created, its launchers were refused and never started a harness. Its disappearance is confirmed from a snapshot and the OS rather than assumed.
  - No run produces two harness processes in one workspace.
- **Harness exit.** The harness exiting and the launcher exiting give different results.
  - Killing the harness under a live launcher retires the [incarnation](appendix-a-glossary.md#incarnation) and shows the agent `blocked`. The thread is not [`ProjectionDiverged`](appendix-a-glossary.md#projection-divergence).
  - Killing the launcher raises `TerminalMissing`. Rex closes the launcher's block and its window. The Rex session stays, even when it is left empty, and kiki does not take it for a live group.
- **[Compensation](appendix-a-glossary.md#compensation) limits.** Compensation is the automatic cleanup of a failed creation.
  - A creation that fails before the gate opens, in a group holding only kiki's launchers, cleans up after itself.
  - A creation that fails after the harness ran, or after the human opened a pane, stops in `CreateFailed` with the workspace and the terminal group intact.
- **Launcher transparency.** Through the launcher and the kiki client, real Claude Code and real Codex each receive input, resize, interrupt, mouse, and paste correctly, and scroll mode and copy work. The harness exiting leaves the pane and an exit report, not a vanished pane.
- **Kiki client.** `kk attach` opens the kiki client in an ordinary terminal and over SSH, with no Rex app installed.
  - It shows the thread's terminals and the list of thread names in the thread sidebar.
  - `kk attach` never starts a server. With `kkd` unreachable it fails.
  - Opening and closing a client changes no thread state and stops no process.
- **First paint.** A program prints without pause while a client attaches. The client's screen matches the program's real output: nothing is missing and nothing is drawn twice.
  - This is the largest unproven part of the client. Rex can return the current screen as plain [escape sequences](appendix-a-glossary.md#ext-escape-code), and it can stream a terminal's output, and each was measured alone. Joining the two with no gap and no repeat has not been shown. Reading the snapshot at the start of Rex's stream is the other route.
  - This criterion stays open without blocking Stage 2. It blocks the [acceptance gate](appendix-a-glossary.md#acceptance-gate). The contract is not weakened to close the gate.
  - If neither route has passed by the Stage 2 exit, what to do next is decided then, as a new decision record.
- **Checkpoint evolution, part one.** Kiki tracks the checkpoint bookmark through jj's own rewrites and reports other moves.
  - `jj undo` of a tracked succession pops the [expected target](appendix-a-glossary.md#expected-bookmark-target) back (returns it to its earlier value) with no issue.
  - A [conflicted](appendix-a-glossary.md#ext-conflict) bookmark is reported as conflicted even when one of its targets is the expected commit.
  - The first edit after `kk new` snapshots, rewrites the checkpointed commit, and moves the bookmark. Kiki records a native succession (jj moved the bookmark to the commit's new version) and raises no issue.
  - `jj new` and `jj commit` leave the bookmark where it was. Status reads `current` while the new head is empty and undescribed, and `behind` once it has content.
  - `jj describe` and a [rebase](appendix-a-glossary.md#ext-rebase) are successions.
  - An external `jj bookmark move` raises [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved).
  - Divergent (competing) successors raise [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted).
  - `jj abandon` of the bookmarked commit hides the commit and deletes the bookmark. It raises [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned).
  - `jj split` of the bookmarked live head is accepted as a different-change succession on the owned chain.
  - A different-change successor that lands on the thread's base is `BookmarkMoved`, because the base is not on the owned chain.
  - `jj op abandon` of an operation in the middle of the log is detected as rewritten operation history. The watcher does not treat the changed [operation ids](appendix-a-glossary.md#ext-operation) as new work.
- **Audit at start.** Killing the launcher, or the server, while `kkd` is down is found at the next `kkd` start. The audit raises `TerminalMissing`. The orphan scan raises `OrphanedProcess` for a recorded process that survived.
- **jj reads.** Every jj read `kkd` runs is pinned to an exact operation id and ignores the [working copy](appendix-a-glossary.md#ext-working-copy) (a [pinned read](appendix-a-glossary.md#pinned-read)).
  - The only unpinned commands are the closed list in [Invariants](02-invariants.md#operation-history-is-a-dag). Each runs under the per-repo [repo jj lock](appendix-a-glossary.md#repo-jj-lock), and the working-copy commands run only after a single-head sample.
  - A test that counts operations shows `kk ls` and the watcher create none, snapshot nothing, and never merge operation heads.

### Stage 2: restart, reconciliation, and safe close

Add [`kk switch`](09-commands.md#kk-switch), [`kk close`](09-commands.md#kk-close), [`kk reopen`](09-commands.md#kk-reopen), [`kk repair`](09-commands.md#kk-repair), the rest of the [projection](appendix-a-glossary.md#projection) audit, and the freeze, resume, and termination halves of [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor). Add [`kk wait`](09-commands.md#kk-wait) and the [`command`](11-configuration.md#the-command-provider) notification provider, and extend [`--json`](09-commands.md#output-for-scripts) to the commands this stage ships.

Add a second [thread](appendix-a-glossary.md#thread) and a second attached client at the start of this stage. They expose two faults that a single-pane demo hides: actions on the wrong target, and focus changes sent to every client.

Stage 2 gate:

- **[Follow-up prompt](appendix-a-glossary.md#ext-prompt).** For each supported [Claude Code](appendix-a-glossary.md#ext-claude-code) and [Codex](appendix-a-glossary.md#ext-codex) version, prove a later turn in the same running [harness](appendix-a-glossary.md#harness) session with no viewer. [D-0012](https://github.com/skeswa/kiki/blob/main/journal/decisions/0012-submit-follow-up-prompts-as-user-turns.md) records the design. [Race](appendix-a-glossary.md#ext-race-condition) submission with a permission prompt, [agent](appendix-a-glossary.md#ext-agent) replacement, and a lost reply. See [`kk prompt`](09-commands.md#kk-prompt). A missing proof blocks acceptance for that harness until the interface exists or a new decision changes scope.

- **Client changes.** Closing a [kiki client](appendix-a-glossary.md#kiki-client), killing one, and opening a second one change nothing in kiki's recorded state and stop no process.
  - With two clients of different sizes on one thread, each terminal takes the size of the client that owns it, and both clients draw it correctly.
  - A client whose connection drops reconnects, reads the state again, and ends with a correct screen.
- **[`kkd`](appendix-a-glossary.md#kkd) restart.** Killing and restarting `kkd` while agents run leaves every agent running. Once Stage 3 ships, there is one exception: an [incarnation](appendix-a-glossary.md#incarnation) that the [unknown-batch rule](05-cascade.md#when-the-passthrough-cache-is-lost) must restart.
  - `kkd` verifies the same [server instance](appendix-a-glossary.md#server-instance), reconciles from a snapshot, and continues the same bindings and incarnations, with that one exception.
  - In-flight [sagas](appendix-a-glossary.md#saga) resume from their journals.
- **Provisioning moves no one.** Two clients are attached and viewing two different threads.
  - Creating a thread, reopening one, a terminal-restart repair, and cleaning up a duplicate group move neither client's view.
  - Each kiki client keeps its own view in its own process, and kiki never calls [Rex](appendix-a-glossary.md#rex)'s shared focus methods. See [Terminal runtime](13-architecture/terminal-runtime.md#caller-local-focus).
  - If this fails, the fix belongs in the kiki client. The criterion is not dropped.
- **Server restart.** Stop and restart the Rex server gracefully, and separately kill it.
  - Afterwards:
    - the server instance differs;
    - the server is empty: no [Rex session](appendix-a-glossary.md#rex-session) and no block comes back;
    - no program is started again.
  - A [socket](appendix-a-glossary.md#ext-unix-socket) file left behind by a killed server does not stop the next start, and it is never taken for a running server.
  - Every thread bound to the old instance reads [`ProjectionDiverged`](appendix-a-glossary.md#projection-divergence) with [`TerminalMissing`](appendix-a-glossary.md#terminalmissing), and none reads `Active`.
  - Rex resumes no agent on its own.
  - A `kk repair` restart ([`restart-terminal`](appendix-a-glossary.md#restart-terminal)) does these things before `Active`:
    - it lists the [remnant](appendix-a-glossary.md#remnant-container) and [unbound containers](appendix-a-glossary.md#unbound-container) tied to the thread, if any, with their [processes](appendix-a-glossary.md#ext-process);
    - it checks that no recorded process survives outside the listed containers;
    - it freezes their processes and proves that each listed container holds exactly the processes recorded at freeze;
    - it disposes of them with [verified exit](appendix-a-glossary.md#verified-exit);
    - it runs the holder scan and the [orphan scan](appendix-a-glossary.md#orphan-scan) again;
    - it provisions a fresh [terminal group](appendix-a-glossary.md#terminal-group);
    - it issues a rotated [credential](appendix-a-glossary.md#ext-credential), regenerated settings, a new gate, and a new handshake.
- **A server that restored its sessions.** Run a server on kiki's socket with Rex's restore turned on, as `kkd` never does.
  - The same Rex session and block ids come back, running login [shells](appendix-a-glossary.md#ext-shell).
  - `kkd` records the server as `Unverified` and provisions nothing on it. No returning id, label, or [working directory](appendix-a-glossary.md#ext-working-directory) binds anything to a thread.
  - Its exit is [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server).
- **Failed terminal restart.** `restart-terminal` is a journaled lifecycle operation with its own step list.
  - Fail it after provisioning. `TerminalMissing` stays open and the thread stays `ProjectionDiverged`.
  - The half-made group is removed by [`cleanup-failed-restart`](appendix-a-glossary.md#cleanup-failed-restart), under the same limits as [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create).
  - If its freeze of remnant processes returns `Unknown`, it takes verified resume and the plan stops.
- **Unbound container.** Kill the `agent` [launcher](appendix-a-glossary.md#pane-launcher) in a group that also holds a `user` [pane](appendix-a-glossary.md#ext-pane), so the group survives.
  - The binding ends and the thread raises `TerminalMissing`. The surviving group is an unbound container (one with no current binding).
  - Its processes are terminal members (processes in a container on the current server). No `OrphanedProcess` is raised for them.
  - `restart-terminal` and [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal) each list that container with its processes and dispose of it.
  - A copy of the agent that the human started by hand in the surviving pane is on that list and is gone before the new agent starts.
  - No surviving container is reused.
- **Moved window.** Move the window that holds one thread's `agent` block into another thread's Rex session.
  - The first thread raises [`TerminalMoved`](appendix-a-glossary.md#terminalmoved), and [boundary mutation](appendix-a-glossary.md#safe-boundary) (changes made at a safe boundary) is blocked for it. The other thread sees only new `user` panes.
  - Kiki never adopts the new location.
  - Moving the window back clears the issue with no repair.
  - Otherwise `restart-terminal` lists the moved blocks by id and ends their processes with verified exit. It does not close the other thread's Rex session.
- **Close without a terminal.** `close-without-terminal` follows the general close order. Nothing is terminated before the final proof. A failure before the final proof resumes the frozen processes and leaves every file in place.
- **Server replacement.** Change [`[terminal] rex_bin`](11-configuration.md#terminal-keys) or [`[paths] rex_dir`](11-configuration.md#path-keys) while a server instance is open.
  - `kkd` does not start a second server. It keeps the old one and reports that a change is pending.
  - `kk repair --server` offers [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server). The plan lists every thread and process the replacement stops, and it needs a one-shot approval.
  - Once approved, it stops the old server with verified exit and then starts a new one.
  - The same plan is the exit for a server that `kkd` did not start.
- **Event loss.** Force the control connection to drop, so that events are lost.
  - Kiki resyncs from a snapshot, detects a group closed during the gap, and republishes the [runtime label](appendix-a-glossary.md#runtime-label).
  - A label overwritten by another socket caller is republished and is never read as input.
- **[Caller-local focus](appendix-a-glossary.md#caller-local-focus).** Two kiki clients are attached and viewing different threads.
  - `kk switch` typed in a pane that one client is focused on moves only that client.
  - A `kk switch` run by an agent's [tool call](appendix-a-glossary.md#ext-tool-call), or from a pane nobody is focused on, resolves [`NoCallerClient`](appendix-a-glossary.md#nocallerclient), moves no one, and exits with code 4.
  - So does a `kk switch` typed in a pane that both clients are focused on.
  - `kk switch --all-clients` moves every kiki client and says so.
  - Kiki calls none of Rex's shared focus methods, and it moves no [Rex app](appendix-a-glossary.md#rex-app).
  - This criterion needs nothing from Rex. All of it must pass at Stage 2.
- **[Orphan](appendix-a-glossary.md#orphan) recovery.** Use a harness [fixture](appendix-a-glossary.md#fixture) that ignores [hangup](appendix-a-glossary.md#ext-hangup) and writes into the [workspace](appendix-a-glossary.md#workspace), then kill the terminal server.
  - The harness survives and appears in no [terminal view](appendix-a-glossary.md#terminal-view).
  - Kiki reports [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess) with the harness's recorded identity, starts no replacement agent in that workspace, and refuses to forget or delete it.
  - The [repair plan](appendix-a-glossary.md#repair-plan) is [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans), with a one-shot approval. It terminates exactly the recorded identities, verifies their exit, and unblocks.
  - Repeat with a harness that leaves its [session](appendix-a-glossary.md#ext-session) during a graceful server stop.
  - Repeat with a [harness remnant](appendix-a-glossary.md#harness-remnant): kill the harness under a live `agent` launcher while its tool child keeps running, so no incarnation is live. The child is an orphan even though kiki never recorded it. `terminate-orphans` runs freeze discovery (the search for processes to stop) starting at the launcher, records what it finds under the approval, and terminates it with verified exit.
  - Then repeat the server kill with a tool child kiki never recorded. Its launcher is gone, so it is not a harness remnant, and no `OrphanedProcess` is raised. The [`restart-terminal`](appendix-a-glossary.md#restart-terminal) plan's holder scan names the child by pid and command and stops. Kiki does not signal it.
- **Quiescence.** The [process quiescence proof](appendix-a-glossary.md#process-quiescence-proof) shows that every process in the group, and every other [holder](appendix-a-glossary.md#holder) of the workspace, is accounted for and stopped. Freeze a group with an agent, a shell, a [`user` pane](appendix-a-glossary.md#user-pane), a background job, and a process that forks during the freeze. (To freeze is to stop processes without killing them.)
  - The discovered set grows until two consecutive samples match.
  - A process that was already stopped stays stopped after resume.
  - An unrecorded process holding a file in the workspace makes the result `Unknown`.
  - Each of these preserves the files and takes [verified resume](appendix-a-glossary.md#verified-resume):
    - a pane split during the freeze,
    - a file written between the freeze and the [final proof](appendix-a-glossary.md#final-proof),
    - a frozen process holding a [jj](appendix-a-glossary.md#ext-jj) repository [lock](appendix-a-glossary.md#ext-lock),
    - a step that runs past [`[timeouts] frozen_step`](11-configuration.md#timeout-keys) before termination begins, or
    - a set that does not stabilize within `[timeouts] freeze_stabilize`.
  - A process that joins a listed container between [preflight](appendix-a-glossary.md#preflight) and the freeze is not drift. It is covered by the plan's container-scope statement, recorded at the freeze, and terminated with the rest.
  - Verified resume proves every role that was live at freeze time. A pane the user had closed before the freeze does not fail it.
  - Killing `kkd` in the middle of a freeze leaves no process stopped: recovery resumes every journaled row.
  - A [holder](appendix-a-glossary.md#holder) the approved plan names is accepted. Any other makes the result `Unknown`, and the report names its pid, its command, and how to clear it.
  - Where the [adapter](appendix-a-glossary.md#ext-adapter) proves [agent quiescence](appendix-a-glossary.md#agent-quiescence), `kk close` on a working agent stops in preflight and says why. Where it does not, preflight goes on with the warning, and a working agent shows up as [approval drift](appendix-a-glossary.md#approval-drift) and a verified resume.
  - A failed final check resumes and verifies the same processes and the same terminal group. A failed resume becomes `CloseFailed`, never a dead `Active`.
- **Termination order.** Close a group containing a process that handles hangup by writing a file.
  - Kiki kills each frozen process while it is still stopped and before the runtime closes anything. So the handler never runs and nothing is written after the final proof.
  - A write that does land after the final proof is caught by the [post-exit filesystem recheck](appendix-a-glossary.md#post-exit-filesystem-recheck): the directory remains and the thread is `CloseFailed`.
  - Rex's success reply decides nothing.
  - Once termination has begun, a failure or an expired `[timeouts] verified_exit` wait is `CloseFailed`. It is never a resume.
- **Replacement incarnation.** Kill a harness while its tool child keeps running. The [`restart-agent`](appendix-a-glossary.md#restart-agent) plan refuses to open a gate until the launcher's [process tree](appendix-a-glossary.md#ext-child-process) is empty, and reports the remnant as `OrphanedProcess`. The same check for the [cascade](appendix-a-glossary.md#cascade-reconciliation)'s own replacement is a Stage 3 criterion.
- **Context resolution.** A process that survived an earlier server lifetime with a stale Rex id in its environment resolves no thread from that id.
- **Close under restart.** Crash `kkd`, and separately restart the Rex server, at every `CloseCommit` step.
  - Before the final proof the thread resumes or fails loudly.
  - After it, recovery re-verifies exit by recorded identity and completes.
  - No path deletes a workspace on the strength of a returning id, an empty Rex session, or a missing pane.
- **Checkpoint evolution, part two.** Close a thread, then rewrite one of its [ancestors](appendix-a-glossary.md#ext-ancestor) from another workspace.
  - The closed thread's [bookmark](appendix-a-glossary.md#bookmark) follows to a same-change successor.
  - Kiki advances the [expected target](appendix-a-glossary.md#expected-bookmark-target) and the archived head together and raises no issue.
  - `kk reopen` recreates the workspace at that commit.
  - A different-change move on a closed thread raises [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved).
- **Bookmark repair.** Each bookmark plan does what [Commands](09-commands.md) says, and no more.
  - [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) puts the bookmark back on the expected target, with no approval in the thread's own context. It is not offered while the expected target is hidden.
  - [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark) and [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target) place the bookmark on the [live head](appendix-a-glossary.md#live-head) or on a commit on the [owned chain](appendix-a-glossary.md#owned-chain), after a one-shot approval. That includes a commit behind the expected target. Both refuse a commit off the owned chain.
  - After `jj edit` of an earlier commit the relationship reads `ahead`. `kk close` refuses until `choose-bookmark-target` is applied.
  - [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) makes an abandoned expected target visible again. A closed thread with an abandoned checkpoint appears on [`kk ls --all`](09-commands.md#kk-ls) and `kk repair`, raises no loud [attention event](appendix-a-glossary.md#attention-event), and blocks only `kk reopen`.
  - An ordinary checkpoint never passes [`--allow-backwards`](09-commands.md#who-may-move-the-bookmark-where). Only those four plans may.
- **Rewritten operation history.** Run `jj op abandon` on an operation in the middle of the log, then move one thread's bookmark by hand.
  - Kiki raises one repo-level [`OperationHistoryRewritten`](appendix-a-glossary.md#operationhistoryrewritten) issue and no per-thread bookmark issue for the gap.
  - `kk repair --repo` shows the [`reanchor-history`](appendix-a-glossary.md#reanchor-history) plan with every affected thread and its observed bookmark state.
  - After a one-shot approval with repo scope, each thread whose bookmark is on its live head or owned chain gets a fresh placement. Every other listed thread gets its ordinary per-thread issue.
- **Workspace repair.** Delete a thread's workspace directory, forget its jj workspace record, and move its directory, each in turn. Kiki raises [`WorkspaceDirectoryMissing`](appendix-a-glossary.md#workspacedirectorymissing), [`WorkspaceRecordMissing`](appendix-a-glossary.md#workspacerecordmissing), and [`WorkspacePathMismatch`](appendix-a-glossary.md#workspacepathmismatch). The plans [`recreate-workspace`](appendix-a-glossary.md#recreate-workspace), [`reattach-workspace`](appendix-a-glossary.md#reattach-workspace), and [`repoint-workspace`](appendix-a-glossary.md#repoint-workspace) clear them.
- **Failed [lifecycle states](appendix-a-glossary.md#thread-lifecycle-states).** A `CloseFailed` thread is finished by [`retry-close`](appendix-a-glossary.md#retry-close). A `CreateFailed` thread and a failed reopen are cleaned up by `cleanup-failed-create` and `cleanup-failed-reopen`.
- **Thread identity.** A thread keeps the same [`thread_id`](03-threads.md#thread-identity) through close, reopen, a terminal restart, and adoption of an external bookmark rename.
- **Unregister.** [Unregister](09-commands.md#repo-registry) removes a repo from kiki's list, and either deletes or keeps the repo's state directory. [D-0016](https://github.com/skeswa/kiki/blob/main/journal/decisions/0016-fence-repo-unregister.md) records the rules. Both modes refuse live or unfinished work. A matching approval fences the registration (blocks new work on it) and drains existing work (lets it finish) before removal. A successful delete removes the old state directory. A successful keep preserves it. Both invalidate old credentials, preserve source history, and allow a fresh registration with a new [UUID](appendix-a-glossary.md#ext-uuid) only after completion.
- **Attention notifications.** Each of these fires exactly one notification at its configured level: a blocked agent, a crashed agent, a failed lifecycle operation, and a [projection issue](appendix-a-glossary.md#projection-issue). Setting an event's key to `silent` stops the notification and leaves the status mark.
- **Command notifications.** With `[notifications] command` set in the user config file and no desktop session, [`os_provider = "auto"`](11-configuration.md#transport-keys) resolves to `command`. `kkd` runs the program once per `loud` event, with the event as [JSON](appendix-a-glossary.md#ext-json) on its [standard input](appendix-a-glossary.md#ext-standard-streams). A slow or failing program is stopped at the [timeout](appendix-a-glossary.md#ext-timeout) and is not retried. With no `command` set on such a host, `auto` resolves to `off`.
- **`kk wait`.** `kk wait --for <state>` exits 0 when the thread reaches `quiescent`, `blocked`, `closed`, or `issue`, and exits 6 when `--timeout` runs out first. The `conflicted` and `goal-complete` states are checked in Stage 3, with the cascade and the goal report that produce them.
- **Snapshot preparation.** Stage 2 close uses the clean/dirty [workspace probe](05-cascade.md#workspace-probe) and [`kk thread snapshot`](09-commands.md#kk-thread-snapshot), which records edits before a close. [D-0014](https://github.com/skeswa/kiki/blob/main/journal/decisions/0014-prepare-dirty-checkpoints-separately.md) records why they are separate. Authorize a snapshot on a dirty thread (one with unsnapshotted edits), recover its result after a lost reply, and begin a fresh close against its recorded head. Without quiescence, prove a fresh batch can be held for this operation. A timeout or active writer leaves the head unchanged.
- **[Headless](appendix-a-glossary.md#headless) lifecycle.** With zero attached kiki clients, and under an [automation credential](appendix-a-glossary.md#automation-credential) and an activated policy, `kk close`, `kk reopen`, and the `restart-agent` repair each run to their end state. Every safety proof still runs. The script is not the thread, so the `restart-agent` repair needs a rule that allows [`thread-op`](appendix-a-glossary.md#thread-op).
  - A close whose plan carries `live-processes` or `work-loss` runs only under a rule that accepts those labels. Otherwise it is refused with [exit code](appendix-a-glossary.md#ext-exit-code) 3 and nothing is frozen.
  - With proven [`attention_events`](13-architecture/harness-adapter.md#the-permission-prompt-signal), a harness permission prompt raises `agent_blocked` in [`kk events`](09-commands.md#kk-events). Without that proof, check that a crash reports the blocked state. Kiki does not answer the prompt.

### Stage 3: follows and cascade

Promote the [cascade](appendix-a-glossary.md#cascade-reconciliation) proof of concept into the [daemon](appendix-a-glossary.md#ext-daemon). Build these:

- the rest of [`OpLogWatcher`](appendix-a-glossary.md#op-log-watcher), [`OpAttribution`](13-architecture/op-log-watcher.md#op-attribution), and [`AncestryQuery`](13-architecture/crates.md#where-each-named-module-lives);
- [`CascadeOrchestrator`](05-cascade.md#reconciliation-lock-and-ordering);
- [`WorkspaceProbe`](appendix-a-glossary.md#workspaceprobe);
- [`WorkspaceRecovery`](appendix-a-glossary.md#workspacerecovery);
- the cascade half of [`kk-hook`](appendix-a-glossary.md#kk-hook);
- and then [`kk thread detach`](09-commands.md#kk-thread-detach), [`kk log`](09-commands.md#kk-log), [`kk status`](09-commands.md#kk-status), [`kk config get|show`](09-commands.md#kk-config), and the audit reads.

Stage 3 gate:

- every numbered proof in the proof of concept, now through the daemon and with the [harness](appendix-a-glossary.md#harness) running under the [pane launcher](appendix-a-glossary.md#pane-launcher) in a [terminal group](appendix-a-glossary.md#terminal-group);
- **[Hook](appendix-a-glossary.md#ext-hook) budget.** Stop [`kkd`](appendix-a-glossary.md#kkd) and verify that the tool is denied at [`hook_connect`](11-configuration.md#timeout-keys), with and without a [marker](appendix-a-glossary.md#barrier-marker). Hold reconciliation past `slow_path` and verify that each sibling call gets a blocking denial.
- **Admission [cache](appendix-a-glossary.md#ext-cache).** Restart `kkd` while a [`PassThrough`](appendix-a-glossary.md#batch-admission) batch (one kiki let run) is in flight. The next pre-tool call from that [incarnation](appendix-a-glossary.md#incarnation) is treated as an unknown in-flight batch, unless its payload proves it is the first call of a new [model turn](appendix-a-glossary.md#model-turn). `kkd` blocks it, [hard-pauses](appendix-a-glossary.md#hard-pause) the incarnation with files untouched, and starts a replacement.
- **Unknown batch after a freeze.** Start a close while a [tool batch](appendix-a-glossary.md#tool-batch) is in flight, and force a [verified resume](appendix-a-glossary.md#verified-resume). Kiki hard-restarts the incarnation to a clean boundary with files untouched.
- **Cascade replacement.** Kill a harness while its tool child keeps running, with an [intent](appendix-a-glossary.md#sync-intent) pending. The cascade's replacement refuses to open a gate until the launcher's [process tree](appendix-a-glossary.md#ext-child-process) is empty, and reports the remnant as [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess).
- **Hard pause recovery.** Kill `kkd` in the middle of a hard pause, at each [`pause_state`](13-architecture/schema.md#terminals-and-processes). Recovery rolls the pause forward to the kill. It never resumes the harness that was being retired.
- **Close a parent that has children.** Close a [thread](appendix-a-glossary.md#thread) that two threads follow, one with an idle [agent](appendix-a-glossary.md#ext-agent) and one with a working agent.
  - Each child is reconciled or detached inside the close, in the journaled child steps.
  - Parent thread [lock](appendix-a-glossary.md#ext-lock), then child thread lock, then the [repo jj lock](appendix-a-glossary.md#repo-jj-lock) is the only lock order taken.
  - A crash at any child step resumes the same plan.
  - Without `--discard-pending`, no pending parent work is thrown away.
- **Reconciliation with no agent.** A thread whose harness has exited, and whose remnant check has passed, is reconciled at once. It does not wait for a hook that will never come.
- **[`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof).** For each harness, a replacement incarnation receives the saved payload as its first input, its session-start hook reports the startup delivery id, and its first pre-tool call acknowledges the intent.
- **Conflict notification.** A cascade whose result contains [jj conflicts](appendix-a-glossary.md#ext-conflict) fires exactly one attention notification, and the thread's cascade state reads `conflicted`.
- **Exhausted delivery and abandoned parent.** An intent whose delivery attempts are exhausted fires exactly one attention notification. So does abandoning a followed parent's [live head](appendix-a-glossary.md#live-head) or owned revisions; the child then shows [topology](appendix-a-glossary.md#ext-topology) divergence.
- **Goal complete.** An agent that reports its goal complete gets the `finished` status mark at `soft`, and no OS notification. [`kk wait --for goal-complete`](09-commands.md#kk-wait) then exits 0, and `kk wait --for conflicted` exits 0 for a conflicted cascade.
- **Detach.** `kk thread detach` with no argument detaches the contextual thread from its parent. The child keeps its commits and stops receiving cascades. The parent's later commits raise no intent for it.
- **`kk log` and `kk status`.** For a three-thread stack, `kk log` prints the stack with the current thread expanded. `kk status` prints the live head, the [bookmark](appendix-a-glossary.md#bookmark), the [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship), and the cascade state. Both stay readable with `NO_COLOR=1`, and both print the same facts under [`--json`](09-commands.md#output-for-scripts).
- **Configuration reads.** `kk config get <key>` prints the effective value and the layer it came from. `kk config show` prints the merged configuration with the layer each value came from.
- **Audit reads.** [`kk thread audit`](09-commands.md#kk-audit) lists the contextual thread's own rows. `kk audit log` runs only after a one-shot approval, and every accepted and rejected call made during the gate appears exactly once.
- **[jj](appendix-a-glossary.md#ext-jj) concurrency.** Produce two operation heads from concurrent commands.
  - The watcher records both, classifies each head's view without merging them, and blocks checkpoint-dependent lifecycle steps while the views disagree.
  - Kiki's own mutations name one exact head. When another operation lands at the same moment and leaves two heads, the journal that made the mutation owns the integration and raises no issue.
  - When a lifecycle step needs a single view, kiki integrates deliberately and attributes that operation.
  - A run of [`kk ls`](09-commands.md#kk-ls), `kk status --no-jj`, and watcher [polling](appendix-a-glossary.md#ext-polling) during the divergence creates no operation.
- **Dirty stale update.** `jj workspace update-stale` over unsnapshotted edits exits successfully while the edits live only in a divergent successor. Kiki never treats that success as preservation:
  - recovery lists successors at exact operations, and a [headless](appendix-a-glossary.md#headless) caller selects a verified result through the Stage 3 [`choose-recovery-successor`](05-cascade.md#recovery-steps) repair,
  - verifies where the edits are, and
  - does not resume on the tree that hides them.
- **Terminal signals are not boundaries.** The agent's screen is idle, [Rex](appendix-a-glossary.md#rex) reports the program's status as idle, and text is waiting in the [pane](appendix-a-glossary.md#ext-pane). Even so, no reconciliation runs and no intent is acknowledged until the harness boundary proofs in [Cascade](05-cascade.md) hold.
- **Cascade across a terminal restart.** Restart the Rex server with an intent [`Materialized` or `Delivered`](05-cascade.md#what-the-row-holds) but unacknowledged. The old incarnation is retired without acknowledgement. The restarted incarnation receives the saved payload through `RestartStartup` before any tool runs.

## Foundation order

Within the stages, build modules in this order. Each item names the stage that delivers it.

1. **Stage 1.** The base that hosts a thread:
   - minimal [`ConfigLoader`](11-configuration.md#precedence);
   - [`kk daemon install`](09-commands.md#kk-daemon-install);
   - [`kkd`](appendix-a-glossary.md#kkd) under the user's [service manager](appendix-a-glossary.md#ext-service-manager), with the [Rex](appendix-a-glossary.md#rex) server as its own service-manager unit;
   - `kkd --foreground` with a detached server where no service manager exists;
   - [`TerminalRuntime`](appendix-a-glossary.md#terminalruntime) with its Rex [adapter](appendix-a-glossary.md#ext-adapter) and [fake](appendix-a-glossary.md#fake), the [pane launcher](appendix-a-glossary.md#pane-launcher), [server-instance](appendix-a-glossary.md#server-instance) tracking, and [`TerminalClient::attach`](appendix-a-glossary.md#terminalclient);
   - with `attach`, the [kiki client](appendix-a-glossary.md#kiki-client)'s [terminal view](appendix-a-glossary.md#terminal-view) and the thread sidebar's list of [thread](appendix-a-glossary.md#thread) names.
2. **Stage 1.** [`AuthEnforcer`](04-authority.md#credential-and-capability-classes), the enrolled foreground [presenter](appendix-a-glossary.md#approvalpresenter), the [two-phase](appendix-a-glossary.md#ext-two-phase) one-shot approval broker, and scoped/unscoped [SQLite](https://www.sqlite.org/) [audit](04-authority.md#audit) interception (recording each call as it comes in). Then the [automation policy](appendix-a-glossary.md#automation-policy) engine with [risk labels](appendix-a-glossary.md#risk-label), [`PolicyApproval`](appendix-a-glossary.md#policy-approval), [automation credentials](appendix-a-glossary.md#automation-credential), and [`kk automation`](09-commands.md#kk-automation). The [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) of every later item use an automation credential.
3. **Stage 1.** The gated launch of a harness:
   - [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor) inventory with its OS adapter and fake, and the [orphan scan](appendix-a-glossary.md#orphan-scan);
   - [`ThreadLifecycleSaga`](13-architecture/crates.md#where-each-named-module-lives) for creation;
   - the database-backed [harness](appendix-a-glossary.md#harness) gate;
   - both adapters' [`launch_spec`](13-architecture/harness-adapter.md#what-each-part-is-for) and exclusive-hook proof;
   - [`kk-hook`](appendix-a-glossary.md#kk-hook) with the session-start ready report and a pass-through [pre-tool hook](appendix-a-glossary.md#ext-hook).
4. **Stage 1.** The [watcher](appendix-a-glossary.md#op-log-watcher) and the bookmark:
   - the watcher subset:
     - [`OpFrontierSampler`](appendix-a-glossary.md#frontier-sampler),
     - the op-DAG [cache](appendix-a-glossary.md#ext-cache),
     - [classifier](13-architecture/op-log-watcher.md#the-classifier) rules 0–6,
     - attribution of kiki's own operations ([`OpAttribution`](13-architecture/op-log-watcher.md#op-attribution)),
     - the ancestry query for the [owned chain](appendix-a-glossary.md#owned-stack) (`AncestryQuery`),
     - detection of rewritten operation history with silent [re-anchoring](appendix-a-glossary.md#re-anchoring), and
     - restart [catch-up](13-architecture/op-log-watcher.md#daemon-restart-catch-up) for [bookmarks](appendix-a-glossary.md#bookmark) and rewrites;
   - bookmark checkpointing with [successor](appendix-a-glossary.md#native-successor) tracking; and
   - the audit that raises [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) and the bookmark issues.
5. **Stage 1.** The [exit codes](appendix-a-glossary.md#ext-exit-code), [`--json`](09-commands.md#output-for-scripts) output, [`StreamRepoEvents`](13-architecture/grpc.md#streaming-events), and [`kk events`](09-commands.md#kk-events).
6. **Stage 2.** The rest of `ProcessSupervisor` (freeze, resume, and termination), then freeze/recheck close, and reopen.
7. **Stage 2.** `ProjectionReconciler`, the rest of the [projection](appendix-a-glossary.md#projection) audit, stable [repair plans](appendix-a-glossary.md#repair-plan), [`kk repair`](09-commands.md#kk-repair), [`kk repo unregister`](09-commands.md#repo-registry), attention notifications with the [`command`](11-configuration.md#the-command-provider) provider, and [`kk wait`](09-commands.md#kk-wait).
8. **Stage 2.** `TerminalClient` caller resolution, the in-memory list of attached clients in `kkd`, and [`kk switch`](09-commands.md#kk-switch).
9. **Stage 3.** The rest of `OpLogWatcher`, `OpAttribution`, and `AncestryQuery`: follows classification, and restart catch-up for follows and [cascade intents](appendix-a-glossary.md#sync-intent).
10. **Stage 3.** The [cascade](appendix-a-glossary.md#cascade-reconciliation), integrated with its half of `kk-hook` and [`PostToolBatch`](appendix-a-glossary.md#posttoolbatch-hooks):
    - [`CascadeOrchestrator`](05-cascade.md#reconciliation-lock-and-ordering) [base-transition](appendix-a-glossary.md#base-transition) classification;
    - [`WorkspaceProbe`](appendix-a-glossary.md#workspaceprobe)/[`WorkspaceRecovery`](appendix-a-glossary.md#workspacerecovery);
    - the batch [barrier](appendix-a-glossary.md#delivery-barrier) and delivery, both owned by the intent;
    - native [materialization](appendix-a-glossary.md#materialization); and
    - explicit advance.
11. **Stage 3.** [`kk config get|show`](09-commands.md#kk-config), [`LogRenderer`](appendix-a-glossary.md#logrenderer-statusrenderer), `StatusRenderer`, [`kk log`](09-commands.md#kk-log), [`kk status`](09-commands.md#kk-status), [`kk thread detach`](09-commands.md#kk-thread-detach), and the audit-read commands.

[v1.x polish](appendix-a-glossary.md#v1-x-polish) (enumerated in [Orientation](01-orientation.md)) builds on top of that, in this order:

1. Stack-aware [`kk publish`](09-commands.md#kk-publish), lazy GitHub validation, and editor integration.
2. [Transcript](appendix-a-glossary.md#thread-transcript) capture, human reads, and [durable](appendix-a-glossary.md#ext-durable) management of [provider consent](appendix-a-glossary.md#provider-egress-consent). Next, [reopen catch-up](appendix-a-glossary.md#catch-up) with consent. Then same-thread [MCP](https://modelcontextprotocol.io/), which also needs consent.
3. [Metadata ownership](08-metadata.md#ownership-ledger) (who wrote which name or text). With it come [auto-describe](appendix-a-glossary.md#auto-describe)/[auto-rename](appendix-a-glossary.md#auto-rename) and all the commands that change configuration.
4. The `shell` and [`ui`](appendix-a-glossary.md#ui-role-pane) [role panes](appendix-a-glossary.md#role-pane), the state [glyphs](appendix-a-glossary.md#ext-glyph) in the [thread sidebar](appendix-a-glossary.md#thread-sidebar), the [overlay TUI](appendix-a-glossary.md#overlay-tui), GitHub [polling](appendix-a-glossary.md#ext-polling) and comments, and auto-archive.

## Upstream dependencies

Nothing has to change in [Rex](appendix-a-glossary.md#rex) before the [acceptance gate](appendix-a-glossary.md#acceptance-gate) can pass. [Caller-local focus](appendix-a-glossary.md#caller-local-focus), which once needed a runtime feature, is now done by the [kiki client](appendix-a-glossary.md#kiki-client) itself.

The dependency carries a different risk. Rex is closed-source and in preview. Kiki cannot fork it or carry a patch. So every claim about Rex is measured again when the pinned version changes. A claim that stops being true is fixed in kiki's [adapter](appendix-a-glossary.md#ext-adapter) or recorded as a new decision.

- **The stage exit risk is the kiki client's first-paint gate.** It is kiki's own work, as the Stage 1 gate describes. If it has not passed by the Stage 2 exit, what to do next is decided at that exit. That is a new decision record, not an implementation detail.

  If the Stage 2 criterion "provisioning moves no one" fails, the fix also belongs in the kiki client, not upstream.

  Each optional request to Rex would replace adapter work that is already safe without it. The requests are:
  - a working request key,
  - a per-terminal environment option,
  - a termination receipt,
  - a [mutation fence](appendix-a-glossary.md#mutation-fence),
  - a documented start of the terminal stream, and
  - access tokens.

  Request one only when a stage shows the adapter path is too slow or too fragile.

## Acceptance integration gate

[Orientation](01-orientation.md#v1-contract) is the only list of what is in the [acceptance slice](appendix-a-glossary.md#acceptance-slice). The integration gate exercises every item in that ledger together, against:

- a real [jj](appendix-a-glossary.md#ext-jj) repo,
- a real [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) at the pinned candidate build, and
- each shipped [harness](appendix-a-glossary.md#harness): [Claude Code](appendix-a-glossary.md#ext-claude-code) and [Codex](appendix-a-glossary.md#ext-codex), on each supported platform.

The gate runs on one pinned [Rex](appendix-a-glossary.md#rex) build. It re-runs every stage gate above on that build, because results from an earlier build are not evidence for it. It also runs on Linux, because every Rex fact measured so far comes from macOS.

The gate runs unattended. It presents an [automation credential](appendix-a-glossary.md#automation-credential) and relies on an activated policy. It attaches a [kiki client](appendix-a-glossary.md#kiki-client), or uses a foreground presenter, only for the criteria that are about a client or a human.

Each ledger item has one observable criterion in a stage gate. The ones that are easy to miss are:

| Ledger item                                                                                          | Stage gate criterion                                                                                                                 |
| ---------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| approvals                                                                                            | Stage 1, "Approvals"                                                                                                                 |
| [automation policy](appendix-a-glossary.md#automation-policy)                                        | Stage 1, "Automation policy"                                                                                                         |
| [headless](appendix-a-glossary.md#headless) operation                                                | Stage 1, "Headless first run", "No UI", and "No prompt without a terminal"; Stage 2, "Headless lifecycle"                            |
| [exit codes](appendix-a-glossary.md#ext-exit-code) and [`--json`](09-commands.md#output-for-scripts) | Stage 1, "Scripting surface"                                                                                                         |
| [`kk events`](09-commands.md#kk-events)                                                              | Stage 1, "Scripting surface"                                                                                                         |
| [`kk wait`](09-commands.md#kk-wait)                                                                  | Stage 2, "`kk wait`"; Stage 3, "Goal complete"                                                                                       |
| [`command`](11-configuration.md#the-command-provider) notifications                                  | Stage 2, "Command notifications"                                                                                                     |
| [`kk repo unregister`](09-commands.md#repo-registry)                                                 | Stage 2, "Unregister"                                                                                                                |
| attention notifications                                                                              | Stage 2, "Attention notifications"; Stage 3, "Conflict notification", "Exhausted delivery and abandoned parent", and "Goal complete" |
| [`kk thread snapshot`](09-commands.md#kk-thread-snapshot)                                            | Stage 2, “Snapshot preparation”                                                                                                      |
| [`kk thread detach`](09-commands.md#kk-thread-detach)                                                | Stage 3, "Detach"                                                                                                                    |
| [`kk log`](09-commands.md#kk-log) and [`kk status`](09-commands.md#kk-status)                        | Stage 3, "`kk log` and `kk status`"                                                                                                  |
| [`kk config get\|show`](09-commands.md#kk-config)                                                    | Stage 3, "Configuration reads"                                                                                                       |
| audit reads                                                                                          | Stage 3, "Audit reads"                                                                                                               |

A [conflicted](appendix-a-glossary.md#ext-conflict) [cascade](appendix-a-glossary.md#cascade-reconciliation)'s notification is checked in Stage 3 ("Conflict notification"), with the cascade that raises it.

This chapter defines build order, not a second scope list. Passing the gate requires neither [`gh`](https://cli.github.com/) nor network access beyond the configured harness. [V1.x](appendix-a-glossary.md#v1-x-polish) work adds to the accepted coordinator. It cannot take the place of a missing ledger item.

## Budget

The expected v1 build budget is:

- [acceptance slice](appendix-a-glossary.md#acceptance-slice): 8-11 weeks, plus up to 1 week for the second [harness adapter](appendix-a-glossary.md#ext-adapter)'s launch-isolation and boundary proofs.
  - Three to four of those weeks are the terminal runtime adapter, the [pane launcher](appendix-a-glossary.md#pane-launcher), and [`ProcessSupervisor`](appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor), which the earlier tmux-based estimate did not carry.
  - These figures were set before kiki drew its own [terminal view](appendix-a-glossary.md#terminal-view). The [kiki client](appendix-a-glossary.md#kiki-client)'s terminal view is new work, and it is not yet counted in them.
  - The protocol, [sidecar](appendix-a-glossary.md#ext-sidecar), and orchestrator are shared. The Codex-specific work is the generated [`CODEX_HOME`](13-architecture/harness-adapter.md#codex), the version [fixtures](appendix-a-glossary.md#fixture), and the gate.
  - That extra week is not work left for the end. Stage 1 needs both adapters. So the [Codex](appendix-a-glossary.md#ext-codex) launch-isolation part of the week is spent before Stage 1 starts. That part is the two entry-gate proofs of step 2a:
    - launch isolation, which covers the generated `CODEX_HOME`, [`launch_spec`](13-architecture/harness-adapter.md#what-each-part-is-for), and the exclusive-hook proof; and
    - the [session-start hook](appendix-a-glossary.md#ext-hook).
  - The Codex boundary proofs (serial dispatch, the [delivery receipt](appendix-a-glossary.md#delivery-receipt), and [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof)) take the rest of that week, in parallel with Stages 1 and 2;
- first [v1.x](appendix-a-glossary.md#v1-x-polish) workflow tranche (publish and [transcript](appendix-a-glossary.md#thread-transcript)): 3-5 additional weeks;
- edge-case buffer (spare time for unusual cases): 1-2 weeks.

The buffer belongs to these cases:

- terminal reconciliation and process-supervision cases,
- core [op-log classification](13-architecture/op-log-watcher.md#the-classifier) and restart [catch-up](13-architecture/op-log-watcher.md#daemon-restart-catch-up) cases,
- exclusive hook-settings compatibility,
- parallel-batch barriers,
- lifecycle [compensation](appendix-a-glossary.md#compensation),
- [projection](appendix-a-glossary.md#projection) repair,
- [jj](appendix-a-glossary.md#ext-jj) op-id dedupe (handling each [operation id](appendix-a-glossary.md#ext-operation) only once), and
- [cascade](appendix-a-glossary.md#cascade-reconciliation) retry paths.

Additional [harness](appendix-a-glossary.md#harness) and version diagnostics, and non-core op-log compatibility cases, remain in their v1.x tranche. Transcript and UI-pane edge cases likewise do not consume the acceptance buffer.
