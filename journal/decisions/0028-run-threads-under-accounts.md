# D-0028: Run each thread under one of several harness accounts (proposed)

- Recorded: 2026-12-07
- Decided by: owner, for the goals, as the research brief of 2026-12-07 reports them; agent, 2026-12-07, for the design that meets them. **The owner has not approved the design**, and the [questions](#open-questions) below are open.
- Topic: Harness
- Supersedes: —. If approved, it narrows one rule of [D-0008](0008-keep-execution-and-remote-grants-on-the-host.md); see below.
- Superseded by: —

## Decision

The goals are the owner's. Threads can run under any of the owner's accounts and move between them with little effort, above all at a [usage limit](../../docs/reference/book/appendix-a-glossary.md#ext-usage-limit). A second Codex account, or [Pi](../../docs/reference/book/appendix-a-glossary.md#ext-pi), must need no new structure later.

The design is the agent's proposal:

1. **An account is a settings folder.** Each [harness](../../docs/reference/book/appendix-a-glossary.md#harness) has an account `default`, its own folder. Others live in folders that kiki makes. [`kk launch`](../../docs/reference/book/appendix-a-glossary.md#kk-launch) points the harness at one with `CLAUDE_CONFIG_DIR` or `CODEX_HOME`.
2. **A made folder is thin.** Only the login is its own. Settings, skills, and conversations are [symlinks](../../docs/reference/book/appendix-a-glossary.md#ext-symlink) to the owner's folder.
3. **A thread records its account.** The owner lists accounts in the configuration. [`kk new`](../../docs/reference/book/09-commands.md#kk-new) and [`kk restart`](../../docs/reference/book/09-commands.md#kk-restart) accept one, or kiki picks.
4. **A usage limit becomes a handoff.** Kiki restarts the harness under another listed account and resumes the same conversation. If none is free, Claude Code's own wait for the reset stays in charge.
5. **Kiki never reads, copies, renews, or deletes a login.** The owner signs in with the harness's own command, once for each account on each Mac.

Listing two accounts together says that both are the owner's and may see the same conversations.

## Why

Kiki already starts every harness in one place, so choosing a folder there costs one variable. The harnesses renew their own logins safely, and a copied Codex login stops working. The [investigation](../investigations/2026/2026-12-07-harness-accounts.md) has the facts and how each was learned.

Almost none of it is tested. No one has resumed a conversation under a second account.

## Alternatives and consequences

- **Swap one shared login in place.** Open sessions carry over, but a program other than the harness must handle the login.
- **A proxy in front of the accounts.** Anthropic's terms do not cover it.

Costs, if approved:

- [D-0008](0008-keep-execution-and-remote-grants-on-the-host.md) says a conversation resumes only under the same account. This allows it between accounts that one owner listed together.
- Kiki would set a variable that skips Claude Code's question about another account's session. The book says kiki answers no harness question.
- An account folder may hold the harness's login file. [User story 95](../../docs/reference/book/appendix-b-user-stories.md#privacy) wanted kiki's folders to hold nothing worth stealing.
- Folder trust and tool servers are kept for each account, not shared.

## Open questions

1. Hand off by itself, or only offer?
2. May kiki skip the other-account question?
3. Does kiki make the folders, and is `~/.claude` one of the accounts?
4. Where does usage data come from?
5. Should `plugins/` be shared?
6. Is an API key acceptable for Claude models in Pi?
7. Is this in v1, and are the home servers?
8. May a folder that kiki made hold a login file?

## Links

[Accounts](../../docs/reference/book/13-architecture/harness-adapter.md#accounts) · [Account probes](../../docs/reference/book/15-build-sequencing.md#account-probes) · [Investigation](../investigations/2026/2026-12-07-harness-accounts.md)
