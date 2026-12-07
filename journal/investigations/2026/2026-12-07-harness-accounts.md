# Can threads run under several harness accounts, and move between them?

- Date: 2026-12-07
- Type: Investigation / Outcome
- Topic: Harness accounts
- Related plan or decision: [D-0028](../../decisions/0028-run-threads-under-accounts.md), which the owner approved on 2026-12-07, and [D-0029](../../decisions/0029-run-v1-on-three-macs.md)

## Summary

Probably yes, and without kiki ever touching a login. Each [harness](../../../docs/reference/book/appendix-a-glossary.md#harness) can be pointed at a different settings folder when it starts, and each folder holds its own login. Kiki already starts every harness itself, in one place, so it can choose the folder there.

Three things were not settled when this was written. The owner settled the third on 2026-12-07; see [the answers](#the-owners-answers).

1. **Nobody has resumed a conversation under a second account.** Claude Code shows a question when that happens. One variable is said to skip it, by a third party only.
2. **Claude Code already waits at a usage limit.** It stays in the open session and continues after the reset. Moving the thread to another account must end that wait, and nobody has tried it.
3. **Kiki's own rules disagree with parts of the idea.** Three places in the book say something different today. They are listed under [Where this meets kiki's rules](#where-this-meets-kikis-rules).

Almost nothing here was measured by kiki. Each fact carries a tag that says how it was learned.

## Context

The owner has more than one Claude subscription. The accounts have the same quota, and any of them may run any work. Names such as "work" and "personal" mean nothing. The owner wants a [thread](../../../docs/reference/book/appendix-a-glossary.md#thread) to run under any of them and to change account with little effort. The main case is an account that reaches its [usage limit](../../../docs/reference/book/appendix-a-glossary.md#ext-usage-limit), which is the amount of work a subscription allows in a period.

Other facts from the owner:

- [Codex](../../../docs/reference/book/appendix-a-glossary.md#codex) has one account today. A second one later should need no new design.
- [Pi](../../../docs/reference/book/appendix-a-glossary.md#ext-pi) may become a third harness. Nothing should be built for it, and nothing should block it.
- Kiki will run on a laptop and two home servers, all Macs. Each machine keeps its own logins.

The research was done in another session, in the owner's Mac configuration repository. That session built nothing and kept no output. Its date is not recorded. Its findings reached this repository on 2026-12-07 as a written brief, and this page records them.

On 2026-12-07 this session also read the Claude Code and Codex documentation again. It started no harness and changed no login. The [evidence page](../../evidence/harness-accounts/2026-12-07/README.md) quotes what it read.

"Profile" already means something else in kiki: a named list of machines ([D-0007](../../decisions/0007-use-portable-user-defined-profiles.md)). So this page says **account**: one login to one harness's service.

## Findings

### How each fact is tagged

| Tag        | Meaning                                                                                                                                                 |
| ---------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `tested`   | The research session ran it on the owner's Macs. No output was kept                                                                                     |
| `binary`   | The research session read it in the Claude Code 2.1.337 program file                                                                                    |
| `docs`     | The research session read it in official documentation                                                                                                  |
| `docs*`    | This session read it in official documentation on 2026-12-07. The quote is on the [evidence page](../../evidence/harness-accounts/2026-12-07/README.md) |
| `source`   | The research session read it in Codex's source code, at the tag `rust-v0.174.0`                                                                         |
| `cswap`    | [claude-swap](https://github.com/realiti4/claude-swap), a third-party account switcher, claims it                                                       |
| `untested` | A guess that follows from other facts                                                                                                                   |

Versions on the laptop on 2026-12-07: Claude Code 2.1.337 and Codex 0.174.0.

### Claude Code: where a login lives

- Claude Code reads its settings folder from the [environment variable](../../../docs/reference/book/appendix-a-glossary.md#ext-environment-variable) `CLAUDE_CONFIG_DIR`. The default is `~/.claude`. Anthropic's documentation recommends [one folder for each account](https://code.claude.com/docs/en/authentication#log-in-with-multiple-accounts). `docs*`
- A separate folder holds a separate login, and the file `.claude.json` moves into it. `tested`
- Claude Code has no flag for this folder, and no built-in way to switch between accounts. `docs`
- On a Mac the login is an item in the [Keychain](../../../docs/reference/book/appendix-a-glossary.md#ext-keychain), the Mac's locked store for secrets. The item is named `Claude Code-credentials`. `binary`
- With `CLAUDE_CONFIG_DIR` set, the item's name gains `-` and eight characters. They are the start of a [hash](../../../docs/reference/book/appendix-a-glossary.md#ext-hash) (SHA-256) of the folder's path. `binary` The documentation confirms that the item is [tied to the folder](https://code.claude.com/docs/en/authentication#credential-management). `docs*` So moving a folder to a new path loses its login. `untested`
- The lookup uses the `USER` variable. Without it, Claude Code says "not logged in". `tested`
- Claude Code reads the Keychain first, then the file `.credentials.json` in the settings folder. `binary`
- When the Keychain refuses a write, Claude Code saves the login in that file. `docs*` When the Keychain works, Claude Code writes there and deletes the file. `binary`
- If the Keychain is locked and already holds the item, the write fails and nothing else is tried. `binary`
- A plain [SSH](../../../docs/reference/book/appendix-a-glossary.md#ext-ssh) session cannot reach the login Keychain. `tested` So a login made over SSH lands in the file. The first time a terminal on the Mac's own screen renews it, the login moves to the Keychain, and SSH can no longer read it. `untested`
- Several sessions in one settings folder renew the login without getting in each other's way. `docs`
- A stored login has a fixed end date, and using Claude Code does not move it. `docs*` The command `claude auth status --json` reports it as `loginExpiresAt`. `tested`
- `claude auth login` does not cancel the login it replaces. `claude auth logout` and `/logout` do. `cswap`
- A browser that is signed in to claude.ai finishes the sign-in as that account, without asking. A second account needs a private window. `cswap`

### Claude Code: what else lives in the folder

- `.claude.json` holds account details, the list of [MCP](../../../docs/reference/book/appendix-a-glossary.md#ext-mcp) tool servers, and which folders you trusted. `docs*`
- So each account folder has its own trust list. The folder that holds kiki's [workspaces](../../../docs/reference/book/appendix-a-glossary.md#workspace) would need trusting once for each account. Otherwise [`kk new`](../../../docs/reference/book/09-commands.md#kk-new) would time out, as the [adapter chapter](../../../docs/reference/book/13-architecture/harness-adapter.md#trusting-the-folder) describes. `untested`
- So tool servers that you added for all projects are not shared between account folders either. `untested`
- A settings folder can hold [symlinks](../../../docs/reference/book/appendix-a-glossary.md#ext-symlink), which are small files that point to another file or folder. Claude Code writes through a `settings.json` symlink to the real file. `cswap`
- claude-swap shares these by symlink: `settings.json`, `keybindings.json`, `CLAUDE.md`, `skills/`, `commands/`, `agents/`, `rules/`, `projects/`, and `history.jsonl`. It keeps `plugins/` apart for each account, on purpose. `cswap`
- `projects/` holds the conversations. If it is shared, every account folder can see every conversation. `untested`

### Claude Code: variables that override the folder's login

A credential in one of these variables wins over the login in the folder. `docs*`

| Variable                              | What it is                                                                                             |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `ANTHROPIC_API_KEY`                   | An [API key](../../../docs/reference/book/appendix-a-glossary.md#ext-api-key), billed for each request |
| `ANTHROPIC_AUTH_TOKEN`                | A token for a gateway                                                                                  |
| `CLAUDE_CODE_OAUTH_TOKEN`             | The one-year token from `claude setup-token`                                                           |
| `CLAUDE_CODE_USE_BEDROCK` and its kin | A switch to a cloud provider                                                                           |

- `CLAUDE_SECURESTORAGE_CONFIG_DIR` also overrides it, and Claude Code hands this variable to the shells it starts. `cswap` This session did not find the variable in the documentation.
- A shell that an agent starts probably inherits `CLAUDE_CONFIG_DIR` too. `untested`
- The one-year token only runs the model. It cannot use Remote Control or claude.ai connectors. `docs*` It does not reach background sessions. `binary`

### Claude Code: resuming under another account

- When a session's sign-in changes, or it is resumed under another account, Claude Code says "This session belongs to another account". One choice is "Copy to <account> and continue". It warns that continuing shares the conversation with the new account, including files that Claude read. `binary`
- The variable `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` exists. `binary` Setting it to `1` skips that question from version 2.1.337, and a project settings file cannot set it. `cswap`
- **Nobody tested a resume across accounts.** This session did not find the question or the variable in the documentation.

### Claude Code: what happens at a usage limit

This session found most of this part. The brief did not have it.

- When a turn ends with an error, Claude Code runs the [hook](../../../docs/reference/book/appendix-a-glossary.md#ext-hook) [`StopFailure`](https://code.claude.com/docs/en/hooks#stopfailure) in place of `Stop`. Its input has a field `error`. One of its values is `rate_limit`. Others include `authentication_failed`, `billing_error`, and `server_error`. `docs*`
- So the documentation says that kiki can tell a limit from other errors. Whether a subscription's usage limit arrives as `rate_limit`, and whether the hook runs at all in that case, is `untested`.
- `StopFailure` gives no reset time in a field of its own. `docs*`
- **Claude Code waits by itself.** When a usage limit stops a task, Claude Code [stays in the open session](https://code.claude.com/docs/en/interactive-mode#wait-for-a-usage-limit-to-reset) and continues after the reset. This is on by default since version 2.1.234. `docs*`
- The wait does not start by itself when the reset is more than 24 hours away, as a weekly limit can be. It stops after three continuations in a row. `docs*`
- If Claude Code exits, the wait does not come back when the session is resumed. `docs*`
- The setting `autoContinueAtUsageLimit` turns the wait off. A file passed with `--settings` may set it. `docs*`
- At a five-hour limit, Claude may first work a little longer to reach a stopping point. `docs*`
- The `Notification` hook reports the end of a wait, and not its start. `docs*`
- The status line script receives the numbers: `rate_limits.five_hour` and `rate_limits.seven_day`, each with `used_percentage` and `resets_at`. `docs*` They come after the first reply from the model, for subscribers. `binary`
- No hook input is documented to carry those numbers. `docs*`

### Codex

- The settings folder is `CODEX_HOME`, by default `~/.codex`. The login is the file `auth.json` in it. One folder holds one login. `source`
- The setting `cli_auth_credentials_store` can move the login to the operating system's store. `docs*` Whether two folders would then share one login is not known.
- `--profile` changes settings only. It cannot choose a login. `source`
- Each folder has its own background [daemon](../../../docs/reference/book/appendix-a-glossary.md#ext-daemon), which keeps the login in memory. After `auth.json` is replaced, the daemon must restart. `source`
- The maintainers say that Codex is not designed for different logins in one folder ([issue 9634](https://github.com/openai/codex/issues/9634)). `source`
- **A copy of `auth.json` dies.** Codex replaces its [refresh token](../../../docs/reference/book/appendix-a-glossary.md#ext-refresh-token) each time it renews the login. The other copy then holds a token that was already used. `source` OpenAI's advice is [one `auth.json` for each runner](https://developers.openai.com/codex/auth/ci-cd-auth), never shared between machines or between jobs that run at once. `docs*`
- Codex follows a symlinked `auth.json`. Its lock file sits in each folder, so two folders that share one file do not take turns when they renew. `source` Whether that loses a login is `untested`.
- `codex login` over an existing login, and `codex logout`, first cancel the stored refresh token. `source`
- `codex login --device-auth` works when the machine has no browser. `docs`
- `/etc/codex/config.toml` applies to every folder. `source`
- Sign-ins to MCP tool servers live in one Keychain item that all folders share, unless `mcp_oauth_credentials_store = "file"`. `source`
- A session record names the account that made it. The list of sessions to resume shows only the current account's. Resuming by an exact id is not blocked. `source`
- The [Codex hooks page](https://developers.openai.com/codex/hooks) lists no hook for a turn that ends with an error. `docs*` So kiki has no documented way to see a Codex usage limit.

### Pi, for later

None of this was opened again on 2026-12-07.

- `PI_CODING_AGENT_DIR` selects Pi's folder, and so does `--agent-dir` from version 1.7.0. The folder holds one credential for each model provider. Sessions can live elsewhere, through `PI_CODING_AGENT_SESSION_DIR`. `docs`
- Pi's change list says that a terminal which restores a program drops its environment variables. It names Rex. `docs`
- A Claude subscription login inside Pi is billed as extra usage, and Anthropic's terms keep that login for Anthropic's own apps. An API key is the allowed way. Signing in to ChatGPT from Pi is supported by OpenAI. `docs`

### The owner's machines

| Machine       | Claude Code                                         | Codex                    |
| ------------- | --------------------------------------------------- | ------------------------ |
| Laptop        | One account, in `~/.claude`, stored in the Keychain | Logged in, in `~/.codex` |
| Home server 1 | Not logged in                                       | Not logged in            |
| Home server 2 | Not set up                                          | Not set up               |

### Where this meets kiki's rules

These come from reading the reference book on 2026-12-07.

**What already fits:**

- **One place starts every harness.** [`kk launch`](../../../docs/reference/book/13-architecture/terminal-runtime.md#launching-an-agent-once) replaces itself with the harness for a new thread, a reopen, a restart, and a wake by restart. It already sets `KIKI_THREAD` there. It can set the folder variable in the same step.
- **Nothing restores a harness behind kiki's back.** The [dedicated Rex server](../../../docs/reference/book/13-architecture/terminal-runtime.md#the-dedicated-server) runs with `--restore=false`. So Pi's warning about lost variables should not apply. It still needs a test.
- **Override variables are already kept out.** The server starts with a fixed list of variables, and no harness variable is on it. `USER` is on it, and the Keychain lookup needs `USER`.
- **Kiki already ends an idle harness and resumes its conversation with a message.** That is the [fallback for starting a turn](../../../docs/reference/book/13-architecture/harness-adapter.md#the-fallback). Moving a thread to another account is the same steps with another folder.

**What disagrees with the book today:**

1. **Resuming under another account.** [Remote access](../../../docs/reference/book/13-architecture/remote-access.md#harness-accounts-and-conversation-history) follows [D-0008](../../decisions/0008-keep-execution-and-remote-grants-on-the-host.md). It says that a host must check that the same account is signed in before it resumes a conversation. It calls moving old text to a new account "a choice". That design is for after v1, and it had different people in mind. Here one person owns every account.
2. **Skipping a harness question.** The book says in [several places](../../../docs/reference/book/04-authority.md#permission-settings) that kiki never answers a harness prompt. Setting `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG` answers one in advance.
3. **Holding a login.** [User story 95](../../../docs/reference/book/appendix-b-user-stories.md#privacy) wants "no login and no stored credentials, so that kiki holds nothing worth stealing". A Codex account folder holds `auth.json`. A Claude Code folder holds `.credentials.json` when the Keychain cannot be reached. If kiki makes those folders, a login sits in a folder that kiki made, even though kiki never opens it.

**What is outside v1 today:**

- [D-0020](../../decisions/0020-build-v1-for-one-developer.md) builds v1 for one Mac with its owner at it. The home servers are "hosts with nobody logged in", which the [roadmap](../../../docs/reference/book/16-roadmap.md#next) puts after v1. The Keychain question for those servers belongs there.
- The owner put spending limits [out of scope](../../../docs/reference/book/01-orientation.md#out-of-scope) for now. A usage limit is not money, but choosing an account by how much it has used is close to it.

## Conclusion and follow-up

### What is recommended

This was the agent's recommendation. The owner approved it on 2026-12-07, with [the answers below](#the-owners-answers). [D-0028](../../decisions/0028-run-threads-under-accounts.md) records the decision.

1. **One settings folder for each account and harness, chosen when the harness starts.** `kk launch` sets `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. Pi would use `PI_CODING_AGENT_DIR`. No wrapper program, and no swapping of one shared login.
2. **Each account folder is thin.** Only the login and `.claude.json` are real. The rest are symlinks to the owner's ordinary folder, so skills, settings, and conversations are shared.
3. **A thread records its account.** `kk new` and `kk restart` accept one. Without one, kiki picks from the accounts the owner listed.
4. **A usage limit becomes a handoff.** Kiki ends the waiting harness, starts it under another account, and resumes the same conversation.
5. **Kiki never reads, copies, renews, or deletes a login.** The owner logs in to each account on each machine with the harness's own command. Kiki only points the harness at a folder.

Two additions came from reading the documentation and the book:

- **Leave Claude Code's own wait on.** If no other account is free, the thread still continues by itself after the reset. Kiki has to do nothing for that.
- **Check the folder at session start.** The session-start hook can compare its own `CLAUDE_CONFIG_DIR` with the thread's account. That catches a lost variable on every start, whatever caused it.

### Considered and not recommended

| Idea                                                                    | Why not                                                                                                                                                                                                                                  |
| ----------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Swap the one live login in place, as `cswap switch` and `cswap auto` do | It moves every session at once. A third-party program must handle refresh tokens under Claude Code's private lock rules, ask an undocumented usage service, and use the Keychain. Its one gain: open sessions carry over with no restart |
| Put the accounts behind a local proxy                                   | Subscription tokens would pass through another program. Anthropic's terms do not cover that                                                                                                                                              |
| One-year tokens for interactive sessions                                | They lose Remote Control, connectors, and background sessions. They suit runs with nobody there                                                                                                                                          |
| Copy `~/.codex/auth.json` into a folder for each thread                 | The copies cancel each other at the first renewal                                                                                                                                                                                        |
| Let kiki own the status line to read usage numbers                      | Kiki would replace the owner's status line, or have to wrap it. It breaks the rule that [your own settings stay as they are](../../../docs/reference/book/13-architecture/harness-adapter.md#what-an-adapter-does)                       |

### Probes to run

None has been run. [Build sequencing](../../../docs/reference/book/15-build-sequencing.md#account-probes) holds them with pass marks. Probes 1 to 8 are A1 to A8 there, and probe 10 is A9.

1. Resume a conversation under a second account folder that shares `projects/`, with and without the variable that skips the question.
2. Start in a new workspace under a fresh account folder. Is the trust question asked once for each account?
3. Do hooks from `--settings` still run when `CLAUDE_CONFIG_DIR` is set, and does a hook see that variable?
4. At a real usage limit: does `StopFailure` run, with which `error`, and does the wait start?
5. End a harness that waits at a limit, and resume it under another account. Does the task continue?
6. After a week of use, is every symlink in an account folder still a symlink?
7. Does every way of starting a harness keep the folder variable: new, reopen, restart, and wake by restart?
8. Can a Rex terminal reach the Keychain on a Mac with nobody at the screen?
9. Share `plugins/` between two account folders by a symlink. Do plugins load under both? The owner chose to keep plugins separate, so the book does not carry this probe.
10. Two Codex folders that share one `auth.json` by symlink, across a renewal. Needed only if the design ever shares a Codex login.

### Questions for the owner

1. Should a usage limit move a thread to another account by itself, or only offer to?
2. May kiki set `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG`? The question it skips asks for consent to share a conversation with another account.
3. Does kiki make the account folders, or take paths from the configuration? Is the plain `~/.claude` one of the accounts?
4. Where should kiki learn how much an account has used: `StopFailure` alone, the status line, or something else? Quota belongs to an account on every machine, but what kiki records stays on one machine.
5. Should `plugins/` be shared between accounts?
6. Is an API key acceptable for Claude models in Pi?
7. Is this part of v1? Are the home servers?
8. May kiki's folder hold a harness's login file, which changes user story 95?

### The owner's answers

The owner answered on 2026-12-07, in the same session, and approved the recommendation.

1. Hand off by itself. Only offering stays a setting.
2. Yes. Kiki may set the variable when more than one account is listed.
3. Kiki makes the folders, and `~/.claude` is the account `default`.
4. `StopFailure` alone for now. The status line is the next thing to weigh.
5. No. Plugins stay separate for each account.
6. Leave Pi out for now. The Pi facts above stay as a record, and the book plans nothing for it.
7. Yes. The first version must run on the laptop and on two home Macs. [D-0029](../../decisions/0029-run-v1-on-three-macs.md) records that.
8. Yes.

The owner also confirmed that kiki is written in Rust, as [D-0025](../../decisions/0025-replace-the-daemon-with-a-watcher.md) says.

## Evidence and reproduction

- [Quotes from the documentation](../../evidence/harness-accounts/2026-12-07/README.md), read on 2026-12-07.
- The research session kept no output. Its `tested` and `binary` facts can be repeated only by running them again. The probes above cover the ones that kiki would rely on.
- No tool was written. Nothing was run that could change a login.
