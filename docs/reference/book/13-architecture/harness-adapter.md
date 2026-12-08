# Harness adapter

Kiki hosts two [harnesses](../appendix-a-glossary.md#harness) in v1: [Claude Code](../appendix-a-glossary.md#claude-code) and [Codex](../appendix-a-glossary.md#codex). They do the same job with different [hooks](../appendix-a-glossary.md#ext-hook), flags, and rules. An [adapter](../appendix-a-glossary.md#adapter-kiki) hides the differences, the way a travel plug lets one charger fit two kinds of wall outlet. The rest of kiki asks for "launch", "resume", or "wake", and the adapter knows how.

Nothing here is built, and no harness behavior on this page has been tested by kiki. It comes from reading the [Claude Code hooks reference](https://code.claude.com/docs/en/hooks), [Claude Code permission modes](https://code.claude.com/docs/en/permission-modes), and the [Codex hooks page](https://developers.openai.com/codex/hooks). [What is not proven yet](#what-is-not-proven-yet) lists the open claims. [D-0022](https://github.com/skeswa/kiki/blob/main/journal/decisions/0022-deliver-repeatable-notes.md), [D-0024](https://github.com/skeswa/kiki/blob/main/journal/decisions/0024-run-threads-autonomously.md), and [D-0027](https://github.com/skeswa/kiki/blob/main/journal/decisions/0027-start-turns-through-the-harness.md) record the choices.

## What an adapter does

The adapter is a Rust trait named `Harness`. Tests use a [scripted harness](../appendix-a-glossary.md#scripted-harness) in its place.

| Method                                | What it does                                                                                                                                  |
| ------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- |
| `launch(spec)`                        | Builds the command that starts a new conversation                                                                                             |
| `resume(session, message)`            | Builds the command that continues a conversation, with a message as its [prompt](../appendix-a-glossary.md#ext-prompt)                        |
| `parse_hook(event, json)`             | Turns a [hook](../appendix-a-glossary.md#ext-hook)'s [JSON](../appendix-a-glossary.md#ext-json) into kiki's own event, such as "a turn ended" |
| `wake(session, message)`              | Starts a turn in an idle [agent](../appendix-a-glossary.md#ext-agent)                                                                         |
| `settings(thread, mode, permissions)` | Writes the settings for this launch only                                                                                                      |
| `account(name)`                       | Names the folder variable for an [account](#accounts), and the harness's own commands to sign in and to report a login                        |

Three rules hold for both adapters:

- **An adapter starts no [process](../appendix-a-glossary.md#ext-process) by itself.** The [launcher](terminal-runtime.md#launching-an-agent-once), [`kk launch`](../appendix-a-glossary.md#kk-launch), runs the command it builds.
- **Two ids stay apart.** Kiki's [thread](../appendix-a-glossary.md#thread) id never changes. The [harness](../appendix-a-glossary.md#harness)'s [session](../appendix-a-glossary.md#ext-session) id may, for example after `/clear`. Kiki records it from hooks in the [session row](../appendix-a-glossary.md#session-row).
- **Your own settings stay as they are.** Generated settings live under `~/.local/share/kiki/`, one folder for each thread. [Account folders](#accounts) live there too, one for each account. Kiki never writes `.claude/` or `.codex/` in a [workspace](../appendix-a-glossary.md#workspace), `~/.claude`, or `~/.codex`.

Your own hooks keep running beside kiki's. Kiki does not need to be alone on any event.

## Claude Code

Kiki passes a generated file with `--settings <file>`. [Claude Code](../appendix-a-glossary.md#claude-code) [merges hooks](https://code.claude.com/docs/en/hooks#hook-locations) from all its settings files, so your [hooks](../appendix-a-glossary.md#ext-hook) and kiki's both run (documented, not yet tested; see [Observations](../15-build-sequencing.md#observations)).

| Event                                                                                                                                           | What kiki does                                                                                                                                                                                                           |
| ----------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [`SessionStart`](https://code.claude.com/docs/en/hooks#sessionstart)                                                                            | Records the [session](../appendix-a-glossary.md#ext-session) id. Adds the [session-start text](#session-start) and any waiting note. Clears the subagent count                                                           |
| [`UserPromptSubmit`](https://code.claude.com/docs/en/hooks#userpromptsubmit)                                                                    | Marks the [agent](../appendix-a-glossary.md#ext-agent) `working`. Waits for an [update that is moving files](../05-cascade.md#when-a-prompt-arrives-during-an-update), with a timeout of 120 seconds. Adds waiting notes |
| [`PostToolBatch`](https://code.claude.com/docs/en/hooks#posttoolbatch)                                                                          | In the main agent, may be a [safe moment](../05-cascade.md#safe-moments). Adds notes                                                                                                                                     |
| [`Stop`](https://code.claude.com/docs/en/hooks#stop)                                                                                            | Safe moment if no background task is listed. Stores the last message. May ask the agent to [finish its work](../03-threads.md#finishing-work), or give a [lost note](../05-cascade.md#notes). Marks the agent `finished` |
| [`StopFailure`](https://code.claude.com/docs/en/hooks#stopfailure)                                                                              | Only watches: an error ended the turn, so the agent is `blocked`. Kiki stores the kind of error. A usage limit may start a [handoff](#at-a-usage-limit)                                                                  |
| [`Notification`](https://code.claude.com/docs/en/hooks#notification)                                                                            | Only watches: `permission_prompt` means the agent is `blocked`                                                                                                                                                           |
| [`SubagentStart`](https://code.claude.com/docs/en/hooks#subagentstart) and [`SubagentStop`](https://code.claude.com/docs/en/hooks#subagentstop) | [Count the subagents](../05-cascade.md#background-tasks-and-subagents) that are running                                                                                                                                  |
| [`SessionEnd`](https://code.claude.com/docs/en/hooks#sessionend)                                                                                | Records that the session ended. Clears the subagent count                                                                                                                                                                |

Facts from that documentation that shape the design:

- `PostToolBatch` runs once, after every call in a batch has finished and before the next request to the [model](../appendix-a-glossary.md#ext-model). Text in its `additionalContext` reaches the model with that request.
- `PostToolBatch` lists the calls of the batch with their input, such as `run_in_background`. A command that you send to the background by hand is in no list.
- Matching hooks for one event run in parallel. Another program's `Stop` hook can continue a turn without kiki knowing.
- [Subagents](../appendix-a-glossary.md#ext-subagent) ran in the background without being asked to, so the main agent's `PostToolBatch` came while they worked. Kiki counts them with `SubagentStart` and `SubagentStop`, and counts one as gone after 30 quiet minutes at `Stop` ([D-0034](https://github.com/skeswa/kiki/blob/main/journal/decisions/0034-count-subagents-and-assume-quiet-ones-ended.md)). A subagent's report arrives as `UserPromptSubmit`, so that event is not always you ([measured](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md) on 2.1.332).
- `Stop` input carries `background_tasks`, `last_assistant_message`, and `stop_hook_active`. Text in its `additionalContext` continues the turn. Claude Code ends the turn anyway after 8 continuations in a row with no [tool call](../appendix-a-glossary.md#ext-tool-call) between them. Kiki's limit is far lower. It asks once for each [prompt](../appendix-a-glossary.md#ext-prompt) ([`[done] ask_attempts = 1`](../11-configuration.md#finishing-and-updating)), plus once for each base [revision](../appendix-a-glossary.md#ext-revision) that leaves [conflicts](../appendix-a-glossary.md#ext-conflict). It gives a [lost note](../05-cascade.md#notes) once: when `stop_hook_active` shows a turn that kiki already continued for it, kiki gives up on that note. After asking, it waits `ask_timeout = "10m"` before it shows [unfinished](../appendix-a-glossary.md#unfinished). A [helper](../appendix-a-glossary.md#helper) is always asked.
- `Stop` does not run after you interrupt a turn.
- Tool events in a [subagent](../appendix-a-glossary.md#ext-subagent) carry `agent_id`.
- Each piece of added text is limited to 10,000 characters. Kiki's [notes](../05-cascade.md#notes) stay shorter.
- `UserPromptSubmit` also runs when a background subagent reports, when a scheduled task fires, and when another session sends a message. Kiki treats all of these as the start of a turn.

### Trusting the folder

In an interactive [session](../appendix-a-glossary.md#ext-session), [Claude Code](../appendix-a-glossary.md#claude-code) [holds back every hook](https://code.claude.com/docs/en/hooks#workspace-trust) until you accept its trust question for the folder, or for a folder above it. A new [thread](../appendix-a-glossary.md#thread) is always a new folder. So trust the folder that [holds the workspaces](../11-configuration.md#paths) once, before you use kiki there.

Without it, the [agent](../appendix-a-glossary.md#ext-agent) waits at that question and no [hook](../appendix-a-glossary.md#ext-hook) runs. [`kk new`](../09-commands.md#kk-new) then times out, and its message gives this as a likely cause. Kiki never answers the question for you.

Each [account](#the-account-folder) keeps its own list of trusted folders. So trust that folder once under each account (not yet tested).

Hooks also stay silent if `disableAllHooks`, or a rule set by your organization, turns them off. Kiki does not override that.

## Codex

[Codex](../appendix-a-glossary.md#codex) reads [hooks](../appendix-a-glossary.md#ext-hook) from its configuration. Kiki gives it hooks for one launch only, and you [trust them once](#hook-trust) for each account.

| Event               | What kiki does                                                                                                                                                                                                                                                                            |
| ------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SessionStart`      | Records the [session](../appendix-a-glossary.md#ext-session) id. Adds the session-start text and any waiting note                                                                                                                                                                         |
| `UserPromptSubmit`  | The same as in [Claude Code](../appendix-a-glossary.md#claude-code)                                                                                                                                                                                                                       |
| `PostToolUse`       | Takes a [snapshot](../appendix-a-glossary.md#ext-snapshot) if that is cheap and safe. Adds a waiting note. Never updates files                                                                                                                                                            |
| `PermissionRequest` | Only watches, and returns no decision. Codex's own flow goes on                                                                                                                                                                                                                           |
| `Stop`              | A [safe moment](../appendix-a-glossary.md#safe-moment). Codex has none in the middle of a turn, except [`kk sync`](../09-commands.md#kk-sync). Stores the last message. May ask the [agent](../appendix-a-glossary.md#ext-agent) to finish, or give a [lost note](../05-cascade.md#notes) |
| `SessionEnd`        | Records that the session ended                                                                                                                                                                                                                                                            |

Facts from the [Codex hooks page](https://developers.openai.com/codex/hooks) (documented, not yet tested; see [Observations](../15-build-sequencing.md#observations)):

- There is no event for a whole batch. Tool hooks are described as "a useful guardrail, not a complete enforcement boundary", and some tools skip them. That is why Codex [threads](../appendix-a-glossary.md#thread) update only when a turn ends, or later, or when their agent runs `kk sync`.
- `Stop` carries `last_assistant_message`, and no list of background tasks. So kiki also [looks at processes](../05-cascade.md#idle-agents) before it updates there.
- `Stop` cannot add text quietly. The answer `decision: "block"` continues the turn, and its `reason` becomes a new [prompt](../appendix-a-glossary.md#ext-prompt).
- Subagent hooks use the parent session's id. Kiki does not try to tell them apart, because it changes no files at a Codex tool event.
- Each message from a hook is limited to about 2,500 [tokens](../appendix-a-glossary.md#ext-token).
- `SessionEnd` has at most 3 seconds, so kiki does nothing there that must succeed.

### Hook trust

[Codex](../appendix-a-glossary.md#codex) runs a [hook](../appendix-a-glossary.md#ext-hook) only after you have reviewed and trusted that exact definition. Two ways were weighed:

1. Hooks given by launch-only configuration, trusted once by you through Codex's `/hooks`.
2. A generated `CODEX_HOME`, which is the folder where Codex keeps its settings. It would hold kiki's hooks and their trust. Its login must be made there, because [a copied login stops working](#the-account-folder). So it would be an [account folder](#accounts), and `~/.codex` could no longer be the account `default`.

Kiki uses option 1, as [D-0035](https://github.com/skeswa/kiki/blob/main/journal/decisions/0035-trust-codex-hooks-once-per-account.md) decided. It works like a building pass: you sign for it once at the desk, and it opens the door every day until the badge changes.

- **One definition everywhere.** Kiki's Codex hook definitions are the same bytes in every [thread](../appendix-a-glossary.md#thread): `kk hook <event>`. The hook finds its thread from the [environment](../appendix-a-glossary.md#ext-environment-variable), never from a path in the command. So one trust covers every thread.
- **Trust belongs to an account.** Codex keeps it in the account's folder. `~/.codex` stays the account `default`, and each [extra account](#the-account-folder) needs the trust once too.
- **You trust them with [`kk account trust`](../09-commands.md#kk-account).** It opens Codex with kiki's hooks loaded and asks you to run `/hooks`. It finishes when kiki receives a `SessionStart` from that hook. Kiki then stores a [hash](../appendix-a-glossary.md#ext-hash) of the definition and the account, in the [`hook_trust`](schema.md#hook-trust-table) table.
- **No trust, no launch.** [`kk new`](../09-commands.md#kk-new) and [`kk launch`](../appendix-a-glossary.md#kk-launch) refuse a Codex thread whose account has no trust for the current hash. They exit with [code 4](../09-commands.md#exit-codes) and print `try: kk account trust <name> --harness codex`.
- **Every launch checks.** If no `SessionStart` arrives within 10 seconds of starting Codex, the thread shows [`blocked`](#blocked-agents) with the same advice. This catches trust that you revoked or that Codex lost.
- **An upgrade may ask again.** A kiki version that changes the definition changes its hash, so you trust once more. Kiki keeps the definition stable for that reason.

Kiki never uses `--dangerously-bypass-hook-trust`. That flag would also trust hooks that you have never reviewed.

[Probe #11](https://github.com/skeswa/kiki/issues/11) must still show that trust given once lasts across launches and workspaces while the definition stays the same. If it does not, kiki falls back to option 2, and the owner decides again.

### Finishing work in the sandbox

[Codex](../appendix-a-glossary.md#codex)'s `workspace-write` [sandbox](../appendix-a-glossary.md#ext-sandbox) lets an [agent](../appendix-a-glossary.md#ext-agent) write only in its own folder. Measured with Codex 0.172.0: `jj commit` [failed there](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md) in every [colocated](../appendix-a-glossary.md#ext-colocated-repository) setup tried. Every `kk` command needs access outside that folder, too, because each one writes kiki's [database](../appendix-a-glossary.md#ext-sqlite) and [locks](../appendix-a-glossary.md#ext-lock). The plan:

1. `--approve-for-me` sends the command to automatic review, which may let it run outside the sandbox.
2. If not, `kk done` leaves a request file in the [workspace](../appendix-a-glossary.md#workspace), and the `Stop` hook carries it out. This works only if hooks run outside the sandbox. The repository's own exclude file keeps the request file out of commits.
3. If not, use a repo that is not colocated, with the main `.jj` and kiki's state folder made writable.

[Observation 8](../15-build-sequencing.md#observations) decides, for every command that an agent may use. Until then, a Codex [thread](../appendix-a-glossary.md#thread) may need you to finish its work by hand.

## Session start

Kiki adds a short text when a [session](../appendix-a-glossary.md#ext-session) starts, a few hundred words at most. Both [harnesses](../appendix-a-glossary.md#harness) document that a `SessionStart` [hook](../appendix-a-glossary.md#ext-hook) can add it. They run that hook again after a resume, `/clear`, or a compaction, which shortens a long conversation. So an [agent](../appendix-a-glossary.md#ext-agent) that forgot the text gets it again. (Documented, not yet tested; see [Observations](../15-build-sequencing.md#observations).)

It tells the agent:

- which [thread](../appendix-a-glossary.md#thread) this is, its [workspace](../appendix-a-glossary.md#workspace), and its base;
- that a described [revision](../appendix-a-glossary.md#ext-revision) below `@` is offered to children, and that [`kk done -m "..."`](../09-commands.md#kk-done) makes one;
- never to run `jj workspace update-stale`, and to run [`kk sync`](../09-commands.md#kk-sync), alone, when [jj](../appendix-a-glossary.md#ext-jj) says the workspace is [stale](../appendix-a-glossary.md#ext-stale-workspace);
- that files may change between its steps, and a note will name them; and
- to end by stopping. The [owner](../appendix-a-glossary.md#owner) or the parent closes the thread.

An [autonomous](../appendix-a-glossary.md#autonomous) agent also reads which commands it may use for [its own children](../04-authority.md#what-an-agent-may-do).

The hook reporting in is what makes a new thread `active`. If it does not come in time, [creation fails](../03-threads.md#creating-a-thread) with everything undone. Whether [Codex](../appendix-a-glossary.md#codex) runs `SessionStart` before the first [prompt](../appendix-a-glossary.md#ext-prompt) is not known. [`kk new`](../09-commands.md#kk-new) without `-m` depends on it.

The text belongs to kiki. It does not replace `CLAUDE.md` or `AGENTS.md`.

## Hooks never block

A kiki hook never stops an agent's tool. [`kk hook <event>`](../appendix-a-glossary.md#hook-entry) follows these rules:

- It never answers "deny" to a [tool call](../appendix-a-glossary.md#ext-tool-call), and it has no hook that runs before one.
- An error, a locked [database](../appendix-a-glossary.md#ext-sqlite), or a busy [lock](../appendix-a-glossary.md#ext-lock) ends in [exit code](../appendix-a-glossary.md#ext-exit-code) 0 with no output. The next hook [catches up](../appendix-a-glossary.md#catch-up).
- It refuses one thing: a prompt that would enter a folder whose files [are still being moved](../05-cascade.md#when-a-prompt-arrives-during-an-update) after almost 120 seconds. The sender is told to send it again. Both harnesses document that answer, `decision: "block"` (not yet tested).
- Otherwise it never exits with 2 at `PostToolBatch` or `UserPromptSubmit`, because that would [stop the agent or its prompt](https://code.claude.com/docs/en/hooks#exit-code-2-behavior-per-event). A crash exits with another code, which [Claude Code](../appendix-a-glossary.md#claude-code) does not treat as a block.
- If the [harness](../appendix-a-glossary.md#harness) kills a hook at its [timeout](../appendix-a-glossary.md#ext-timeout), the [journal](../05-cascade.md#when-something-crashes) tells the next hook what was under way. Both harnesses document a default limit of 600 seconds for most hooks. It is 30 for `UserPromptSubmit` in Claude Code (kiki sets 120), and 1.5 for its `SessionEnd`.

Two waits are on purpose. A [prompt](../appendix-a-glossary.md#ext-prompt) waits for files that are moving, and a batch or a `Stop` waits for its own update. Continuing a turn at `Stop` is a request to the agent, not a block on a tool.

A hook with nothing to do must be quick. [Package layout](crates.md#time-budgets) gives the budget: 100 ms at the median, 300 ms at the 95th percentile. Rust has not been measured.

Where it is cheap and safe, each hook also lets [jj](../appendix-a-glossary.md#ext-jj) take a [snapshot](../appendix-a-glossary.md#ext-snapshot). Edits then spend less time existing only on disk. In a [stale](../appendix-a-glossary.md#ext-stale-workspace) [workspace](../appendix-a-glossary.md#workspace), jj refuses, and the hook skips it.

## Permission settings

[Authority](../04-authority.md#permission-settings) says what each [permission setting](../appendix-a-glossary.md#permission-setting) means and who may choose it. The adapter turns it into a launch:

| Setting     | [Claude Code](../appendix-a-glossary.md#claude-code) | [Codex](../appendix-a-glossary.md#codex)                                  |
| ----------- | ---------------------------------------------------- | ------------------------------------------------------------------------- |
| `ask`       | `--permission-mode default`                          | Its ordinary [sandbox](../appendix-a-glossary.md#ext-sandbox), which asks |
| `reviewed`  | `--permission-mode auto`                             | `--approve-for-me`                                                        |
| `unchecked` | `--permission-mode bypassPermissions`                | The `danger-full-access` sandbox                                          |

Kiki always passes the mode. Claude Code's [built-in starting mode](https://code.claude.com/docs/en/permission-modes#which-mode-a-session-starts-in) is documented as `auto` since version 2.1.283, so leaving it out would not mean `ask`. Kiki passes it again at each resume.

Three documented surprises (not yet tested; see [Observations](../15-build-sequencing.md#observations)):

- If `auto` is not available, Claude Code starts in Manual. Hook input carries `permission_mode`, so kiki shows the real mode beside the [thread](../appendix-a-glossary.md#thread). It does not change the recorded setting.
- The first `bypassPermissions` [session](../appendix-a-glossary.md#ext-session) shows a warning that only you can accept.
- Claude Code reviews a write to its [protected paths](https://code.claude.com/docs/en/permission-modes#protected-paths), such as its own settings, even in `auto`.

Kiki only chooses how the session starts. It answers no [harness](../appendix-a-glossary.md#harness) [prompt](../appendix-a-glossary.md#ext-prompt), and no [hook](../appendix-a-glossary.md#ext-hook) of kiki's allows or denies anything.

## Accounts

[D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md) decided this section. None of it is tested yet. The [investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-12-07-harness-accounts.md) says how each fact was learned, and the [account probes](../15-build-sequencing.md#account-probes) will test them.

An [account](../appendix-a-glossary.md#account) is one login to a [harness](../appendix-a-glossary.md#harness)'s service, such as one Claude subscription. You may have several. Kiki treats the accounts that you list for one harness as equal: any of them may run any [thread](../appendix-a-glossary.md#thread).

To kiki, an account is a folder. A harness keeps its login with its settings folder, and one [environment variable](../appendix-a-glossary.md#ext-environment-variable) says which folder to use:

| Harness                                              | Variable            | The account `default` |
| ---------------------------------------------------- | ------------------- | --------------------- |
| [Claude Code](../appendix-a-glossary.md#claude-code) | `CLAUDE_CONFIG_DIR` | `~/.claude`           |
| [Codex](../appendix-a-glossary.md#codex)             | `CODEX_HOME`        | `~/.codex`            |

Every harness has the account `default`. It is the harness's own folder, with the variable left unset. With nothing configured, every thread uses it, and the rest of this section does nothing.

[`[harness.<name>] accounts`](../11-configuration.md#harnesses) lists more accounts. Each of those gets an [account folder](../appendix-a-glossary.md#account-folder) that kiki makes: `<state_dir>/accounts/<harness>/<name>/`.

Three rules hold for every account:

- **Kiki never touches a login.** It does not read, copy, renew, or delete one, in a file or in the [Keychain](../appendix-a-glossary.md#ext-keychain). You sign in with the harness's own command, which [`kk account login`](../09-commands.md#kk-account) starts for you. See [Logins belong to the harness](../02-invariants.md#logins-belong-to-the-harness).
- **Each Mac has its own logins.** The list of accounts may be the same on every Mac. An account that you have not signed in to on this Mac is skipped.
- **Listing accounts together is a statement.** It says that they are all yours, and that a conversation may move between them.

### The account folder

A folder that kiki makes for [Claude Code](../appendix-a-glossary.md#claude-code) is thin. Like a second key to the same house, it changes who comes in and not what is inside.

| In the folder                                                     | What it is                                                                                   |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `.claude.json`, and `.credentials.json` if Claude Code makes one  | The folder's own. Claude Code writes them, and kiki never opens them                         |
| `settings.json`, `keybindings.json`, `CLAUDE.md`, `history.jsonl` | [Symlinks](../appendix-a-glossary.md#ext-symlink) to the files of those names in `~/.claude` |
| `skills/`, `commands/`, `agents/`, `rules/`, `projects/`          | Symlinks to the folders of those names in `~/.claude`                                        |
| `plugins/`                                                        | The folder's own                                                                             |

So your settings, skills, and conversations are the same under every account. `projects/` holds the conversations, which is what lets another account resume one. Kiki makes the links once and writes nothing in `~/.claude`.

This has costs:

- **Trust is kept for each account.** Claude Code records trusted folders in `.claude.json`. So [trust the folder that holds the workspaces](#trusting-the-folder) once under each account.
- **Tool servers are kept for each account.** [MCP](../appendix-a-glossary.md#ext-mcp) servers that you added for all projects are in `.claude.json` too. Add them under each account, or keep them in a project's own file.
- **Plugins are kept for each account.** Install a plugin under each account where you want it. The [owner](../appendix-a-glossary.md#owner) chose not to share them.
- **The folder's path is part of the login.** On a Mac, Claude Code names the login's Keychain item after the folder's path. If you change [`state_dir`](../11-configuration.md#paths), sign in again.
- **A login file may sit in the folder.** When Claude Code cannot reach the Keychain, as in an [SSH](../appendix-a-glossary.md#ext-ssh) session, it saves the login in `.credentials.json` there.

For [Codex](../appendix-a-glossary.md#codex), `default` is `~/.codex`, and kiki does not set `CODEX_HOME` for it. An extra Codex account gets a folder with a real `auth.json`, made by signing in there. It must never be a copy. Codex replaces its [refresh token](../appendix-a-glossary.md#ext-refresh-token) at each renewal, so the older copy stops working. Codex keeps [hook trust](#hook-trust) in the folder too, so each extra account needs [`kk account trust`](../09-commands.md#kk-account) once. Which other files are shared is chosen when the folder is built.

### Launching under an account

[`kk launch`](terminal-runtime.md#launching-an-agent-once) prepares the account just before it becomes the [harness](../appendix-a-glossary.md#harness):

1. It removes variables that would override the folder's login: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`, `CLAUDE_SECURESTORAGE_CONFIG_DIR`, and the `CLAUDE_CODE_USE_*` switches to a cloud provider. The [server's fixed list](terminal-runtime.md#the-dedicated-server) already keeps them out, so this is a second guard.
2. It sets the folder variable to the [account folder](../appendix-a-glossary.md#account-folder). For `default` it removes the variable.
3. If the harness has more than one account listed, it sets `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG=1`.

Step 3 is the one harness question that kiki settles in advance. Claude Code asks before it continues a conversation that another account started. It warns that the new account will see the conversation, including files that were read. Kiki [never types into a terminal](#the-fallback), so it could not answer. The variable skips the question, and your list of accounts is the consent. Whether the variable works is not yet tested. If it does not, a [handoff](#at-a-usage-limit) stops at that question until you answer it in the terminal.

Every start goes through `kk launch`: a new [thread](../appendix-a-glossary.md#thread), a reopen, a restart, and a [wake](../appendix-a-glossary.md#wake) by restart. [Rex](../appendix-a-glossary.md#rex) restores no program by itself, because its server runs with `--restore=false`. So no path starts a harness without its folder.

Kiki still checks. The [session-start hook](#session-start) compares the folder variable that it inherited with the thread's account. If they differ, kiki records the event `wrong_account_folder`, and [`kk status`](../09-commands.md#kk-status) shows it. Kiki ends nothing by itself. [`kk restart`](../09-commands.md#kk-restart) starts the harness again with the right folder.

Before a launch, kiki asks the harness whether the account is signed in on this Mac, with `claude auth status` or `codex login status`. That asks the harness a question. It does not look at the login.

### Choosing an account

A [thread](../appendix-a-glossary.md#thread) records its [account](../appendix-a-glossary.md#account). At each launch kiki takes the first of these:

1. the `--account` flag of [`kk new`](../09-commands.md#kk-new) or [`kk restart`](../09-commands.md#kk-restart);
2. the thread's recorded account, if it is usable;
3. the usable account with the fewest live [agents](../appendix-a-glossary.md#ext-agent) on this Mac. A tie goes to the one listed first.

An account is **usable** when it is listed, signed in on this Mac, and has no [limit mark](#at-a-usage-limit). If every signed-in account has a mark, kiki takes the one whose mark ends first. If none is signed in, the command ends with [code 5](../09-commands.md#exit-codes) and names `kk account login`.

A child does not take its parent's account. It is chosen like any other thread, so helpers spread over your accounts.

### At a usage limit

A [usage limit](../appendix-a-glossary.md#ext-usage-limit) is the amount of work that a subscription allows in a period. [Claude Code](../appendix-a-glossary.md#claude-code) already handles one by itself. It [waits in the open session](https://code.claude.com/docs/en/interactive-mode#wait-for-a-usage-limit-to-reset) and continues the task after the reset (documented, not yet tested). It does not start that wait when the reset is more than 24 hours away. Kiki leaves this behavior on. It is what happens whenever kiki does nothing.

Kiki adds a faster way out: a [handoff](../appendix-a-glossary.md#handoff), which moves the thread to another account.

```mermaid
sequenceDiagram
    participant H as harness, account a
    participant K as kiki
    participant N as harness, account b
    H-->>K: StopFailure, error rate_limit
    Note over K: mark account a, agent blocked
    alt handoff is auto, and account b is usable
        K->>H: end, once the turn is surely over
        K->>N: launch, resume the same conversation
        N-->>K: session start, then a new turn
    else
        Note over K: usage_limit event
        Note over H: waits for the reset by itself
    end
```

1. **Kiki sees the limit.** [`StopFailure`](https://code.claude.com/docs/en/hooks#stopfailure) carries a field `error`, and the value `rate_limit` means a limit (documented, not yet tested). The [agent](../appendix-a-glossary.md#ext-agent) shows `blocked`, with the words `usage limit`.
2. **Kiki marks the account.** A **limit mark** keeps new work away from that account. The hook gives no reset time, so the mark lasts [`[accounts] limited_for`](../11-configuration.md#accounts), which is 5 hours. A turn that ends well under that account removes the mark.
3. **Kiki hands off**, if [`[accounts] handoff`](../11-configuration.md#accounts) is `auto` and another account is usable. It saves a [wake](../appendix-a-glossary.md#wake) that names the new account. The wake always uses [the restart](#the-fallback), with the same checks and the same wait while [Rex.app](../appendix-a-glossary.md#rex-app) shows the terminal. The [idle rules](../05-cascade.md#idle-agents) apply, with this `StopFailure` in the place of `Stop`. The new launch resumes the same conversation. Its [prompt](../appendix-a-glossary.md#ext-prompt) is a short message from kiki: a usage limit ended the last turn, and the agent should continue where it stopped.
4. **Otherwise kiki ends nothing.** This is the case with `handoff = "offer"`, or with no usable account. The [`usage_limit`](../12-observability.md#attention-events) event names the command that would move the thread, if there is one. Claude Code's own wait continues.

A thread is handed to each account at most once for one cut-off turn. If the new account is at its limit too, it gets a mark, and kiki tries the next. When none is left, the thread waits for the reset.

Three limits of this design:

- **A mark is local.** Quota belongs to an account on every Mac. Each Mac learns of a limit only from its own threads.
- **A short refusal may look the same.** The service can also refuse for a few seconds when it is busy. Whether `error` tells that apart from a used-up subscription is not known.
- **Codex limits are invisible.** The [Codex hooks page](https://developers.openai.com/codex/hooks) lists no [hook](../appendix-a-glossary.md#ext-hook) for a turn that an error ended. With one Codex account there is nowhere to move a thread anyway. `kk restart --account` works by hand.

A handoff applies to [guarded](../appendix-a-glossary.md#guarded) threads too. It continues work that Claude Code would have continued by itself after the reset.

## Starting a turn

Kiki starts a turn in an idle [agent](../appendix-a-glossary.md#ext-agent) for five reasons only:

1. An update left [conflicts](../05-cascade.md#conflicts) in an [autonomous](../appendix-a-glossary.md#autonomous) [thread](../appendix-a-glossary.md#thread). Once for each base [revision](../appendix-a-glossary.md#ext-revision).
2. No helper of this parent is running or proposed any more. This is true when the last one stops, and again when the last proposed one has folded or failed. Once for each such change.
3. A [check](../07-publishing.md#checks) failed and its output goes back to the child.
4. Somebody ran [`kk prompt`](../09-commands.md#kk-prompt).
5. A usage limit ended its turn, and kiki moves it to another [account](#at-a-usage-limit).

Messages for one thread join into one [wake](../appendix-a-glossary.md#wake). Each carries an id, so an agent that reads one twice can tell.

### The native route

**[Claude Code](../appendix-a-glossary.md#claude-code).** Kiki adds a second [hook](../appendix-a-glossary.md#ext-hook) at `Stop`: [`kk hook wait`](../appendix-a-glossary.md#hook-entry), marked [`asyncRewake`](https://code.claude.com/docs/en/hooks#command-hook-fields). Such a hook runs in the background. When it exits with 2, its text is shown to the [model](../appendix-a-glossary.md#ext-model) and wakes it, even in an idle [session](../appendix-a-glossary.md#ext-session). Before that exit, the hook records the agent as `working`, so that [no update](../05-cascade.md#idle-agents) takes the woken agent for an idle one. The hook waits for a message, with a long [timeout](../appendix-a-glossary.md#ext-timeout), and each `Stop` starts a new one. An older one sees that it was replaced and exits with 0. Before the first `Stop` there is none, so kiki uses the fallback.

**[Codex](../appendix-a-glossary.md#codex).** Kiki runs `codex queue --thread <id> --message <text>`.

Both are documented, not yet tested; see [Observations](../15-build-sequencing.md#observations). It is not known whether `codex queue` reaches a session that is open in a terminal.

### The fallback

If a route fails, kiki restarts the [harness](../appendix-a-glossary.md#harness) with the message:

1. Check again that the agent is [idle](../05-cascade.md#idle-agents), quiet period included.
2. End the harness, and confirm by [process](../appendix-a-glossary.md#ext-process) id and start time that it is gone.
3. Start a new [`kk launch`](../appendix-a-glossary.md#kk-launch) attempt that resumes the same conversation, with the message as its [prompt](../appendix-a-glossary.md#ext-prompt).

Ending a harness loses a draft in its prompt box. So while [Rex.app](../appendix-a-glossary.md#rex-app) shows that terminal, kiki waits up to [`[wake] restart_after`](../11-configuration.md#notes-and-wakes), which is 10 minutes. The steps are in the [operations journal](../appendix-a-glossary.md#operations-journal), so a crash cannot start two agents: [only the first attempt to claim a launch wins](terminal-runtime.md#launching-an-agent-once).

Kiki never types into a terminal. Typed text could land in a permission prompt or another program.

### Knowing that it arrived

```mermaid
sequenceDiagram
    participant K as kiki
    participant H as harness
    K->>H: message 91c2, by its own route
    alt a hook reports a new prompt or turn
        H-->>K: UserPromptSubmit, or a later batch or Stop
        Note over K: delivered
    else 60 seconds pass, three times
        K->>H: end, then resume with message 91c2
    end
```

A message counts as delivered when the [session](../appendix-a-glossary.md#ext-session)'s next [hook](../appendix-a-glossary.md#ext-hook) reports a new [prompt](../appendix-a-glossary.md#ext-prompt) or turn. A queued command that exits with 0 does not count. Kiki looks for the message id in the prompt where the hook carries it. A wake by `asyncRewake` may never appear as a prompt, so there any later hook of a new turn counts.

[`[wake] attempts`](../11-configuration.md#notes-and-wakes) is 3 and `[wake] timeout` is 60 seconds. When attempts run out, you get a notification. A message may arrive twice, and never silently disappears: [`kk status`](../09-commands.md#kk-status) shows what was not delivered.

### Results from children

When a child's turn ends, kiki stores its `last_assistant_message`, its [finished revisions](../appendix-a-glossary.md#finished-revision), and an outcome: `done`, `blocked`, or `conflicted`. The parent gets them as a note at its next chance. Both [harnesses](../appendix-a-glossary.md#harness) document that field at `Stop`, and say it can be empty.

[D-0036](https://github.com/skeswa/kiki/blob/main/journal/decisions/0036-say-when-a-turn-is-blocked.md) sets the rule:

- `conflicted` if the thread is [conflicted](../appendix-a-glossary.md#conflicted): its chain has a [conflict](../appendix-a-glossary.md#ext-conflict). It wins over `blocked`.
- `blocked` if kiki [asked the agent to finish](../03-threads.md#finishing-work) at an earlier `Stop`, and it stopped again with [unfinished](../appendix-a-glossary.md#unfinished) files. The reason is its last message.
- `blocked` if an error ended the turn (`StopFailure`), or a [usage limit](#at-a-usage-limit) ended it and kiki did not hand it off. The reason is the error, because that turn left no last message.
- `done` otherwise.

Kiki stores the reason with the outcome, and the parent's note carries it. There is no command for an agent to say that it gives up.

## Blocked agents

Kiki shows an [agent](../appendix-a-glossary.md#ext-agent) as `blocked` in these cases only:

| Sign                                                                                          | Meaning                                                                                                                                                              |
| --------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| The recorded process is gone, nobody asked it to end, and neither Rex nor the Mac restarted   | It crashed. [`kk restart`](../09-commands.md#kk-restart) resumes the conversation                                                                                    |
| [Claude Code](../appendix-a-glossary.md#claude-code): `Notification` with `permission_prompt` | It waits for you                                                                                                                                                     |
| [Codex](../appendix-a-glossary.md#codex): no `SessionStart` within 10 seconds of starting     | Its hooks do not run, most likely because their [trust](#hook-trust) is missing. Run `kk account trust <name> --harness codex`                                       |
| [Codex](../appendix-a-glossary.md#codex): `PermissionRequest`                                 | It may wait for you, or a reviewer may answer                                                                                                                        |
| Claude Code: `StopFailure`                                                                    | The [model](../appendix-a-glossary.md#ext-model) service gave an error, or a [usage limit](#at-a-usage-limit) was reached. Its `error` field says which (documented) |
| The turn ended, and the stored outcome is [`blocked`](#results-from-children)                 | It was asked to finish and stopped again with unfinished files. Its last message says why                                                                            |

The next [hook](../appendix-a-glossary.md#ext-hook) of a turn clears the sign. Claude Code documents that `permission_prompt` comes about six seconds after the question, and only if nobody types (not yet tested; see [Observations](../15-build-sequencing.md#observations)).

If the [Rex](../appendix-a-glossary.md#rex) server or the Mac [restarted](terminal-runtime.md#after-a-server-restart), its agents are `stopped`, not `blocked`. `kk restart --all` restarts stopped and crashed threads.

Everything else is shown as `working`. That includes an interrupted turn and an agent that hangs. Kiki does not restart a hung agent, because it cannot tell a hang from a long step. [`kk ls`](../09-commands.md#kk-ls) shows how long ago the last hook came. You decide with `kk restart`.

A crash is not a repair problem. Two [harnesses](../appendix-a-glossary.md#harness) found for one [thread](../appendix-a-glossary.md#thread) are, and [only the owner may end one](../03-threads.md#repair).

## Supported versions

Kiki works with the version that is installed. It does not pin one. It keeps a list of versions whose live tests passed. With another version, [`kk`](../appendix-a-glossary.md#kk) warns once and goes on. A new version can change a [hook](../appendix-a-glossary.md#ext-hook) without notice, and the [live tests](../14-testing.md#live-tests) are how you find out.

Versions read or run on 2026-11-30:

| Program                                              | Version |
| ---------------------------------------------------- | ------- |
| [Claude Code](../appendix-a-glossary.md#claude-code) | 2.1.332 |
| [Codex](../appendix-a-glossary.md#codex)             | 0.172.0 |

The facts under [Accounts](#accounts) were read on 2026-12-07, for Claude Code 2.1.337 and Codex 0.174.0.

`[harness.claude-code]` and [`[harness.codex]`](../11-configuration.md#harnesses) set the program's path and extra arguments. Kiki refuses extra arguments that set a permission mode, because they would go around [Authority](../04-authority.md#permission-settings).

A parent and its child may use different [harnesses](../appendix-a-glossary.md#harness). Only the [safe moments](../appendix-a-glossary.md#safe-moment) differ.

## What is not proven yet

| Claim                                                                                                                | Where it is tested                                          |
| -------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| `PostToolBatch` runs once, after all parallel calls, and lists `run_in_background`                                   | Observation 1                                               |
| Agents reread, or correctly use, changed files                                                                       | Observation 2                                               |
| A killed hook loses nothing, and no prompt enters a half-moved folder                                                | Observation 3                                               |
| A [stale](../appendix-a-glossary.md#ext-stale-workspace) edit is refused, or both changes survive                    | Observation 4                                               |
| Background writes are noticed, or lose no bytes. This includes a command you sent to the background by hand          | Observation 5                                               |
| Subagent batches carry `agent_id`                                                                                    | Observation 6                                               |
| A reviewed Codex agent finishes 10 revisions in a row, and can run its other `kk` commands                           | Observation 8                                               |
| Whether `background_tasks` at `Stop` lists kiki's own waiting hook                                                   | Observations 5 and 9                                        |
| A turn that another `Stop` hook continues is not taken for idle                                                      | Observations 5 and 9                                        |
| `asyncRewake` and `codex queue` wake an idle session                                                                 | Observation 9                                               |
| Hooks from `--settings` run beside yours, in a trusted folder                                                        | Stage 1                                                     |
| Codex [hook trust](#hook-trust) given once through `/hooks` lasts across launches and workspaces, for one definition | [Probe #11](https://github.com/skeswa/kiki/issues/11)       |
| Codex runs `SessionStart` in the session where you trusted the hooks, so `kk account trust` can finish               | Probe #11                                                   |
| Codex hooks run outside the [sandbox](../appendix-a-glossary.md#ext-sandbox)                                         | Observation 8                                               |
| Codex runs `SessionStart` before the first [prompt](../appendix-a-glossary.md#ext-prompt)                            | Stage 1                                                     |
| A Rust hook meets its time budget                                                                                    | Probe, on a real repo                                       |
| A conversation resumes under another [account](#accounts), and one variable skips Claude Code's question             | [Account probe](../15-build-sequencing.md#account-probes) 1 |
| A new account folder asks for trust once, and hooks from `--settings` run under it                                   | Account probes 2 and 3                                      |
| `StopFailure` runs at a usage limit and names it, and a handoff continues the task                                   | Account probes 4 and 5                                      |
| The links in an account folder stay links, and every start keeps the folder variable                                 | Account probes 6 and 7                                      |

[Build sequencing](../15-build-sequencing.md#observations) has the pass marks. Observations 2, 3, and 4 run on both [harnesses](../appendix-a-glossary.md#harness). If 1, 5, or 6 fails, [Claude Code](../appendix-a-glossary.md#claude-code) [threads](../appendix-a-glossary.md#thread) [update only at `Stop`](../05-cascade.md#safe-moments), as Codex threads do.
