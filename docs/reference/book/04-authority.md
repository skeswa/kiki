# Authority

Authority means who is allowed to do what. kiki's v1 authorization model limits the damage an [agent](appendix-a-glossary.md#ext-agent) can do by accident or through a bug.

It does not defend against an actively malicious process running as the same [OS](appendix-a-glossary.md#ext-os) user (the same [UID](appendix-a-glossary.md#ext-uid)). A terminal confirmation prompt is not a security boundary against such a [process](appendix-a-glossary.md#ext-process).

In v1, running a normal [`kk`](appendix-a-glossary.md#kk) [subprocess](appendix-a-glossary.md#ext-child-process) as a human does not grant that subprocess reusable repo-wide authority.

kiki can also run [headless](appendix-a-glossary.md#headless): with no UI attached, and with no human present. Running with no human does not weaken this model. A [consequential operation](#operations-that-require-human-approval) (such as a destructive one) still needs a [one-shot approval](#policyapproval) (used once) for its exact plan. What changes is who may give it. By default only a human can. An [automation policy](#automation-policy) that someone has activated can also give it, for the plans its rules allow.

## Credential and capability classes

A [credential](appendix-a-glossary.md#ext-credential) is a secret that proves who a caller is. A [capability](https://en.wikipedia.org/wiki/Capability-based_security) is a grant to do one specific thing. kiki has seven classes.

### `ThreadScoped<thread_id>`

A [`ThreadScoped<thread_id>`](appendix-a-glossary.md#threadscoped-credential) [credential](appendix-a-glossary.md#ext-credential):

- is bound to one [thread](appendix-a-glossary.md#thread): one themed line of work with its own [workspace](appendix-a-glossary.md#workspace);
- is written to `~/.config/kiki/repos/<repo_id>/credentials/<thread_id>` with mode [`0600`](appendix-a-glossary.md#ext-file-permissions) ([readable only by the owning user](https://en.wikipedia.org/wiki/File-system_permissions));
- is read by [`kk-hook`](appendix-a-glossary.md#kk-hook), by the thread's [pane launcher](appendix-a-glossary.md#pane-launcher), and by any [`kk`](appendix-a-glossary.md#kk) command whose [discovered context](09-commands.md#context-resolution) is that thread;
- is rotated, replaced with a fresh secret, at three moments:
  - when an [incarnation](appendix-a-glossary.md#incarnation) (one live [agent](appendix-a-glossary.md#ext-agent) session for the thread) ends;
  - when a [terminal group](appendix-a-glossary.md#terminal-group) is restarted;
  - when a thread reopens;
- authorizes ordinary reads and mutations of that same thread only.

Rotation keeps the file in one place. The file's path is stable and its contents are replaced [atomically](appendix-a-glossary.md#ext-atomic) (all at once). The pane launcher re-reads it after reporting a [harness](appendix-a-glossary.md#harness) exit. `kk` and `kk-hook` read it on every invocation.

Rotation does not cut off a running pane launcher. A launcher presents the credential once, with its [claim](13-architecture/terminal-runtime.md#provisioning) to a role. After [`kkd`](appendix-a-glossary.md#kkd) accepts that claim, `kkd` authenticates the launcher's calls by the accepted [process](appendix-a-glossary.md#ext-process) identity at the other end of the connection: the `(pid, start_time)` that `kkd` read from the [OS](appendix-a-glossary.md#ext-os). So rotating the credential when an incarnation ends does not close the launcher's [`SuperviseLauncher`](13-architecture/grpc.md#pane-launcher) [stream](appendix-a-glossary.md#ext-event-stream), and it does not reject the launcher's `ReportHarnessExit`.

### `RegistrationScoped<repo_id>`

A [`RegistrationScoped<repo_id>`](appendix-a-glossary.md#registrationscoped) [credential](appendix-a-glossary.md#ext-credential):

- is issued when [`kk init`](09-commands.md#kk-init) registers a repo, and revoked by [`kk repo unregister`](09-commands.md#repo-registry);
- is written to `~/.config/kiki/repos/<repo_id>/credentials/registration` with mode [`0600`](appendix-a-glossary.md#ext-file-permissions);
- is read by [`kk`](appendix-a-glossary.md#kk) when no [thread](appendix-a-glossary.md#thread) context [resolves](09-commands.md#context-resolution);
- authorizes the [repo-summary read](appendix-a-glossary.md#repo-summary-read-scope) and [`BeginApproval`](appendix-a-glossary.md#beginapproval) for that repo, and the [approval-free revokes](#revokes-that-need-no-approval) and setup reads available to all local credentials.

[`kk ls --all-repos`](09-commands.md#kk-ls) presents each repo's own registration credential.

### `AutomationScoped<name>`

An [`AutomationScoped<name>`](appendix-a-glossary.md#automation-credential) [credential](appendix-a-glossary.md#ext-credential) is an **automation credential**: a named secret for a script, a [CI](https://en.wikipedia.org/wiki/Continuous_integration) job, or any other caller that runs with no human present. It:

- is created by [`kk automation credential create <name>`](09-commands.md#kk-automation-credential) and replaced by `kk automation credential rotate <name>`. Both need the same gate as [activating a policy](#activating-a-policy): a foreground confirmation by the enrolled presenter, or the [Admin bootstrap credential](#admin);
- is removed by `kk automation credential revoke <name>`. Revoking only takes authority away, so it needs no approval, and any credential of this user may call it. `kk automation credential list` shows the names;
- is written to `~/.config/kiki/automation/<name>.cred` with mode [`0600`](appendix-a-glossary.md#ext-file-permissions), outside every [managed workspace](appendix-a-glossary.md#workspace). kiki never injects it into a [harness](appendix-a-glossary.md#harness), a [hook](appendix-a-glossary.md#ext-hook), or a [pane](appendix-a-glossary.md#ext-pane) environment;
- is presented by a caller through the `KIKI_AUTOMATION_CREDENTIAL_FILE` [environment variable](appendix-a-glossary.md#ext-environment-variable) or the `--automation-credential-file <path>` flag;
- is user-scoped. It belongs to no single repo and no single [thread](appendix-a-glossary.md#thread).

For repo and thread work, an automation credential has these starting permissions. It can also look up its own [prompt](09-commands.md#kk-prompt) receipts and use the local status, list, and revoke methods described below.

- read the [repo summary](appendix-a-glossary.md#repo-summary-read-scope) for every registered repo;
- read the status and non-sensitive state of each registered thread. This is what [`kk status`](09-commands.md#kk-status), [`kk ls`](09-commands.md#kk-ls), [`kk events`](09-commands.md#kk-events), [`kk wait`](09-commands.md#kk-wait), and the [diagnose step of `kk repair`](09-commands.md#diagnose-first-then-apply) need. A [sensitive read](#sensitive-reads) still needs a rule that allows `sensitive-read`;
- call [`BeginApproval`](appendix-a-glossary.md#beginapproval) for any registered repo or thread, for [`kk init`](09-commands.md#kk-init), and for the user-scoped [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan.

A plan begun with this credential can only receive a [policy approval](appendix-a-glossary.md#policy-approval). Even with a terminal, a [presenter](#approvalpresenter) cannot confirm that challenge (the request waiting for approval). A person may begin a fresh plan with their own command credential.

Every consequential thing it does goes through the [automation policy](#automation-policy). A rule names the credential as the [principal](appendix-a-glossary.md#ext-principal) `credential:<name>`. With no rule that allows the plan, the call [fails closed](appendix-a-glossary.md#fail-closed).

An automation credential does not belong to any thread. So every change it makes to a thread needs a one-shot approval, even an ordinary one that the thread itself could make freely, such as a [checkpoint](appendix-a-glossary.md#checkpoint-placement). In a policy rule that kind of change is the [`thread-op`](#the-thread-op-operation) operation.

An automation credential never confirms a human challenge. It is never accepted in place of Admin or the presenter.

See [`kk automation`](09-commands.md#kk-automation) for the commands.

### `HumanApproval`

A [`HumanApproval`](appendix-a-glossary.md#human-approval) capability:

- is minted (created) by the [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) only after a human confirms through an interactive foreground channel (a terminal a person is using). The daemon is [`kkd`](appendix-a-glossary.md#kkd), the background server;
- is bound to the [credential](appendix-a-glossary.md#ext-credential) identity, the daemon [method](13-architecture/grpc.md#surfaces) (the call being made), the target repo and [thread](appendix-a-glossary.md#thread), a digest ([hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function)) of the security-relevant arguments, and a short expiry;
- is single-use. Exactly one [durable](appendix-a-glossary.md#ext-durable) [operation record](13-architecture/schema.md#publishing-config-credentials-and-approvals) claims it, [atomically](appendix-a-glossary.md#ext-atomic), before any external [side effect](appendix-a-glossary.md#ext-side-effect);
- cannot be refreshed or broadened by a `ThreadScoped` caller.

### `PolicyApproval`

A [`PolicyApproval`](appendix-a-glossary.md#policy-approval) capability is the sibling of `HumanApproval`. It stands in for the human's confirmation when the active [automation policy](#automation-policy) allows the exact plan. It:

- is minted by [`kkd`](appendix-a-glossary.md#kkd), and only when a rule in the active policy allows the exact plan. No client, [credential](appendix-a-glossary.md#ext-credential), or config file can mint one;
- is bound to the same things as a `HumanApproval`: the caller's credential identity, the [daemon](appendix-a-glossary.md#ext-daemon) method, the target repo and [thread](appendix-a-glossary.md#thread), the [plan digest](appendix-a-glossary.md#close-plan-fingerprint), and a short expiry;
- is single-use. It is claimed into the same [durable](appendix-a-glossary.md#ext-durable) operation journal, [atomically](appendix-a-glossary.md#ext-atomic), before any external [side effect](appendix-a-glossary.md#ext-side-effect);
- cannot be refreshed, broadened, or reused for a second plan;
- records the name of the rule that allowed it and the [digest](appendix-a-glossary.md#ext-hash) of the policy it came from.

This book uses **one-shot approval** to mean either capability. The rule that connects them is stated once, in [Operations that require human approval](#operations-that-require-human-approval): wherever the book asks for a `HumanApproval`, a `PolicyApproval` for the same plan satisfies it.

These [setup](09-commands.md#what-a-policy-can-never-approve) operations can never be approved by a `PolicyApproval`:

- activating a policy;
- creating or rotating an [automation credential](appendix-a-glossary.md#automation-credential);
- enrolling or recovering the approval presenter with Admin;
- changing an existing daemon installation.

An enrolled presenter or explicit Admin can authorize any of these:

- an installation change;
- policy activation;
- creating or rotating an automation credential.

Presenter enrollment and recovery require Admin and a person at the terminal.

### `ApprovalPresenter`

An [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter) is the part of kiki that shows a plan to the human and collects the answer. It:

- is a local frontend identity (it names the program that faces the user), enrolled explicitly through Admin bootstrap;
- is stored outside [managed workspaces](appendix-a-glossary.md#workspace). kiki never injects it into a [harness](appendix-a-glossary.md#harness), a [hook](appendix-a-glossary.md#ext-hook), a [shell pane](appendix-a-glossary.md#shell-pane) environment, or an ordinary operational request;
- may confirm or cancel a pending approval challenge only while its [CLI](appendix-a-glossary.md#ext-cli) or [TUI](https://en.wikipedia.org/wiki/Text-based_user_interface) process owns the foreground [controlling terminal](<https://en.wikipedia.org/wiki/Job_control_(Unix)>), the terminal the user is actively typing into;
- cannot invoke [thread](appendix-a-glossary.md#thread) operations, widen a challenge, or mint an approval without a daemon-issued challenge.

A host that never has a human does not need an enrolled presenter. On such a host, an operation that no policy rule allows [fails closed](appendix-a-glossary.md#fail-closed).

### `Admin`

`Admin` is bootstrap (first-time setup) authority. See [Bootstrap Admin credential](appendix-a-glossary.md#bootstrap-admin-credential).

- It exists for [daemon](appendix-a-glossary.md#ext-daemon) setup, approval-presenter enrollment, and automation setup, not as ambient [CLI](appendix-a-glossary.md#ext-cli) authority (power every command has by default).
- A first [`kk daemon install`](09-commands.md#kk-daemon-install) creates the Admin bootstrap [credential](appendix-a-glossary.md#ext-credential) and prints its path. That first install needs no credential, because none exists yet. On a host with no user [service manager](appendix-a-glossary.md#ext-service-manager), [`kkd --foreground`](09-commands.md#hosts-with-no-user-service-manager) creates the credential on its first start and logs its path. The installation keeps the secret outside [thread](appendix-a-glossary.md#thread) [workspaces](appendix-a-glossary.md#workspace). [`kk`](appendix-a-glossary.md#kk) never loads it automatically, and [agents](appendix-a-glossary.md#ext-agent) are never given it.
- Only explicit bootstrap, recovery, and automation-setup [endpoints](13-architecture/grpc.md#surfaces) (daemon calls) accept Admin. Operational thread methods reject it.
- A command takes Admin only from an explicit `--admin-credential-file <path>` flag, and only these commands accept that flag:
  - [`kk automation apply`](09-commands.md#kk-automation-apply), to [activate a policy](#activating-a-policy);
  - [`kk automation credential create`](09-commands.md#kk-automation-credential) and `kk automation credential rotate`, to issue an [automation credential](appendix-a-glossary.md#automation-credential);
  - `kk daemon install`, when a later run changes an installation that already exists. That run needs a foreground confirmation or this flag.

  This is the path for a machine that never has a human. On a machine with a person, the enrolled presenter can confirm the same actions at a foreground terminal instead.

- There is one more use. When a human runs [`kk init`](09-commands.md#which-credential-begins-registration), the approval is begun under the user's Admin bootstrap credential, because no thread credential or registration credential exists yet. So `kk init` calls [`BeginApproval`](appendix-a-glossary.md#beginapproval) for a repo registration with Admin. The user-scoped [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan ([`kk repair --server`](09-commands.md#kk-repair)) is begun the same way, because it belongs to no repo. Admin can only begin these challenges. Admin is not a policy [principal](appendix-a-glossary.md#ext-principal), so no rule matches a challenge begun under Admin. The enrolled presenter must still confirm it, and the registration still consumes (uses up) the resulting `HumanApproval`.
- A caller that presents an automation credential does not use Admin for these. It begins `kk init` and `replace-terminal-server` with the automation credential, and the active policy must have a rule that allows the plan.
- After enrollment, the daemon authorizes a [consequential operation](#operations-that-require-human-approval) in one way: it checks and [claims](#claiming-an-approval) the operation's one-shot approval. It never accepts Admin in place of that capability.

### Claiming an approval

Claiming an approval and performing an external [side effect](appendix-a-glossary.md#ext-side-effect) cannot share one [transaction](https://en.wikipedia.org/wiki/Database_transaction). So kiki works in this order:

1. Kiki first claims the approval and creates a [durable](appendix-a-glossary.md#ext-durable) [operation journal](13-architecture/schema.md#publishing-config-credentials-and-approvals) in one [SQLite](https://www.sqlite.org/) transaction.
2. The journal then performs the exact approved plan [idempotently](https://en.wikipedia.org/wiki/Idempotence), so replaying it causes no extra effect.
3. The journal marks the approval consumed on completion.

After a crash, kiki resumes or reconciles that same operation id (the id of the journaled operation, not of a jj operation). It cannot reuse the approval for a second plan. If a [remote](appendix-a-glossary.md#ext-remote) outcome is unknown, kiki stops and observes. Any change to the method, target, argument [digest](appendix-a-glossary.md#ext-hash), or repair/publish plan requires fresh approval.

## Two-phase foreground approval

[Consequential commands](appendix-a-glossary.md#consequential-operation) all use one protocol. A confirmation prompt by itself is not authority:

1. **Begin.** The operational client authenticates with its [`ThreadScoped`](appendix-a-glossary.md#threadscoped-credential), registration, or [automation credential](appendix-a-glossary.md#automation-credential). For a [setup change](#policyapproval) the requester may also begin under explicit Admin and have the enrolled presenter confirm. The other exceptions are [`kk init`](09-commands.md#kk-init) and the user-scoped [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan, when the caller has no automation credential. No [thread](appendix-a-glossary.md#thread) or registration [credential](appendix-a-glossary.md#ext-credential) applies there, so that approval is begun under the user's [Admin bootstrap credential](appendix-a-glossary.md#bootstrap-admin-credential). The client calls [`BeginApproval`](appendix-a-glossary.md#beginapproval) with the complete proposed method, target, and security-relevant arguments. The [daemon](appendix-a-glossary.md#ext-daemon) then:
   - runs a non-mutating (read-only) [preflight](appendix-a-glossary.md#preflight);
   - canonicalizes the plan into one fixed form;
   - computes the plan's [risk labels](#risk-labels) and shows them in the rendered plan;
   - stores a short-lived pending challenge bound to the requesting credential;
   - evaluates the active [automation policy](#automation-policy) against the plan;
   - returns the [canonical](appendix-a-glossary.md#ext-canonical) human-readable plan, its [digest](appendix-a-glossary.md#ext-hash), and the [policy decision](#the-policy-decision).
2. **Confirm.** Exactly one of two things supplies the confirmation.
   - **A policy rule.** When the decision is `Allowed`, [`kkd`](appendix-a-glossary.md#kkd) issues one [`PolicyApproval`](#policyapproval) for the already-bound plan in the same reply. Nobody is asked.
   - **A human.** For a requester eligible for the human path, the enrolled [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter) proves that it owns the foreground [controlling terminal](<https://en.wikipedia.org/wiki/Job_control_(Unix)>) (the one the user is typing into). It displays the plan the daemon returned, byte for byte, collects an explicit confirmation, and calls [`ConfirmApproval(challenge_id)`](13-architecture/grpc.md#approval). Confirmation issues one `HumanApproval` for the already-bound plan. Cancellation or expiry closes the challenge and issues nothing.
3. **Retry with the approval.** The operational client retries the exact [method](13-architecture/grpc.md#surfaces), now carrying the approval id. In one [SQLite](appendix-a-glossary.md#ext-sqlite) [transaction](appendix-a-glossary.md#ext-transaction), the daemon:
   - verifies the caller, method, target, digest, expiry, and unused status;
   - claims the approval into one [durable](appendix-a-glossary.md#ext-durable) operation journal;
   - only then permits external effects.

The two credentials never stand in for each other:

- The presenter credential works only in phase 2. No operational method accepts it.
- The operation credential is never sufficient for phase 2. That includes an automation credential: it never confirms a human challenge.
- A challenge cannot be edited after `BeginApproval`. Any changed argument or repository observation requires a new challenge.
- [CLI](appendix-a-glossary.md#ext-cli) and [TUI](appendix-a-glossary.md#ext-tui) frontends may implement both roles in one process, but they keep the credentials and [RPC](https://en.wikipedia.org/wiki/Remote_procedure_call) phases distinct.

Foreground-terminal checks and presenter enrollment reduce accidental [agent](appendix-a-glossary.md#ext-agent) authority. They do not prove user presence against a malicious same-[UID](appendix-a-glossary.md#ext-uid) process, and v1 does not claim otherwise.

### The policy decision

The [policy decision](appendix-a-glossary.md#policy-decision) is [`kkd`](appendix-a-glossary.md#kkd)'s answer to one question: does the active policy allow this exact plan? `kkd` evaluates the caller's [principal](appendix-a-glossary.md#ext-principal), the repo, the operation, and the plan's [risk labels](appendix-a-glossary.md#risk-label), as [How `kkd` evaluates a plan](#how-kkd-evaluates-a-plan) describes. The answer is a [`PolicyDecision`](13-architecture/grpc.md#approval) with one of three values:

- **`Allowed{rule}`.** `kkd` issues a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) in the same reply. The client retries the method with it, and phase 3 runs unchanged. [`kk`](appendix-a-glossary.md#kk) prints the plan and the line "approved by rule `<name>`". It does not prompt. Passing `--confirm` forces the human prompt anyway.
- **`RequireHuman{rule}`.** A rule says a human must confirm this plan.
- **`NoMatch`.** No rule covers the plan. This is always the answer when no policy is active.

For `RequireHuman` and `NoMatch`, what happens next depends on the caller:

- **With an [automation credential](appendix-a-glossary.md#automation-credential),** the command stops with [code 3](09-commands.md#exit-codes). This includes `--confirm`, which asks for an approval that this [credential](appendix-a-glossary.md#ext-credential) cannot use.
- **For other requesters with a foreground terminal,** the presenter flow runs as in [phase 2](#two-phase-foreground-approval).
- **Without a terminal,** the command [fails closed](appendix-a-glossary.md#fail-closed). It exits with code 3. Its message names the operation, the plan's risk labels, and the reason: no rule matched, or rule `<name>` requires a human.

`kkd` still refuses [`ConfirmApproval`](appendix-a-glossary.md#beginapproval) from a [process](appendix-a-glossary.md#ext-process) that is a [descendant](appendix-a-glossary.md#ext-child-process) (child process, or a child of one, and so on) or [session](appendix-a-glossary.md#ext-session) member of an [agent](appendix-a-glossary.md#ext-agent) [launcher](appendix-a-glossary.md#pane-launcher). So an agent can never confirm a human challenge. An agent gets approval authority only through a rule whose principal matches its [thread](appendix-a-glossary.md#thread) credential, including the wildcard `*`.

## Thread-scoped permissions

A [thread-scoped credential](appendix-a-glossary.md#threadscoped-credential) may:

- read its own [thread](appendix-a-glossary.md#thread) state, working-state summary, and non-sensitive [audit](#audit) slice (part);
- read and advance [cascade](appendix-a-glossary.md#cascade-reconciliation) delivery state for its own thread, through the specific [hook](appendix-a-glossary.md#ext-hook) [methods](13-architecture/grpc.md#cascade-hook). That state is the record of updates flowing from a followed thread;
- perform ordinary lifecycle or metadata operations on the same thread, if they are not destructive, not externally visible, and not on the [approval list](#operations-that-require-human-approval) below;
- read the minimal same-repo summary and [terminal target](appendix-a-glossary.md#terminal-target) (where the thread's [terminal group](appendix-a-glossary.md#terminal-group) currently lives) that [`kk ls`](09-commands.md#kk-ls) and [`kk switch`](09-commands.md#kk-switch) need.

It must not, by itself:

- mutate a sibling or unrelated thread;
- read another thread's [transcript](appendix-a-glossary.md#thread-transcript), diff, detailed audit arguments, or [sync-intent](appendix-a-glossary.md#sync-intent) payload;
- destroy or irreversibly discard state;
- publish, close a remote [PR](https://docs.github.com/en/pull-requests), post a comment, [force-push](appendix-a-glossary.md#ext-force-push), or take any other externally visible action;
- mint (create) approval [capabilities](#credential-and-capability-classes) or invoke [Admin](#admin) methods.

A one-shot approval is what lifts an item on this list for one exact plan. A human can give it. So can an activated [automation policy](#automation-policy) rule whose [principal](appendix-a-glossary.md#ext-principal) is `thread:self`, `thread:descendant`, or `thread:any`. A thread-scoped caller can never give it to itself.

The [transport](13-architecture/grpc.md#transport) (the code that receives each call) checks both the [credential](appendix-a-glossary.md#ext-credential)'s scope and the requested target. Supplying an explicit target never changes the identity the credential conveys.

## Operations that require human approval

The following require a [`HumanApproval`](appendix-a-glossary.md#human-approval) bound to the exact [method](13-architecture/grpc.md#surfaces) and target, even when the caller already holds a valid [thread](appendix-a-glossary.md#thread) [credential](appendix-a-glossary.md#ext-credential).

One general rule applies to this list and to the whole book. Wherever the book says an operation needs a `HumanApproval`, a [`PolicyApproval`](#policyapproval) for the same plan satisfies it. The book keeps the name `HumanApproval` in those places and does not repeat this rule each time. [Setup operations](#policyapproval) have their own bootstrap rules.

The list:

- repo registration with [`kk init`](09-commands.md#kk-init);
- thread creation with [`kk new`](09-commands.md#kk-new), [`kk reopen`](09-commands.md#kk-reopen), and each follow-up user turn submitted with [`kk prompt`](09-commands.md#kk-prompt);
- any mutation of a thread other than the caller's [contextual thread](09-commands.md#context-resolution) (the one it runs in). A caller with an [automation credential](appendix-a-glossary.md#automation-credential) has no contextual thread, so this covers every thread change it makes. When the change is an ordinary one that needs approval for this reason alone, its operation is [`thread-op`](#the-thread-op-operation);
- explicit preparation with [`SnapshotWorkspace`](09-commands.md#kk-thread-snapshot), even from the thread's own context;
- destructive operations, including:
  - [thread destroy](09-commands.md#kk-thread-destroy);
  - [repo unregister](09-commands.md#repo-registry);
  - discarding pending reconciliation, for example with [`kk thread detach --discard-pending`](09-commands.md#kk-thread-detach);
  - any [repair](09-commands.md#kk-repair) that deletes or rewrites state;
- repairs that place or re-create the checkpoint [bookmark](appendix-a-glossary.md#bookmark) under approval: [`adopt-bookmark`](appendix-a-glossary.md#adopt-bookmark), [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target), [`unhide-checkpoint`](appendix-a-glossary.md#unhide-checkpoint), and the repo-level [`reanchor-history`](appendix-a-glossary.md#reanchor-history). [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark) only puts the bookmark back on the [expected target](appendix-a-glossary.md#expected-bookmark-target), so it needs no approval in the thread's own context; applied to a different thread, it needs a one-shot approval;
- [sensitive reads](#sensitive-reads), including another thread's [transcript](appendix-a-glossary.md#thread-transcript) or diff, and repo-wide detailed audit arguments;
- externally visible actions, including [publish](07-publishing.md), [remote](appendix-a-glossary.md#ext-remote) branch rewriting, [PR](appendix-a-glossary.md#ext-pull-request) mutation, and comments;
- process-destructive operations a human requests, such as interrupting or closing a live [agent](appendix-a-glossary.md#ext-agent) session. The approval covers every [process](appendix-a-glossary.md#ext-process) in the listed terminal containers at [freeze](appendix-a-glossary.md#freeze) time, and the rendered plan says so;
- [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans), which ends leftover processes, and [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server), which stops the whole [dedicated server](appendix-a-glossary.md#dedicated-rex-server) and every process in it;
- [topology](appendix-a-glossary.md#ext-topology) surgery whose result cannot be worked out, in exactly one way, from already recorded intent. (Topology is the shape of the commit graph.)

### Restarts that need no approval

Kiki's own protocol restarts (those the delivery rules call for) are not on this list.

- The [cascade](appendix-a-glossary.md#cascade-reconciliation)'s [delivery protocol](05-cascade.md#delivery-protocol) may retire an [incarnation](appendix-a-glossary.md#incarnation) and start a replacement to deliver a saved [payload](appendix-a-glossary.md#byte-stable-payload) (message). The [daemon](appendix-a-glossary.md#ext-daemon) starts that step itself, under a contract that was accepted when the [thread](appendix-a-glossary.md#thread) was set to [follow](appendix-a-glossary.md#follows) another. It uses up no approval.
- Applying [`restart-agent`](appendix-a-glossary.md#restart-agent) in the thread's own context to a [harness](appendix-a-glossary.md#harness) that has already exited destroys nothing. It needs no approval either. Applied by any other caller, it is a [`thread-op`](#the-thread-op-operation) and needs a one-shot approval.
- [`retry-close`](appendix-a-glossary.md#retry-close) and [`retry-destroy`](appendix-a-glossary.md#retry-destroy) need no new approval. They continue a plan that already has its approval, and they never widen it.

The approval each [repair plan](appendix-a-glossary.md#repair-plan) needs is listed in one table, [Every issue and its plan](09-commands.md#every-issue-and-its-plan) in Commands. That table is the owner; this chapter states the rules behind it.

### Revokes that need no approval

Three commands only take authority or permission away:

- [`kk automation revoke`](09-commands.md#kk-automation-revoke), which clears the active policy;
- [`kk automation credential revoke <name>`](09-commands.md#kk-automation-credential), which makes one [automation credential](appendix-a-glossary.md#automation-credential) stop working;
- [`kk privacy consent revoke`](09-commands.md#kk-privacy-consent), which withdraws a remembered [provider-egress consent](appendix-a-glossary.md#provider-egress-consent).

The permission to revoke is an explicit addition to the [thread](appendix-a-glossary.md#thread), registration, automation, and [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential) allowlists (lists of allowed calls). None of them needs an approval. Any [credential](appendix-a-glossary.md#ext-credential) of this user may call them: a thread, registration, or automation credential, or Admin.

### Unattended approval

Unattended approval comes from one place only: a rule in an activated [automation policy](#automation-policy). The policy is empty by default, so a fresh install approves nothing without a human.

The [CLI](appendix-a-glossary.md#ext-cli) displays the exact method, target, consequential arguments, and [risk labels](appendix-a-glossary.md#risk-label) for every plan. Then one of three things happens, as [The policy decision](#the-policy-decision) describes:

- a rule allows the plan, and the command proceeds with a [`PolicyApproval`](appendix-a-glossary.md#policy-approval);
- no rule allows it and the caller has a foreground terminal, so the CLI asks the human to approve;
- no rule allows it and the caller has no terminal, so the command [fails closed](appendix-a-glossary.md#fail-closed) with [exit code](appendix-a-glossary.md#ext-exit-code) 3. It stops instead of proceeding.

kiki still provides none of these shortcuts:

- a blanket `--yes`;
- confirmation piped in on [standard input](appendix-a-glossary.md#ext-standard-streams);
- approval through an [environment variable](appendix-a-glossary.md#ext-environment-variable);
- approval from an ordinary config key or from a policy file that was edited but not [activated](#activating-a-policy);
- a reusable approval [token](appendix-a-glossary.md#ext-credential).

[`kk`](appendix-a-glossary.md#kk) also never asks a question that only a keyboard can answer. Every interactive question has a flag or argument that answers it. Examples are the target of [`choose-bookmark-target`](appendix-a-glossary.md#choose-bookmark-target), the [daemon](appendix-a-glossary.md#ext-daemon) install question, and [presenter enrollment](09-commands.md#enrolling-the-approval-presenter). Without a terminal, `kk` [does not prompt](09-commands.md#no-prompt-without-a-flag). It fails and names the missing flag.

A `HumanApproval` proves that an interactive confirmation happened. Under the [cooperative](02-invariants.md#workspaces-are-cooperative-isolation) same-[UID](appendix-a-glossary.md#ext-uid) threat model, it does not prove the confirmer is immune to UI spoofing (a fake prompt). A `PolicyApproval` proves that the activated policy allowed the plan. It does not prove that a person looked at it. Filesystem [sandboxing](<https://en.wikipedia.org/wiki/Sandbox_(computer_security)>) and OS-backed user presence remain out of scope.

## Automation policy

An [automation policy](appendix-a-glossary.md#automation-policy) is a list of rules. Each rule says which plans [`kkd`](appendix-a-glossary.md#kkd) may approve with no human present, and for which callers.

Three facts frame the rest of this section:

- **The policy is empty by default.** With an empty or absent policy, kiki behaves exactly as the sections above describe. A human confirms at a foreground terminal, and a caller with no terminal [fails closed](appendix-a-glossary.md#fail-closed).
- **The policy lives in the user config file only.** The rules are `[[automation.rule]]` entries in the `[automation]` section. A repo config file, a [thread](appendix-a-glossary.md#thread) [layer](11-configuration.md#precedence), an [environment variable](appendix-a-glossary.md#ext-environment-variable), and `--config` cannot set them. [Configuration](11-configuration.md#automation-keys) owns the key syntax. This chapter owns what the rules mean.
- **Editing the file does nothing by itself.** A policy takes effect only when it is [activated](#activating-a-policy).

### What a rule says

```toml
[[automation.rule]]
name       = "ci-lifecycle"
principals = ["credential:ci"]
repos      = ["*"]
operations = ["init", "new", "reopen", "close", "repair:restart-terminal"]
accept     = ["live-processes"]
effect     = "allow"
```

This rule lets the [automation credential](appendix-a-glossary.md#automation-credential) named `ci` register repos, create, reopen, and close [threads](appendix-a-glossary.md#thread), and restart a thread's missing terminal, in any repo. It accepts plans that end live [processes](appendix-a-glossary.md#ext-process). It accepts no other risk.

| Field        | Meaning                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| ------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`       | A unique string (text). It appears in [audit rows](appendix-a-glossary.md#ext-audit-log) and in the "approved by rule" line.                                                                                                                                                                                                                                                                                                                                                                  |
| `principals` | Who is calling. The values are listed below.                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `repos`      | Repo ids or [canonical](appendix-a-glossary.md#ext-canonical) (full, standard) repo paths, or `*` for every repo. A repo that `kk init` has not registered yet has no id, so a rule matches it by path or by `*`. A plan that belongs to no repo, such as [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server), matches only `*`.                                                                                                                                      |
| `operations` | Which [operations](11-configuration.md#operations) the rule covers. Thread and repo work: `init`, `new`, `prompt`, `snapshot`, `reopen`, `close`, `destroy`, `unregister`, `detach`, `interrupt`, `restart`, `publish` ([v1.x](appendix-a-glossary.md#v1-x-polish)). Reads: `audit-log`, `sensitive-read`. Other: [`thread-op`](appendix-a-glossary.md#thread-op), `repair:<plan-name>`, `repair:*` for every [repair plan](appendix-a-glossary.md#repair-plan), `consent:<purpose>`, or `*`. |
| `accept`     | The [risk labels](#risk-labels) an `allow` rule accepts, or `*` for all of them. The default is empty: the rule accepts no risk. A [`require-human`](appendix-a-glossary.md#require-human) rule ignores this field.                                                                                                                                                                                                                                                                           |
| `effect`     | `allow` or `require-human`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |

A [principal](appendix-a-glossary.md#ext-principal) is the kind of caller a rule applies to. [`kkd`](appendix-a-glossary.md#kkd) works it out from the [credential](appendix-a-glossary.md#ext-credential) the caller presented and the target of the plan. The caller cannot claim one.

| Principal           | The caller…                                                                                                                                 |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------- |
| `credential:<name>` | presents the automation credential with that name                                                                                           |
| `thread:self`       | holds a [thread-scoped credential](appendix-a-glossary.md#threadscoped-credential) and acts on its own thread                               |
| `thread:descendant` | holds a thread-scoped credential and acts on a thread that [follows](appendix-a-glossary.md#follows) its own thread, directly or indirectly |
| `thread:any`        | holds a thread-scoped credential and acts on any thread in its repo, or creates one                                                         |
| `registration`      | holds only the repo's registration credential                                                                                               |
| `*`                 | is any of the above                                                                                                                         |

One call can fit more than one value. A thread closing itself is both `thread:self` and `thread:any`.

A thread-scoped credential is read by every [`kk`](appendix-a-glossary.md#kk) command run in that thread's context. That includes commands the thread's [agent](appendix-a-glossary.md#ext-agent) runs. So a `thread:` principal covers any holder of the thread credential, human or agent. A rule with a `thread:` principal hands that approval to the agent as well as to a human typing in the same [workspace](appendix-a-glossary.md#workspace).

#### The `thread-op` operation

[`thread-op`](appendix-a-glossary.md#thread-op) is one operation name for many small changes. It covers any ordinary change to a [thread](appendix-a-glossary.md#thread) that needs approval for one reason only: the caller is not that thread. Examples are a [checkpoint](appendix-a-glossary.md#checkpoint-placement), a [describe](09-commands.md#kk-thread-describe), and a restart of a [harness](appendix-a-glossary.md#harness) that has already exited, when an [automation credential](appendix-a-glossary.md#automation-credential) or another thread runs them. The thread itself can do each of these with no approval.

- A `thread-op` plan carries the `cross-thread` [risk label](#risk-labels) when the caller is thread-scoped. It carries no label when the caller presents an automation credential.
- An operation that has its own name in the list keeps that name, whoever calls: `close`, `destroy`, `detach`, `interrupt`, `restart`, and the rest. `thread-op` covers only the changes that have no name of their own.
- The same split applies to [repair plans](appendix-a-glossary.md#repair-plan). `repair:<plan-name>` names a plan that needs a one-shot approval in every context, such as `repair:restart-terminal`. A plan that needs none in the thread's own context, such as [`restart-agent`](appendix-a-glossary.md#restart-agent) or [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark), has no `repair:` name. Applied from outside the thread, its operation is `thread-op`. [Every issue and its plan](09-commands.md#every-issue-and-its-plan) says which plans are which.

Everything is configurable, including the widest possible rule:

```toml
[[automation.rule]]
name       = "everything"
principals = ["*"]
repos      = ["*"]
operations = ["*"]
accept     = ["*"]
effect     = "allow"
```

This rule hands approval to any matching local caller, including every [agent](appendix-a-glossary.md#ext-agent). It covers every approval a policy can give except [provider-egress consent](appendix-a-glossary.md#provider-egress-consent). kiki allows it because the owner decides the policy. It is not a default, and nothing sets it without an explicit [activation](#activating-a-policy).

### Risk labels

A [risk label](appendix-a-glossary.md#risk-label) names one kind of harm a plan can do. Some choices used to need a human's informed consent, such as ending live [processes](appendix-a-glossary.md#ext-process) or accepting lost work. Each of those choices is now a label.

[`kkd`](appendix-a-glossary.md#kkd) computes the label set of each plan during [preflight](appendix-a-glossary.md#preflight) and shows it in the rendered plan. A caller cannot add or remove a label. The set is closed (it has no other members), and this chapter owns it:

| Label                | The plan…                                                                                                                             |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `live-processes`     | terminates running processes in the [thread](appendix-a-glossary.md#thread)'s containers                                              |
| `outside-holders`    | accepts a [holder](appendix-a-glossary.md#holder) outside the listed containers                                                       |
| `work-loss`          | has a non-empty [loss inventory](appendix-a-glossary.md#loss-inventory)                                                               |
| `discard-pending`    | discards pending [reconciliation](appendix-a-glossary.md#cascade-reconciliation) (`--discard-pending`)                                |
| `backward-bookmark`  | moves a [bookmark](appendix-a-glossary.md#bookmark) backward (`--allow-backwards`)                                                    |
| `server-wide`        | stops the whole terminal server ([`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server))                         |
| `cross-thread`       | mutates or reads a thread other than the caller's own                                                                                 |
| `externally-visible` | publishes, pushes, or changes a [PR](appendix-a-glossary.md#ext-pull-request) or comment ([v1.x](appendix-a-glossary.md#v1-x-polish)) |
| `history-rewrite`    | [re-anchors](appendix-a-glossary.md#re-anchoring) operation history ([`reanchor-history`](appendix-a-glossary.md#reanchor-history))   |

Two notes on the table:

- A plan with no labels still needs a [one-shot approval](#policyapproval) when its operation is on the [approval list](#operations-that-require-human-approval). Labels describe risk. They do not decide whether approval is needed.
- `cross-thread` applies to a caller that has a thread of its own, which means a thread-scoped caller. An [automation credential](appendix-a-glossary.md#automation-credential) and a registration [credential](appendix-a-glossary.md#ext-credential) have no thread of their own. Their reach is set by the rule's `repos` and `operations`.

Adding a label is an authority-model change. It is made here first.

### How `kkd` evaluates a plan

[`kkd`](appendix-a-glossary.md#kkd) evaluates the stored copy of the activated policy and nothing else. It never reads the config file to make a decision.

A rule matches a plan when all of these hold:

1. `principals` contains a value that fits the caller.
2. `repos` contains the plan's repo, or `*`.
3. For [consent](appendix-a-glossary.md#provider-egress-consent), the rule explicitly lists the purpose and the normalized provider (its standard name). Its [activation](#activating-a-policy) also covers the current disclosure version (the version of the text that says what is sent). This applies to both effects.
4. `operations` contains the plan's operation. `repair:*` covers every [repair plan](appendix-a-glossary.md#repair-plan) that has a `repair:` name, and `*` covers every operation except consent.
5. For an `allow` rule only: every [risk label](appendix-a-glossary.md#risk-label) of the plan is in `accept`. A plan with a label the rule does not accept is not matched by that rule.

A [`require-human`](appendix-a-glossary.md#require-human) rule ignores `accept`. It matches on [principals](appendix-a-glossary.md#ext-principal), repos, and operations, and on provider for a consent rule. Risk labels cannot narrow it.

Then `kkd` picks the decision:

1. If any matching rule has `effect = "require-human"`, the decision is `RequireHuman`. `require-human` wins over any `allow`.
2. Otherwise, if any matching rule has `effect = "allow"`, the decision is `Allowed`.
3. Otherwise the decision is `NoMatch`, and a human is required.

When several rules of the winning kind match, the decision names the first one in file order.

So only `allow` rules use `accept`. A `require-human` rule that names an operation requires a human for every plan of that operation, and it beats every `allow` rule that matches the same plan.

Provider-egress consent has a stricter rule. The `*` operation never matches `consent:<purpose>`. A consent rule must name the purpose, and it must also carry `providers = ["<normalized provider identity>", …]`. A plain config key still cannot grant consent. An activated policy rule that names both the purpose and the provider can. `publish` and `consent:` rules arrive with the features they gate.

### Policy replaces confirmation, never proof

A policy replaces one thing: the human's confirmation in [phase 2](#two-phase-foreground-approval). Everything else in the protocol is unchanged:

- the non-mutating (read-only) [preflight](appendix-a-glossary.md#preflight) and the [canonical](appendix-a-glossary.md#ext-canonical) plan (the plan in its one fixed form);
- the [plan digest](appendix-a-glossary.md#close-plan-fingerprint), and the [drift](appendix-a-glossary.md#approval-drift) and expiry checks;
- single use, and the [claim](#claiming-an-approval) into the operation journal;
- [freeze](appendix-a-glossary.md#freeze), [holder](appendix-a-glossary.md#holder) scans, and the [final proof](appendix-a-glossary.md#final-proof);
- [verified exit](appendix-a-glossary.md#verified-exit) before deletion.

So a policy can never make a plan run that the safety proofs refuse. Under `accept = ["*"]`, a close that finds an unknown writer still preserves the files and stops. If the plan changes after approval, the [`PolicyApproval`](appendix-a-glossary.md#policy-approval) is void and the caller must begin again, exactly as with a `HumanApproval`.

### Activating a policy

Activation is the step that turns the rules in the config file into the policy [`kkd`](appendix-a-glossary.md#kkd) enforces.

[`kk automation apply`](09-commands.md#kk-automation-apply) reads the [`[automation]` section](11-configuration.md#automation-keys). `kkd` canonicalizes the rules into one fixed form and computes a policy [digest](appendix-a-glossary.md#ext-hash). Then activation needs one of two things:

- **A foreground confirmation by the enrolled [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter).** The presenter shows the full [canonical](appendix-a-glossary.md#ext-canonical) policy and a diff (a list of differences) against the active one.
- **The Admin bootstrap [credential](appendix-a-glossary.md#ext-credential),** passed as `--admin-credential-file <path>`. This is the path for a machine that never has a human. Admin is still never loaded automatically and never given to [agents](appendix-a-glossary.md#ext-agent).

A [`PolicyApproval`](appendix-a-glossary.md#policy-approval) can never activate a policy.

After activation:

- `kkd` [stores](13-architecture/schema.md#tables) the active policy and evaluates only that stored copy.
- [`kk automation status`](09-commands.md#kk-automation-status) shows the active policy, its digest, who activated it and when, and whether the file now differs from it. [`kk doctor`](09-commands.md#kk-doctor) reports the same drift when it ships.
- [`kk automation revoke`](09-commands.md#kk-automation-revoke) clears the active policy. It only removes authority, so it needs no approval, and any credential of this user may call it.

A revoke stops new approvals. A `PolicyApproval` that was already issued stays valid until its short expiry, even after the policy is revoked or replaced. It does not survive a revoke of the credential it is bound to: after that, it can no longer be claimed.

This is the reason an agent cannot grant itself authority by editing a config file. An edited file that nobody applied changes nothing.

Like presenter enrollment, activation is hygiene (a good habit that prevents mistakes) under the [cooperative](02-invariants.md#workspaces-are-cooperative-isolation) same-[UID](appendix-a-glossary.md#ext-uid) model. It is not a security boundary. A malicious process running as the same user can read the [Admin credential](appendix-a-glossary.md#bootstrap-admin-credential) file or edit the database directly. Activation stops accidents and bugs, which is what this chapter promises.

See [`kk automation`](09-commands.md#kk-automation) for the commands.

## Sensitive reads

Same-thread [transcript](appendix-a-glossary.md#thread-transcript) reads, once transcript capture ships, use [`ThreadScoped<T>`](appendix-a-glossary.md#threadscoped-credential). Reading [thread](appendix-a-glossary.md#thread) U while authorized as thread T requires a [one-shot approval](#policyapproval) for that exact read. In a [policy rule](#what-a-rule-says), that operation is `sensitive-read`, and the plan carries the `cross-thread` [label](appendix-a-glossary.md#risk-label). The same rule covers sibling diffs, detailed audit arguments, and any other content that exposes working state.

For a thread-scoped or registration caller, the repo summary is the only cross-thread read available without approval. See [repo-summary read scope](appendix-a-glossary.md#repo-summary-read-scope).

An [automation credential](appendix-a-glossary.md#automation-credential) belongs to no thread, so it has no "own thread" to read. Without approval it may read the repo summary of every registered repo, and each registered thread's status and non-sensitive state. That is what [`kk status`](09-commands.md#kk-status), [`kk ls`](09-commands.md#kk-ls), [`kk events`](09-commands.md#kk-events), [`kk wait`](09-commands.md#kk-wait), and the diagnose step of [`kk repair`](09-commands.md#kk-repair) show: lifecycle and [cascade](appendix-a-glossary.md#cascade-reconciliation) state, the checkpoint relationship, open issues and their plans, and summary-class [events](appendix-a-glossary.md#ext-event-stream). Diagnosing a thread for repair also shows a narrow [recovery choice](05-cascade.md#recovery-steps) to callers who are allowed to diagnose. It returns the opaque [intent](appendix-a-glossary.md#intent) and plan ids (ids that reveal nothing else), exact [operation id](appendix-a-glossary.md#ext-operation), candidate [commit ids](appendix-a-glossary.md#ext-commit), and, for each candidate, one answer: did it keep the edits? These fields are available only from diagnosis. Paths, file content, [recovery bundles](appendix-a-glossary.md#recovery-bundle), and other intent details require a sensitive read.

The repo summary's complete field set is:

- repo and thread id, [display name](appendix-a-glossary.md#display-name), [bookmark](appendix-a-glossary.md#bookmark) display name, and the [followed](appendix-a-glossary.md#follows) parent's id/name;
- [lifecycle state](appendix-a-glossary.md#thread-lifecycle-states), three-valued [cascade state](05-cascade.md#one-authority-and-the-status-derived-from-it), [agent display state](appendix-a-glossary.md#agent-display-states), and [checkpoint relationship](appendix-a-glossary.md#checkpoint-relationship) (`current | behind | ahead | diverged`);
- [terminal target](appendix-a-glossary.md#terminal-target). It holds the [dedicated server](appendix-a-glossary.md#dedicated-rex-server)'s address and instance. It also holds the refs (ids) of the [terminal group](appendix-a-glossary.md#terminal-group) and agent [pane](appendix-a-glossary.md#ext-pane) in the current [binding](appendix-a-glossary.md#terminal-binding);
- one-line revision description;
- the category and timestamp of the last agent event, which Activity ordering uses;
- a `has_open_issue` boolean for `kk wait --for issue`, including on closed threads;
- after GitHub integration ships: [PR](appendix-a-glossary.md#ext-pull-request) number, PR state, and [CI](https://en.wikipedia.org/wiki/Continuous_integration) roll-up (one combined result).

The summary contains none of the following:

- transcript text;
- diff content or paths;
- sync-intent payloads or internals;
- audit arguments;
- prompts;
- tool content;
- model/[context-window](appendix-a-glossary.md#ext-context-window) telemetry (usage measurements);
- write methods.

`kk ls`, [`kk switch`](09-commands.md#kk-switch), [`kk log`](09-commands.md#kk-log), and future read-only renderers all consume this same row set for everything they say about a thread.

The revision lines `kk log` prints are a different kind of data. They come from the shared [jj](appendix-a-glossary.md#ext-jj) repository, which every [workspace](appendix-a-glossary.md#workspace) of the repo can already read with `jj log`. They expose nothing that the shared repository does not.

Adding a field is an authority-model change, not a renderer convenience.

## Command context and switch

The [CLI](appendix-a-glossary.md#ext-cli) resolves a contextual [thread](appendix-a-glossary.md#thread) as described in [Commands](09-commands.md#context-resolution) and loads only that thread's [credential](appendix-a-glossary.md#ext-credential). Outside a thread context, [repo-summary](appendix-a-glossary.md#repo-summary-read-scope) reads use a separate [registration capability](appendix-a-glossary.md#registrationscoped). It is a [least-privilege](https://en.wikipedia.org/wiki/Principle_of_least_privilege) one (it grants only what is needed). Commands that need stronger authority start the [approval flow](#two-phase-foreground-approval). A policy rule or a human at a foreground terminal then approves the plan, or the command [fails closed](appendix-a-glossary.md#fail-closed).

[`kk switch <thread>`](09-commands.md#kk-switch) does two things:

1. a summary-class lookup (one that reads only [repo-summary](#sensitive-reads) data) of the target thread's [terminal target](appendix-a-glossary.md#terminal-target);
2. a [caller-local focus](appendix-a-glossary.md#caller-local-focus) request, which [`kkd`](appendix-a-glossary.md#kkd) [relays](13-architecture/daemon.md#the-kiki-client-registry-and-focus-relay) (passes on) to the one [kiki client](appendix-a-glossary.md#kiki-client) that issued the command. That client then moves itself.

`kk switch` moves the kiki client that invoked it and no other. Each client's view is that client's own state. The [daemon](appendix-a-glossary.md#ext-daemon)'s list of attached clients is kept in memory only; it is navigation state, never authority. The command creates, closes, or changes no terminal resource. So selecting a thread does not require cross-thread mutation approval. Any [audit row](#audit) it writes records the invoker and the lookup. It does not turn switch into an Admin operation.

Moving someone else's view is a different act. Kiki does it only for the explicitly named [`kk switch --all-clients`](09-commands.md#moving-every-client), which asks every registered kiki client to move. It is never a fallback for the local form. Kiki never calls [Rex](appendix-a-glossary.md#rex)'s shared focus methods, and it never moves a [Rex app](appendix-a-glossary.md#rex-app). When the caller cannot be tied to exactly one attached kiki client, `kk switch` returns [`NoCallerClient`](appendix-a-glossary.md#nocallerclient) and moves no one. An [agent](appendix-a-glossary.md#ext-agent)'s [tool call](appendix-a-glossary.md#ext-tool-call) is such a caller. See [Terminal runtime · Caller-local focus](13-architecture/terminal-runtime.md#caller-local-focus).

## Terminal runtime authority

[Rex](appendix-a-glossary.md#rex) is the [terminal multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer) kiki uses. Rex's [socket](https://en.wikipedia.org/wiki/Unix_domain_socket) has a different authority model from kiki's, and kiki does not borrow it.

Any same-[UID](appendix-a-glossary.md#ext-uid) process that can reach the [dedicated server's](appendix-a-glossary.md#dedicated-rex-server) socket can create, close, relabel, or type into any [terminal group](appendix-a-glossary.md#terminal-group). That includes every [process](appendix-a-glossary.md#ext-process) running inside a [pane](appendix-a-glossary.md#ext-pane): the socket is a file under the user's own state directory, and any of the user's processes can find it. Rex's manual says that any connection to a server can do everything the server can. Rex has no access tokens yet, no per-thread [credential](appendix-a-glossary.md#ext-credential), and no plan-bound approval.

Kiki therefore draws the line on its own side:

- **Kiki's rules bind kiki's operations.** A lifecycle [saga](appendix-a-glossary.md#saga) closes a terminal group only inside an approved, journaled plan. This holds whatever the runtime would allow any other caller to do.
- **An unjournaled terminal change is external.** A terminal change kiki did not [journal](appendix-a-glossary.md#lifecycle-journal) is an external [projection](appendix-a-glossary.md#projection) change. It is observed, classified, and repaired under the same rules as a [`jj`](appendix-a-glossary.md#ext-jj) command run outside kiki. It is never treated as a kiki decision.
- **Nothing read from the runtime is authority.** The rule covers labels, [working directories](appendix-a-glossary.md#ext-working-directory), pane placement, Rex ids, Rex's program status, and anything a [Rex app](appendix-a-glossary.md#rex-app) shows. None of these ever authorizes a mutation, substitutes for a credential, or proves that a directory may be deleted.
  - A Rex ref may _locate_ the caller's contextual [thread](appendix-a-glossary.md#thread), as [Commands](09-commands.md#context-resolution) describes. It may do so only when it is observed under the current [server instance](appendix-a-glossary.md#server-instance) and matches a current binding.
  - What then authorizes the call is that thread's own credential.
- **A Rex action is not an approval.** A Rex [key binding](appendix-a-glossary.md#ext-keybinding), a Rex action, or a click in a Rex app may start a [`kk`](appendix-a-glossary.md#kk) process or change what that app shows. It is never a `HumanApproval`. It gives that process no authority beyond its own credential.
- **The [kiki client](appendix-a-glossary.md#kiki-client) adds no authority.** The client's [thread sidebar](appendix-a-glossary.md#thread-sidebar) and prefix key are ways to run commands inside the client's own `kk` process. They carry no authority beyond that `kk` process and its credential. Approval still requires an enrolled [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter) that owns its foreground terminal, or a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) that [`kkd`](appendix-a-glossary.md#kkd) issued under the activated policy.
- **Strong credentials stay out of panes.** Kiki never places an `ApprovalPresenter`, Admin, or [automation credential](appendix-a-glossary.md#automation-credential) in a pane's launch environment, a [pane launcher](appendix-a-glossary.md#pane-launcher)'s arguments, a [runtime label](appendix-a-glossary.md#runtime-label), or the [generated Rex configuration](11-configuration.md#the-generated-rex-configuration-file).
- **Two measures close the accidental path.** The [harness](appendix-a-glossary.md#harness) is started with every `REX_*` variable removed from its [environment](https://en.wikipedia.org/wiki/Environment_variable). Also, `kkd` refuses a confirmation from a presenter process that is a [descendant](appendix-a-glossary.md#ext-child-process) or [session](appendix-a-glossary.md#ext-session) member of any `agent` launcher. An [agent](appendix-a-glossary.md#ext-agent) that goes looking can still find the socket. These measures close the accidental path, not the deliberate one.

This is the cooperative model again, not enforcement against a same-UID adversary (attacker).

## Audit

Every [daemon](appendix-a-glossary.md#ext-daemon) [transport](13-architecture/grpc.md#transport) attempt (a call kiki receives) that can be parsed produces exactly one authoritative [SQLite](appendix-a-glossary.md#ext-sqlite) [audit row](appendix-a-glossary.md#ext-audit-log). The row records:

- the request id;
- the method/path;
- the [credential](appendix-a-glossary.md#ext-credential) and approval identity, when identifiable. The approval's kind is `Human` or `Policy`;
- the declared scope;
- a compact argument summary;
- the outcome;
- a timestamp.

Every [`PolicyApproval`](appendix-a-glossary.md#policy-approval) writes an audit row that also records the rule name, the policy [digest](appendix-a-glossary.md#ext-hash), the [principal](appendix-a-glossary.md#ext-principal), the operation, and the plan's [risk labels](appendix-a-glossary.md#risk-label). So the log always shows which rule approved which plan, and under which version of the policy.

Where the row goes depends on the request:

- [Unregister](09-commands.md#repo-registry), and attempts against a [fenced registration](appendix-a-glossary.md#registration-fence) (one closed to new work while kiki removes it), go to [`user_audit_log`](13-architecture/schema.md#tables). For other resolved repos, the row belongs to the repo's [`audit_log`](13-architecture/schema.md#publishing-config-credentials-and-approvals) table.
- Some requests belong to the per-user `user_audit_log` table in `~/.config/kiki/state.db` instead. They are:
  - [bootstrap](#admin);
  - approval-[presenter](#approvalpresenter) enrollment;
  - repo listing;
  - registration attempts before a repo exists;
  - unknown-repo targets;
  - requests that fail before repo resolution (working out which repo is meant).
- Automation setup is audited in `user_audit_log` as well: policy activation and revoke, and [automation credential](appendix-a-glossary.md#automation-credential) create, rotate, and revoke. The user database also keeps every activated policy with its digest, its [canonical](appendix-a-glossary.md#ext-canonical) text (the one fixed form), and whether the presenter or Admin activated it.
- Unauthenticated rows may carry null (empty) credential/approval ids and keep only a safe [fingerprint](appendix-a-glossary.md#ext-fingerprint) of the presented identity. Audit logging must not persist raw credentials.

An attempt is written to one sink (destination), never mirrored to both. If the target repo resolves during registration, the registration request stays in the user-level sink where it began. Later repo-scoped calls use the new per-repo sink.

The table is [append-only](appendix-a-glossary.md#ext-append-only) through the daemon [API](appendix-a-glossary.md#ext-api). That is an operational [invariant](appendix-a-glossary.md#ext-invariant), not tamper evidence (proof that nobody changed it). A same-[UID](appendix-a-glossary.md#ext-uid) process can still edit the database directly.

Who may read the audit log:

- Same-thread non-sensitive slices use [thread](appendix-a-glossary.md#thread) authority.
- Cross-thread or detailed reads require a [one-shot approval](#policyapproval). In a policy rule, the repo-wide detailed read is the `audit-log` operation.

A future export command may render the SQLite authority as [JSONL](https://jsonlines.org/). But no second audit store is authoritative: the SQLite table has the last word.

## Remote authority after v1

The [host](appendix-a-glossary.md#execution-host) checks each request against the device's grant (permission) for that [profile](appendix-a-glossary.md#profile).
It also checks what the requested action requires. For example, a device
can have permission to reach a [thread](appendix-a-glossary.md#thread) and still need a person's approval
to close it. The host's enrolled [presenter](#approvalpresenter) collects that approval. A viewer
on another machine needs its own way to prove the person confirmed the plan
before kiki can accept approval there. See [Remote access through profiles](13-architecture/remote-access.md#connecting-and-granting-access).

A remote grant never implies an [automation policy](appendix-a-glossary.md#automation-policy) rule. A host's activated
policy applies to remote callers only once a remote [principal](appendix-a-glossary.md#ext-principal) kind exists,
and that arrives with remote access. Until then, policy principals are local.
