# Configuration

Every setting has a default, so kiki works with no file at all. This chapter lists each key. No setting is built yet. Keys about a [harness](appendix-a-glossary.md#harness) or [Rex.app](appendix-a-glossary.md#rex-app) rely on behavior that is documented, not yet tested; see [Observations](15-build-sequencing.md#observations).

## Where settings live

Settings live in one [TOML](appendix-a-glossary.md#ext-toml) file: `~/.config/kiki/config.toml`. Only you write it. [`kk config show`](09-commands.md#kk-config) prints every value and where it came from.

A value comes from the first of these that has one:

1. a flag on the command, such as `--mode guarded`;
2. the repo's table in the file;
3. the rest of the file;
4. the default.

A **repo table** starts with the repo's full path, and can hold any key below except `[rex]`, `[notifications]`, `[ui]`, and `[paths] state_dir`:

```toml
[limits]
live_agents = 5

[repo."/Users/ana/code/shop".limits]
live_agents = 8
```

Here `shop` may have 8 live [agents](appendix-a-glossary.md#ext-agent), and other repos 5.

- A change applies to the next command. Some keys act when something starts, as their tables say.
- Times are text with a unit: `"2s"`, `"10m"`, `"1h"`, `"21d"`.
- `~` in a path means your home folder.
- An unknown key is a warning. A value of the wrong kind stops the command with [exit code](appendix-a-glossary.md#ext-exit-code) 2 and names the line.
- [Hooks](appendix-a-glossary.md#ext-hook) and the [watcher](appendix-a-glossary.md#watcher) do nothing while the file is broken. They let agents work, and no [base update](appendix-a-glossary.md#base-update) happens until you fix it.
- No [environment variable](appendix-a-glossary.md#ext-environment-variable) changes a setting.

## Why there is no repo file

A file inside the repo could be edited by an [agent](appendix-a-glossary.md#ext-agent). Some settings are commands: `[done] check` and the [gate checks](appendix-a-glossary.md#check) run outside any agent's [sandbox](appendix-a-glossary.md#ext-sandbox), as you. An agent that could change them could run anything. So only the user file counts.

This has a limit. An agent whose [permission setting](appendix-a-glossary.md#permission-setting) is `unchecked` can edit the user file too. That is part of what `unchecked` means. [Limits](04-authority.md#limits) has more.

## Defaults and limits

| Key                      | Type   | Default         | Meaning                                                                                                                        |
| ------------------------ | ------ | --------------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `[defaults] mode`        | text   | `"autonomous"`  | Mode of a new [root thread](appendix-a-glossary.md#root-thread): `autonomous` or `guarded`                                     |
| `[defaults] permissions` | text   | `""`            | [Permission setting](appendix-a-glossary.md#permission-setting) of a new root thread: `ask` or `reviewed`                      |
| `[defaults] harness`     | text   | `"claude-code"` | The [harness](appendix-a-glossary.md#harness): `claude-code` or `codex`                                                        |
| `[limits] live_agents`   | number | `5`             | The [agent cap](appendix-a-glossary.md#agent-cap): how many [agents](appendix-a-glossary.md#ext-agent) may be live in one repo |

- With `permissions = ""`, an [autonomous](appendix-a-glossary.md#autonomous) [thread](appendix-a-glossary.md#thread) starts `reviewed` and a [guarded](appendix-a-glossary.md#guarded) thread starts `ask`.
- `unchecked` cannot be a default. The [owner](appendix-a-glossary.md#owner) must name it for one thread, with [`kk new --permissions unchecked`](09-commands.md#kk-new).
- A [child](appendix-a-glossary.md#parent-thread) takes its parent's mode and permission setting. See [Modes](04-authority.md#modes).
- Agents in [`proposed`](appendix-a-glossary.md#proposed) and `arrived` threads do not count. A thread sent back by a failed check may put the repo over the cap; kiki then starts no agent until it is under. See [The agent cap](04-authority.md#the-agent-cap).

## Finishing and updating

| Key                     | Type   | Default  | Meaning                                                                                                    |
| ----------------------- | ------ | -------- | ---------------------------------------------------------------------------------------------------------- |
| `[done] check`          | text   | `""`     | Command that [`kk done`](09-commands.md#kk-done) runs first. Empty means none                              |
| `[done] check_timeout`  | time   | `"5m"`   | How long that command may run                                                                              |
| `[done] ask_attempts`   | number | `1`      | Times per prompt that kiki asks an [agent](appendix-a-glossary.md#ext-agent) to finish its work            |
| `[done] ask_timeout`    | time   | `"10m"`  | How long kiki waits after asking before it shows `unfinished`                                              |
| `[update] quiet_period` | time   | `"2s"`   | How long a [workspace](appendix-a-glossary.md#workspace) must be unchanged before an idle agent is updated |
| `[update] trunk`        | text   | `"idle"` | When [trunk updates](appendix-a-glossary.md#base-update) may happen: `idle` or `boundary`                  |

- A command runs with `sh -c` in the [thread](appendix-a-glossary.md#thread)'s workspace.
- `ask_attempts` may be 0 to 7. [Claude Code](appendix-a-glossary.md#claude-code) stops continuing a turn after 8 times (documented, not yet tested).
- `boundary` lets a trunk update happen between [tool batches](appendix-a-glossary.md#ext-tool-call) too. [Trunk](05-cascade.md#trunk) explains why `idle` is the default, and [Safe moments](05-cascade.md#safe-moments) lists the rest.
- [Finishing work](03-threads.md#finishing-work) says when kiki asks. [Helpers](appendix-a-glossary.md#helper) are always asked.

## Notes and wakes

| Key                    | Type   | Default | Meaning                                                                                                                             |
| ---------------------- | ------ | ------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `[deliver] attempts`   | number | `3`     | Times a [note](appendix-a-glossary.md#note) is given before kiki tells you instead                                                  |
| `[wake] attempts`      | number | `3`     | Times kiki tries to [wake](appendix-a-glossary.md#wake) an [agent](appendix-a-glossary.md#ext-agent)                                |
| `[wake] timeout`       | time   | `"60s"` | How long one try may take to show a new turn                                                                                        |
| `[wake] restart_after` | time   | `"10m"` | How long a restart waits while [Rex.app](appendix-a-glossary.md#rex-app) shows that [terminal](appendix-a-glossary.md#ext-terminal) |

A restart ends the idle [harness](appendix-a-glossary.md#harness) and resumes its conversation with the message. A draft in its [prompt](appendix-a-glossary.md#ext-prompt) box is lost, so kiki waits while you may be typing. [Notes](05-cascade.md#notes) and [Starting a turn](13-architecture/harness-adapter.md#starting-a-turn) own the rules.

## Gates

[Gates](appendix-a-glossary.md#gate) run before work [arrives](appendix-a-glossary.md#arrive). `[arrive.parent]` is for a [fold](appendix-a-glossary.md#fold) and `[arrive.trunk]` for [landing](appendix-a-glossary.md#land). Both have the same keys.

| Key              | Type         | Default  | Meaning                                                                                                                     |
| ---------------- | ------------ | -------- | --------------------------------------------------------------------------------------------------------------------------- |
| `checks`         | list of text | `[]`     | [Check commands](appendix-a-glossary.md#check), run in order with `sh -c`                                                   |
| `approval`       | text         | `"none"` | `none`, `human`, or `pr`. In [v1](appendix-a-glossary.md#v1), `pr` works only for [trunk](appendix-a-glossary.md#ext-trunk) |
| `check_attempts` | number       | `2`      | Times a failed check goes back to the [agent](appendix-a-glossary.md#ext-agent), and kiki proposes again, before `blocked`  |
| `check_timeout`  | time         | `"10m"`  | How long each check may run                                                                                                 |
| `setup`          | text         | `""`     | Command run before the checks in their [workspace](appendix-a-glossary.md#workspace), such as `npm ci`                      |
| `in_place`       | true/false   | `false`  | Run checks in the [thread](appendix-a-glossary.md#thread)'s own workspace while it is idle                                  |

With these defaults nothing runs before a fold. For trunk, they mean that you land the work yourself with [jj](appendix-a-glossary.md#ext-jj) or [`gh`](appendix-a-glossary.md#ext-gh), and kiki notices. If you set trunk checks or `human` [approval](appendix-a-glossary.md#approval), they run when you close a [root thread](appendix-a-glossary.md#root-thread). Its [revisions](appendix-a-glossary.md#ext-revision) and [bookmark](appendix-a-glossary.md#bookmark) then wait for you to land. With `pr`, closing it opens a [pull request](appendix-a-glossary.md#ext-pull-request).

Here an agent's review is just another check:

```toml
[repo."/Users/ana/code/shop".arrive.parent]
checks   = ["cargo test", "codex review"]
approval = "human"
```

Checks run in the background, and [catch-up](appendix-a-glossary.md#catch-up) collects their results. A check that vanishes without a result is run again. After 3 such tries it counts as one failed attempt. Checks run code that agents wrote, outside their [sandbox](appendix-a-glossary.md#ext-sandbox), with your permissions. [Checks](07-publishing.md#checks) and [Approval](07-publishing.md#approval) own the rules.

## Cleanup

| Key                       | Type   | Default | Meaning                                                                                                             |
| ------------------------- | ------ | ------- | ------------------------------------------------------------------------------------------------------------------- |
| `[cleanup] after_landing` | time   | `"1h"`  | How long kiki waits after a [landing](appendix-a-glossary.md#land) before [cleanup](appendix-a-glossary.md#cleanup) |
| `[cleanup] stale_after`   | time   | `"21d"` | How long an unlanded [thread](appendix-a-glossary.md#thread) stays untouched before it is listed as `stale`         |
| `[cleanup] trash_days`    | number | `7`     | Days a folder stays in the [trash](appendix-a-glossary.md#trash), at least 1                                        |

- Kiki never empties the trash early, even when the disk is low.
- An entry that changed after cleanup is not deleted by age.
- A `stale` thread is only listed, never cleaned up.
- Ignored files, such as `.env`, go to the trash with their folder and are deleted with it.
- Cleanup refuses while a thread has files that [jj](appendix-a-glossary.md#ext-jj) neither saved nor ignores.

See [Cleanup and trash](03-threads.md#cleanup-and-trash).

## GitHub

| Key               | Type       | Default | Meaning                                                                                                                             |
| ----------------- | ---------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `[github] prs`    | true/false | `false` | Allow kiki to push a [bookmark](appendix-a-glossary.md#bookmark) and open a [pull request](appendix-a-glossary.md#ext-pull-request) |
| `[github] lookup` | true/false | `true`  | Allow one read-only [`gh`](appendix-a-glossary.md#ext-gh) question: was this pushed work merged?                                    |

The lookup is the one network call that is on by default. It is read-only, and kiki makes it only for a [thread](appendix-a-glossary.md#thread) whose bookmark was already pushed. With both keys `false`, kiki never contacts GitHub. [What kiki sends to GitHub](07-publishing.md#what-kiki-sends-to-github) has the full list.

`approval = "pr"` in `[arrive.trunk]` has no effect unless `prs = true`; [`kk config show`](09-commands.md#kk-config) says so. [Agents](appendix-a-glossary.md#ext-agent) can turn neither on.

## Harnesses

| Key                              | Type         | Default       | Meaning                                                                                                                                          |
| -------------------------------- | ------------ | ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| `[harness.claude-code] bin`      | text         | `"claude"`    | [Claude Code](appendix-a-glossary.md#claude-code)'s program: a name on [`PATH`](appendix-a-glossary.md#ext-environment-variable), or a full path |
| `[harness.claude-code] args`     | list of text | `[]`          | Extra arguments for it                                                                                                                           |
| `[harness.claude-code] accounts` | list of text | `["default"]` | The [accounts](appendix-a-glossary.md#account) that Claude Code [threads](appendix-a-glossary.md#thread) may run under                           |
| `[harness.codex] bin`            | text         | `"codex"`     | [Codex](appendix-a-glossary.md#codex)'s program: a name on `PATH`, or a full path                                                                |
| `[harness.codex] args`           | list of text | `[]`          | Extra arguments for it                                                                                                                           |
| `[harness.codex] accounts`       | list of text | `["default"]` | The accounts that Codex threads may run under                                                                                                    |

They apply at the next launch, for example [`kk restart`](09-commands.md#kk-restart). Do not set a permission mode in `args`. Kiki refuses arguments that it knows set one, so that `unchecked` cannot become a default by the back door.

## Accounts

[Accounts](13-architecture/harness-adapter.md#accounts) owns the rules for this section ([D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md)). They rely on [harness](appendix-a-glossary.md#harness) behavior that is not yet tested.

An [account](appendix-a-glossary.md#account) is one login to a harness's service. `accounts` in a [harness table](#harnesses) lists the ones that its [threads](appendix-a-glossary.md#thread) may run under:

```toml
[harness.claude-code]
accounts = ["default", "second"]
```

- `default` is the harness's own folder, such as `~/.claude`. Every other name gets an [account folder](appendix-a-glossary.md#account-folder) that kiki makes inside [`state_dir`](#paths).
- A name is yours to choose. It may hold lowercase letters, digits, and `-`. Kiki treats all listed accounts as equal.
- Listing accounts together says that they are all yours, and that a conversation may move between them.
- The list says nothing about logins. Sign in on each Mac with [`kk account login`](09-commands.md#kk-account). An account that is not signed in here is skipped.
- Taking a name off the list makes kiki stop using it. Kiki deletes neither the folder nor the login.
- Each [Codex](appendix-a-glossary.md#codex) account, `default` included, needs kiki's hooks trusted once on each Mac, with [`kk account trust`](09-commands.md#kk-account). [Hook trust](13-architecture/harness-adapter.md#hook-trust) says why.

| Key                      | Type | Default  | Meaning                                                                                                                                               |
| ------------------------ | ---- | -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `[accounts] handoff`     | text | `"auto"` | What kiki does when an account reaches its [usage limit](appendix-a-glossary.md#ext-usage-limit): `auto` moves the thread, and `offer` only tells you |
| `[accounts] limited_for` | time | `"5h"`   | How long kiki keeps new work away from an account after it saw a limit there                                                                          |

[At a usage limit](13-architecture/harness-adapter.md#at-a-usage-limit) explains both. With one account listed, there is nowhere to move a thread, and `handoff` changes nothing.

## Rex

| Key         | Type | Default                   | Meaning                                                                                         |
| ----------- | ---- | ------------------------- | ----------------------------------------------------------------------------------------------- |
| `[rex] bin` | text | `"rex"`                   | The program that starts the [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) |
| `[rex] app` | text | `"/Applications/Rex.app"` | The app that [`kk switch`](09-commands.md#kk-switch) opens                                      |

If `rex` is not on [`PATH`](appendix-a-glossary.md#ext-environment-variable), kiki looks for the copy inside the app. `bin` applies the next time the server starts. Kiki never stops a running server to apply a change, because that would end every [agent](appendix-a-glossary.md#ext-agent). [The dedicated server](13-architecture/terminal-runtime.md#the-dedicated-server) has the fixed start options and the generated [Rex](appendix-a-glossary.md#rex) config.

## Notifications

`[notifications]` says how kiki tells you about [attention events](appendix-a-glossary.md#attention-event). [Attention events](12-observability.md#attention-events) explains each one.

| Key                                               | Type         | Default   | Meaning                                                                                                                        |
| ------------------------------------------------- | ------------ | --------- | ------------------------------------------------------------------------------------------------------------------------------ |
| `provider`                                        | text         | `"macos"` | `macos`, `command`, or `off`                                                                                                   |
| `command`                                         | list of text | `[]`      | Program and arguments, used when `provider = "command"`                                                                        |
| `agent_blocked`                                   | level        | `"loud"`  | The [agent](appendix-a-glossary.md#ext-agent) waits on a permission prompt, or its turn ended `blocked`                        |
| `agent_crashed`                                   | level        | `"loud"`  | The [harness](appendix-a-glossary.md#harness) [process](appendix-a-glossary.md#ext-process) is gone                            |
| [`conflicted`](appendix-a-glossary.md#conflicted) | level        | `"loud"`  | An update left [conflicts](appendix-a-glossary.md#ext-conflict)                                                                |
| [`recovery`](appendix-a-glossary.md#recovery)     | level        | `"loud"`  | An update could not prove that every edit was kept                                                                             |
| [`diverged`](appendix-a-glossary.md#diverged)     | level        | `"loud"`  | The [thread](appendix-a-glossary.md#thread)'s [revisions](appendix-a-glossary.md#ext-revision) are not one straight chain      |
| `gate_failed`                                     | level        | `"loud"`  | [A check](appendix-a-glossary.md#check) failed for the last time                                                               |
| `approval_wanted`                                 | level        | `"loud"`  | [Proposed](appendix-a-glossary.md#proposed) work waits for you                                                                 |
| `delivery_failed`                                 | level        | `"loud"`  | Every try to give a [note](appendix-a-glossary.md#note) or to [wake](appendix-a-glossary.md#wake) an agent was used            |
| `trash_disk_low`                                  | level        | `"loud"`  | The disk that holds the [trash](appendix-a-glossary.md#trash) is nearly full                                                   |
| `trash_late_edit`                                 | level        | `"loud"`  | A folder in the trash changed after [cleanup](appendix-a-glossary.md#cleanup)                                                  |
| `operation_stuck`                                 | level        | `"loud"`  | An interrupted action can be neither finished nor undone                                                                       |
| `rex_server_bad`                                  | level        | `"loud"`  | The [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server) is not usable                                          |
| `rex_restarted`                                   | level        | `"loud"`  | The [Rex](appendix-a-glossary.md#rex) server restarted, so its agents stopped                                                  |
| `updates_in_place`                                | level        | `"loud"`  | A repo's updates [move files in place](05-cascade.md#when-the-disk-cannot-clone), because its disk cannot clone                |
| `usage_limit`                                     | level        | `"loud"`  | An [account](appendix-a-glossary.md#account) reached its usage limit, and kiki did not move the thread                         |
| [`landed`](appendix-a-glossary.md#land)           | level        | `"soft"`  | Work landed and was cleaned up                                                                                                 |
| `children_stopped`                                | level        | `"soft"`  | No [helper](appendix-a-glossary.md#helper) of a [parent](appendix-a-glossary.md#parent-thread) is running or proposed any more |
| `base_change_undone`                              | level        | `"soft"`  | Finished work undoes the last [base update](appendix-a-glossary.md#base-update) in some files, on purpose                      |
| `subagent_assumed_ended`                          | level        | `"soft"`  | Kiki counted a [subagent](appendix-a-glossary.md#ext-subagent) that was quiet for 30 minutes as gone                           |
| `handed_off`                                      | level        | `"soft"`  | Kiki moved a thread to another account after a usage limit                                                                     |

| Level    | What you get                 |
| -------- | ---------------------------- |
| `loud`   | A notification with a sound  |
| `soft`   | A notification with no sound |
| `silent` | No notification              |

A level changes only the notification. The [attention list](appendix-a-glossary.md#attention-list), [`kk ls`](09-commands.md#kk-ls), and [`kk events`](09-commands.md#kk-events) show the same things at every level. [Notifications](12-observability.md#notifications) says how each provider works.

## Paths

| Key                       | Type | Default                 | Meaning                                                                                                                                 |
| ------------------------- | ---- | ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `[paths] state_dir`       | path | `"~/.local/share/kiki"` | Kiki's database, [locks](appendix-a-glossary.md#ext-lock), [recovery copies](appendix-a-glossary.md#recovery-copy), and generated files |
| `[paths] workspaces_root` | path | `""`                    | Folder for new [workspaces](appendix-a-glossary.md#workspace). Empty means next to the repo                                             |
| `[paths] trash_dir`       | path | `""`                    | Where [cleanup](appendix-a-glossary.md#cleanup) puts folders. Empty means `trash` inside `state_dir`                                    |

- The workspace of [thread](appendix-a-glossary.md#thread) `cart` in `~/code/shop` is `~/code/shop-kiki-cart`. With `workspaces_root = "~/kiki"` it is `~/kiki/shop-kiki-cart`. The last part is the thread's [slug](appendix-a-glossary.md#slug). If the path is taken, the folder gets a short suffix.
- A change to `workspaces_root` affects new threads only.
- The [trash](appendix-a-glossary.md#trash) must be on the same disk as the workspaces, because kiki only renames folders. If it is not, cleanup refuses. Set `trash_dir` for a repo on another disk.
- Change `state_dir` only with no open threads. Kiki does not move what is in the old folder.

## Interface

| Key          | Type | Default       | Meaning                                                                                           |
| ------------ | ---- | ------------- | ------------------------------------------------------------------------------------------------- |
| `[ui] theme` | text | `"soft-dark"` | Colors of the [TUI](appendix-a-glossary.md#kk-tui): `soft-dark`, `soft-light`, or `high-contrast` |

[Rex.app](appendix-a-glossary.md#rex-app) draws the [terminals](appendix-a-glossary.md#ext-terminal) and has its own settings. Setting [`NO_COLOR`](https://no-color.org/) turns off color in the TUI and in command output.

## Full example

This file holds every key with its default value. It does the same as no file.

```toml
[defaults]
mode        = "autonomous"
permissions = ""            # reviewed if autonomous, ask if guarded
harness     = "claude-code"

[limits]
live_agents = 5

[done]
check         = ""
check_timeout = "5m"
ask_attempts  = 1
ask_timeout   = "10m"

[update]
quiet_period = "2s"
trunk        = "idle"

[deliver]
attempts = 3

[wake]
attempts      = 3
timeout       = "60s"
restart_after = "10m"

[arrive.parent]
checks         = []
approval       = "none"
check_attempts = 2
check_timeout  = "10m"
setup          = ""
in_place       = false

[arrive.trunk]
checks         = []
approval       = "none"
check_attempts = 2
check_timeout  = "10m"
setup          = ""
in_place       = false

[cleanup]
after_landing = "1h"
stale_after   = "21d"
trash_days    = 7

[github]
prs    = false
lookup = true

[harness.claude-code]
bin      = "claude"
args     = []
accounts = ["default"]

[harness.codex]
bin      = "codex"
args     = []
accounts = ["default"]

[accounts]
handoff     = "auto"
limited_for = "5h"

[rex]
bin = "rex"
app = "/Applications/Rex.app"

[notifications]
provider               = "macos"
command                = []
agent_blocked          = "loud"
agent_crashed          = "loud"
conflicted             = "loud"
recovery               = "loud"
diverged               = "loud"
gate_failed            = "loud"
approval_wanted        = "loud"
delivery_failed        = "loud"
trash_disk_low         = "loud"
trash_late_edit        = "loud"
operation_stuck        = "loud"
rex_server_bad         = "loud"
rex_restarted          = "loud"
updates_in_place       = "loud"
usage_limit            = "loud"
landed                 = "soft"
children_stopped       = "soft"
handed_off             = "soft"
subagent_assumed_ended = "soft"
base_change_undone     = "soft"

[paths]
state_dir       = "~/.local/share/kiki"
workspaces_root = ""        # next to the repo
trash_dir       = ""        # trash inside state_dir

[ui]
theme = "soft-dark"

# A repo table changes values for one repo. This one is empty.
[repo."/Users/ana/code/shop"]
```
