# D-0028: Run each thread under one of several harness accounts

- Recorded: 2026-12-07
- Decided by: owner, 2026-12-07, who approved the agent's proposal and answered its eight questions. The goals came from the owner's research brief of the same day.
- Topic: Harness
- Supersedes: one rule of [D-0008](0008-keep-execution-and-remote-grants-on-the-host.md), which let a conversation resume only under the account that started it
- Superseded by: —

## Decision

Threads can run under any of the owner's accounts and move between them with little effort, above all at a [usage limit](../../docs/reference/book/appendix-a-glossary.md#ext-usage-limit). A second Codex account must need no new structure later.

1. **An account is a settings folder.** Each [harness](../../docs/reference/book/appendix-a-glossary.md#harness) has an account `default`, its own folder, such as `~/.claude`. Kiki makes the others inside its state folder. [`kk launch`](../../docs/reference/book/appendix-a-glossary.md#kk-launch) points the harness at one with `CLAUDE_CONFIG_DIR` or `CODEX_HOME`.
2. **A made folder is thin.** Only the login is its own. Settings, skills, and conversations are [symlinks](../../docs/reference/book/appendix-a-glossary.md#ext-symlink) to the owner's folder. Plugins stay separate for each account.
3. **A thread records its account.** The owner lists accounts in the configuration. [`kk new`](../../docs/reference/book/09-commands.md#kk-new) and [`kk restart`](../../docs/reference/book/09-commands.md#kk-restart) accept one, or kiki picks.
4. **A usage limit becomes a handoff.** Kiki restarts the harness under another listed account and resumes the same conversation. It does so by itself, unless `[accounts] handoff = "offer"`. If no account is free, Claude Code's own wait for the reset stays in charge.
5. **Kiki never reads, copies, renews, or deletes a login.** The owner signs in with the harness's own command, once for each account on each Mac.

Listing two accounts together says that both are the owner's and may see the same conversations.

## Why

Kiki already starts every harness in one place, so choosing a folder there costs one variable. The harnesses renew their own logins safely, and a copied Codex login stops working. The [investigation](../investigations/2026/2026-12-07-harness-accounts.md) has the facts and how each was learned.

Almost none of it is tested. No one has resumed a conversation under a second account. The [account probes](../../docs/reference/book/15-build-sequencing.md#account-probes) come before the code.

## Alternatives and consequences

- **Swap one shared login in place.** Open sessions carry over, but a program other than the harness must handle the login.
- **A proxy in front of the accounts.** Anthropic's terms do not cover it.

Costs that the owner accepted:

- A conversation may resume under another account, which [D-0008](0008-keep-execution-and-remote-grants-on-the-host.md) did not allow. It holds only between accounts that the owner listed together.
- Kiki sets a variable that skips Claude Code's question about another account's session. It is the one harness question that kiki settles in advance, and only when more than one account is listed.
- An account folder may hold the harness's login file. [User story 95](../../docs/reference/book/appendix-b-user-stories.md#privacy) now says that kiki's own records hold no secret.
- Folder trust, tool servers, and plugins are kept for each account, not shared.

## The owner's answers

1. **Hand off, or only offer?** Hand off. `offer` is a setting.
2. **Skip the other-account question?** Yes, when more than one account is listed.
3. **Who makes the folders?** Kiki does, and `~/.claude` is the account `default`.
4. **Where does usage data come from?** From the [`StopFailure`](../../docs/reference/book/13-architecture/harness-adapter.md#at-a-usage-limit) hook only, for now. Reading the status line is the next thing to weigh.
5. **Share `plugins/`?** No. Keep them separate.
6. **Pi?** Leave Pi out for now. Nothing in the book plans for it.
7. **Is this in v1?** Yes, and v1 must also run on the two home Macs. That changes the scope of v1, so it gets its own record.
8. **May a folder that kiki made hold a login file?** Yes.

## Links

[Accounts](../../docs/reference/book/13-architecture/harness-adapter.md#accounts) · [Account probes](../../docs/reference/book/15-build-sequencing.md#account-probes) · [Investigation](../investigations/2026/2026-12-07-harness-accounts.md)
