# State schema

kiki keeps its state in two [SQLite](https://www.sqlite.org/) databases. SQLite is a small database engine that stores a whole database in one file.

- Every table is versioned through [migrations](https://en.wikipedia.org/wiki/Schema_migration). A migration is a scripted change to the layout of a database.
- When the [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) (kiki's background program, [`kkd`](../appendix-a-glossary.md#kkd)) restarts, it recovers by reading from sqlite.
- Because of this, [threads](../appendix-a-glossary.md#thread) survive crashes and reboots.

## Database split

One database belongs to the user. The other belongs to one registered repository, and there is one of those per repository.

| Path                                      | Scope    | Contents                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------------------------- | -------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `~/.config/kiki/state.db`                 | per-user | repo registry; facts about the [daemon](../appendix-a-glossary.md#ext-daemon); terminal [server instances](../appendix-a-glossary.md#server-instance); the [Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential); [presenters](../appendix-a-glossary.md#approvalpresenter); [automation policies](../appendix-a-glossary.md#automation-policy) and [credentials](../appendix-a-glossary.md#ext-credential); the [audit](../appendix-a-glossary.md#ext-audit-log) of calls that name no repo |
| `~/.config/kiki/repos/<repo_id>/state.db` | per-repo | [threads](../appendix-a-glossary.md#thread), thread events, [terminal bindings](../appendix-a-glossary.md#terminal-binding), process records, [agent](../appendix-a-glossary.md#ext-agent) sessions, [transcripts](../appendix-a-glossary.md#thread-transcript), [cascades](../appendix-a-glossary.md#cascade-reconciliation), audit                                                                                                                                                                            |

Both databases live under `~/.config/kiki/`. This is kiki's centralized state directory.

- The source repo's own filesystem holds no kiki state.
- The per-repo `state.db` lives at `~/.config/kiki/repos/<repo_id>/state.db`.
- `<repo_id>` is a [UUID](../appendix-a-glossary.md#ext-uuid) (a long random id). kiki assigns it at [`kk init`](../09-commands.md#kk-init) and records it in the per-user `repos` table.
- The user-level database knows which repos [`kkd`](../appendix-a-glossary.md#kkd) watches.
- The per-repo database holds everything that lasts only as long as the repo's registration.

### What happens when the source repo is moved

The `<repo_id>` [UUID](../appendix-a-glossary.md#ext-uuid) gives the centralized directory a stable name during one registration. The name is opaque: it says nothing about the repo. It is **not** an identity that survives the source repo being moved outside kiki.

kiki leaves no marker file inside the source repo. So the only way it can find a registered repo again is the repo's `canonical_path` (its full path, with all [symbolic links](../appendix-a-glossary.md#ext-symlink) followed).

If the user moves the tree with `mv`:

- [`kk`](../appendix-a-glossary.md#kk) run from the new location reports the repo as unregistered, because no `canonical_path` matches.
- The earlier `<repo_id>` and its centralized state stay in `~/.config/kiki/repos/<old_repo_id>/` until `kk repo unregister` is run against the original path.

v1 offers two ways to recover:

1. Move the source tree back, so the registered `canonical_path` matches again.
2. If the registration passes the checks for live work and unfinished recovery, run `kk repo unregister`, then run `kk init` at the new location. This starts a fresh registration with a new `repo_id`.

`kk repo unregister` has two modes:

- By default, it removes both the registry row and the centralized state directory.
- With `--keep-state`, it keeps the directory on disk so a person can inspect it by hand. kiki offers no managed recovery from it. A later `kk init` at the same [canonical](../appendix-a-glossary.md#ext-canonical) path creates a fresh `<repo_id>` with no link to the preserved bytes.

See [Commands · Repo registry](../09-commands.md#repo-registry). A `kk repo relocate` command that handles a move is not in v1.

## Tables

The list below describes whole tables. The exact meaning of each column comes from the chapters that describe behavior.

Each entry below has the same shape: what the table stores, its columns, and then its rules, one per bullet. A `?` after a column name means the column may be empty (null).

### Per-user (`~/.config/kiki/state.db`)

- **`repos`**: the registry of source repositories that kiki knows about.
  - Columns: `(repo_id, canonical_path, registered_at, opt_in_metadata)`.
  - `repo_id` is a [UUID](../appendix-a-glossary.md#ext-uuid) assigned at [`kk init`](../09-commands.md#kk-init). It is the key for the per-repo state directory at `~/.config/kiki/repos/<repo_id>/`.
  - `canonical_path` is the realpath (the full path with all [symbolic links](../appendix-a-glossary.md#ext-symlink) resolved) of the registered source repo at registration time. When someone runs kiki later, this path is the only thing that can match the run to this row.
  - `repo_id` is stable for the life of the registration. This keeps the centralized directory's name from changing while kkd is running.
  - `repo_id` is **not** preserved across [`kk repo unregister`](../09-commands.md#repo-registry) + `kk init`. That pair is a fresh registration with a new UUID.
  - kiki cannot detect by itself that someone moved the source tree with `mv`. See [the move rules](#what-happens-when-the-source-repo-is-moved).

- **`daemon_meta`**: facts about the [daemon](../appendix-a-glossary.md#ext-daemon) itself.
  - It holds daemon startup info, the last-known [socket](../appendix-a-glossary.md#ext-unix-socket) path, and the [schema](../appendix-a-glossary.md#ext-schema) version.

- **`terminal_servers`**: one row per lifetime of the [dedicated terminal server](../appendix-a-glossary.md#dedicated-rex-server), started or observed. Each lifetime is a [server instance](../appendix-a-glossary.md#server-instance).
  - Columns: `(server_instance_id?, state: Starting | Open | Unverified | Ended, runtime_kind, socket_path, peer_pid?, peer_start_time?, runtime_version?, protocol?, capabilities_json?, first_seen_at, ended_at?, ended_reason?)`.
  - **States.**
    - [`kkd`](../appendix-a-glossary.md#kkd) writes the row in state `Starting` before it [spawns](../appendix-a-glossary.md#ext-fork) a server. The instance id, peer, and version columns are still empty.
    - `kkd` moves the row to `Open` once it has read the server's peer identity and its `server.status` (Rex's report about itself). That [transaction](../appendix-a-glossary.md#ext-transaction) fills the instance id, peer, and version columns.
    - So a `kkd` crash between the spawn and the first connection is recoverable. On restart, `kkd` finds the `Starting` row and connects to the recorded socket. It either completes the row from the peer identity and status it reads, or ends the row as a failed start.
    - `Unverified` is the state of a row for a peer that `kkd` did not start. kiki provisions nothing on that server. The row never moves to `Open`; it only moves to `Ended`.
    - `Ended` is final. An ended row is never reopened.
    - At most one row is not `Ended`.
  - **Replacement.** This rule applies when `[terminal] rex_bin` or `[paths] rex_dir` [changes](../11-configuration.md#changing-a-terminal-key-while-a-server-is-running) while a row is `Open`. It also applies when the current row is `Unverified`.
    - `kkd` does not start a second server and writes no new row. It keeps the old instance, reports that a change is pending, and requires the user-scoped [`replace-terminal-server`](../appendix-a-glossary.md#replace-terminal-server) plan ([`kk repair --server`](../09-commands.md#the-terminal-server-replace-terminal-server)).
    - That plan lists every [thread](../appendix-a-glossary.md#thread) and process the replacement stops, and it needs a one-shot approval (usable one time).
    - The plan stops the old server with [verified exit](../appendix-a-glossary.md#verified-exit), ends its row, and then starts a new one through `Starting`.
    - Its journal lives in `user_approved_operations`, because it has no repository target.
  - `server_instance_id` is the `instance_id` that [Rex](../appendix-a-glossary.md#rex) reports in `server.status`. Rex gives every server start a new one (measured). kiki does not trust the value by itself. `kkd` accepts it only when two checks pass: the socket peer's `(pid, start_time)` is the process `kkd` started, and the `pid` in `server.status` equals that peer pid. (A socket peer is the process on the other end of a [Unix domain socket](https://en.wikipedia.org/wiki/Unix_domain_socket); a pid is a [process id](https://en.wikipedia.org/wiki/Process_identifier).)
  - The `server_instance_id` column is empty only while the row is `Starting`. At most one row is not `Ended`, so a `Starting` row is found by its state. An `Unverified` row stores the `instance_id` the unverified server reported, and it stays `Unverified`.
  - The server is per-user, so the row lives in this database. Per-repo rows name it by `server_instance_id`.
  - Identity is the `server_instance_id` together with the socket peer's `(peer_pid, peer_start_time)`. kiki verifies both on every connection.
  - A socket path, a label, or a version string is never identity. There is no [Rex](../appendix-a-glossary.md#rex) session name: Rex needs none, and the server is found by its `socket_path` under that directory.
  - `runtime_version`, `protocol`, and `capabilities_json` are the values read when that instance started. `runtime_version` is the Rex version the server reported. `protocol` is the control [API](../appendix-a-glossary.md#ext-api) revision that `kkd` and the server agreed on in the connection handshake (the first messages). `capabilities_json` records the [`RuntimeCapabilities`](terminal-runtime.md#terminalruntime) (the features kiki may use) that kiki worked out from that revision and from the method list the server reported. kiki never decides that a feature exists by sending a parameter and seeing no error, because Rex accepts unknown parameters silently (measured).
  - A server `kkd` started is recognised by the instance id and peer identity on its `Open` row.
  - If the socket's peer or the reported `instance_id` differs from the `Open` row, the peer is a server `kkd` did not start. kiki ends the `Open` row and inserts a new row in `Unverified` for the new peer. kiki does not try to prove again that the old instance's terminals survived. Each repo database ends the [bindings](../appendix-a-glossary.md#terminal-binding) of the old instance and raises [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing).
  - kiki provisions (sets up) nothing on an `Unverified` server. The fix is `replace-terminal-server`, and after it [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) for each thread.
  - An instance change where `kkd` itself started the new server, for example after a server crash, goes through `Starting` to `Open`. The new server starts empty, because kiki always runs it with restore off. Each thread then needs only `restart-terminal`.
  - The [`TerminalRuntime`, `TerminalClient`, and `ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor) [traits](https://doc.rust-lang.org/book/ch10-02-traits.html) are defined in [`kiki-core`](crates.md#why-four-crates). `RexRuntime` is the [adapter](../appendix-a-glossary.md#ext-adapter) for Rex. `runtime_kind` names the adapter that observed the row, and its value is `rex`.
  - No table records the attached [kiki clients](../appendix-a-glossary.md#kiki-client). `kkd` keeps that registry in memory only. It is navigation state for [caller-local focus](../appendix-a-glossary.md#caller-local-focus), never authority, and a `kkd` restart simply empties it until each client registers again.
  - See [Terminal runtime](terminal-runtime.md#identity).

- **`user_credentials`**: the [bootstrap Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential).
  - Columns: `(cred_id, kind: 'Admin', credential_hash, issued_at, revoked_at?)`.
  - The `Admin` [credential](../appendix-a-glossary.md#ext-credential) belongs to the user, not to a repository. So it lives in this database and never in a per-repo `credentials` table.
  - Admin is accepted only by the bootstrap (first setup), presenter-enrollment, and presenter-recovery endpoints, and by [`BeginApproval`](../appendix-a-glossary.md#beginapproval) for the approval of `kk init`. (An endpoint is one call that `kkd` answers.) No thread or registration credential exists yet at that point. It is also accepted by the diagnose call and the `BeginApproval` of the user-scoped `replace-terminal-server` plan, which work from any directory.
  - Admin can begin a presenter challenge (a plan that waits for a human's yes) or directly authorize an installation change, policy activation, or credential creation or rotation. See `automation_policies` and `automation_credentials` below.
  - Operational calls cannot substitute Admin for [human approval](../appendix-a-glossary.md#human-approval) or for a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval).

- **`approval_presenters`**: enrollments (registrations) of foreground channels, the ways kiki can reach a human who is at a terminal. A presenter (an [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter)) is an interactive [CLI](../appendix-a-glossary.md#ext-cli) or [TUI](../appendix-a-glossary.md#ext-tui) through which a human confirms an action.
  - Columns: `(presenter_id, frontend_kind, credential_hash, channel_binding, enrolled_at, last_seen_at, revoked_at?)`.
  - Enrollment requires the [bootstrap Admin credential](../appendix-a-glossary.md#bootstrap-admin-credential). Enrollment is not approval for an operation.
  - A presenter proves that a confirmation came from a registered interactive CLI or TUI channel.
  - A presenter cannot create a [capability](https://en.wikipedia.org/wiki/Capability-based_security) (a grant to do one thing) without completing a saved challenge.
  - This table may be empty. A machine that never has a human enrolls no presenter. Operations that the active policy does not allow then [fail closed](../appendix-a-glossary.md#fail-closed) (kiki refuses them).

- **`automation_policies`**: every [automation policy](../appendix-a-glossary.md#automation-policy) that was ever activated. An automation policy is the set of rules that says which plans may run with no human confirming them.
  - Columns: `(policy_id, policy_digest, canonical_text, activated_at, activated_by: Presenter | Admin, activating_presenter_id?, superseded_at?)`.
  - `canonical_text` is the policy in the one fixed form that `kkd` computed from the [`[automation]` tables](../11-configuration.md#automation-keys). `policy_digest` is the [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of that text.
  - The **active policy** is the one row whose `superseded_at` is empty. `kkd` evaluates that stored row and nothing else. It never evaluates the configuration file.
  - Activation inserts a row. Revoke inserts none. Both set `superseded_at` on the row that was active.
  - No row is active on a fresh install or after a revoke. kiki then behaves as if no rule matched: a human must confirm.
  - `activated_by` records which gate let the activation through. `activating_presenter_id` is filled only for `Presenter`.
  - Rows are never deleted and never edited after `superseded_at` is set. So an approval's `policy_digest` can always be traced to the exact text that allowed it.
  - See [Authority](../04-authority.md#activating-a-policy).

- **`automation_credentials`**: the [automation credentials](../appendix-a-glossary.md#automation-credential) kiki has issued. An automation credential belongs to the user, not to a repo or a thread. A script or a continuous-integration ([CI](../appendix-a-glossary.md#ext-ci)) job presents one.
  - Columns: `(cred_id, name, credential_hash, created_at, rotated_at?, revoked_at?)`.
  - `kkd` stores only the hash. The secret itself is in `~/.config/kiki/automation/<name>.cred`, mode [`0600`](../appendix-a-glossary.md#ext-file-permissions).
  - `name` is unique among rows that are not revoked. It is the `<name>` in the policy [principal](../appendix-a-glossary.md#ext-principal) `credential:<name>` and in the credential class `AutomationScoped<name>`.
  - Rotation replaces `credential_hash` on the same row and sets `rotated_at`. The old secret stops working at once.
  - Revoke sets `revoked_at`. A revoked row never works again. A later credential with the same name is a new row with a new `cred_id`.
  - Create and rotate commit (save for good) the row before `kkd` writes the file. A crash between the two leaves a row whose secret no caller has. A later rotate replaces it.
  - A per-repo row that names an automation caller, such as [`approval_challenges.requester_cred_id`](#publishing-config-credentials-and-approvals), holds this table's `cred_id`.

- **`user_approval_challenges` and `user_human_approvals`**: approval records for operations that have no repository target.
  - The approval for [`kk init`](../09-commands.md#approval) is stored here. Its requester is the user's Admin bootstrap credential, because the repo has no registration credential yet. When an automation credential begins `kk init`, that credential is the requester instead, and the approval is a `PolicyApproval` from an `init` rule. The same holds for the user-scoped `replace-terminal-server` plan: its requester is Admin, or the automation credential when the caller presents one.
  - The presenter-confirmed approvals for policy activation, credential creation or rotation, and installation changes are stored here too. Their `kind` is always `Human`.
  - They are the same [two-phase](../appendix-a-glossary.md#ext-two-phase) challenge and one-use-capability records described below for `approval_challenges` and `human_approvals`.
  - [Unregister](../09-commands.md#what-it-removes) also keeps its challenge and one-shot approval here, tied to the old repo UUID and its authenticated requester. So the user database can do three things [atomically](../appendix-a-glossary.md#ext-atomic) (all together or not at all). It claims the approval, creates the unregister journal, and installs the [registration fence](../appendix-a-glossary.md#registration-fence) ([D-0016](https://github.com/skeswa/kiki/blob/main/journal/decisions/0016-fence-repo-unregister.md)), a saved block on new calls to that repo. Other repo-scoped confirmations live in the repo database.

- **`user_approved_operations` and `user_approved_operation_steps`**: [durable](../appendix-a-glossary.md#ext-durable) records of approved operations whose authority must survive without a repo database.
  - They are durable claim envelopes and [idempotent](https://en.wikipedia.org/wiki/Idempotence) step journals. A claim envelope ties one approval to the one operation that used it. An idempotent step is safe to run again.
  - A [`ChangeDaemonInstallation`](grpc.md#changing-the-daemon-installation) record holds the request id, service identity, old and proposed [digests](../appendix-a-glossary.md#ext-hash), validated definition, and either the explicit Admin credential id or the claimed human approval id. Only one change can be pending. Its steps record replacement, service reload, and verification. The [user audit log](../appendix-a-glossary.md#ext-audit-log) records the result.
  - They cover registration, unregister, and `replace-terminal-server`, among others.
  - Policy activation needs no journal here. It has no effect outside this database, so its approval is claimed and consumed in the one transaction that swaps the active row.
  - Creating or rotating an automation credential under a presenter approval is journaled here, because it writes a file.
  - Their shape matches the per-repo tables below.
  - An unregister fence (the block described above) also covers all work in either database that depends on the repo. That includes server-wide jobs and approved operations with unknown outcomes. The final inventory includes journaled work whose worker has already exited.
  - The pending unregister journal is the fence itself. It is saved, and it covers the old UUID and [canonical](../appendix-a-glossary.md#ext-canonical) source path.
    - It records:
      - the state directory's path and filesystem identity;
      - the choice to keep or delete;
      - the approved inventory;
      - the drain (waiting for running work to finish);
      - the final checks;
      - the registry removal;
      - the credential invalidation; and
      - the disposition (whether that directory is kept or deleted).
    - After restart, honor the fence before opening the repo or admitting requests.
    - Removal succeeds only when the old row is absent and its credentials are unusable. Delete mode also verifies that the old directory is absent. Keep mode verifies that the same directory remains in place.
    - After the final logical inventory check and [SQLite](../appendix-a-glossary.md#ext-sqlite) shutdown, save the physical deletion manifest (the list of files to delete) under the fence. Verify each remaining entry against that manifest.
    - Delete mode journals each entry before removal. On retry, check remaining approved entries by identity and [fingerprint](../appendix-a-glossary.md#ext-fingerprint), and recognize completed removals.
    - A new or changed entry, a replaced directory, or a missing directory in keep mode stops recovery with a diagnostic (a message that says what is wrong). Never delete a replacement.
    - Completion and release of the fence share one user-database transaction.

- **`user_audit_log`**: an [append-only](../appendix-a-glossary.md#ext-append-only) log (rows are only added) of attempts that have no valid repository target.
  - These attempts include unregister, calls blocked by its fence, bootstrap, [`ListRepos`](grpc.md#surfaces), registration, malformed (badly formed) repo selectors, and authorization failures that happen before a repo can be resolved.
  - Every policy activation and policy revoke is logged here. So is every creation, rotation, and revoke of an automation credential.
  - Its row shape matches per-repo `audit_log`.
  - It permits null credential, approval, and presenter identities.

### Per-repo (`~/.config/kiki/repos/<repo_id>/state.db`)

#### Threads, checkpoints, and lifecycle

- **`threads`**: one row per [thread](../appendix-a-glossary.md#thread). It carries the thread's stable identity and the facts kiki tracks about it.
  - The row carries:
    - the stable identity;
    - references to the thread's [projections](../appendix-a-glossary.md#projection): the [bookmark](../appendix-a-glossary.md#bookmark) name, the [workspace](../appendix-a-glossary.md#workspace), the current [terminal binding](../appendix-a-glossary.md#terminal-binding), and the [harness](../appendix-a-glossary.md#harness);
    - the resolved harness arguments, saved for reopen and replacement;
    - `thread_head_commit_id`;
    - the checkpoint fields `checkpoint_commit_id`, `checkpoint_change_id`, `checkpoint_op_id`, `bookmark_expected_commit_id`, and `bookmark_expected_op_id`;
    - `owned_stack_base_commit_id`;
    - a `lifecycle` column with values `Creating | Active | CreateFailed | ClosePreflight | CloseCommit | CloseFailed | Closed | ProjectionDiverged | DestroyCommit | DestroyFailed | Destroyed` (see [Threads](../03-threads.md#lifecycle-states) and [thread lifecycle states](../appendix-a-glossary.md#thread-lifecycle-states)).
  - `projection_resume_lifecycle` is null except in `ProjectionDiverged`. There, it records whether a successful repair must restore the `Active` [invariants](../appendix-a-glossary.md#ext-invariant) (rules that always hold) or the `Closed` invariants.
  - **Live head.** For an active thread that is coherent (consistent), the managed workspace's exact [`@`](https://docs.jj-vcs.dev/latest/glossary/) ([jj](../appendix-a-glossary.md#ext-jj)'s name for the working-copy commit) is the [live head](../appendix-a-glossary.md#live-head). `thread_head_commit_id` is the last exact value kiki observed for it.
  - **Latest placement.** `checkpoint_commit_id`, with `checkpoint_change_id` and `checkpoint_op_id`, records the latest explicit [placement](../appendix-a-glossary.md#checkpoint-placement). That is the exact [commit](../appendix-a-glossary.md#ext-commit), [change](../appendix-a-glossary.md#ext-change), and [operation](https://docs.jj-vcs.dev/latest/operation-log/) where kiki last put the bookmark.
    - It changes only when a journaled checkpoint places the bookmark.
    - The placed commit follows the [checkpoint target](../appendix-a-glossary.md#checkpoint-target) rule, stated in [Op-log watcher](op-log-watcher.md#checkpoint-target-and-relationship). The target is the live head. The head may be empty (it changes no files) and undescribed (it has no message). Then kiki walks back along the [owned chain](../appendix-a-glossary.md#owned-chain) to the nearest commit that is not both empty and undescribed. If the walk reaches the expected target first, the bookmark stays where it is. If the walk leaves the owned chain without finding either, the checkpoint refuses with "nothing to checkpoint". Creation is the one exception: it places the bookmark on the new thread's first, empty commit.
    - The owned chain starts just after the thread's base. The base is not on it.
  - **Expected target.** `bookmark_expected_commit_id` is the [expected bookmark target](../appendix-a-glossary.md#expected-bookmark-target). The [projection audit](op-log-watcher.md#projection-audit-detect-broadly-repair-narrowly), publish, and reopen all use it. `bookmark_expected_op_id` is the operation that established it.
    - It starts equal to the placement.
    - Afterwards it changes only through a recorded succession (a row in `thread_checkpoint_successions`, below).
    - It never changes because `@` moved.
  - **Checkpoint relationship.** The [checkpoint relationship](../appendix-a-glossary.md#checkpoint-relationship) `current | behind | ahead | diverged` is not stored. kiki computes it from the expected target and the live head, on the owned chain:
    - `current` when the expected target equals the head, or equals the commit the checkpoint target rule picks;
    - `behind` when the head is any other [descendant](../appendix-a-glossary.md#ext-ancestor) of the expected target;
    - `ahead` when the head is an ancestor of the expected target;
    - `diverged` otherwise.
    - `ahead` and `diverged` are not issues. Publish, close, and detach stay blocked for them until [`choose-bookmark-target`](../appendix-a-glossary.md#choose-bookmark-target) is applied.
  - **Bookmark name.** The bookmark name is a projection reference, not identity.
    - A proven external rename replaces it in place, under the rename rule in [Op-log watcher](op-log-watcher.md#the-classifier).
    - Each such change is appended to `thread_bookmark_renames`.
  - **Terminal binding reference.** The current terminal binding reference names at most one non-`Ended` [`terminal_bindings`](#terminals-and-processes) row. A [Rex](../appendix-a-glossary.md#rex) id, label, or path stored anywhere else only helps find something (a locator) or is a hint. It is never the binding.
  - **[Owned-stack base](../appendix-a-glossary.md#owned-stack-base).** `owned_stack_base_commit_id` survives the deletion of a [follows](../appendix-a-glossary.md#follows) edge. It advances only with a completed reconciliation. So detach, and later destroy validation, keep an exact base for the [owned stack](../appendix-a-glossary.md#owned-stack).
  - [Cascade](../appendix-a-glossary.md#cascade-reconciliation) progress is not copied onto this row. kiki computes it from [`sync_intents`](#metadata-and-cascade).

- **`thread_links`**: the directed [follows](../appendix-a-glossary.md#follows) edges between threads.
  - When kiki inserts an edge, it checks that the edges still form a [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph). (A DAG is a graph with no cycles, so no thread can end up following itself.)
  - Each edge includes `last_synchronized_parent_commit_id`.
  - The first value of that column, the parent anchor, comes from the parent's exact live head. kiki reads it with a [pinned read](../appendix-a-glossary.md#pinned-read) (at one exact operation) and checks it again. It never comes from the parent's bookmark or from a stale [cache](../appendix-a-glossary.md#ext-cache).
  - Immediately before an explicit [rebase](../appendix-a-glossary.md#ext-rebase), kiki checks the child's commits. Every commit after the thread's exact owned-stack base, through its exact live head, must form one strict single-parent chain. Every one of those commits must be owned by that child.
  - [Merge commits](../appendix-a-glossary.md#ext-merge), multiple roots, [conflicts](https://docs.jj-vcs.dev/latest/conflicts/), or foreign commits (not owned by the child) produce [`TopologyDiverged`](../appendix-a-glossary.md#topologydiverged).
  - kiki never infers a broader source [revset](https://docs.jj-vcs.dev/latest/revsets/) (a jj expression that selects commits). It never trusts a remembered “root” identity instead of checking the whole path.

- **`thread_checkpoints`**: the [append-only](../appendix-a-glossary.md#ext-append-only) history of [checkpoint placements](../appendix-a-glossary.md#checkpoint-placement). Each row is one time kiki explicitly put a thread's bookmark on a commit.
  - Columns: `(checkpoint_id, thread_id, seq, lifecycle_op_id, reason: Creation | Publish | Close | Detach | RepairRestore | RepairAdopt | RepairChoose | RepairUnhide | Reanchor, placed_change_id, placed_commit_id, placed_op_id, placed_at)` with `UNIQUE (thread_id, seq)`.
  - Every explicit placement appends one row. The explicit placements are creation, publish, close, detach, and every applied bookmark [repair plan](../appendix-a-glossary.md#repair-plan).
  - The row is appended in the [transaction](../appendix-a-glossary.md#ext-transaction) that verifies the bookmark's resulting target and operation.
  - **Checkpoints only move forward.** A checkpoint placement (`Creation | Publish | Close | Detach`) only moves the bookmark forward along the owned chain. It is refused unless the placed commit equals or descends from the expected target. It never passes `--allow-backwards` (jj's flag that permits a backward move).
  - **Repair placements.** Each applied bookmark plan writes its own `reason` with that plan's `lifecycle_op_id`:

    | `reason`        | Plan                                                                          | Placed commit                                        | Approval                                                                      |
    | --------------- | ----------------------------------------------------------------------------- | ---------------------------------------------------- | ----------------------------------------------------------------------------- |
    | `RepairRestore` | [`restore-bookmark`](../appendix-a-glossary.md#restore-bookmark)              | the expected target (`bookmark_expected_commit_id`)  | none in the thread's own context; one-shot when applied to a different thread |
    | `RepairAdopt`   | [`adopt-bookmark`](../appendix-a-glossary.md#adopt-bookmark)                  | the single observed target                           | one-shot                                                                      |
    | `RepairChoose`  | `choose-bookmark-target`                                                      | the live head or an on-chain commit the caller names | one-shot                                                                      |
    | `RepairUnhide`  | [`unhide-checkpoint`](../appendix-a-glossary.md#unhide-checkpoint)            | the expected target, made visible again              | one-shot                                                                      |
    | `Reanchor`      | [`reanchor-history`](../appendix-a-glossary.md#reanchor-history) (repo level) | the observed commit, where the bookmark already is   | one-shot, repo scope                                                          |

  - `RepairRestore` never places the bookmark at an older placed commit. jj may see the restore as a backward move, so the plan may pass `--allow-backwards`.
  - `RepairAdopt` and `RepairChoose` may place the bookmark on the live head or on any commit on the validated owned chain. That includes a commit behind the expected target, so these plans may pass `--allow-backwards`. `RepairUnhide` may pass it too.
  - No placement of any reason puts the bookmark on a commit that is off the owned chain. v1 has no plan for that. The human first fixes the shape of the commits with jj, and then applies an adopt or choose plan.
  - `RepairRestore` is refused while the expected target is [hidden](https://docs.jj-vcs.dev/latest/glossary/) (no longer visible in jj). `RepairUnhide` is exempt from that refusal, because making the target visible again is its job. It is offered only when unhiding would not create a [divergent change](https://docs.jj-vcs.dev/latest/glossary/) (two visible commits for one change).
  - `Reanchor` has no exemption. It is written only for a bookmark that is present, not [conflicted](../appendix-a-glossary.md#ext-conflict), and on the live head or the owned chain. It records the bookmark where it already is, against the current operation, and moves nothing.
  - Placements count only for operations built on them, exactly like successions. A placement applies to an operation view only when `placed_op_id` is that view's operation or an ancestor of it. The reason: a [pinned](op-log-watcher.md#pinned-reads-and-pinned-mutations) placement can land beside another operation that ran at the same time.
  - Rows are never updated or deleted while the thread exists. A later rewrite of the placed commit does not change them.

- **`thread_checkpoint_successions`**: the append-only record of [native successors](../appendix-a-glossary.md#native-successor). Each row says that jj itself moved the bookmark after a placement.
  - Columns: `(checkpoint_id, seq, kind: SameChange | PredecessorOtherChange | Reverted, from_commit_id, to_commit_id, to_change_id, op_id, evidence_op_id?, evidence_commit_id?, reverted_to_checkpoint_id?, reverted_to_seq?, observed_at)` with `UNIQUE (checkpoint_id, seq)` and `UNIQUE (checkpoint_id, op_id)`.
  - A row records that jj itself carried the bookmark from `from_commit_id` to `to_commit_id` in operation `op_id`. The classifier in [Op-log watcher](op-log-watcher.md#checkpoint-tracking) decides this.
  - `SameChange` and `PredecessorOtherChange` are proved by an operation [predecessor](https://docs.jj-vcs.dev/latest/glossary/) record (which commit an earlier commit was rewritten into).
    - `evidence_op_id` names the operation whose record was used, when that operation is not `op_id`.
    - `evidence_commit_id` names the commit that recorded the predecessor, when that commit is not `to_commit_id`. This happens for a [squash](../appendix-a-glossary.md#ext-squash) into a commit other than the parent.
  - `PredecessorOtherChange` is accepted only when `to_commit_id` is the live head or lies on the owned chain. The base is not on that chain. A successor that lands on the base, on a parent thread's commit, or on [trunk](../appendix-a-glossary.md#ext-trunk) is [`BookmarkMoved`](../appendix-a-glossary.md#bookmarkmoved), and no row is written.
  - `Reverted` records an undo. Kiki accepts one only with two pieces of evidence at the observed operation. (a) The bookmark is exactly on a commit that an earlier placement or succession row recorded as this thread's expected target. (b) No successor recorded after that row is still visible. This holds whoever made the move. A real `jj undo` or `jj op restore` hides the later successors. A move back to an earlier recorded target while a later recorded successor is still visible is `BookmarkMoved`. This rule needs a proof test on the pinned jj version.
    - The undo rule covers the thread's whole placement and succession history, not only the current placement. So `to_commit_id` may be the placed commit of any earlier `thread_checkpoints` row of the thread, or the `to_commit_id` of any earlier succession row.
    - `reverted_to_checkpoint_id` and `reverted_to_seq` name that earlier row. `reverted_to_seq` is empty when the row is a placement.
    - Every placement and succession row recorded after the named row then counts as reverted in the views of operations built on `op_id`. Those rows are not edited or deleted.
    - This includes a human `jj undo` of kiki's own placement operation.
    - It needs no predecessor record.
  - Rows are written for kiki's own operations as well as external ones.
  - Rows attach to the placement they follow. A `Reverted` row attaches to the latest placement that applies to its operation.
  - To find the expected target in any operation view, start from the latest placement that applies to that view. Then apply that placement's rows whose `op_id` is an ancestor of that view. When the latest such row is `Reverted`, the expected target is the commit of the earlier row it names.
  - `threads.bookmark_expected_commit_id` caches that value for the agreed [frontier](../appendix-a-glossary.md#operation-frontier).

- **`thread_bookmark_renames`**: the append-only journal of bookmark renames that kiki adopted (accepted as the new name). Adopting a proven rename is a normalization: it brings kiki's record back in line without changing identity.
  - Columns: `(rename_id, thread_id, from_name, to_name, op_id, target_commit_id, observed_at)` with `UNIQUE (thread_id, op_id)`.
  - A row records all of these facts:
    - one exact operation removed the thread's bookmark name;
    - that operation created exactly one new local name. The new name is on the expected target, or on a successor of it that classifier rule 5 accepts in the same operation;
    - that operation changed no [remote](../appendix-a-glossary.md#ext-remote) or `@git` bookmark (jj's record of the branch in Git), and was not an import or fetch;
    - kiki adopted the new name.
  - The row is written in the transaction that updates the thread row's bookmark name.
  - By itself, it appends no placement and no succession. A succession row is appended only when the target also moved to a proven successor in that operation.

- **`thread_lifecycle_ops`**: the [durable](../appendix-a-glossary.md#ext-durable) [sagas](../appendix-a-glossary.md#saga) for creation, close, reopen, checkpoint, repair, terminal restart, and later destroy. A saga is a multi-step operation that kiki can retry or undo step by step. Together with `thread_lifecycle_steps`, this is the [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal).
  - Columns: `(lifecycle_op_id, thread_id, kind, state, started_at, updated_at, completed_at?, last_error?, context_json)`.
  - `kind` includes `RestartTerminal`. The [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) plan is a journaled lifecycle operation with its own step list (see `thread_lifecycle_steps`).
  - A lifecycle operation holds the thread's [lifecycle lock](../appendix-a-glossary.md#lifecycle-lock) from start to finish. The lifecycle lock is the thread's [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock) held for the length of the operation. [Invariants](../02-invariants.md#locks-and-their-order) defines it.
  - `context_json` contains the pinned ids (the exact commits and operations the plan was made for) and [fingerprints](https://en.wikipedia.org/wiki/Cryptographic_hash_function) needed to retry. It does not replace the thread or step state kept in ordinary columns.
  - Some plans delete a workspace: close, destroy, [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal), [`cleanup-failed-create`](../appendix-a-glossary.md#cleanup-failed-create), and [`cleanup-failed-reopen`](../appendix-a-glossary.md#cleanup-failed-reopen). For those plans, `context_json` also holds:
    - the approved plan's accepted workspace-holder identities (see [accepted holder](../appendix-a-glossary.md#accepted-holder)), each an exact `(pid, start_time)` with its command line;
    - the [remnant](../appendix-a-glossary.md#remnant-container) or [unbound](../appendix-a-glossary.md#unbound-container) terminal containers the plan lists, with their [processes](../appendix-a-glossary.md#ext-process).
  - `restart-terminal` deletes no workspace, but it removes containers. Its `context_json` holds the same list of remnant and unbound containers with their processes.
  - An unbound container is a terminal container on the current [server instance](../appendix-a-glossary.md#server-instance) with no current binding. That includes a group whose binding ended because its `agent` [launcher](../appendix-a-glossary.md#pane-launcher) died while the group itself survived.
  - `restart-terminal` and `close-without-terminal` both require that no recorded process survives outside the listed containers.
  - **The frozen record.** For every operation that [freezes](../appendix-a-glossary.md#freeze) (stops) processes, `context_json` also holds the set of roles that had already ended before the freeze. Together with the frozen `process_records` rows, this is the frozen record. [Verified resume](../appendix-a-glossary.md#verified-resume) proves every role that was live at freeze time. A role in the ended set, such as a `shell` [pane](../appendix-a-glossary.md#ext-pane) the user closed earlier, does not fail the resume.
  - A [holder](../appendix-a-glossary.md#holder) (a process using the workspace) outside the listed containers that the plan does not name is [drift](../appendix-a-glossary.md#drift) (a difference from the approved plan).

- **`thread_lifecycle_steps`**: the step-by-step journal of each lifecycle operation. kiki appends and updates rows here.
  - It is keyed by `(lifecycle_op_id, ordinal)`.
  - Columns: `(name, state: Pending | Started | Completed | Compensating | Compensated | Failed, attempt, started_at?, completed_at?, input_fingerprint?, result_json?, error?)`.
  - A step is marked `Started` before its external [side effect](../appendix-a-glossary.md#ext-side-effect). It records the stable external identity that kiki needs to detect work that already completed.
  - Creation and reopen [compensation](../appendix-a-glossary.md#compensation) run completed steps in reverse order. (Compensation means undoing a step.)
  - **Close** records these steps, in this order and separately. [Preflight](../appendix-a-glossary.md#preflight) inventory (a list of what the close will affect) and the plan come first, and the approval claims `CloseCommit`. Then:
    1. freeze;
    2. [post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck);
    3. holder scan;
    4. checkpoint;
    5. each child step (a reconcile, checkpoint, or detach);
    6. [final proof](../appendix-a-glossary.md#final-proof);
    7. kiki-side termination of the [frozen set](../appendix-a-glossary.md#frozen-set) with [verified exit](../appendix-a-glossary.md#verified-exit);
    8. the terminal-container close request;
    9. [post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck);
    10. workspace forget;
    11. directory delete.
  - **This one list also covers [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal).** That plan uses the same steps in the same order, preceded by its own preflight inventory and approval. The only difference is what is frozen and closed: the processes in the listed remnant and unbound containers, and those containers, in place of the thread's bound [terminal group](../appendix-a-glossary.md#terminal-group). Nothing is terminated before the final proof.
  - Rules for the close steps:
    - **The freeze is [write-ahead](../appendix-a-glossary.md#ext-write-ahead).** kiki commits each discovered identity to `process_records`, with its prior stop state and this operation's id, before it [signals](<https://en.wikipedia.org/wiki/Signal_(IPC)>) the process. So a crash in the middle of a freeze is recovered from those rows by [verified resume](../appendix-a-glossary.md#verified-resume).
    - **The post-freeze recheck** runs immediately after the freeze and before the checkpoint. It is tied to the approved fingerprint. It shows that no frozen member holds an open [descriptor](https://en.wikipedia.org/wiki/File_descriptor) under the repository's `.jj` directory.
    - **The holder scan** looks for workspace holders outside the frozen set. A holder the approved plan does not name is drift.
    - **The final proof** runs after the checkpoint and all child work. It checks again that every member is stopped. It checks that each listed container still holds the recorded launcher, if it had one, and exactly the processes recorded at freeze. It repeats the checks of holders, the container set, the filesystem generation (which identifies the state of the file watch), and the fingerprint. It journals the generation and fingerprint it saw. It is the recovery boundary: a failure before it leads to verified resume.
    - **Termination.** kiki then terminates the frozen set itself. It does this while the set is still stopped, and before it asks the runtime to close anything. For each identity, kiki confirms the process is still stopped and is still the recorded `(pid, start_time)`, kills it, and verifies that it is gone within [`[timeouts] verified_exit`](../11-configuration.md#timeout-keys).
    - **The terminal-container close request** is cleanup only. Its reply is not evidence.
    - **The post-exit filesystem recheck** requires the generation and fingerprint to equal the final proof's journaled values. kiki re-reads it after any [`kkd`](../appendix-a-glossary.md#kkd) crash, because the watch does not survive a crash. Any mismatch is `CloseFailed`, with files preserved.
    - Every step taken while frozen has a deadline, `[timeouts] frozen_step`. When it expires before termination begins, kiki takes verified resume. Once termination has begun, a failure is `CloseFailed`, never resume.
    - A failure before the final proof takes verified resume of the frozen processes.
    - Child work completes while the parent remains frozen.
    - If a `close-without-terminal` plan aborts before its irreversible step, kiki takes verified resume of the frozen processes and `CloseCommit` returns to `ProjectionDiverged`.
  - **`RestartTerminal`** records these steps, in this order and separately. [Terminal runtime](terminal-runtime.md#restarting-the-terminal) owns the list:
    1. preflight inventory and plan, which lists the remnant and unbound containers and their processes;
    2. the approval claim;
    3. freeze of the processes in the listed containers;
    4. proof that each listed container holds exactly the processes recorded at freeze, then termination with verified exit and each container's close request;
    5. the holder scan and the [orphan scan](../appendix-a-glossary.md#orphan-scan), run again;
    6. provisioning of a fresh terminal group, with a fresh [credential](../appendix-a-glossary.md#ext-credential), launch settings, [gate](../appendix-a-glossary.md#launch-gate), and [ready handshake](../appendix-a-glossary.md#ready-handshake).
  - Rules for the restart steps:
    - If the freeze returns `Unknown`, kiki takes verified resume and the plan stops.
    - If the restart fails after provisioning, `TerminalMissing` stays open and the thread stays `ProjectionDiverged`.
    - The half-made group is then removed by [`cleanup-failed-restart`](../appendix-a-glossary.md#cleanup-failed-restart), under the same limits as `cleanup-failed-create`. That cleanup never removes the jj workspace.
    - `TerminalMissing` is resolved only by the ready-handshake transaction of the new group.
  - **Destroy** records these steps, in this order and separately:
    1. freeze;
    2. post-freeze recheck;
    3. holder scan;
    4. final proof;
    5. termination of the frozen set with verified exit;
    6. the terminal-group close request;
    7. post-exit filesystem recheck;
    8. bookmark deletion;
    9. workspace forget and directory delete;
    10. credential revocation;
    11. tombstoning (marking the thread as destroyed while its row stays).
  - Rules for the destroy steps:
    - Drift before termination takes verified resume.
    - Process termination is destroy's first irreversible step.
    - After it, only two things apply: `DestroyFailed`, or finishing the plan. So a failure after an irreversible step (one that cannot be undone) cannot look like an unharmed thread.

- **`thread_projection_issues`**: the repair ledger for one thread. Each row is one observed [projection divergence](../appendix-a-glossary.md#projection-divergence): a mismatch between kiki's record and the outside world.
  - Columns: `(issue_id, thread_id, kind, expected_json, observed_json, detected_at, notified_at?, resolved_at?, resolution?)`.
  - Kinds include `WorkspaceDirectoryMissing | WorkspaceRecordMissing | WorkspacePathMismatch | BookmarkMissing | BookmarkMoved | BookmarkConflicted | CheckpointAbandoned | TerminalMissing | TerminalMoved | OrphanedProcess`.
  - **Bookmark issues.**
    - `expected_json` carries the expected target with its placement and latest succession.
    - `observed_json` carries the observed target set, the conflict flag, the exact operation, whether the expected target is hidden, and whatever predecessor evidence exists.
    - [`CheckpointAbandoned`](../appendix-a-glossary.md#checkpointabandoned) means that three things are true: the bookmark is absent, the expected target is hidden at the observed operation, and classifier rule 5 accepts no visible successor. A bookmark that is present on a commit kiki does not accept is `BookmarkMoved`, even when the expected target is hidden; `choose-bookmark-target` is its way out. `CheckpointAbandoned`'s plans are `choose-bookmark-target` and, when unhiding would not create a divergent change, `unhide-checkpoint`.
    - Sometimes the expected target becomes hidden while another bookmark issue is already open and tracking is paused. Then the open row stays as it is, and `observed_json` notes that the target is now hidden. No second row is added. `restore-bookmark` is withdrawn, and `choose-bookmark-target` is the exit.
    - A **closed** thread with `CheckpointAbandoned` is common after a squash-merged [pull request](../appendix-a-glossary.md#ext-pull-request) and a fetch. The thread stays `Closed`; it does not move to `ProjectionDiverged`. The issue is reported on `kk ls --all` and `kk repair`. It is not a loud [attention event](../appendix-a-glossary.md#attention-event). It blocks only `kk reopen`. It has three exits: `unhide-checkpoint` followed by reopen; `choose-bookmark-target` onto a visible commit of the thread's archived owned chain, followed by reopen; or destroy when destroy ships.
    - A bookmark issue is resolved without a plan when a later operation shows the bookmark unconflicted on the expected target. `resolution` then records that operation.
  - **[`TerminalMissing`](../appendix-a-glossary.md#terminalmissing)** records the ended binding and the observed cause. It is decided by the absence of a live `agent` role, never by whether the [Rex session](../appendix-a-glossary.md#rex-session) still exists.
  - **[`TerminalMoved`](../appendix-a-glossary.md#terminalmoved)** records a [role pane](../appendix-a-glossary.md#role-pane) whose block was observed in a different Rex session than the binding's `group_ref`. `expected_json` carries the binding and its `group_ref`. `observed_json` carries each moved block id and the Rex session it was found in. kiki never rewrites `group_ref` to adopt the new location.
  - **[`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess)** records one of two things (see [orphan](../appendix-a-glossary.md#orphan)):
    - a survivor: a recorded process identity that is alive with no current binding and is not a member of a container on the current server instance; or
    - a [harness remnant](../appendix-a-glossary.md#harness-remnant): any descendant of a live `agent` launcher, other than the launcher, while no [incarnation](../appendix-a-glossary.md#incarnation) is live. A remnant need not have been recorded before.
  - A member process of an [unbound container](../appendix-a-glossary.md#unbound-container) is a terminal member, not an orphan.
  - The plan that resolves `OrphanedProcess` is [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans), with a one-shot approval.
  - An unrecorded same-[UID](../appendix-a-glossary.md#ext-uid) workspace holder is not an `OrphanedProcess`. It is not stored as an issue. (Same-UID means it runs as the same operating-system user.)
  - An unresolved issue places an otherwise coherent active or closed thread in `ProjectionDiverged`. There are two exceptions. One is a temporary mismatch owned by an in-progress lifecycle journal. The other is a `Closed` thread with `CheckpointAbandoned`: it stays `Closed`, and the issue blocks only `kk reopen`.
  - **What an issue blocks** depends on its `kind`:
    - Bookmark-only issues ([`BookmarkMissing`](../appendix-a-glossary.md#bookmarkmissing), `BookmarkMoved`, [`BookmarkConflicted`](../appendix-a-glossary.md#bookmarkconflicted)) and `CheckpointAbandoned` block checkpoint, publish, close, and detach. They also pause native successor tracking for that thread. For a closed thread, `CheckpointAbandoned` blocks only `kk reopen`. They do not block observation of a workspace head when that head is clear. They do not block [follows classification](../05-cascade.md#classification).
    - `TerminalMissing` permits head observation. It blocks delivery at an agent [boundary](../appendix-a-glossary.md#safe-boundary), workspace [materialization](../appendix-a-glossary.md#materialization), and lifecycle mutation other than an approved `restart-terminal`, `cleanup-failed-restart`, `close-without-terminal`, or destroy plan.
    - `TerminalMoved` blocks exactly what `TerminalMissing` blocks.
    - `OrphanedProcess` permits head observation. It blocks exactly replacement, materialization, and deletion. "Replacement" covers two things: provisioning a replacement terminal group, and opening a replacement incarnation's launch gate. So, in the words of these tables, it blocks those two, workspace materialization, and workspace forget or deletion.
    - Doubt about which workspace or path is the right one blocks both.
  - **What may resolve automatically.**
    - Only [identity-preserving, unique normalization](../03-threads.md#what-kiki-repairs-by-itself) may resolve automatically. That is, there is one possible fix, and every identity stays the same.
    - A proven bookmark rename is such a normalization and raises no issue.
    - Restore, adopt, choose, unhide, recreate, reattach, repoint, restart, and terminate choices require a recorded [`kk repair`](../09-commands.md#kk-repair) resolution.
    - A recorded native succession is not a resolution and raises no issue.
    - `TerminalMoved` resolves without a plan when kiki observes every moved block back in the bound Rex session. `resolution` then records that observation. Otherwise it needs the `restart-terminal` plan.

- **`repo_issues`**: the repair ledger for the whole repo.
  - Columns: `(issue_id, kind: OperationHistoryRewritten, expected_json, observed_json, detected_at, notified_at?, resolved_at?, resolution?)`.
  - [`OperationHistoryRewritten`](../appendix-a-glossary.md#operationhistoryrewritten) is raised once per repo when both of these hold:
    - operation history was rewritten (see below); and
    - at least one thread's observed bookmark or workspace `@` differs from its cached value.
  - Operation history was rewritten when a recorded operation that was an ancestor of the last recorded frontier is no longer reachable from the current frontier. jj's constant root operation (the first one, the same in every repo) is never counted.
  - The check is made for each recorded operation, not only for the heads. So it catches an ordinary `jj op abandon` in the middle of the log, which keeps the older [operation ids](../appendix-a-glossary.md#ext-operation) and changes the newer ones. `jj op abandon`, and anything else that rewrites the head's ancestry, is the cause. `jj util gc` is not: it only removes operations that are already unreachable.
  - `observed_json` lists those threads, each with its observed bookmark state.
  - It replaces per-thread bookmark issues for that gap until the plan is approved.
  - While it is unresolved, checkpoint, publish, close, detach, and explicit rebase are blocked for the listed threads.
  - The way out is the repo-level [`reanchor-history`](../appendix-a-glossary.md#reanchor-history) plan ([`kk repair --repo`](../09-commands.md#repository-operation-history)), with a one-shot approval of repo scope. It works per thread. On approval, for each listed thread:
    - if the bookmark is present, not conflicted, and on the live head or the owned chain, kiki appends a `thread_checkpoints` row with `reason = Reanchor`. Its commit is the observed commit, and its operation is the current one;
    - for every other listed thread, kiki raises the matching `thread_projection_issues` row at the new anchor (`BookmarkMissing`, `BookmarkConflicted`, or `BookmarkMoved`), and the ordinary plans fix it.

#### Terminals and processes

- **`terminal_bindings`**: one row per provisioned [terminal group](../appendix-a-glossary.md#terminal-group) for one [thread](../appendix-a-glossary.md#thread) on one [server instance](../appendix-a-glossary.md#server-instance). This is the [terminal binding](../appendix-a-glossary.md#terminal-binding).
  - Provisioned means set up by kiki.
  - Columns: `(terminal_binding_id, thread_id, server_instance_id, provision_id UNIQUE, provision_nonce_hash, lifecycle_op_id, group_ref, state: Provisioning | Bound | Ended, ended_reason?, created_at, ended_at?)`.
  - **`provision_id`.** kiki persists `provision_id` before it asks the runtime to create anything. A [pane launcher](../appendix-a-glossary.md#pane-launcher)'s report names it. So after a lost reply or a duplicate group, there is still only one accepted binding.
  - **The provision nonce.** `provision_nonce_hash` is the [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function) of the [provision nonce](../appendix-a-glossary.md#provision-nonce) (a secret random value; see [nonce](https://en.wikipedia.org/wiki/Cryptographic_nonce)).
    - There is one nonce per provision.
    - It reaches each role launcher through its [argv](../appendix-a-glossary.md#ext-argv) (the command-line arguments), because [Rex](../appendix-a-glossary.md#rex) has no per-terminal environment option.
    - That is acceptable for four reasons. Rex's [API](../appendix-a-glossary.md#ext-api) never returns a program's arguments (measured). The server runs with restore off and saves nothing. A [process](../appendix-a-glossary.md#ext-process) of the same user could already read another process's environment through the OS, as it can read its arguments. And the nonce is single-use and is accepted only together with the process checks below. Kiki does not rely on hiding the nonce.
    - argv carries `provision_id`, the role, and the nonce.
    - The nonce itself is never stored.
    - Before kiki sends a create call again for the same provision, it rotates the nonce (makes a new one) and replaces the hash. So a launcher from the earlier call cannot claim.
  - **Launcher reports.**
    - A launcher report authenticates with the [thread-scoped credential](../appendix-a-glossary.md#threadscoped-credential) plus that nonce.
    - [`kkd`](../appendix-a-glossary.md#kkd) reads the launcher's process identity from the OS through the [socket](../appendix-a-glossary.md#ext-unix-socket)'s [peer credentials](https://man7.org/linux/man-pages/man7/unix.7.html). It does not trust a reported identity.
    - `group_ref` is the [Rex session](../appendix-a-glossary.md#rex-session) id. It is meaningful only together with `server_instance_id`.
    - A launcher report carries the Rex session id and the block id. The launcher reads its block id from `REX_BLOCK`.
    - The first accepted launcher fixes `group_ref`. A launcher that reports the same `provision_id` from another Rex session is refused.
    - A report is accepted only when both of these hold:
      - the caller's OS identity has the current server instance's process as its [parent](../appendix-a-glossary.md#ext-child-process); and
      - a fresh `terminal.process` query for the reported block names that caller as the block's `child`.
  - **Reports and gates are separate [transactions](../appendix-a-glossary.md#ext-transaction).**
    - Each launcher report is handled in one transaction, when it arrives. There is no table of pending reports.
    - That transaction accepts exactly one launcher for `(provision_id, role)` and records its OS-read process identity. The key is always `(provision_id, role)`.
    - The binding becomes `Bound` in the transaction that accepts the `agent` claim. `agent` is the only [required role](../appendix-a-glossary.md#required-role).
    - A `shell` or [`ui`](../appendix-a-glossary.md#ui-role-pane) launcher that does not report within [`[timeouts] launcher_report`](../11-configuration.md#timeout-keys) is recorded as absent on the provisioning step's `result_json`. That raises a warning. It does not fail provisioning, and it writes no `terminal_panes` row.
    - A separate, later transaction records a new [incarnation](../appendix-a-glossary.md#incarnation) and activates its [launch gate](../appendix-a-glossary.md#launch-gate). It requires a `Bound` binding.
  - **Reports are [idempotent](https://en.wikipedia.org/wiki/Idempotence).**
    - A repeat of an accepted report from the same peer process identity `(pid, start_time)` gets the same answer again. It changes nothing.
    - A different process that asks for a role already taken is refused and must exit.
  - A binding is `Ended` when it is closed, when it is replaced, when its server instance ends, or when its `agent` launcher dies. An ended binding is never revived.

- **`terminal_panes`**: the [role panes](../appendix-a-glossary.md#role-pane) of a binding. A role pane is a [pane](../appendix-a-glossary.md#ext-pane) kiki created for a declared job.
  - Columns: `(terminal_binding_id, role: agent | shell | ui, tab_ref, pane_ref, launcher_pid, launcher_start_time, nonce_consumed_at, claimed_at, ended_at?)`.
  - A row exists only because a pane launcher claimed `(provision_id, role)` through the gate. Pane position, label, and title never assign a role.
  - `nonce_consumed_at` records that this role's claim consumed the provision nonce. The nonce admits one claim per `(provision_id, role)`. A second claim for a role already taken, from a different process, is refused, and that process must exit. A repeat from the accepted process identity gets the same answer again and writes nothing.
  - `agent` is the only [required role](../appendix-a-glossary.md#required-role). A binding may have no `shell` or `ui` row: that role's launcher did not report in time and was recorded as absent.
  - `launcher_pid` and `launcher_start_time` are the claiming process identity, as read from peer [credentials](../appendix-a-glossary.md#ext-credential). The role is bound to that identity.
    - The role survives a `shell` or `ui` launcher replacing itself with the [shell](../appendix-a-glossary.md#ext-shell) or UI program, because replacement keeps `(pid, start_time)`.
    - The role ends when that process identity ends. `kkd` observes that end from the OS; it is not reported.
    - The launcher identity is a different fact from the [harness](../appendix-a-glossary.md#harness) process identity on `agent_sessions`. The `agent` launcher stays alive as the harness's parent, so both identities are live at once.
  - `tab_ref` is the Rex window id and `pane_ref` is the Rex block id. Both are locators that are valid only within one `server_instance_id`. Rex says its ids are never reused, but an id alone proves nothing. A server that ran with restore on brings back the same ids with different programs behind them (measured). There is no separate terminal id column, because Rex has no second id for a terminal.
  - `user` is not a role; it is the absence of one. So [`user` panes](../appendix-a-glossary.md#user-pane) are observed in runtime snapshots and never stored here.

- **`process_records`**: the OS process identities kiki recorded for a thread.
  - Columns: `(record_id, thread_id, terminal_binding_id?, agent_session_id?, pid, start_time, os_session_id, process_group_id, source: Launcher | Harness | HarnessTree | FreezeDiscovery, recorded_at, prior_stop_state?, freeze_lifecycle_op_id?, exit_verified_at?)`.
  - These are the identities the [orphan](../appendix-a-glossary.md#orphan) scan looks for, and the identities [verified exit](../appendix-a-glossary.md#verified-exit) checks.
  - A process is the recorded one only when both `pid` and `start_time` match.
  - `HarnessTree` rows are the harness's descendants (the processes it started, and those they started). kiki records them when it terminates or [hard-pauses](../appendix-a-glossary.md#hard-pause) a harness. This covers the harness's whole process tree.
  - `FreezeDiscovery` rows are processes found by [freeze](../appendix-a-glossary.md#freeze) discovery, which starts from one process and finds and stops the processes that belong to it. A lifecycle freeze writes them. So does the [`terminate-orphans`](../appendix-a-glossary.md#terminate-orphans) plan: for a [harness remnant](../appendix-a-glossary.md#harness-remnant) it runs freeze discovery rooted at the `agent` launcher, and it records what it finds as `FreezeDiscovery` rows under its approval. A remnant need not have been recorded before that. For a survivor, the plan uses the identities already recorded here. Either way it terminates them with verified exit.
  - `prior_stop_state` and `freeze_lifecycle_op_id` are set for members of a [frozen set](../appendix-a-glossary.md#frozen-set). The row is saved before the process is [signalled](../appendix-a-glossary.md#ext-signal). So the frozen set can be rebuilt from rows, and [verified resume](../appendix-a-glossary.md#verified-resume) restores exactly the prior states.
  - `exit_verified_at` is written only by [`ProcessSupervisor`](../appendix-a-glossary.md#terminalruntime-terminalclient-processsupervisor), after it observed that exact identity gone. A runtime reply never sets it.
  - kiki signals only identities present in this table. It terminates one only after the process is stopped and its identity has been re-read. This is why `terminate-orphans` records a remnant before it signals it.

- **`agent_sessions`**: one row per runtime process [incarnation](../appendix-a-glossary.md#runtime-agent-incarnation). An incarnation is one run of a harness process that kiki manages.
  - Columns: `(agent_session_id, thread_id, harness_session_id, terminal_binding_id, launcher_pid, launcher_start_time, harness_pid?, harness_start_time?, started_at, retired_at?, launch_gate_id?, gate_activated_at?, harness_started_at?, pause_state: None | Stopping | Stopped | Killed, ready_fingerprint?, exclusive_hook_fingerprint?, exclusive_hook_proven_at?, delivered_intent_id?, startup_intent_id?, startup_intent_epoch?, startup_delivery_id?, startup_payload_sha256?, startup_proven_at?)`.
  - **Identity of an incarnation.**
    - `agent_session_id` changes on every process start, even when `--resume` reuses `harness_session_id`.
    - Every incarnation must prove for itself [exclusive hook control](harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) (that kiki's [hook](../appendix-a-glossary.md#ext-hook) is the only pre-tool hook) before it is ready or may mutate a [managed workspace](../appendix-a-glossary.md#workspace).
    - The incarnation belongs to the `agent` role pane of `terminal_binding_id`.
  - **Launcher and harness identities.**
    - The launcher identity is copied from the binding's live `agent` row in `terminal_panes`.
    - The harness identity is recorded by [`ReportHarnessStarted`](grpc.md#pane-launcher), in these steps:
      1. The launcher creates the harness child, held before it runs.
      2. The launcher reports the child's pid.
      3. `kkd` verifies from the OS that the process is that launcher's child, and records `(harness_pid, harness_start_time)`.
      4. Only then does the launcher release the child.
    - `ReportHarnessStarted` is idempotent. A repeat from the same launcher for the same incarnation and the same child identity is accepted and changes nothing. A launcher that already holds a recorded child ignores a gate specification that is delivered again, and reports the existing child.
    - The harness identity is therefore recorded before the harness runs. The [ready handshake](../appendix-a-glossary.md#ready-handshake) records readiness, not the pid.
    - `kkd` resolves the [launch specification](../appendix-a-glossary.md#launch-specification) through the [harness adapter](../appendix-a-glossary.md#ext-adapter). The pane launcher only executes it.
  - **Hard-pause.** A hard-pause retires the incarnation by terminating the harness process tree through `ProcessSupervisor`. It leaves the launcher alive.
    - A hard pause is journaled in `pause_state`. `kkd` writes each value before it takes the matching step. It writes `Stopping` before it signals anything, `Stopped` once the whole recorded tree is stopped and re-verified, and `Killed` once every recorded identity is verified gone. `None` means no hard pause has begun.
    - Recovery after a `kkd` crash rolls a hard pause forward to the kill. It never resumes a harness that was being retired.
  - **The launcher outlives incarnations.**
    - The `agent` launcher outlives incarnations.
    - Each incarnation has its own one-use `launch_gate_id`. The same accepted launcher awaits successive gates. "One-use" describes a gate, not the launcher.
    - When the harness exits, the launcher reports the child's [exit status](../appendix-a-glossary.md#ext-exit-code) and awaits the next gate.
    - The incarnation is then retired without acknowledgement (no pending update counts as received). The `agent` role and the binding stay live. The thread's lifecycle is unchanged.
  - **Replacement incarnations.**
    - A replacement incarnation is a new row and a new gate on that launcher. It involves no terminal provisioning.
    - Its gate is activated only after an inventory rooted at the `agent` launcher shows no process other than the launcher itself.
    - A survivor is an [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) harness remnant and blocks the gate until `terminate-orphans` resolves it.
  - **Credential file.** The thread credential's file path is stable. Its contents are replaced [atomically](../appendix-a-glossary.md#ext-atomic) when an incarnation ends, and at reopen or terminal restart. The launcher re-reads it after reporting the harness exit.
  - **Creation.**
    - During creation, a launcher blocks on `launch_gate_id`.
    - Activation authorizes the harness start but leaves the thread `Creating`.
    - A validated ready handshake records the harness and hook fingerprints. Only that transaction completes the [saga](../appendix-a-glossary.md#saga) and enters `Active`.
  - **Delivery pointers.** Delivery pointers name a synthetic result (a message kiki wrote) that awaits acknowledgement. It waits in one of two ways. It waits through a soft batch [barrier](../appendix-a-glossary.md#delivery-barrier). Or it is the first startup message of a replacement process, [byte-stable](../appendix-a-glossary.md#byte-stable-payload) (its bytes never change) and tagged with a one-use id.

#### Metadata and cascade

- **`metadata_writes`**: a ledger (a list of records) of content [hashes](../appendix-a-glossary.md#ext-hash) that shows which descriptions and [bookmark](../appendix-a-glossary.md#bookmark) names kk wrote (kk-ownership).

- **`sync_intents`**: the sole [durable](../appendix-a-glossary.md#ext-durable) authority for reconciliation, the [embedded outbox](../appendix-a-glossary.md#embedded-cascade-outbox), and delivery. Each row is one [`sync_intent`](../appendix-a-glossary.md#sync-intent): one ordered [cascade reconciliation](../appendix-a-glossary.md#cascade-reconciliation).
  - Columns: `(intent_id, thread_id, seq, kind, from_base_commit_id, to_base_commit_id, classification_op_id, state, planned_op_id?, result_op_id?, result_workspace_commit_id?, payload?, anchor_change_id?, anchor_commit_id?, anchor_op_id?, prepared_at?, delivery_mode?, delivered_at?, acknowledged_at?, transcript_row_id?, barrier_incarnation_id?, barrier_model_turn_id?, barrier_tool_batch_id?, barrier_bound_at?, batch_completed_at?, soft_ack_receipt?, soft_redelivery_count, restart_incarnation_id?, restart_startup_delivery_id?, restart_startup_proven_at?, delivery_exhausted_at?, delivery_epoch, delivery_rearmed_at?, recovery_reason?, recovery_bundle_path?, recovery_fingerprint?, recovery_details?, result_has_conflicts, conflicts_cleared_op_id?)`.
  - [Enum](../appendix-a-glossary.md#ext-rust) values:
    - kind is `NativeRewrite | ParentAdvance` (see [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite) and [`ParentAdvance`](../appendix-a-glossary.md#parentadvance));
    - `delivery_mode` is `SoftBatch | RestartStartup` (see the [`SoftBatch`](../appendix-a-glossary.md#softbatch-delivery-proof) and [`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof) delivery proofs);
    - state is `Detected | Reconciling | Materialized | Delivered | Acknowledged | RecoveryRequired | TopologyDiverged | Superseded`.
  - **Conflicts.** `result_has_conflicts` (default false) records that the reconciliation result contains [jj](../appendix-a-glossary.md#ext-jj) [conflicts](https://docs.jj-vcs.dev/latest/conflicts/). It is a flag, not a state. `conflicts_cleared_op_id` names the operation whose view first showed the [thread](../appendix-a-glossary.md#thread)'s chain with no conflicts.
  - **Proof fields.** Soft-barrier and restart-startup proof fields are embedded on the intent. They are not stored in another progress table.
  - `soft_ack_receipt` stores the matched call, batch, [incarnation](../appendix-a-glossary.md#incarnation), conversation, payload digest and later turn identity in the acknowledgement [transaction](../appendix-a-glossary.md#ext-transaction). It remains as evidence after kiki clears the active [barrier](../appendix-a-glossary.md#delivery-barrier) [tuple](../appendix-a-glossary.md#ext-tuple) (the group of `barrier_…` columns). A notice for a [snapshot](../appendix-a-glossary.md#boundary-snapshot) or a generic denial (a blocking answer that carries no payload) cannot fill it.
  - **Delivery-attempt bounds** (limits) are durable on the same row. The limit is [`[cascade] delivery_attempts`](../11-configuration.md#timeout-keys) (default `3`):
    - `soft_redelivery_count` (default 0) counts how often kiki tied the barrier to a new batch after a contrary [delivery receipt](../appendix-a-glossary.md#delivery-receipt), one that shows the model got something else.
    - Replacement attempts are counted from the saved [`agent_sessions`](#terminals-and-processes) rows whose `(startup_intent_id, startup_intent_epoch)` match the intent and its current [`delivery_epoch`](../appendix-a-glossary.md#delivery-epoch).
    - [`delivery_exhausted_at`](../appendix-a-glossary.md#exhausted-intent) stops all further delivery attempts for the intent until a caller applies a [repair plan](../appendix-a-glossary.md#repair-plan).
  - **Ordering.** `UNIQUE (thread_id, seq)` orders intents. Kiki picks the number and inserts the row in one transaction.
  - **[Recovery bundles](../appendix-a-glossary.md#recovery-bundle)** live under `~/.config/kiki/repos/<repo_id>/recovery/<intent_id>/`, outside the source [workspace](../appendix-a-glossary.md#workspace).
  - **Locking.** No [lock](../appendix-a-glossary.md#ext-lock) is stored in the database. Restart recovery resumes from intent state, exact [operation ids](../appendix-a-glossary.md#ext-operation), and durable delivery proof. The runtime locks are in memory:
    - The [reconciliation lock](../appendix-a-glossary.md#reconciliation-lock) is a [`tokio::sync::Mutex`](../appendix-a-glossary.md#ext-tokio) (an in-memory lock), one for each `thread_id`.
    - The [lifecycle lock](../appendix-a-glossary.md#lifecycle-lock) is that same lock, held for the length of a lifecycle operation. It is not a second mutex.
    - The [repo jj lock](../appendix-a-glossary.md#repo-jj-lock) is one mutex per repository. [`kkd`](../appendix-a-glossary.md#kkd) holds it around every unpinned working-copy command and every [operation-head integration](../appendix-a-glossary.md#deliberate-integration), from the [frontier](../appendix-a-glossary.md#operation-frontier) sample that the step depends on until the re-sample. It is short and innermost (always taken last), and it is never held across a wait.
    - Lock order: the parent thread's lock, then the child thread's lock, then the repo jj lock.
    - The [human-invoked passthroughs](op-log-watcher.md#pinned-reads-and-pinned-mutations) (the body of `kk status` and the [overlay](../appendix-a-glossary.md#overlay-tui)'s diff for the caller's own thread) are run by [`kk`](../appendix-a-glossary.md#kk), not by `kkd`. They take none of `kkd`'s locks.
  - See [Cascade](../05-cascade.md) and the [embedded-outbox design note](../17-decisions/cascade-outbox.md).

- **`sync_intent_triggers`**: the operations that triggered each intent, one row per pair.
  - Each row holds one `(intent_id, op_id)` pair, with `UNIQUE (intent_id, op_id)`.
  - [Coalescing](../appendix-a-glossary.md#coalescing) (folding several triggers into one intent) adds observed operation ids here. It also updates `classification_op_id` to the exact view used to classify again. It does both only before [materialization](../appendix-a-glossary.md#materialization) (before any file changes).
  - Coalescing does not impose a false linear “through” order on jj's operation [DAG](../appendix-a-glossary.md#ext-dag).

- **`op_attribution`**: every operation id that a kiki-run jj command wrote. kiki uses it to recognize its own operations.
  - Columns: `(op_id, invocation_id, kind, lifecycle_op_id?, intent_id?, recorded_at)`.
  - One command may write several operations. Each gets a row under the same `invocation_id`.
  - Attribution is by recorded id. It is also by the operation user and host that kiki sets for each run, and that jj stores on the operation. kiki sets no operation description.
  - [Attribution](op-log-watcher.md#op-attribution) stops only one thing: an operation of kiki's own does not trigger the cascade again. Every attributed operation is still classified for workspace heads and [checkpoint tracking](op-log-watcher.md#checkpoint-tracking).
  - Kind `Integration` marks a deliberate merge of operation heads.

#### Operation-history cache

Four of these tables form the [operation-history cache](../appendix-a-glossary.md#operation-history-cache), kiki's copy of the parts of [jj](../appendix-a-glossary.md#ext-jj)'s [operation log](https://docs.jj-vcs.dev/latest/operation-log/) that it needs: `op_history`, `op_history_parents`, `op_workspace_heads`, and `op_watch_frontier`. The fifth, `op_history_anchors`, records [re-anchoring](../appendix-a-glossary.md#re-anchoring) of that [cache](../appendix-a-glossary.md#ext-cache).

- **`op_history`**: the cache of operation nodes.
  - Columns: `(repo_id, op_id, committed_at, observed_at, processed_at?)` with `UNIQUE (repo_id, op_id)`.
  - A row is processed only after every relevant [workspace](../appendix-a-glossary.md#workspace) transition for that node has been classified [durably](../appendix-a-glossary.md#ext-durable).

- **`op_history_anchors`**: re-anchoring records. An anchor is a new starting point for kiki's view of operation history.
  - Columns: `(repo_id, anchor_id, head_op_ids_json, reason: Silent | Repair, repo_issue_id?, recorded_at)`.
  - A row is written when [operation history was rewritten](op-log-watcher.md#operation-history-rewritten): a recorded operation that was an [ancestor](../appendix-a-glossary.md#ext-ancestor) of the last recorded frontier is no longer reachable from the current frontier. jj's constant root operation is never counted.
  - `Silent` is written when no [thread](../appendix-a-glossary.md#thread)'s [bookmark](../appendix-a-glossary.md#bookmark) or head differs from its cached value. `Repair` is written when the approved [`reanchor-history`](../appendix-a-glossary.md#reanchor-history) plan is applied, and it names the repo issue. Between detection and that approval, no anchor row exists: bookmark classification is paused in that repo, and it resumes from the anchor recorded on approval.
  - [Placements](../appendix-a-glossary.md#checkpoint-placement) and [successions](#threads-checkpoints-and-lifecycle) recorded before an anchor are evaluated through the cached [expected targets](../appendix-a-glossary.md#expected-bookmark-target) as of that anchor.
  - Operation ancestry is computed only from the anchor forward.

- **`op_history_parents`**: the edges of the operation [DAG](../appendix-a-glossary.md#ext-dag), one row per parent link.
  - Columns: `(repo_id, op_id, parent_op_id)` with `UNIQUE (repo_id, op_id, parent_op_id)`.
  - No code path may collapse an operation with multiple parents to a single parent. (That would be a single ["last seen" cursor](../appendix-a-glossary.md#ext-cursor).)

- **`op_workspace_heads`**: for each operation view, where each workspace's [`@`](../appendix-a-glossary.md#ext-working-copy-commit) was.
  - Columns: `(repo_id, op_id, workspace_id, change_id, commit_id)` with `UNIQUE (repo_id, op_id, workspace_id)`.
  - The `workspace_id` part of the key is [essential](op-log-watcher.md#why-the-cache-is-per-workspace), because each workspace has its own `@`.

- **`op_watch_frontier`**: the current known set of operation heads (the [operation frontier](../appendix-a-glossary.md#operation-frontier)).
  - Columns: `(repo_id, op_id, observed_at)` with `UNIQUE (repo_id, op_id)`.
  - Restart [catch-up](../appendix-a-glossary.md#catch-up) walks every not-yet-processed ancestor reachable from this frontier, in [topological order](https://en.wikipedia.org/wiki/Topological_sorting) (parents before children).
  - It is not a scan from one “last seen” position to one head.

#### Publishing, config, credentials, and approvals

- **`pr_links`**: links each [thread](../appendix-a-glossary.md#thread) to its [pull request](https://docs.github.com/en/pull-requests) (thread → PR).

- **`thread_config`**: the [per-thread config layer](../11-configuration.md#precedence): key/value/updated_at.

- **`credentials`**: the repo-scoped [credentials](../appendix-a-glossary.md#ext-credential) kiki has issued.
  - Columns: `(cred_id, kind: 'ThreadScoped' | 'RegistrationScoped', thread_id?, repo_id?, issued_at, revoked_at?)`.
  - The `Admin` credential is not stored here. It lives in the user-level database, in [`user_credentials`](#tables).
  - [Automation credentials](../appendix-a-glossary.md#automation-credential) are not stored here either. They belong to the user and live in `automation_credentials`.
  - Operational calls cannot substitute Admin for [human approval](../appendix-a-glossary.md#human-approval) or for a [`PolicyApproval`](../appendix-a-glossary.md#policy-approval).

- **`approval_challenges`**: one row per [`BeginApproval`](../appendix-a-glossary.md#beginapproval). Each row is a plan waiting for a decision, or a plan the active policy already allowed.
  - Columns: `(challenge_id, requester_cred_id, presenter_id?, method, repo_id, thread_id?, args_digest, rendered_plan, risk_labels, policy_decision: Allowed | RequireHuman | NoMatch, policy_rule_name?, nonce, created_at, expires_at, confirmed_at?, confirmed_foreground_tty?, cancelled_at?)`.
  - `BeginApproval` saves the exact plan before returning it for display.
  - `risk_labels` is the plan's set of [risk labels](../appendix-a-glossary.md#risk-label), computed in [preflight](../appendix-a-glossary.md#preflight). It is part of the rendered plan, so `args_digest` covers it.
  - `policy_decision` and `policy_rule_name` record what the active policy said about this plan. `NoMatch` is also the value when no policy is active.
  - When the decision is `Allowed`, the same transaction inserts the `Policy` approval row (in `human_approvals`). The challenge is then closed. No presenter can confirm it.
  - The one exception is a request that asks for a human anyway (`kk --confirm`). Then no approval row is inserted, and the challenge stays open for the presenter.
  - Only an enrolled foreground [presenter](../appendix-a-glossary.md#approvalpresenter) may tie itself to the challenge and confirm the [nonce](../appendix-a-glossary.md#ext-nonce) and [digest](../appendix-a-glossary.md#ext-hash).
  - Three things happen in one [transaction](https://en.wikipedia.org/wiki/Database_transaction) in the target's database: the presenter is tied to the challenge, the proof of confirmation is saved, and the capability is issued.

- **`human_approvals`**: one-use [capabilities](../appendix-a-glossary.md#ext-capability). Each row is one one-shot approval: a [human approval](../appendix-a-glossary.md#human-approval) or a `PolicyApproval`. The table keeps its name, and the `kind` column tells the two apart.
  - Columns: `(approval_id, kind: Human | Policy, challenge_id UNIQUE, requesting_cred_id, approving_presenter_id?, policy_digest?, rule_name?, risk_labels, method, repo_id?, thread_id?, args_digest, issued_at, expires_at, claimed_at?, operation_id?, consumed_at?, consuming_audit_id?)`.
  - A `Human` row has `approving_presenter_id` and no `policy_digest` or `rule_name`. A `Policy` row has `policy_digest` and `rule_name` and no `approving_presenter_id`.
  - `policy_digest` names the `automation_policies` row that was active when the approval was issued. `rule_name` is the rule that allowed the plan.
  - `risk_labels` is copied from the challenge for both kinds.
  - Both kinds are claimed, resumed, and consumed by the same rules below.
  - The claim and the creation of the exact `approved_operations` envelope (its record) happen [atomically](../appendix-a-glossary.md#ext-atomic) (together or not at all), before external effects.
  - A claimed approval can resume only that [operation id](../appendix-a-glossary.md#ext-operation). It cannot authorize another plan.
  - Completion marks it consumed.
  - Approvals [fail closed](../appendix-a-glossary.md#fail-closed) (kiki refuses them) when they are expired, [replayed](../appendix-a-glossary.md#ext-replay-attack) (used again), or unconfirmed. They also fail closed when the method, the target, or the channel does not match, or when the arguments have changed.
  - A `Policy` approval also fails closed when its requesting credential has been revoked. Revoking the policy issues no new approvals. An approval already issued stays valid until its short expiry.

- **`approved_operations`**: the general record of a claimed approval, called an envelope. It ties one approval to the one operation it authorized.
  - Columns: `(operation_id, approval_id UNIQUE, kind, thread_id?, plan_digest, state: Claimed | Running | Completed | Failed | OutcomeUnknown, claimed_at, updated_at, completed_at?, result_digest?, last_error?)`.
  - Lifecycle operations link their envelope to `thread_lifecycle_ops`.
  - Publish, parent-merge remote updates, sensitive snapshots, and other consequential methods use this envelope directly.
  - One approval creates one [immutable](../appendix-a-glossary.md#ext-immutable) (never changed) envelope. Recovery may resume only its stored plan.

- For [`SnapshotWorkspace`](../09-commands.md#kk-thread-snapshot), save the caller, request ID, approved inputs, [jj](../appendix-a-glossary.md#ext-jj) invocation identity, any held [batch](../appendix-a-glossary.md#tool-batch) and its completion, and the [attributed](op-log-watcher.md#op-attribution) result. A request ID identifies one journal across retries and credential rotation.

- **`approved_operation_steps`**: the [idempotent](../appendix-a-glossary.md#ext-idempotent) journal of external effects for an approved operation.
  - Columns: `(operation_id, ordinal, name, state, input_fingerprint, result_json?, error?)`, unique by `(operation_id, ordinal)`.
  - A push to a [remote](../appendix-a-glossary.md#ext-remote) and a change of a PR's base are separate steps.
  - An unknown remote result becomes `OutcomeUnknown` until observation proves success or failure.
  - Read-only approved snapshots record their repository observation and result digest as one completed step. They do not leave behind a capability that could be used again with no journal.

- **`audit_log`**: the [append-only](../appendix-a-glossary.md#ext-append-only) log of attempts against this repo.
  - Columns: `(audit_id, timestamp, cred_id?, approval_id?, presenter_id?, transport_peer, declared_scope?, method, args_summary, outcome, policy_digest?, rule_name?, policy_principal?, policy_operation?, risk_labels?)`.
  - The five policy columns are filled on the `BeginApproval` row that issues a `PolicyApproval`. `policy_principal` is the [principal](../appendix-a-glossary.md#ext-principal) the rule matched, such as `credential:ci` or `thread:self`. `policy_operation` is the operation name the rule matched, such as `close`.
  - A `BeginApproval` that ends in `RequireHuman` or `NoMatch` fills `risk_labels` and, for `RequireHuman`, `rule_name`.
  - Null (empty) identities explicitly represent unidentified or rejected callers.
  - Attempts that can be parsed (read as a valid message), and whose target repo is open and has no [unregister fence](../appendix-a-glossary.md#registration-fence), go here. Unregister and calls to a fenced registration use the user [audit log](../appendix-a-glossary.md#ext-audit-log). Attempts whose repo cannot be found go to per-user `user_audit_log`. So there is exactly one authoritative row per attempt.

#### Follow-up prompt requests

A follow-up prompt is text sent to a running agent with [`kk prompt`](../09-commands.md#kk-prompt) ([D-0012](https://github.com/skeswa/kiki/blob/main/journal/decisions/0012-submit-follow-up-prompts-as-user-turns.md)). Each `prompt_requests` row records the requester [credential](../appendix-a-glossary.md#ext-credential) id, request id, thread id, [incarnation](../appendix-a-glossary.md#incarnation) id, text [digest](../appendix-a-glossary.md#ext-hash), approved operation id, outcome, and optional [harness](../appendix-a-glossary.md#harness) turn receipt. The request id is unique across this repo, including retired credential generations (older secrets that were replaced). A different requester that presents an existing id receives a generic refusal and no receipt. It cannot send a second turn. Insert the row in the same [transaction](../appendix-a-glossary.md#ext-transaction) as the approval claim. Only the first claim may send. A crash between claim and receipt leaves the outcome unknown until the original harness record proves acceptance. The row holds no prompt text.

#### Thread events

- **`thread_events`**: the [append-only](../appendix-a-glossary.md#ext-append-only) [event](../appendix-a-glossary.md#ext-event-stream) log behind [`StreamThreadEvents`](grpc.md#streaming-events).
  - Columns: `(thread_id, seq, repo_seq, kind, payload_json, recorded_at)` with `UNIQUE (thread_id, seq)` and `UNIQUE (repo_seq)`.
  - Each row is one event for one [thread](../appendix-a-glossary.md#thread): a state transition, a [cascade](../appendix-a-glossary.md#cascade-reconciliation) event, or a [transcript](../appendix-a-glossary.md#thread-transcript) append.
  - `seq` is the monotonic number that `StreamThreadEvents` carries: it only goes up, per thread. [`kkd`](../appendix-a-glossary.md#kkd) allocates it and inserts the row in the same [transaction](../appendix-a-glossary.md#ext-transaction) as the change the event reports. So `seq` survives a `kkd` restart and never repeats or goes backward.
  - `repo_seq` orders every [summary stream](grpc.md#repo-summaries), including one filtered to a single thread. Full detail uses per-thread `seq`. The [cursor](../appendix-a-glossary.md#ext-cursor) (the caller's place in the stream; see [D-0017](https://github.com/skeswa/kiki/blob/main/journal/decisions/0017-scope-event-cursors.md)) carries the appropriate number and its stream scope. A jump in `repo_seq` on a filtered stream can mean that other threads produced the events in between.
  - A row is a notice, not authority. The tables above remain the source of truth for state. See [gRPC](grpc.md).

#### Transcript

- **`thread_messages`**: per-thread transcript rows (the [thread transcript](../appendix-a-glossary.md#thread-transcript)).
  - Columns: `(thread_id, change_id?, commit_id?, op_id?, session_id, seq, captured_at, author, direction, text, dedup_key, synthesized, anchor_unknown)` with `UNIQUE (thread_id, dedup_key)`.
  - There is an [FTS5](https://www.sqlite.org/fts5.html) virtual table over `text`. FTS5 is [SQLite](../appendix-a-glossary.md#ext-sqlite)'s full-text search.
  - A CHECK constraint (a rule that SQLite enforces on each row) ties `anchor_unknown` to whether the `(change_id, commit_id, op_id)` triple is null. (See [the rule](#constraints-and-transactional-invariants) and [`anchor_unknown=TRUE`](../appendix-a-glossary.md#anchor-unknown-true).)
  - See [Transcript](../06-transcript.md).

- **`thread_changes`**: one row per ([thread](../appendix-a-glossary.md#thread), change_id) pair.
  - It carries `tombstoned_at?` (set when the change was abandoned) and `redirected_to?` (the change it was folded into by a [squash](../appendix-a-glossary.md#ext-squash)).

- **`transcript_offsets`**: where transcript capture last stopped, per (thread, session_id).
  - Columns: `(byte_offset, last_row_uuid)`. They let tailing (reading new lines as they are added) resume safely after a crash.
  - Both fields advance in the same [transaction](../appendix-a-glossary.md#ext-transaction) as the corresponding `thread_messages` insert.

- **`pending_kkd_prepends`**: a short-lived table of messages that kiki prepended (see [`pending_kkd_prepends`](../appendix-a-glossary.md#pending-kkd-prepends)). It is TTL-bounded: rows expire after a time limit.
  - Columns: `(prepend_id PRIMARY KEY, thread_id, text_sha256, inserted_at)`.
  - Duplicate `(thread_id, text_sha256)` rows are allowed. They are consumed FIFO (first in, first out).
  - The match key leaves out `session_id`, so a reopen that starts a fresh harness session still matches correctly.

- **`provider_egress_consents`**: remembered, revocable grants that allow transcript text to be sent to a model provider.
  - Columns: `(consent_id, thread_id, provider_identity, purpose: 'catch_up' | 'transcript_mcp', disclosure_version, granted_at, granted_by_presenter_id?, policy_approval_id?, revoked_at?)`.
  - Exactly one source is present. The [presenter](../appendix-a-glossary.md#approvalpresenter) id identifies a human grant. A grant made with no person present has a claimed [policy approval](../appendix-a-glossary.md#policy-approval) made for that consent. That approval identifies the rule, the policy [digest](../appendix-a-glossary.md#ext-hash), and the [credential](../appendix-a-glossary.md#ext-credential) that asked.
  - Consent is valid only for the exact thread, configured provider identity, purpose, and disclosed policy version.
  - Local preview is not [provider egress](../appendix-a-glossary.md#provider-egress) (text leaving for a model provider).
  - Returning transcript-derived text through a hosted-model [MCP](https://modelcontextprotocol.io/) call is provider egress. It must check an active `transcript_mcp` grant before reading rows.

### v2-only

- `causal_chains`, `causal_chain_visits`: deferred until the broader [MCP](../appendix-a-glossary.md#ext-mcp) substrate ships. See [Roadmap](../16-roadmap.md#causal-chains) and [causal chain](../appendix-a-glossary.md#causal-chain).

<a id="constraints-and-transactional-invariants-worth-calling-out"></a>

## Constraints and transactional invariants

This section lists rules that must hold across columns and tables. Several of them say that two changes must happen in the same [transaction](https://en.wikipedia.org/wiki/Database_transaction): either both are saved or neither is.

### `threads`

- **Required ids.**
  - `thread_head_commit_id`, `checkpoint_commit_id`, `checkpoint_change_id`, `checkpoint_op_id`, `bookmark_expected_commit_id`, `bookmark_expected_op_id`, and `owned_stack_base_commit_id` are required in `Active`, `ClosePreflight`, `CloseCommit`, `CloseFailed`, `Closed`, and `ProjectionDiverged`.
  - Destroy states retain every still-valid id until the corresponding journaled deletion step.
  - These ids may be null only in two cases: while the corresponding creation step has not completed, or after its exact destructive step is recorded.
- **Checkpoint fields.**
  - `bookmark_expected_commit_id` is the [expected bookmark target](../appendix-a-glossary.md#expected-bookmark-target). It need not equal `thread_head_commit_id` while active.
  - `checkpoint_commit_id` must equal the latest `thread_checkpoints` row's `placed_commit_id`.
  - `bookmark_expected_commit_id` must equal that placement, updated by its `thread_checkpoint_successions` rows on the agreed [frontier](../appendix-a-glossary.md#operation-frontier).
  - A placement resets the expected target to the placed commit in the same [transaction](../appendix-a-glossary.md#ext-transaction) that appends its row.
- **`Closed`.**
  - Entering `Closed` sets the archived `thread_head_commit_id` to the close checkpoint's target. So it requires `bookmark_expected_commit_id == thread_head_commit_id`.
  - The equality must keep holding while `Closed`. A `SameChange` or `Reverted` succession for a closed [thread](../appendix-a-glossary.md#thread) moves the archived `thread_head_commit_id` in the transaction that appends it. No other succession kind is valid there.
  - A reopened thread's [live head](../appendix-a-glossary.md#live-head) is the new empty [working-copy commit](../appendix-a-glossary.md#ext-working-copy-commit) that `jj workspace add` creates on the checkpoint. So it reads `current`.
  - `Closed` may have one unfinished or failed `Reopen` operation. An archived thread has no live [follows edge](../appendix-a-glossary.md#follows-edge). The close journal keeps the former links, the operation frontier at which they were cut, and how every pending [intent](../appendix-a-glossary.md#sync-intent) was resolved.
- **`Active`.**
  - Starting a new [incarnation](../appendix-a-glossary.md#incarnation) requires a [ready handshake](../appendix-a-glossary.md#ready-handshake). Cancelling [preflight](../appendix-a-glossary.md#preflight) preserves the existing binding.
  - Returning after a [freeze](../appendix-a-glossary.md#freeze) requires a journaled [verified resume](../appendix-a-glossary.md#verified-resume). The resume must show all of these to be the same as before:
    - the binding;
    - the prior ready evidence, where applicable;
    - the [server instance](../appendix-a-glossary.md#server-instance);
    - the [launcher](../appendix-a-glossary.md#pane-launcher); and
    - the original process identities and stop states.
  - Restore affected follows edges and verify every role that was live at freeze. A previously crashed [harness](../appendix-a-glossary.md#harness) may return to `Active` with `Crashed` [agent](../appendix-a-glossary.md#ext-agent) status. A changed identity, failed [compensation](../appendix-a-glossary.md#compensation), or failure to verify resume stays `CloseFailed`. Once termination begins, this way back to `Active` is closed.
  - A fresh handshake rechecks the launcher's OS identity and the `Open` server row. Verified resume checks [PID](../appendix-a-glossary.md#ext-process) and start time and treats any in-flight batch as unknown.
  - Staying `Active` requires all of these:
    - no unresolved `thread_projection_issues`;
    - no unfinished lifecycle operation other than a checkpoint operation (publish and detach run on `Active` threads);
    - a current [`terminal_bindings`](#terminals-and-processes) row in `Bound` whose `server_instance_id` is the current `Open` `terminal_servers` row, with a live `agent` role in `terminal_panes`.
  - Staying `Active` does not require a live incarnation. A harness that exited under a live launcher leaves the thread `Active` with [`AgentStatus`](../appendix-a-glossary.md#agentstatus) `Crashed`. It is never shown as working.
- **`ProjectionDiverged`.**
  - `ProjectionDiverged` requires at least one unresolved [projection issue](../appendix-a-glossary.md#projection-issue) and `projection_resume_lifecycle IN ('Active', 'Closed')`.
  - Other states require `projection_resume_lifecycle` to be null.
- **Failed states.**
  - `CreateFailed`, `CloseFailed`, or `DestroyFailed` requires the corresponding failed unfinished lifecycle operation.
  - A thread cannot return to `Active` from failed close until the journal records one of two things. One is a verified resume of the [frozen process set](../appendix-a-glossary.md#frozen-set) and its [terminal binding](../appendix-a-glossary.md#terminal-binding). The other is an explicit restart repair.
  - After destroy's first irreversible step, a thread cannot return to `Active`, `Closed`, or `ProjectionDiverged` just because kiki infers it.
- **Mismatches inside a [saga](../appendix-a-glossary.md#saga).** [Projection](../appendix-a-glossary.md#projection) mismatches caused inside `Creating`, `CloseCommit`, reopen, or `DestroyCommit` belong to that [lifecycle journal](../appendix-a-glossary.md#lifecycle-journal). They fail the saga that owns them. They never create an invalid `projection_resume_lifecycle` value.

### `threads` bookmark name

- A non-destroyed [thread](../appendix-a-glossary.md#thread)'s [bookmark](../appendix-a-glossary.md#bookmark) name is unique within the repo.
- Creation checks the [jj](../appendix-a-glossary.md#ext-jj) name as well as this constraint. Before the create-only command ([D-0015](https://github.com/skeswa/kiki/blob/main/journal/decisions/0015-create-only-bookmarks-and-preserve-revisions.md)), journal that the name is expected to be absent, and journal the unique invocation. A retry must verify its [attributed](op-log-watcher.md#op-attribution) [jj operation](../appendix-a-glossary.md#ext-operation). When kiki accepts a [rename](op-log-watcher.md#the-classifier), it may not adopt a name another thread holds.

### `thread_checkpoints` and `thread_checkpoint_successions`

- Both are [append-only](../appendix-a-glossary.md#ext-append-only) (rows are only added).
- A succession row requires `from_commit_id` to equal the [expected target](../appendix-a-glossary.md#expected-bookmark-target) in the parent view of `op_id`.
- `SameChange` and `PredecessorOtherChange` require the predecessor evidence [the classifier](op-log-watcher.md#the-classifier) names.
- `Reverted` requires `to_commit_id` to be a commit that an earlier placement or succession row of the same [thread](../appendix-a-glossary.md#thread) recorded as the expected target. The earlier row need not belong to the same placement. `reverted_to_checkpoint_id` names it. It also requires that no successor recorded after that row is still visible at `op_id`.
- `PredecessorOtherChange` requires `to_commit_id` to be the [live head](../appendix-a-glossary.md#live-head) or on the [owned chain](op-log-watcher.md#checkpoint-target-and-relationship). The base is not on the owned chain.
- `PredecessorOtherChange` is valid only for a thread whose lifecycle or `projection_resume_lifecycle` is `Active`.
- No succession row may be appended while the thread has an unresolved [bookmark](../appendix-a-glossary.md#bookmark) issue.
- A `Creation`, `Publish`, `Close`, or `Detach` row requires the placed commit to equal or descend from the expected target.
- No row of any reason may place the bookmark off the owned chain.
- A bookmark repair through `kk repair` is a new placement row with reason `RepairRestore`, `RepairAdopt`, `RepairChoose`, or `RepairUnhide`. It is never an edited succession.
- A `Reanchor` row requires an applied [`reanchor-history`](../appendix-a-glossary.md#reanchor-history) plan and a bookmark that is present, not [conflicted](../appendix-a-glossary.md#ext-conflict), and on the live head or the owned chain.

### `terminal_bindings`, `terminal_panes`, and `process_records`

- **Uniqueness.** Three partial [unique indexes](../appendix-a-glossary.md#ext-database-index) apply. (A partial unique index enforces uniqueness only over the rows that match a condition.)
  - One allows at most one non-`Ended` binding per [thread](../appendix-a-glossary.md#thread).
  - Another covers `(server_instance_id, group_ref)` for non-`Ended` bindings, so one [Rex](../appendix-a-glossary.md#rex) session belongs to at most one [binding](../appendix-a-glossary.md#terminal-binding).
  - Another allows one live (`ended_at IS NULL`) [pane](../appendix-a-glossary.md#ext-pane) row per `(terminal_binding_id, role)`.
- **`Bound`.** `Bound` requires a live `agent` pane row with `nonce_consumed_at` set. It is entered only by the [transaction](../appendix-a-glossary.md#ext-transaction) that accepts the `agent` claim. It does not require a `shell` or [`ui`](../appendix-a-glossary.md#ui-role-pane) row.
- **`terminal_servers`.** At most one row is not `Ended`. `Open` requires `server_instance_id`, `peer_pid`, and `peer_start_time`. A binding may name only a row that is `Open` or `Ended`, never one that is `Starting`.
- **[Nonce](../appendix-a-glossary.md#ext-nonce) use.**
  - A pane row is inserted only in the transaction that verifies the presented nonce against `provision_nonce_hash` and sets `nonce_consumed_at`.
  - The nonce cannot be reused for another binding.
  - A repeat of an accepted report from the same `(pid, start_time)` inserts nothing and returns the earlier answer.
- **Ending and retiring.**
  - Ending a binding ends its pane rows and retires its non-retired `agent_sessions` rows in the same transaction. It does this without acknowledging any [intent](../appendix-a-glossary.md#sync-intent).
  - Retiring an [incarnation](../appendix-a-glossary.md#incarnation) does not end a pane row or a binding.
  - Ending a `terminal_servers` row ends every binding that names it. The two tables live in different databases. So each repo database applies that rule when it next observes the instance change, before any binding of that instance is used.
- **Process records.** `process_records` rows are never deleted while the thread exists.
- **Before deleting a [workspace](../appendix-a-glossary.md#workspace).** A workspace-forget or directory-delete step may start only when all of these hold:
  - every `process_records` row of the [frozen set](../appendix-a-glossary.md#frozen-set) has `exit_verified_at`;
  - the [holder scan](../appendix-a-glossary.md#holder) recorded with [verified exit](../appendix-a-glossary.md#verified-exit) shows no holder other than the identities the approved plan accepted;
  - the [post-exit filesystem recheck](../appendix-a-glossary.md#post-exit-filesystem-recheck) equals the [final proof](../appendix-a-glossary.md#final-proof)'s journaled generation and [fingerprint](../appendix-a-glossary.md#ext-hash).

### `thread_lifecycle_steps`

- `(lifecycle_op_id, ordinal)` is unique.
- Step transitions are monotonic (they only move forward). The one exception: a failed [idempotent](../appendix-a-glossary.md#ext-idempotent) step may return to `Started` with an incremented attempt.
- A lifecycle operation may have only one step under way at a time.
- `Completed` requires a `result_json` with enough in it to recognize or [compensate](../appendix-a-glossary.md#compensation) the external effect.
- [Gate](../appendix-a-glossary.md#launch-gate) activation requires the [credential](../appendix-a-glossary.md#ext-credential), [hook](../appendix-a-glossary.md#ext-hook) configuration, [workspace](../appendix-a-glossary.md#workspace) head, [bookmark](../appendix-a-glossary.md#bookmark) checkpoint, and a `Bound` [terminal binding](../appendix-a-glossary.md#terminal-binding) whose `agent` [launcher](../appendix-a-glossary.md#pane-launcher) holds the gate claim. Gate activation does not enter `Active`.
- Only a [ready-handshake](../appendix-a-glossary.md#ready-handshake) [transaction](../appendix-a-glossary.md#ext-transaction) with a matching [incarnation](../appendix-a-glossary.md#incarnation) and settings [fingerprint](../appendix-a-glossary.md#ext-hash) completes creation and enters `Active`.
- An activated gate alone is never evidence of success.

### `thread_events`

- `(thread_id, seq)` is unique, and `seq` only goes up per [thread](../appendix-a-glossary.md#thread).
- `repo_seq` is unique, and it only goes up across the repo database.
- A row is inserted only in the [transaction](../appendix-a-glossary.md#ext-transaction) that commits the change it reports.
- Rows are never updated.

### `thread_messages`

- The CHECK constraint is: `(anchor_unknown=FALSE AND change_id IS NOT NULL AND commit_id IS NOT NULL AND op_id IS NOT NULL) OR (anchor_unknown=TRUE AND change_id IS NULL AND commit_id IS NULL AND op_id IS NULL)`.
- An anchor is the point in repo history that a row belongs to. In plain words: a row either has a full anchor and is not marked unknown, or has no anchor and is marked unknown. The two states cannot drift apart.

### `automation_policies` and `automation_credentials`

- At most one `automation_policies` row has an empty `superseded_at`.
- Activation sets `superseded_at` on the old row and inserts the new row in one [transaction](../appendix-a-glossary.md#ext-transaction). The policy [`kkd`](../appendix-a-glossary.md#kkd) evaluates changes when that transaction commits, never before.
- Activation with a presenter claims and consumes its `user_human_approvals` row in that same transaction. That row's `args_digest` must cover the new `policy_digest`.
- `policy_digest` must equal the [hash](../appendix-a-glossary.md#ext-hash) of `canonical_text`. `kkd` checks this when it loads the active row. On a mismatch, or on text it cannot parse, it loads no policy and reports the fault.
- At most one `automation_credentials` row per `name` has an empty `revoked_at`.
- An [automation credential](../appendix-a-glossary.md#automation-credential) never appears in `approval_presenters` or `user_credentials`, and nothing accepts it in place of either.

### `approval_challenges` and `human_approvals`

- `human_approvals.challenge_id` is unique. One challenge yields at most one approval, of one kind.
- A `Policy` row is inserted only in the [transaction](../appendix-a-glossary.md#ext-transaction) that inserts its challenge, and only when that challenge's `policy_decision` is `Allowed`.
- A `Policy` row's `policy_digest` must name the `automation_policies` row that is active in that same transaction.
- A `Policy` row's `rule_name` and `risk_labels` must equal its challenge's `policy_rule_name` and `risk_labels`.
- A `Human` row is inserted only in the transaction that records the presenter's confirmation on its challenge.
- A `Policy` row is never inserted for policy activation, for creating or rotating an [automation credential](../appendix-a-glossary.md#automation-credential), or for [presenter](../appendix-a-glossary.md#approvalpresenter) enrollment or recovery.
- The same rules hold for `user_approval_challenges` and `user_human_approvals`.

### `approved_operations`

- `approval_id` is unique and [immutable](../appendix-a-glossary.md#ext-immutable) (it never changes).
- `plan_digest` must equal the claimed approval's [digest](../appendix-a-glossary.md#ext-hash) of the arguments and rendered plan (the plan as shown).
- External steps cannot start before `state = Claimed`.
- Completion consumes the approval in the same [transaction](../appendix-a-glossary.md#ext-transaction) that commits the final result digest.
- `Failed` and `OutcomeUnknown` retain the claim. They can only retry or observe the same step plan. They never release the approval for reuse.

### `sync_intents`

- **Bases.** Both exact [base](../appendix-a-glossary.md#base) commits are required.
- **Prepared states.** `Materialized`, `Delivered`, and `Acknowledged` require a result [workspace](../appendix-a-glossary.md#workspace) commit, [byte-stable payload](../appendix-a-glossary.md#byte-stable-payload), complete anchor triple (change, commit, and operation ids), and `prepared_at`.
- **Soft path ([`SoftBatch`](../appendix-a-glossary.md#softbatch-delivery-proof)).**
  - Before any change to workspace files on the soft path, the [transaction](../appendix-a-glossary.md#ext-transaction) sets `delivery_mode = SoftBatch` and the complete `(barrier_incarnation_id, barrier_model_turn_id, barrier_tool_batch_id, barrier_bound_at)` [tuple](../appendix-a-glossary.md#ext-tuple). Partial tuples are invalid.
  - `batch_completed_at` requires that tuple. It may be written only by an [idempotent](../appendix-a-glossary.md#ext-idempotent) completion report carrying the same identities.
  - Soft acknowledgement requires three proofs:
    - exact completion of the batch;
    - a [harness](../appendix-a-glossary.md#harness) result, for a blocked call in that batch, that matches the saved payload; and
    - a later turn that follows the result in the same conversation.
  - Save the call, receipt [digest](../appendix-a-glossary.md#ext-hash), [incarnation](../appendix-a-glossary.md#incarnation), conversation and turn identities with the outcome.
  - With all three proofs the transaction may make up for a lost [`MarkDelivered`](../05-cascade.md#recovering-a-lost-delivery-mark) and advance `Materialized → Acknowledged`.
- **Restart path ([`RestartStartup`](../appendix-a-glossary.md#restartstartup-delivery-proof)).** `RestartStartup`:
  - clears the retired soft tuple without claiming acknowledgement;
  - requires the complete `(restart_incarnation_id, restart_startup_delivery_id)` pair;
  - acknowledges only at the first [pre-tool hook](../appendix-a-glossary.md#ext-hook) call of a [model turn](../appendix-a-glossary.md#model-turn) in that replacement incarnation, matched by incarnation id, after the session-start hook reported the one-use id with [`ReportHarnessReady`](grpc.md#harness-startup).
- **Recovery.** `RecoveryRequired` requires `recovery_reason`, `recovery_bundle_path`, and `recovery_fingerprint`. It is entered only in the transaction that records those [bundle](../appendix-a-glossary.md#recovery-bundle) fields. A person or script may select the commit to continue from ([D-0011](https://github.com/skeswa/kiki/blob/main/journal/decisions/0011-select-a-verified-recovery-successor.md)). For such an explicit selection, the repair journal records the [intent](../appendix-a-glossary.md#sync-intent) id, exact operation, bundle [fingerprint](../appendix-a-glossary.md#ext-fingerprint) and chosen commit when it claims the approval. On restart, compare the workspace with the recorded before and after states. Finish the same plan if proved, or stop with the bundle intact. Save the chosen commit and journal id on the intent before resuming delivery.
- **Conflict flag.** `result_has_conflicts` may be set only together with a result workspace commit. `conflicts_cleared_op_id` may be set only when `result_has_conflicts` is set.
- **Superseding.** Only an intent that has not been [materialized](../appendix-a-glossary.md#materialization) may become `Superseded`. When a close discards an intent, require `Detected`, no bound [barrier](../appendix-a-glossary.md#delivery-barrier), and an approval naming that intent. Save what became of the intent in the same transaction that cuts the [follows edge](../appendix-a-glossary.md#follows-edge). Preserve the prior state and edges in the close journal for verified [rollback](../appendix-a-glossary.md#ext-rollback).
- **Rebinding and retry bounds.**
  - A barrier tuple may be tied to a new batch after a contrary [delivery receipt](../appendix-a-glossary.md#delivery-receipt) only in a transaction that increments `soft_redelivery_count`.
  - kiki checks the retry limits against that column and the saved rows of replacement incarnations. It never checks them against a counter kept only in memory.
- **Exhaustion.**
  - [`delivery_exhausted_at`](../appendix-a-glossary.md#exhausted-intent) may be set only by the transaction that abandons the final permitted attempt.
  - While it is set, exactly two writes are valid. Both are explicit `kk repair` plans: a retry plan and a discard plan.
  - **Retry plan.** In one journaled transaction, a retry plan clears `delivery_exhausted_at`, increments [`delivery_epoch`](../appendix-a-glossary.md#delivery-epoch) (an integer starting at 0 that only goes up, per intent), records `delivery_rearmed_at` for display, and resets `soft_redelivery_count`.
  - Every replacement attempt saves the intent's `delivery_epoch` when it is created.
  - Attempt limits count only rows whose saved epoch matches the current epoch. This is an exact id comparison, never a timestamp one. So a [clock](../appendix-a-glossary.md#ext-system-clock) that is wrong or set back cannot move an attempt between epochs.
  - An intent with a retry plan applied (a "re-armed" intent) therefore gets exactly one fresh cycle and may exhaust again.
  - **Discard plan.** A one-shot-approved discard plan is the sole path to `Acknowledged` without delivery proof. It must record the resolution, and the approval that allowed it, in `recovery_details`.
  - Absent either plan:
    - no new barrier tuple or replacement incarnation may reference the intent;
    - restart recovery shows the blocked [thread](../appendix-a-glossary.md#thread) again instead of retrying;
    - the thread's computed [cascade](../appendix-a-glossary.md#cascade-reconciliation) status is `conflicted`.

### `agent_sessions`

- **Binding and identity.**
  - `terminal_binding_id` must name a binding of the same [thread](../appendix-a-glossary.md#thread).
  - Its [launcher](../appendix-a-glossary.md#pane-launcher) identity must equal the live `agent` row of that binding in `terminal_panes`.
  - Its [harness](../appendix-a-glossary.md#harness) identity, once recorded, must differ from the launcher identity.
  - A non-retired [incarnation](../appendix-a-glossary.md#incarnation) requires that binding to be non-`Ended`.
  - `thread_id` must equal the binding's thread.
- **Delivery pointer.**
  - `delivered_intent_id`, when non-null, must reference a same-thread `Materialized` or `Delivered` intent assigned to that incarnation's delivery mode.
  - A partial [unique index](../appendix-a-glossary.md#ext-database-index) allows at most one non-retired incarnation to claim an [intent](../appendix-a-glossary.md#sync-intent).
- **Replacement [processes](../appendix-a-glossary.md#ext-process).** Starting a replacement process does all of the following:
  - it retires the old incarnation;
  - before the harness starts, it records `startup_intent_id`, `startup_intent_epoch` copied from that intent's current `delivery_epoch`, and the saved payload [hash](../appendix-a-glossary.md#ext-hash);
  - it supplies that payload as the first startup message.
- Delivery-attempt limits count only rows whose saved epoch matches the intent's current one.
- The replacement's first managed [boundary](../appendix-a-glossary.md#safe-boundary) must prove [exclusive hooks](harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) again, and must give the [startup proof](../appendix-a-glossary.md#restartstartup-delivery-proof). Only then does it [atomically](../appendix-a-glossary.md#ext-atomic) acknowledge and clear both pointers.
- If the process exits earlier, the next replacement receives the same saved payload. kiki runs no interrupted tool again automatically.
- **`pause_state`.** It moves only forward: `None`, then `Stopping`, then `Stopped`, then `Killed`. Each value is written before the matching step. A row found in `Stopping` or `Stopped` at [`kkd`](../appendix-a-glossary.md#kkd) start is rolled forward to `Killed`. An incarnation whose `pause_state` is not `None` is never resumed, and it is retired once `Killed` is recorded.

## Migrations

Every [schema](../appendix-a-glossary.md#ext-schema) change ships as a [migration](https://en.wikipedia.org/wiki/Schema_migration).

- Migrations are forward-only: there is no way back to an older layout.
- Once a release is made, schema changes must keep older databases able to upgrade.
- The migration runner (the code that runs migrations) is part of [`kiki-core`](crates.md#why-four-crates).
