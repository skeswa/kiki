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

Three rules hold for both adapters:

- **An adapter starts no [process](../appendix-a-glossary.md#ext-process) by itself.** The [launcher](terminal-runtime.md#launching-an-agent-once), [`kk launch`](../appendix-a-glossary.md#kk-launch), runs the command it builds.
- **Two ids stay apart.** Kiki's [thread](../appendix-a-glossary.md#thread) id never changes. The [harness](../appendix-a-glossary.md#harness)'s [session](../appendix-a-glossary.md#ext-session) id may, for example after `/clear`. Kiki records it from hooks in the [session row](../appendix-a-glossary.md#session-row).
- **Your own settings stay as they are.** Generated settings live under `~/.local/share/kiki/`, one folder for each thread. Kiki never writes `.claude/` or `.codex/` in a [workspace](../appendix-a-glossary.md#workspace), `~/.claude`, or `~/.codex`.

Your own hooks keep running beside kiki's. Kiki does not need to be alone on any event.

## Claude Code

Kiki passes a generated file with `--settings <file>`. [Claude Code](../appendix-a-glossary.md#claude-code) [merges hooks](https://code.claude.com/docs/en/hooks#hook-locations) from all its settings files, so your [hooks](../appendix-a-glossary.md#ext-hook) and kiki's both run (documented, not yet tested; see [Observations](../15-build-sequencing.md#observations)).

| Event                                                                        | What kiki does                                                                                                                                                                                                           |
| ---------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| [`SessionStart`](https://code.claude.com/docs/en/hooks#sessionstart)         | Records the [session](../appendix-a-glossary.md#ext-session) id. Adds the [session-start text](#session-start) and any waiting note                                                                                      |
| [`UserPromptSubmit`](https://code.claude.com/docs/en/hooks#userpromptsubmit) | Marks the [agent](../appendix-a-glossary.md#ext-agent) `working`. Waits for an [update that is moving files](../05-cascade.md#when-a-prompt-arrives-during-an-update), with a timeout of 120 seconds. Adds waiting notes |
| [`PostToolBatch`](https://code.claude.com/docs/en/hooks#posttoolbatch)       | In the main agent, may be a [safe moment](../05-cascade.md#safe-moments). Adds notes                                                                                                                                     |
| [`Stop`](https://code.claude.com/docs/en/hooks#stop)                         | Safe moment if no background task is listed. Stores the last message. May ask the agent to [finish its work](../03-threads.md#finishing-work). Marks the agent `finished`                                                |
| [`StopFailure`](https://code.claude.com/docs/en/hooks#stopfailure)           | Only watches: an error ended the turn, so the agent is `blocked`                                                                                                                                                         |
| [`Notification`](https://code.claude.com/docs/en/hooks#notification)         | Only watches: `permission_prompt` means the agent is `blocked`                                                                                                                                                           |
| [`SessionEnd`](https://code.claude.com/docs/en/hooks#sessionend)             | Records that the session ended                                                                                                                                                                                           |

Facts from that documentation that shape the design:

- `PostToolBatch` runs once, after every call in a batch has finished and before the next request to the [model](../appendix-a-glossary.md#ext-model). Text in its `additionalContext` reaches the model with that request.
- `PostToolBatch` lists the calls of the batch with their input, such as `run_in_background`. A command that you send to the background by hand is in no list.
- Matching hooks for one event run in parallel. Another program's `Stop` hook can continue a turn without kiki knowing.
- [Subagents](../appendix-a-glossary.md#ext-subagent) ran in the background without being asked to, so the main agent's `PostToolBatch` came while they worked. Kiki counts them with `SubagentStart` and `SubagentStop`. A subagent's report arrives as `UserPromptSubmit`, so that event is not always you ([measured](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md) on 2.1.332).
- `Stop` input carries `background_tasks`, `last_assistant_message`, and `stop_hook_active`. Text in its `additionalContext` continues the turn. Claude Code ends the turn anyway after 8 continuations in a row with no [tool call](../appendix-a-glossary.md#ext-tool-call) between them. Kiki's limit is far lower. It asks once for each [prompt](../appendix-a-glossary.md#ext-prompt) ([`[done] ask_attempts = 1`](../11-configuration.md#finishing-and-updating)), plus once for each base [revision](../appendix-a-glossary.md#ext-revision) that leaves [conflicts](../appendix-a-glossary.md#ext-conflict). After asking, it waits `ask_timeout = "10m"` before it shows [unfinished](../appendix-a-glossary.md#unfinished). A [helper](../appendix-a-glossary.md#helper) is always asked.
- `Stop` does not run after you interrupt a turn.
- Tool events in a [subagent](../appendix-a-glossary.md#ext-subagent) carry `agent_id`.
- Each piece of added text is limited to 10,000 characters. Kiki's [notes](../05-cascade.md#notes) stay shorter.
- `UserPromptSubmit` also runs when a background subagent reports, when a scheduled task fires, and when another session sends a message. Kiki treats all of these as the start of a turn.

### Trusting the folder

In an interactive [session](../appendix-a-glossary.md#ext-session), [Claude Code](../appendix-a-glossary.md#claude-code) [holds back every hook](https://code.claude.com/docs/en/hooks#workspace-trust) until you accept its trust question for the folder, or for a folder above it. A new [thread](../appendix-a-glossary.md#thread) is always a new folder. So trust the folder that [holds the workspaces](../11-configuration.md#paths) once, before you use kiki there.

Without it, the [agent](../appendix-a-glossary.md#ext-agent) waits at that question and no [hook](../appendix-a-glossary.md#ext-hook) runs. [`kk new`](../09-commands.md#kk-new) then times out, and its message gives this as a likely cause. Kiki never answers the question for you.

Hooks also stay silent if `disableAllHooks`, or a rule set by your organization, turns them off. Kiki does not override that.

## Codex

[Codex](../appendix-a-glossary.md#codex) reads [hooks](../appendix-a-glossary.md#ext-hook) from its configuration. Kiki gives it hooks for one launch only.

| Event               | What kiki does                                                                                                                                                                                                                             |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `SessionStart`      | Records the [session](../appendix-a-glossary.md#ext-session) id. Adds the session-start text and any waiting note                                                                                                                          |
| `UserPromptSubmit`  | The same as in [Claude Code](../appendix-a-glossary.md#claude-code)                                                                                                                                                                        |
| `PostToolUse`       | Takes a [snapshot](../appendix-a-glossary.md#ext-snapshot) if that is cheap and safe. Adds a waiting note. Never updates files                                                                                                             |
| `PermissionRequest` | Only watches, and returns no decision. Codex's own flow goes on                                                                                                                                                                            |
| `Stop`              | A [safe moment](../appendix-a-glossary.md#safe-moment). Codex has none in the middle of a turn, except [`kk sync`](../09-commands.md#kk-sync). Stores the last message. May ask the [agent](../appendix-a-glossary.md#ext-agent) to finish |
| `SessionEnd`        | Records that the session ended                                                                                                                                                                                                             |

Facts from the [Codex hooks page](https://developers.openai.com/codex/hooks) (documented, not yet tested; see [Observations](../15-build-sequencing.md#observations)):

- There is no event for a whole batch. Tool hooks are described as "a useful guardrail, not a complete enforcement boundary", and some tools skip them. That is why Codex [threads](../appendix-a-glossary.md#thread) update only when a turn ends, or later, or when their agent runs `kk sync`.
- `Stop` carries `last_assistant_message`, and no list of background tasks. So kiki also [looks at processes](../05-cascade.md#idle-agents) before it updates there.
- `Stop` cannot add text quietly. The answer `decision: "block"` continues the turn, and its `reason` becomes a new [prompt](../appendix-a-glossary.md#ext-prompt).
- Subagent hooks use the parent session's id. Kiki does not try to tell them apart, because it changes no files at a Codex tool event.
- Each message from a hook is limited to about 2,500 [tokens](../appendix-a-glossary.md#ext-token).
- `SessionEnd` has at most 3 seconds, so kiki does nothing there that must succeed.

### Hook trust

[Codex](../appendix-a-glossary.md#codex) runs a [hook](../appendix-a-glossary.md#ext-hook) only after you have reviewed and trusted that exact definition. How kiki gets its hooks trusted without touching `~/.codex` is an open [probe](../appendix-a-glossary.md#probe). The choices, in order:

1. Hooks given by launch-only configuration, trusted once by you through `/hooks`.
2. A generated `CODEX_HOME`, which is the folder where Codex keeps its settings. It holds kiki's hooks, their trust, and the login it needs.

Kiki does not use `--dangerously-bypass-hook-trust` by default. That flag would also trust hooks that you have never reviewed.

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

## Starting a turn

Kiki starts a turn in an idle [agent](../appendix-a-glossary.md#ext-agent) for four reasons only:

1. An update left [conflicts](../05-cascade.md#conflicts) in an [autonomous](../appendix-a-glossary.md#autonomous) [thread](../appendix-a-glossary.md#thread). Once for each base [revision](../appendix-a-glossary.md#ext-revision).
2. No helper of this parent is running or proposed any more. This is true when the last one stops, and again when the last proposed one has folded or failed. Once for each such change.
3. A [check](../07-publishing.md#checks) failed and its output goes back to the child.
4. Somebody ran [`kk prompt`](../09-commands.md#kk-prompt).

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

## Blocked agents

Kiki shows an [agent](../appendix-a-glossary.md#ext-agent) as `blocked` in these cases only:

| Sign                                                                                          | Meaning                                                                                              |
| --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------- |
| The recorded process is gone, nobody asked it to end, and neither Rex nor the Mac restarted   | It crashed. [`kk restart`](../09-commands.md#kk-restart) resumes the conversation                    |
| [Claude Code](../appendix-a-glossary.md#claude-code): `Notification` with `permission_prompt` | It waits for you                                                                                     |
| [Codex](../appendix-a-glossary.md#codex): `PermissionRequest`                                 | It may wait for you, or a reviewer may answer                                                        |
| Claude Code: `StopFailure`                                                                    | The [model](../appendix-a-glossary.md#ext-model) service gave an error, or a usage limit was reached |
| The turn ended, and the stored outcome is `blocked`                                           | It gave up and said why                                                                              |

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

`[harness.claude-code]` and [`[harness.codex]`](../11-configuration.md#harnesses) set the program's path and extra arguments. Kiki refuses extra arguments that set a permission mode, because they would go around [Authority](../04-authority.md#permission-settings).

A parent and its child may use different [harnesses](../appendix-a-glossary.md#harness). Only the [safe moments](../appendix-a-glossary.md#safe-moment) differ.

## What is not proven yet

| Claim                                                                                                       | Where it is tested                            |
| ----------------------------------------------------------------------------------------------------------- | --------------------------------------------- |
| `PostToolBatch` runs once, after all parallel calls, and lists `run_in_background`                          | Observation 1                                 |
| Agents reread, or correctly use, changed files                                                              | Observation 2                                 |
| A killed hook loses nothing, and no prompt enters a half-moved folder                                       | Observation 3                                 |
| A [stale](../appendix-a-glossary.md#ext-stale-workspace) edit is refused, or both changes survive           | Observation 4                                 |
| Background writes are noticed, or lose no bytes. This includes a command you sent to the background by hand | Observation 5                                 |
| Subagent batches carry `agent_id`                                                                           | Observation 6                                 |
| A reviewed Codex agent finishes 10 revisions in a row, and can run its other `kk` commands                  | Observation 8                                 |
| Whether `background_tasks` at `Stop` lists kiki's own waiting hook                                          | Observations 5 and 9                          |
| A turn that another `Stop` hook continues is not taken for idle                                             | Observations 5 and 9                          |
| `asyncRewake` and `codex queue` wake an idle session                                                        | Observation 9                                 |
| Hooks from `--settings` run beside yours, in a trusted folder                                               | Stage 1                                       |
| Codex hooks can be trusted without touching `~/.codex`                                                      | Open [probe](../appendix-a-glossary.md#probe) |
| Codex hooks run outside the [sandbox](../appendix-a-glossary.md#ext-sandbox)                                | Observation 8                                 |
| Codex runs `SessionStart` before the first [prompt](../appendix-a-glossary.md#ext-prompt)                   | Stage 1                                       |
| A Rust hook meets its time budget                                                                           | Probe, on a real repo                         |

[Build sequencing](../15-build-sequencing.md#observations) has the pass marks. Observations 2, 3, and 4 run on both [harnesses](../appendix-a-glossary.md#harness). If 1, 5, or 6 fails, [Claude Code](../appendix-a-glossary.md#claude-code) [threads](../appendix-a-glossary.md#thread) [update only at `Stop`](../05-cascade.md#safe-moments), as Codex threads do.
