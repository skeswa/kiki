# Testing

Test kiki the way a person or a script uses it. Run a real command, then check what can be seen from outside: what the system does and what it stores. Private implementation details are not tested.

The default test is a very fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end). [Unit tests](appendix-a-glossary.md#ext-unit-test) are kept for logic that is really hard to understand. [D-0019](https://github.com/skeswa/kiki/blob/main/journal/decisions/0019-prefer-fast-end-to-end-tests.md) records this choice.

## End-to-end first

Start every new test as an [end-to-end test](appendix-a-glossary.md#ext-end-to-end). It drives the whole system at once, so it is also an [integration test](appendix-a-glossary.md#ext-integration-test): it checks that the parts work together.

Think of testing a bicycle. A unit test spins one wheel on a bench. An end-to-end test rides the bicycle, which is the only way to learn that the chain fits the gears. Most of kiki's risk is in the fit: [jj](appendix-a-glossary.md#ext-jj), [SQLite](appendix-a-glossary.md#ext-sqlite), [processes](appendix-a-glossary.md#ext-process), [hooks](appendix-a-glossary.md#ext-hook), and crashes meeting each other.

There are three kinds of test:

| Kind                                                                 | When to use it                                                    | When it runs                                                                                  |
| -------------------------------------------------------------------- | ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| [Fast end-to-end test](#what-a-fast-end-to-end-test-runs)            | Always the first choice                                           | On every check                                                                                |
| [Unit test](#when-a-unit-test-is-allowed)                            | Only for really complicated logic                                 | On every check                                                                                |
| [Live test](#integration-only-surfaces) against the outside programs | Facts that only the outside program or operating system can prove | Before a release, and when a pinned version changes. Run them more often where they are cheap |

### What a fast end-to-end test runs

A fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end) uses the real part by default. These are real:

- the [`kk`](appendix-a-glossary.md#kk) commands, with their printed output and [exit codes](09-commands.md#exit-codes)
- the whole [`kkd`](appendix-a-glossary.md#kkd) [daemon](appendix-a-glossary.md#ext-daemon), started by its normal startup code
- [gRPC](appendix-a-glossary.md#ext-grpc) over a [Unix socket](appendix-a-glossary.md#ext-unix-socket)
- [SQLite](appendix-a-glossary.md#ext-sqlite) and files on disk
- [jj](appendix-a-glossary.md#ext-jj), in a small scratch repository, unless the test needs a [jj result that cannot be produced on demand](#fakes)
- [`kk-hook`](appendix-a-glossary.md#kk-hook), wherever the test includes a [hook](appendix-a-glossary.md#ext-hook) call

Use a [fake](appendix-a-glossary.md#fake) (a stand-in) only when the real part:

- is too slow for the [speed rules](#speed-rules);
- needs a network, an account, or money; or
- cannot be made to show the case on demand, such as a lost reply.

For example, a real [harness](appendix-a-glossary.md#harness) calls a [model](appendix-a-glossary.md#ext-model), which is slow and costs money. So the `Harness` fake supplies a scripted harness. It is a small program that follows a fixed list of steps and runs the real `kk-hook` before each [tool call](appendix-a-glossary.md#ext-tool-call).

Tests usually start the whole daemon inside the test program, with its own state directory and the fakes it needs. [Crates](13-architecture/crates.md#fakes) owns that startup rule. A test that kills the daemon runs it as a separate process instead: a small test program that calls the same startup code with the same fakes.

A fast end-to-end test checks results through the same surfaces a user has: output, [events](09-commands.md#kk-events), files, jj history, and status. It may also read saved [database rows](appendix-a-glossary.md#ext-sqlite), because several rules in this book are about what is saved. It does not check which functions were called.

A fast test is not proof about a program it replaces with a fake. The [live tests](#integration-only-surfaces) supply that proof.

### Speed rules

Slow tests do not get run, so speed is part of the test's job. These are starting budgets on a developer's laptop. Nothing has been measured yet; the first working suite must measure them.

- One fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end) finishes within 1 second.
- The whole fast suite, with its unit tests, finishes within 30 seconds. Build time is not counted.

To stay inside them:

- **Run in parallel.** Each test has its own home directory, socket, database, and repository. No test depends on another or on the order they run in.
- **Never sleep to wait.** Wait for the event or the saved state, with a [timeout](appendix-a-glossary.md#ext-timeout) that fails the test.
- **Control time.** Use the fake [clock](appendix-a-glossary.md#ext-system-clock) inside `kkd`. A separate program, such as [`kk-hook`](appendix-a-glossary.md#kk-hook), gets a short value for the [timeout key](11-configuration.md#timeout-keys) under test.
- **Copy, do not rebuild.** Start from a prepared repository and a prepared database where the test is not about making them.
- **Group checks on one path.** One test may follow a full story, such as create, edit, checkpoint, and close, and check each step.
- **Keep it repeatable.** A test that sometimes fails is a broken test. Fix it, and never hide it with a retry.

A test over its budget is made faster. If that is impossible, its proof moves to the [live tests](#integration-only-surfaces), with the reason written beside it. Do not answer a slow end-to-end test by replacing it with unit tests of simple parts.

### When a unit test is allowed

A [unit test](appendix-a-glossary.md#ext-unit-test) calls one piece of logic directly. Write one only when both of these are true:

1. The logic is really complicated. A careful reader cannot tell that it is right by reading it, because its rules or orderings combine in many ways.
2. Fast [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) cannot cover those combinations inside the [speed rules](#speed-rules).

A comment on the test says what makes the logic hard. The unit test adds to an end-to-end test and never replaces it: at least one end-to-end test still runs that logic for real.

These are the expected places. The list permits unit tests there and does not require them:

- reading a branching [operation](appendix-a-glossary.md#ext-operation) graph, in `AncestryQuery` and [op attribution](13-architecture/op-log-watcher.md#op-attribution)
- [cascade classification](05-cascade.md#classification) and [native successor](appendix-a-glossary.md#native-successor) tracking
- every arrival order in [batch admission](appendix-a-glossary.md#batch-admission)
- rule matching in [`PolicyEvaluator`](13-architecture/crates.md#where-each-named-module-lives)

Where one is allowed, the unit test passes plain data through the module's public interface and checks the answer. If it needs several [fakes](appendix-a-glossary.md#fake), write an end-to-end test instead.

These do not get unit tests:

- simple functions, data types, and conversions
- code that only passes a call along
- configuration loading, command parsing, and printed output
- one test file for each module or function, or a target percentage of lines covered

Delete a unit test when its logic becomes simple, or when a fast end-to-end test covers the same cases.

## Modules that need deep coverage

[Orientation](01-orientation.md) is the only ledger that says which tier ships each surface. The two lists below name the modules whose behavior the tests must prove in depth. Prove it through the whole system, as [End-to-end first](#end-to-end-first) says. A module on the list does not need tests of its own. The lists do not assign scope. [Crates](13-architecture/crates.md#internal-layout-inside-kkd) shows where modules live in the code.

These modules sit behind the first-tier surfaces:

- [`AncestryQuery`](13-architecture/crates.md#where-each-named-module-lives)
- [`OpAttribution`](13-architecture/op-log-watcher.md#op-attribution)
- [`CascadeOrchestrator`](05-cascade.md#reconciliation-lock-and-ordering) (see [cascade](appendix-a-glossary.md#cascade-reconciliation))
- `ThreadLifecycleSaga` (see [saga](appendix-a-glossary.md#saga))
- `ProjectionReconciler` (see [projection](appendix-a-glossary.md#projection))
- [`TerminalRuntime`](appendix-a-glossary.md#terminalruntime)
- [`TerminalClient`](appendix-a-glossary.md#terminalclient)
- [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor)
- `ConfigLoader` (see [Configuration](11-configuration.md#precedence))
- [`ContextDiscovery`](13-architecture/daemon.md#context-discovery)
- `AuthEnforcer` (see [Authority](04-authority.md#credential-and-capability-classes))
- `ApprovalBroker` (see [Two-phase foreground approval](04-authority.md#two-phase-foreground-approval))
- [`LogRenderer`](appendix-a-glossary.md#logrenderer-statusrenderer)
- `StatusRenderer`

These modules are also required. The tests cover each one alongside the later surface that ships it, as Orientation stages it:

- [`AICompose`](08-metadata.md#provider)
- `MetadataLedger` (see [Ownership ledger](08-metadata.md#ownership-ledger))
- `ThreadTranscriptStore` (see [Transcript](06-transcript.md#storage))
- `UiPaneController`
- `PaneLifecycle`, which tracks [role panes](appendix-a-glossary.md#role-pane)
- `OverlayController`. Its tests cover:
  - opening and closing
  - moving into and out of [NAVIGATE mode](10-interface/spec.md#overlay-state-machine)
  - preview-mode toggling (`t`/`d`/`c`)
  - the [chord ribbon](appendix-a-glossary.md#chord-ribbon) adapting to the current selection
  - [graceful degradation](10-interface/spec.md#degradation) (staying usable) in narrow terminals
  - mouse click-to-focus
- `ToastQueue`. A [toast](appendix-a-glossary.md#toast) is a short pop-up message. Its tests cover:
  - expiry when a toast's TTL (time-to-live) runs out
  - dismissal on click
  - dismissal when the toast's action is invoked
  - dismissal when its row gains focus, which counts as acknowledging it
  - [coalescing](appendix-a-glossary.md#coalescing) (merging) of cascade-applied events
- `FormController`. Its tests cover:
  - field navigation in the [spawn](appendix-a-glossary.md#ext-fork) card
  - the approval-card flow that the [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) issues

## Regression tests for resolved spec conflicts

Each test below guards a point where the spec once disagreed with itself and has since been settled. A [regression test](appendix-a-glossary.md#ext-regression) keeps a fixed problem from coming back. Write each one as a fast end-to-end test, unless its text names a real outside program or [End-to-end first](#end-to-end-first) allows another kind.

Some terms used throughout this section:

- A [thread](appendix-a-glossary.md#thread) is kiki's unit of work: a named sequence of revisions in [jj](https://docs.jj-vcs.dev/latest/), the [version-control](appendix-a-glossary.md#ext-version-control) system kiki drives.
- A [workspace](appendix-a-glossary.md#workspace) is a jj [working copy](https://docs.jj-vcs.dev/latest/working-copy/): an extra [working directory](appendix-a-glossary.md#ext-working-directory) attached to the same repository.
- A [harness](appendix-a-glossary.md#harness) is the coding-agent program, such as [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) or [Codex](https://github.com/openai/codex).
- A [pre-tool hook](appendix-a-glossary.md#ext-hook) is a program that runs before each of the [agent](appendix-a-glossary.md#ext-agent)'s [tool calls](appendix-a-glossary.md#ext-tool-call). See [PreToolUse](appendix-a-glossary.md#pretooluse).
- [`kkd`](appendix-a-glossary.md#kkd) is kiki's background [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>). [`kk-hook`](appendix-a-glossary.md#kk-hook) is the small helper program the harness runs at each hook.
- [Rex](appendix-a-glossary.md#rex) is the [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer) kiki uses. A [terminal group](appendix-a-glossary.md#terminal-group) is one thread's set of terminals. In Rex it is one [Rex session](appendix-a-glossary.md#rex-session), which holds windows (tabs), which hold blocks (terminals, shown as [panes](appendix-a-glossary.md#ext-pane)).
- The [kiki client](appendix-a-glossary.md#kiki-client) is the full-screen view that [`kk attach`](09-commands.md#kk-attach) opens. It draws a thread's terminals from Rex's streams.
- Crash injection means the test kills a program at a chosen step, then checks the state that is left behind.
- A [fixture](appendix-a-glossary.md#fixture) is a prepared test setup. A fake is a stand-in for a real dependency (see [Fakes](#fakes)).

### Listing, settings, and setup

- [`kk ls --all`](09-commands.md#kk-ls) includes closed [threads](appendix-a-glossary.md#thread). It does not widen repo scope (which repos are listed).
- `kk ls --all-repos` widens repo scope. It does so independently of lifecycle scope (whether closed threads are listed).
- Workspace isolation is [cooperative](02-invariants.md#workspaces-are-cooperative-isolation), not a security boundary: it does not stop a program that wants to cross it. The docs say so, and no test claims security isolation.
- Kiki keeps its launch settings and centralized state outside the [workspace](appendix-a-glossary.md#workspace), so they do not block [`kk close`](09-commands.md#kk-close).
  - The [`.claude/settings.local.json`](13-architecture/harness-adapter.md#claude-code) fallback is the one file kiki may own inside the workspace.
  - Kiki records a [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of the bytes it wrote there.
  - `kk close` ignores that file only while it still matches kiki's recorded bytes.
- Untracked or ignored files that the user created still block or prompt during `kk close`.
- A turn-completion (stop) [hook](appendix-a-glossary.md#ext-hook) is installed only where its behavior is specified and tested.
  - The [Codex](appendix-a-glossary.md#ext-codex) [adapter](appendix-a-glossary.md#ext-adapter)'s `Stop` lifecycle event is part of its specified contract.
  - A [Claude Code](appendix-a-glossary.md#ext-claude-code) stop hook is not installed in v1 unless it is promoted with specified, tested behavior.
- Managed sessions of every v1 [harness](appendix-a-glossary.md#harness) prove that kiki is the sole matching pre-tool hook.
  - A project or user pre-tool [fixture](appendix-a-glossary.md#fixture) must not execute in the managed process.
  - No test may claim that kiki merely runs before user hooks that are started at the same time.
- Launch-scoped settings isolation (settings that apply to one launch only) leaves the tracked `.claude/settings.json` and the user's global settings byte-identical: no byte changes. Where the fallback is exercised instead:
  - It merges only `.claude/settings.local.json`.
  - It restores that file only from the expected kiki-owned hash.
  - If the user edited the file at the same time, it reports that instead of overwriting.
- A managed Codex session launches under the generated [`CODEX_HOME`](13-architecture/harness-adapter.md#codex), with authentication provisioned into it.
  - The user's real `~/.codex/` configuration is untouched and unread.
  - Hook fixtures from the workspace `.codex/`, from plugins, and from managed policy must not execute in the managed process.
  - Nothing under `<workspace>/.codex/` is created, modified, or deleted.
  - There is no workspace-merge fallback. A failed isolation proof fails the [incarnation](appendix-a-glossary.md#incarnation) (one launch of the harness [process](appendix-a-glossary.md#ext-process)) before the [agent](appendix-a-glossary.md#ext-agent) receives a prompt.
- Unrelated harness hook events stay enabled only for an adapter/version fixture that proves two things:
  - they cannot race workspace reconciliation, and
  - they cannot add another matching pre-tool hook.
- [`kk init`](09-commands.md#kk-init) is [idempotent](https://en.wikipedia.org/wiki/Idempotence) in an already-registered repo: running it again changes nothing. It prints status and exits 0 without mutating anything.
- `kk init` does not pre-validate harness binaries. A missing-harness error appears only at [`kk new`](09-commands.md#kk-new) time.
- `kk init` succeeds when [`gh`](https://cli.github.com/) is missing or unauthenticated. The first GitHub-backed command performs the check. It reports an error that says what to do, without damaging local state.
- **Headless first run.** A machine with no human and no desktop session finishes setup from flags alone. ([Headless](appendix-a-glossary.md#headless) means no screen attached, no person present, or both.)
  - [`kk daemon install`](09-commands.md#kk-daemon-install) installs and starts [`kkd`](appendix-a-glossary.md#kkd) without asking a question. A first install needs no [credential](appendix-a-glossary.md#ext-credential). It creates the Admin bootstrap credential and prints its path. A second run creates no second credential. A later run that changes an existing installation is refused without a foreground confirmation or [`--admin-credential-file`](09-commands.md#admin). Under `kkd --foreground`, the first start creates the credential and logs its path.
  - [`kk automation apply --admin-credential-file <path>`](09-commands.md#kk-automation-apply) activates the [automation policy](appendix-a-glossary.md#automation-policy). [`kk automation credential create <name> --admin-credential-file <path>`](09-commands.md#kk-automation-credential) creates an [automation credential](appendix-a-glossary.md#automation-credential).
  - `kk init` run with that automation credential begins its approval with that credential, not with Admin. It succeeds under a matching `init` rule. With no `init` rule it exits with code 3 and registers nothing.
  - No presenter is enrolled at any point in the run.
  - Interrupt an installation change after it writes the new [service definition](appendix-a-glossary.md#ext-service-manager) but before the reload, while the old [daemon](appendix-a-glossary.md#ext-daemon) still answers. Then retry it. The retry finishes the existing [installation journal](13-architecture/grpc.md#changing-the-daemon-installation) (kiki's saved record of the change) and verifies the running version.
  - For an install change, try a stale (out-of-date) definition, a lost response, and a daemon restart after the definition is written. Verify that the definition is the old one or the requested one, that there is one journaled change, and that the Admin identity is the existing one. An installed daemon that cannot be reached cannot authorize an overwrite.
  - At a terminal, the first-run question about installing the daemon is still asked.
- **No prompt without a terminal.** With no terminal, [`kk`](appendix-a-glossary.md#kk) never prompts.
  - Each command that would ask a question fails instead, changes nothing, and names the flag that answers the question. The cases include the target of [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target), the daemon install question, and presenter enrollment.
  - The same command with that flag runs with no terminal.
  - No `--yes` flag, piped confirmation, [environment variable](appendix-a-glossary.md#ext-environment-variable), or reusable token produces an approval. Unattended approval comes only from the activated policy.
- **[Exit codes](09-commands.md#exit-codes).** One case observes each code:
  - `0` for success;
  - `1` for an operation that failed;
  - `2` for a usage error;
  - `3` for an approval that is needed when none is available;
  - `4` for a refusal by a precondition or a safety proof, including [`kk switch`](09-commands.md#kk-switch) with [`NoCallerClient`](appendix-a-glossary.md#nocallerclient);
  - `5` for a daemon that is unreachable or not installed;
  - `6` for a [timeout](appendix-a-glossary.md#ext-timeout).
- **Unregister [races](appendix-a-glossary.md#ext-race-condition) and recovery.** [Unregister](09-commands.md#repo-registry) removes a repo from kiki's list of managed repos. Its two modes delete the repo's state directory or keep it. [D-0016](https://github.com/skeswa/kiki/blob/main/journal/decisions/0016-fence-repo-unregister.md) records the rules.
  - Race unregister with an admitted create and a [launch gate](appendix-a-glossary.md#launch-gate). Either live work keeps its registration, or unregister [fences](appendix-a-glossary.md#registration-fence) it first. To fence a registration is to block new work on it.
  - Leave an approved operation whose outcome is unknown and whose worker has exited. Verify that each mode refuses.
  - Crash after registry removal in both modes. Verify three things: old credentials fail, recovery acts only on the old [UUID](appendix-a-glossary.md#ext-uuid) and directory, and keep mode leaves the directory for inspection.
  - Replace the directory before retry. Then repeat with a new file inside the original directory. Both survive.
  - A call against the fence writes one user [audit row](appendix-a-glossary.md#ext-audit-log) without reopening the repo.
  - Force [SQLite](appendix-a-glossary.md#ext-sqlite) to checkpoint its [write-ahead](appendix-a-glossary.md#ext-write-ahead) log on last close, which moves the log's data into the database file. An unchanged logical inventory (the approved list of records and files) passes. Deletion uses the final physical manifest (the list of files then on disk).
- **[`--json`](09-commands.md#output-for-scripts).** Every read command, and the final result of every other command, can be printed as [JSON](appendix-a-glossary.md#ext-json).
  - The flag changes rendering (how the result is printed) only. The same command with and without it makes the same daemon calls and the same state changes.
  - The output parses as JSON, and it carries every fact the plain rendering shows.
  - A refused or failed command still prints a JSON result and keeps its exit code.
- **[`kk events`](09-commands.md#kk-events).** The command is the [CLI](appendix-a-glossary.md#ext-cli) face of the [event streams](appendix-a-glossary.md#ext-event-stream).
  - Here B is one thread. Inside and outside B, `kk events --thread B` reads the same repo summary. B's ninth event is at position 900 in the repo's stream. Resume after it from the other directory. B's next matching event appears once, even if the repo sequence jumps.
  - `--detail --thread B` uses B's full stream and requires B's credential. Each of these is rejected before any event is printed ([D-0017](https://github.com/skeswa/kiki/blob/main/journal/decisions/0017-scope-event-cursors.md) records the [cursor](appendix-a-glossary.md#ext-cursor) rules):
    - a detail cursor on the summary stream
    - a cursor for a different thread or a new registration
    - a bare number
    - a resume after the caller lost the right to read
  - `--follow` keeps the stream open and prints new events as they happen. Without it the command prints what exists and exits 0.
  - `--json` prints each event as JSON.
  - On adapters with proven [`attention_events`](13-architecture/harness-adapter.md#the-permission-prompt-signal), a harness permission prompt produces `agent_blocked` in the stream. Without that proof, the test uses a crash to reach the blocked state. Kiki never answers the harness's own prompt.
  - All of this works with zero attached kiki clients.
- **[`kk wait`](09-commands.md#kk-wait).** `kk wait [<thread>] --for <state>` blocks until the thread reaches the state.
  - Each state is covered: `quiescent`, `goal-complete`, `blocked`, `conflicted`, `closed`, and `issue`.
  - It exits 0 when the state is reached, and at once when the thread is already in it.
  - It exits 6 when `--timeout` runs out first.
- **The [`command`](11-configuration.md#the-command-provider) notification provider.** `[notifications] command` names a program that `kkd` runs for each `loud` [attention event](appendix-a-glossary.md#attention-event).
  - With [`os_provider = "command"`](11-configuration.md#transport-keys), `kkd` runs the program once per `loud` event, with the event as JSON on its [standard input](appendix-a-glossary.md#ext-standard-streams).
  - A `soft` or `silent` event does not run it.
  - A program that runs past the short timeout is stopped. A timeout or a non-zero exit is not retried, and it does not hold back the event's status mark or its `kk events` row.
  - Only the user config file can set `command`. A value from a repo, thread, environment, or `--config` layer does not take effect.
  - `os_provider = "auto"` on a host with no desktop session resolves to `command` when `command` is set, and to `off` when it is not.
- If a thread's workspace directory is deleted by something other than kiki, the thread records `ProjectionDiverged { reason: WorkspaceDirectoryMissing }` at daemon boot or `kk ls`.
  - It fires exactly one notification.
  - Kiki neither recreates it nor reclassifies it automatically.
- **The three workspace issues and their repairs.** Each issue is raised once, blocks [boundary mutation](appendix-a-glossary.md#safe-boundary) (changes made at a safe boundary) for that thread, and is cleared only by its named [`kk repair`](09-commands.md#kk-repair) plan.
  - [`WorkspaceDirectoryMissing`](appendix-a-glossary.md#workspacedirectorymissing): the directory is gone. [`recreate-workspace`](appendix-a-glossary.md#recreate-workspace) rebuilds the workspace from the checkpoint.
  - [`WorkspaceRecordMissing`](appendix-a-glossary.md#workspacerecordmissing): [jj](appendix-a-glossary.md#ext-jj)'s workspace record is gone (for example after a direct `jj workspace forget`) while the directory remains. [`reattach-workspace`](appendix-a-glossary.md#reattach-workspace) restores the record.
  - [`WorkspacePathMismatch`](appendix-a-glossary.md#workspacepathmismatch): the workspace is at a different path than kiki recorded. [`repoint-workspace`](appendix-a-glossary.md#repoint-workspace) updates the recorded path. Kiki corrects the path by itself only when the stable jj workspace id uniquely identifies the same filesystem object.
  - After each repair the thread keeps its [`thread_id`](03-threads.md#thread-identity), its [bookmark](appendix-a-glossary.md#bookmark), and its lifecycle history.
  - A plan computed for one issue goes stale when the observed state changes, and a stale plan is refused.
- **Thread identity is stable.** One thread keeps the same `thread_id` through all of these:
  - close and reopen
  - a [`restart-terminal`](appendix-a-glossary.md#restart-terminal) repair and a [`restart-agent`](appendix-a-glossary.md#restart-agent) repair
  - adoption of an external bookmark rename
  - Its credentials, [terminal binding](appendix-a-glossary.md#terminal-binding), incarnation, and workspace directory may all change across them. Its audit rows, checkpoints, and [follows edges](appendix-a-glossary.md#follows-edge) stay attached to the one id.
  - No test finds a thread by its bookmark name, workspace path, or [Rex](appendix-a-glossary.md#rex) id.

### Codex boundary proof

- **[Codex](appendix-a-glossary.md#ext-codex) serial-dispatch proof.** The Codex adapter/version [fixture](appendix-a-glossary.md#fixture) proves its boundary before [`parallel_batch_boundary`](13-architecture/harness-adapter.md#capabilities) is claimed. The proof covers the following.
  - **Serial dispatch.**
    - No two [tool calls](appendix-a-glossary.md#ext-tool-call) of one turn run concurrently. That includes calls originated by [subagents](appendix-a-glossary.md#ext-subagent).
    - A new tool is requested only after the [model](appendix-a-glossary.md#ext-model) has taken in the previous call's result.
  - **Deny behavior.**
    - A deny decision returns the saved payload (the [message kiki stored](appendix-a-glossary.md#byte-stable-payload)) to the model byte-identically, and the denied tool never executes.
    - A barrier is a block that holds the [agent](appendix-a-glossary.md#ext-agent)'s [tool batch](appendix-a-glossary.md#tool-batch) during reconciliation. Once [`kkd`](appendix-a-glossary.md#kkd) has admitted a call into a reconciliation, [`kk-hook`](appendix-a-glossary.md#kk-hook) waits up to [`[timeouts] slow_path`](11-configuration.md#timeout-keys). If that expires, or the reconciliation's owner crashes, it answers with a generic blocking deny. So a barrier-covered call never fails open: it is never let through because of an error.
  - **Batch completion.**
    - A denied call fires no post-tool event.
    - So the blocked single-call batch's [`batch_completed_at`](05-cascade.md#what-batch-completion-does) is recorded by the next turn-scoped [hook](appendix-a-glossary.md#ext-hook) event's admission [transaction](https://en.wikipedia.org/wiki/Database_transaction). That report survives a crash, and it is driven by the [harness](appendix-a-glossary.md#harness).
    - It is never recorded by the [RPC](https://en.wikipedia.org/wiki/Remote_procedure_call) (a call to `kkd`) of the hook that printed the deny.
  - **Acknowledgement.**
    - Acknowledgement requires a [`PreToolUse`](appendix-a-glossary.md#pretooluse) with a distinct, serially later [`tool_use_id`](13-architecture/harness-adapter.md#identifying-model-steps).
    - A same-or-later Codex `turn_id` alone never suffices, because one `turn_id` spans many model steps.
    - Acknowledgement always requires the [delivery receipt](appendix-a-glossary.md#delivery-receipt): the session record's byte-identical deny result for the blocked `tool_use_id`.
    - [`MarkDelivered`](05-cascade.md#marking-delivery) alone never suffices.
  - **Crash and fault injection** covers these cases. An intent ([`sync_intent`](appendix-a-glossary.md#sync-intent)) is the [durable](appendix-a-glossary.md#ext-durable) record of one unit of pending [cascade](appendix-a-glossary.md#cascade-reconciliation) work.
    - Hook death before [stdout](appendix-a-glossary.md#ext-standard-streams) (the hook dies before it prints its answer). The tool does not run as if the hook had allowed it. The model sees a generic result. The [contrary receipt](05-cascade.md#receipts-for-every-soft-delivery), one that shows some other result, redelivers on the arriving batch.
    - Stdout written but timed out or rejected by the harness: `MarkDelivered` is recorded, the receipt is contrary, and the intent is redelivered. It is never acknowledged.
    - Persistent output rejection:
      - A second contrary receipt for the same intent fails over (switches) to [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) instead of redelivering again.
      - When the limited number of restart attempts is used up, kiki [hard-pauses](appendix-a-glossary.md#hard-pause) with a loud [attention event](appendix-a-glossary.md#attention-event) rather than looping.
    - [Daemon](appendix-a-glossary.md#ext-daemon) restart between and after those attempts: the attempt history and exhaustion state are read from the intent.
      - So a restart after the first contrary receipt still treats the next one as the second.
      - A restart after exhaustion shows the blocked [thread](appendix-a-glossary.md#thread) again without making a new attempt.
    - The two repair exits:
      - A [`retry-delivery`](appendix-a-glossary.md#retry-delivery) plan allows exactly one fresh, limited cycle of attempts by adding one to the [delivery epoch](appendix-a-glossary.md#delivery-epoch). So the limits count only attempt rows stamped with the current epoch. A row from an earlier epoch can never use up the fresh cycle. No limit ever compares timestamps, even under clock skew (clocks that disagree) or [rollback](appendix-a-glossary.md#ext-rollback).
      - A [`discard-delivery`](appendix-a-glossary.md#discard-delivery) plan acknowledges without delivery proof only under a one-shot approval bound to that plan, and records the resolution with the approval that allowed it.
      - No other write is accepted against an [exhausted intent](appendix-a-glossary.md#exhausted-intent).
    - Receipt unreadable when the completing call arrives: acknowledgement waits when no delivery is pending, and takes `RestartStartup` when one is.
    - Matching receipt: acknowledge.
  - **Beyond the fault cases.**
    - The generated config pins the harness-side hook [timeout](appendix-a-glossary.md#ext-timeout) above `[timeouts] slow_path` (the [slow-path bound](appendix-a-glossary.md#slow-path-bound)) plus a margin.
    - The fixture proves the session record durably contains deny results exactly as returned to the model.
    - Every workspace-observing tool (one that reads the workspace) in the pinned version fires `PreToolUse` or is disabled by the generated config.

### Creation, launchers, and provisioning

A [pane launcher](appendix-a-glossary.md#pane-launcher) is the kiki process that starts first in each [pane](appendix-a-glossary.md#ext-pane) kiki sets up. It waits at a [launch gate](appendix-a-glossary.md#launch-gate) until [`kkd`](appendix-a-glossary.md#kkd) lets it start the [harness](appendix-a-glossary.md#harness).

- **Creation crash injection.** Crash injection at every creation [journal](appendix-a-glossary.md#lifecycle-journal) step leaves the [thread](appendix-a-glossary.md#thread) in [`Creating`](appendix-a-glossary.md#thread-lifecycle-states) or `CreateFailed`.
  - The thread is still `Creating` after gate activation and after harness start.
  - Only the matching [ready handshake](appendix-a-glossary.md#ready-handshake) may enter `Active`.
  - The pane launcher cannot pass its database-backed gate before these are [durable](appendix-a-glossary.md#ext-durable): the [credentials](appendix-a-glossary.md#ext-credential), exclusive [hooks](appendix-a-glossary.md#ext-hook), [live head](appendix-a-glossary.md#live-head), checkpoint, and a `Bound` [terminal binding](appendix-a-glossary.md#terminal-binding).
  - Accepting a launcher and activating a gate are separate [transactions](appendix-a-glossary.md#ext-transaction).
    - Each launcher report is handled when it arrives, in one transaction per report. That transaction accepts that launcher for `(provision_id, role)` and records its process identity as read from the OS (operating system). No table of pending reports exists.
    - The binding becomes `Bound` in the transaction that accepts the `agent` claim, and in no other.
    - The gate transaction records the [incarnation](appendix-a-glossary.md#incarnation) and activates its gate. It is refused without a `Bound` binding.
  - `agent` is the only [required role](appendix-a-glossary.md#required-role).
    - A `shell` or [`ui`](appendix-a-glossary.md#ui-role-pane) launcher that does not report within [`[timeouts] launcher_report`](11-configuration.md#timeout-keys) is recorded as absent and raises a warning. Provisioning still succeeds.
    - A missing `agent` report within that bound fails provisioning.
  - The [provision nonce](appendix-a-glossary.md#provision-nonce) (a one-use value) reaches the launcher only through its launch arguments, because [Rex](appendix-a-glossary.md#rex) has no per-terminal environment option.
    - No Rex call returns it. The [fake](appendix-a-glossary.md#fake), like the real runtime, never returns a program's arguments, and with restore off it saves nothing.
    - It is not a secret boundary. A process of the same user can read another process's arguments through the OS, as it could read an environment. A copied [nonce](appendix-a-glossary.md#ext-nonce) alone is refused: it is accepted only together with the process checks in **Launcher report acceptance** below.
    - It is accepted once.
    - Only its [hash](appendix-a-glossary.md#ext-hash) is stored.
    - It is rotated before any re-issued create call.
  - Thread context variables such as [`KIKI_THREAD_ID`](13-architecture/terminal-runtime.md#provisioning) are not in the provisioning call. The launcher receives them through its gate and sets them when it starts the [shell](appendix-a-glossary.md#ext-shell), the `ui` process, or the harness.
  - The harness is always the launcher's child.
    - It is started from the [launch specification](appendix-a-glossary.md#launch-specification) `kkd` computed through [`Harness::launch_spec`](13-architecture/harness-adapter.md#what-each-part-is-for).
    - The launcher never replaces itself with the harness.
    - The launcher holds the child before [exec](appendix-a-glossary.md#ext-fork) (before the child becomes the harness) until [`ReportHarnessStarted`](13-architecture/grpc.md#pane-launcher) has recorded its identity. So a crash at any point leaves either no harness or a recorded one.
    - `ReportHarnessStarted` is [idempotent](appendix-a-glossary.md#ext-idempotent). A repeat from the same launcher, for the same incarnation and the same child identity, is accepted as a no-op (it changes nothing).
    - A launcher that already holds a recorded child ignores a re-delivered gate specification. It starts no second child and reports the existing one.
    - A report naming a different child for an incarnation that already has one is refused.
  - The ready handshake arrives from [`kk-hook`](appendix-a-glossary.md#kk-hook) at the harness's session-start event.
    - Both generated harness configurations declare that session-start hook. For each harness it fires exactly once per incarnation, before any tool, on a fresh start and on a resume. A harness version that fails this is unsupported.
    - The transaction that commits the handshake re-reads the launcher's OS identity and the open [`terminal_servers`](13-architecture/schema.md#tables) row.
    - A launcher or server that changed in between fails the handshake.
    - A handshake that has not arrived within `[timeouts] ready_handshake` of the launch is `CreateFailed`. In a restart it is that restart's failure.
- **Launcher report acceptance.** `kkd` accepts a launcher's start report only from the process Rex names as the `child` of the reported block.
  - The launcher reads its block id from [`REX_BLOCK`](13-architecture/daemon.md#context-discovery) and reports the [Rex session](appendix-a-glossary.md#rex-session) id and the block id.
  - A `ReportLauncherStarted` is accepted only when both of these hold:
    - the caller's [peer-credential](https://man7.org/linux/man-pages/man7/unix.7.html) identity has the current [server instance](appendix-a-glossary.md#server-instance)'s process as its parent, and
    - a fresh `terminal.process` query shows the reported block's `child` [pid](https://en.wikipedia.org/wiki/Process_identifier) (process id) is that caller.
  - Provisioning launches each role with `shell: "none"` and `login: false`. A [fixture](appendix-a-glossary.md#fixture) that leaves `login` at its default gets a `child` that is not the launcher, and the report is refused.
  - Before it claims its role, the launcher checks that its [working directory](appendix-a-glossary.md#ext-working-directory) is the planned one. The fake, like the real runtime, starts a program in the home directory when the requested directory is missing, with no error. A launcher that finds itself there claims nothing and exits.
  - Refused cases:
    - a process that is not a block's `child` and presents a copied nonce
    - a launcher left over from a previous server instance that reports after a restart
    - a launcher reporting a block id that belongs to another process
    - a different process presenting for a role that is already consumed; it must exit
    - a launcher reporting from a different Rex session than the binding's first accepted launcher
  - Reports are idempotent, so a retry after a lost reply is accepted.
    - A repeat of an accepted report from the same peer (calling) process identity `(pid, start_time)` gets the same answer again.
    - The repeat writes no second row and claims nothing new.
    - A process with the same pid but a different start time is a different process and is refused.
  - After its claim is accepted, a launcher's calls are authenticated by the accepted peer process identity.
    - Rotating the thread credential when an incarnation ends does not close `SuperviseLauncher`.
    - It does not reject that launcher's `ReportHarnessExit` either.
  - Two non-`Ended` bindings can never name the same `(server_instance_id, group_ref)`.
  - The [final proof](appendix-a-glossary.md#final-proof), before anything is terminated, includes a fresh observation. The observation shows that each listed container still holds its recorded launcher process, if it had one, and exactly the processes recorded at the freeze. That is the same check for a bound group, a [remnant container](appendix-a-glossary.md#remnant-container), and an [unbound container](appendix-a-glossary.md#unbound-container). Otherwise nothing is terminated and no close request is sent.
- **[Compensation](appendix-a-glossary.md#compensation) limits.** Compensation is the automatic undo of a half-finished create or reopen. It runs only in a narrow case.
  - Automatic create and reopen compensation closes the provisioned group and removes the new [jj](appendix-a-glossary.md#ext-jj) [workspace](appendix-a-glossary.md#workspace) only while all three of these hold:
    - the gate was never activated,
    - [`ProcessSupervisor`](appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) shows nothing in the group but kiki's own blocked launchers, and
    - the workspace still equals its initial [materialization](appendix-a-glossary.md#materialization).
  - A fixture breaks one of these before the failure: it activates the gate, adds a [`user` pane](appendix-a-glossary.md#user-pane), or writes one file into the workspace. The [saga](appendix-a-glossary.md#saga) (the journaled multi-step operation) then stops in `CreateFailed` (or the failed reopen state) with [projections](appendix-a-glossary.md#projection) intact.
  - Cleanup then requires an approved [repair plan](appendix-a-glossary.md#repair-plan) that runs the close machinery.
- **Harness exit versus launcher exit.** The two exits are handled differently.
  - When the harness exits under a live launcher:
    - The launcher reports it, re-reads the [atomically](appendix-a-glossary.md#ext-atomic) replaced thread credential, and awaits the next gate.
    - The incarnation is retired without acknowledgement.
    - [`AgentStatus`](appendix-a-glossary.md#agentstatus) is `Crashed`, and the display state is `blocked`.
    - The `agent` role and the thread's lifecycle are unchanged.
    - No surface shows the thread as working.
  - A replacement incarnation is a new [`agent_sessions`](13-architecture/schema.md#terminals-and-processes) row and a new one-use gate claimed by the same accepted launcher, with no terminal provisioning.
  - Kiki's own protocol restarts, a [cascade](appendix-a-glossary.md#cascade-reconciliation) hard restart or [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) replacement, need no [`HumanApproval`](appendix-a-glossary.md#human-approval).
  - The [`kk repair`](09-commands.md#kk-repair) plan [`restart-agent`](appendix-a-glossary.md#restart-agent) restarts a crashed harness on the live launcher. It uses `RestartStartup` when an [intent](appendix-a-glossary.md#sync-intent) is pending. It needs no approval in thread context.
  - When the launcher itself exits, or its binding or server instance is lost:
    - The `agent` role ends.
    - The thread raises [`TerminalMissing`](appendix-a-glossary.md#terminalmissing).
    - The restart plan needs approval.
    - The launcher's exit closes its block and that block's window. The Rex session stays, even with no windows left. `TerminalMissing` follows from the ended role, never from whether the Rex session still exists. Kiki reads the result from a snapshot, not from an event.
    - A launcher that fails in its first quarter second leaves its terminal open with nothing running. Its role has ended with its process. The block that is left is a `user` pane with no process.
  - A harness that is killed and sends no report is found by `ProcessSupervisor` and handled as a harness exit.
  - A group whose `agent` launcher died while a `user` pane kept the group alive is an [unbound container](appendix-a-glossary.md#unbound-container). Its processes are terminal members and raise no [orphan](appendix-a-glossary.md#orphan) issue.
  - "The launcher answers" is tested as both conditions: its OS identity is alive and not stopped, and its supervision stream is open. A stopped launcher with an open stream does not answer.
- **Replacement-incarnation remnant check.** A remnant is a process that a retired harness left behind. In this test, a retired harness leaves a tool child running in the launcher's [descendant](appendix-a-glossary.md#ext-process-descendant), session, or [process-group](https://en.wikipedia.org/wiki/Process_group) set.
  - The replacement's gate is not activated and no materialization runs.
  - The thread raises [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess) with harness-remnant evidence.
  - The remnant counts as an orphan even though kiki never recorded it. Any descendant of a live `agent` launcher, other than the launcher, is a remnant while no incarnation is live.
  - [Hard-pause](appendix-a-glossary.md#hard-pause) and `terminate` record and cover the harness's whole [process tree](appendix-a-glossary.md#ext-child-process), so the ordinary path leaves no remnant.
  - The test adds a remnant that escaped the tree but stayed in the session.
  - The [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans) plan clears it. See **Orphan recovery** below.
- **Hard pause is journaled.** `agent_sessions.pause_state` moves `None → Stopping → Stopped → Killed`.
  - `Stopping` is written before any process is signalled.
  - `kkd` is killed at each state in turn. Recovery rolls the hard pause forward to the kill every time.
  - Recovery never continues a harness that was being retired, and never returns its incarnation to service.
  - The launcher stays alive throughout.
- **Provisioning moves no viewer.** Two kiki clients are attached to different [terminal groups](appendix-a-glossary.md#terminal-group).
  - Each of these leaves both clients where they were:
    - creation
    - reopen
    - a terminal-restart repair
    - a replacement incarnation
    - duplicate-group cleanup
  - Each client keeps its view in its own process, and no test ever sees kiki call one of Rex's shared focus methods.
  - This has not yet been run with attached clients at the candidate build. It is an integration gate, not an assumed fact.
  - The gate also records what a [Rex app](appendix-a-glossary.md#rex-app) viewing the server does when a Rex session is created or destroyed. Kiki never moves a Rex app, and no test depends on where one looks.
- **Provisioning is one call, and still not idempotent.** `provision` is one `session.create` call that names every [role pane](appendix-a-glossary.md#role-pane).
  - A create call that names a missing program fails as a whole and leaves no Rex session behind.
  - The candidate build has no request key. The fake accepts an `idempotency_key` silently and still creates a second Rex session for a repeated call. So kiki never relies on a key to make a retry safe.
- **Provisioning after a lost reply.** The runtime's create reply is lost, or the [daemon](appendix-a-glossary.md#ext-daemon) crashes before the binding transaction.
  - Recovery takes a fresh snapshot and collects launcher reports before it issues any new call.
  - A launcher whose own report reply was lost sends the report again. The repeat comes from the same process identity, so it is accepted with the same answer.
  - A fault that produces two terminal groups for one `provision_id` ends with exactly one accepted launcher per `(provision_id, role)` and one gate claim.
  - Every other launcher is a different process presenting for a consumed role. It is refused and exits without starting anything.
  - The duplicate group is closed only after `ProcessSupervisor` shows it holds nothing but refused, exited launchers. Otherwise it stays and is reported as unbound.
  - No order of faults leads to two harness processes.
- **A runtime reply is never an outcome.** Kiki never treats a success reply from the terminal runtime as proof that something happened.
  - Fakes return success for create, input, and close while one of these is true:
    - the launcher never reports
    - the harness never becomes ready
    - a process survives
  - In every case kiki's state follows the launcher report, the ready handshake, the cascade protocol, or the `ProcessSupervisor` proof. It never follows the reply.
  - Three things do not count as outcomes:
    - a program status that Rex reports
    - an [agent](appendix-a-glossary.md#ext-agent) state that a Rex app shows
    - input that Rex accepted for a block
  - None of those three changes `AgentStatus`, [agent quiescence](appendix-a-glossary.md#agent-quiescence) (proof the agent is idle), the [process quiescence proof](appendix-a-glossary.md#process-quiescence-proof) (proof the processes are stopped), or any delivery or acknowledgement state.
  - Any program in a terminal can print a status or notice sequence, and Rex turns it into an event. A fixture prints both from a `user` pane. No kiki state changes, and kiki prints neither sequence itself.

### Reopen, close, and destroy

Closing a [thread](appendix-a-glossary.md#thread) deletes its [workspace](appendix-a-glossary.md#workspace) directory, so kiki first proves that nothing is still writing there. To do that it [freezes](appendix-a-glossary.md#freeze) (stops, without killing) every [process](appendix-a-glossary.md#ext-process) in the thread's terminals, checks the files, and only then removes anything. The tests below pin each step of that order.

- **Reopen.** Reopen keeps the thread `Closed` while its [durable](appendix-a-glossary.md#ext-durable) journal recreates [projections](appendix-a-glossary.md#projection).
  - Its [preflight](appendix-a-glossary.md#preflight) verifies that the [bookmark](appendix-a-glossary.md#bookmark) names `bookmark_expected_commit_id`. That is the latest placement updated by recorded successions (see [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target)).
  - It recreates the [jj](appendix-a-glossary.md#ext-jj) workspace at that exact [commit](appendix-a-glossary.md#ext-commit).
  - The reopened head is the new empty [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit) on top of it, and the relationship reads `current`.
  - A closed thread whose checkpointed commit was natively rewritten since close reopens at the successor without repair.
  - Close a follower (a thread that [follows](appendix-a-glossary.md#follows) another) with an incoming pending intent. Verify deferral or exact approved discard, then advance its parent while it is closed. Reopen independently with no stale delivery. Repeat with a late transition at the post-freeze check. Repeat again with a crash after the [follows edge](appendix-a-glossary.md#follows-edge) is removed.
  - Crash injection at every step either adopts the exact resource, [compensates](appendix-a-glossary.md#compensation) back to `Closed`, or records a stable [repair plan](appendix-a-glossary.md#repair-plan).
  - Reopen never shows the thread as [`Active`](appendix-a-glossary.md#thread-lifecycle-states) before a matching [ready handshake](appendix-a-glossary.md#ready-handshake).
  - Every new [incarnation](appendix-a-glossary.md#incarnation) independently re-proves exclusive [hook](appendix-a-glossary.md#ext-hook) control.
- **Close wants a quiet [agent](appendix-a-glossary.md#ext-agent).** [Agent quiescence](appendix-a-glossary.md#agent-quiescence) is the [harness adapter](appendix-a-glossary.md#ext-adapter)'s proof that the agent is idle.
  - Where the adapter proves agent quiescence, [`kk close`](09-commands.md#kk-close) preflight requires it. With a working agent, preflight reports that and exits with no mutation, no freeze, and no approval challenge.
  - For an adapter version with [`quiescence_detection: false`](13-architecture/harness-adapter.md#without-a-quiescence-proof), preflight proceeds with a warning. A working agent then produces [approval drift](appendix-a-glossary.md#approval-drift) and a [verified resume](appendix-a-glossary.md#verified-resume), never a loss.
  - Begin or refuse a dirty close (one with unsnapshotted edits). Verify that the workspace bytes, [operation frontier](appendix-a-glossary.md#operation-frontier), checkpoint, and [descendants](appendix-a-glossary.md#ext-ancestor) are unchanged.
  - Test the separate [snapshot step](09-commands.md#kk-thread-snapshot), which [D-0014](https://github.com/skeswa/kiki/blob/main/journal/decisions/0014-prepare-dirty-checkpoints-separately.md) decided. (A [snapshot](appendix-a-glossary.md#ext-snapshot) records edits in jj.)
    - Have the agent request a snapshot from a running [shell](appendix-a-glossary.md#ext-shell) tool while quiescence cannot be proved. Verify that `pending` returns immediately. Verify that [polling](appendix-a-glossary.md#ext-polling) its request ID after the next safe batch returns one result.
    - Kill the [daemon](appendix-a-glossary.md#ext-daemon) after jj writes the operation but before kiki saves the result. Verify that the same request recognizes that operation.
    - Authorize only `snapshot`, prepare the workspace, then decline close. Verify that the new head is recorded and the agent remains active.
- **No quiescence proof.** These hold for an adapter version with `quiescence_detection: false`:
  - [`kk ls`](09-commands.md#kk-ls) shows `working` whenever the [harness](appendix-a-glossary.md#harness) is alive and not blocked.
  - It never shows `idle` or `finished`.
  - A child with fresh tracked edits needs a separate snapshot approval before the parent can close. The snapshot waits for a proven boundary.
- **[Codex](appendix-a-glossary.md#ext-codex) permissions without a desktop.** The workspace config is empty, and the real Codex home holds different settings. Launch with the documented user-config arguments.
  - With no prompt, verify that an edit inside the workspace is permitted and that a request outside the [sandbox](appendix-a-glossary.md#ext-sandbox) is denied.
  - Repeat after reopen and after replacement.
  - Check that a conflicting launch argument cannot replace the generated home or hooks.
- **[Follow-up prompt](appendix-a-glossary.md#ext-prompt).** [`kk prompt`](09-commands.md#kk-prompt) starts a later user turn in a running conversation. [D-0012](https://github.com/skeswa/kiki/blob/main/journal/decisions/0012-submit-follow-up-prompts-as-user-turns.md) records why.
  - On each real supported harness, submit a multiline prompt with command-like text and no attached viewer. Verify one literal user turn, with the expected request id, in the original conversation.
  - Try each of these. No input is delivered in any of them:
    - a permission prompt between preflight and submission
    - a busy agent
    - a pending barrier
    - an incarnation change
    - an unauthorized caller
  - Lose the reply and restart the daemon. Then retry several times at once with the same request id. Prove that there is at most one turn, and return its receipt when one is available.
  - Refuse changed text under the same id.
  - No prompt body appears in summaries or audit arguments.
  - Run `kk prompt B` from unrelated thread A with only a `thread:self` allow rule. Verify refusal, then allow the cross-thread plan explicitly. After [credential](appendix-a-glossary.md#ext-credential) replacement, retry the old request id and verify refusal without a second turn.
  - Leave an [intent](appendix-a-glossary.md#sync-intent) [`Delivered`](05-cascade.md#what-the-row-holds) after the turn’s final [tool call](appendix-a-glossary.md#ext-tool-call). Submit a prompt with no viewer. Verify that it starts the next turn and that acknowledgement waits for the proven hook evidence.
- **Permission-prompt signal.** The [`attention_events`](13-architecture/harness-adapter.md#the-permission-prompt-signal) proof shows that a named harness event reports a permission prompt. With it, that event makes the agent read `blocked`. Without that proof, a permission prompt changes nothing, and a crash still gives `blocked`.
- **Close freeze and step order.** Close finds every process to freeze, records each one before signalling it, and runs its steps in a fixed order.
  - Roots (the processes the search starts from):
    - Close takes its roots from every [pane](appendix-a-glossary.md#ext-pane) in the [terminal group](appendix-a-glossary.md#terminal-group), [role panes](appendix-a-glossary.md#role-pane) and [`user`](appendix-a-glossary.md#user-pane) panes alike, plus every process identity recorded for the binding.
    - It re-reads each root from the OS.
    - A pane root is trusted only if its parent is the current server process.
  - The freeze is [write-ahead](appendix-a-glossary.md#ext-write-ahead). Each discovered identity is committed to [`process_records`](13-architecture/schema.md#terminals-and-processes), with its prior stop state and the freeze's lifecycle [operation id](appendix-a-glossary.md#ext-operation), before it is signalled.
  - It freezes roots, descendants, [session](appendix-a-glossary.md#ext-session) members, and [process-group](appendix-a-glossary.md#ext-process-group) members to a fixed point (until a repeat scan finds nothing new).
  - Its journaled steps run in this order:
    1. freeze
    2. [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck)
    3. holder scan
    4. checkpoint
    5. each child step
    6. final proof
    7. kiki-side termination of the [frozen set](appendix-a-glossary.md#frozen-set) with [verified exit](appendix-a-glossary.md#verified-exit)
    8. terminal-container close request
    9. [post-exit filesystem recheck](appendix-a-glossary.md#post-exit-filesystem-recheck)
    10. workspace forget
    11. directory delete
  - This one list is the order for every close, including [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal). Nothing is terminated before the final proof.
  - The **post-freeze recheck** runs immediately after the freeze and before the checkpoint.
    - It binds the frozen state to the approved [fingerprint](appendix-a-glossary.md#ext-hash).
    - It must show that no frozen member holds an open [descriptor](https://en.wikipedia.org/wiki/File_descriptor) under the repository's `.jj` directory.
  - The checkpoint names the exact commit with a jj command that is [pinned](02-invariants.md#everything-else-is-pinned) and ignores the working copy.
  - Children are synchronously reconciled or detached.
  - The **final proof** runs after the checkpoint and all child work. It re-asserts that every member is stopped, and it re-checks holders, the runtime pane set, the filesystem generation, and the fingerprint. For membership, it checks that each listed container still holds its recorded [launcher](appendix-a-glossary.md#pane-launcher) (if it had one) and exactly the processes recorded at the freeze.
  - The final proof is the recovery boundary.
    - A failure at or before it takes the verified-resume path before returning `Active`. A failed resume becomes `CloseFailed`.
    - A crash after it resumes the [idempotent](appendix-a-glossary.md#ext-idempotent) journal forward and never returns to `Active`.
  - Close never guesses from whether a file or directory exists.
- **Teardown order.** Kiki itself terminates the frozen set while it is still stopped, before it asks the runtime to close the group.
  - Per identity, kiki confirms the process is still stopped and still the recorded `(pid, start_time)`, sends [`SIGKILL`](appendix-a-glossary.md#ext-signal), and verifies the process is gone. (`SIGKILL` is the [signal](<https://en.wikipedia.org/wiki/Signal_(IPC)>) a process cannot catch or ignore.) A [zombie](https://en.wikipedia.org/wiki/Zombie_process) counts as exited.
  - Two [fixtures](appendix-a-glossary.md#fixture) are both dead before the close request is sent: one that traps (handles) or ignores every catchable signal, and one that a [hangup](appendix-a-glossary.md#ext-hangup) signal would start running again. Neither runs a single instruction after the final proof.
  - A process whose identity changed after it was stopped is continued (allowed to run again) and treated as unknown, never killed.
  - Where the OS offers a [process handle](https://man7.org/linux/man-pages/man2/pidfd_open.2.html), signals go through the handle.
  - The terminal-group close request is cleanup only, and its reply is never evidence.
  - The **post-exit filesystem recheck** then requires the generation and fingerprint to equal the final proof's journaled values.
    - It is re-read after a [`kkd`](appendix-a-glossary.md#kkd) crash, because kiki's watch on the directory is lost with the process.
    - Any mismatch is `CloseFailed` with files preserved. Forget and delete do not run.
- **Write-ahead freeze crash.** `kkd` is killed after stopping some members and before stopping others, and again after the freeze completes.
  - On restart the frozen set is rebuilt from `process_records`, never from memory or a second search.
  - Verified resume continues exactly the members recorded as previously running.
  - No member is left stopped without a row.
  - No row names a process that was never signalled as one that must be continued.
- **Frozen-step deadlines.** Every single step taken while the set is frozen is limited by [`[timeouts] frozen_step`](11-configuration.md#timeout-keys) (default `30s`).
  - A checkpoint, child step, or runtime call that exceeds it before termination begins takes verified resume. The thread is never left frozen behind a stalled step.
  - Once termination has begun, a failure is `CloseFailed` (or the plan's failed state). It is never a resume.
  - Waiting for a terminated process to be gone is limited by `[timeouts] verified_exit` (default `10s`). Expiry there is also `CloseFailed`, with files preserved.
  - A frozen member holding a descriptor under `.jj` (a jj process stopped while holding repository [locks](appendix-a-glossary.md#ext-lock)) fails the post-freeze recheck. It takes verified resume before any jj command is attempted.
- **Destroy order.** Destroy runs its steps in this order:
  1. freeze
  2. post-freeze recheck
  3. holder scan
  4. final proof
  5. termination of the frozen set with verified exit
  6. group close request
  7. post-exit filesystem recheck
  8. then bookmark deletion
  9. workspace forget and delete
  10. credential revocation
  11. [tombstone](appendix-a-glossary.md#ext-tombstone)
  - [Drift](appendix-a-glossary.md#drift) (a difference from what was approved) before termination takes verified resume.
  - Process termination is the first irreversible step. Crash injection after it yields only `DestroyFailed` or completion of the same plan.
- **Approval scope.** A close, destroy, or restart approval covers every process in the listed terminal containers at freeze time.
  - The rendered plan lists the preflight process inventory and states that scope. The plan card shows the container-scope statement.
  - The approval fingerprint covers exactly these: the set of terminal containers, the role launcher identities, the holder set outside those containers, the workspace state, the [checkpoint target](appendix-a-glossary.md#checkpoint-target), and the children.
  - The fingerprint does not cover the per-container process list. Processes inside a listed container are covered by container scope and are recorded at the freeze.
  - A process that joins a listed container between preflight and freeze is covered. It is recorded at the freeze, terminated under that statement, and is not drift.
  - "Membership change" drift means one of three things: a changed container set, a changed role launcher identity, or a changed set of holders outside the listed containers.
  - A [workspace holder](appendix-a-glossary.md#holder) outside every listed container is accepted only when the approved plan names that exact identity (see [accepted holder](appendix-a-glossary.md#accepted-holder)). Any other holder is drift.
- **Two kinds of quiescence.** The [process quiescence proof](appendix-a-glossary.md#process-quiescence-proof) is the [`ProcessSupervisor`](appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) freeze fixed point: every process is stopped and a repeat scan finds nothing new.
  - Only close, destroy, and repair use it.
  - The [cascade](appendix-a-glossary.md#cascade-reconciliation)'s boundary is agent quiescence, the harness adapter's `AgentStatus::Quiescent`, and never the process freeze.
  - Terminal observations satisfy neither.
- **Process quiescence proof cases.** These are driven through the `ProcessSupervisor` fake and repeated against real processes at the integration gate:
  - Fixed-point growth:
    - A member that [forks](appendix-a-glossary.md#ext-fork) (makes a copy of itself) during discovery grows the set on a later round.
    - The proof holds only after two identical complete samples with every member observed stopped.
    - A set that does not stabilize within `[timeouts] freeze_stabilize` (default `5s`) is `Unknown`.
  - Prior stop state:
    - A process that was already stopped before the freeze stays stopped after an aborted close.
    - A process that was running is continued.
  - A root whose OS start time disagrees with the record is a different process. It is treated as unknown, never as the recorded one.
  - Unknown holder:
    - A same-[UID](appendix-a-glossary.md#ext-uid) process (one run by the same user) outside the frozen set might hold the workspace. The result is then `Unknown`, unless the approved plan names that exact identity as accepted.
    - Files are preserved.
    - The result reports each offending pid, its command line, and the step that clears it.
    - `kkd`, its [child processes](appendix-a-glossary.md#ext-child-process), and the invoking [`kk`](appendix-a-glossary.md#kk) are excluded from the scan.
    - A process running as another user is invisible to the scan, and no test or message claims otherwise.
    - A member stopped by a debugger makes the result `Unknown`.
    - An unrecorded holder never blocks an `Active` thread's cascade boundaries and raises no standing issue.
  - Split during freeze:
    - A pane or tab added to the terminal group after the freeze is drift at the final proof.
    - Where the runtime advertises [`mutation_fence`](appendix-a-glossary.md#mutation-fence), the split is refused instead.
    - Neither case proceeds to an irreversible step.
    - Without a fence (a block on terminal changes) kiki detects pane-set and tab-set changes only. It makes no claim about terminal input sent to a frozen pane.
  - Drift found by the post-freeze recheck or the final proof preserves files and takes the verified-resume path. Drift means any of these:
    - a changed container set
    - a changed role launcher identity
    - at the final proof, a listed container that no longer holds exactly the processes recorded at the freeze
    - a new holder outside the listed containers
    - a changed runtime pane set
    - a new filesystem generation
    - a changed fingerprint
  - Verified resume:
    - Members are continued children before parents, session leaders last.
    - Every member keeps its recorded identity, and none that was running is left stopped.
    - Resume proves every role that was live at freeze time. It requires those role-launcher identities and the terminal group, and the `agent` launcher must answer.
    - The set of roles that had already ended is part of the frozen record. A `shell` or [`ui`](appendix-a-glossary.md#ui-role-pane) pane the user closed before the freeze does not fail the resume.
    - A `user`-pane process that exited during the freeze is reported and is not a failure.
    - Only then may the thread return to `Active`. The test resumes the same incarnation without a new handshake. It then repeats with a reused PID, and with a missing launcher. Both failures preserve the workspace.
    - A resume that cannot be proved is `CloseFailed`, with the workspace present.
    - If a [tool batch](appendix-a-glossary.md#tool-batch) was in flight when the freeze began, the incarnation's batch state is unknown after resume. The unknown-batch rule then applies: hard restart to a clean boundary with files untouched.
  - Verified exit:
    - Exit is verified per recorded identity by kiki's own termination, before the runtime is asked to close anything.
    - Two fake runtimes change nothing: one that replies success to a close request while a process survives, and one that never replies.
    - Workspace deletion depends only on every frozen identity being gone, the holder scan, and the post-exit filesystem recheck.
    - If exit cannot be verified, the files stay and the lifecycle reports a failure.
- **Close approval binding.** A close approval is bound to the rendered plan and the preflight fingerprint.
  - Drift discovered after the freeze causes a verified resume and a fresh plan and approval.
  - The daemon never prompts while leaving a terminal group frozen.
- **Bookmark creation and retry.** Try a human bookmark at the base. Then [race](appendix-a-glossary.md#ext-race-condition) a human's own jj bookmark creation at the exact proposed target. Crash after jj creates the name but before the placement row commits. Only the create operation that is [attributed](13-architecture/op-log-watcher.md#op-attribution) to kiki may be adopted or compensated. A competing name survives. See [D-0015](https://github.com/skeswa/kiki/blob/main/journal/decisions/0015-create-only-bookmarks-and-preserve-revisions.md).
- **Destroy keeps revisions.** Put extra bookmarks on the tip and on an interior commit. Destroy removes the managed bookmark and preserves both other names and their targets. A request to abandon revisions is rejected before any [side effect](appendix-a-glossary.md#ext-side-effect).
- **Destroy crash injection.** Crash around bookmark deletion, terminal and workspace cleanup, and tombstoning (marking the thread as destroyed).
  - Each crash ends only in the recorded `DestroyCommit`, `DestroyFailed`, or `Destroyed` outcome.
  - After the first irreversible step, no recovery path relabels the thread `Active`, `Closed`, or [`ProjectionDiverged`](appendix-a-glossary.md#projection-divergence).
  - [`kk repair`](09-commands.md#kk-repair) can only finish the exact approved plan, through [`retry-destroy`](appendix-a-glossary.md#retry-destroy).

### Projection issues and the terminal runtime

A [projection](appendix-a-glossary.md#projection) is a changeable outside thing that stands for a [thread](appendix-a-glossary.md#thread), such as its [bookmark](appendix-a-glossary.md#bookmark), [workspace](appendix-a-glossary.md#workspace) path, or [terminal group](appendix-a-glossary.md#terminal-group). [Projection divergence](appendix-a-glossary.md#projection-divergence) means one of them no longer matches kiki's records.

- **[Projection issues](appendix-a-glossary.md#projection-issue).** Workspace-record, path, bookmark, and terminal mismatches all produce [durable](appendix-a-glossary.md#ext-durable) projection issues.
  - Only a unique, identity-preserving normalization may auto-repair. (That is a correction with one possible answer that does not change which thing is meant.)
  - Every ambiguous plan uses a stable repair id, and that id goes stale when the observed state changes.
  - While only the bookmark diverges, safe workspace-head tracking and [follows](appendix-a-glossary.md#follows) classification continue.
  - While the terminal diverges, observation continues but [boundary mutation](appendix-a-glossary.md#safe-boundary) (changes made at a safe boundary) is suspended.
  - While the workspace's identity or path is ambiguous, both are suspended.
- **[`TerminalMissing`](appendix-a-glossary.md#terminalmissing) causes and role identity.** `TerminalMissing` is raised for each of its causes, and a role belongs to one process identity.
  - The causes are:
    - a missing or changed [server instance](appendix-a-glossary.md#server-instance), which includes every server restart
    - a server instance [`kkd`](appendix-a-glossary.md#kkd) did not start
    - a missing terminal group
    - a terminal group that is still there but empty
    - an ended `agent` role [launcher](appendix-a-glossary.md#pane-launcher)
  - A role is bound to the claiming process identity `(pid, start_time)`.
    - It survives a `shell` or [`ui`](appendix-a-glossary.md#ui-role-pane) launcher replacing itself with the [shell](appendix-a-glossary.md#ext-shell) or UI program.
    - It ends when that identity ends.
    - A [pane](appendix-a-glossary.md#ext-pane) with no claiming identity has no role; [`user`](appendix-a-glossary.md#user-pane) names that absence.
  - While `TerminalMissing` is open, boundary delivery, [materialization](appendix-a-glossary.md#materialization), and lifecycle mutation are blocked. The exceptions are approved restart, `cleanup-failed-restart`, [`close-without-terminal`](appendix-a-glossary.md#close-without-terminal), and destroy plans.
  - A match on a different server instance never rebinds a thread. That holds for a matching [Rex](appendix-a-glossary.md#rex) session, window, or block id, label, or [working directory](appendix-a-glossary.md#ext-working-directory). The [fake](appendix-a-glossary.md#fake) run with restore on returns the same ids with different programs behind them, and no thread rebinds.
- **Observed server change.** The server instance changes while `kkd` is watching, and the new peer is one `kkd` did not start. A `rex` server that someone started by hand on kiki's [socket](appendix-a-glossary.md#ext-unix-socket) is one way to get there.
  - Kiki ends the old [`terminal_servers`](13-architecture/schema.md#tables) row, which ends its bindings and raises `TerminalMissing`. It does not re-prove survivors.
  - It records the new peer as `Unverified` and provisions nothing on it.
  - The fix is `replace-terminal-server`, and after it `restart-terminal` for each thread.
- **Instance change that `kkd` made.** `kkd` itself starts a new server, for example after a server crash. The new row is `Open`, and each thread needs only `restart-terminal`.
- **[Unbound containers](appendix-a-glossary.md#unbound-container).** An unbound container is a terminal container on the current server instance with no current binding.
  - A group whose binding ended because its `agent` launcher died, while the group itself survived, is one.
  - Its member [processes](appendix-a-glossary.md#ext-process) are terminal members, not orphans. No [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess) is raised for them.
  - `restart-terminal` and `close-without-terminal` both list it, with its processes, and dispose of it (end those processes and close it).
- **[`TerminalMoved`](appendix-a-glossary.md#terminalmoved).** A person can move a window from one [Rex session](appendix-a-glossary.md#rex-session) to another. Its blocks keep their ids and their programs keep running.
  - A window moved into thread B's Rex session holds `user` panes of B. B's close lists and accounts for them like any other `user` pane.
  - Thread A's `agent` block is moved into B's Rex session. `kkd` raises `TerminalMoved` on A and nothing on B.
  - While it is open, boundary delivery, materialization, and lifecycle mutation are blocked for A, exactly as for `TerminalMissing`.
  - Kiki never adopts the new location. A's binding is not rewritten, and B gains no role.
  - Moving the window back clears the issue with no repair, once `kkd` observes the block in the bound Rex session.
  - Otherwise [`kk repair`](09-commands.md#kk-repair) offers `restart-terminal`. Its plan lists the moved blocks by id, ends their processes with [verified exit](appendix-a-glossary.md#verified-exit), and does not close B's Rex session or touch B's other blocks.
  - The same cases run with a moved `shell` or `ui` role block.
  - A moved window is found from a snapshot after a lost event, not only from a live event.
- **No container reuse.** A terminal restart never binds a [remnant](appendix-a-glossary.md#remnant-container) or unbound container, whatever its label or working directory.
  - The plan's precondition is that no recorded process survives outside the listed containers. If one does, the plan stops and [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans) comes first.
  - The restart plan does these things:
    1. It lists every remnant and unbound container, with its processes, for approval.
    2. It claims the approval with the operation journal.
    3. It freezes the processes in the listed containers.
    4. It proves that each listed container holds exactly the processes recorded at freeze. Then it terminates them with verified exit and sends each container a close request.
    5. It runs the [holder scan](appendix-a-glossary.md#holder) and the orphan scan again.
    6. It provisions a fresh terminal group with new launchers.
  - The same disposal runs in `close-without-terminal` and in destroy from `ProjectionDiverged`.
- **Failed terminal restart.** `restart-terminal` is a journaled lifecycle operation with its own step list.
  - Crash injection at every step resumes the same plan.
  - A failure after provisioning leaves `TerminalMissing` open and the thread `ProjectionDiverged`.
  - The half-made group is then removed by [`cleanup-failed-restart`](appendix-a-glossary.md#cleanup-failed-restart). That plan has the same limits as [`cleanup-failed-create`](appendix-a-glossary.md#cleanup-failed-create).
  - If the freeze of remnant processes returns `Unknown`, the plan takes verified resume and stops. Nothing is terminated.
  - A restored login shell that sits in the [jj](appendix-a-glossary.md#ext-jj) workspace is found as a holder and listed. It is never adopted and never silently killed.
- **Context resolution.** Resolution by Rex block identity reads [`REX_BLOCK`](13-architecture/daemon.md#context-discovery). It succeeds only when `kkd` verifies one thing from the [CLI](appendix-a-glossary.md#ext-cli) connection's peer [credentials](appendix-a-glossary.md#ext-credential): the caller descends from that block's `child` process on the current server instance.
  - Refused cases:
    - an id copied into an unrelated process's environment
    - an id from another Rex server
    - an id from a previous server instance, including the same id returned by a server that ran with restore on
  - A block whose window was moved resolves by the Rex session `kkd` observes it in now, not by anything the pane's environment remembers.
  - The [overlay](appendix-a-glossary.md#overlay-tui) inside a kiki client uses the client's own view. The view serves only to find the thread for read-only and navigation commands. A mutation (a command that changes something) invoked that way still requires the thread credential and any approval.
  - Rex supplies no "active pane" variable, and kiki reads none.
  - Rex ids never take the place of a credential.
- **Presenter under an [agent](appendix-a-glossary.md#ext-agent).** The presenter is the foreground program that shows an approval to the human (see [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter)).
  - [`ConfirmApproval`](appendix-a-glossary.md#beginapproval) is refused when the presenter process is a [descendant](appendix-a-glossary.md#ext-process-descendant) or session member of any recorded `agent`-role launcher. That includes a presenter started by an agent's [tool call](appendix-a-glossary.md#ext-tool-call) in its own pane.
  - The same presenter in a `shell` or `user` pane is accepted.
- **[Harness](appendix-a-glossary.md#harness) environment.** The test checks which [environment variables](https://en.wikipedia.org/wiki/Environment_variable) each pane sees.
  - The harness process and its tool children see no `REX_*` variable.
  - The `agent` pane keeps [`KIKI_THREAD_ID`](13-architecture/terminal-runtime.md#provisioning).
  - No pane of any role sees a redirected `XDG_CONFIG_HOME` or `XDG_STATE_HOME`.
  - No pane of any role sees a variable that came from the terminal that happened to invoke [`kk`](appendix-a-glossary.md#kk), such as that terminal's `TERM_PROGRAM`, window id, or [multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer) variables.
  - `kkd` starts the server with a constructed environment: the user's login baseline (what a fresh login sets) and no `REX_*` variable. Rex has no per-terminal environment option, so every pane inherits that environment.
  - Panes see only the constructed login baseline, what Rex adds (`REX_BLOCK`, `REX_BIN_DIR`, and its own directory first on `PATH`), and what the launcher sets for the role.
  - The launcher sets [`REX_SERVER`](13-architecture/terminal-runtime.md#starting-and-addressing-the-server) to the dedicated server's address for the `shell` and `ui` panes. A `rex` command typed there reaches the dedicated server and not the user's own.
  - The harness's launch settings hold no Rex [hook](appendix-a-glossary.md#ext-hook) entry. A [fixture](appendix-a-glossary.md#fixture) that ran `rex skill setup` beforehand fails the exclusive-hook proof. Kiki never runs `rex skill setup`.
- **Server start and configuration.** `kkd` regenerates [`<rex_dir>/init.lua`](11-configuration.md#the-generated-rex-configuration-file) immediately before every server start.
  - In v1 the file is empty apart from a comment. It defines no key bindings, no actions, and no resume trust rules.
  - A file that something else changed is replaced.
  - The user's own Rex configuration and state are byte-identical before and after every test. The user's own Rex server, when one runs, keeps its identity and its sessions.
  - The start is exactly `rex --autostart=false server run` with `--listen`, `--state-dir`, `--config`, `--restore=false`, `--max-sessions 0`, and `--max-blocks 0`. Every other `rex` call kiki makes passes `--autostart=false`. Kiki never runs `rex server start` or `rex server install`.
  - Restore is turned off by the flag, not by the file. A test that corrupts `init.lua` after the start still sees an empty server after a restart.
  - `kkd` checks that `<rex_dir>/server.sock` fits the platform's socket path limit before it starts anything. A path that is too long fails with an error that names the limit. The fake, like the real runtime, exits with an error on such a path.
  - `kkd` sends its pinned (fixed in advance) [API](appendix-a-glossary.md#ext-api) revision in the `hello` and checks the server version and the negotiated revision in the `welcome`. An unsupported server fails lifecycle commands with an error that names the found and required versions, and corrupts nothing.
  - [`kk attach`](09-commands.md#kk-attach) never starts a server. With no server running and `kkd` unreachable, it fails.
  - `kkd` recognises a server it started by the peer identity on its `Open` row. It accepts the server's `instance_id` as the [`server_instance_id`](13-architecture/terminal-runtime.md#identity) only when the socket peer is that process and the `pid` in `server.status` is the same. A server that `kkd` did not start is unverified. `kkd` ends the old row, which ends its bindings and raises `TerminalMissing`, and records the new peer as `Unverified`. Nothing is provisioned on it. Its exit is the `replace-terminal-server` plan below, followed by `restart-terminal` for each thread.
  - A `terminal_servers` row is in one of four states: `Starting | Open | Unverified | Ended`.
  - After a failed start, `kkd` does not start again at once. It starts a server on demand, the next time a command needs one.
  - `kkd` writes a `terminal_servers` row in state `Starting` before it [spawns](appendix-a-glossary.md#ext-fork) a server. It moves the row to `Open` once it has read the server's peer identity.
    - `kkd` is killed between the two. On restart it finds the `Starting` row and recovers from it, as [Terminal runtime](13-architecture/terminal-runtime.md) describes.
    - No fault order leaves two servers running for one user.
- **[`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server).** This plan is user-scoped, not thread-scoped. It is applied with `kk repair --server`.
  - [`[terminal] rex_bin`](11-configuration.md#terminal-keys) or [`[paths] rex_dir`](11-configuration.md#path-keys) is changed while an instance is open. `kkd` starts no second server. It keeps the old one and reports that a change is pending.
  - For those keys only the user config file counts. A value from the invoking terminal's environment or flags is ignored.
  - The plan lists every thread and process the replacement stops.
  - It needs a one-shot approval. Without one, nothing is stopped.
  - Once approved, it stops the old server with verified exit and only then starts a new one.
  - A crash at any step resumes the same plan and never leaves two servers.
- **Service placement.** On macOS `kkd` runs as a [launchd](https://en.wikipedia.org/wiki/Launchd) user agent. On Linux it is a [systemd](https://en.wikipedia.org/wiki/Systemd) user unit.
  - `kkd` starts the Rex server as its own [service-manager](appendix-a-glossary.md#ext-service-manager) unit, not as a child inside `kkd`'s unit. That is a separate launchd job on macOS and a separate transient systemd user unit on Linux.
  - After a reboot or a login, the service manager does not start the server unit by itself. `kkd` starts it on demand, the next time a command needs it.
  - **The server must outlive `kkd`.** This is a proof gate under each real service manager, not a fake:
    - `kkd` is crashed with [`SIGKILL`](appendix-a-glossary.md#ext-signal), restarted through the service manager, and upgraded.
    - Each time, the server and every agent keep running with unchanged process identities.
    - The returning `kkd` verifies the same server instance and continues the same bindings.
  - With `kk` first invoked from inside a terminal application, quitting that application leaves `kkd`, the server, and every agent running.
  - This is an integration gate on each platform.
  - A [Rex app](appendix-a-glossary.md#rex-app) that was viewing the server quits, and then updates itself. The server and every agent keep running with unchanged process identities.
- **No service manager.** Many containers and [CI](appendix-a-glossary.md#ext-ci) runners have no user service manager. There, `kkd --foreground` runs under whatever supervisor the operator uses.
  - `kkd` starts the Rex server as a detached process in its own [session](appendix-a-glossary.md#ext-session), not as a child that dies with `kkd`.
  - The survival proof above is a gate for this mode too. `kkd` is crashed with `SIGKILL`, restarted, and upgraded. Each time, the server and every agent keep running with unchanged process identities.
  - The returning `kkd` verifies the same server instance and continues the same bindings.
  - A platform mode that fails the proof is unsupported. It is not shipped with a weaker promise.
- **macOS over [SSH](appendix-a-glossary.md#ext-ssh) with no [GUI](appendix-a-glossary.md#ext-gui) login.** (A GUI, or graphical user interface, is the desktop with windows.) `kkd` and the server run in launchd's per-user domain, not the GUI domain.
  - Start on a host with no graphical login. Disconnect the last SSH session after setup, reconnect, then run the crash, restart, and upgrade tests. A test in a graphical login cannot qualify this mode.
  - For both [headless](appendix-a-glossary.md#headless) modes, keep this evidence:
    - the OS version
    - the supervisor and job settings
    - the service domain or session
    - the process ids **and start times** before and after each step
    - the binding that the returning [daemon](appendix-a-glossary.md#ext-daemon) observed
  - Qualify (count as proved) only the configuration tested. Until that evidence exists, report the mode as unverified and refuse unsupported setup with code 4.
- **A full lifecycle with zero attached clients.** No kiki client, Rex app, overlay, `ui` pane, or desktop session exists at any point in the test.
  - Under an [automation credential](appendix-a-glossary.md#automation-credential) and an activated policy, the test runs [`kk init`](09-commands.md#kk-init), [`kk new`](09-commands.md#kk-new), [`kk close`](09-commands.md#kk-close), [`kk reopen`](09-commands.md#kk-reopen), and a `kk repair` restart.
  - Each step reaches the same end state as it does with a client attached, and every safety proof runs.
  - [`kk ls --json`](09-commands.md#kk-ls) and [`kk events`](09-commands.md#kk-events) report what the overlay would show.
  - `kk attach` over SSH later opens a kiki client on the running thread. Opening and closing it change nothing in kiki's recorded state.
- **Server restart.** The [dedicated server](appendix-a-glossary.md#dedicated-rex-server) stops and starts again.
  - What the runtime does:
    - The fake and the real runtime, started with `--restore=false`, both come back empty: no Rex sessions, no blocks, and a new `instance_id`.
    - Nothing is saved, and no program is started again.
  - What kiki does:
    - It records a new `server_instance_id`.
    - It ends every binding from the old instance.
    - It retires every [incarnation](appendix-a-glossary.md#incarnation) without acknowledgement (it does not count unfinished deliveries as received).
    - It runs the [orphan scan](appendix-a-glossary.md#orphan-scan).
    - It raises `TerminalMissing` for each affected thread.
  - What does not happen:
    - No thread is reported [`Active`](appendix-a-glossary.md#thread-lifecycle-states) because the server came back.
    - [`kk status --no-jj`](09-commands.md#kk-status) and `kk ls` do not show a ready agent for it.
    - No boundary mutation runs against it.
  - A fixture with a resumable harness session proves the runtime starts no agent after the restart. The generated `init.lua` holds no resume trust rule, and restore is off.
- **A server that ran with restore on.** This is always an unverified server that `kkd` did not start.
  - The fake, like the real runtime, brings back each Rex session and block with the same ids, running a login shell in place of the original command.
  - `kkd` records the server as `Unverified` and provisions nothing on it.
  - No restored pane is ever reported `Active`, and no returning id rebinds a thread.
  - Kiki publishes no label to a remnant container.
  - A restart happens only through an approved `kk repair` plan with a fresh credential, launch settings, gate, and handshake, in a freshly provisioned group.
- **Daemon restart with a surviving server.** `kkd` reconnects, verifies the `server_instance_id` against its record, takes a snapshot of the server's state, and reconciles. Bindings whose recorded process identities are still live under the same instance continue without a new incarnation.
- **Orphan recovery.** An [orphan](appendix-a-glossary.md#orphan) is one of two things:
  - a recorded process identity that is alive with no current binding and is not a member of a container on the current server instance; or
  - a [harness remnant](appendix-a-glossary.md#harness-remnant): any descendant of a live `agent` launcher, other than the launcher, while no incarnation is live. A remnant need not have been recorded before.

  The cases:
  - A worker process that ignores [hangup](appendix-a-glossary.md#ext-hangup) survives a `SIGKILL` of the dedicated server and is absent from every [terminal view](appendix-a-glossary.md#terminal-view).
  - The orphan scan runs at daemon start, at the instance change, and before a replacement. It finds the worker by recorded identity and raises `OrphanedProcess`.
  - The fixture's worker is a recorded identity: the harness itself.
  - A second fixture uses a tool child that kiki never recorded, and whose `agent` launcher died with the server.
    - It is neither a recorded identity nor a descendant of a live launcher, so it raises no `OrphanedProcess`.
    - Instead the [`restart-terminal`](appendix-a-glossary.md#restart-terminal) plan's holder scan reports it by pid and command.
    - The plan stops until it names the process as accepted or the process is gone.
    - Kiki does not signal it.
  - A third fixture is a harness remnant: the harness dies under a live `agent` launcher and leaves an unrecorded tool child. It raises `OrphanedProcess`.
  - While the issue is unresolved, kiki blocks replacement, materialization, and deletion for that workspace. It activates no gate there.
  - The plan that resolves `OrphanedProcess` is [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans). It needs a one-shot approval.
    - For a survivor it uses the recorded identities. For a remnant it runs freeze discovery rooted at the launcher.
    - It records `FreezeDiscovery` rows under the approval before it signals anything.
    - It stops, re-verifies, and terminates only those exact identities, and verifies their exit.
    - A remnant's launcher is left alive.
  - Recorded role processes that are pane members on the current instance are terminal members and raise no orphan issue. That includes the members of an unbound container.
  - An unrecorded same-UID holder raises no standing issue. It surfaces only as an `Unknown` result in an operation that would delete the workspace.

- **Event loss and resync.** Resync means reading the whole state again. The runtime fake drops the connection, closes a connection that fell too far behind, and changes instance between a subscription and its snapshot.
  - Events on one connection are numbered from 1 with no gaps. After a reconnect the numbers start again at 1, and events sent in between are lost.
  - In every case `kkd` resubscribes, takes a fresh snapshot, reconciles every binding against the snapshot and the OS, and republishes presentation. It also does so after any error and after a changed `instance_id`.
  - No decision is rebuilt from the runtime's event history.
  - A block created outside any window is absent from `session.view` and does not change its revision. The snapshot still finds it through `session.list_blocks`, and close counts it as a `user` pane.
  - A [runtime label](appendix-a-glossary.md#runtime-label) renamed by another socket peer is republished to its bound terminal group and is never read back as input.
- **Caller-local focus with two attached clients.** [Caller-local focus](appendix-a-glossary.md#caller-local-focus) moves only the viewer who ran the command.
  - Each kiki client registers with `kkd` ([`AttachClient`](13-architecture/grpc.md#switch-and-attach)) and reports the pane it is focused on. The registry is in memory only. After a `kkd` restart it is empty until each client registers again, and nothing else is lost.
  - [`kk switch <thread>`](09-commands.md#kk-switch) typed in a pane names its block through `REX_BLOCK`. `kkd` verifies the block, finds the one registered client focused on it, and [relays](appendix-a-glossary.md#ext-relay) `RequestFocus`. Only that client moves. The other client's view is unchanged.
  - A switch issued from a client's overlay or [thread sidebar](appendix-a-glossary.md#thread-sidebar) moves that client and no other.
  - A command with no viewer (an agent's tool call, a script, a pane nobody is focused on) resolves [`NoCallerClient`](appendix-a-glossary.md#nocallerclient) and moves no one. `kk switch` then exits with code 4.
  - A pane that two clients are focused on at once also resolves `NoCallerClient`. Neither client moves.
  - An agent's tool call has no `REX_BLOCK`, because the harness is started without it.
  - `kk switch --all-clients <thread>` is the only form that moves every registered kiki client. It is never used as a fallback.
  - No form of switch calls one of Rex's shared focus methods, and none moves a Rex app.
  - Feature detection (finding out what the server can do) reads the negotiated API revision and the method list the server reports. The fake accepts an unknown parameter silently, and that must not be mistaken for support.
  - No form of switch creates or closes a pane, or ensures one again, and none uses up a [`HumanApproval`](appendix-a-glossary.md#human-approval).
- **The kiki client's terminal view.** The [kiki client](appendix-a-glossary.md#kiki-client) draws a thread's terminals from Rex's streams.
  - **First paint.** A fixture program prints numbered lines without pause while a client attaches. The client's screen must equal that of a reference terminal fed the whole byte stream. No line is missing and none is drawn twice. This is the open first-paint gate (see [Integration-only surfaces](#integration-only-surfaces)).
  - **Input.** Keys, pasted text, mouse events, wheel events, and focus events sent by the client reach the program in the focused block, and only that block.
  - **Size and ownership.** A client claims the blocks it shows, and they take its size. With no client, a terminal is 80 columns by 24 rows and has no owner, and the program keeps running.
  - **Two clients.** Two clients of different sizes show one thread. Each terminal has the size of the client that claimed it last. The other client draws it at that size, cropped or with empty space around it, and marks its title `sized elsewhere`. Typing in the pane claims it.
  - **Hidden blocks.** A block outside every tab, or in a floating layer, is not drawn. The [client bar](appendix-a-glossary.md#client-bar) counts it, so nothing in the group is hidden without a sign.
  - **Reconnect.** The client's control connection drops. It reconnects with its reconnect token, keeps its client id and the blocks it owned, and reads the state again, because events sent in between are lost. Its screen ends equal to the reference terminal's.
  - **End of stream.** When a block closes, its stream ends, and the client removes that pane without closing.
  - **No meaning from the screen.** The client shows the terminal's own bytes. No kiki state is read from what a harness draws.
  - A client that is opened, resized, or closed changes no thread state and no approval.
- **`TerminalMissing` repair.** A `TerminalMissing` repair can restart the thread to `Active`, or execute a stable `close-without-terminal` plan to `Closed`.
  - That plan's [loss inventory](appendix-a-glossary.md#loss-inventory) runs in [preflight](appendix-a-glossary.md#preflight).
  - Claiming its approval enters `CloseCommit`.
  - Its precondition is that no recorded process survives outside the listed containers.
  - Its journaled `CloseCommit` steps use the general close order. Nothing is terminated before the final proof.
    1. The processes in the listed remnant and unbound containers are frozen, which records their identities.
    2. The [post-freeze recheck](appendix-a-glossary.md#post-freeze-recheck) runs.
    3. The holder scan runs.
    4. The checkpoint is placed.
    5. Each child step runs.
    6. The final proof shows that each listed container holds exactly the processes recorded at the freeze.
    7. Kiki terminates the frozen processes itself, with verified exit.
    8. The terminal-container close request is sent for each listed container.
    9. The post-exit filesystem recheck runs.
    10. The jj workspace is forgotten.
    11. The directory is deleted.
  - A failure before the final proof takes verified resume of the frozen processes. Files are preserved, and the thread goes `CloseCommit --> ProjectionDiverged`, mirroring `DestroyCommit`.
  - A fixture that terminates any listed process before the final proof fails the test.
  - Crash injection at each step resumes the same plan and never returns the thread to `Active`.

### Hook outages and barriers

- **[Daemon](appendix-a-glossary.md#ext-daemon) unreachable from the [hook](appendix-a-glossary.md#ext-hook).** When [`kk-hook`](appendix-a-glossary.md#kk-hook) cannot connect to [`kkd`](appendix-a-glossary.md#kkd) and be admitted within [`[timeouts] hook_connect`](11-configuration.md#timeout-keys) (default `1s`), it checks the [thread](appendix-a-glossary.md#thread)'s [barrier marker](appendix-a-glossary.md#barrier-marker). It also writes to `~/.config/kiki/repos/<repo_id>/errors/<thread_id>.log`.
  - **Marker absent.** The hook denies the call. Time out the first sibling call of a batch, then admit the second on the same daemon with a pending [intent](appendix-a-glossary.md#sync-intent). Neither tool may run during the update. Hold an earlier writer open, and verify that mutation waits for proof that the writer has stopped. [D-0013](https://github.com/skeswa/kiki/blob/main/journal/decisions/0013-prove-admission-and-delivery.md) records this rule.
  - **Marker present.** The hook answers with the generic blocking deny. The [tool call](appendix-a-glossary.md#ext-tool-call) does not run.
  - `hook_connect` covers only connecting and being admitted. A test that stalls `kkd` after admission never sees the non-blocking decision.
  - A reconciliation pending during the outage must still be delivered on the next successful PreToolUse round-trip.
  - If the watcher saw the trigger, [durable](appendix-a-glossary.md#ext-durable) state lives in [`sync_intents`](13-architecture/schema.md#metadata-and-cascade).
  - Otherwise, restart [catch-up](13-architecture/op-log-watcher.md#daemon-restart-catch-up) reconstructs it from [jj](appendix-a-glossary.md#ext-jj)'s [op log](https://docs.jj-vcs.dev/latest/operation-log/) (jj's record of every operation run against the repo).
  - If the [agent](appendix-a-glossary.md#ext-agent) edited the stale tree during the outage, the next probe enters [`RecoveryRequired`](05-cascade.md#recovery-steps) rather than treating the tree as clean.
- **Active barrier during an outage.** A [barrier](appendix-a-glossary.md#delivery-barrier) is the saved decision to block a batch. With a durable marker, every tool in the batch stays blocked across a restart.
- **Hook budget after admission.** Once `kkd` has admitted a call into a reconciliation, `kk-hook` waits up to `[timeouts] slow_path` (default `30s`).
  - A reconciliation that finishes inside the bound answers every call in the batch with the saved payload.
  - If the bound expires, the answer is a generic blocking deny ("kiki is reconciling; try again").
  - If the reconciliation's owner crashes, the answer is the same generic blocking deny.
  - In neither case is the answer "continue", and no tool in the batch runs.
  - Each [adapter](appendix-a-glossary.md#ext-adapter)'s generated configuration pins the harness-side hook [timeout](appendix-a-glossary.md#ext-timeout) above `slow_path` plus a margin. A [fixture](appendix-a-glossary.md#fixture) with the pin at or below `slow_path` fails the launch proof.
- **Barrier before mutation.** The [`Block` admission](appendix-a-glossary.md#batch-admission) and the complete soft-barrier identity (which batch the barrier holds) are saved before the first reconciliation mutation. Crash injection between every probe, jj, filesystem, and [SQLite](https://www.sqlite.org/) step must never leave changed files with an unbound batch (one that no barrier holds).

### Cascade classification and materialization

A [cascade](appendix-a-glossary.md#cascade-reconciliation) carries a parent [thread](appendix-a-glossary.md#thread)'s changes into the threads that [follow](appendix-a-glossary.md#follows) it. A change that needs reconciliation is one of two kinds. In a [`NativeRewrite`](appendix-a-glossary.md#nativerewrite), [jj](appendix-a-glossary.md#ext-jj) has already rewritten the child's commits. In a [`ParentAdvance`](appendix-a-glossary.md#parentadvance), the parent gained a new [commit](appendix-a-glossary.md#ext-commit) and kiki [rebases](https://git-scm.com/docs/git-rebase) the child. [Materialization](appendix-a-glossary.md#materialization) means updating a [workspace](appendix-a-glossary.md#workspace)'s files on disk to match. A [safe boundary](appendix-a-glossary.md#safe-boundary) is a moment when the [agent](appendix-a-glossary.md#ext-agent) is not in the middle of an edit.

- **Native [ancestor](appendix-a-glossary.md#ext-ancestor) evolution.** Amending thread A causes jj to evolve thread B's repository [working-copy commit](appendix-a-glossary.md#ext-working-copy-commit).
  - The [classifier](05-cascade.md#classification) (the code that decides which kind of change happened) records `NativeRewrite` with the exact old-base → evolved-base ids.
  - It performs no redundant (unneeded) rebase.
  - At B's safe boundary, it verifies that B's current commit still contains that base before materializing it (updating B's files to match).
- **Parent-head advance.** Adding revision A2 in A's managed workspace updates A's persisted [live head](appendix-a-glossary.md#live-head).
  - A's checkpoint [bookmark](appendix-a-glossary.md#bookmark) remains on A1, and [`bookmark_expected_commit_id`](13-architecture/schema.md#threads) does not change.
  - No bookmark issue is raised. Once A2 has content or a description, status shows the relationship `behind`.
  - The classifier records `ParentAdvance` from the exact live head.
  - At B's boundary, kiki rebases only the validated single-parent [owned chain](appendix-a-glossary.md#owned-chain) (see [owned stack](appendix-a-glossary.md#owned-stack)).
  - Merge, multiple-root, or foreign (not this thread's) [topology](appendix-a-glossary.md#ext-topology) stops as [`TopologyDiverged`](appendix-a-glossary.md#topologydiverged).
- **`ParentAdvance` result is persisted.** A successful `ParentAdvance` persists B's actual result as `threads.thread_head_commit_id`, in the same [transaction](appendix-a-glossary.md#ext-transaction) as the materialized intent.
  - The [watcher](appendix-a-glossary.md#op-log-watcher) does not start another cascade for the [attributed](13-architecture/op-log-watcher.md#op-attribution) (known to be kiki's own) [jj operation](appendix-a-glossary.md#ext-operation).
  - The head advance is not lost; checkpoint classification still runs on it.
- **Multi-workspace cascade in A→B→C.** One jj operation may logically evolve both B and C.
  - Both receive independent `NativeRewrite` intents immediately, from comparing the before and result operations.
  - B and C materialize at their own boundaries.
  - If an explicit advance of B evolves C, the initiating reconciliation handler records C's intent. It does so even though the watcher does not start another cascade for the attributed operation.
- **Direct human materialization.** A person may run `jj workspace update-stale` directly in stale B.
  - In a non-colocated repository that changes B's files without creating a new head in the [op log](appendix-a-glossary.md#ext-operation-log).
  - In a [colocated](https://docs.jj-vcs.dev/latest/git-compatibility/) repository (one shared with [Git](appendix-a-glossary.md#ext-git)) it also records a "reset git head" operation. The watcher classifies that as no [base transition](appendix-a-glossary.md#base-transition).
  - In both cases the boundary probe detects [`FreshClean`](05-cascade.md#workspace-probe) or `FreshDirty`, performs no duplicate update, and still delivers context for the unresolved intent.
- **[Coalescing](appendix-a-glossary.md#coalescing).** Coalescing merges several triggers into one pending intent. It updates one pre-materialization intent's base transition and its normalized trigger rows (its recorded causes). Once payload preparation begins, later work receives a new ordered intent and cannot change the saved delivery.
- **[Stale workspace](appendix-a-glossary.md#ext-stale-workspace) with hidden edits.** A stale workspace with unsnapshotted edits, or an `Unknown` probe result, enters [`RecoveryRequired`](05-cascade.md#recovery-steps).
  - Recovery [hard-pauses](appendix-a-glossary.md#hard-pause) the agent and enumerates [divergent](https://docs.jj-vcs.dev/latest/glossary/) successors outside the workspace (see [`WorkspaceRecovery`](appendix-a-glossary.md#workspacerecovery)).
  - Set up two successors that both preserve the edits. With no terminal, diagnose in [JSON](appendix-a-glossary.md#ext-json), then apply one full commit id under a `repair:choose-recovery-successor` rule. [D-0011](https://github.com/skeswa/kiki/blob/main/journal/decisions/0011-select-a-verified-recovery-successor.md) records this repair.
    - Check the chosen tree, the retained [bundle](appendix-a-glossary.md#recovery-bundle), and the audit record.
    - A missing target returns 2, a missing approval returns 3, and a stale or non-preserving target returns 4. Each leaves recovery paused.
    - Crash after selection, and crash after the jj write. Verify that one repair completes.
  - It never resumes on a clean successor that hides those edits.
  - The [`JjBackend`](13-architecture/crates.md#fakes) fake and real jj both return success from a dirty `jj workspace update-stale` while the edited file is gone from disk and present only in the other divergent successor.
  - The test fails any implementation that treats that [exit status](appendix-a-glossary.md#ext-exit-code) as preservation.
- **Textual conflicts.** A reconciliation whose result contains [jj conflicts](https://docs.jj-vcs.dev/latest/conflicts/) sets [`result_has_conflicts`](05-cascade.md#textual-conflicts-in-a-result) on the [intent](appendix-a-glossary.md#sync-intent) and adds no state.
  - The payload lists the conflicted commits and paths and says they must be resolved.
  - The cascade status kiki works out is `conflicted` before and after acknowledgement.
  - The status leaves `conflicted` only when a later operation's view shows the thread's chain free of conflicts.
  - A textual conflict alone does not hard-pause the agent.
- **Replacement [incarnation](appendix-a-glossary.md#incarnation) precondition.** A replacement's [launch gate](appendix-a-glossary.md#launch-gate) is not activated while a tool child of the retired [harness](appendix-a-glossary.md#harness) survives in the `agent` [launcher](appendix-a-glossary.md#pane-launcher)'s descendant, [session](appendix-a-glossary.md#ext-session), or [process-group](appendix-a-glossary.md#ext-process-group) set.
  - The survivor raises [`OrphanedProcess`](appendix-a-glossary.md#orphanedprocess) with harness-remnant evidence. It blocks replacement, materialization, and deletion: the gate is not activated, nothing is written into the workspace, and nothing is deleted.
  - A hard-pause terminates the harness's whole [process tree](appendix-a-glossary.md#ext-child-process) by recorded identity and leaves the launcher alive.
  - Cascade restarts need no [human approval](appendix-a-glossary.md#human-approval).
- **[`restart-agent`](appendix-a-glossary.md#restart-agent).** A harness that crashed under a live launcher is restarted by this [`kk repair`](09-commands.md#kk-repair) plan.
  - The restart runs on the same launcher through a fresh gate.
  - It uses [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) when an intent is pending.
  - It needs no approval in thread context.
  - When the launcher itself is gone the intent waits behind [`TerminalMissing`](appendix-a-glossary.md#terminalmissing) repair.
- **Third [safe boundary](05-cascade.md#what-counts-as-a-safe-boundary).** Reconciliation may also run when the thread has no live incarnation and the remnant check has passed. (That check proves no [harness remnant](appendix-a-glossary.md#harness-remnant), a process the old harness left behind, is alive.)
  - A thread whose harness has exited, with an empty launcher process tree, is reconciled without waiting for a [hook](appendix-a-glossary.md#ext-hook).
  - With a surviving tool child the remnant check fails. Nothing is materialized and `OrphanedProcess` is raised.
  - The payload still waits on the intent and reaches the next incarnation through `RestartStartup`.
- **`RestartStartup` mechanism.** It delivers the payload as the first input of a replacement harness. Each harness has its own proof of all three facts.
  - The [launch specification](appendix-a-glossary.md#launch-specification) carries the startup delivery id in the launcher environment.
  - The session-start hook reports that id with [`ReportHarnessReady`](13-architecture/grpc.md#harness-startup). A missing or different id fails the handshake.
  - The first pre-tool hook call of a [model turn](appendix-a-glossary.md#model-turn) in that incarnation is the acknowledgement. No separate acknowledgement call exists.
  - A harness whose proof fails runs managed sessions without cascade delivery. A thread on that harness cannot follow another thread, and a request to make it follow is refused with that reason.
- **[Lock](appendix-a-glossary.md#ext-lock) order.** A lock lets only one task at a time do something. The [lifecycle lock](appendix-a-glossary.md#lifecycle-lock) is the thread's [reconciliation lock](appendix-a-glossary.md#reconciliation-lock), held for the length of a lifecycle operation. The [repo jj lock](appendix-a-glossary.md#repo-jj-lock) is per repo.
  - Locks are taken in one order only: parent thread lock, then child thread lock, then the repo jj lock.
  - The repo jj lock is held around every unpinned working-copy command and every operation-head integration. It is held from the [frontier](appendix-a-glossary.md#operation-frontier) sample (a reading of the current heads) that the step depends on until the next sample.
  - It is the innermost lock (taken last). It is short, and it is never held across a wait: not across a hook wait, an approval, a frozen step, or a runtime call.
  - A parent close that reconciles two children, run beside a child's own cascade boundary, never deadlocks (each waiting forever for the other).
  - A [fake](appendix-a-glossary.md#fake) that records lock acquisitions fails any path that takes them in another order.
- **Unknown batch after a freeze.** A [tool batch](appendix-a-glossary.md#tool-batch) was in flight at the start of a close, destroy, or repair freeze, and the operation takes [verified resume](appendix-a-glossary.md#verified-resume). The incarnation's batch state is then unknown.
  - Kiki hard-restarts it to a clean boundary with files untouched.
  - It changes nothing in the middle of a batch.
- **[Follows edges](appendix-a-glossary.md#follows-edge) pin a view.** A follows edge is the saved link from a child thread to its parent. Creating one and detaching one both pin (name) an exact operation view.
  - Both refresh the affected live heads, and wait for the result, before choosing or discarding an anchor (a recorded commit).
  - A watcher that runs separately and lags behind cannot make either command lose a parent or child advance.

### Reading and changing jj at an exact operation

[jj](appendix-a-glossary.md#ext-jj) records every change to a repository as an [operation](https://docs.jj-vcs.dev/latest/operation-log/). Operations can form a branching graph, a [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph), and its newest ends are called heads. The set of current heads is the [operation frontier](appendix-a-glossary.md#operation-frontier). A [pinned read](appendix-a-glossary.md#pinned-read) names one exact operation and does not look at the [working copy](appendix-a-glossary.md#ext-working-copy).

- **Watcher restart over a branching graph.** The [watcher](appendix-a-glossary.md#op-log-watcher) may restart on a [jj operation](appendix-a-glossary.md#ext-operation) graph that is multi-parent or divergent (split into branches). It then visits all reachable, unprocessed [ancestors](appendix-a-glossary.md#ext-ancestor) from the saved frontier, in [topological order](https://en.wikipedia.org/wiki/Topological_sorting) (parents first). Tests must fail any implementation that stores one parent, or that advances one linear [cursor](appendix-a-glossary.md#ext-cursor) (a single place marker) through the operation DAG.
- **Pinned reads.** Every observation kiki makes of a managed repository names a full operation id and ignores the working copy.
  - The test runs against real jj, with a dirty working copy and with two and three operation heads.
  - These create no operation, snapshot nothing, and leave the head set byte-identical (no byte changes):
    - a complete watcher pass
    - a [projection](appendix-a-glossary.md#projection) audit
    - [`kk ls`](09-commands.md#kk-ls)
    - the [`kk status`](09-commands.md#kk-status) header
    - `kk status --no-jj`
  - The human passthroughs (jj output that a person asked `kk` to show) are the exception. The [`kk`](appendix-a-glossary.md#kk) [CLI](appendix-a-glossary.md#ext-cli), never [`kkd`](appendix-a-glossary.md#kkd), runs the body of `kk status` and the [overlay](appendix-a-glossary.md#overlay-tui)'s `d` diff for the contextual [thread](appendix-a-glossary.md#thread) in the caller's contextual [workspace](appendix-a-glossary.md#workspace). They may snapshot like any direct jj use.
  - The [`JjBackend`](13-architecture/crates.md#fakes) fake fails any read issued without an exact operation id, and any read issued with `--at-op=@`.
- **Frontier sampler.** The [`OpFrontierSampler`](appendix-a-glossary.md#frontier-sampler) returns every head when there are one, two, or three heads. It does so from the main workspace and from an added workspace whose `.jj/repo` is a pointer file.
  - A watch on the parent of the head store is shown to miss head changes.
  - A sample taken while jj replaces one head with another must be an antichain: no head in it is an ancestor of another.
    - If it is not, the sampler retries within [`[timeouts] frontier_retry`](11-configuration.md#timeout-keys) (default `2s`).
    - If the bound expires it returns `Unavailable`. It never returns a set that holds both a head and its ancestor.
  - An unrecognized store marker or jj version yields `Unavailable`. Then the watcher reports itself degraded (not fully working), [`RefreshToFrontier`](appendix-a-glossary.md#refreshtofrontier) [fails closed](appendix-a-glossary.md#fail-closed), and no `jj op log` fallback runs.
- **Unmerged frontier.** The [unmerged frontier](appendix-a-glossary.md#unmerged-frontier) case is when two heads disagree about a thread's [`@`](appendix-a-glossary.md#ext-working-copy-commit) or [bookmark](appendix-a-glossary.md#bookmark). While they disagree:
  - The row [caches](appendix-a-glossary.md#ext-cache) keep the last agreed value.
  - Status prints "frontier unmerged" instead of a [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship).
  - No [projection issue](appendix-a-glossary.md#projection-issue) is raised from one head's view.
  - A lifecycle command that needs one view [integrates deliberately](appendix-a-glossary.md#deliberate-integration): kiki itself asks jj to merge the heads. It records the resulting operation in [`op_attribution`](13-architecture/schema.md#metadata-and-cascade) with kind `Integration`, and still classifies it as a multi-parent operation.
  - When an external command merges the heads first, the merge operation is classified the same way.
- **Pinned mutation.** A [pinned mutation](02-invariants.md#everything-else-is-pinned) is a change run against one exact operation. Bookmark moves, [rebases](appendix-a-glossary.md#ext-rebase), abandons, pushes, and `jj workspace forget` run at the exact head their plan validated with the working copy ignored.
  - `jj workspace add` runs at that exact head without `--ignore-working-copy`. It writes the workspace and its initial working-copy commit as two operations. Run while the main workspace is dirty, it snapshots nothing there.
  - An external operation that the test injects between validation and mutation yields two heads and never a silent merge. The next sample observes both, and the [saga](appendix-a-glossary.md#saga) re-validates instead of assuming its view.
  - A placement that lands beside a concurrent operation applies only to views that descend from it. For an existing managed bookmark, the journal places it again at the first integration. The test also [races](appendix-a-glossary.md#ext-race-condition) the first create with a native claim (a direct jj command that takes the name). It verifies that the creation journal refuses to re-place or delete that name.
  - The only unpinned commands are the closed list in [Invariants](02-invariants.md#operation-history-is-a-dag): the working-copy commands, deliberate integration, and the human passthroughs.
  - Each working-copy command `kkd` runs is taken under the [repo jj lock](appendix-a-glossary.md#repo-jj-lock) only after a single-head sample, is attributed, and is followed by a new sample. The [lock](appendix-a-glossary.md#ext-lock) is held from that sample to the re-sample.
- **[Attribution](13-architecture/op-log-watcher.md#op-attribution).** Attribution means knowing which operations kiki ran itself. Kiki sets no operation description.
  - Each kiki-run command carries a per-invocation operation user and host.
  - Every operation id it wrote is recorded, including both operations of one `jj workspace add`.
  - An external operation is never attributed, whatever its description says.
- **Operation history rewritten.** History was rewritten when any recorded operation that was an ancestor of the last recorded frontier is no longer reachable from the current frontier. jj's constant root operation is never counted.
  - `jj op abandon` of an operation in the middle of the log is detected. On jj 0.46.0 that command keeps the older operation ids and changes the newer ones, so some recorded ancestors become unreachable while others stay.
  - `jj op abandon` of the oldest operations is detected the same way.
  - `jj util gc` alone is not a cause. It only removes operations that are already unreachable, and it raises nothing.
  - A normal new operation, a second head, and a merge of two heads are not rewrites.
  - Kiki [re-anchors](appendix-a-glossary.md#re-anchoring) silently when every thread's bookmark and every workspace `@` equal their cached values.
  - When any differs, kiki does these things:
    - It raises exactly one repo-level [`OperationHistoryRewritten`](appendix-a-glossary.md#operationhistoryrewritten) issue listing those threads.
    - It raises no per-thread bookmark issue for the gap before approval.
    - It blocks checkpoint, publish, close, detach, and explicit rebase for the listed threads until the [repair plan](appendix-a-glossary.md#repair-plan) re-anchors.
- **[`reanchor-history`](appendix-a-glossary.md#reanchor-history) is per thread.** The plan lists every affected thread with its observed bookmark state.
  - [`kk repair --repo`](09-commands.md#kk-repair) diagnoses repo-level issues for the caller's repo. `kk repair --repo --apply <plan-id>` applies one. It needs a one-shot approval with repo scope.
  - On approval, each listed thread is handled by itself:
    - Suppose its bookmark is present, not [conflicted](appendix-a-glossary.md#ext-conflict), and on the [live head](appendix-a-glossary.md#live-head) or the [owned chain](appendix-a-glossary.md#owned-chain). Then kiki records a fresh placement with [`reason = Reanchor`](13-architecture/schema.md#constraints-and-transactional-invariants) at the observed commit, against the current operation.
    - For every other listed thread kiki raises the matching per-thread issue at the new anchor: [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing), [`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted), or [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved). The ordinary plans then fix it.
  - A `Reanchor` placement gets no exception from any rule. A [fixture](appendix-a-glossary.md#fixture) with one thread's bookmark off the owned chain gets `BookmarkMoved`, never a placement.
  - `kk repair --all` covers every thread in the caller's repo and never crosses repos.
- **Boundary snapshot.** A [boundary snapshot](appendix-a-glossary.md#boundary-snapshot) is a snapshot of the working copy that kiki itself runs at a safe moment.
  - A snapshot requires a proven [safe boundary](appendix-a-glossary.md#safe-boundary), including a passed remnant scan when there is no live [incarnation](appendix-a-glossary.md#incarnation).
  - It is taken under the thread lock and, inside it, the repo jj lock, after a single-head sample. It is attributed and followed by a new sample.
  - Close, detach, and publish [preflight](appendix-a-glossary.md#preflight) only observe. Repeat the refusal case with a dirty child and with a frontier that needs integration.
  - A [`ParentAdvance`](appendix-a-glossary.md#parentadvance) whose [probe](05-cascade.md#workspace-probe) (check of the workspace files) returns `FreshDirty` takes a boundary snapshot. It proceeds only when the second probe returns `FreshClean`.
  - `StaleDirty` and `Unknown` never take one and go to recovery.
  - The probe itself never snapshots.

### Checkpoints and bookmark tracking

A [thread](appendix-a-glossary.md#thread)'s [bookmark](appendix-a-glossary.md#bookmark) is a named pointer that marks its last checkpoint. A [checkpoint placement](appendix-a-glossary.md#checkpoint-placement) is kiki putting the bookmark on an exact [commit](appendix-a-glossary.md#ext-commit). When [jj](appendix-a-glossary.md#ext-jj) rewrites that commit, jj moves the bookmark to the new version, called a [native successor](appendix-a-glossary.md#native-successor). Kiki follows those moves in `bookmark_expected_commit_id`, the [expected bookmark target](appendix-a-glossary.md#expected-bookmark-target). The tests below say which moves kiki follows and which it reports as an issue.

- **Checkpoint succession, same change.** A succession row records one bookmark move that kiki accepted. After [`kk new`](09-commands.md#kk-new), the first edit and snapshot rewrites the checkpointed commit and jj moves the bookmark.
  - Kiki appends a [`SameChange`](13-architecture/op-log-watcher.md#the-classifier) row to [`thread_checkpoint_successions`](13-architecture/schema.md#threads-checkpoints-and-lifecycle).
  - It advances `bookmark_expected_commit_id`.
  - It leaves `checkpoint_commit_id` and `thread_checkpoints` unchanged.
  - It raises no issue.
  - The same holds for `jj describe`, a [rebase](appendix-a-glossary.md#ext-rebase), a [squash](appendix-a-glossary.md#ext-squash) into the bookmarked commit, and an [ancestor](appendix-a-glossary.md#ext-ancestor) rewrite made from another [workspace](appendix-a-glossary.md#workspace).
  - A chain of moves across several unprocessed operations is proved one operation at a time.
- **Checkpoint succession, other change.** `jj split` of the bookmarked commit, and a squash of the bookmarked commit into its parent, move the bookmark to a commit with a different [change id](appendix-a-glossary.md#ext-change).
  - For an [`Active`](appendix-a-glossary.md#thread-lifecycle-states) thread the move is accepted as `PredecessorOtherChange` only when both hold:
    - the operation's predecessor record (jj's note of which commit the new one came from) names the old target, and
    - the new target is the exact [live head](appendix-a-glossary.md#live-head) or on the validated [owned chain](appendix-a-glossary.md#owned-chain).
  - Off the owned chain it is [`BookmarkMoved`](appendix-a-glossary.md#bookmarkmoved).
  - The base is not on the owned chain. The chain starts just after the base. So each of these is `BookmarkMoved`, even with a predecessor record:
    - a successor that lands on the base (for example the first owned commit squashed into the base)
    - a successor that lands on a parent thread's commit
    - a successor that lands on [trunk](appendix-a-glossary.md#ext-trunk)
  - For a `Closed` thread every different-change successor is `BookmarkMoved`.
  - Squash variants: a person may squash the bookmarked commit into its child, or into an earlier commit on the chain. Either one moves the bookmark to the old target's parent, while another commit records the predecessor.
    - For an `Active` thread that is accepted when two things hold. The new target is on the validated path. And a commit on that path, or the live head, records the old target as a predecessor.
    - The row names that evidence commit.
    - Evidence may come from the classified operation. It may also come from an ancestor of it that is not an ancestor of the operation that established the expected target.
- **Closed-thread succession.** An ancestor rewrite from another workspace rewrites a closed thread's checkpointed commit.
  - Kiki accepts the `SameChange` successor and advances the archived `thread_head_commit_id` in the same [transaction](appendix-a-glossary.md#ext-transaction).
  - So `bookmark_expected_commit_id == thread_head_commit_id` still holds and the thread stays `Closed`.
- **Successor evidence is required.** Each of these is `BookmarkMoved`:
  - a move to a commit with the same tree or description but no operation predecessor record
  - a move while the old target is still visible
  - an operation whose predecessor record is absent
  - `jj bookmark move`
  - a sideways move
  - a backward move that is not an undo under the undo rule
- **[`BookmarkConflicted`](appendix-a-glossary.md#bookmarkconflicted).** Two situations produce divergent successors and a [conflicted](appendix-a-glossary.md#ext-conflict) bookmark:
  - two operations that each rewrite the checkpointed commit and then merge
  - a dirty `jj workspace update-stale` on a workspace whose [`@`](appendix-a-glossary.md#ext-working-copy-commit) carries the bookmark
  - Both are `BookmarkConflicted`, never a chosen successor.
  - The conflict flag is tested before the unchanged-target rule. A bookmark that jj marks conflicted while its only target is still the expected target is `BookmarkConflicted`, not unchanged. That happens:
    - after one divergent side is abandoned, or
    - after a fetch that deleted the tracked remote bookmark while the local one had moved.
- **External bookmark rename.** One operation that removes the thread's bookmark name and adds exactly one new local name is a normalization (a change kiki accepts by itself). The new name must be on the expected target, or on a successor of it that the succession rule accepts in the same operation. The operation must also change no remote or `@git` bookmark, and must not be an import or fetch.
  - Kiki adopts the new name on the thread row.
  - It appends a `thread_bookmark_renames` row and appends no placement row.
  - It raises no issue and keeps the thread's lifecycle.
  - Each weaker case is [`BookmarkMissing`](appendix-a-glossary.md#bookmarkmissing):
    - two new names in that operation
    - a new name on a different target
    - a name another thread already holds
    - a delete followed by a create in a later operation
    - the old name still present in the view
    - a fetch or [colocated](appendix-a-glossary.md#ext-colocated-repository) [Git](appendix-a-glossary.md#ext-git) import that removes one name and adds another on the same commit
    - a rename of a published thread, whose tracked remote bookmark keeps the old name
- **Abandoned checkpoint.** [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) means the bookmark is absent, the expected target is [hidden](https://docs.jj-vcs.dev/latest/glossary/) (no longer visible in jj) at the observed operation, and no visible successor is accepted by the succession rule.
  - A bookmark that is still present, on a commit kiki does not accept, is `BookmarkMoved` even when the expected target is hidden. Its exit (the plan that clears it) is `choose-bookmark-target`.
  - `jj abandon` of the checkpointed commit deletes the bookmark and is reported as `CheckpointAbandoned`.
  - A fetch after a merged [pull request](https://docs.github.com/en/pull-requests)'s branch was deleted abandons the unreachable checkpointed commit and deletes the bookmark. That is the same issue, for an active thread and for a closed one.
  - Its plans are [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint) and [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target). `restore-bookmark` is not offered, because the expected target is hidden.
  - A **closed** thread with `CheckpointAbandoned` is common after a squash-merged pull request and a fetch.
    - The thread stays `Closed`. It does not move to [`ProjectionDiverged`](appendix-a-glossary.md#projection-divergence).
    - It is reported on [`kk ls --all`](09-commands.md#kk-ls) and [`kk repair`](09-commands.md#kk-repair).
    - It is not a loud [attention event](appendix-a-glossary.md#attention-event).
    - It blocks only [`kk reopen`](09-commands.md#kk-reopen). Every other command behaves as before.
    - It has three exits: `unhide-checkpoint` followed by reopen; `choose-bookmark-target` onto a visible commit of the thread's archived owned chain, followed by reopen; or destroy when that ships.
  - When the abandoned commit is also a live head or an owned revision, follows classification records [`TopologyDiverged`](appendix-a-glossary.md#topologydiverged) separately. Neither result hides the other.
- **Unresolved bookmark issue.** An unresolved bookmark issue pauses successor tracking. Later bookmark observations are recorded on that issue and no succession row is appended.
  - Head tracking and follows classification continue.
  - The issue resolves automatically, with no plan, when a later operation shows the bookmark unconflicted on the expected target.
  - While tracking is paused under an open bookmark issue, the expected target later becomes hidden. Then:
    - the open issue stays as it is;
    - no second issue is added;
    - `restore-bookmark` is withdrawn; and
    - `choose-bookmark-target` is the exit.
- **Undo rule.** After a tracked `jj describe` rewrite, `jj undo` returns the bookmark to the earlier commit while the later one becomes hidden.
  - Kiki appends a `Reverted` succession row, sets the expected target back, and raises no issue.
  - `jj redo` is handled the same way, and so is `jj commit` followed by `jj undo`.
  - A backward move to a commit that no earlier row recorded as this thread's expected target, or while a later recorded successor is still visible, is `BookmarkMoved`.
- **Undo evidence (proof test on the pinned jj).** The expected target pops back (returns to an earlier value) when both tests below hold, whoever made the move.
  - Test (a): the bookmark at the observed operation is exactly a commit that an earlier placement or succession row recorded as this thread's expected target.
  - Test (b): no successor recorded after that row is still visible at the observed operation.
  - After a tracked rewrite, each of `jj undo`, `jj op revert`, and `jj op restore` to the earlier operation hides the later successor. The expected target pops back and no issue is raised.
  - After the same tracked rewrite, `jj bookmark set --allow-backwards` to the earlier commit (made visible again by hand) leaves the later successor visible. That is `BookmarkMoved`.
  - The same hand-made move, made after the later successor is already hidden, passes both tests. The expected target pops back and no issue is raised.
  - An undo of a placement with no later succession row has no successor to hide, so test (b) holds and the expected target pops back.
  - The proof must show on the pinned jj version that a real undo or restore always hides the later successors. If it does not, the rule is reopened as a decision.
- **Undo across a placement.** The undo rule covers the thread's whole placement and succession history, not only the current placement.
  - The [fixture](appendix-a-glossary.md#fixture) does these things:
    1. a placement on commit X
    2. a tracked rewrite to X′
    3. a kiki checkpoint that places the bookmark on a later commit Y
    4. a human `jj undo` of kiki's own placement operation
  - The bookmark returns to X′, which an earlier row recorded as this thread's expected target.
  - Kiki pops the expected target back to X′ and marks the reverted rows `Reverted`. It raises no issue.
  - A second `jj undo` that reverts the rewrite pops the expected target back to X the same way.
  - An undo that lands the bookmark on a commit no earlier row recorded as this thread's expected target is still `BookmarkMoved`.
- **Bookmark [repair plans](appendix-a-glossary.md#repair-plan).** There are four per-thread plans and one repo-level plan. [Commands](09-commands.md) owns the table, and the tests follow it.
  - [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark):
    - It is offered for `BookmarkMissing`, `BookmarkMoved`, and `BookmarkConflicted`, and only while the expected target is visible.
    - It puts the bookmark back on the expected target and records [`reason = RepairRestore`](13-architecture/schema.md#constraints-and-transactional-invariants). It needs no approval in the thread's own context, and a one-shot approval when applied to a different thread.
  - [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark):
    - It is offered for `BookmarkMoved` when the single observed target is the live head or on the owned chain.
    - It makes the observed target the expected target, needs a one-shot approval, and records `RepairAdopt`.
    - It is not offered when the observed target is off the owned chain, or on the base.
  - [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target):
    - It is offered for any bookmark issue: `BookmarkMissing`, `BookmarkMoved`, `BookmarkConflicted`, and `CheckpointAbandoned`.
    - It is also offered for a thread with no open issue whose relationship is `ahead` or `diverged`.
    - Its target is the live head or an on-chain commit the caller names with [`--target <commit>`](09-commands.md#bookmark-plans). It needs a one-shot approval and records `RepairChoose`.
    - It is the exit whenever the expected target is hidden.
  - [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint):
    - It is offered for `CheckpointAbandoned`, and only when unhiding would not create a divergent change (one change with several visible commits).
    - It makes the expected target visible again, needs a one-shot approval, and records `RepairUnhide`.
    - `RepairUnhide` is the one placement reason allowed while the expected target is hidden.
  - [`reanchor-history`](appendix-a-glossary.md#reanchor-history) is the repo-level plan. See **Operation history rewritten** above.
  - No plan places the bookmark on a commit that is off the owned chain. A fixture that asks for one is refused. The human first fixes the shape with jj, for example with a rebase that puts the commit on the chain, and then adopts or chooses.
- **Restore never targets a hidden commit.** For `BookmarkMissing`, `BookmarkMoved`, and `BookmarkConflicted`, no restore plan is offered while the expected target is hidden. A test that forces one shows the divergent change it would create and fails.
- **Checkpoint target rule.** Every checkpoint places the bookmark on its [checkpoint target](appendix-a-glossary.md#checkpoint-target).
  - The target is the live head.
  - When the head is empty and undescribed, kiki walks back along the owned chain to the nearest commit that is not both empty and undescribed. A fixture with two stacked empty, undescribed commits walks past both.
  - If the walk reaches the expected target first, the bookmark stays where it is.
  - If the walk leaves the owned chain without finding either, the checkpoint refuses with "nothing to checkpoint" and mutates nothing.
  - Creation is the one exception. It places the bookmark on the new thread's first, empty commit.
  - A checkpoint whose target is neither equal to nor a descendant of the expected target refuses without mutating.
- **Who may move the bookmark where.** The tests pin one rule.
  - A checkpoint (creation, publish, close, or detach) only moves the bookmark forward along the owned chain. It never moves it backward or sideways, and it never passes [`--allow-backwards`](09-commands.md#who-may-move-the-bookmark-where).
  - `adopt-bookmark` and `choose-bookmark-target` may place the bookmark on the live head or on any commit on the validated owned chain. That includes a commit behind the expected target. These plans may pass `--allow-backwards`.
  - `restore-bookmark` puts the bookmark back on the expected target. jj may see that as a backward move, so it may pass `--allow-backwards`. It still needs no approval in the thread's own context; applied to a different thread, it needs a one-shot approval.
  - `unhide-checkpoint` may also pass the flag.
  - The [`JjBackend`](13-architecture/crates.md#fakes) fake fails any bookmark command that carries `--allow-backwards` outside those four repair plans.
  - Kiki never places the bookmark on a commit that is off the owned chain. v1 has no plan for that.
- **Checkpoint relationship.** The [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship) says where the live head sits compared with the expected target:
  - `current` when the expected target equals the head, or equals what the checkpoint target rule picks. That covers a head that is an empty, undescribed working-copy commit on top of the expected target (right after `jj commit` and right after `kk reopen`).
  - `behind` for any other descendant head
  - `ahead` after `jj edit` of an earlier commit
  - `diverged` otherwise, for example after `jj rebase -r` moves the bookmarked commit somewhere else
  - Publish, close, and detach stay blocked for `ahead` and `diverged` until `choose-bookmark-target` is applied. No bookmark issue is raised for those two relationships.
  - An unregistered descendant of the chain (one that no registered child thread accounts for) changes neither the relationship nor successor tracking. It blocks only explicit rebase plans.
- **Classification runs on kiki's own operations.** An explicit [`ParentAdvance`](appendix-a-glossary.md#parentadvance) rebase that carries a child's and a grandchild's bookmarks appends a succession row for each affected thread. Kiki opens no second [cascade intent](appendix-a-glossary.md#sync-intent) for the attributed operation.
- **Journaled checkpoint.** A journaled lifecycle checkpoint appends exactly one `thread_checkpoints` row and resets the expected target to the placed commit. A checkpoint placed on a workspace with unsnapshotted edits is followed by a `SameChange` succession at the next snapshot, not by an issue.

### Rendering

- [`LogRenderer`](appendix-a-glossary.md#logrenderer-statusrenderer) and `StatusRenderer` produce output that stays readable without color when [`NO_COLOR=1`](https://no-color.org/) is set. Every state in the [cascade](appendix-a-glossary.md#cascade-reconciliation), [agent](appendix-a-glossary.md#ext-agent), and lifecycle vocabularies (sets of state names) has a distinct [glyph](appendix-a-glossary.md#ext-glyph) (symbol) or label that does not depend on color.

## Cascade crash tests

A [cascade](appendix-a-glossary.md#cascade-reconciliation) is how kiki carries a parent [thread](appendix-a-glossary.md#thread)'s changes into the threads that follow it. These tests crash a program in the middle of a cascade and check what is left. They are [fast end-to-end tests](#what-a-fast-end-to-end-test-runs): the program is really killed, then started again.

Some terms used in this section:

- An intent ([`sync_intent`](appendix-a-glossary.md#sync-intent)) is the [durable](appendix-a-glossary.md#ext-durable) record of one cascade reconciliation.
- A [tool batch](appendix-a-glossary.md#tool-batch) is the group of [tool calls](appendix-a-glossary.md#ext-tool-call) the [agent](appendix-a-glossary.md#ext-agent) sends together.
- `PreToolUse` and `PostToolBatch` are kiki's [hook entry points](appendix-a-glossary.md#pretooluse-posttoolbatch-hooks). They run before each tool call and after a batch finishes.
- An [incarnation](appendix-a-glossary.md#incarnation) is one launch of the [harness](appendix-a-glossary.md#harness) process.
- [`kkd`](appendix-a-glossary.md#kkd) is kiki's background [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>).

The cascade tests must cover each case below.

### Hook crashes and delivery

- a [hook](appendix-a-glossary.md#ext-hook) crash before it writes [stdout](appendix-a-glossary.md#ext-standard-streams)
- a hook crash before stdout, followed by a newly queued [cascade](appendix-a-glossary.md#cascade-reconciliation)
- a crash between stdout and [`MarkDelivered`](05-cascade.md#marking-delivery)
- a crash after `MarkDelivered`
- an [agent](appendix-a-glossary.md#ext-agent) crash after delivery but before acknowledgement
- a resume with a delivered-but-unacknowledged intent
- multiple cascades before the first hook, [coalescing](appendix-a-glossary.md#coalescing) into one delivery
- lookup of the intent to deliver, and a byte-identical retry (the same bytes again), for both the `Materialized` and `Delivered` [states](05-cascade.md#what-the-row-holds)
- [daemon](appendix-a-glossary.md#ext-daemon) crash and recovery at every [`sync_intent`](appendix-a-glossary.md#sync-intent) state, including [`RecoveryRequired`](05-cascade.md#recovery-steps)

### Batch admission

- Two or more concurrent [`PreToolUse`](appendix-a-glossary.md#pretooluse) calls [race](https://en.wikipedia.org/wiki/Race_condition) to reconcile the same intent.
  - Exactly one [materialization](appendix-a-glossary.md#materialization) occurs.
  - Every call in the triggering batch is blocked.
- Every order, so that each logical tool takes a turn as the first [hook](appendix-a-glossary.md#ext-hook) to arrive for a batch with pending work.
  - Whichever arrives first fixes `Block`.
  - No arrival order lets a sibling tool execute.
- A batch whose first admission is [`PassThrough`](appendix-a-glossary.md#batch-admission).
  - An [intent](appendix-a-glossary.md#sync-intent) detected before a later sibling hook is deferred to the next batch.
  - It does not block part of a batch that was already admitted.
- A [daemon](appendix-a-glossary.md#ext-daemon) restart after a `PassThrough` admission loses the [cache](appendix-a-glossary.md#ext-cache). [`kkd`](appendix-a-glossary.md#kkd) owns that cache, in memory, keyed by [incarnation](appendix-a-glossary.md#incarnation) and batch. [`kk-hook`](appendix-a-glossary.md#kk-hook) is a [stateless](appendix-a-glossary.md#ext-stateless) one-call client and holds none.
  - The first pre-tool call from an incarnation that was already running before this `kkd` start is an unknown in-flight batch.
  - The one exception is a hook payload that proves the call is the first call of a new [model turn](appendix-a-glossary.md#model-turn). That call is admitted normally.
  - For an unknown in-flight batch (one already running, with its decision lost), `kkd`, not the hook, blocks the call, [hard-pauses](appendix-a-glossary.md#hard-pause) the incarnation, and starts the replacement. Files are left untouched.
  - An incarnation started after this `kkd` start is never treated as unknown for this reason.
  - An active [durable](appendix-a-glossary.md#ext-durable) `Block` stays [fail-closed](appendix-a-glossary.md#fail-closed).
- **[Barrier marker](appendix-a-glossary.md#barrier-marker).**
  - `kkd` writes the marker durably before it binds `Block` and before any [workspace](appendix-a-glossary.md#workspace) file changes. Crash injection between each pair of steps never leaves changed files without a marker.
  - Stop `kkd` while a `Block` is bound. Hooks on both a marked [thread](appendix-a-glossary.md#thread) and an unmarked thread deny admission.
  - `kkd` removes the marker when the barrier lifts. After a crash, recovery removes it only after the reconciliation is resolved, never before.
  - `kk-hook` never writes or removes the marker.
- **Hook process dies before answering.** For each pinned [harness](appendix-a-glossary.md#harness) version, kill `kk-hook` before it prints an answer. The harness must not run the tool as if the hook had allowed it. A harness version that fails this proof is unsupported for [cascade](appendix-a-glossary.md#cascade-reconciliation) delivery.
  - Two `kk-hook` runs for sibling calls share no state except through `kkd`. Killing one changes nothing for the other.
- A concurrent sibling `PreToolUse` arrives after payload emission but before [`MarkDelivered`](05-cascade.md#marking-delivery).
  - It receives the byte-identical payload.
  - It cannot acknowledge the intent.

### Batch completion and acknowledgement

- Matching, duplicate, stale, missing, and reordered [`PostToolBatch`](appendix-a-glossary.md#posttoolbatch-hooks) events.
  - Only the matching event marks batch completion.
  - None of them acknowledges delivery.
- A new batch in the same [model turn](appendix-a-glossary.md#model-turn) after `PostToolBatch`. That batch cannot acknowledge merely because its batch id differs.
- The first [`PreToolUse`](appendix-a-glossary.md#pretooluse) from a provably later model turn.
  - Require an exact [harness receipt](appendix-a-glossary.md#delivery-receipt) (proof of what the model received) from the same conversation before acknowledging.
    - Crash after saving [`Materialized`](05-cascade.md#what-the-row-holds), and return generic denials to every sibling call. Batch completion and a later turn must leave the [intent](appendix-a-glossary.md#sync-intent) unacknowledged.
    - Repeat with a valid receipt from a different conversation.
  - That call then evaluates the next ordered intent before deciding whether its tool may run.
  - If [`MarkDelivered`](05-cascade.md#marking-delivery) was lost, the same exact proof [atomically](appendix-a-glossary.md#ext-atomic) repairs delivery and advances `Materialized -> Acknowledged`.
- [Hook](appendix-a-glossary.md#ext-hook), [daemon](appendix-a-glossary.md#ext-daemon), and [agent](appendix-a-glossary.md#ext-agent) crashes before and after [durable](appendix-a-glossary.md#ext-durable) barrier creation, and before and after [`batch_completed_at`](05-cascade.md#what-batch-completion-does). Ambiguous completion always hard-restarts with the saved payload.

### Hard restart

- The [hard-restart fallback](05-cascade.md#hard-restart-fallback) when an [adapter](appendix-a-glossary.md#ext-adapter) cannot expose an unambiguous batch-completion boundary.
  - The replacement row and the byte-stable startup payload are [durable](appendix-a-glossary.md#ext-durable) before the [harness](appendix-a-glossary.md#harness) starts.
  - The payload is the replacement's first startup message.
  - The [session-start hook](appendix-a-glossary.md#ext-hook) reports the startup delivery id with [`ReportHarnessReady`](13-architecture/grpc.md#harness-startup).
  - Its first managed boundary, the first pre-tool hook call of a [model turn](appendix-a-glossary.md#model-turn), proves startup processing and is the acknowledgement.
  - No interrupted tool is replayed automatically.
- A [process](appendix-a-glossary.md#ext-process) restart with a reused harness session id.
  - It retires the old runtime [incarnation](appendix-a-glossary.md#incarnation) without acknowledgement.
  - It re-proves exclusive hook control.
  - It injects the saved payload before any replacement-process tool may run.
  - A crash before its first boundary redelivers to another replacement.

### Workspace probe and recovery

- [`WorkspaceProbe`](appendix-a-glossary.md#workspaceprobe) returning [`FreshClean`](05-cascade.md#workspace-probe), `FreshDirty`, `StaleClean`, `StaleDirty`, and `Unknown`, plus [fingerprint](appendix-a-glossary.md#ext-hash) drift (the files changed) immediately before mutation.
- `jj workspace update-stale` in each of these situations:
  - with clean files
  - with unsnapshotted edits (a successful exit that leaves the edits only in another divergent successor)
  - with conflicts
  - with direct [materialization](appendix-a-glossary.md#materialization) that creates no new operation
  - with direct materialization in a [colocated](https://docs.jj-vcs.dev/latest/git-compatibility/) repository that creates one
  - with a concurrently advanced [base transition](appendix-a-glossary.md#base-transition)
- Recovery checks the divergent successors that hold the edits before it chooses the visible result. When more than one answer is possible, it waits for the caller to name a verified successor.
- whether [`--no-integrate-operation` plus `jj op integrate`](05-cascade.md#inspecting-a-planned-result-and-recovery) works for a planned [`ParentAdvance`](appendix-a-glossary.md#parentadvance), including concurrent external operations.

### Worked scenarios

The cascade tests must also cover the six worked scenarios in [Cascade](05-cascade.md#worked-scenarios):

1. a clean [ancestor](appendix-a-glossary.md#ext-ancestor) rewrite
2. an ancestor rewrite after an [agent](appendix-a-glossary.md#ext-agent) edit
3. a parent adding a revision
4. direct human reconciliation
5. an agent crash after delivery
6. a parallel [tool batch](appendix-a-glossary.md#tool-batch)

Each scenario is one fast [end-to-end test](appendix-a-glossary.md#ext-end-to-end) over observable state. None makes assertions about private function boundaries.

## Module-specific obligations

Each module below has its own list of things the tests cover. The lists say what must be proven, sorted by module. They do not ask for a [unit test](appendix-a-glossary.md#ext-unit-test) of each module. [End-to-end first](#end-to-end-first) says how to prove each item.

### `MetadataLedger`

`MetadataLedger` tests cover:

- [content-hash ownership](08-metadata.md#ownership-ledger): a [hash](appendix-a-glossary.md#ext-hash) of the text shows whether kiki wrote it
- independence from [trailers](08-metadata.md#trailers)
- [bookmark](appendix-a-glossary.md#bookmark) renames by a human, which stay
- [squash](appendix-a-glossary.md#ext-squash) inheritance toward human ownership (see [squash and merge ownership](08-metadata.md#squash-and-merge-ownership))
- refresh after a human opts back in

### `AuthEnforcer` and `ApprovalBroker`

`AuthEnforcer` and `ApprovalBroker` tests cover rejection of a [thread credential](appendix-a-glossary.md#threadscoped-credential) used on a sibling thread. They cover rejection of [Admin](04-authority.md#admin) by operational methods. They also cover:

- what [`BeginApproval`](appendix-a-glossary.md#beginapproval) under explicit Admin can begin. Admin cannot act as the confirming presenter. It can begin:
  - registration
  - user-scoped server replacement
  - the presenter route for policy activation
  - the presenter route to create or rotate a [credential](appendix-a-glossary.md#ext-credential)
  - the presenter route for installation changes
- where Admin passed with [`--admin-credential-file`](09-commands.md#admin) is accepted. A first install needs no credential, and every operational method still rejects Admin. Only these accept it:
  - [`kk automation apply`](09-commands.md#kk-automation-apply)
  - [`kk automation credential create`](09-commands.md#kk-automation-credential) and `rotate`
  - a [`kk daemon install`](09-commands.md#kk-daemon-install) that changes an existing installation
- [`kk init`](09-commands.md#kk-init) begun by an automation credential uses that credential for `BeginApproval`, not Admin
- the user-scoped [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan begun by an automation credential uses that credential too; it runs only under a rule that allows `repair:replace-terminal-server`, accepts `server-wide`, and has `repos = ["*"]`
- broker enrollment
- saved challenges (approval requests) through begin, display, confirm, and cancel
- binding of the [nonce](https://en.wikipedia.org/wiki/Cryptographic_nonce) (a one-use value), channel, method, target, arguments, and rendered plan
- [atomic](appendix-a-glossary.md#ext-atomic) issuing of the [capability](https://en.wikipedia.org/wiki/Capability-based_security) (the permission) after confirmation
- atomic (all-or-nothing) claim with one [durable](appendix-a-glossary.md#ext-durable) [operation id](appendix-a-glossary.md#ext-operation)
- resuming only that plan after a crash
- final consumption (the approval is used up)
- expiry and [replay](appendix-a-glossary.md#ext-replay-attack)
- plan-digest drift: the plan's [digest](appendix-a-glossary.md#plan-digest) no longer matches
- a caller with no terminal: with no matching rule, or with a rule that requires a human, the call is refused with [exit code](appendix-a-glossary.md#ext-exit-code) 3 and changes nothing

[Automation policy](04-authority.md#automation-policy) tests cover the rules that let a [`PolicyApproval`](04-authority.md#policyapproval) stand in for the human's confirmation:

- **Match.** A rule that matches the [principal](appendix-a-glossary.md#ext-principal), repo, operation, and labels gives `Allowed`. `BeginApproval` returns a `PolicyApproval` in the same reply, the retried method runs, and [`kk`](appendix-a-glossary.md#kk) prints the plan and "approved by rule `<name>`" with no prompt.
- **No match.** With no matching rule the [decision](appendix-a-glossary.md#policy-decision) is `NoMatch`. At a foreground terminal the presenter flow runs for a [thread](appendix-a-glossary.md#thread) or registration caller. An automation requester gets code 3 even at a terminal. With no terminal the call exits with code 3, and the message names the operation, the plan's risk labels, and the reason.
- **[`require-human`](appendix-a-glossary.md#require-human) beats `allow`.** When both kinds of rule match, the decision is `RequireHuman`, whatever order the rules are in.
- **`require-human` ignores `accept`.** A `require-human` rule with no `accept` key matches a plan that carries risk labels, and a plan that carries none. It checks principals, repos, and operations. For consent it also checks the named provider and disclosure version. Adding an `accept` list to it changes nothing.
- **A label that is not accepted means no match.** An `allow` rule matches only if every [risk label](appendix-a-glossary.md#risk-label) on the plan is in its `accept` list. An `allow` rule with no `accept` key matches only a plan with no labels.
- **[`thread-op`](appendix-a-glossary.md#thread-op).** An ordinary thread change, such as a checkpoint or a [`restart-agent`](appendix-a-glossary.md#restart-agent) repair, needs no approval in the thread's own context. Run with an automation credential or from another thread, it needs a one-shot approval, and only a rule that includes `thread-op` by name or by `*` allows it. A rule that lists `repair:*` does not. The plan carries `cross-thread` for a thread-scoped caller and no label for an automation credential.
- **Risk labels.** For each label in the closed set, a plan that does the labelled thing carries the label, and the rendered plan shows it. A plan with no labels still needs an approval when its operation is on the approval list.
- **An edited but unapplied file changes nothing.** [`kkd`](appendix-a-glossary.md#kkd) evaluates only the stored, activated copy. [`kk automation status`](09-commands.md#kk-automation-status) reports that the file differs from it.
- **[Activation](04-authority.md#activating-a-policy).** `kk automation apply` takes effect only after a foreground confirmation by the enrolled presenter, or with the [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential). The presenter shows the full [canonical](appendix-a-glossary.md#ext-canonical) (standard-form) policy and a diff against the active one. A thread credential, an automation credential, or a `PolicyApproval` cannot activate a policy.
- **Layers.** An [`[automation]`](11-configuration.md#automation-keys) section in a repo, thread, environment, or `--config` layer is not read.
- **Revoke.** [`kk automation revoke`](09-commands.md#kk-automation-revoke) needs no approval, and any credential of this user may call it. After it, every evaluation is `NoMatch`. A `PolicyApproval` issued before the revoke can still be claimed until it expires. One whose credential was revoked cannot.
- With no active policy, each local [credential class](04-authority.md#credential-and-capability-classes) can revoke a policy, credential, or consent. Test an automation requester with a foreground terminal and `--confirm`. It gets code 3 and no presenter challenge.
- Open a [projection issue](appendix-a-glossary.md#projection-issue) on a closed thread before starting [`kk wait --for issue`](09-commands.md#kk-wait). With no further events, the first summary satisfies the wait.
- Change [Codex](appendix-a-glossary.md#ext-codex)’s resolved [sandbox](appendix-a-glossary.md#ext-sandbox) argument after creation [preflight](appendix-a-glossary.md#preflight). A stale approval cannot launch with the new permissions.
- Allow reopen by policy but provide no consent for [catch-up](appendix-a-glossary.md#catch-up). On the interactive path, bind the presenter (tie the approval to it) before the claim, and show the preview only to that presenter. An unattended caller gets code 3.
- **Consent records.** [Consent](appendix-a-glossary.md#provider-egress-consent) is permission to send transcript text to a model provider. Grant it by policy with no enrolled presenter and verify its approval id and exact disclosure version. Change only the provider, then only the disclosure version. Neither old grant is valid.
- **Consent is never matched by `*`.** A rule with `operations = ["*"]` does not match `consent:*`. Only a rule that names `consent:<purpose>` and lists the provider in `providers` does.
- **A safety-proof refusal still refuses.** Under a rule with `accept = ["*"]`, each of these stops the plan exactly as it does for a [human approval](appendix-a-glossary.md#human-approval):
  - [drift](appendix-a-glossary.md#drift)
  - an `Unknown` freeze result
  - an unaccepted [holder](appendix-a-glossary.md#holder)
  - a failed [final proof](appendix-a-glossary.md#final-proof)
  - a failed [verified exit](appendix-a-glossary.md#verified-exit)
- **`PolicyApproval` single use and drift.** A second claim of the same approval is refused. An expired one is refused. A changed [plan digest](appendix-a-glossary.md#close-plan-fingerprint) is refused and needs a fresh `BeginApproval`. The approval is claimed into the operation journal before any external effect, and a crash resumes only that plan.
- **What a `PolicyApproval` can never satisfy.** Each of these is refused when offered a `PolicyApproval`:
  - activating a policy
  - creating or rotating an automation credential
  - changing the [daemon](appendix-a-glossary.md#ext-daemon) installation
  - enrolling or recovering the presenter
- **Principals.** `credential:<name>`, `thread:self`, `thread:descendant`, `thread:any`, `registration`, and `*` each match exactly the callers they name. A thread acting on a sibling does not match `thread:self` or `thread:descendant`.
- **`--confirm`.** With a matching `allow` rule, `--confirm` still runs the human prompt.
- **[Agents](appendix-a-glossary.md#ext-agent).** `ConfirmApproval` from a [descendant](appendix-a-glossary.md#ext-process-descendant) of an `agent` [launcher](appendix-a-glossary.md#pane-launcher) stays refused. Test the same `thread:self` rule from an agent and from a person holding the thread's credential. Also verify that the wildcard principal (`*`) matches both. An unrelated credential cannot claim that thread identity.
- **[Automation credentials](appendix-a-glossary.md#automation-credential).** A credential reads repo summaries for every registered repo. It also reads each registered thread's status and non-sensitive state: [`kk status`](09-commands.md#kk-status), [`kk ls`](09-commands.md#kk-ls), [`kk events`](09-commands.md#kk-events), `kk wait`, and [`kk repair`](09-commands.md#kk-repair) diagnose all work with it. A sensitive read is refused without a `sensitive-read` rule. It calls `BeginApproval` for any registered repo or thread, for `kk init`, and for the `replace-terminal-server` plan. It cannot confirm a human challenge, and it is refused wherever Admin or the presenter is required. Creating or rotating one needs the presenter or Admin. Revoking one needs no approval, and a revoked or rotated-out credential is rejected. The file is mode [`0600`](appendix-a-glossary.md#ext-file-permissions) and never appears in a [harness](appendix-a-glossary.md#harness), [hook](appendix-a-glossary.md#ext-hook), or [pane](appendix-a-glossary.md#ext-pane) environment.
- **Audit.** Each `PolicyApproval` writes exactly one [audit row](appendix-a-glossary.md#ext-audit-log) with the rule name, policy [digest](appendix-a-glossary.md#ext-hash), principal, operation, and risk labels. Policy activation and revoke, and credential create, rotate, and revoke, each write exactly one row in [`user_audit_log`](13-architecture/schema.md#tables).

[Audit](04-authority.md#audit) tests cover these kinds of attempts:

- accepted
- rejected
- unidentified
- bootstrap
- registration
- invalid repo
- [`ListRepos`](13-architecture/grpc.md#surfaces)

Each attempt writes exactly one row. The row goes to the per-repo or per-user [SQLite](https://www.sqlite.org/) sink (audit table). Credential and approval identities that can be null (absent) are represented explicitly.

### `ThreadTranscriptStore`

The [thread transcript](appendix-a-glossary.md#thread-transcript) is kiki's locally stored record of the conversation in a [thread](appendix-a-glossary.md#thread). `ThreadTranscriptStore` tests cover:

- FTS ([full-text search](https://www.sqlite.org/fts5.html))
- author and direction preservation
- change-aligned reads (reads lined up with jj changes)
- tombstoned (marked as gone) and redirected [changes](appendix-a-glossary.md#ext-change)
- recovery from [JSONL](https://jsonlines.org/) (one JSON value per line) file rotation and truncation
- insertion of the offset (the place reached in the file) and the row in one [transaction](https://en.wikipedia.org/wiki/Database_transaction)
- prevention of [reopen catch-up](appendix-a-glossary.md#catch-up) recursion
- [`pending_kkd_prepends`](appendix-a-glossary.md#pending-kkd-prepends) FIFO (first-in, first-out) matching
- [idempotent](https://en.wikipedia.org/wiki/Idempotence) cascade-injection rows
- anchors pinned by an [intent](appendix-a-glossary.md#sync-intent) (see [transcript anchoring](17-decisions/transcript-anchoring.md))

Provider-egress cases are about transcript text sent to a model provider. They cover:

- first consent
- remembered consent
- revocation
- a configured-provider change
- local preview without egress
- consent from an activated policy rule that names `consent:<purpose>` and the provider, and no consent from a rule whose `operations` is `*`
- denial of same-thread transcript [MCP](https://modelcontextprotocol.io/) until an active purpose-bound grant (consent for one named use) exists

### `LogRenderer`

[`LogRenderer`](appendix-a-glossary.md#logrenderer) tests cover:

- stack-aware expansion
- collapsed siblings and unrelated [threads](appendix-a-glossary.md#thread)
- `--no-stack`
- `--all`
- `--wide`
- `-r <revset>` disabling collapse (a [revset](https://docs.jj-vcs.dev/latest/revsets/) is [jj](appendix-a-glossary.md#ext-jj)'s query language for picking revisions)
- parser errors when `-r` is combined with collapse flags

### `StatusRenderer`

[`StatusRenderer`](appendix-a-glossary.md#statusrenderer) tests cover:

- the exact [live head](appendix-a-glossary.md#live-head)
- the checkpoint [bookmark](appendix-a-glossary.md#bookmark) and its expected commit ([`bookmark_expected_commit_id`](13-architecture/schema.md#threads))
- the `current | behind | ahead | diverged` [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship), computed purely from that expected commit and the live head, including:
  - `current` right after `jj commit` and [`kk reopen`](09-commands.md#kk-reopen)
  - `behind` once the head has content or a description
  - `current` after a tracked native succession
  - `ahead` after `jj edit` of an earlier commit
  - `diverged` for every other relation
- unresolved bookmark issues listed by name beside the relationship without changing it
- "frontier unmerged" printed in place of the relationship while heads disagree
- omission of unavailable [v1.x](appendix-a-glossary.md#v1-x-polish) [PR](appendix-a-glossary.md#ext-pull-request) fields
- follows and children rows
- the three-valued [cascade](appendix-a-glossary.md#cascade-reconciliation) state
- `--diff`
- `--diff --stat`
- `--no-jj`

### `TerminalRuntime`, `TerminalClient`, and `ProcessSupervisor`

These are the [three modules](appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) that face the terminal runtime and the operating system.

`TerminalRuntime` tests cover:

- capability derivation from the negotiated [API](appendix-a-glossary.md#ext-api) revision and the method list the server reports, never from sending a parameter and seeing no error. This includes that `request_keys` is false at the candidate build although the server accepts an `idempotency_key` silently
- `ensure_server` with [`init.lua`](11-configuration.md#the-generated-rex-configuration-file) regeneration, the [socket](appendix-a-glossary.md#ext-unix-socket) path length check, and the version check
- rejection of a handle (a saved reference) from another [server instance](appendix-a-glossary.md#server-instance) before any call
- the provisioning protocol under lost replies and crashes
- `subscribe`-then-`snapshot` ordering, with the snapshot built from the [Rex](appendix-a-glossary.md#rex) session list, each session's view and block list, and per-block process queries, and re-read from the OS
- drift detection during a freeze with no fence: the view revision and the block set are compared before and after
- a capability-gated (offered only where supported) [`fence`](appendix-a-glossary.md#mutation-fence). The guard it returns releases the fence when dropped. The candidate build does not offer one
- one-way publishing of the [runtime label](appendix-a-glossary.md#runtime-label)
- `close_group` as cleanup whose reply is not an outcome

`TerminalClient` tests cover:

- caller resolution, from inside a client and from a [pane](appendix-a-glossary.md#ext-pane) through [`REX_BLOCK`](13-architecture/daemon.md#context-discovery)
- every [`FocusOutcome`](13-architecture/terminal-runtime.md#terminalclient) value, including [`NoCallerClient`](appendix-a-glossary.md#nocallerclient) for zero and for several focused clients
- registration with [`kkd`](appendix-a-glossary.md#kkd) and a relayed [`RequestFocus`](13-architecture/grpc.md#switch-and-attach) moving only the client that receives it
- refusal of a [terminal target](appendix-a-glossary.md#terminal-target) from a server instance other than the one the client is connected to
- [`kk attach`](09-commands.md#kk-attach) connecting only after `kkd` ensured the server, and never starting one
- `kk attach` refusing to nest when run from a pane inside a [kiki client](appendix-a-glossary.md#kiki-client)
- the [terminal view](appendix-a-glossary.md#terminal-view): first paint, input, size and ownership, two clients, and reconnect

`ProcessSupervisor` tests cover every result type's `Unknown` outcome and the evidence each result carries. They also cover:

- `terminate` taking recorded identities through stop, verify, kill
- `reprove` over a `FrozenSet` rebuilt from rows
- the filesystem watch handle belonging to the `FrozenSet`

### UI controllers

[`UiPaneController`](13-architecture/crates.md#where-each-named-module-lives), `OverlayController`, `ToastQueue`, `FormController`, and `PaneLifecycle` tests cover:

- navigation versus the gating of [consequential actions](appendix-a-glossary.md#consequential-operation) (those that need approval)
- previews of the contextual thread versus the exact approval a read of a sibling thread needs (see [Sensitive reads](04-authority.md#sensitive-reads))
- daemon-issued approval cards
- disconnected and reconnecting rendering
- keeping the [cursor](appendix-a-glossary.md#ext-cursor) across [event streams](appendix-a-glossary.md#ext-event-stream)
- [toast](appendix-a-glossary.md#toast) TTL/click/action behavior
- [spawn](appendix-a-glossary.md#ext-fork) form navigation
- terminal-too-narrow warnings
- rejection of [`[ui]`](11-configuration.md#ui-keys) config shared through the repo

`PaneLifecycle` covers the `shell` and `ui` [role panes](appendix-a-glossary.md#role-pane):

- Each is ensured at creation, at [`kk reopen`](09-commands.md#kk-reopen), and at a terminal-restart repair.
- Neither is re-ensured at [`kk switch`](09-commands.md#kk-switch) or respawned after the user closes it.

`UiPaneController` drives the Stack tree in the optional [`ui` role pane](appendix-a-glossary.md#ui-role-pane), which never receives a toast.

[`LogRenderer`](appendix-a-glossary.md#logrenderer-statusrenderer), `StatusRenderer`, the [overlay](appendix-a-glossary.md#overlay-tui), and the `ui` [pane](appendix-a-glossary.md#ext-pane) render lifecycle, [cascade](appendix-a-glossary.md#cascade-reconciliation), and [agent display states](appendix-a-glossary.md#agent-display-states) through one shared renderer. A golden test compares output against a saved, known-good copy. Here it asserts that the same summary row produces the same [glyph](appendix-a-glossary.md#ext-glyph) and label on every surface.

If that pane is the only visible kiki surface, eligible events use the OS-notification fallback, while [durable](appendix-a-glossary.md#ext-durable) row state remains visible.

### Publishing

Publishing tests prove that the first publishing tranche (the first part to ship) uses a human-authored or static template, not [transcript](appendix-a-glossary.md#thread-transcript) or AI drafting.

- Local reconciliation after a parent merges may complete without approval. See [Parent merged](05-cascade.md#parent-merged).
- Publish [preflight](appendix-a-glossary.md#preflight) checks that every commit it would push has a description, before it places the [bookmark](appendix-a-glossary.md#bookmark).
  - If any commit has none, publish refuses and names those [commits](appendix-a-glossary.md#ext-commit).
  - Nothing is placed, nothing is pushed, and the [expected target](appendix-a-glossary.md#expected-bookmark-target) is unchanged.
  - With every commit described, the same publish goes on to its checkpoint.
- A [force-push](appendix-a-glossary.md#ext-force-push) and a change of the PR's base remain a pending named remote plan until a one-shot approval claims it. That is a foreground [human approval](appendix-a-glossary.md#human-approval), or a [policy approval](appendix-a-glossary.md#policy-approval) from a `publish` rule that accepts the `externally-visible` [risk label](appendix-a-glossary.md#risk-label).
- A failure retains the [follows edge](appendix-a-glossary.md#follows-edge) and is safe to retry.

## Fakes

A [fake](appendix-a-glossary.md#fake) is a stand-in implementation that acts like the real dependency. Its code runs inside the test program, though it may start real child [processes](appendix-a-glossary.md#ext-process). A fake replaces a dependency at the edge of the system, so the rest of the system stays real. [What a fast end-to-end test runs](#what-a-fast-end-to-end-test-runs) says when to use one. These dependencies have fakes:

- [`JjBackend`](13-architecture/crates.md#fakes)
- [`OpFrontierSampler`](appendix-a-glossary.md#frontier-sampler)
- [`TerminalRuntime`](appendix-a-glossary.md#terminalruntime)
- [`TerminalClient`](appendix-a-glossary.md#terminalclient)
- [`ProcessSupervisor`](appendix-a-glossary.md#processsupervisor)
- [`GitHubBackend`](07-publishing.md#backend-and-authentication)
- [`Harness`](appendix-a-glossary.md#harness)
- [`TranscriptAdapter`](appendix-a-glossary.md#transcriptadapter)
- notification sink
- [clock](appendix-a-glossary.md#ext-system-clock)
- filesystem event source

Some of them need care:

- **`JjBackend` and `OpFrontierSampler`.** The fast tests run real [jj](appendix-a-glossary.md#ext-jj) and read its real operation heads. A fake here serves a case that real jj cannot produce on demand. It may also wrap the real one and fail any call that breaks a rule.
- **`TerminalRuntime`.** The fast tests use the fake, because real [Rex](appendix-a-glossary.md#rex) is closed-source and measured only on macOS. The fake starts the real [pane launcher](appendix-a-glossary.md#pane-launcher) as an ordinary process.
- **`TerminalClient`.** With this fake, a fast test draws the [overlay](appendix-a-glossary.md#overlay-tui), [toasts](appendix-a-glossary.md#toast), and forms, sends keys, and checks the screen. Drawing a real terminal's contents through Rex needs a live test.

The fakes should expose edge cases directly:

- op storms (many [operations](appendix-a-glossary.md#ext-operation) at once)
- [hook](appendix-a-glossary.md#ext-hook) crashes
- parallel [tool batches](appendix-a-glossary.md#tool-batch)
- concurrent hook arrival
- missing and reordered batch completion
- model-turn identity
- discovery of settings sources
- [JSONL](appendix-a-glossary.md#ext-jsonl) rotation
- out-of-order timestamps
- divergence of a [remote](appendix-a-glossary.md#ext-remote)
- [agent](appendix-a-glossary.md#ext-agent) session restart

The `OpFrontierSampler` fake exposes:

- one, two, and three heads
- a sample taken in the middle of a head replacement, which holds both a head and its [ancestor](appendix-a-glossary.md#ext-ancestor)
- an `Unavailable` result
- a [frontier](appendix-a-glossary.md#operation-frontier) from which recorded operations are no longer reachable (rewritten history)

The terminal fakes expose:

- a create that makes every [pane](appendix-a-glossary.md#ext-pane) or none
- lost replies after a successful create
- no request key: a repeated create with the same key makes a second [Rex](appendix-a-glossary.md#rex) session
- duplicate groups, and two [Rex sessions](appendix-a-glossary.md#rex-session) with the same label
- a silently ignored unknown parameter
- a program started in the home directory because its directory is missing
- a Rex session left empty after its last program exits
- a terminal kept open, with nothing running, after a failure in the first quarter second
- an empty server after a restart with restore off
- the same ids with different programs after a restart with restore on
- a changed [server instance](appendix-a-glossary.md#server-instance)
- a window moved to another Rex session, with its block ids unchanged
- a block outside any window, missing from the view but present in the block list
- numbered events, with events lost and numbering restarted after a reconnect
- a connection closed for falling behind
- renamed labels
- a success reply with surviving [processes](appendix-a-glossary.md#ext-process), including a process in its own OS session that outlives the Rex session's destroy
- a growing process set
- an external [workspace holder](appendix-a-glossary.md#holder)

## Integration-only surfaces

This section lists the live tests. Other sections call one an integration gate. Some facts can be proven only against the outside programs or operating system (OS) facilities themselves. These integrations need a live test, at least a short [smoke test](appendix-a-glossary.md#ext-smoke-test). Some, such as jj, also run in every fast test. Keep live tests few, and put every other case in a fast test:

- the real [`jj`](https://docs.jj-vcs.dev/latest/)
- [`gh`](https://cli.github.com/)
- [Claude Code](https://docs.claude.com/en/docs/claude-code/overview)
- [Codex](https://github.com/openai/codex)
- the [ratatui](https://ratatui.rs/) terminal loop
- real [Rex](appendix-a-glossary.md#rex) at the pinned candidate build
- the [kiki client](appendix-a-glossary.md#kiki-client) drawing real terminals in a real terminal emulator
- real OS process inspection behind [`ProcessSupervisor`](appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor)
- the fsnotify watcher (file-change notification)

The Rex integration runs against a disposable [dedicated server](appendix-a-glossary.md#dedicated-rex-server) and never the user's own Rex server.

Rex is closed-source and in preview, so kiki cannot read or fork it. Every fact the [fakes](appendix-a-glossary.md#fake) model was measured on one build, on macOS. Each is measured again whenever the pinned Rex version changes.

These are the open [acceptance gates](appendix-a-glossary.md#acceptance-gate) for the terminal runtime. Kiki relies on none of them until its test passes. [Terminal runtime](13-architecture/terminal-runtime.md#what-exists-what-kiki-builds-what-is-unproven) owns the list.

1. **First paint.** The kiki client draws a terminal's current screen and then follows its stream, with no output lost and none drawn twice.
2. **Real harnesses in the kiki client.** Real Claude Code and real Codex run behind the [launcher](appendix-a-glossary.md#pane-launcher). Input, resize, signals, mouse, and copy all work.
3. **Two kiki clients on one [thread](appendix-a-glossary.md#thread).** Terminal sizes follow the owner, and [`kk switch`](09-commands.md#kk-switch) moves only the client that ran it.
4. **One harness.** Lost replies and crashes injected around [`session.create`](13-architecture/terminal-runtime.md#provisioning) never yield two harnesses.
5. **Restart.** A restart is always detected, by [`instance_id`](13-architecture/terminal-runtime.md#identity) together with the [socket](appendix-a-glossary.md#ext-unix-socket) peer's identity. Nothing is restored with `--restore=false`, and no program is started again.
6. **Moved window.** A moved window is detected and never adopted.
7. **Hidden block.** A block that a [Rex app](appendix-a-glossary.md#rex-app) hid with its undo-close cannot hide a [workspace holder](appendix-a-glossary.md#holder) from close.
8. **Survival.** The server survives [`kkd`](appendix-a-glossary.md#kkd) stopping and a Rex app quitting or updating, under each [service manager](appendix-a-glossary.md#ext-service-manager), and on macOS with no graphical login.
9. **No clients.** A full lifecycle runs with zero attached clients.
10. **Linux.** Every measured fact so far comes from macOS.

Each shipped [harness](appendix-a-glossary.md#harness)'s integration is still a release gate.

- For Claude Code, the gate covers:
  - exclusive [`PreToolUse`](appendix-a-glossary.md#pretooluse) settings isolation
  - stable model-turn and tool-batch identity
  - concurrent [hook](appendix-a-glossary.md#ext-hook) behavior
  - [`PostToolBatch`](appendix-a-glossary.md#posttoolbatch-hooks) completion
- For Codex, the gate covers:
  - [`CODEX_HOME`](13-architecture/harness-adapter.md#codex) isolation with kiki's hooks pre-trusted
  - the serial-dispatch proof
  - byte-identical visibility of deny payloads
  - `Stop`/`SessionStart` lifecycle behavior
- For both, the gate also covers:
  - the session-start hook firing once per [incarnation](appendix-a-glossary.md#incarnation), before any tool, on a fresh start and on a resume
  - the [`RestartStartup`](appendix-a-glossary.md#restartstartup-delivery-proof) proof
  - the harness-side hook [timeout](appendix-a-glossary.md#ext-timeout) pinned above [`[timeouts] slow_path`](11-configuration.md#timeout-keys) plus a margin
  - the [`attention_events`](13-architecture/harness-adapter.md#the-permission-prompt-signal) proof, where the [adapter](appendix-a-glossary.md#ext-adapter) claims it

The service-manager gate is also integration-only. Under real [launchd](appendix-a-glossary.md#ext-launchd) and real [systemd](appendix-a-glossary.md#ext-systemd), the Rex server and the [agents](appendix-a-glossary.md#ext-agent) must keep running through a `kkd` crash, restart, and upgrade.

Two more placement modes carry the same gate, and both are unproven until they pass on a real host:

- `kkd --foreground` on a host with no user service manager, with the Rex server as a detached process in its own OS session;
- macOS over [SSH](appendix-a-glossary.md#ext-ssh) with no [GUI](appendix-a-glossary.md#ext-gui) login, in launchd's per-user domain.

A mode that fails the gate is unsupported.

Kiki's own [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) run unattended. They present an [automation credential](appendix-a-glossary.md#automation-credential) and rely on an activated policy, and they attach no kiki client unless the test is about a client.

An upstream version that fails its probes uses hard restart or is unsupported. It is never modeled optimistically.

Core interpretation logic (deciding what an observation means) belongs in the [fast end-to-end tests](#what-a-fast-end-to-end-test-runs), with [fakes](appendix-a-glossary.md#fake) supplying the odd observations. Where that logic is really complicated, a [unit test](#when-a-unit-test-is-allowed) may cover it too.

## Multi-machine checks after v1

Test each remote feature with a client on one machine and the [thread](appendix-a-glossary.md#thread)'s
[daemon](appendix-a-glossary.md#ext-daemon) on another. For example, revoke a viewer's terminal access while
the connection is open. Its terminal should close while the [agent](appendix-a-glossary.md#ext-agent) keeps
running. See the [checks before release](13-architecture/remote-access.md#checks-before-release)
for profile setup, account selection, reconnects, and retries.
