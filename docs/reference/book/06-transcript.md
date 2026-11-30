# Transcript

The [thread transcript](appendix-a-glossary.md#thread-transcript) is a local, searchable record of conversational text written by the human, the [agent](appendix-a-glossary.md#ext-agent), and kiki. (A [thread](appendix-a-glossary.md#thread) is kiki's unit of work.)

It is a memory aid for the human. After explicit [provider-egress consent](appendix-a-glossary.md#provider-egress-consent), permission to send text to the [model](appendix-a-glossary.md#ext-model) provider, it also serves the same thread's resumed agent. The true record of the code stays in [jj](https://docs.jj-vcs.dev/latest/) (the Jujutsu [version-control](appendix-a-glossary.md#ext-version-control) system) and in the files on disk.

Transcript capture, transcript reads, and transcript-backed [reopen catch-up](appendix-a-glossary.md#catch-up) are [v1.x](appendix-a-glossary.md#v1-x-polish) work. They are not part of the [acceptance slice](appendix-a-glossary.md#acceptance-slice) (the minimal first release). The acceptance-slice [cascade](appendix-a-glossary.md#cascade-reconciliation) protocol does not depend on a transcript row being written. This chapter sets the privacy rules and the shape of the stored data now, for when the feature ships.

## Storage

This section says where [transcript](appendix-a-glossary.md#thread-transcript) rows are kept and what they must never be used for. In short: they stay in kiki's own local database, and they never feed anything that gets published.

Transcript rows live in `~/.config/kiki/repos/<repo_id>/state.db`, a [SQLite](https://www.sqlite.org/) database file. The source repo's filesystem holds no transcript state. kiki keeps all of its per-repo working state under `~/.config/kiki/` (see [State schema](13-architecture/schema.md#database-split)).

Transcript rows are stored locally and are never published (the [local-storage / no-publication rule](appendix-a-glossary.md#local-storage-no-publication-rule)). They must not feed:

- [`kk publish`](09-commands.md#kk-publish) [PR](appendix-a-glossary.md#ext-pull-request) drafting
- [auto-describe](appendix-a-glossary.md#auto-describe)
- [auto-rename](appendix-a-glossary.md#auto-rename)
- any externally visible artifact (anything people outside this machine can see)

This prohibition holds even when the transcript would make the generated artifact better. The transcript contains dead ends, local reasoning, tool failures, and quoted material the user did not choose to publish.

Local storage is a storage promise, not an [egress](appendix-a-glossary.md#provider-egress) promise. (Egress means data leaving the machine.) Sending anything to a model provider is a separate, consented step. If the user explicitly requests [reopen catch-up](appendix-a-glossary.md#catch-up), kiki sends the selected catch-up text to the configured [harness](appendix-a-glossary.md#harness)/[model](appendix-a-glossary.md#ext-model) provider as [agent](appendix-a-glossary.md#ext-agent) input. [Reopen catch-up](#reopen-catch-up) defines the required consent boundary.

## Row model

Each piece of captured text is one database row. This section lists the fields every row records. The table that holds them is `thread_messages`, in [State schema](13-architecture/schema.md#transcript).

Each captured row records:

- `thread_id`
- optional [`change_id`](appendix-a-glossary.md#ext-change), [`commit_id`](appendix-a-glossary.md#ext-commit), and [`op_id`](appendix-a-glossary.md#ext-operation): [jj](appendix-a-glossary.md#ext-jj) anchors that tie the row to a point in repo history
- `session_id`
- [monotonic](appendix-a-glossary.md#ext-system-clock) per-thread `seq`: a counter that only increases
- `captured_at`
- `author`: `human`, `agent`, or [`kk`](appendix-a-glossary.md#kk)
- `direction`: `inbound_to_agent`, `outbound_from_agent`, or `local_record`
- `text`
- [`dedup_key`](#full-text-search-and-deduplication): the key that stops the same row from being stored twice
- [`synthesized`](appendix-a-glossary.md#synthesized-true): whether kiki wrote the text itself
- [`anchor_unknown`](appendix-a-glossary.md#anchor-unknown-true): whether the row has no known place in repo history

Some messages are written by kiki and sent to the [agent](appendix-a-glossary.md#ext-agent): [cascade](appendix-a-glossary.md#cascade-reconciliation) messages, [reopen catch-up](appendix-a-glossary.md#catch-up) messages, and [hard-escalation](appendix-a-glossary.md#hard-escalation) messages. These kiki-authored messages carry `author=kk`, `direction=inbound_to_agent`, and `synthesized=true`.

## Full-text search and deduplication

This section covers two things: how [transcript](appendix-a-glossary.md#thread-transcript) text is searched, and how kiki avoids storing the same row twice.

**Search.** [`thread_messages`](13-architecture/schema.md#transcript), the table of transcript rows, has an [FTS5](https://www.sqlite.org/fts5.html) virtual table ([SQLite](appendix-a-glossary.md#ext-sqlite)'s full-text index) over `text`. [`kk thread transcript --search <query>`](09-commands.md#kk-thread-transcript) uses that index.

**Deduplication.** `dedup_key` is the idempotency key, the value that makes a repeat harmless: inserting the same row twice has no effect. ([Idempotent](https://en.wikipedia.org/wiki/Idempotence) means doing something twice has the same effect as doing it once.) The key is built in one of two ways:

- Rows that kiki copies from a harness log use a row id from the harness, such as the `uuid` in a [Claude Code](appendix-a-glossary.md#ext-claude-code) [JSONL](https://jsonlines.org/) record. (A [harness](appendix-a-glossary.md#harness) is the [agent](appendix-a-glossary.md#ext-agent) program kiki runs.)
- Cascade-injection rows, which record the [cascade](appendix-a-glossary.md#cascade-reconciliation) messages kiki sends, use `cascade:<intent_id>`. This key has no session part, because kiki may deliver the payload (the saved message) of the same [intent](appendix-a-glossary.md#intent) again in another session.

## Capture

Capture is how text gets from the [agent](appendix-a-glossary.md#ext-agent) program into the [transcript](appendix-a-glossary.md#thread-transcript). This section says which sources kiki reads, what it keeps, and how it ties old rows to repo history.

The first capture [adapters](appendix-a-glossary.md#ext-adapter) (see [TranscriptAdapter](appendix-a-glossary.md#transcriptadapter)) copy rows from [harness](appendix-a-glossary.md#harness) log files:

- [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) session [JSONL](appendix-a-glossary.md#ext-jsonl); and
- [Codex](https://github.com/openai/codex) rollout JSONL.

JSONL is a file format with one [JSON](appendix-a-glossary.md#ext-json) record per line. A managed Codex thread's rollouts (Codex's own session logs) live under its [launch-scoped `CODEX_HOME`](13-architecture/harness-adapter.md#codex), a folder kiki generates for that thread's Codex. So discovery is [deterministic](appendix-a-glossary.md#ext-deterministic): kiki always knows where to look.

Captured:

- user text rows
- assistant text rows

Not captured initially:

- [token](https://platform.claude.com/docs/en/about-claude/glossary#tokens)-streaming deltas: the small pieces of text that arrive while the [model](appendix-a-glossary.md#ext-model) is still writing
- structured [tool calls](appendix-a-glossary.md#ext-tool-call)
- structured tool outputs
- extended-thinking blocks: the model's own working notes

### Backfill

[Backfill](appendix-a-glossary.md#backfill) means importing rows written while kiki was not watching. Backfill must anchor rows (tie each one to a point in repo history) using per-workspace [jj](appendix-a-glossary.md#ext-jj) op ([operation](appendix-a-glossary.md#ext-operation)) history (see the [operation-history cache](appendix-a-glossary.md#operation-history-cache)). If no reliable anchor exists, kiki inserts the row with `anchor_unknown=true` (see [`anchor_unknown=TRUE`](appendix-a-glossary.md#anchor-unknown-true)).

Backfill must not stamp old messages with whatever [`@`](appendix-a-glossary.md#ext-working-copy-commit) (the current [working-copy](https://docs.jj-vcs.dev/latest/working-copy/) revision) happens to be when kiki restarts. Later queries that look up rows by [change](appendix-a-glossary.md#ext-change) would then mislead.

## Recovery and idempotency

kiki's background [process](appendix-a-glossary.md#ext-process) can stop and restart while the [agent](appendix-a-glossary.md#ext-agent) keeps writing. This section says how capture picks up where it stopped without losing or repeating a message.

[Transcript](appendix-a-glossary.md#thread-transcript) capture may lag while [`kkd`](appendix-a-glossary.md#kkd) (the kiki [daemon](appendix-a-glossary.md#ext-daemon)) is down, but it must not silently miss or duplicate messages.

**Offsets.** For each `(thread_id, session_id)`, kiki stores a [`transcript_offsets`](13-architecture/schema.md#transcript) row containing `(byte_offset, last_row_uuid)`. This records how far into the log file kiki has read.

- On daemon restart, kiki resumes from that offset.
- If the [JSONL](appendix-a-glossary.md#ext-jsonl) file has rotated (the harness started a new file) or is shorter than the stored offset, kiki reads from the top. It skips rows it already has by using `INSERT OR IGNORE` over [`dedup_key`](#full-text-search-and-deduplication). That is a database insert that does nothing when the key is already there.

**Sessions.** [`kk reopen`](09-commands.md#kk-reopen) may reuse a [harness](appendix-a-glossary.md#harness) session id or create a new one, depending on harness behavior.

- A reused session resumes from its stored offset.
- A fresh session starts a new offset row.
- The thread transcript is the rows of all session ids together, ordered by `seq`, the thread's own counter.

**Cascade rows.** Cascade-injection rows, which record the [cascade](appendix-a-glossary.md#cascade-reconciliation) messages kiki sends, are not copied from harness JSONL.

- When transcript capture is enabled, the transcript projector (the code that writes transcript rows) records the [durable](appendix-a-glossary.md#ext-durable) [`MarkDelivered`](05-cascade.md#marking-delivery) event. It uses `dedup_key=cascade:<intent_id>` plus the payload (the saved message) and the anchor that are stored in that [`sync_intent`](appendix-a-glossary.md#sync-intent).
- A retry must send the saved payload again with exactly the same bytes (see [byte-stable payload](appendix-a-glossary.md#byte-stable-payload)).
- If [`@`](appendix-a-glossary.md#ext-working-copy-commit) advances between [materialization](appendix-a-glossary.md#materialization) and delivery, the row still belongs to the saved anchor.
- If this optional row cannot be written, that failure cannot fail or [roll back](appendix-a-glossary.md#ext-rollback) the cascade acknowledgement.

See [Cascade](05-cascade.md#delivery-protocol) for the delivery protocol these rows record.

## Reopen catch-up

[Catch-up](appendix-a-glossary.md#catch-up) gives a reopened [thread](appendix-a-glossary.md#thread)'s [agent](appendix-a-glossary.md#ext-agent) some context from the earlier conversation. It is a message composed from recent [transcript](appendix-a-glossary.md#thread-transcript) rows, and kiki sends it only when the human asks for it and agrees to send that text to the [model](appendix-a-glossary.md#ext-model) provider.

### What catch-up is

- Plain [`kk reopen`](09-commands.md#kk-reopen) does not send [transcript](appendix-a-glossary.md#thread-transcript) text to the [agent](appendix-a-glossary.md#ext-agent).
- `kk reopen --catch-up` explicitly requests a [catch-up](appendix-a-glossary.md#catch-up) composed from recent rows where `synthesized=false` (text kiki did not write itself; see [`synthesized=TRUE`](appendix-a-glossary.md#synthesized-true)). That filter keeps a catch-up from quoting an earlier catch-up.

### When the preview is released

A closed [thread](appendix-a-glossary.md#thread) has no live thread [credential](appendix-a-glossary.md#ext-credential). [`BeginApproval`](appendix-a-glossary.md#beginapproval) therefore discloses that [catch-up](appendix-a-glossary.md#catch-up) was requested but returns no [transcript](appendix-a-glossary.md#thread-transcript) text. (`BeginApproval` is the call that starts a one-shot approval: a [human approval](appendix-a-glossary.md#human-approval), or a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) when a rule in the activated [automation policy](appendix-a-glossary.md#automation-policy) allows the plan.)

Suppose [preflight](appendix-a-glossary.md#preflight) finds no applicable consent, and a person at a terminal wants catch-up. The preflight then requests the human reopen path (the [`require_human`](13-architecture/grpc.md#approval) request field) before the reopen approval is issued. A person must then confirm through the presenter, even if a rule could approve the reopen. An [automation credential](appendix-a-glossary.md#automation-credential) cannot take this path and exits with [code](09-commands.md#exit-codes) 3 before the approval is [claimed](04-authority.md#claiming-an-approval) (used up).

The [daemon](appendix-a-glossary.md#ext-daemon) releases the preview at one point only: after the exact reopen approval is claimed into its [durable](appendix-a-glossary.md#ext-durable) journal (the [record of its steps](appendix-a-glossary.md#lifecycle-journal)), and before the [harness](appendix-a-glossary.md#harness) starts. It releases the preview:

- only to the same enrolled foreground presenter, the local program that shows the plan to a person at the terminal (see [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter)); and
- only as an authorized, reversible step.

If the human declines [provider egress](appendix-a-glossary.md#provider-egress), kiki drops the catch-up and continues as a plain reopen, unless the human cancels the whole operation. No transcript text reaches the harness first.

When consent comes from a remembered grant or from a policy rule (see [Consent with no person present](#consent-with-no-person-present)), there is no one to show a preview to. The daemon releases no preview, and the catch-up goes to the harness at the same point in the reopen.

### Asking for consent

Before the first provider-bound [catch-up](appendix-a-glossary.md#catch-up), kiki shows that selected local [transcript](appendix-a-glossary.md#thread-transcript) text will be sent to the configured model provider. It then asks for foreground consent: an answer from a person at a [foreground](<https://en.wikipedia.org/wiki/Job_control_(Unix)>) terminal. The user may:

- approve once;
- remember approval for that [thread](appendix-a-glossary.md#thread), provider, and purpose; or
- cancel.

The user can revoke (withdraw) a remembered preference, and a change in provider identity makes it invalid. Remembering privacy consent suppresses that prompt only. It does not bypass the separate authority required to reopen a thread. The reopen still needs its own [one-shot approval](09-commands.md#foreground-approval-flow), from a person or from a policy rule that allows `reopen` (see [Commands](09-commands.md#kk-reopen)).

Kiki should offer a preview before consent. Kiki does not claim to scrub secrets or reliably redact the catch-up. Consent covers model-provider egress for reopen context only. It does not permit transcript use in publication, metadata generation, telemetry (usage data sent out), or unrelated [agent prompts](appendix-a-glossary.md#ext-prompt).

### Consent with no person present

Kiki is [headless](appendix-a-glossary.md#headless): a reopen can run with no terminal and no person. The consent question has no flag that answers it. With no person, consent for a [catch-up](appendix-a-glossary.md#catch-up) comes from two places only:

- a grant the person remembered earlier, for that [thread](appendix-a-glossary.md#thread), provider, and purpose; or
- a rule in the activated [automation policy](appendix-a-glossary.md#automation-policy) that names the operation [`consent:catch_up`](11-configuration.md#operations) and lists the provider in [`providers`](11-configuration.md#rule-keys).

The two approvals stay separate. A rule that allows `reopen` does not give consent, and a consent rule does not allow the reopen. A `*` in a rule's `operations` never matches a consent operation.

[`kkd`](appendix-a-glossary.md#kkd) checks for consent during the reopen [preflight](appendix-a-glossary.md#preflight). Without a foreground terminal, and with neither a remembered grant nor a matching rule, `kk reopen --catch-up` [fails closed](appendix-a-glossary.md#fail-closed) with [exit code](09-commands.md#exit-codes) 3 before anything changes. `kk reopen` without `--catch-up` then reopens the thread cold, which means with no catch-up text.

### How the catch-up is recorded

The [catch-up](appendix-a-glossary.md#catch-up) itself is captured as `synthesized=true` (see [`synthesized=TRUE`](appendix-a-glossary.md#synthesized-true)).

Before invoking the [harness](appendix-a-glossary.md#harness) with a catch-up or [hard-escalation](appendix-a-glossary.md#hard-escalation) message that kiki puts in front of the conversation, [`kkd`](appendix-a-glossary.md#kkd) inserts a [`pending_kkd_prepends`](appendix-a-glossary.md#pending-kkd-prepends) sidecar row. A sidecar row is a helper row kept beside the main data. The row is keyed by `(thread_id, sha256(text))` and has a short TTL ([time to live](https://en.wikipedia.org/wiki/Time_to_live): how long it stays valid). Here `sha256(text)` is a [hash](https://en.wikipedia.org/wiki/Cryptographic_hash_function), a fingerprint of the text.

The [JSONL](appendix-a-glossary.md#ext-jsonl) projector (the code that turns log lines into transcript rows), when installed, uses that sidecar row. When the harness later writes the message to its log as a user row, the projector marks that row as `author=kk`, `direction=inbound_to_agent`, and `synthesized=true`.

The sidecar match intentionally omits `session_id`, because a reopen with a fresh [harness session](13-architecture/harness-adapter.md#two-session-ids) may not have a session id until after the harness starts. Duplicate `(thread_id, text_sha256)` rows are allowed and consumed first-in, first-out (the oldest is used first). So two messages with exactly the same bytes, added within the TTL window, produce two synthesized rows.

Catch-up source queries must exclude `synthesized=true` rows. This prevents reopen catch-ups from quoting older catch-ups, [cascade](appendix-a-glossary.md#cascade-reconciliation) messages, or hard-escalation text back into themselves.

## Read API

This section says who can read a [transcript](appendix-a-glossary.md#thread-transcript) and by which route. A person can use the transcript command. An [agent](appendix-a-glossary.md#ext-agent) may read its own transcript through MCP once the exact provider and purpose have a recorded consent grant.

**Human reads.** The [v1.x](appendix-a-glossary.md#v1-x-polish) human [CLI](appendix-a-glossary.md#ext-cli) reads transcripts through `kk thread transcript`. It offers these kinds of query:

- reads by [change](appendix-a-glossary.md#ext-change);
- full-text search;
- ranges of changes;
- tail reads, which show the newest rows;
- filtering by anchored, tombstoned, or synthesized rows. An anchored row is tied to a known point in repo history. A tombstoned row belongs to a change that was [abandoned](13-architecture/schema.md#transcript). A synthesized row was [written by kiki](appendix-a-glossary.md#synthesized-true).

The flags are listed in [Commands](09-commands.md#kk-thread-transcript).

**Agent reads.** Agent transcript reads over [MCP](https://modelcontextprotocol.io/) (the [Model](appendix-a-glossary.md#ext-model) Context Protocol, the tool-call interface agents use) are v1.x polish. When they ship, they are same-thread only.

An MCP transcript result travels over local IPC ([inter-process communication](https://en.wikipedia.org/wiki/Inter-process_communication), programs on one machine talking to each other) on its first hop. But it normally becomes model-provider input when the [harness](appendix-a-glossary.md#harness) returns tool output to a hosted model. So permission to read the same thread is needed, but it is not enough.

- Before enabling transcript MCP for a managed harness, kiki requires remembered [provider-egress consent](appendix-a-glossary.md#provider-egress-consent) for purpose `transcript_mcp` and for that harness's current provider identity (which service the text would go to).
- MCP itself cannot open the foreground prompt or grant consent. Without a matching record it returns `ConsentRequired` and no transcript content.
- A person grants that purpose through the foreground privacy-consent CLI/TUI surface. Revoking it needs no approval: [`kk privacy consent revoke`](09-commands.md#kk-privacy-consent) works with or without a terminal.
- With no person present, `kk privacy consent grant transcript-mcp` records the grant only when an activated policy rule names `consent:transcript_mcp` and lists that provider (see [Provider-egress consent](#provider-egress-consent)).

## Provider-egress consent

[Provider-egress consent](appendix-a-glossary.md#provider-egress-consent) is the recorded permission to send one [thread](appendix-a-glossary.md#thread)'s [transcript](appendix-a-glossary.md#thread-transcript) text to one model provider for one purpose. A person gives it, or a policy rule the user activated for exactly that purpose and provider gives it. This section says what each record contains and how narrowly it applies.

Provider-egress consent is a privacy policy record. It is not a `HumanApproval` (see [human approval](appendix-a-glossary.md#human-approval)), not an ordinary [`PolicyApproval`](appendix-a-glossary.md#policy-approval), and not configuration. Each [durable](appendix-a-glossary.md#ext-durable) record binds:

- `repo_id`;
- `thread_id`;
- normalized provider identity: one standard form of who receives the text. It has these parts:
  - the [harness](appendix-a-glossary.md#harness);
  - the provider/service;
  - the endpoint origin, the base address the text is sent to;
  - when available, a non-secret [fingerprint](appendix-a-glossary.md#ext-hash) of the account or tenant (the customer group the account belongs to);
- purpose: `catch_up` or `transcript_mcp`;
- disclosure-policy version (which wording of the notice was shown), grant time, and optional revocation time.

**Granting.** Before granting, the [foreground presenter](appendix-a-glossary.md#approvalpresenter), the local program that asks a person at the terminal, shows the provider identity, purpose, thread scope, and the absence of secret scrubbing.

- A remembered grant applies only to that exact [tuple](appendix-a-glossary.md#ext-tuple) (that exact combination of values).
- A change in thread, provider, endpoint, account/tenant, purpose, or disclosure version [fails closed](appendix-a-glossary.md#fail-closed) and asks again. "Fails closed" means kiki refuses until it has a new answer.
- A one-time [catch-up](appendix-a-glossary.md#catch-up) approval attaches only to that invocation. kiki does not insert it as a remembered grant.

**Granting by policy.** A machine with no person can still use a provider-backed feature, through one narrow path: a rule in the activated [automation policy](appendix-a-glossary.md#automation-policy) (see [Authority](04-authority.md#automation-policy) and [Configuration](11-configuration.md#automation-keys)).

- The rule must name the operation `consent:<purpose>`: `consent:catch_up` or `consent:transcript_mcp`.
- The rule must list the normalized provider identity in `providers`. A consent rule without `providers` is invalid, and there is no `*` for providers.
- A `*` in the rule's `operations` never matches a consent operation. A rule that approves everything else still gives no consent.
- The rule counts only after [`kk automation apply`](09-commands.md#kk-automation-apply) activates it. Writing it in the config file grants nothing.
- The rule stands in for the person's confirmation only. [`kkd`](appendix-a-glossary.md#kkd) still records the consent with the same tuple, and it writes an [audit row](appendix-a-glossary.md#ext-audit-log) with the rule name and the policy [digest](appendix-a-glossary.md#ext-fingerprint).
- A changed provider, endpoint, or account needs a fresh grant for the new identity. Each activated consent rule is bound to the disclosure version shown at activation. A changed disclosure requires a new activation or a fresh presenter grant.
- Consent rules ship with the transcript features they gate, which are [v1.x](appendix-a-glossary.md#v1-x-polish).

**Storage and revocation.** Consent records live in the registered repo's [SQLite](appendix-a-glossary.md#ext-sqlite) database. They are inspectable and revocable. Revocation takes effect before the next provider-bound read. It does not recall content already sent. Revoking a record does not change the policy: while a consent rule stays active, it can give the consent again. To stop that, remove the rule and run `kk automation apply`, or run [`kk automation revoke`](09-commands.md#kk-automation-revoke).

**What cannot create a grant.** None of these can create a grant:

- a plain config key in any layer;
- [environment variables](https://en.wikipedia.org/wiki/Environment_variable);
- [CLI](appendix-a-glossary.md#ext-cli) flags;
- [MCP](appendix-a-glossary.md#ext-mcp) calls;
- an operational one-shot approval: a `HumanApproval` or a `PolicyApproval` for some other operation.

Only two things can: a person at the foreground presenter, and an activated policy rule that names the purpose and the provider.

## Privacy and retention

This section states what kiki promises about [transcript](appendix-a-glossary.md#thread-transcript) privacy and how long rows are kept.

Kiki performs no secret scrubbing: it does not find and remove secrets. Three promises stay separate:

- rows are stored locally;
- rows are never used for publication; and
- [provider egress](appendix-a-glossary.md#provider-egress) requires explicit consent.

Redaction (removing private parts) that is "usually right" is not enough for text that may contain prompts, quoted source, command output, or tool failures.

The initial transcript release has no retention cap: rows are not deleted to limit their age or amount. [SQLite](appendix-a-glossary.md#ext-sqlite) is expected to handle the volume because [token](https://platform.claude.com/docs/en/about-claude/glossary#tokens) deltas and tool payloads are not captured.

[`kk close`](09-commands.md#kk-close) preserves transcript rows. [`kk thread destroy`](09-commands.md#kk-thread-destroy) deletes them by default; `--keep-log` is the explicit opt-out that keeps them.
