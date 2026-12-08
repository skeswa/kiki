# D-0035: Have the owner trust kiki's Codex hooks once for each account

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a review session with Claude on [issue #7](https://github.com/skeswa/kiki/issues/7). It reverses the v1 build's provisional default, which gave every Codex account a generated `CODEX_HOME`, `default` included.
- Topic: Harness
- Supersedes: —
- Superseded by: —

## Decision

[Codex](../../docs/reference/book/appendix-a-glossary.md#codex) runs a [hook](../../docs/reference/book/appendix-a-glossary.md#ext-hook) only after a person has trusted that exact definition. Kiki takes option 1 of [Hook trust](../../docs/reference/book/13-architecture/harness-adapter.md#hook-trust): it gives its hooks in launch-only configuration, and the owner trusts them once through Codex's `/hooks`.

1. **One definition everywhere.** Kiki's Codex hook definitions are the same bytes in every thread: `kk hook <event>`, which finds its thread from the [environment](../../docs/reference/book/appendix-a-glossary.md#ext-environment-variable). No per-thread path goes in the command.
2. **`~/.codex` stays the account `default`.** For `default`, kiki does not set `CODEX_HOME`. Only extra accounts in the configuration get a generated [account folder](../../docs/reference/book/appendix-a-glossary.md#account-folder), which they need for their own login anyway. Each one needs the trust too.
3. **`kk account trust <name> [--harness codex]`** opens Codex in a [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) terminal with kiki's hooks loaded. It asks the owner to run `/hooks` and trust them. It finishes when kiki receives a `SessionStart` from that hook. It needs only a terminal, so it works over [SSH](../../docs/reference/book/appendix-a-glossary.md#ext-ssh).
4. **Kiki records the trust:** a [hash](../../docs/reference/book/appendix-a-glossary.md#ext-hash) of the hook definition, and the account it was trusted under. This is a new table, added by schema migration 3.
5. **No trust, no launch.** `kk new` and `kk launch` refuse a Codex thread whose account has no trust for the current hash, with exit code 4 and `try: kk account trust <name> --harness codex`.
6. **Every launch checks.** If no `SessionStart` arrives within 10 seconds of starting Codex, the thread shows `blocked`, with the same advice. This catches trust that was revoked or lost.
7. **An upgrade may ask again.** A kiki version that changes the hook definition changes the hash, so the owner trusts once more. The definition should stay stable.
8. `kk account ls` shows, for each Codex account, whether the hooks are trusted.

Kiki never uses `--dangerously-bypass-hook-trust`.

## Why

The owner reviews each hook once, as Codex intends, and `~/.codex` keeps working as the owner's own Codex. A generated folder for `default` would have moved the owner's login, settings, and history away from where Codex keeps them. Trust belongs to a Codex account, not to a repo, so the command lives under `kk account`.

**Not yet proven.** [Probe #11](https://github.com/skeswa/kiki/issues/11) must confirm that trust given once lasts across launches and workspaces while the definition stays the same. If it fails, the fallback is option 2, a generated `CODEX_HOME` for each account, and the owner decides again.

## Alternatives and consequences

- **Option 2 now:** a generated `CODEX_HOME` for every account. Rejected while option 1 may work: `~/.codex` could no longer be `default`.
- **The bypass flag.** Rejected: it would also trust hooks that nobody reviewed.
- **Trust inside `kk init`.** Rejected: trust belongs to the Codex account, not the repo.
- **Warn without refusing.** Rejected: a Codex thread without hooks gets no updates or notes, and nothing says so.

Cost: one more step per Codex account and Mac, and again after an upgrade that changes the hooks.

## Links

[Hook trust](../../docs/reference/book/13-architecture/harness-adapter.md#hook-trust) · [`kk account`](../../docs/reference/book/09-commands.md#kk-account) · [State schema](../../docs/reference/book/13-architecture/schema.md#hook-trust-table) · [Issue #7](https://github.com/skeswa/kiki/issues/7) · [Probe #11](https://github.com/skeswa/kiki/issues/11)
