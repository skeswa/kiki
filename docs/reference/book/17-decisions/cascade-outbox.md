# Embedded cascade outbox design note

> Superseded by [D-0022](https://github.com/skeswa/kiki/blob/main/journal/decisions/0022-deliver-repeatable-notes.md).

A [cascade](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#cascade-reconciliation) is how kiki carries a parent [thread](../appendix-a-glossary.md#thread)'s changes into the threads that [follow](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#follows) it. An [outbox](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#embedded-cascade-outbox) is a stored message that is waiting to be delivered. This note records where kiki keeps the message it delivers to an [agent](../appendix-a-glossary.md#ext-agent) after a cascade, and how it proves the agent received it.

## Decision

The [durable](../appendix-a-glossary.md#ext-durable) [`sync_intent`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#sync-intent) row embeds the [cascade outbox](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#embedded-cascade-outbox). (A [`sync_intent`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/schema.md#metadata-and-cascade) is kiki's database record of one [cascade reconciliation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#cascade-reconciliation).) Once reconciliation succeeds, the same [transaction](https://en.wikipedia.org/wiki/Database_transaction) stores all of these:

- the result operation and [workspace](../appendix-a-glossary.md#workspace) commit,
- the byte-stable synthetic payload (the message, saved so its bytes stay the same),
- the [transcript](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-transcript) [anchor](../17-decisions/transcript-anchoring.md),
- the preparation timestamp, and
- the `Materialized` state.

There is no separate `cascade_outbox` table, context queue, or family of progress counters. The ordered intent sequence and intent state are the protocol authority. Status displays are queries over those rows.

## Delivery proofs

Every delivered intent uses one of [two explicit modes](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#delivery-protocol). The proof for each mode lives on the [intent](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#sync-intent).

- [`SoftBatch`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#softbatch-delivery-proof) binds the current runtime [incarnation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#incarnation) (one launch of the [agent](../appendix-a-glossary.md#ext-agent) [process](../appendix-a-glossary.md#ext-process)), [model turn](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#model-turn), and [tool batch](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#tool-batch).
  - [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) may invoke several [`PreToolUse`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#pretooluse) handlers concurrently for one assistant response. So the first [admitted](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#batch-admission) call [durably](../appendix-a-glossary.md#ext-durable) fixes `Block(intent_id)` before reconciliation can mutate files or release the [lock](../appendix-a-glossary.md#ext-lock).
  - Every sibling call is blocked.
  - Once the payload is prepared, every sibling receives the saved bytes.
  - While reconciliation is incomplete, siblings wait or [fail closed](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#fail-closed) rather than pass through.
- [`RestartStartup`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#restartstartup-delivery-proof) binds a replacement incarnation and a kiki-minted, one-use `startup_delivery_id`.
  - The tagged payload is the replacement process's mandatory first [harness](../appendix-a-glossary.md#harness) input.
  - Its acceptance handshake marks delivery.
  - Only the first model turn that causally echoes that exact id may acknowledge it.
  - _Note, 2026-11-16:_ the echo requirement was later replaced. The [session-start hook](../appendix-a-glossary.md#ext-hook) now reports the id with `ReportHarnessReady`, and [`kkd`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kkd) matches the first pre-tool hook call of a model turn in that incarnation by its incarnation id. See [Acknowledging a restart delivery](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#acknowledging-a-restart-delivery).
  - Startup input does not invent a tool batch.

A sibling hook, new batch id, process start, or settings [fingerprint](../appendix-a-glossary.md#ext-hash) is never acknowledgement evidence by itself.

Only after [stdout](../appendix-a-glossary.md#ext-standard-streams) succeeds does the hook call [`MarkDelivered(intent_id, incarnation_id, model_turn_id, tool_batch_id)`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/grpc.md#surfaces). That [transaction](../appendix-a-glossary.md#ext-transaction):

1. changes `Materialized` to `Delivered`, or leaves an idempotently retried `Delivered` intent in that state,
2. sets `delivered_at` only if it was null,
3. records `delivered_intent_id` on the current runtime process incarnation, and
4. preserves the intent-embedded [delivery barrier](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#delivery-barrier).

When [transcript](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-transcript) [capture](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/06-transcript.md#capture) is installed in [v1.x](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#v1-x-polish), it projects (copies into the transcript) this durable event [idempotently](https://en.wikipedia.org/wiki/Idempotence) with `dedup_key=cascade:<intent_id>`. Transcript insertion is not part of the acceptance-slice delivery transaction and cannot make acknowledgement fail.

### Completion and acknowledgement

[`PostToolBatch`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#posttoolbatch-hooks) applies only to [`SoftBatch`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#softbatch-delivery-proof). It records only that the exact blocked batch completed. It does not acknowledge delivery.

A `PreToolUse` carrying a provably later `model_turn_id` may then change a `Delivered` intent to `Acknowledged` and clear the marker and proof [atomically](../appendix-a-glossary.md#ext-atomic).

Historical rule superseded by [the current receipt requirement](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/05-cascade.md#recovering-a-lost-delivery-mark) and [D-0013](https://github.com/skeswa/kiki/blob/main/journal/decisions/0013-prove-admission-and-delivery.md).

Suppose [stdout](../appendix-a-glossary.md#ext-standard-streams) reached the [harness](../appendix-a-glossary.md#harness) but [`MarkDelivered`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/grpc.md#surfaces) was lost. Then the exact completed batch plus that later turn may recover `Materialized → Acknowledged` in one [transaction](../appendix-a-glossary.md#ext-transaction). That transaction records recovered delivery at the completion time before acknowledging. Without both pieces of evidence, `Materialized` is redelivered.

### Restart fallback

If the [adapter](../appendix-a-glossary.md#ext-adapter) cannot prove soft batch completion and [later-turn](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#model-turn) identity, it retires the old [incarnation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#incarnation) without acknowledgement. It binds [`RestartStartup`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#restartstartup-delivery-proof) before launching the replacement.

A restarted process always receives a new kiki incarnation id and startup delivery id, even if the [harness](../appendix-a-glossary.md#harness) reuses its conversation id. A crash before the tagged-input acceptance handshake retires that attempt and retries. It never claims delivery.

### Crashes

- If a [hook](../appendix-a-glossary.md#ext-hook) crashes before `MarkDelivered`, the [intent](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#sync-intent) remains `Materialized` with its [`SoftBatch`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#softbatch-delivery-proof) proof.
- If it crashes after the [RPC](https://en.wikipedia.org/wiki/Remote_procedure_call) but before a later [model turn](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#model-turn), the intent remains `Delivered`.
- Unknown or incomplete blocked batches [fail closed](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#fail-closed) into [`RestartStartup`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#restartstartup-delivery-proof).
- A replacement [incarnation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#incarnation) can re-emit either state's saved payload byte-identically.

Duplicate delivery is acceptable. Silent loss, same-batch acknowledgement, payload drift, and unproved startup delivery are not.

## Why one row owns the protocol

A separate intent, counter set, queue, and [outbox](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#embedded-cascade-outbox) each described a different projection (view) of the same [cascade](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#cascade-reconciliation). Every crash and [coalescing](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#coalescing) path then had to update those projections in lockstep.

Embedding delivery in the [intent](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#sync-intent) removes invalid combinations by construction (the design leaves no way to store them). An intent cannot claim [materialization](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#materialization) without the result and payload constraints. Acknowledgement names the exact delivered intent.

Coalescing (merging several triggers into one intent) may add trigger operation rows and advance the [base transition](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#base-transition) only while an intent is pre-materialization. Once a [payload](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#byte-stable-payload) is prepared, later work receives a new intent. So a retry never changes the meaning of an already deliverable message.
