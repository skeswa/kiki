# Authority

Authority means who may do what. In v1, the person is one developer on their own Macs, and the risk is an [agent](appendix-a-glossary.md#ext-agent) that makes a mistake. This chapter says how kiki tells the two apart and what an agent may do alone. [D-0024](https://github.com/skeswa/kiki/blob/main/journal/decisions/0024-run-threads-autonomously.md) records the choice.

Nothing here is built yet.

## What authority protects

Authority protects three things:

- **Work outside the [agent](appendix-a-glossary.md#ext-agent)'s own tree.** An agent that splits a task should manage the [threads](appendix-a-glossary.md#thread) it started. It should not close yours.
- **Steps that are hard to undo**, such as emptying the [trash](appendix-a-glossary.md#trash) or unregistering a repo.
- **Your choices.** An agent must not give itself wider rights, raise the [agent cap](appendix-a-glossary.md#agent-cap), or approve its own work.

It does not replace the [safety checks](02-invariants.md#no-edit-is-lost). Those apply to everybody, and no setting or flag turns them off.

## Who is calling

Kiki sorts every call into one of two callers:

- **Owner:** a [shell](appendix-a-glossary.md#ext-shell) outside any [agent](appendix-a-glossary.md#ext-agent).
- **Agent:** a program running inside a [thread](appendix-a-glossary.md#thread)'s [harness](appendix-a-glossary.md#harness).

A caller is an agent if either of these is true:

1. One of its ancestor [processes](appendix-a-glossary.md#ext-process) (its parent, the parent's parent, and so on) is a harness that kiki recorded. Kiki matches the process id and the start time, so a reused id does not fool it.
2. The [environment variable](appendix-a-glossary.md#ext-environment-variable) `KIKI_THREAD` is set. [`kk launch`](appendix-a-glossary.md#kk-launch) sets it for the harness only.

One is enough. An agent that clears `KIKI_THREAD` is still an agent, because of its ancestors.

Another shell that you open in a thread's [terminal group](appendix-a-glossary.md#terminal-group) has neither sign, so there you are the [owner](appendix-a-glossary.md#owner).

## Modes

Each [thread](appendix-a-glossary.md#thread) has one of two modes.

| Mode                   | What its [agent](appendix-a-glossary.md#ext-agent) may do                   |
| ---------------------- | --------------------------------------------------------------------------- |
| `autonomous` (default) | Act on its own thread, and manage the threads it started, with nobody asked |
| `guarded`              | Act on its own thread only                                                  |

A child that an agent starts gets its parent's mode and [permission setting](appendix-a-glossary.md#permission-setting). **A child can never be wider than its parent.** [`kk new`](09-commands.md#kk-new) and [`kk set`](09-commands.md#kk-set) refuse a wider value. If you narrow a thread, kiki narrows its [descendants](appendix-a-glossary.md#descendant) too.

`kk set <thread> --mode` takes effect at the next command. A new permission setting takes effect when the [harness](appendix-a-glossary.md#harness) next starts, for example after [`kk restart`](09-commands.md#kk-restart).

## What an agent may do

| Command                                                                                                                                                            | [Guarded](appendix-a-glossary.md#guarded) | [Autonomous](appendix-a-glossary.md#autonomous)                 |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------- | --------------------------------------------------------------- |
| Reading: [`kk ls`](09-commands.md#kk-ls), [`kk status`](09-commands.md#kk-status), [`kk events`](09-commands.md#kk-events)                                         | Yes                                       | Yes                                                             |
| Waiting: [`kk wait`](09-commands.md#kk-wait)                                                                                                                       | Yes                                       | Yes                                                             |
| [`kk done`](09-commands.md#kk-done) and [`kk sync`](09-commands.md#kk-sync), on its own [thread](appendix-a-glossary.md#thread)                                    | Yes                                       | Yes                                                             |
| [`kk new`](09-commands.md#kk-new), below its own thread                                                                                                            | No                                        | Yes                                                             |
| [`kk prompt`](09-commands.md#kk-prompt), [`kk close`](09-commands.md#kk-close), [`kk reopen`](09-commands.md#kk-reopen), [`kk restart`](09-commands.md#kk-restart) | No                                        | For threads in its reach                                        |
| [`kk repair`](09-commands.md#kk-repair)                                                                                                                            | No                                        | For threads in its reach, and only choices that discard nothing |

An agent's **reach** is the threads that it, or an agent below it, created. A thread that you started on top of a [helper](appendix-a-glossary.md#helper) is not in anyone's reach but yours. The agent cannot close that helper while your thread sits on it.

`kk close` by an [agent](appendix-a-glossary.md#ext-agent) returns once the thread is `proposed`. The [gates and the fold](05-cascade.md#folds-and-updates) come later. So `kk wait` refuses `arrived`, `folded`, and `closed`, with [code 4](09-commands.md#exit-codes), when the fold needs that agent's own [safe moment](appendix-a-glossary.md#safe-moment). Otherwise it would wait for itself. It may wait for `ready`, which means that the gates passed, and then run `kk sync` to fold.

Some limits hold in both modes:

- An agent never closes its own thread. It ends by stopping, and its parent or you close it. So a half-finished agent cannot put its own folder in the [trash](appendix-a-glossary.md#trash).
- An agent never acts on a sibling (another thread with the same parent), on its parent, or in another repo.
- Reading still [catches up](13-architecture/op-log-watcher.md#what-catch-up-does) first, whoever calls. That may finish interrupted work, but it changes files only at a safe moment.

Anything not in the table is for the [owner](appendix-a-glossary.md#owner). A refused call ends with code 3 and names the rule. In a [Codex](appendix-a-glossary.md#codex) [sandbox](appendix-a-glossary.md#ext-sandbox), the harness may stop [any `kk` command](13-architecture/harness-adapter.md#finishing-work-in-the-sandbox) before kiki sees it.

Example: the agent in `auth` starts `auth-tests`, and the agent there starts `auth-fixtures`. The agent in `auth` may close both. The agent in `auth-tests` may close `auth-fixtures`, but not `auth`, and not your thread `billing`.

## What only the owner may do

- Set up and remove: [`kk init`](09-commands.md#kk-init), [`kk repo unregister`](09-commands.md#kk-repo).
- Change rights: [`kk set`](09-commands.md#kk-set) with a mode or [permission setting](appendix-a-glossary.md#permission-setting), and [`kk config`](09-commands.md#kk-config).
- Go past the [agent cap](appendix-a-glossary.md#agent-cap) with `--over-limit`.
- Judge work: [`kk approve`](09-commands.md#kk-approve), [`kk close --landed`](09-commands.md#kk-close).
- Delete for good: [`kk trash empty`](09-commands.md#kk-trash).
- Stop the [watcher](appendix-a-glossary.md#watcher): [`kk watch --stop`](09-commands.md#kk-watch).
- List [accounts](appendix-a-glossary.md#account) and sign in to one: [`kk account`](09-commands.md#kk-account).
- Turn on [pull requests](07-publishing.md#pull-requests), or ask for one with `--pr`.
- Make a repair choice that discards something, or end one of [two harnesses](03-threads.md#repair) found for one [thread](appendix-a-glossary.md#thread).

The [owner](appendix-a-glossary.md#owner) may also do everything that an [agent](appendix-a-glossary.md#ext-agent) may do, to any thread. Work from your own [shell](appendix-a-glossary.md#ext-shell) needs no approval. Only the commands under [Confirming destructive commands](#confirming-destructive-commands) ask.

## Permission settings

The mode says what an [agent](appendix-a-glossary.md#ext-agent) may ask _kiki_ to do. The [permission setting](appendix-a-glossary.md#permission-setting) says how the [harness](appendix-a-glossary.md#harness) treats the agent's other actions, such as editing a file or running a command. Kiki only picks the setting at launch. It never answers a harness [prompt](appendix-a-glossary.md#ext-prompt). There is one exception ([D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md)). When you listed more than one account, kiki sets a variable at launch that skips Claude Code's [question about another account](13-architecture/harness-adapter.md#launching-under-an-account).

| Setting                                                                  | [Claude Code](appendix-a-glossary.md#claude-code) starts in                                                         | [Codex](appendix-a-glossary.md#codex) starts in | Who can pick it                                                   |
| ------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------- | ----------------------------------------------------------------- |
| `ask` (default for [guarded](appendix-a-glossary.md#guarded))            | `default`, also called Manual                                                                                       | Its ordinary mode, which asks                   | Anyone who may create the [thread](appendix-a-glossary.md#thread) |
| `reviewed` (default for [autonomous](appendix-a-glossary.md#autonomous)) | [`auto`](https://code.claude.com/docs/en/permission-modes#eliminate-prompts-with-auto-mode)                         | `--approve-for-me`                              | The same, never wider than the parent                             |
| `unchecked`                                                              | [`bypassPermissions`](https://code.claude.com/docs/en/permission-modes#skip-all-checks-with-bypasspermissions-mode) | `danger-full-access`                            | Only the [owner](appendix-a-glossary.md#owner), by name           |

In `reviewed`, a second [model](appendix-a-glossary.md#ext-model) or an automatic reviewer checks risky actions, and nobody is asked. The harness can still fall back to asking you. The documentation says that Claude Code does so after it [blocks an action 3 times in a row, or 20 times in all](https://code.claude.com/docs/en/permission-modes#when-auto-mode-falls-back). It also starts in Manual when `auto` is not available. The thread then shows as [blocked](13-architecture/harness-adapter.md#blocked-agents) while it waits for you (documented, not yet tested; see [Observations](15-build-sequencing.md#observations)).

In `unchecked`, nothing stops a mistake or a hostile web page. You must write `--permissions unchecked` for that one thread, and it cannot be a default. Anthropic's documentation advises this mode only inside an isolated machine.

[Harness adapter](13-architecture/harness-adapter.md#permission-settings) shows how the setting reaches each harness.

## The agent cap

[`[limits] live_agents`](11-configuration.md#defaults-and-limits) is 5 for each repo. It stops a tree of [agents](appendix-a-glossary.md#ext-agent) from growing without limit.

Every running harness counts, except in threads that are `proposed` or `arrived`. So work that waits for review does not use a slot. There is one exception to the limit: a thread that a failed check sends back may put the repo over it. Kiki then starts no new agent until the repo is under it again.

At the cap, [`kk new`](09-commands.md#kk-new), [`kk reopen`](09-commands.md#kk-reopen), and [`kk restart`](09-commands.md#kk-restart) refuse with [code 4](09-commands.md#exit-codes). The [owner](appendix-a-glossary.md#owner) may pass `--over-limit` for one command. An agent has to wait, or close a thread it started.

## Confirming destructive commands

These [owner](appendix-a-glossary.md#owner) commands show a plan before they act:

- [`kk close`](09-commands.md#kk-close) when there is work that has not arrived and no flag says what to do with it;
- `kk close --with-children`;
- [`kk repo unregister`](09-commands.md#kk-repo); and
- [`kk trash empty`](09-commands.md#kk-trash).

Each works like this:

1. Kiki prints what will end, move, or be deleted.
2. It asks at the terminal.
3. After your answer, it builds the plan again, right before acting. If the plan changed, kiki does nothing, shows the new plan, and exits with [code 4](09-commands.md#exit-codes).

Step 3 matters because [agents](appendix-a-glossary.md#ext-agent) keep working while you read. Suppose the plan says that one [thread](appendix-a-glossary.md#thread) will close, and its agent starts a child meanwhile. Your answer was about the old plan, so it does not count.

With no terminal, kiki never asks. It refuses with code 3 and names the flag that states the choice, if there is one. There is no `--yes`. When an agent closes a thread it started, no plan is shown, because the [rules for closing](03-threads.md#closing-a-thread) leave it no choice that discards work.

## The record of what happened

Every action is written to one [event list](appendix-a-glossary.md#event-list) in kiki's [database](appendix-a-glossary.md#ext-sqlite). Each entry has a number, a time, the repo and [thread](appendix-a-glossary.md#thread), the kind, and the **actor**: the [owner](appendix-a-glossary.md#owner), the thread whose [agent](appendix-a-glossary.md#ext-agent) made the call, or `kiki`. Work that kiki does by itself, such as a [base update](appendix-a-glossary.md#base-update), has the actor `kiki` and names the thread it was for.

[`kk events`](09-commands.md#kk-events) shows the list. [Events](12-observability.md#events) describes it. A program running as you could change the database, so the list is a record for finding mistakes. It is not proof against an attacker.

## Limits

Be clear about what this does not do.

- **Ancestry can be escaped.** A program that detaches itself, or opens a new terminal, can look like the [owner](appendix-a-glossary.md#owner). These rules stop accidents. They do not stop an [agent](appendix-a-glossary.md#ext-agent) that sets out to escape.
- **No defense against a malicious program.** Anything running as you can read and change kiki's [database](appendix-a-glossary.md#ext-sqlite), the repo, and your settings file. Kiki uses no passwords or secret keys of its own. A harness's login file may sit in an [account folder](13-architecture/harness-adapter.md#the-account-folder) that kiki made, and such a program can read it there as it can in `~/.codex`.
- **Your settings file is only as safe as the [harness](appendix-a-glossary.md#harness) makes it.** An agent that can write to `~/.config/kiki/config.toml` can change your rules. The harness's [sandbox](appendix-a-glossary.md#ext-sandbox) or [permission setting](appendix-a-glossary.md#permission-setting) has to prevent that. An `unchecked` agent can edit that file and anything else you can edit. That is part of what `unchecked` means.
- **Checks run as you.** [Check commands](07-publishing.md#checks) run outside any agent sandbox, with your permissions, and they run code that agents wrote. This is why [no repo file](11-configuration.md#why-there-is-no-repo-file) can set them.
- **You can change the harness's mode yourself.** Pressing Shift+Tab in [Claude Code](appendix-a-glossary.md#claude-code) [switches modes](https://code.claude.com/docs/en/permission-modes#switch-permission-modes). Kiki shows the mode that a [hook](appendix-a-glossary.md#ext-hook) reports, if it reports one, and does not change it back.
- **A [workspace](appendix-a-glossary.md#workspace) is not a sandbox.** Agents run as you and [can reach other folders](03-threads.md#workspaces-are-not-a-sandbox).
