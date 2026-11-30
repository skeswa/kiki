# gRPC service

[`kkd`](../appendix-a-glossary.md#kkd), kiki's background program, exposes a single stable [gRPC](https://grpc.io/) service over a unix [socket](../appendix-a-glossary.md#ext-unix-socket). gRPC is a [remote procedure call](https://en.wikipedia.org/wiki/Remote_procedure_call) ([RPC](../appendix-a-glossary.md#ext-rpc)) system: one program asks another to run a named method and gets a reply. A [unix socket](https://en.wikipedia.org/wiki/Unix_domain_socket) is a file-like connection between programs on one machine.

[`kk`](../appendix-a-glossary.md#kk), the [pane launcher](../appendix-a-glossary.md#pane-launcher), [`kk-hook`](../appendix-a-glossary.md#kk-hook), the optional [`ui`](../appendix-a-glossary.md#ui-role-pane) [pane](../appendix-a-glossary.md#ext-pane), and any future UI are all clients of this service. There is no privileged internal [API](../appendix-a-glossary.md#ext-api).

This service and the `kk` commands built on it are the complete surface of kiki. kiki is [headless](../appendix-a-glossary.md#headless): no [lifecycle](../appendix-a-glossary.md#thread-lifecycle-states) or safety method needs an attached [kiki client](../appendix-a-glossary.md#kiki-client), a [Rex app](../appendix-a-glossary.md#rex-app), a pane, or a desktop session. The two [kiki-client methods](#switch-and-attach) below exist only to move or open a view. A script or a continuous-integration ([CI](../appendix-a-glossary.md#ext-ci)) job is an ordinary client. It runs `kk` with an [automation credential](../appendix-a-glossary.md#automation-credential), a [credential](../appendix-a-glossary.md#ext-credential) made for callers that have no human and no [thread](../appendix-a-glossary.md#thread).

## Transport

- **Socket:** `~/.config/kiki/kkd.sock`, mode [`0600`](../appendix-a-glossary.md#ext-file-permissions). (Mode `0600` is a [Unix file permission](https://en.wikipedia.org/wiki/File-system_permissions) that lets only the owning user read and write.)
- **Protocol:** [gRPC](../appendix-a-glossary.md#ext-grpc) (`tonic`) with a proto3 [schema](../appendix-a-glossary.md#ext-schema) (the agreed shape of the messages). ([tonic](https://github.com/hyperium/tonic) is a [Rust](../appendix-a-glossary.md#ext-rust) gRPC library. proto3 is the [Protocol Buffers](https://protobuf.dev/) language that describes the messages.)
  - The schema is versioned by field-add discipline: changes add new fields. See [Protocol stability](#protocol-stability).
  - Server-streaming RPCs are used for event subscriptions. In a server-streaming RPC, the server keeps sending messages on one call.
- **[Credentials](../appendix-a-glossary.md#ext-credential):** filesystem permissions on the [socket](../appendix-a-glossary.md#ext-unix-socket) are necessary but not sufficient. [`AuthEnforcer`](crates.md#internal-layout-inside-kkd) checks the credential carried on every call.

## Surfaces

The proto (the [Protocol Buffers](../appendix-a-glossary.md#ext-protobuf) file) is divided by [capability class](../04-authority.md#credential-and-capability-classes). A [capability](https://en.wikipedia.org/wiki/Capability-based_security) here is the kind of permission a call needs.

- Every operational method declares its `ThreadScoped<T>` scope. (A [`ThreadScoped<T>` credential](../appendix-a-glossary.md#threadscoped-credential) is bound to one [thread](../appendix-a-glossary.md#thread).)
- Every operational method also declares whether it consumes (uses up) a `HumanApproval`. That [approval](../appendix-a-glossary.md#human-approval) is bound to the method, the target, and the argument digest (a [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of the arguments).
- Wherever this chapter says a method consumes a `HumanApproval`, a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) for the same plan satisfies it. A `PolicyApproval` is the one-shot (single-use) approval that [`kkd`](../appendix-a-glossary.md#kkd) issues when the active [automation policy](../appendix-a-glossary.md#automation-policy) allows the exact plan. [Authority](../04-authority.md#policyapproval) owns this rule and its exceptions. The exceptions are the methods on the Automation and Bootstrap surfaces below: they never accept a `PolicyApproval`.
- A method that consumes a one-shot approval also accepts an `AutomationScoped<name>` caller, which is a caller that presents an [automation credential](../appendix-a-glossary.md#automation-credential). The approval must be bound to that same [credential](../appendix-a-glossary.md#ext-credential). An automation credential can look up its own [prompt receipt](#follow-up-prompts). It can read repo summaries, list repos, stream repo events, read non-sensitive thread state, and call the diagnose methods. It may begin a plan with [`BeginApproval`](../appendix-a-glossary.md#beginapproval) for any registered repo or thread, for [`kk init`](../09-commands.md#kk-init), and for the user-scoped [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) plan. It is also accepted by the revoke, status, and list methods of the Automation surface. `ConfirmApproval`, the Bootstrap mutations, and the gated Automation mutations reject an automation credential by itself.
- Admin is accepted only by bootstrap (first setup) and approval-presenter enrollment methods, and by `BeginApproval` for the approval of `kk init`, when no thread or registration credential exists yet. It is also accepted by the two user-scoped `replace-terminal-server` calls, `DiagnoseServerRepair` and the `BeginApproval` for that plan, so they work from any directory. A caller that presents an automation credential uses that credential for `kk init` and for these two calls, not Admin. Admin can begin a presenter challenge on the gated setup methods, or call them directly with the explicit credential file. These are `ChangeDaemonInstallation`, `ApplyAutomationPolicy`, `CreateAutomationCredential`, and `RotateAutomationCredential`, which is how a machine with no human sets up automation. It never gives standing authority for ordinary operations, and operational methods still reject it. `kkd` checks the [Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential) against its record in the user-level database, `~/.config/kiki/state.db`, because Admin belongs to no one repo.

All local credential classes (thread, registration, automation, and Admin) may call `RevokeAutomationPolicy`, `RevokeAutomationCredential`, and, in [v1.x](../appendix-a-glossary.md#v1-x-polish), `RevokeEgressConsent`. These explicit exceptions need no approval, even when no policy is active.

| Surface                                                                                                | Methods (illustrative)                                                                                                                      | Capability                                                                                                                                                                                                                                                                                                   |
| ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Bootstrap                                                                                              | `EnrollApprovalPresenter`, `RecoverApprovalPresenter`, `ChangeDaemonInstallation`                                                           | Admin for enrollment or recovery; Admin or presenter-confirmed plan for an installation change                                                                                                                                                                                                               |
| Approval                                                                                               | `BeginApproval`, `ConfirmApproval`, `CancelApproval`                                                                                        | caller credential begins, and the reply carries a [`PolicyDecision`](../appendix-a-glossary.md#policy-decision) and, when the policy allows the plan, a `PolicyApproval`; enrolled foreground presenter confirms/cancels                                                                                     |
| Automation policy                                                                                      | `ApplyAutomationPolicy`, `GetAutomationStatus`, `RevokeAutomationPolicy`                                                                    | apply: the Admin bootstrap credential, or a `HumanApproval` confirmed by the enrolled presenter, never a `PolicyApproval`; status and revoke: any valid credential of this user, no approval                                                                                                                 |
| Automation credentials                                                                                 | `CreateAutomationCredential`, `RotateAutomationCredential`, `RevokeAutomationCredential`, `ListAutomationCredentials`                       | create and rotate: the same gate as apply; revoke and list: any valid credential of this user, no approval                                                                                                                                                                                                   |
| [Repo registry](../09-commands.md#repo-registry)                                                       | `RegisterRepo`, `UnregisterRepo`, `ListRepos`                                                                                               | summary registration capability; mutations consume `HumanApproval`                                                                                                                                                                                                                                           |
| Thread lifecycle                                                                                       | `NewThread`, `Close`, `Reopen`, `Destroy` (v1.x), `DiagnoseRepair`, `ApplyRepair`                                                           | `ThreadScoped<T>` where available; consequential plans consume `HumanApproval`                                                                                                                                                                                                                               |
| Repo repair                                                                                            | `DiagnoseRepoRepair`, `ApplyRepoRepair`                                                                                                     | [`RegistrationScoped<repo_id>`](../appendix-a-glossary.md#registrationscoped) or `ThreadScoped<T>` to diagnose; apply consumes a one-shot `HumanApproval` with repo scope                                                                                                                                    |
| [Follow-up prompts](../appendix-a-glossary.md#ext-prompt)                                              | `SubmitPrompt`                                                                                                                              | caller credential and one-shot approval for the exact turn                                                                                                                                                                                                                                                   |
| Thread reads (own)                                                                                     | `GetThreadState`, `StreamThreadEvents`, `GetCascadeStatus`                                                                                  | `ThreadScoped<T>`; `GetThreadState` and `GetCascadeStatus` also accept an automation credential for any registered thread and then return only non-sensitive state                                                                                                                                           |
| Repo summaries                                                                                         | `RepoThreadSummaries` (server-streaming)                                                                                                    | [least-privilege](../appendix-a-glossary.md#ext-least-privilege) [summary capability](../appendix-a-glossary.md#repo-summary-read-scope) for the same repo, or an automation credential for any registered repo                                                                                              |
| Repo events                                                                                            | `StreamRepoEvents` (server-streaming)                                                                                                       | the same capability as repo summaries; carries summary-class fields only                                                                                                                                                                                                                                     |
| Snapshot preparation                                                                                   | `SnapshotWorkspace`                                                                                                                         | Requester credential and its one-shot `snapshot` approval. The same authenticated requester may look up an existing request ID.                                                                                                                                                                              |
| [Cascade](../appendix-a-glossary.md#cascade-reconciliation) [hook](../appendix-a-glossary.md#ext-hook) | `PreToolUseDecision`, `MarkDelivered`, `MarkToolBatchComplete`                                                                              | `ThreadScoped<T>` plus exact [incarnation](../appendix-a-glossary.md#incarnation), [turn](../appendix-a-glossary.md#model-turn), and [batch](../appendix-a-glossary.md#tool-batch) identities                                                                                                                |
| Terminal server                                                                                        | `EnsureTerminalServer`                                                                                                                      | `RegistrationScoped<repo_id>` or `ThreadScoped<T>`; no approval; starts no [agent](../appendix-a-glossary.md#ext-agent)                                                                                                                                                                                      |
| Terminal server repair                                                                                 | `DiagnoseServerRepair`, `ApplyServerRepair`                                                                                                 | explicit Admin or an automation credential to diagnose and begin the user-wide plan from any directory; apply consumes a one-shot `HumanApproval` with user scope                                                                                                                                            |
| [Pane launcher](../appendix-a-glossary.md#pane-launcher)                                               | `ReportLauncherStarted`, `SuperviseLauncher` (bidirectional stream carrying `AwaitLaunchGate`), `ReportHarnessStarted`, `ReportHarnessExit` | `ThreadScoped<T>` plus the [provision nonce](../appendix-a-glossary.md#provision-nonce) for the first claim, one claim per `(provision_id, role)`, bound to the caller's [peer credentials](../appendix-a-glossary.md#ext-peer-credentials); after the claim is accepted, the accepted peer process identity |
| [Kiki client](../appendix-a-glossary.md#kiki-client)                                                   | `AttachClient` (bidirectional stream), `RequestFocus`                                                                                       | the same capability as repo summaries; no approval; navigation only, never authority                                                                                                                                                                                                                         |
| [Harness](../appendix-a-glossary.md#harness) startup                                                   | `ReportHarnessReady`                                                                                                                        | thread scope plus the incarnation id and, for a replacement, its one-use `startup_delivery_id`                                                                                                                                                                                                               |
| [Transcript](../appendix-a-glossary.md#thread-transcript) (v1.x)                                       | `ReadTranscript`, `SearchTranscript`                                                                                                        | same-thread `ThreadScoped<T>`; cross-thread read consumes `HumanApproval`                                                                                                                                                                                                                                    |
| Provider consent (v1.x)                                                                                | `ListEgressConsents`, `GrantEgressConsent`, `RevokeEgressConsent`                                                                           | Reads use caller scope. Revoke needs no approval and accepts any valid credential of this user. Grant requires the foreground presenter or a `PolicyApproval` from a rule that names the purpose and the provider.                                                                                           |
| [Publish](../07-publishing.md) (v1.x)                                                                  | `Publish`                                                                                                                                   | `ThreadScoped<T>` plus a one-shot approval bound to the exact remote plan                                                                                                                                                                                                                                    |
| [Audit](../12-observability.md#audit)                                                                  | `GetAuditLog`, `GetThreadAudit`                                                                                                             | non-sensitive same-thread slice; detailed or cross-thread read consumes `HumanApproval`                                                                                                                                                                                                                      |
| [Config](../11-configuration.md)                                                                       | `GetConfig`, later `SetConfig`                                                                                                              | least privilege for reads; consequential scope changes consume approval                                                                                                                                                                                                                                      |

The rest of this section explains the surfaces that need more than one line.

### Approval

A one-shot approval is how a [consequential operation](../appendix-a-glossary.md#consequential-operation) gets permission to run. It comes from one of two places: a human who confirms the plan, or the active [automation policy](../appendix-a-glossary.md#automation-policy). It has separate steps so that the [credential](../appendix-a-glossary.md#ext-credential) that requests an operation is never the one that confirms it.

- **[`BeginApproval`](../appendix-a-glossary.md#beginapproval)** does six things:
  - It authenticates the operation requester. The requester is a [thread](../appendix-a-glossary.md#thread) credential, a registration credential, an [automation credential](../appendix-a-glossary.md#automation-credential), or, for the cases listed above, Admin.
  - It performs an observational [preflight](../appendix-a-glossary.md#preflight), one that looks and does not change the work. It may persist (save) challenges and audit records. To build a plan, it does not [snapshot](../appendix-a-glossary.md#ext-snapshot) a [workspace](../appendix-a-glossary.md#workspace), [integrate](../appendix-a-glossary.md#deliberate-integration) [jj](../appendix-a-glossary.md#ext-jj) heads, or start [reconciliation](../appendix-a-glossary.md#cascade-reconciliation). [`SnapshotWorkspace`](../09-commands.md#kk-thread-snapshot) is a separate thread mutation (change) with its own claimed approval and journal. Preflight computes the [risk labels](../appendix-a-glossary.md#risk-label).
  - It stores a pending challenge: the saved plan that waits for an answer.
  - It evaluates the active automation policy against the caller’s [principal](../appendix-a-glossary.md#ext-principal), the repo, the operation, and the plan’s risk labels. [Consent](#provider-egress-consent) plans also require the normalized provider identity and current disclosure version. [`kkd`](../appendix-a-glossary.md#kkd) evaluates only its stored copy of the policy. It never reads the configuration file here. See [Authority](../04-authority.md#automation-policy).
  - It returns the display plan in the [daemon](../appendix-a-glossary.md#ext-daemon)'s one fixed ([canonical](../appendix-a-glossary.md#ext-canonical)) form, its [digest](../appendix-a-glossary.md#ext-hash), and its risk labels.
  - It returns a [`PolicyDecision`](../appendix-a-glossary.md#policy-decision): `Allowed{rule}`, `RequireHuman{rule}`, or `NoMatch`. `rule` is the name of the rule that decided.
- **`Allowed`.** `kkd` issues a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) in the same reply and in the same [transaction](https://en.wikipedia.org/wiki/Database_transaction) that stores the challenge. No one calls `ConfirmApproval`. The challenge is closed, so no second approval can come from it.
  - A `PolicyApproval` is bound to the same things as a `HumanApproval`: the caller's credential identity, the method, the target repo and thread, the [plan digest](../appendix-a-glossary.md#close-plan-fingerprint), and a short expiry. It is single-use.
  - The request field `require_human` tells `kkd` not to issue one. `kk --confirm` sets it. The reply still carries the decision, and the challenge stays open for the presenter.
- **`RequireHuman` or `NoMatch`.** `kkd` issues nothing. The only way forward is `ConfirmApproval`.
  - With a foreground terminal and an eligible requester, [`kk`](../appendix-a-glossary.md#kk) runs the presenter flow.
  - Without one, `kk` [fails closed](../appendix-a-glossary.md#fail-closed) with exit code 3. Its message names the operation, the plan's risk labels, and the reason: no rule matched, or rule `<name>` requires a human. See [exit codes](../09-commands.md#exit-codes).
- A challenge begun with an automation credential is never confirmable by a presenter. If policy gives no approval or the caller sets `require_human`, `kkd` returns the decision and closes the challenge without a grant. A person can start again with their ordinary credential.
- **`ConfirmApproval`** is accepted only with an enrolled [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter) credential and foreground-terminal proof.
  - It cannot change the stored plan.
  - It is refused when the presenter process is a descendant or [OS-session](../appendix-a-glossary.md#ext-session) member of any recorded `agent`-role [launcher](../appendix-a-glossary.md#pane-launcher). So a card cannot be confirmed from inside an [agent](../appendix-a-glossary.md#ext-agent)'s [process tree](../appendix-a-glossary.md#ext-child-process). An agent gets authority only through a policy rule whose principal matches its thread credential, including the wildcard `*`.
  - That check is cooperative hygiene, not a security boundary: it assumes that [programs of the same user cooperate](../04-authority.md#terminal-runtime-authority).
  - It never accepts an automation credential.
  - `ConfirmApproval` never performs the operation itself.
- The consequential method later claims the issued approval and its operation [journal](../appendix-a-glossary.md#lifecycle-journal) [atomically](../appendix-a-glossary.md#ext-atomic) (in one indivisible step). This step is the same for both kinds of approval.
- The policy replaces only the confirm step. Preflight, the plan digest, the [drift](../appendix-a-glossary.md#drift) and expiry checks, single use, the journal, and every safety proof run the same way. A policy can never make a plan run that a safety proof refuses.
- Operational methods reject presenter and [Admin credentials](../appendix-a-glossary.md#bootstrap-admin-credential).
- There is no other source of approval. No request field, [environment variable](../appendix-a-glossary.md#ext-environment-variable), or reusable [token](../appendix-a-glossary.md#ext-credential) approves a plan.

**Methods the policy never approves.** `kkd` does not evaluate the policy for `ApplyAutomationPolicy`, `CreateAutomationCredential`, `RotateAutomationCredential`, or `ChangeDaemonInstallation`. A `BeginApproval` for one of them always returns `NoMatch`. Those four methods, `EnrollApprovalPresenter`, and `RecoverApprovalPresenter` each refuse a `PolicyApproval`.

### Changing the daemon installation

The first install runs locally before there is a service to call. On rerun, the installed [daemon](../appendix-a-glossary.md#ext-daemon) checks the user [installation journal](schema.md#tables) (its saved record of changes) before treating a matching definition as an identical install. It resumes any pending authorized change and verifies that the requested daemon has answered after reload. With no pending change, an identical install starts the installed service if needed. Neither opens an approval challenge.

For a change, `ChangeDaemonInstallation` takes a request id and two [digests](../appendix-a-glossary.md#ext-hash): of the expected and of the proposed [service definition](../appendix-a-glossary.md#ext-service-manager) (the file that tells the service manager what to run). The local client builds the proposed definition from the installed kiki template. The running daemon builds it independently from that template and checks both digests under the installation [lock](../appendix-a-glossary.md#ext-lock). Clients cannot supply a custom service command. The plan names the service, executable, arguments, and both digests. A caller presents [Admin](../appendix-a-glossary.md#bootstrap-admin-credential) explicitly or consumes a [human approval](../appendix-a-glossary.md#human-approval) for that plan. For the presenter route, a [thread](../appendix-a-glossary.md#thread), registration, or explicit bootstrap [credential](../appendix-a-glossary.md#ext-credential) can begin the user-scoped challenge.

The daemon records the plan and its authority before replacing the definition or asking the service manager to reload it. It [serializes](../appendix-a-glossary.md#ext-serialize) changes (handles them one at a time). After restart it inspects the installed definition and running service, completes missing steps, and reports success only once the requested daemon answers. An unexpected third definition stops recovery for inspection. A retry of the same request returns its recorded result. A pending change to the same definition resumes even if the earlier client exited.

### Automation

The Automation surface manages the [automation policy](../appendix-a-glossary.md#automation-policy) and the [automation credentials](../appendix-a-glossary.md#automation-credential). [Commands](../09-commands.md#kk-automation) owns the `kk automation` commands that call it. [Configuration](../11-configuration.md#automation-keys) owns the `[automation]` keys.

**The gate.** `ApplyAutomationPolicy`, `CreateAutomationCredential`, and `RotateAutomationCredential` add authority. Each needs one of two things:

- **A presenter confirmation.** [`kk`](../appendix-a-glossary.md#kk) calls [`BeginApproval`](../appendix-a-glossary.md#beginapproval) for the method with a [thread](../appendix-a-glossary.md#thread), registration, or [Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential). The stored plan is the full [canonical](../appendix-a-glossary.md#ext-canonical) policy and its difference from the active one, or the [credential](../appendix-a-glossary.md#ext-credential)'s name. The enrolled presenter confirms it at a foreground terminal, and the method consumes the resulting `HumanApproval`. The challenge and the approval live in the [user database](schema.md#database-split), because these methods have no repository target.
- **The Admin bootstrap credential.** `kk` reads it from the file named by `--admin-credential-file` and presents it on the call. There is no challenge. This is the path for a machine that never has a human. `kk` never loads Admin by itself.

The methods:

- **`ApplyAutomationPolicy`** carries the `[automation]` tables that `kk` read from the user configuration file.
  - [`kkd`](../appendix-a-glossary.md#kkd) canonicalizes them into one fixed form and computes the policy [digest](../appendix-a-glossary.md#ext-hash).
  - In one [transaction](../appendix-a-glossary.md#ext-transaction), `kkd` marks the active [`automation_policies`](schema.md#tables) row superseded (replaced), inserts the new row, and swaps the policy it evaluates.
  - Editing the file changes nothing until this method succeeds. See [Authority](../04-authority.md#activating-a-policy).
- **`GetAutomationStatus`** returns the active policy's canonical text, its digest, who activated it (`Presenter` or `Admin`), and when.
  - `kk` may send the file's current `[automation]` tables with the request. `kkd` canonicalizes them and reports whether their digest differs from the active one.
  - It changes nothing.
- **`RevokeAutomationPolicy`** marks the active row superseded and inserts none. Afterward every [`PolicyDecision`](../appendix-a-glossary.md#policy-decision) is `NoMatch`. A [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) that was already issued stays valid until its short expiry.
- **`CreateAutomationCredential(name)`** makes a new secret. `kkd` stores only its hash in `automation_credentials` and writes the secret to `~/.config/kiki/automation/<name>.cred` with mode [`0600`](../appendix-a-glossary.md#ext-file-permissions).
- **`RotateAutomationCredential(name)`** replaces the secret and the file. The old secret stops working at once.
- **`RevokeAutomationCredential(name)`** marks the row revoked. Approvals bound to that credential can no longer be claimed.
- **`ListAutomationCredentials`** returns names and timestamps, never a secret or a hash.

The revoke methods only remove authority. So they need no approval, and they accept any valid credential of this user: thread, registration, automation, or Admin. The status and list methods accept the same credentials.

Every call on this surface writes a row to [`user_audit_log`](../12-observability.md#which-table-a-row-goes-to).

### Repair

Repair has a diagnose step and an apply step at each of three scopes. Diagnose changes nothing and returns the offered [repair plans](../appendix-a-glossary.md#repair-plan), each with a plan id. Apply runs one plan by its id. [Commands](../09-commands.md#every-issue-and-its-plan) owns the table of issues, plans, and approvals.

| Scope                                          | Methods                                     | CLI                                                          | Plans                                                                                                                                                                                                                                                                                                                                                                                         |
| ---------------------------------------------- | ------------------------------------------- | ------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| One [thread](../appendix-a-glossary.md#thread) | `DiagnoseRepair`, `ApplyRepair`             | `kk repair`, `kk repair --apply <plan-id>`                   | every per-thread plan, such as [`restart-terminal`](../appendix-a-glossary.md#restart-terminal), [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal), [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans), [`cleanup-failed-restart`](../appendix-a-glossary.md#cleanup-failed-restart), and the [bookmark](../appendix-a-glossary.md#bookmark) plans |
| One repo                                       | `DiagnoseRepoRepair`, `ApplyRepoRepair`     | `kk repair --repo`, `kk repair --repo --apply <plan-id>`     | repo-level plans; in v1 that is [`reanchor-history`](../appendix-a-glossary.md#reanchor-history)                                                                                                                                                                                                                                                                                              |
| The user's terminal server                     | `DiagnoseServerRepair`, `ApplyServerRepair` | `kk repair --server`, `kk repair --server --apply <plan-id>` | [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server)                                                                                                                                                                                                                                                                                                                |

- `kk repair --all` calls `DiagnoseRepair` for every thread in the caller's repo. It never crosses repos.
- `ApplyRepoRepair` needs a one-shot approval with repo scope. The repo is the caller's repo.
- `DiagnoseServerRepair` returns the `replace-terminal-server` plan. The plan lists every thread and every [process](../appendix-a-glossary.md#ext-process) that the replacement stops.
- `ApplyServerRepair` needs a one-shot approval. The plan is user-scoped (it acts for the whole user), not thread-scoped, so no thread [credential](../appendix-a-glossary.md#ext-credential) can authorize it alone. It stops the old server with [verified exit](../appendix-a-glossary.md#verified-exit) and then starts a new one.
- Every apply method claims its approval together with its operation journal, like any other consequential method.
- The three diagnose methods also accept an [automation credential](../appendix-a-glossary.md#automation-credential), for any registered repo or thread. They change nothing. An apply from that credential needs a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval). For a plan that needs a one-shot approval in every context, the rule must cover `repair:<plan-name>` by name, `repair:*`, or `*`. For a plan that needs none in the thread's own context, such as [`restart-agent`](../appendix-a-glossary.md#restart-agent), the rule must cover [`thread-op`](../appendix-a-glossary.md#thread-op) by name or `*`. See [Authority](../04-authority.md#the-thread-op-operation).
- A repair plan never asks a question during apply. A choice a plan needs, such as the target of a bookmark plan, is an argument of the apply call and part of the [plan digest](../appendix-a-glossary.md#close-plan-fingerprint).

For a [`RecoveryRequired`](../05-cascade.md#recovery-steps) [intent](../appendix-a-glossary.md#sync-intent), `DiagnoseRepair` returns the plan id, intent id, [operation id](../appendix-a-glossary.md#ext-operation), and candidate [commit ids](../appendix-a-glossary.md#ext-commit) with their edit-preservation results (whether each one keeps every saved edit). This diagnosis leaves out file paths and contents. [`BeginApproval`](../appendix-a-glossary.md#beginapproval) ties the selected full commit id and [recovery-bundle](../appendix-a-glossary.md#recovery-bundle) [fingerprint](../appendix-a-glossary.md#ext-hash) to the plan. `ApplyRepair` rechecks the candidate set, selected commit, and [workspace](../appendix-a-glossary.md#workspace) under the [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock) and the [repo jj lock](../appendix-a-glossary.md#repo-jj-lock) before [materializing](../appendix-a-glossary.md#materialization). [Drift](../appendix-a-glossary.md#drift) (a difference from the approved plan) requires fresh diagnosis and approval.

### Follow-up prompts

`SubmitPrompt(thread_id, incarnation_id, request_id, text, approval)` claims the approved plan and saves the request before handing text to the [harness](../appendix-a-glossary.md#harness). `kkd` checks before claiming the approval. It then [serializes](../appendix-a-glossary.md#ext-serialize) submission against lifecycle work, so the two never run at once. Under the [thread](../appendix-a-glossary.md#thread) [lock](../appendix-a-glossary.md#reconciliation-lock), `kkd` rejects a submission during an open lifecycle operation, repair, active [materialization](../appendix-a-glossary.md#materialization), [hard pause](../appendix-a-glossary.md#hard-pause), or incomplete [tool batch](../appendix-a-glossary.md#tool-batch). `kkd` admits a ready user turn when the [cascade](../appendix-a-glossary.md#cascade-reconciliation) is waiting for the next [hook](../appendix-a-glossary.md#ext-hook). Submission itself changes no [intent](../appendix-a-glossary.md#sync-intent) or [barrier](../appendix-a-glossary.md#delivery-barrier). The [adapter](../appendix-a-glossary.md#ext-adapter) must check readiness and submit as one harness operation so an intervening permission prompt cannot receive the text. The reply carries the outcome described by [`kk prompt`](../09-commands.md#kk-prompt).

On retry, `kkd` authenticates the same caller before releasing any recorded result. It checks for request-id reuse across all [credential](../appendix-a-glossary.md#ext-credential) generations (older and newer credentials). A different requester gets a generic refusal without a receipt or another send. The [CLI](../appendix-a-glossary.md#ext-cli) checks for a prior submission by caller, request id, thread, and text [digest](../appendix-a-glossary.md#ext-hash) before starting a new [preflight](../appendix-a-glossary.md#preflight). This lookup passes no [incarnation](../appendix-a-glossary.md#incarnation) id or approval and can only read the matching receipt for the authenticated caller. An existing receipt is returned even if the thread has since restarted. If the record is missing, the lookup reports that the request is new. Only a later approved submission may send it. `kkd` rejects reuse with different arguments. A replay needs no new approval and cannot submit a second turn. If acceptance is uncertain, `kkd` looks up the receipt in the original incarnation’s harness record. It never infers acceptance from screen contents, a hook acknowledgement, or the current incarnation’s status.

### Cascade hook

[`kk-hook`](../appendix-a-glossary.md#kk-hook) is a [stateless](../appendix-a-glossary.md#ext-stateless) client. Each run makes one call and exits. There is no separate hook-side process.

- [`kkd`](../appendix-a-glossary.md#kkd) owns the [`PassThrough`](../appendix-a-glossary.md#batch-admission) [cache](../appendix-a-glossary.md#ext-cache). It lives in `kkd`'s memory, keyed by [incarnation](../appendix-a-glossary.md#incarnation) and batch. So every `PreToolUseDecision` in one [tool batch](../appendix-a-glossary.md#tool-batch) gets the same answer from `kkd` itself.
- After a `kkd` restart the cache is gone. An incarnation that was already running before this `kkd` start may then send its first `PreToolUseDecision`. That call is an [unknown in-flight batch](harness-adapter.md#the-admission-cache), unless the [hook](../appendix-a-glossary.md#ext-hook) payload (the data it carries) proves it is the first call of a new [model turn](../appendix-a-glossary.md#model-turn).
- `kkd`, not the hook, performs the [hard pause](../appendix-a-glossary.md#hard-pause) and the replacement that follow. No [RPC](../appendix-a-glossary.md#ext-rpc) lets a client ask for either.
- [`hook_connect`](../11-configuration.md#timeout-keys) limits the time for connection and admission. On expiry the hook denies the call and records the gap. Only a reply of `PassThrough` for this exact batch permits the tool.

### Provider-egress consent

[Provider-egress consent](../appendix-a-glossary.md#provider-egress-consent) is the user's permission to send [transcript](../appendix-a-glossary.md#thread-transcript) text to a model provider. It is [durable](../appendix-a-glossary.md#ext-durable) privacy policy. It is not reusable operational [Admin](../appendix-a-glossary.md#bootstrap-admin-credential) authority.

- `GrantEgressConsent` uses the foreground presenter to bind an exact `(repo_id, thread_id, provider_identity, purpose, disclosure_version)` [tuple](../appendix-a-glossary.md#ext-tuple). The purpose is `catch_up | transcript_mcp`.
- A [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) can stand in for the presenter only when the rule that allowed it names the operation `consent:<purpose>` and lists the normalized provider identity. A `*` in a rule's operations never matches a consent operation. A plain configuration key still grants no consent. See [Authority](../04-authority.md#automation-policy).
- `RevokeEgressConsent` only takes permission away. It needs no approval, and it accepts any valid [credential](../appendix-a-glossary.md#ext-credential) of this user.
- Agent-facing [MCP](../appendix-a-glossary.md#ext-mcp) ([Model Context Protocol](https://modelcontextprotocol.io/)) cannot call grant or revoke methods.
- A missing consent returns `ConsentRequired` without transcript content.

### `RestartStartup` delivery

[`RestartStartup` delivery](../appendix-a-glossary.md#restartstartup-delivery-proof) is separate from the soft batch [barrier](../appendix-a-glossary.md#delivery-barrier). It delivers a saved message to a replacement [incarnation](../appendix-a-glossary.md#incarnation) (a new run of the [harness](../appendix-a-glossary.md#harness) [process](../appendix-a-glossary.md#ext-process)).

- The [launcher](../appendix-a-glossary.md#pane-launcher) is not replaced.
- The replacement incarnation receives the saved payload through the same `agent` launcher's next [launch specification](../appendix-a-glossary.md#launch-specification), with a one-use `startup_delivery_id`. The launch specification carries that id in the launcher environment, and the [session-start hook](../appendix-a-glossary.md#ext-hook) reports it.
- `ReportHarnessReady(replacement_incarnation_id, startup_delivery_id, payload_sha256)` proves only that the tagged startup message was installed in the ready process. It does not acknowledge the message.
- The acknowledgement is the first `PreToolUseDecision` of a [model turn](../appendix-a-glossary.md#model-turn) in that same replacement incarnation. [`kkd`](../appendix-a-glossary.md#kkd) matches the call to the tag by its incarnation id.
- Accepting the startup delivery is a [side effect](../appendix-a-glossary.md#ext-side-effect) of that first `PreToolUseDecision`. It is not a separate method. In one [transaction](../appendix-a-glossary.md#ext-transaction), `kkd` does three things:
  - it consumes the tag (the `startup_delivery_id`);
  - it acknowledges the [intent](../appendix-a-glossary.md#sync-intent);
  - it admits or blocks that tool according to the next unresolved intent.
- A ready report, process existence, or a call from any other incarnation is never evidence of acceptance.

### Terminal server

`EnsureTerminalServer` asks [`kkd`](../appendix-a-glossary.md#kkd) to find or start the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). ([Rex](../appendix-a-glossary.md#rex) is the terminal program that hosts kiki's terminals.)

- It returns the server's [socket](../appendix-a-glossary.md#ext-unix-socket) address, its instance id, and its peer identity `(pid, start_time)`. With these, [`kk`](../appendix-a-glossary.md#kk) can verify that it is talking to the same instance.
- [`kk attach`](../09-commands.md#kk-attach) calls it and then opens the [kiki client](../appendix-a-glossary.md#kiki-client), which connects to that socket as a Rex client.
- The server it returns may have no attached client at all. No method in this service needs one.
- `kk` never starts a server. It speaks Rex's control [API](../appendix-a-glossary.md#ext-api) over the returned socket and does not run the `rex` program, so Rex's autostart (starting a server by itself) can never happen.
- So the server is always started by `kkd`, with the regenerated `init.lua`, the fixed start flags, and the constructed environment described in [Daemon](daemon.md#the-dedicated-rex-server).
- The method creates no [terminal group](../appendix-a-glossary.md#terminal-group), starts no [agent](../appendix-a-glossary.md#ext-agent), restarts no [thread](../appendix-a-glossary.md#thread), and consumes no approval.

### Pane launcher

The [pane launcher](../appendix-a-glossary.md#pane-launcher) surface carries the provisioning protocol in [Terminal runtime](terminal-runtime.md#provisioning).

**The nonce.** A [nonce](https://en.wikipedia.org/wiki/Cryptographic_nonce) is a secret random value with a strictly limited use. Here it admits one claim per role. (See [provision nonce](../appendix-a-glossary.md#provision-nonce).)

- [`kkd`](../appendix-a-glossary.md#kkd) mints (makes) one nonce per [provision](terminal-runtime.md#provisioning), each time it sets up a group of terminals. It rotates the nonce, which gives a new [hash](../appendix-a-glossary.md#ext-hash), before any re-issued create call.
- The nonce reaches each role launcher through its [argv](../appendix-a-glossary.md#ext-argv) (the command's argument list). [Rex](../appendix-a-glossary.md#rex) has no per-terminal environment option, so there is no other way to pass it at launch.
- Rex's [API](../appendix-a-glossary.md#ext-api) never returns a program's arguments ([measured](terminal-runtime.md)), and the server runs with restore off, so Rex saves nothing. But a same-UID process (one running as the same user) can read the arguments from the OS process table, as it could read an environment. The nonce is not a secret boundary.
- The nonce is safe only for three reasons, within the [cooperative model](../04-authority.md#terminal-runtime-authority) (programs of the same user are trusted to cooperate).
  - It is single-use.
  - It admits one claim per role.
  - `kkd` accepts it only together with the process checks below, which bind it to the caller's [peer credentials](https://man7.org/linux/man-pages/man7/unix.7.html).
- Peer credentials are what the OS reports about the program on the other end of the [socket](../appendix-a-glossary.md#ext-unix-socket).
- `kkd` stores only the nonce's hash, in [`terminal_bindings.provision_nonce_hash`](schema.md#terminals-and-processes).
- A launcher's argv carries the `provision_id`, its role, and the nonce. The [thread](../appendix-a-glossary.md#thread) context variables are not in argv and not in the provisioning call. The launcher receives them through its gate.

**The methods.**

- **`ReportLauncherStarted`** presents the nonce and reports the [Rex session](../appendix-a-glossary.md#rex-session) id and the block id. The launcher reads its block id from `REX_BLOCK`, which Rex sets for every program it starts.
  - Before it sends the report, the launcher checks that its [working directory](../appendix-a-glossary.md#ext-working-directory) is the planned one. The reason: Rex silently starts a program in the home directory when the directory is missing. On a mismatch it claims nothing and exits.
  - `kkd` reads the caller's process identity from the connection's peer credentials, never from the request.
  - `kkd` accepts the report only if both of these hold:
    - the caller's [parent process](../appendix-a-glossary.md#ext-child-process) is the current [server instance](../appendix-a-glossary.md#server-instance)'s process; and
    - a fresh `terminal.process` query for the reported block, on a verified connection, names that caller as the block's `child`.
  - A report from a launcher whose parent is a previous server instance is refused.
  - Each report is handled in one [transaction](https://en.wikipedia.org/wiki/Database_transaction) when it arrives. There is no table of pending reports. The transaction accepts that launcher for `(provision_id, role)` and records its identity on `terminal_panes`. Exactly one launcher is accepted for each `(provision_id, role)`.
  - The [binding](../appendix-a-glossary.md#terminal-binding) becomes `Bound` in the transaction that accepts the `agent` claim. `agent` is the only [required role](../appendix-a-glossary.md#required-role).
  - A `shell` or [`ui`](../appendix-a-glossary.md#ui-role-pane) launcher that does not report within [`[timeouts] launcher_report`](../11-configuration.md#timeout-keys) (default `10s`) is recorded as absent. That raises a warning. It does not fail provisioning.
  - The report is [idempotent](../appendix-a-glossary.md#ext-idempotent), which means a repeat is safe. A repeat of an accepted report from the same peer process identity `(pid, start_time)` gets the same answer again.
  - A different process that presents for a role already claimed is refused.
  - The first accepted launcher fixes the binding's Rex session. A launcher reporting from another Rex session is refused.
  - A [unique index](../appendix-a-glossary.md#ext-database-index) over `(server_instance_id, group_ref)` for bindings that are not `Ended` keeps two bindings from naming one group.
  - Every refused caller **must** exit without starting anything.
  - For the `shell` and `ui` roles, this role-claim transaction is also what releases the launcher's gate. The reply carries the thread context variables to set, such as `KIKI_THREAD_ID`, and the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s address. The launcher sets those variables, and sets `REX_SERVER` to that address, when it starts the [shell](../appendix-a-glossary.md#ext-shell) or the `ui` process. So a `rex` command typed in that [pane](../appendix-a-glossary.md#ext-pane) reaches the right server.
  - After its claim is accepted, the launcher's later calls are authenticated by the accepted peer process identity.
- **`SuperviseLauncher`** is the `agent` launcher's long-lived stream to `kkd`. The launcher holds it for its whole life and reopens it after a [daemon](../appendix-a-glossary.md#ext-daemon) restart.
  - "The launcher answers" has one meaning everywhere: its OS identity is alive and not stopped, and this stream is open.
  - The stream is authenticated by the accepted peer process identity. Rotating the thread credential when an [incarnation](../appendix-a-glossary.md#incarnation) ends does not close it.
  - `AwaitLaunchGate` messages travel on the stream. Each one waits for a [launch gate](../appendix-a-glossary.md#launch-gate).
  - Each gate is one-use. There is one per incarnation, and the same accepted launcher awaits a new one for each replacement incarnation.
  - A second, separate transaction records the incarnation in `agent_sessions` and activates its gate. That transaction requires a `Bound` binding and, for a replacement, a passed [harness-remnant](../appendix-a-glossary.md#harness-remnant) check.
  - The stream then delivers the [launch specification](../appendix-a-glossary.md#launch-specification) that `kkd` computed through the [harness adapter](harness-adapter.md). The specification carries the thread context variables for the [harness](../appendix-a-glossary.md#harness), and it removes every `REX_*` variable.
  - After a daemon restart, an activated gate delivers the same specification to the same accepted launcher identity and to no other.
- **`ReportHarnessStarted`** records the harness's identity before the harness runs.
  - The launcher creates the harness child, held before exec (before the harness program starts running), and reports the child's [pid](../appendix-a-glossary.md#ext-process).
  - `kkd` verifies through the OS that the process is that launcher's child, records its `(pid, start_time)` on `agent_sessions`, and replies.
  - Only then does the launcher release the child.
  - The launcher reports process facts only.
  - A repeat from the same launcher, for the same incarnation and the same child identity, is accepted and changes nothing.
  - A launcher that already holds a recorded child ignores a gate specification that is delivered again. It reports the existing child.
- **`ReportHarnessExit`** reports the harness child's [exit status](../appendix-a-glossary.md#ext-exit-code).
  - It retires the incarnation (marks that run ended) without acknowledging any delivery and sets [`AgentStatus`](../appendix-a-glossary.md#agentstatus) to `Crashed`.
  - It does not end the `agent` role, and the thread's lifecycle is unchanged.
  - `kkd` authenticates the report by the launcher's accepted peer process identity. So the credential rotation described next does not reject it.
  - The launcher then re-reads the thread credential file. `kkd` replaced that file's contents [atomically](../appendix-a-glossary.md#ext-atomic), at the same stable path, when the incarnation ended.
  - The launcher then awaits the next gate.
  - `kkd` does not depend on the report. A harness that dies unreported is found by [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor).

**The end of a role.** No method reports the end of a role. `kkd` observes it from the claiming launcher's process identity. When that identity ends, or its binding or server instance is lost, the `agent` role ends and the thread raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing).

### Harness startup

`ReportHarnessReady` is sent by [`kk-hook`](../appendix-a-glossary.md#kk-hook) from the [harness](../appendix-a-glossary.md#harness)'s [session-start hook](../appendix-a-glossary.md#ext-hook) event, not by the [launcher](../appendix-a-glossary.md#pane-launcher).

- It carries the [incarnation](../appendix-a-glossary.md#incarnation) id and the settings and hook [fingerprints](../appendix-a-glossary.md#ext-hash). For a replacement started by [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof), it also carries the `startup_delivery_id`.
- [`kkd`](../appendix-a-glossary.md#kkd) waits for it up to [`[timeouts] ready_handshake`](../11-configuration.md#timeout-keys) (default `60s`) from launch. On expiry a creation becomes [`CreateFailed`](../03-threads.md#lifecycle-states), and a restart takes its own failure state.
- It records readiness, not the [pid](../appendix-a-glossary.md#ext-process).
- The [transaction](../appendix-a-glossary.md#ext-transaction) that commits it re-reads the launcher's OS identity and the open [`terminal_servers`](schema.md#tables) row. It fails if either no longer matches.

None of the launcher methods makes a [thread](../appendix-a-glossary.md#thread) `Active`.

- Entering `Active` requires the matching `ReportHarnessReady` handshake.
- Staying `Active` requires a `Bound` binding on the current [server instance](../appendix-a-glossary.md#server-instance) with a live `agent` role launcher.

### Switch and attach

There is **no** mutating `Switch` [RPC](../appendix-a-glossary.md#ext-rpc). [`kkd`](../appendix-a-glossary.md#kkd) does not own focus. Each [kiki client](../appendix-a-glossary.md#kiki-client) keeps its own view ([thread](../appendix-a-glossary.md#thread), window, focused [pane](../appendix-a-glossary.md#ext-pane)) in its own process. `kkd` only [relays](../appendix-a-glossary.md#ext-relay) a request to the right client, and that client moves itself. kiki never calls [Rex](../appendix-a-glossary.md#rex)'s shared focus methods.

The [CLI](../appendix-a-glossary.md#ext-cli) splits [switch](../09-commands.md#kk-switch) into two parts:

- a summary-class lookup (one that reads only [summary fields](../appendix-a-glossary.md#repo-summary-read-scope)), which returns the target thread's [terminal target](../appendix-a-glossary.md#terminal-target); and
- a [caller-local focus](../appendix-a-glossary.md#caller-local-focus) request, `RequestFocus`, that `kkd` relays to the calling kiki client.

The terminal target is the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server)'s [socket](../appendix-a-glossary.md#ext-unix-socket) address, its instance id, and the current binding's [Rex session](../appendix-a-glossary.md#rex-session) id and `agent` block id.

- The kiki client verifies the instance id and the peer identity of the server it connects to against the target before it shows the thread.
- The target is a locator, valid only within that instance. It carries no authority.
- Selecting a thread consumes no [human approval](../appendix-a-glossary.md#human-approval) and mutates no terminal.
- `kk attach` uses the same lookup to choose its initial target.

**`AttachClient`** is the stream a kiki client holds open for as long as it is attached.

- On it the client registers with `kkd` and reports which pane (which Rex block) it is focused on, each time that changes.
- On it `kkd` sends the client focus requests. The client then moves its own view.
- The registry of attached clients lives in `kkd`'s memory only. It is navigation state, never authority. No approval, proof, or lifecycle step reads it. When the stream closes, the registration is gone. After a `kkd` restart, each client opens the stream again.

**`RequestFocus`** is the call behind `kk switch`. It names a target thread. `kkd` works out which client is the caller, in this order:

1. A command issued inside a kiki client, from its [overlay](../appendix-a-glossary.md#overlay-tui) or its sidebar, names that client's own registration. That client is the caller.
2. A command typed in a pane names its block through `REX_BLOCK`. `kkd` verifies the claim: the caller's process, read from [peer credentials](#pane-launcher), must descend from that block's `child` process (be started by it, directly or through other programs). The caller is then the one registered client that is focused on that block.

- Zero matching clients, or more than one, gives the result [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient). `kk switch` then moves no one and exits with [code 4](../09-commands.md#exit-codes).
- An [agent](../appendix-a-glossary.md#ext-agent)'s [tool call](../appendix-a-glossary.md#ext-tool-call) has no `REX_BLOCK`, because the [launch specification](../appendix-a-glossary.md#launch-specification) removes it from the [harness](../appendix-a-glossary.md#harness)'s environment. So it resolves `NoCallerClient`. A script outside any pane does too.
- `kk switch --all-clients` is the explicit form. `kkd` then sends the request to every registered client.
- `RequestFocus` is navigation only. It carries no authority, consumes no approval, changes no database row, and makes no call to Rex. It needs no feature from the runtime.
- Switch and attach are the only commands that need a kiki client, and they exist only to move or open a view.

### Repo summaries

`RepoThreadSummaries` returns exactly the non-sensitive fields listed in [Authority](../04-authority.md#sensitive-reads).

- Its proto message is shared by `kk ls`, `kk log`, switch and attach lookup, the [kiki client](../appendix-a-glossary.md#kiki-client)'s [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [overlay](../appendix-a-glossary.md#overlay-tui), and the optional [`ui`](../appendix-a-glossary.md#ui-role-pane) [pane](../appendix-a-glossary.md#ext-pane).
- Renderers cannot add fields by calling a method that needs more authority.
- `--json` on a command prints the same message as [JSON](https://en.wikipedia.org/wiki/JSON). It changes rendering only. So the thread sidebar, the overlay, and the `ui` pane show nothing that a command cannot print.
- An [automation credential](../appendix-a-glossary.md#automation-credential) may read the summaries of every registered repo. Through this method it reads no more fields than a registration [credential](../appendix-a-glossary.md#ext-credential) does.
- An automation credential may also read each registered [thread](../appendix-a-glossary.md#thread)'s status and non-sensitive state, through `GetThreadState`, `GetCascadeStatus`, and the diagnose methods. This is what `kk status` and `kk repair` without `--apply` need. Those replies never carry [transcript](../appendix-a-glossary.md#thread-transcript) text, diff content, detailed audit arguments, or [sync-intent](../appendix-a-glossary.md#sync-intent) payloads (the messages they carry) to it. Such a read needs a `sensitive-read` rule.
- [Rex](../appendix-a-glossary.md#rex) is not a client of this service. [`kkd`](../appendix-a-glossary.md#kkd) publishes only the [runtime label](../appendix-a-glossary.md#runtime-label) to it, one way, through [`TerminalRuntime`](../appendix-a-glossary.md#terminalruntime).

(The [MCP](../appendix-a-glossary.md#ext-mcp) transcript surface, when it ships, lives on a separate [socket](../appendix-a-glossary.md#ext-unix-socket); see [Roadmap](../16-roadmap.md).)

## Streaming events

UIs subscribe through server-streaming [RPCs](../appendix-a-glossary.md#ext-rpc) rather than [polling](../appendix-a-glossary.md#ext-polling) (asking again and again):

- `StreamThreadEvents(thread_id)`: state transitions, [cascade](../appendix-a-glossary.md#cascade-reconciliation) events, and [transcript](../appendix-a-glossary.md#thread-transcript) appends for one [thread](../appendix-a-glossary.md#thread).
- `RepoThreadSummaries(repo_id)`: one-line summaries for sibling threads in the same repo. It is used by `kk ls`, the [overlay](../appendix-a-glossary.md#overlay-tui), and the optional [`ui`](../appendix-a-glossary.md#ui-role-pane) [pane](../appendix-a-glossary.md#ext-pane).
- `StreamRepoEvents(repo_id)`: the events of every thread in one repo, on one stream. An optional thread filter narrows it to one thread.
  - Each event carries its kind, its thread id, its sequence numbers, its time, and summary-class fields only. It never carries transcript text or any other [sensitive read](../04-authority.md#sensitive-reads).
  - It accepts the same [credentials](../appendix-a-glossary.md#ext-credential) as `RepoThreadSummaries`: a thread or registration credential for its own repo, or an [automation credential](../appendix-a-glossary.md#automation-credential) for any registered repo.

On reconnect, `kkd` authenticates the caller for the requested stream and filter again. It checks the [cursor](../appendix-a-glossary.md#ext-cursor) (a saved place in the stream) against that scope before reading rows. A cursor grants no read authority.

`StreamThreadEvents.seq` is backed by the [`thread_events`](schema.md#thread-events) table in the repo database. [`kkd`](../appendix-a-glossary.md#kkd) writes each event as a row and takes `seq` from that row. So `seq` keeps counting up across a `kkd` restart, and a client that reconnects can tell exactly which events it missed.

`StreamRepoEvents` orders by `repo_seq` across the [registration](../09-commands.md#repo-registry), even with a thread filter. `StreamThreadEvents` uses the thread's `seq`. Each stream emits a versioned cursor bound to its registration [UUID](../appendix-a-glossary.md#ext-uuid), resolved thread filter, projection (here, [summary or detail](../09-commands.md#kk-events)), and last position. On resume, `kkd` accepts only that scope. It replays rows strictly after the position, then follows new rows without a gap where the replay ends.

**`kk events`.** The [CLI](../appendix-a-glossary.md#ext-cli) always selects `StreamRepoEvents` for summary output, wherever it runs. Only `--detail --thread <t>` selects `StreamThreadEvents`, which requires the target thread's own credential. `--since` takes the returned cursor.

**`kk wait`.** [`kk wait`](../09-commands.md#kk-wait) needs no method of its own. [`kk`](../appendix-a-glossary.md#kk) subscribes to `StreamRepoEvents` with the thread filter, then reads the thread's current summary, and then follows the stream until the summary shows the wanted state. Subscribing first means no change can slip between the read and the stream. An already-open issue is observable through the summary’s `has_open_issue` field. Every wait state is a summary-class field, so an automation credential can wait. The [timeout](../appendix-a-glossary.md#ext-timeout) is counted by `kk`: [exit code](../appendix-a-glossary.md#ext-exit-code) 0 when the state is reached and 6 on timeout.

**Audit.** [Audit](../12-observability.md#audit) interception happens before method dispatch. That is, the audit layer sees every call before the call is routed to a method.

- Before opening a repo database, `kkd` checks the [registration fence](../09-commands.md#what-it-removes), which blocks requests to a repo that is being removed. Unregister and attempts against a fenced registration write one user [audit row](../appendix-a-glossary.md#ext-audit-log). Other requests with a resolved repo write one repo audit row.
- Bootstrap, registry-wide, unknown-repo, and pre-resolution failures (before the repo is known) write to `user_audit_log` in the per-user database. So do policy activation and revoke, and the creation, rotation, and revoke of an automation credential.
- The audit row of a [`BeginApproval`](../appendix-a-glossary.md#beginapproval) that issues a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval) records the rule name, the policy [digest](../appendix-a-glossary.md#ext-hash), the [principal](../appendix-a-glossary.md#ext-principal), the operation, and the [risk labels](../appendix-a-glossary.md#risk-label).
- Logging an unidentified caller uses a safe [fingerprint](../appendix-a-glossary.md#ext-hash) and a null (empty) credential id, never raw credential bytes.

## Protocol stability

The proto file is the contract. Proto3 [forward-compatibility rules](https://protobuf.dev/programming-guides/proto3/#updating) apply, so old and new programs can still talk:

- never reuse field numbers;
- never narrow types (never make a field hold less than before);
- prefer adding new methods over changing existing semantics (what a method means).

Breaking changes require a new service version. The [daemon](../appendix-a-glossary.md#ext-daemon) **may** host both versions during a transition.

## Future surfaces

A native [GUI](../appendix-a-glossary.md#ext-gui) (a desktop app with windows) on the same host can consume the unix-socket [gRPC](../appendix-a-glossary.md#ext-grpc) service directly.

A remote client will use the same rules for calling methods and getting
approval. The host must also verify which device sent each request and
check that its [grant](remote-access.md#connecting-and-granting-access) covers the profile and target. The first connection
to test uses Secure Shell ([SSH](../appendix-a-glossary.md#ext-ssh)) restricted to a kiki command.
See [Remote access through profiles](remote-access.md).

A remote grant never implies a policy rule. In v1 every policy [principal](../appendix-a-glossary.md#ext-principal) is
local. A host's activated [automation policy](../appendix-a-glossary.md#automation-policy) applies to remote callers only
once a remote principal kind exists, and that arrives with remote access.
