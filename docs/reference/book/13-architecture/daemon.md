# Daemon

[`kkd`](../appendix-a-glossary.md#kkd) is kiki's [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>): a program that runs in the background. There is a single `kkd` per user. A [repository](../appendix-a-glossary.md#ext-repository) joins only when the user opts in with [`kk init`](../09-commands.md#kk-init).

`kkd` is a coordinator, not a terminal host. That means:

- one user-scoped daemon, serving many [threads](../appendix-a-glossary.md#thread);
- thin [clients](../appendix-a-glossary.md#ext-client-server) (programs that ask the daemon to do the work) that talk to it over stable IPC (inter-process communication, the way programs on one machine talk to each other);
- no ownership of what is drawn inside a [pane](../appendix-a-glossary.md#ext-pane).

Terminals live in a separate, [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). ([Rex](../appendix-a-glossary.md#rex) is the [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer) kiki uses.) `kkd` starts that server, verifies it, and observes it. `kkd` never trusts it as an authority: what the server says cannot, by itself, justify an action.

[Terminal runtime](terminal-runtime.md) defines that boundary. This chapter covers the daemon's side of it.

## Lifecycle

- **One [`kkd`](../appendix-a-glossary.md#kkd) per user.**
- **First-run bootstrap.** `kkd` is installed and started as a per-user service. A service is a background program that the operating system ([OS](../appendix-a-glossary.md#ext-os)) starts and restarts. There are two ways in:
  - In a terminal, the first [`kk`](../appendix-a-glossary.md#kk) invocation asks whether to install `kkd`, and installs and starts it on a yes.
  - [`kk daemon install`](../09-commands.md#kk-daemon-install) does the same without asking. This is the path for a script and for a machine with no human. Without a terminal, `kk` never prompts. If `kkd` is not installed, `kk` fails with exit code 5 and names `kk daemon install`. See [exit codes](../09-commands.md#exit-codes).
  - Install creates the [Admin bootstrap credential](../appendix-a-glossary.md#bootstrap-admin-credential) and prints its path. `kk` never loads that [credential](../appendix-a-glossary.md#ext-credential) by itself afterward.
  - On macOS the service is a [launchd](https://en.wikipedia.org/wiki/Launchd) user agent (launchd's name for a per-user service, not an AI agent). On Linux it is a [systemd](https://en.wikipedia.org/wiki/Systemd) user unit.
  - `kk` never [forks](../appendix-a-glossary.md#ext-fork) `kkd` from the invoking terminal. That is, `kk` never starts `kkd` as a child of that terminal.
  - So `kkd`, and the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server) it starts, run outside the terminal application's own job (its group of processes) and [process tree](../appendix-a-glossary.md#ext-child-process). Quitting the terminal application ends neither them nor any agent.
  - The server is not a child inside `kkd`'s own service unit either. `kkd` asks the [service manager](../appendix-a-glossary.md#ext-service-manager) to start it as a separate unit: a separate launchd job on macOS, and a separate transient systemd user unit on Linux. ("Transient" means created at run time, with no unit file on disk.)
  - So a `kkd` crash, restart, or upgrade does not stop the server or any agent. This is a proof gate: a test must pass before kiki relies on the claim. The test kills `kkd` under each real service manager and checks that the server and the agents keep running. See [Terminal runtime](terminal-runtime.md#starting-and-addressing-the-server).
  - No step here needs a desktop session, an attached [kiki client](../appendix-a-glossary.md#kiki-client), or a [Rex app](../appendix-a-glossary.md#rex-app). kiki is [headless](../appendix-a-glossary.md#headless): `kkd` and the server run the same way on a machine that nobody is logged in to at a screen.
  - On macOS reached over Secure Shell ([SSH](../appendix-a-glossary.md#ext-ssh)) with no graphical login, the per-user graphical launchd domain does not exist. (A domain is launchd's grouping of services.) `kk daemon install` then installs `kkd`, and `kkd` starts the server job, in launchd's per-user domain that is not tied to a graphical login. This is an unproven gate: the survival test above must pass in that domain before the mode is supported.
  - State files in `~/.config/kiki/` are created with mode [`0700`](../appendix-a-glossary.md#ext-file-permissions). The [gRPC](https://grpc.io/) [socket](../appendix-a-glossary.md#ext-unix-socket) and credential files are mode `0600`. (These are [Unix file permissions](https://en.wikipedia.org/wiki/File-system_permissions). Both modes give access to the owning user only.)
- **No service manager.** Many containers and continuous-integration ([CI](../appendix-a-glossary.md#ext-ci)) runners have no per-user service manager. There the operator (the person who runs that machine) runs [`kkd --foreground`](../09-commands.md#hosts-with-no-user-service-manager). It runs under whatever supervisor (a program that starts and restarts other programs) they already use.
  - `kkd --foreground` stays attached to the process that started it and logs to [standard error](../appendix-a-glossary.md#ext-standard-streams). It installs nothing.
  - On first start it creates the state directory and the Admin bootstrap credential if they are absent, and logs the credential's path.
  - `kk` never starts `kkd` in this mode. If `kkd` is not running, `kk` fails with exit code 5.
  - With no service manager to ask, `kkd` starts the Rex server as a detached process in its own [OS session](../appendix-a-glossary.md#ext-session). The server is then not a member of `kkd`'s session or [process group](https://en.wikipedia.org/wiki/Process_group).
  - The same survival proof is a gate for this mode: the test kills `kkd` under the supervisor and checks that the server and the agents keep running. If a supervisor also stops the server or agents when restarting the [daemon](../appendix-a-glossary.md#ext-daemon), that configuration fails the gate. A separate OS session alone does not prove survival. A platform mode that fails the gate is unsupported. This gate is unproven.
  - The operator's supervisor is what restarts `kkd`. If nothing restarts it, the server and the agents keep running, and commands that need the daemon fail with exit code 5 until `kkd` is back.
- **Reboot survival.** The service manager (launchd or systemd) restarts `kkd` after a crash, logout, or reboot. In the `kkd --foreground` mode, the operator's supervisor does this instead.
  - Recovery on restart reads sqlite ([SQLite](https://www.sqlite.org/), kiki's database). Threads survive crashes and reboots.
  - Agent [processes](../appendix-a-glossary.md#ext-process) do not survive a reboot. Their [threads](../appendix-a-glossary.md#thread) read [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) (kiki cannot find the thread's terminal) afterwards.
  - After a reboot or a login, the service manager does not start the Rex server unit by itself. `kkd` starts it on demand, the next time a command needs the server. See [Terminal runtime](terminal-runtime.md#starting-and-addressing-the-server).
- **Components.** Each thread has its own `ThreadController` actor. (An actor is a small independent worker inside the daemon.)
  - A `ThreadController` supervises the thread's [durable](../appendix-a-glossary.md#ext-durable) lifecycle [sagas](../appendix-a-glossary.md#saga). A saga is a multi-step operation that records each step so it can recover after a crash.
  - A `ThreadController` dies only after its thread is closed or destroyed coherently (with every step accounted for).
  - Cross-cutting components serve the whole daemon. They include:
    - the [op-log watcher](../appendix-a-glossary.md#op-log-watcher), which watches for new jj [operations](../appendix-a-glossary.md#ext-operation);
    - the [cascade](../appendix-a-glossary.md#cascade-reconciliation) orchestrator, which runs updates from a parent thread to its children;
    - the [projection](../appendix-a-glossary.md#projection) reconciler, which compares kiki's records with the real workspaces, bookmarks, and terminals;
    - the terminal runtime [adapter](../appendix-a-glossary.md#ext-adapter), which talks to the Rex server;
    - the process supervisor ([`ProcessSupervisor`](terminal-runtime.md#processsupervisor)), which checks and stops processes; and
    - the approval broker, which issues approvals. It holds the [automation policy](../appendix-a-glossary.md#automation-policy) evaluator; see [The automation policy](#the-automation-policy).
  - AI and GitHub workers join later with their [v1.x](../appendix-a-glossary.md#v1-x-polish) features.

## What the daemon owns

- **All gRPC behavior.** [gRPC](https://grpc.io/) is the [remote procedure call](https://en.wikipedia.org/wiki/Remote_procedure_call) system that clients use to ask [`kkd`](../appendix-a-glossary.md#kkd) to do things.
  - Every call goes through [`AuthEnforcer`](grpc.md#transport), the component that checks [credentials](../appendix-a-glossary.md#ext-credential).
  - A [consequential operation](../appendix-a-glossary.md#consequential-operation) claims its [`HumanApproval`](../04-authority.md#humanapproval) [atomically](../appendix-a-glossary.md#ext-atomic) (in one indivisible step) while it creates the [durable](../appendix-a-glossary.md#ext-durable) operation journal. That [approval](../appendix-a-glossary.md#human-approval) is bound to the method, the target, the argument, and the rendered plan.
  - A [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) for the same plan satisfies the same requirement and is claimed the same way. It is the one-shot approval (usable one time) that `kkd` issues when the active [automation policy](../appendix-a-glossary.md#automation-policy) allows the plan. [Authority](../04-authority.md#policyapproval) owns that rule and its exceptions.
  - The operation then consumes the approval when that exact plan completes.
  - Every call that arrives and can be parsed (read as a valid message) produces exactly one [SQLite](../appendix-a-glossary.md#ext-sqlite) [audit row](../appendix-a-glossary.md#ext-audit-log). The row goes in the target repo database when the repo resolves. Otherwise it goes in the user database.
- **Durable [sagas](../appendix-a-glossary.md#saga)** for creation, [checkpoint](../appendix-a-glossary.md#checkpoint-placement), close, reopen, and repair. A terminal restart ([`restart-terminal`](../appendix-a-glossary.md#restart-terminal)) is one of these: a journaled lifecycle operation with its own step list.
  - The managed [workspace](../appendix-a-glossary.md#workspace)'s exact `@` is persisted (saved) as the live [thread head](../appendix-a-glossary.md#thread-head). (`@` is [jj](https://docs.jj-vcs.dev/latest/)'s name for a workspace's [working-copy commit](https://docs.jj-vcs.dev/latest/glossary/).)
  - [Bookmarks](../appendix-a-glossary.md#bookmark) are explicit checkpoints.
- **The cascade [state machine](https://en.wikipedia.org/wiki/Finite-state_machine).** The [cascade](../appendix-a-glossary.md#cascade-reconciliation) carries a parent [thread](../appendix-a-glossary.md#thread)'s changes to the threads that follow it. The state machine does these things:
  - It classifies observed jj transitions into [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite), [`ParentAdvance`](../appendix-a-glossary.md#parentadvance), `AlreadyAligned`, or [`TopologyDiverged`](../appendix-a-glossary.md#topologydiverged).
  - It validates a strict linear [owned stack](../appendix-a-glossary.md#owned-stack).
  - It saves rows in [`sync_intents`](schema.md#metadata-and-cascade), each pinned to an exact [base transition](../appendix-a-glossary.md#base-transition). (See [`sync_intent`](../appendix-a-glossary.md#sync-intent).)
  - It binds a [barrier](../appendix-a-glossary.md#delivery-barrier) (a durable "block this batch" record) to a [parallel tool batch](../appendix-a-glossary.md#tool-batch) before it changes anything. It writes the thread's [barrier marker](../appendix-a-glossary.md#barrier-marker) before that.
  - It owns the [soft-batch](../appendix-a-glossary.md#softbatch-delivery-proof) or [restart-startup](../appendix-a-glossary.md#restartstartup-delivery-proof) delivery proof until the delivery is acknowledged. Each proof shows that the agent received the update.
- **The `PassThrough` [cache](../appendix-a-glossary.md#ext-cache).** When no work is pending, `kkd` admits (lets through) the first call of a tool batch. It remembers that [`PassThrough`](../appendix-a-glossary.md#batch-admission) decision, so every other call in the batch gets the same answer.
  - `kkd` keeps this cache in memory only, keyed by [incarnation](../appendix-a-glossary.md#incarnation) and batch.
  - [`kk-hook`](../appendix-a-glossary.md#kk-hook) keeps nothing. It is a [stateless](../appendix-a-glossary.md#ext-stateless) client that makes one call and exits. There is no separate hook-side process.
  - After a `kkd` restart the cache is gone. See [Failure model](#failure-model) for the rule that covers this.
  - `kkd`, not the [hook](../appendix-a-glossary.md#ext-hook), performs any [hard pause](../appendix-a-glossary.md#hard-pause) and any replacement of an incarnation.
- **[Locks](../appendix-a-glossary.md#ext-lock).** `kkd` holds two kinds of lock. [Invariants](../02-invariants.md#locks-and-their-order) defines them.
  - The per-thread [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock) guards one thread's reconciliation (bringing its files in step with its parent). The [lifecycle lock](../appendix-a-glossary.md#lifecycle-lock) is that same thread lock, held for the whole length of a lifecycle operation such as a close. It is not a second lock.
  - The per-repo [repo jj lock](../appendix-a-glossary.md#repo-jj-lock) is held around two kinds of step. One is every unpinned [working-copy](../appendix-a-glossary.md#ext-working-copy) command, a jj command that does not name an exact [operation](../appendix-a-glossary.md#ext-operation). The other is every [operation-head integration](../appendix-a-glossary.md#deliberate-integration), a merge of jj's newest operations. `kkd` takes the lock before the [frontier](../appendix-a-glossary.md#operation-frontier) sample (its reading of those newest operations) that the step depends on. It keeps the lock until the re-sample. The lock is short and innermost (always taken last). It is never held across a wait.
  - The order is always the same: the parent thread's lock, then the child thread's lock, then the repo jj lock.
  - The human-invoked passthroughs (the body of `kk status` and the [overlay](../appendix-a-glossary.md#overlay-tui)'s diff for the caller's own thread) are run by [`kk`](../appendix-a-glossary.md#kk), not by `kkd`. They take none of `kkd`'s locks. See [Invariants](../02-invariants.md#operation-history-is-a-dag).
- **[Projection](../appendix-a-glossary.md#projection) reconciliation** for workspace records, paths, bookmarks, and [terminal bindings](../appendix-a-glossary.md#terminal-binding). Here, reconciliation means comparing kiki's records with the observed resources.
  - Only one kind of fix is automatic: a [unique, identity-preserving normalization](../03-threads.md#what-kiki-repairs-by-itself). That is, there is exactly one possible fix, and every identity stays the same.
  - Ambiguous changes become named [`kk repair`](../09-commands.md#kk-repair) plans.
- **The [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server).** `kkd` owns three things here:
  - the server's lifecycle and generated configuration;
  - provisioning (setting up) and closing [terminal groups](../appendix-a-glossary.md#terminal-group) through [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime);
  - one-way presentation publishing: `kkd` sends display text and reads nothing back.

  See [The dedicated Rex server](#the-dedicated-rex-server).

- **The kiki-client registry.** `kkd` keeps an in-memory list of the attached kiki clients and [relays](../appendix-a-glossary.md#ext-relay) focus requests to them. It is navigation state, never authority. See [The kiki-client registry and focus relay](#the-kiki-client-registry-and-focus-relay).

- **OS process proofs through [`ProcessSupervisor`](terminal-runtime.md#processsupervisor).** These cover process identity, [write-ahead](../appendix-a-glossary.md#ext-write-ahead) [freeze](../appendix-a-glossary.md#freeze), [verified resume](../appendix-a-glossary.md#verified-resume), termination with [verified exit](../appendix-a-glossary.md#verified-exit), the inventory of [workspace holders](../appendix-a-glossary.md#holder), and the [orphan](../appendix-a-glossary.md#orphan) scan.
  - A reply from the terminal runtime is never an input to these proofs, with one exception. It may be a source of root [process ids](../appendix-a-glossary.md#ext-process) (the ids of the first process in each pane). The supervisor re-reads those ids from the OS.
- **The [v1.x](../appendix-a-glossary.md#v1-x-polish) [transcript](../appendix-a-glossary.md#thread-transcript) JSONL tail.** ([JSONL](https://jsonlines.org/) is a file format with one [JSON](../appendix-a-glossary.md#ext-json) record per line. "Tail" means reading new lines as they are added.)
  - For each pair of thread and `session_id`, kiki saves an offset: how far into the file it has read. The offset advances atomically with the inserts into [`thread_messages`](schema.md#transcript). So the saved offset never disagrees with the inserted rows.
- **Op-log watching.** See [`op-log-watcher.md`](op-log-watcher.md).
- **[Auto-rename](../appendix-a-glossary.md#auto-rename) / [auto-describe](../appendix-a-glossary.md#auto-describe)** ownership and execution, when that v1.x feature ships.

## What the daemon does NOT own

- **Active-thread focus.** Which terminal a human is looking at belongs to each [kiki client](../appendix-a-glossary.md#kiki-client). Each client keeps its own view in its own process.
  - [`kk switch`](../09-commands.md#kk-switch) has two parts: a summary lookup in [`kkd`](../appendix-a-glossary.md#kkd), and a [caller-local focus](../appendix-a-glossary.md#caller-local-focus) request that [`kk`](../appendix-a-glossary.md#kk) makes through [`TerminalClient`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor).
  - `kk switch` mutates (changes) no terminal and needs no [`HumanApproval`](../appendix-a-glossary.md#human-approval). There is no mutating [`Switch`](grpc.md#switch-and-attach) [RPC](../appendix-a-glossary.md#ext-rpc). `kkd` only [relays](../appendix-a-glossary.md#ext-relay) the request to the kiki client that should move, and that client moves itself.
  - Nothing in `kkd` waits for a viewer. The server may have zero attached clients, and every lifecycle step and safety proof runs the same way.
  - `kkd` never calls [Rex](../appendix-a-glossary.md#rex)'s shared focus methods, such as `session.focus_window` and `session.focus_block`. It never moves a [Rex app](../appendix-a-glossary.md#rex-app).
  - There is no ambient operational [Admin](../04-authority.md#admin) authority. That is, no caller has standing admin power just by running.
  - Caller-local focus needs no feature from Rex. When `kkd` cannot tell which client asked, `kk switch` fails with [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient). Only the explicit `kk switch --all-clients` asks every attached kiki client to move.
- **The terminal.** Rex owns [PTYs](../appendix-a-glossary.md#ext-pty) ([pseudoterminals](https://en.wikipedia.org/wiki/Pseudoterminal)), each terminal's screen state and [scrollback](../appendix-a-glossary.md#ext-scrollback), and the layout of [Rex sessions](../appendix-a-glossary.md#rex-session). The kiki client, part of `kk`, draws the terminals, the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [overlay](../appendix-a-glossary.md#overlay-tui), [toasts](../appendix-a-glossary.md#toast), and approval cards, and sends input.
  - `kkd` provisions and closes [terminal groups](../appendix-a-glossary.md#terminal-group). It publishes the [runtime label](../appendix-a-glossary.md#runtime-label) through Rex's `rex.control.v1` [API](../appendix-a-glossary.md#ext-api).
  - `kkd` does not multiplex (run many terminals as one) or render (draw). It does not read a decision back out of anything Rex or a viewer displays.
  - `kkd` uses none of Rex's [Lua](https://www.lua.org/) scripts, block plugins, `rex skill`, [Tailscale](../appendix-a-glossary.md#ext-tailscale) support, or `rex hosts`.
- **[jj](../appendix-a-glossary.md#ext-jj) [revisions](../appendix-a-glossary.md#ext-revision).** `jj` owns revisions.
  - `kkd` reacts to op-log events and issues [porcelain](../appendix-a-glossary.md#porcelain) (user-friendly commands built on jj) that knows about threads. The op log is jj's [operation log](https://docs.jj-vcs.dev/latest/operation-log/), its record of every change to the repository.
  - Users can run `jj` directly at any time. `kkd` reacts to whatever it sees.

## Context discovery

When a command runs, kiki has to answer "Which thread am I in?". `ContextDiscovery` resolves this, in this order:

1. **An explicit [CLI](../appendix-a-glossary.md#ext-cli) target** selects the [thread](../appendix-a-glossary.md#thread) the command acts on. Skip this step when resolving the caller and choosing its [credential](../appendix-a-glossary.md#ext-credential).
2. **`KIKI_THREAD_ID` in the environment.** This is an [environment variable](https://en.wikipedia.org/wiki/Environment_variable). The [pane launcher](../appendix-a-glossary.md#pane-launcher) sets it when it starts the program of a [role pane](../appendix-a-glossary.md#role-pane). [Rex](../appendix-a-glossary.md#rex) has no per-terminal environment option, so a [pane](../appendix-a-glossary.md#ext-pane) the user opens does not have it.
3. **[Rex block](../appendix-a-glossary.md#rex-session) identity.** A block is Rex's word for one terminal. This step applies when the caller's environment has `REX_BLOCK`. Rex sets that variable, the id of the terminal's block, for every program it starts ([measured](terminal-runtime.md)).
   - [`kk`](../appendix-a-glossary.md#kk) sends the caller's `REX_BLOCK` to [`kkd`](../appendix-a-glossary.md#kkd).
   - `kkd` looks the block up on the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server), under the current [`server_instance_id`](../appendix-a-glossary.md#server-instance). It finds the Rex session that holds the block, and looks for that session among the current [bindings](../appendix-a-glossary.md#terminal-binding).
   - `kkd` accepts the result only after a check. It reads the CLI connection's [peer credentials](https://man7.org/linux/man-pages/man7/unix.7.html) (what the OS reports about the calling program). With them it verifies that the calling process is a [descendant](../appendix-a-glossary.md#ext-child-process) or [OS-session](../appendix-a-glossary.md#ext-session) member of that block's `child` process. Rex's `terminal.process` must report that `child` process, and the OS must confirm it.
   - This is how a pane the user opened natively resolves to its thread.
   - A `REX_BLOCK` value from any other Rex server names no block on the dedicated server, or fails the check. It is ignored.
   - A block can be moved to another Rex session while its id stays the same. `kkd` resolves the block's location from a fresh observation, never from the caller's environment. A moved role pane raises [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved); see [Terminal runtime](terminal-runtime.md#moved-windows).
4. **The current [working directory](https://en.wikipedia.org/wiki/Working_directory).**

**Callers outside Rex.** A script, a [continuous-integration (CI)](../appendix-a-glossary.md#ext-ci) job, or a human in a plain [SSH](../appendix-a-glossary.md#ext-ssh) session has no `REX_BLOCK` at all. An argument can locate the target. The working directory can locate the caller. Naming a target never loads its credential. Discovery never needs an attached client.

**[Agents](../appendix-a-glossary.md#ext-agent).** A managed [harness](../appendix-a-glossary.md#harness) is started with every `REX_*` variable removed and with `KIKI_THREAD_ID` kept. So an agent's [tool call](../appendix-a-glossary.md#ext-tool-call) resolves through step 2, never through step 3.

**The [overlay](../appendix-a-glossary.md#overlay-tui) inside a [kiki client](../appendix-a-glossary.md#kiki-client).** The overlay runs in the kiki client's own `kk` process, not in a pane. It has no `REX_BLOCK` of its own to read, and it needs none: the client knows which thread and pane it is showing.

- `kkd` uses that view only as a locator (a way to find the target) for read-only and navigation commands.
- A mutation (a change to something) invoked from the overlay still needs the thread credential and, where required, an approval.

**Environment text is a locator, not authority.**

- Rex ids never authorize anything and never substitute for a credential.
- A ref (a Rex id) **may** locate the thread the caller is in when two things are true. It was observed under the current server instance, and it matches a current binding. After that, the thread's own credential is what authorizes.
- A Rex id that matches no current binding on the current instance finds no thread. Discovery moves on to the next step.

## The dedicated Rex server

[`kkd`](../appendix-a-glossary.md#kkd) owns one Rex server per user. Four things separate it from the user's own Rex server: a separate server process, socket, state directory, and configuration file. [Rex](../appendix-a-glossary.md#rex) can move all of its state to a directory the caller names, so kiki shares no directory with the user's other Rex use. `kkd` never reads or changes the user's own Rex configuration, saved state, or terminals.

Facts about Rex below are marked **measured**, **server document**, or **manual**. [Terminal runtime](terminal-runtime.md) defines those labels.

- **Address.** The server is addressed by its socket, `<rex_dir>/server.sock`. The directory comes from [`[paths] rex_dir`](../11-configuration.md#path-keys), and its default is `<user_state_dir>/rex/`. Rex needs no session name.
  - A [Unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket) path may be only so long: 104 bytes on macOS. A Rex server given a longer path exits with an error (measured).
  - So, before starting anything, `kkd` checks that the path fits the platform's limit. If it does not, `kkd` fails with an error that names the limit.
- **Generate.** Kiki's [generated configuration file](../11-configuration.md#the-generated-rex-configuration-file) is `<rex_dir>/init.lua`. ([Lua](https://www.lua.org/) is the small scripting language Rex uses for its configuration.)
  - `kkd` regenerates the file immediately before every server start. Hand edits are overwritten.
  - In v1 the file is empty apart from a comment. It defines no [key bindings](../appendix-a-glossary.md#ext-keybinding), no actions, and no resume trust rules (rules that say which programs Rex may start again). So Rex never relaunches a program on kiki's server.
  - Restore is turned off by a command-line flag, not by this file. So a damaged file cannot turn restore back on.
- **Start.** Only `kkd` starts the server. It runs the executable named by [`[terminal] rex_bin`](../11-configuration.md#terminal-keys) like this:

  ```
  rex --autostart=false server run
      --listen unix://<rex_dir>/server.sock
      --state-dir <rex_dir>/state
      --config <rex_dir>/init.lua
      --restore=false
      --max-sessions 0 --max-blocks 0
  ```

  - `rex_bin` defaults to `rex` on the `PATH` that `kkd` builds for the server. On macOS, if that is absent, `kkd` uses the copy inside `/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/`.
  - Kiki never uses Rex's autostart (Rex starting a server by itself), `rex server start`, or `rex server install`. Every `rex` command kiki runs passes `--autostart=false`.
  - `--restore=false` makes the server save nothing and restart empty (measured).
  - `kkd` starts the server as its own [service-manager](../appendix-a-glossary.md#ext-service-manager) unit, not as a child inside `kkd`'s unit. That is a separate [launchd](../appendix-a-glossary.md#ext-launchd) job on macOS and a separate transient [systemd](../appendix-a-glossary.md#ext-systemd) user unit on Linux. The server must outlive `kkd`.
  - Under `kkd --foreground`, with no service manager, `kkd` starts the server as a detached process in its own OS session. See [Lifecycle](#lifecycle).
  - The server starts with no client attached and needs none. A client attaches only when a person runs [`kk attach`](../09-commands.md#kk-attach).
  - Before it [spawns](../appendix-a-glossary.md#ext-fork) the server, `kkd` writes a [`terminal_servers`](schema.md#tables) row in state `Starting`. It moves the row to `Open` once it has verified the server's identity. So a crash between the two is recoverable. On restart, `kkd` finds the `Starting` row. Then it either completes the row from the server it finds on the socket, or marks the start as failed.
  - Starting the server creates no [terminal group](../appendix-a-glossary.md#terminal-group) and starts no [agent](../appendix-a-glossary.md#ext-agent).

- **Environment.** Rex has no option to set [environment variables](../appendix-a-glossary.md#ext-environment-variable) for one terminal. Every program in every [pane](../appendix-a-glossary.md#ext-pane) inherits the server's whole environment (measured). So `kkd` starts the server with an environment it builds on purpose.
  - That environment is the user's login baseline (the basic values set when the user logs in) of `HOME`, `USER`, `SHELL`, `PATH`, and locale. It is never the environment of whichever terminal happened to invoke [`kk`](../appendix-a-glossary.md#kk).
  - It holds no `REX_*` variable.
  - Kiki does not redirect `XDG_CONFIG_HOME` or `XDG_STATE_HOME`. (These [XDG base-directory](https://specifications.freedesktop.org/basedir-spec/latest/) variables tell programs where to keep configuration and state.) A redirected value would make [jj](../appendix-a-glossary.md#ext-jj), [git](../appendix-a-glossary.md#ext-git), [gh](../appendix-a-glossary.md#ext-gh), and every [shell](../appendix-a-glossary.md#ext-shell) in every [thread](../appendix-a-glossary.md#thread) read configuration from the wrong place.
  - Rex adds `REX_BLOCK` and `REX_BIN_DIR` to each program, and puts its own directory first on `PATH` (measured).
  - The [pane launcher](../appendix-a-glossary.md#pane-launcher) sets each [role pane](../appendix-a-glossary.md#role-pane)'s thread variables itself, when it starts the shell, the [`ui`](../appendix-a-glossary.md#ui-role-pane) process, or the [harness](../appendix-a-glossary.md#harness). For the `shell` and `ui` panes it also sets `REX_SERVER` to the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s address. The harness gets no `REX_*` variable.
- **Find.** `kkd` connects to `<rex_dir>/server.sock`.
  - A `terminal_servers` row is in one of four states: `Starting | Open | Unverified | Ended`. `kkd` recognises a server it started by the identity on its `Open` row.
  - If the server on the socket is one `kkd` did not start, the server is unverified. Its command-line flags are unknown, and it may be running with restore on.
  - `kkd` then ends the old row, which ends its [bindings](../appendix-a-glossary.md#terminal-binding) and raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing) for each affected thread. It records the new peer (the program at the other end of the socket) as `Unverified`.
  - `kkd` provisions nothing on an unverified server. The fix is the approved [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) plan, and after it [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) for each thread.
  - A [server instance](../appendix-a-glossary.md#server-instance) change where `kkd` itself started the new server, for example after a server crash, gets an `Open` row. Each thread then needs only `restart-terminal`.
  - A Rex server that is killed outright leaves its socket file behind (measured). A socket file that no process answers on is not a server. Before a start, `kkd` removes such a file from `<rex_dir>`, after it has checked that no process is listening on it.
  - `kk attach` asks `kkd` to make sure the server is running, through [`EnsureTerminalServer`](grpc.md#terminal-server). Then the [kiki client](../appendix-a-glossary.md#kiki-client) connects to the socket itself, as a Rex client. It never runs a `rex` command that could start a server.
- **Replace.** [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) is the one plan that stops a running dedicated server. It is user-scoped, not thread-scoped. It is applied with [`kk repair --server`](../09-commands.md#the-terminal-server-replace-terminal-server).
  - Stopping the server ends every program in it. So the plan lists every thread and every process that the replacement stops.
  - It needs a one-shot approval. Its plan always carries the [risk label](../appendix-a-glossary.md#risk-label) `server-wide`, so a policy rule allows it only if the rule accepts that label.
  - It stops the old server with [verified exit](../appendix-a-glossary.md#verified-exit) and ends its row, whether that row was `Open` or `Unverified`. Then it starts a new one through the start path above.
  - Afterwards the old instance's bindings have ended, and each affected thread reads `TerminalMissing`. The server replacement starts no agent. Each thread is brought back with `restart-terminal`.
- **Changed settings.** `[terminal] rex_bin` and `[paths] rex_dir` decide which server `kkd` runs. Both can be set [only in the user's configuration file](../11-configuration.md#keys-that-only-the-user-config-file-can-set). If one of them changes while a server instance is open, `kkd` does not start a second server.
  - It keeps the old server.
  - It reports that a change is pending.
  - It requires `replace-terminal-server` before the new value takes effect.
- **Verify.** Kiki pins a supported range of Rex versions and a supported range of control [API](../appendix-a-glossary.md#ext-api) revisions. The candidate is `0.1.0-preview.25`, API revision 24.
  - On every connection `kkd` sends its pinned revision in the `hello` message. It then checks `server.version` and the revision the server agreed to in its `welcome` reply.
  - An unsupported server is not used. Terminal lifecycle operations fail with an error that names the version found and the version required. Nothing is corrupted, and existing threads keep their recorded state.
  - The [adapter](../appendix-a-glossary.md#ext-adapter) works out [`RuntimeCapabilities`](terminal-runtime.md#terminalruntime) (the list of features kiki may use) from the agreed API revision and the method list the server reports (`help.all`).
  - Rex accepts unknown request parameters with no error (measured). So `kkd` never probes for a feature by sending it.
  - Rex is closed source and in preview. Every measured claim must be measured again when the pinned version changes.
- **Identify.** On every connection, `kkd` reads two things: Rex's `server.status`, and the socket peer's process identity `(pid, start_time)` from the OS. (The peer is the program at the other end of the socket.) (A pid is a [process id](https://en.wikipedia.org/wiki/Process_identifier), the number the OS gives a running program.)
  - `server.status` reports an `instance_id` that changes on every restart, and the server's own `pid` (measured).
  - The `server_instance_id` is that `instance_id`. `kkd` accepts it only when the socket peer is the process `kkd` started and `server.status.pid` equals that pid.
  - Every recorded [Rex session](../appendix-a-glossary.md#rex-session), window, and block id is stored with the instance it was read under. The id is meaningless under any other instance.
  - A pane's root process (the first process in it) is trusted only if its parent is the current server process.
- **Observe.** `kkd` holds one control connection. It calls `session.bootstrap`, attaches to each bound Rex session, subscribes to [events](../appendix-a-glossary.md#ext-event-stream), and then takes a snapshot. (Here a snapshot is a full reading of what is on the server. It is not a jj snapshot.)
  - An event only tells `kkd` to look again. What `kkd` believes comes from the snapshot.
  - A snapshot is `session.list`, then `session.view` and `session.list_blocks` for each Rex session, then `terminal.process` for each block.
  - A snapshot is not [atomic](../appendix-a-glossary.md#ext-atomic) (not taken at one single instant). Every pid in it is re-read from the OS before it is trusted.
- **Publish.** `kkd` publishes the [runtime label](../appendix-a-glossary.md#runtime-label) only to a terminal group with a current binding.
  - A [remnant](../appendix-a-glossary.md#remnant-container) or [unbound container](../appendix-a-glossary.md#unbound-container) keeps whatever label it has. It receives nothing from kiki.
  - The label is for people who look at the server through a [Rex app](../appendix-a-glossary.md#rex-app). Nothing depends on it being seen, or on any client being attached to see it.

### The kiki-client registry and focus relay

Each [kiki client](../appendix-a-glossary.md#kiki-client) registers with [`kkd`](../appendix-a-glossary.md#kkd) over [gRPC](../appendix-a-glossary.md#ext-grpc) through [`AttachClient`](grpc.md#switch-and-attach). This is a stream (a connection that stays open and carries many messages) that the client keeps open while it runs. On it the client reports which [pane](../appendix-a-glossary.md#ext-pane) it is focused on.

- **The registry is in memory only.** `kkd` writes none of it to [SQLite](../appendix-a-glossary.md#ext-sqlite). After a `kkd` restart it is empty until each client registers again.
- **It is navigation state, never authority.** No lifecycle step, safety proof, or authorization check reads it. With zero clients registered, everything else in `kkd` runs the same way.
- **Resolving the caller.** For a [caller-local focus](../appendix-a-glossary.md#caller-local-focus) request, `kkd` resolves which client asked:
  1. A command issued inside a kiki client is that client.
  2. A command typed in a pane names its block through `REX_BLOCK`. `kkd` verifies the block as [Context discovery](#context-discovery) does. The caller is the one registered client focused on that block.
  3. With zero such clients, or more than one, the result is [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient). `kkd` moves no one, and [`kk switch`](../09-commands.md#kk-switch) exits with [code 4](../09-commands.md#exit-codes).
- **Relaying.** `kkd` [relays](../appendix-a-glossary.md#ext-relay) the request to the resolved client with `RequestFocus`. The client moves itself. `kk switch --all-clients` asks every registered client.
- **What `kkd` never does.** It never calls [Rex](../appendix-a-glossary.md#rex)'s shared focus methods, and it never moves a [Rex app](../appendix-a-glossary.md#rex-app).

See [Caller-local focus](terminal-runtime.md#caller-local-focus).

### Runtime reconciliation

[`kkd`](../appendix-a-glossary.md#kkd) resyncs after each of these:

- [daemon](../appendix-a-glossary.md#ext-daemon) start;
- a reconnect;
- any connection error;
- a changed [`server_instance_id`](../appendix-a-glossary.md#server-instance).

To resync, `kkd` subscribes to events again, takes a fresh [snapshot of the server](#the-dedicated-rex-server), reconciles every [terminal binding](../appendix-a-glossary.md#terminal-binding), and publishes the [runtime label](../appendix-a-glossary.md#runtime-label) again.

Reconciliation compares each binding's recorded handles (the Rex ids kiki saved) and [launcher](../appendix-a-glossary.md#pane-launcher) process identities with the snapshot and with the OS.

- A terminal change that an unfinished [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal) expected belongs to that journal.
- Every other difference becomes a [projection issue](../appendix-a-glossary.md#projection-issue) under the rules in [Threads](../03-threads.md#projection-divergence-and-repair).

`kkd` rebuilds no record from [Rex](../appendix-a-glossary.md#rex)'s events or labels.

### Orphan scan

A [process](../appendix-a-glossary.md#ext-process) can outlive its [pane](../appendix-a-glossary.md#ext-pane), its [terminal group](../appendix-a-glossary.md#terminal-group), and the terminal server. [`kkd`](../appendix-a-glossary.md#kkd) asks [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) which recorded process identities are still alive, and whether a harness remnant is left under a live `agent` [launcher](../appendix-a-glossary.md#pane-launcher). It asks at these times:

- at [daemon](../appendix-a-glossary.md#ext-daemon) start, before any [thread](../appendix-a-glossary.md#thread) is reported [`Active`](../appendix-a-glossary.md#thread-lifecycle-states);
- whenever the [`server_instance_id`](../appendix-a-glossary.md#server-instance) changes;
- before it sets up a replacement terminal group;
- before it activates the [launch gate](../appendix-a-glossary.md#launch-gate) (kiki's permission to start) for a replacement [incarnation](../appendix-a-glossary.md#incarnation);
- before any step that forgets or deletes a [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace), together with the [holder scan](../appendix-a-glossary.md#holder).

[`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) is a standing [projection issue](../appendix-a-glossary.md#projection-issue) with exactly two causes:

- a **survivor**: a recorded process identity that is alive with no current [binding](../appendix-a-glossary.md#terminal-binding), and that is not a member of a container on the current server instance. (Here a container is a [Rex session](../appendix-a-glossary.md#rex-session) and what is in it.)
- a **[harness remnant](../appendix-a-glossary.md#harness-remnant)**: any [descendant](../appendix-a-glossary.md#ext-child-process) of a live `agent` launcher, other than the launcher itself, while no incarnation is live. A remnant need not have been recorded before. Before a replacement incarnation's gate is activated, kiki takes an inventory rooted at the `agent` launcher. That inventory **must** show no process other than the launcher itself in its descendant, [session](../appendix-a-glossary.md#ext-session), and [process-group](https://en.wikipedia.org/wiki/Process_group) sets. A tool process that the retired [harness](../appendix-a-glossary.md#harness) started, and that is still running, is a remnant.

While the issue is unresolved, it blocks replacement, [materialization](../appendix-a-glossary.md#materialization), and deletion in that workspace. `kkd` activates no gate, provisions no replacement terminal group, materializes nothing, and deletes nothing.

The plan that resolves the issue is [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans). It needs a one-shot approval.

- For a remnant, it runs [freeze](../appendix-a-glossary.md#freeze) discovery, which starts from the launcher and finds and stops the processes that belong to it. For a survivor, it uses the recorded identities.
- It records `FreezeDiscovery` rows in [`process_records`](schema.md#terminals-and-processes) under the approval.
- It terminates those processes with [verified exit](../appendix-a-glossary.md#verified-exit).

A process that is a pane member of a container on the current instance is a terminal member, not an [orphan](../appendix-a-glossary.md#orphan), except a harness remnant under a live `agent` launcher. That includes a member of an [unbound container](../appendix-a-glossary.md#unbound-container), which is a terminal container on the current instance with no current binding. One example is a group whose `agent` launcher died while the group itself survived. The [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) and `close-without-terminal` plans remove those containers and their processes.

**Unrecorded holders.** An **unrecorded** same-[UID](../appendix-a-glossary.md#ext-uid) process that holds the workspace is not a standing issue. ("Same-UID" means running as the same user.) It never blocks an `Active` thread's boundaries.

- It matters only to an operation that deletes the workspace: close, destroy, [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal), and the cleanup of a failed create or reopen.
- There it makes the scan's result `Unknown`, unless the approved plan names that exact holder identity as accepted. The caller names it with `--accept-holder <pid>`. One example is an editor left open. (See [accepted holder](../appendix-a-glossary.md#accepted-holder).)
- A plan that accepts such a holder carries the [risk label](../appendix-a-glossary.md#risk-label) `outside-holders`. With no human, only a policy rule that accepts that label can approve it.
- A holder the plan does not name is [drift](../appendix-a-glossary.md#drift) (a difference from the approved plan).
- The holder scan excludes `kkd`, its own child processes, and the invoking [`kk`](../appendix-a-glossary.md#kk) process.
- Every `Unknown` result reports each offending pid, its command line, and the step that clears it.
- Processes running as another user are invisible to the scan. Kiki says so and claims nothing about them.
- A listed process that is stopped by a debugger (a tool that pauses a program to inspect it) makes the result `Unknown`.

**Termination.** `kkd` terminates only identities it recorded. It does so only after it has stopped them and re-read their identity. On a mismatch, it lets that process continue and treats it as unknown.

Where the OS offers a process handle, such as a [pidfd](https://man7.org/linux/man-pages/man2/pidfd_open.2.html), `kkd` [signals](<https://en.wikipedia.org/wiki/Signal_(IPC)>) through the handle rather than a bare pid. A handle keeps pointing at the same process even if its pid is reused.

## The automation policy

The [automation policy](../appendix-a-glossary.md#automation-policy) is the set of rules that lets a plan run with no human confirming it. [Authority](../04-authority.md#automation-policy) owns its meaning. This section says where it lives in the [daemon](../appendix-a-glossary.md#ext-daemon).

- **The evaluator.** The policy evaluator is pure logic (code that only computes an answer from its inputs) in [`kiki-core`](crates.md#why-four-crates). It takes a [canonical](../appendix-a-glossary.md#ext-canonical) policy (the policy in its one standard form) and one request, and it returns a [`PolicyDecision`](../appendix-a-glossary.md#policy-decision): `Allowed{rule}`, `RequireHuman{rule}`, or `NoMatch`. It opens no file and reads no database. See [Crate layout](crates.md#where-each-named-module-lives).
- **Who calls it.** Only the approval broker calls it, and only inside [`BeginApproval`](../appendix-a-glossary.md#beginapproval). The broker supplies these inputs:
  - the [principal](../appendix-a-glossary.md#ext-principal) (who is asking), which it works out from the caller's [credential](../appendix-a-glossary.md#ext-credential) and, for a [thread](../appendix-a-glossary.md#thread) caller, from the [follows](../appendix-a-glossary.md#follows) graph;
  - the repo;
  - the operation name; and
  - the plan’s [risk labels](../appendix-a-glossary.md#risk-label), which the [preflight](../appendix-a-glossary.md#preflight) computed. For a [consent](../appendix-a-glossary.md#provider-egress-consent) plan the broker also supplies the normalized provider identity and current disclosure version.
- **What it replaces.** The policy replaces only the human's confirm step. It runs after the preflight and before nothing else changes. [Freeze](../appendix-a-glossary.md#freeze), [holder scans](../appendix-a-glossary.md#holder), the [final proof](../appendix-a-glossary.md#final-proof), and [verified exit](../appendix-a-glossary.md#verified-exit) run the same way under either kind of approval. A plan that a safety proof refuses is refused, whatever the policy says.
- **When the policy is loaded.** [`kkd`](../appendix-a-glossary.md#kkd) loads the active policy at three moments:
  - at daemon start, from the active row of [`automation_policies`](schema.md#tables) in the user database, before it serves any call;
  - when [`ApplyAutomationPolicy`](grpc.md#automation) [commits](../appendix-a-glossary.md#ext-transaction) (its database change becomes final), in the same step that makes the new row active; and
  - when `RevokeAutomationPolicy` commits, which leaves no policy loaded.
- **What is never loaded.** `kkd` never evaluates the [`[automation]` tables](../11-configuration.md#automation-keys) in the configuration file. Editing the file does nothing until [`kk automation apply`](../09-commands.md#kk-automation-apply) activates it. `ConfigLoader`, the part that reads configuration files, does not feed the evaluator.
- **A stored policy that cannot be read.** If the active row's text does not match its [digest](../appendix-a-glossary.md#ext-hash), or does not parse, `kkd` loads no policy. Every decision is then `NoMatch`, and [`kk automation status`](../09-commands.md#kk-automation-status) reports the fault. This is [failing closed](../appendix-a-glossary.md#fail-closed).
- **No policy.** With no active row, every decision is `NoMatch`. kiki then behaves as it did before automation existed: a human confirms at a foreground terminal, and a caller with no terminal fails with [exit code](../appendix-a-glossary.md#ext-exit-code) 3.
- **[Automation credentials](../appendix-a-glossary.md#automation-credential).** `kkd` stores each credential's hash in `automation_credentials` and writes the secret to `~/.config/kiki/automation/<name>.cred`, mode [`0600`](../appendix-a-glossary.md#ext-file-permissions). (Here a hash is a one-way code computed from the secret, so the database does not hold the secret itself.) That directory is outside every [managed workspace](../appendix-a-glossary.md#workspace). `kkd` never puts the secret in a [harness](../appendix-a-glossary.md#harness), a [hook](../appendix-a-glossary.md#ext-hook), or a [pane](../appendix-a-glossary.md#ext-pane) environment.
- **Activation is hygiene, not a boundary.** It is a good habit that prevents mistakes. It is not a wall that stops an attacker. Activation needs the enrolled [presenter](../appendix-a-glossary.md#approvalpresenter) (the registered program that shows approvals to a human) or the [Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential). That keeps an [agent](../appendix-a-glossary.md#ext-agent) from granting itself authority by editing a file. Like presenter enrollment, it works only under the cooperative same-[UID](../appendix-a-glossary.md#ext-uid) model, where programs run by the same user are trusted not to attack each other. It does not stop a malicious process that runs as the same user.

## Op attribution

"Op attribution" means marking which [jj](../appendix-a-glossary.md#ext-jj) [operations](https://docs.jj-vcs.dev/latest/operation-log/) kiki itself made.

jj offers no way to set an operation's description from the command line. So [`kkd`](../appendix-a-glossary.md#kkd) attributes its own operations in two ways:

- Each time kiki runs jj, it sets the user name and host name that jj records on the operation. Those settings mark the operation as kiki's.
- `kkd` records every [operation id](../appendix-a-glossary.md#ext-operation) the command wrote in [`op_attribution`](schema.md#metadata-and-cascade). One command may write several.

[Classification](../05-cascade.md#classification) still runs on every operation, kiki's own included. Attribution stops only one thing: an operation of kiki's own does not trigger the [cascade](../appendix-a-glossary.md#cascade-reconciliation) again.

The reconciliation handler that started the command compares the repository as the operations before and after show it. It records [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite) intents for any other [workspaces](../appendix-a-glossary.md#workspace) jj evolved.

## Failure model

This section lists what can go wrong and what kiki does about each case.

- **The [daemon](../appendix-a-glossary.md#ext-daemon) crashes.** In-flight [gRPC](../appendix-a-glossary.md#ext-grpc) calls fail, and clients reconnect.
  - [Cascade](../appendix-a-glossary.md#cascade-reconciliation) crash safety does not come from the daemon staying up.
  - It comes from [durable](../appendix-a-glossary.md#ext-durable) [intent](../appendix-a-glossary.md#sync-intent) and [barrier](../appendix-a-glossary.md#delivery-barrier) state. It also comes from order: the call `MarkDelivered(intent_id, incarnation_id, model_turn_id, tool_batch_id)` comes after [stdout](../appendix-a-glossary.md#ext-standard-streams) is written. See [Marking delivery](../05-cascade.md#marking-delivery).
- **The daemon restarts.** Op-log [catch-up](op-log-watcher.md#daemon-restart-catch-up) walks every operation that kiki has not processed yet. It starts from the observed [frontier](../appendix-a-glossary.md#operation-frontier) (jj's newest operations) and follows each operation to its parents, using parent links in a standard form. It processes them in [topological order](https://en.wikipedia.org/wiki/Topological_sorting) (parents before children).
  - It runs _before_ [JSONL](../appendix-a-glossary.md#ext-jsonl) [backfill](../appendix-a-glossary.md#backfill), so anchor lookups (finding the point in repo history that a message belongs to) see current operation and [workspace](../appendix-a-glossary.md#workspace) history.
- **The [service manager](../appendix-a-glossary.md#ext-service-manager) restarts [`kkd`](../appendix-a-glossary.md#kkd).** `kkd` runs under [launchd](../appendix-a-glossary.md#ext-launchd) or [systemd-user](../appendix-a-glossary.md#ext-systemd) and is restarted by it. Under `kkd --foreground`, the operator's supervisor restarts it. Restart recovery reads [sqlite](../appendix-a-glossary.md#ext-sqlite) state. Thread identity and persisted [lifecycle state](../appendix-a-glossary.md#thread-lifecycle-states) survive reboots.
  - The active [automation policy](../appendix-a-glossary.md#automation-policy) is reloaded from its stored row. An approval that was issued but not yet claimed is a durable row. It stays valid until its expiry.
- **`kkd` crashes during a [freeze](../appendix-a-glossary.md#freeze).** (A freeze stops processes so that they cannot write files.)
  - Each discovered process identity was saved to [`process_records`](schema.md#terminals-and-processes) before it was [signalled](../appendix-a-glossary.md#ext-signal). The row includes its prior stop state (whether it was already stopped) and the id of the [lifecycle operation](schema.md#threads-checkpoints-and-lifecycle) that runs the freeze.
  - On restart, `kkd` rebuilds the [frozen set](../appendix-a-glossary.md#frozen-set) from those rows.
  - The close order is one list:
    1. freeze;
    2. [post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck);
    3. [holder scan](../appendix-a-glossary.md#holder);
    4. [checkpoint](../appendix-a-glossary.md#checkpoint-placement);
    5. each child step;
    6. [final proof](../appendix-a-glossary.md#final-proof);
    7. kiki-side termination with [verified exit](../appendix-a-glossary.md#verified-exit);
    8. terminal-container close request;
    9. [post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck);
    10. workspace forget;
    11. directory delete.

    [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) uses the same list after its [preflight](../appendix-a-glossary.md#preflight) inventory and approval.

  - If the crash came before the final proof, `kkd` performs [verified resume](../appendix-a-glossary.md#verified-resume) (it lets the stopped processes continue). The same holds when a single frozen step runs past [`[timeouts] frozen_step`](../11-configuration.md#timeout-keys) before termination begins.
  - If the crash came after the final proof, `kkd` continues the journal forward. Once termination has begun, a failure is `CloseFailed` or the plan's own failed state. A failure then never leads to a resume.
  - The filesystem watch, which reports file changes, died with the old process. So the post-exit filesystem recheck re-reads the generation (which identifies the watch's state) and [fingerprint](../appendix-a-glossary.md#ext-hash) of the files, and compares them with the final proof's journaled values.
  - A mismatch is `CloseFailed` or `DestroyFailed`, with files preserved.
- **`kkd` crashes during a hard pause.** A [hard pause](../appendix-a-glossary.md#hard-pause) is journaled. `agent_sessions.pause_state` is one of `None | Stopping | Stopped | Killed`, and `kkd` writes each value before it takes the matching step.
  - On restart, recovery rolls a hard pause forward to the kill.
  - Recovery never resumes a [harness](../appendix-a-glossary.md#harness) that was being retired (ended for good).
- **`kkd` crashes while starting the server.** The [`terminal_servers`](schema.md#tables) row is still `Starting`.
  - On restart, `kkd` connects to the session's [socket](../appendix-a-glossary.md#ext-unix-socket). If a server answers, `kkd` reads its peer identity and moves the row to `Open`.
  - If no server answers, `kkd` marks that start as failed and ends the row. It does not start again at once. It starts a server on demand, the next time a command needs one, with a new row.
- **`kkd` restarts while the Rex server survives.** [Agents](../appendix-a-glossary.md#ext-agent) keep running. This is the normal case, because the server runs in its own service-manager unit, or as a detached process under `kkd --foreground`.
  - `kkd` reconnects and verifies the server's `instance_id` and the peer's `(pid, start_time)` against its open `terminal_servers` row. Then it takes a [snapshot of the server](#the-dedicated-rex-server), runs the [orphan scan](../appendix-a-glossary.md#orphan-scan), and reconciles.
  - `agent` [launchers](../appendix-a-glossary.md#pane-launcher) reopen their [supervision streams](grpc.md#pane-launcher) (the connections on which they report to `kkd`). `kkd` authenticates each one by its accepted peer process identity.
  - The kiki-client registry was in `kkd`'s memory and is gone. Each attached [kiki client](../appendix-a-glossary.md#kiki-client) registers again. Until it does, a `kk switch` from one of its [panes](../appendix-a-glossary.md#ext-pane) ends with [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient).
  - The in-memory [`PassThrough`](../appendix-a-glossary.md#batch-admission) [cache](../appendix-a-glossary.md#ext-cache) is gone. So `kkd` cannot tell whether a [tool batch](../appendix-a-glossary.md#tool-batch) was already under way. It treats the first pre-tool call from an [incarnation](../appendix-a-glossary.md#incarnation) that was already running before this `kkd` start as an unknown in-flight batch. The one exception is a [hook](../appendix-a-glossary.md#ext-hook) payload that proves the call is the first call of a new [model turn](../appendix-a-glossary.md#model-turn). For an unknown batch, `kkd` leaves files untouched, hard-pauses the incarnation, and replaces it to establish a clean boundary.
  - A [binding](../appendix-a-glossary.md#terminal-binding) continues if its recorded launcher and harness [process](../appendix-a-glossary.md#ext-process) identities are still live under the same instance. The incarnation continues too, subject to the next rule.
  - A live launcher whose harness is gone keeps its binding and its `agent` role. The incarnation is retired without acknowledgement (no pending update counts as delivered), [`AgentStatus`](../appendix-a-glossary.md#agentstatus) is `Crashed`, and the [thread](../appendix-a-glossary.md#thread)'s lifecycle is unchanged.
  - A binding whose `agent` launcher is gone ends, and its thread raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing).
- **The harness exits while its launcher lives.**
  - The launcher reports the exit, re-reads the thread [credential](../appendix-a-glossary.md#ext-credential), and awaits the next [gate](../appendix-a-glossary.md#launch-gate). `kkd` rotates that credential (replaces it with a new one) when the incarnation ends. The rotation does not close the launcher's supervision stream or reject its exit report, because `kkd` authenticates an accepted launcher by its peer process identity.
  - The incarnation is retired without acknowledgement. The thread shows [`blocked`](../appendix-a-glossary.md#agent-display-states), never working.
  - A replacement incarnation is a new `agent_sessions` row and a new one-use gate, awaited by the same accepted launcher. It needs no terminal provisioning.
  - Its gate is activated only after the harness-remnant check above passes.
  - Two paths start a replacement incarnation:
    - Kiki's own protocol restarts: a cascade [hard restart](../05-cascade.md#hard-restart-fallback) or a [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) replacement. These are daemon-initiated steps of the delivery protocol and need no one-shot approval of either kind.
    - The `kk repair` plan [`restart-agent`](../appendix-a-glossary.md#restart-agent), the explicit restart path. It acts on the caller's own thread, and needs no approval when it runs in that thread's context. `restart-agent` uses `RestartStartup` when an intent is pending.
  - Only the launcher's own exit, or the loss of its binding or [server instance](../appendix-a-glossary.md#server-instance), ends the `agent` role and raises `TerminalMissing`. The restart plan for `TerminalMissing` needs approval.
  - When a program exits, [Rex](../appendix-a-glossary.md#rex) closes its block and its window, and the [Rex session](../appendix-a-glossary.md#rex-session) stays (measured). So in a group whose only pane is the `agent` pane, the launcher's exit leaves an empty Rex session. That session is an [unbound container](../appendix-a-glossary.md#unbound-container). `TerminalMissing` is decided by the missing `agent` role, never by whether the Rex session exists.
- **The Rex server crashes or is killed.** Its [PTYs](../appendix-a-glossary.md#ext-pty) close.
  - An ordinary program dies with the server. A program that ignores [hangup](../appendix-a-glossary.md#ext-hangup) keeps running under process 1 (the first process the OS starts), and the socket file is left behind (measured). A process that left its session can survive too. Such survivors are absent from every [terminal view](../appendix-a-glossary.md#terminal-view). (Hangup is the signal a process gets when its terminal closes.)
  - `kkd` observes the connection error. It treats every binding of that instance as ended and retires every incarnation without acknowledgement. It runs the orphan scan before anything else.
  - `kkd` starts a fresh server only on demand, the next time a command such as `kk new`, `kk attach`, or a repair plan needs it. `kkd` itself started that server, so it gets an `Open` row, and each affected thread needs only `restart-terminal`. `kkd` starts no agent on its own: each affected thread raises `TerminalMissing`.
  - A terminal restart is the approved `kk repair` plan [`restart-terminal`](../appendix-a-glossary.md#restart-terminal), with a fresh credential, launch settings, gate, and [handshake](../appendix-a-glossary.md#ready-handshake). It never reuses a [remnant](../appendix-a-glossary.md#remnant-container) or [unbound container](../appendix-a-glossary.md#unbound-container).
  - `restart-terminal` is a journaled lifecycle operation with its own step list:
    1. It lists every remnant or unbound container tied to the thread, with the processes in each, for approval.
    2. It freezes those processes. If the freeze returns `Unknown`, it takes verified resume and the plan stops.
    3. It proves that each listed container holds exactly the processes recorded at freeze. Then it terminates them with verified exit and requests each container's close.
    4. It re-runs the holder scan and the orphan scan.
    5. Only then does it provision a fresh [terminal group](../appendix-a-glossary.md#terminal-group).
  - Its precondition is that no recorded process survives outside the listed containers. An unresolved [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) blocks the plan for its workspace until [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans) has run.
  - If the restart fails after provisioning, `TerminalMissing` stays open and the thread stays [`ProjectionDiverged`](../appendix-a-glossary.md#projection-divergence). The half-made group is removed by [`cleanup-failed-restart`](../appendix-a-glossary.md#cleanup-failed-restart), under the same limits as [`cleanup-failed-create`](../appendix-a-glossary.md#cleanup-failed-create).
- **A [role pane](../appendix-a-glossary.md#role-pane) is moved to another Rex session.** A person can move a window between Rex sessions, and its blocks keep their ids and their programs (measured).
  - `kkd` raises [`TerminalMoved`](../appendix-a-glossary.md#terminalmoved) on the thread whose binding names that block. That issue blocks file changes at a [safe boundary](../appendix-a-glossary.md#safe-boundary), exactly as `TerminalMissing` does.
  - The issue clears by itself when the block is observed back in the bound Rex session. Otherwise `kk repair` offers `restart-terminal`, whose plan lists the moved blocks by id and ends their processes with verified exit, without closing the other thread's Rex session.
  - Kiki never adopts the new location. A window moved into a thread's Rex session holds [`user` panes](../appendix-a-glossary.md#user-pane). See [Terminal runtime](terminal-runtime.md#moved-windows).
- **The new server is empty.** `kkd` always starts the server with `--restore=false`. So a server `kkd` started saves nothing and comes back with no Rex sessions (measured).
  - No terminal is restored, and no program is relaunched. That this always holds is an [acceptance gate](../appendix-a-glossary.md#acceptance-gate).
  - So after a server restart there are no restored panes to tell apart from real ones. Every thread reads `TerminalMissing` until it is repaired.
  - A [cold restore](../appendix-a-glossary.md#cold-restore) can happen only on a server that runs with restore on. That is always a server `kkd` did not start; see the next case.
- **The socket is served by a server `kkd` did not start.** The identity check fails: the socket's peer is not the process `kkd` started, or `server.status.pid` does not match it.
  - Such a server may run with restore on, which is Rex's default. Then it brings back Rex sessions and blocks with the same ids, each running the user's login [shell](../appendix-a-glossary.md#ext-shell) instead of the original command (measured). Those are remnant containers. Kiki never adopts them, and a restored pane is never `Active` evidence.
  - `kkd` ends the old `terminal_servers` row, which ends its bindings and raises `TerminalMissing`. It records the new peer as `Unverified` and provisions nothing on it.
  - The fix is [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server), which stops that server and every process in it. After it, each thread is brought back with `restart-terminal`.
  - Live handoff, where running processes move to a new server process, is this case too. It is unsupported in v1. `kkd` never initiates it and does not prove the identity of the processes that moved.
- **A runtime call's reply is lost.** `kkd` never repeats a create or close blindly.
  - The candidate Rex build (the version kiki plans to use) has no request key. Such a key would let the server spot a repeated request. Two `session.create` calls with the same key made two Rex sessions (measured). So a lost create reply may have created a terminal group.
  - Provisioning recovers from a fresh snapshot and from the launchers' reports. It rotates (replaces) the [provision nonce](../appendix-a-glossary.md#provision-nonce) before any re-issued create call.
  - A duplicate group's launchers are refused at the gate, so a duplicate harness cannot start. The duplicate Rex session is an unbound container.
  - `kkd`'s own control connection can drop too. Rex lets a new connection resume the same client id with a reconnect token, but events sent while disconnected are lost (measured). So `kkd` resyncs after every reconnect.
  - Close does not wait on the reply at all. Kiki has already terminated the frozen set with verified exit, and the close request is cleanup.
  - See [Provisioning](terminal-runtime.md#provisioning) and [Process supervision](terminal-runtime.md#process-supervision).
- **Creation or reopen fails after provisioning.** Automatic [compensation](../appendix-a-glossary.md#compensation) (undoing the steps already completed) **may** close the provisioned group and remove the new [jj](../appendix-a-glossary.md#ext-jj) workspace, but only while all three of these hold:
  - the launch gate was never activated;
  - [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) shows the group contains nothing but kiki's own blocked launchers; and
  - the workspace still equals its initial [materialization](../appendix-a-glossary.md#materialization).

  Otherwise the [saga](../appendix-a-glossary.md#saga) stops with its [projections](../appendix-a-glossary.md#projection) intact. Cleanup is then an approved [repair plan](../appendix-a-glossary.md#repair-plan) that uses the close machinery: [`cleanup-failed-create`](../appendix-a-glossary.md#cleanup-failed-create) or [`cleanup-failed-reopen`](../appendix-a-glossary.md#cleanup-failed-reopen).

- **The ready handshake never arrives.** (It is the harness's report that it has started.) `kkd` waits up to `[timeouts] ready_handshake` (default `60s`) from launch. On expiry a creation becomes `CreateFailed`, and a reopen or restart takes its own failure state.
- **`kkd` is unreachable from the hook, or slow.** [`kk-hook`](../appendix-a-glossary.md#kk-hook) is a [stateless](../appendix-a-glossary.md#ext-stateless) client that makes one call. What happens depends on how far that call got.
  - **Not admitted in time.** After `hook_connect` expires the hook blocks the call and logs the gap, whether or not the marker exists.
  - **Admitted into a reconciliation.** Once `kkd` has admitted the call into a reconciliation, the hook waits up to `[timeouts] slow_path` (default `30s`). This is the [slow-path bound](../appendix-a-glossary.md#slow-path-bound). If it expires, or `kkd` crashes while it owns the reconciliation, the hook answers with a generic message that blocks the call ("kiki is reconciling; try again"). It never answers "continue". This is [failing closed](../appendix-a-glossary.md#fail-closed).
  - **After `kkd` comes back.** The `PassThrough` cache was in `kkd`'s memory and is gone. The first pre-tool call from an incarnation that was already running is an unknown in-flight batch. The one exception is a hook payload that proves the call is the first of a new model turn. For an unknown batch, `kkd` leaves files untouched and replaces the incarnation to establish a clean boundary.
  - The cascade barrier for a blocked batch is durable in [`sync_intents`](schema.md#metadata-and-cascade). It survives the restart. If kiki cannot prove that the batch finished, it must do a hard restart with the saved payload.
  - **The barrier marker.** When `kkd` records a `Block` decision for a thread's batch, it first writes a durable [barrier marker](../appendix-a-glossary.md#barrier-marker) file in that thread's runtime directory, before it changes any file. It removes the file when the barrier lifts. After a crash, recovery removes it only after the reconciliation is resolved. This is how the stateless hook knows to block while `kkd` is down.
  - **A hook process that dies before answering.** A proof for each pinned harness version shows that the harness does not run the tool as if the hook had allowed it. If the proof fails, that harness version is unsupported for cascade delivery.
  - Kiki can still work out the changes it missed from jj's operation [DAG](../appendix-a-glossary.md#ext-dag) (its graph of operations). At the next boundary that succeeds, kiki [probes](../appendix-a-glossary.md#workspaceprobe) (checks) the actual files before it changes any.
  - See [Harness adapter](harness-adapter.md).
- **A same-[UID](../appendix-a-glossary.md#ext-uid) adversary** (an attacker running as the same user) can read credentials and invoke [`kk`](../appendix-a-glossary.md#kk) directly. The daemon's authorization model limits the damage that an accident or a buggy agent can do. It does not defend against an active attacker. See [Authority](../04-authority.md).
