# Crate layout

kiki is a [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html) with four crates. A crate is one [Rust](https://www.rust-lang.org/) package: either a library or a program. A Cargo workspace is a set of crates built together.

The [gRPC](https://grpc.io/) service separates privileged operations (those that need special authority) from clients. [`kkd`](../appendix-a-glossary.md#kkd) is the only privileged process, and every UI uses the same [protocol](grpc.md).

kiki is [headless](../appendix-a-glossary.md#headless), so it works with no screen open: the [`kk`](../appendix-a-glossary.md#kk) [CLI](../appendix-a-glossary.md#ext-cli) and the gRPC service are the complete surface. The [TUI](../appendix-a-glossary.md#ext-tui) and the [`ui`](../appendix-a-glossary.md#ui-role-pane) [pane](../appendix-a-glossary.md#ext-pane) are views built on that surface. A script uses the same `kk` binary, with [`--json` output](../09-commands.md#output-for-scripts) and an [automation credential](../appendix-a-glossary.md#automation-credential).

| Crate                                          | Kind    | Responsibility                                                                                                                                                                                                                                                                                                                                                                                                |
| ---------------------------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kiki-core`                                    | library | Shared types, traits, generated proto types, the sqlite [migration](../appendix-a-glossary.md#ext-migration) [SQL](https://en.wikipedia.org/wiki/SQL) (database commands), and a migration runner that works on a connection passed in. It opens no file, [socket](../appendix-a-glossary.md#ext-unix-socket), or process itself.                                                                             |
| `kkd`                                          | binary  | The [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>), kiki's background program. Owns all state and behavior. gRPC server.                                                                                                                                                                                                                                                                        |
| `kk`                                           | binary  | The CLI (command-line program). Hosts the TUI and the [pane launcher](../appendix-a-glossary.md#pane-launcher) as subcommands. Pure client of the gRPC service. Also contains the [kiki client](../appendix-a-glossary.md#kiki-client): a client of [Rex](../appendix-a-glossary.md#rex)'s control and data protocols with an embedded terminal emulator, used by [`kk attach`](../09-commands.md#kk-attach). |
| [`kk-hook`](../appendix-a-glossary.md#kk-hook) | binary  | The hook sidecar that the managed [harness](../appendix-a-glossary.md#harness)'s [hooks](../appendix-a-glossary.md#ext-hook) invoke ([Claude Code](../appendix-a-glossary.md#ext-claude-code) and [Codex](../appendix-a-glossary.md#ext-codex)). A [stateless](../appendix-a-glossary.md#ext-stateless) client of the gRPC service: each run makes one call and exits.                                        |

Some terms from the table:

- A **binary** is a program you can run.
- **Proto types** are data types generated from a [Protocol Buffers](https://protobuf.dev/) file, which describes the gRPC messages.
- **Migrations** are the scripts that set up and update the [SQLite](https://www.sqlite.org/) database layout. See [schema migration](https://en.wikipedia.org/wiki/Schema_migration).
- A **TUI** is a [text-based user interface](https://en.wikipedia.org/wiki/Text-based_user_interface): an interactive screen drawn in a terminal.
- A **[sidecar](../appendix-a-glossary.md#ext-sidecar)** is a small helper program that runs beside a main program.
- A **hook** is a command the harness runs at set moments, such as before a [tool call](../appendix-a-glossary.md#ext-tool-call). See [Claude Code hooks](https://docs.claude.com/en/docs/claude-code/hooks).

## Why four crates

**`kiki-core`** is a library that opens nothing itself: no file, no [socket](../appendix-a-glossary.md#ext-unix-socket), no database, and no other program. This lets [`kkd`](../appendix-a-glossary.md#kkd) and the clients share types and [traits](https://doc.rust-lang.org/book/ch10-02-traits.html) without also taking on the tokio and tonic runtime. ([tokio](../appendix-a-glossary.md#ext-tokio) and [tonic](https://github.com/hyperium/tonic) are the Rust libraries that run the networking.)

- `kiki-core` holds the [migration](../appendix-a-glossary.md#ext-migration) SQL and a migration runner. The runner works on a database connection that the caller passes in.
- `kkd` opens the database and hands the connection to the runner. `kiki-core` never opens it.

**`kkd`** is the only crate that does any of these:

- opens [sqlite](../appendix-a-glossary.md#ext-sqlite);
- shells out to [`jj`](../appendix-a-glossary.md#ext-jj) or [`gh`](../appendix-a-glossary.md#ext-gh) (runs them as separate programs), with the two exceptions listed below;
- starts the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server) with the `rex` executable;
- drives that server's [`rex.control.v1`](terminal-runtime.md#ownership) [API](../appendix-a-glossary.md#ext-api) to provision (set up), observe, and close [terminal groups](../appendix-a-glossary.md#terminal-group).

**The exceptions, both in [`kk`](../appendix-a-glossary.md#kk).** These are the only places outside `kkd` that start another program or read a kiki secret from disk:

- **The `kk status` passthrough.** When a human runs [`kk status`](../09-commands.md#kk-status), `kk` runs `jj` itself in the caller's terminal and passes its output through. An [agent](../appendix-a-glossary.md#ext-agent) or `kkd` never takes this path.
- **The [pane launcher](../appendix-a-glossary.md#pane-launcher).** It [spawns](../appendix-a-glossary.md#ext-fork) the [harness](../appendix-a-glossary.md#harness), or replaces itself with the user's shell or the kiki UI process. It also reads the [thread](../appendix-a-glossary.md#thread)'s [credential](../appendix-a-glossary.md#ext-credential) file. It runs only what `kkd` computed.

**Credential files that `kk` is told to read.** `kk` reads an [automation credential](../appendix-a-glossary.md#automation-credential) only from the file named by `KIKI_AUTOMATION_CREDENTIAL_FILE` or `--automation-credential-file`. It reads the [Admin bootstrap credential](../appendix-a-glossary.md#bootstrap-admin-credential) only from the file named by `--admin-credential-file`, on the few commands that take that flag. It presents what it read to `kkd` and keeps nothing. See [Commands](../09-commands.md#kk-automation).

**`kk` and [`kk-hook`](../appendix-a-glossary.md#kk-hook)** are both clients of the same [gRPC](../appendix-a-glossary.md#ext-grpc) contract. There is no privileged internal API.

`kk` never prompts when it has no terminal. Every question it can ask has a flag or argument that answers it. Without that flag it fails and names the flag. The `--json` form of a command prints the same reply message as [JSON](https://en.wikipedia.org/wiki/JSON), so it changes rendering only.

`kk` also contains the [kiki client](../appendix-a-glossary.md#kiki-client), the viewer that `kk attach` opens. It talks to the dedicated [Rex](../appendix-a-glossary.md#rex) server directly:

- It is a client of Rex's control protocol (`rex.control.v1`) and of Rex's data protocol, which streams one terminal's output.
- It has an embedded terminal emulator, the code that turns a program's output bytes into a screen. With it, `kk` draws each terminal in the caller's own terminal.
- It sends keys and mouse events to the program, and sets the terminal's size.
- It draws the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [client bar](../appendix-a-glossary.md#client-bar), the [overlay](../appendix-a-glossary.md#overlay-tui), [toasts](../appendix-a-glossary.md#toast), and approval cards itself.
- It registers with `kkd` through [`AttachClient`](grpc.md#switch-and-attach). [`TerminalClient`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) requests [caller-local focus](../appendix-a-glossary.md#caller-local-focus) through `kkd`'s `RequestFocus` [relay](../appendix-a-glossary.md#ext-relay), and the client that should move moves itself.
- `kk attach` connects only after `kkd` has ensured the server. `kk` never runs a `rex` command that could start a server, and it links no Rex code.

That direct path to Rex carries no kiki authority and mutates (changes) no kiki state. See [Terminal runtime](terminal-runtime.md#native-and-custom-ui).

### The pane launcher

The [pane launcher](../appendix-a-glossary.md#pane-launcher) is a hidden subcommand of the [`kk`](../appendix-a-glossary.md#kk) binary, not a fifth [crate](../appendix-a-glossary.md#ext-rust). [Rex](../appendix-a-glossary.md#rex) starts it by direct [argv](../appendix-a-glossary.md#ext-argv) (directly, with a list of arguments) as the [PTY](../appendix-a-glossary.md#ext-pty) child of every [role pane](../appendix-a-glossary.md#role-pane). A PTY is a [pseudoterminal](https://en.wikipedia.org/wiki/Pseudoterminal), and the PTY child is the first program the terminal starts.

The launcher is a pure [gRPC](../appendix-a-glossary.md#ext-grpc) client and makes no launch decision of its own:

- [`kkd`](../appendix-a-glossary.md#kkd) computes each [launch specification](../appendix-a-glossary.md#launch-specification) through the [harness adapter](harness-adapter.md), the code that knows one harness. The specification holds argv, environment, and settings paths.
- The launcher only executes that specification and supervises the child.
- The launcher checks that its [working directory](../appendix-a-glossary.md#ext-working-directory) is the planned one, reports its [Rex session and block](terminal-runtime.md#topology) ids, and blocks (waits) on its [gate](../appendix-a-glossary.md#launch-gate).
- The [thread](../appendix-a-glossary.md#thread)'s variables are not in the provisioning call, because Rex has no per-terminal environment option. The launcher sets them when it starts the [shell](../appendix-a-glossary.md#ext-shell), the [`ui`](../appendix-a-glossary.md#ui-role-pane) process, or the [harness](../appendix-a-glossary.md#harness).

The `agent` launcher holds one [supervision stream](grpc.md#pane-launcher) to `kkd` for its whole life. On each gate it does these steps:

1. It creates the harness child, held before exec (before the harness program starts running).
2. It reports the child's pid ([process id](https://en.wikipedia.org/wiki/Process_identifier)).
3. It releases the child once `kkd` has recorded its identity.
4. Later, it reports the child's exit.
5. It awaits the next [incarnation](../appendix-a-glossary.md#incarnation)'s gate. (An incarnation is one run of the harness.)

The `shell` and `ui` launchers are released by their role-claim [transaction](../appendix-a-glossary.md#ext-transaction). They then replace themselves with the user's shell or the kiki UI process.

The pane launcher never signals a harness. Termination goes through [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) by recorded identity. See [Terminal runtime](terminal-runtime.md#provisioning).

### `kk-hook` keeps no state

[`kk-hook`](../appendix-a-glossary.md#kk-hook) is a [stateless](../appendix-a-glossary.md#ext-stateless) one-call client. The [harness](../appendix-a-glossary.md#harness) starts it for one [hook](../appendix-a-glossary.md#ext-hook) event. It makes one [gRPC](../appendix-a-glossary.md#ext-grpc) call, prints the answer, and exits. See [Harness adapter](harness-adapter.md#hook).

- There is no separate hook-side process that stays running between calls.
- The one file it reads besides its [credential](../appendix-a-glossary.md#ext-credential) is the [thread](../appendix-a-glossary.md#thread)'s [barrier marker](../appendix-a-glossary.md#barrier-marker). It checks whether that file exists only when it cannot connect to [`kkd`](../appendix-a-glossary.md#kkd) and be admitted in time. `kk-hook` never writes that file.
- `kkd` owns the [cache](../appendix-a-glossary.md#ext-cache) of each [tool batch](../appendix-a-glossary.md#tool-batch)'s first admission decision (whether its tools may run). The cache lives in `kkd`'s memory, keyed by [incarnation](../appendix-a-glossary.md#incarnation) and batch.
- `kkd`, not the hook, performs a [hard pause](../appendix-a-glossary.md#hard-pause) and starts a replacement incarnation.

So "the launcher" in this book always means the [pane launcher](../appendix-a-glossary.md#pane-launcher).

### Future clients

A future native or web UI joins as a fifth client of the same surface.

## Internal layout inside `kkd`

[`kkd`](../appendix-a-glossary.md#kkd) is one [daemon](../appendix-a-glossary.md#ext-daemon) binary, but inside it is split by concern (by job).

- A `ThreadController` owns each [thread](../appendix-a-glossary.md#thread)'s [lifecycle](../appendix-a-glossary.md#thread-lifecycle-states) and dies with the thread.
- A small set of shared components own the concerns of the whole daemon. They are listed here.

The components:

- **`ThreadLifecycleSaga`** runs one lifecycle operation for a thread: creation, close, reopen, terminal restart, or a [repair plan](../appendix-a-glossary.md#repair-plan).
  - It [journals](../appendix-a-glossary.md#lifecycle-journal) (records) each step before it acts, so it can recover after a crash. See [saga](../appendix-a-glossary.md#saga).
  - It holds the thread's [lifecycle lock](../appendix-a-glossary.md#lifecycle-lock) for the length of the operation.
  - A `ThreadController` supervises it.
- **`OpLogWatcher`** watches [jj](../appendix-a-glossary.md#ext-jj)'s [operation log](https://docs.jj-vcs.dev/latest/operation-log/), its record of every change to the repository.
  - It watches the main repo's `op_heads/heads/` store (its path is resolved first) through `OpFrontierSampler`. It also samples at intervals.
  - It fills in normalized operation nodes, parent edges, [workspace](../appendix-a-glossary.md#workspace) projections (where each workspace stood), and the observed [frontier](../appendix-a-glossary.md#operation-frontier). [Schema](schema.md#operation-history-cache) lists the tables.
  - See [`op-log-watcher.md`](op-log-watcher.md).
- **`OpFrontierSampler`** reads the current set of operation heads from jj's operation store. See [frontier sampler](../appendix-a-glossary.md#frontier-sampler). It is a [trait](../appendix-a-glossary.md#ext-rust) with a real [adapter](../appendix-a-glossary.md#ext-adapter) and a [fake](../appendix-a-glossary.md#fake).
- **`OpAttribution`** records which [jj operations](../appendix-a-glossary.md#ext-operation) kiki itself wrote, and answers "did kiki make this operation?". See [Op attribution](daemon.md#op-attribution).
- **`AncestryQuery`** answers ancestry questions about commits at one exact operation. One example: "is this commit on the thread's [owned chain](../appendix-a-glossary.md#owned-stack)?". It reads through `JjBackend` and does no writing.
- **`CascadeOrchestrator`** runs the [cascade](../appendix-a-glossary.md#cascade-reconciliation).
  - It holds a per-thread [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock).
  - It tells a [native rewrite](../appendix-a-glossary.md#nativerewrite) from a [parent advance](../appendix-a-glossary.md#parentadvance).
  - It [materializes](../appendix-a-glossary.md#materialization): it updates the files on disk.
  - It holds the parallel-batch [delivery barrier](../appendix-a-glossary.md#delivery-barrier), which stops a whole batch of tools.
  - It acknowledges only from a later [model turn](../appendix-a-glossary.md#model-turn).
- **`ProjectionReconciler`** compares each thread's stable identity with its [projections](../appendix-a-glossary.md#projection), the outside objects that stand in for it: workspace, [bookmark](../appendix-a-glossary.md#bookmark), path, and [terminal binding](../appendix-a-glossary.md#terminal-binding).
  - It repairs a difference by itself only when there is one possible fix and that fix keeps the identity. See [What kiki repairs by itself](../03-threads.md#what-kiki-repairs-by-itself).
  - Otherwise it produces named [`kk repair`](../09-commands.md#kk-repair) plans.
- **[`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime)** has one v1 implementation, `RexRuntime`. It reports observations and never claims readiness, process absence, or delivery. `RexRuntime` does these things:
  - It generates the [Rex](../appendix-a-glossary.md#rex) configuration file, `init.lua`.
  - It starts, finds, and verifies the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server).
  - It subscribes to events.
  - It provisions, snapshots, and closes [terminal groups](../appendix-a-glossary.md#terminal-group).
  - It [fences](../appendix-a-glossary.md#mutation-fence) a group (blocks layout changes in it) where the capability exists. The candidate Rex build has none, so it detects changes in the layout instead.
  - It publishes the [runtime label](../appendix-a-glossary.md#runtime-label).

  It sends no notices. Rex has no toast [API](../appendix-a-glossary.md#ext-api), so [toasts](../appendix-a-glossary.md#toast) (pop-up notices) are drawn by each attached [kiki client](../appendix-a-glossary.md#kiki-client).

- **The kiki-client registry** keeps an in-memory list of attached kiki clients and [relays](../appendix-a-glossary.md#ext-relay) [`RequestFocus`](grpc.md#switch-and-attach) to the one that should move. It is navigation state (who is looking where), never authority. See [Daemon](daemon.md#the-kiki-client-registry-and-focus-relay).
- **`ProcessSupervisor`** faces the local OS (operating system), not Rex.
  - It covers these jobs:
    - process identity;
    - the inventory of descendants ([child processes](../appendix-a-glossary.md#ext-child-process), their children, and so on) and of [holders](../appendix-a-glossary.md#holder);
    - [write-ahead](../appendix-a-glossary.md#ext-write-ahead) [freeze](../appendix-a-glossary.md#freeze);
    - re-proof;
    - [verified resume](../appendix-a-glossary.md#verified-resume);
    - ending recorded identities with [verified exit](../appendix-a-glossary.md#verified-exit);
    - the [orphan scan](../appendix-a-glossary.md#orphan-scan).
  - Every result has an `Unknown` outcome that preserves files.
- **`MetadataLedger` + `AICompose`** ([v1.x](../appendix-a-glossary.md#v1-x-polish)) handle [auto-describe](../appendix-a-glossary.md#auto-describe) and [auto-rename](../appendix-a-glossary.md#auto-rename). They track who owns each text and build the prompt. See [Metadata](../08-metadata.md#ownership-ledger).
- **`GitHubBackend`** (v1.x; default `GhCli` impl) handles [pull request](https://docs.github.com/en/pull-requests) (PR) creation, status [polling](../appendix-a-glossary.md#ext-polling), and showing comments.
- **`ConfigLoader`** loads configuration.
  - In the [acceptance slice](../appendix-a-glossary.md#acceptance-slice), it loads the minimal daemon, harness, terminal, path, and notification keys.
  - v1.x adds the full layered [TOML](https://toml.io/) and per-thread [SQLite](../appendix-a-glossary.md#ext-sqlite) surface listed in [Configuration](../11-configuration.md).
- **`AuthEnforcer` + approval broker** check who may do what.
  - [`ThreadScoped`](../appendix-a-glossary.md#threadscoped-credential) checks cover ordinary work.
  - [Consequential operations](../appendix-a-glossary.md#consequential-operation) use saved challenges with three steps: begin, display, and confirm. They also use a one-shot [`HumanApproval`](../appendix-a-glossary.md#human-approval) bound to one plan.
  - Inside [`BeginApproval`](../appendix-a-glossary.md#beginapproval), the broker asks `PolicyEvaluator` whether the active [automation policy](../appendix-a-glossary.md#automation-policy) allows the plan. If it does, the broker issues a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval), which satisfies the same requirement as a `HumanApproval` for that plan. See [Authority](../04-authority.md#policyapproval).
  - The broker works out the caller's [principal](../appendix-a-glossary.md#ext-principal) and passes it in. The [preflight](../appendix-a-glossary.md#preflight) computes the plan's [risk labels](../appendix-a-glossary.md#risk-label).
  - `AutomationStore` keeps the activated policy and the [automation credentials](../appendix-a-glossary.md#automation-credential). `AuthEnforcer` checks an `AutomationScoped<name>` caller (one that presents an automation credential) against it.
  - [Admin](../appendix-a-glossary.md#bootstrap-admin-credential) is used only for bootstrap (first setup), for foreground-presenter enrollment, and to begin the approval for [`kk init`](../09-commands.md#kk-init). It also diagnoses and begins the approval of the user-scoped [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) plan. A caller that presents an automation credential begins `kk init` and that plan with the automation credential instead. Admin can change an existing daemon installation. It can also activate a policy and create or rotate an automation credential, which is how a machine with no human is set up.
- **`ThreadTranscriptStore`** (v1.x) covers the JSONL tail (reading new lines as they arrive), projection (turning them into [rows](../06-transcript.md#row-model)), the FTS5 read API, and [provider-egress consent](../appendix-a-glossary.md#provider-egress-consent) state. ([JSONL](https://jsonlines.org/) is one [JSON](../appendix-a-glossary.md#ext-json) record per line. [FTS5](https://www.sqlite.org/fts5.html) is SQLite's full-text search.)
- **`JjBackend`** is how `kkd` talks to jj. It is the one module that runs `jj` for `kkd`.
  - The v1 `JjCli` implementation shells out to `jj` (runs it as a program) and parses structured [template](../appendix-a-glossary.md#ext-jj-template) output.
  - A later `JjLib` implementation can swap in behind the same trait.
  - Every [unpinned](../02-invariants.md#the-commands-that-are-not-pinned) working-copy command and every [integration of operation heads](../appendix-a-glossary.md#deliberate-integration) runs under the per-repo [repo jj lock](../appendix-a-glossary.md#repo-jj-lock).

### Where each named module lives

Tests and build stages name these modules. Each has one home [crate](../appendix-a-glossary.md#ext-rust).

| Module                                                       | Home crate                                     | What it is                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------------------------------------------ | ---------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `AncestryQuery`                                              | [`kkd`](../appendix-a-glossary.md#kkd)         | Answers ancestry questions about commits at one exact operation, such as [owned-chain](../appendix-a-glossary.md#owned-stack) membership.                                                                                                                                                                                                                                                                                                                                                                                          |
| `OpAttribution`                                              | `kkd`                                          | Records and looks up the [jj operations](../appendix-a-glossary.md#ext-operation) that kiki itself wrote.                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `OpFrontierSampler`                                          | trait in `kiki-core`; real adapter in `kkd`    | Reads the current operation heads from [jj](../appendix-a-glossary.md#ext-jj)'s operation store.                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `ThreadLifecycleSaga`                                        | `kkd`                                          | Runs one [journaled](../appendix-a-glossary.md#lifecycle-journal) lifecycle operation for a [thread](../appendix-a-glossary.md#thread).                                                                                                                                                                                                                                                                                                                                                                                            |
| `JjBackend`                                                  | trait in `kiki-core`; `JjCli` adapter in `kkd` | The only path by which `kkd` runs `jj`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `PaneLifecycle`                                              | `kkd`                                          | Tracks the `shell` and `ui` [role panes](../appendix-a-glossary.md#role-pane): claim, absence, and the end of the claiming process ([v1.x](../appendix-a-glossary.md#v1-x-polish)).                                                                                                                                                                                                                                                                                                                                                |
| `UiPaneController`                                           | [`kk`](../appendix-a-glossary.md#kk)           | Drives the Stack tree shown in the optional [`ui` role pane](../appendix-a-glossary.md#ui-role-pane) (v1.x).                                                                                                                                                                                                                                                                                                                                                                                                                       |
| [`LogRenderer`](../appendix-a-glossary.md#logrenderer)       | `kiki-core`                                    | Turns thread summaries into the stack-aware `kk log` view. Pure: data in, text out.                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| [`StatusRenderer`](../appendix-a-glossary.md#statusrenderer) | `kiki-core`                                    | Turns thread state into the `kk status` and status-line text. Pure: data in, text out.                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| `RunningAgent`                                               | `kkd`                                          | The handle to one live [harness](../appendix-a-glossary.md#harness) [incarnation](../appendix-a-glossary.md#incarnation). It is not a `kiki-core` type, because it needs the database and [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor).                                                                                                                                                                                                                                       |
| `PolicyEvaluator`                                            | `kiki-core`                                    | Decides whether a [canonical](../appendix-a-glossary.md#ext-canonical) [automation policy](../appendix-a-glossary.md#automation-policy) allows one request. It also canonicalizes the `[automation]` tables and computes the policy [digest](../appendix-a-glossary.md#ext-hash). Pure: a policy and a request in, a [`PolicyDecision`](../appendix-a-glossary.md#policy-decision) out. It opens no file and no database.                                                                                                          |
| `RiskLabel`                                                  | `kiki-core`                                    | The closed set of [risk labels](../appendix-a-glossary.md#risk-label) that [Authority](../04-authority.md#risk-labels) owns. A shared type, so the evaluator, the plan renderers, and the proto agree on it.                                                                                                                                                                                                                                                                                                                       |
| `AutomationStore`                                            | `kkd`                                          | Keeps activated policies and [automation credential](../appendix-a-glossary.md#automation-credential) hashes in the user database. Writes each [credential](../appendix-a-glossary.md#ext-credential) file. Loads the active policy for the evaluator. The [Automation gRPC methods](grpc.md#automation) call it. See [Daemon](daemon.md#the-automation-policy).                                                                                                                                                                   |
| `Harness`                                                    | trait in `kiki-core`; adapters in `kkd`        | Describes one harness. Besides the [launch specification](../appendix-a-glossary.md#launch-specification), it maps harness events to [turn](../appendix-a-glossary.md#model-turn) and [batch](../appendix-a-glossary.md#tool-batch) identity, audits [hook](../appendix-a-glossary.md#ext-hook) [exclusivity](harness-adapter.md#exclusive-hook-boundary-and-settings-ownership), looks up [delivery receipts](../appendix-a-glossary.md#delivery-receipt), and supplies status inputs. See [Harness adapter](harness-adapter.md). |

### Fakes

Each [trait](../appendix-a-glossary.md#ext-rust) below has an in-process fake as its second [adapter](../appendix-a-glossary.md#ext-adapter). A [fake](../appendix-a-glossary.md#fake) is a stand-in that acts like the real dependency but runs inside the test.

- [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime), `TerminalClient`, and `ProcessSupervisor`
- `JjBackend`
- `OpFrontierSampler`
- `Harness`

[Testing](../14-testing.md#fakes) lists what each fake must be able to do.

`kkd`'s startup code takes its state directory, clock, and adapters as arguments. The `kkd` program passes the real ones. A [fast end-to-end test](../14-testing.md#what-a-fast-end-to-end-test-runs) passes its own directory and the fakes it needs, then runs the whole [daemon](../appendix-a-glossary.md#ext-daemon) inside the test program. So tests and production share the same wiring. This makes `kkd` a library with a small program around it. It stays one crate. [`kk`](../appendix-a-glossary.md#kk) takes its `TerminalClient` the same way, so a test can draw its screens without [Rex](../appendix-a-glossary.md#rex).

`PolicyEvaluator` needs no fake. It is pure logic, so end-to-end tests run the real one. Its rule matching [may also have unit tests](../14-testing.md#when-a-unit-test-is-allowed).

This split has two benefits:

- It keeps "closing thread foo's terminal group" from becoming tangled up with global [daemon](../appendix-a-glossary.md#ext-daemon) state.
- It leaves room to move per-thread supervisors into separate [processes](../appendix-a-glossary.md#ext-process) later, without rewriting business logic.

**The third terminal-facing module.** `TerminalClient` lives in [`kk`](../appendix-a-glossary.md#kk), because focus belongs to a viewer and not to the daemon. Its production implementation is the [kiki client](../appendix-a-glossary.md#kiki-client) together with [`kkd`](../appendix-a-glossary.md#kkd)'s [relay](../appendix-a-glossary.md#ext-relay).

- The three traits are defined in `kiki-core`.
- Each has an in-process fake as its second adapter (second implementation).
- Together they replace the former single [tmux](../appendix-a-glossary.md#ext-tmux) backend.
- [Harness](../appendix-a-glossary.md#harness) safety and delivery are in none of them.

## Stack

- [Rust](https://www.rust-lang.org/), edition decided by the implementer at first build.
- [`tonic`](../appendix-a-glossary.md#ext-tonic) for the [gRPC](../appendix-a-glossary.md#ext-grpc) server and client codegen (generated code).
- `rusqlite` (or `sqlx` with the [sqlite](../appendix-a-glossary.md#ext-sqlite) feature) for state. Both are Rust libraries for using a database.
- `ratatui` for kiki's own UI. ([ratatui](https://ratatui.rs/) is a Rust library for drawing terminal screens.)
  - That UI has four parts:
    - approval cards;
    - the [kiki client](../appendix-a-glossary.md#kiki-client), with its [thread sidebar](../appendix-a-glossary.md#thread-sidebar), [terminal view](../appendix-a-glossary.md#terminal-view), and [client bar](../appendix-a-glossary.md#client-bar);
    - the [v1.x](../appendix-a-glossary.md#v1-x-polish) [overlay TUI](../appendix-a-glossary.md#overlay-tui), opened inside the kiki client, or inline by bare [`kk`](../appendix-a-glossary.md#kk);
    - the optional v1.x [`ui` role pane](../appendix-a-glossary.md#ui-role-pane).
  - Each of these is a view. No command needs one of them to be open.
  - [PTYs](../appendix-a-glossary.md#ext-pty), terminal state, [scrollback](../appendix-a-glossary.md#ext-scrollback), and the layout of [panes](../appendix-a-glossary.md#ext-pane) and windows are [Rex](../appendix-a-glossary.md#rex)'s, and kiki does not build them again.
- A [WebSocket](../appendix-a-glossary.md#ext-websocket) client for Rex's control and data connections, in [`kkd`](../appendix-a-glossary.md#kkd) and in `kk`. The library is decided by the implementer at first build.
- A terminal emulator library embedded in `kk`, for the kiki client. The library is decided by the implementer at first build. The first-paint (first-screen) [acceptance gate](../appendix-a-glossary.md#acceptance-gate) in [Terminal runtime](terminal-runtime.md#what-exists-what-kiki-builds-what-is-unproven) affects the choice.
- `clap` for [CLI](../appendix-a-glossary.md#ext-cli) parsing (reading command-line arguments).

## The Bun/TypeScript bootstrap

The repo is currently bootstrapped as a [Bun](../appendix-a-glossary.md#ext-bun) + TypeScript project (`package.json`, `tsconfig.json`, `index.ts` placeholder). Implementation will be [Rust](../appendix-a-glossary.md#ext-rust), per the original architectural decision. The Bun bootstrap is a placeholder until implementation of [`kkd`](../appendix-a-glossary.md#kkd) begins.
