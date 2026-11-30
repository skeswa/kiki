# Configuration

Configuration is how you change kiki's settings. It is written in [TOML](https://toml.io/), a plain-text settings format. Settings can come from several sources. For each key, the highest-priority source that sets it determines the value.

Configuration inspection must show each effective value and the source that set it. This lets users trace an unexpected setting.

The [acceptance slice](appendix-a-glossary.md#acceptance-slice) is the part of kiki that v1 needs to be accepted. It implements only the layers and keys needed to:

- run the [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>) (kiki's background program, [`kkd`](appendix-a-glossary.md#kkd));
- select a [harness](appendix-a-glossary.md#harness) (the coding-agent program kiki runs in a [thread](appendix-a-glossary.md#thread));
- locate the terminal runtime;
- place state and [workspaces](appendix-a-glossary.md#workspace);
- deliver critical notifications;
- approve operations when no human is present, through the [automation policy](appendix-a-glossary.md#automation-policy). This is part of running kiki [headless](appendix-a-glossary.md#headless): with no UI attached and with no person at the keyboard.

The full layering and the feature-specific sections below are staged according to the sole scope ledger in [Orientation](01-orientation.md).

## Precedence

Precedence is the order in which layers win. From lowest to highest:

1. hardcoded defaults
2. user config: `~/.config/kiki/config.toml`
3. repo-local config: `~/.config/kiki/repos/<repo_id>/config.toml` (it lives outside the repository, so it is never committed)
4. `KIKI_*` environment
5. [CLI](appendix-a-glossary.md#ext-cli) flags

"`KIKI_*` environment" means [environment variables](https://en.wikipedia.org/wiki/Environment_variable) whose names start with `KIKI_`. The exact forms are:

- **Environment variable:** `KIKI_<SECTION>_<KEY>`, in upper case. For example, `KIKI_AGENT_DEFAULT_HARNESS=codex` sets `[agent] default_harness`.
- **CLI flag:** `--config section.key=value`. For example, `--config agent.default_harness=codex`.

### Keys that only the user config file can set

Some keys count only when they are in the user config file. There are two groups.

- **Keys that are [structural](#structural-keys) to the [daemon](appendix-a-glossary.md#ext-daemon):** every key in `[terminal]`, and [`[paths] rex_dir`](#path-keys). They shape the one [terminal server](appendix-a-glossary.md#dedicated-rex-server) that [`kkd`](appendix-a-glossary.md#kkd) runs for the user, and `kkd` does not run inside anyone's terminal.
- **Keys that grant authority or run a program:** the whole `[automation]` section, and `[notifications] command`.
  - `[automation]` holds the rules that let kiki approve an operation with no human present. See [Automation keys](#automation-keys).
  - `[notifications] command` names a program that `kkd` runs. See [The `command` provider](#the-command-provider).
  - A repository, a [thread](appendix-a-glossary.md#thread), or the terminal that happened to run [`kk`](appendix-a-glossary.md#kk) must not be able to set either one.

For these keys, only the user config file counts. The environment and the flags of the terminal that invoked `kk` are ignored for them, with a warning. Repo-local config is ignored for them too. So are the two v1.x layers described next, repo-shared config and per-thread config.

Being in the user config file is not enough for `[automation]`. The section does nothing until it is activated. See [The file does nothing until it is activated](#the-file-does-nothing-until-it-is-activated).

Those five layers are the acceptance-slice precedence. v1.x ([later polish](appendix-a-glossary.md#v1-x-polish)) inserts two more layers:

- repo-shared committed config (`<repo>/.kiki.toml`), below user config;
- [per-thread](13-architecture/schema.md#publishing-config-credentials-and-approvals) [SQLite](https://www.sqlite.org/) config, above repo-local config.

Adding those layers must not change the relative order of the acceptance layers.

## Commands

The [acceptance slice](appendix-a-glossary.md#acceptance-slice) supports:

- `get`
- `show`

[`kk config get <key>`](09-commands.md#kk-config) reports both the effective value and the layer it came from.

`kk config show` prints the whole merged configuration. Beside each value it names the layer the value came from.

`set`, `unset`, and `edit` ship with the [v1.x](appendix-a-glossary.md#v1-x-polish) full-layering surface. Until then, users edit the user or repo-local [TOML](appendix-a-glossary.md#ext-toml) file directly and use `show` to verify the result.

An unknown key causes a warning, not an error. The `[automation]` section is stricter; see [Rule keys](#rule-keys).

## Structural keys

A changed setting does not always apply right away. This section says when each kind of key takes effect.

- **Structural keys** require a [daemon](appendix-a-glossary.md#ext-daemon) restart. Examples are the daemon [socket](appendix-a-glossary.md#ext-unix-socket) and the [state-database paths](#path-keys).
- **Terminal-server keys** are structural too, but a daemon restart is not enough to apply them. They are `[terminal] rex_bin` and `[paths] rex_dir`. If one changes while a [server instance](appendix-a-glossary.md#server-instance) is open, [`kkd`](appendix-a-glossary.md#kkd) does not start a second server. It keeps the old one, reports that a change is pending, and requires the approved [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan (`kk repair --server`). See [Terminal keys](#terminal-keys).
- **The default [harness](appendix-a-glossary.md#harness)** takes effect at the next [`kk new`](09-commands.md#kk-new). It does not restart live [threads](appendix-a-glossary.md#thread).
- **`workspaces_root`** applies to the next `kk new`. Existing [workspaces](appendix-a-glossary.md#workspace) stay where they are.
- **`[timeouts]` keys and `[cascade] delivery_attempts`** reload live. A new value applies to the next wait that starts.
- **`[automation]`** never reloads. Not even a daemon restart applies an edit. A changed section takes effect only when [`kk automation apply`](09-commands.md#kk-automation-apply) activates it. See [Automation keys](#automation-keys).
- **Cosmetic keys** may hot-reload: the change applies immediately.
- **Some keys** take effect at the next thread-lifecycle event (`kk new` or [`kk reopen`](09-commands.md#kk-reopen)) rather than hot-reloading or requiring a daemon restart.
- **Deferred UI keys** may instead take effect at the next [overlay](appendix-a-glossary.md#overlay-tui) open.

Keys that wait for a lifecycle event or an overlay open are not reapplied retroactively to live [terminal groups](appendix-a-glossary.md#terminal-group) or [incarnations](appendix-a-glossary.md#incarnation). A terminal group is the set of terminals that belongs to one thread. An incarnation is one running lifetime of a thread's [agent](appendix-a-glossary.md#ext-agent).

Configuration is deserialized (read from text) into strongly typed [Rust](https://www.rust-lang.org/) structs (records whose fields each have a fixed kind of value). Each field declares its reload behavior as `hot`, `lifecycle`, or `restart`. The daemon uses that metadata to decide what happens when a value changes:

- apply it immediately;
- wait for the next lifecycle event; or
- warn and name the required restart.

Values merge across layers in one of two ways:

- Map-like config values merge by key across layers.
- List-like values replace as a unit, unless a later chapter explicitly gives that key append semantics (new items are added to the old list).

## Sections

A [TOML](appendix-a-glossary.md#ext-toml) file groups keys into named sections, written in square brackets.

Acceptance-slice sections:

- `[agent]`: the default [harness](appendix-a-glossary.md#harness) and harness-specific args.
  - The key is `default_harness = "claude-code" | "codex"`, initially `claude-code`. These name [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) and [Codex](https://github.com/openai/codex).
  - Set `[agent.args] codex` to a list of arguments, one string per argument. For example, in `~/.config/kiki/config.toml`:

    ```toml
    [agent.args]
    codex = ["--ask-for-approval", "never", "--sandbox", "workspace-write"]
    ```

    This asks Codex to return a failure when a command needs extra permission. Set the list before creating the [thread](appendix-a-glossary.md#thread). The creation plan displays the effective settings, and its [digest](appendix-a-glossary.md#ext-hash) covers the ordered list. Kiki records those approved launch arguments with the thread and uses them on reopen and replacement. A repeated [`--harness-arg`](09-commands.md#kk-new) supplies a replacement list for that launch configuration. The [adapter](appendix-a-glossary.md#ext-adapter) refuses settings that defeat its [hook](appendix-a-glossary.md#ext-hook) [isolation](13-architecture/harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) or conflict with enforced host restrictions before releasing the [launch gate](appendix-a-glossary.md#launch-gate).
- `[notifications]`: per-event `loud | soft | silent` behavior for acceptance-slice [attention events](appendix-a-glossary.md#attention-event), plus `os_provider` (`auto | notify-rust | osascript | command | off`) and `command`.
  - Per-event keys hot-reload.
  - `os_provider` and `command` are worked out at the next notification kiki sends.
  - `command` is the program the `command` provider runs. Only the user config file can set it. The `command` provider ships in Stage 2 of the [build sequence](15-build-sequencing.md).
  - See [Notification keys](#notification-keys) and [Observability](12-observability.md).
- `[automation]`: the rules of the [automation policy](appendix-a-glossary.md#automation-policy). An activated rule can approve an operation in place of a human. Only the user config file can set it, and it does nothing until it is activated. See [Automation keys](#automation-keys).
- `[paths]`: overrides for state, [socket](appendix-a-glossary.md#ext-unix-socket), Rex-server-directory, and [workspace-root paths](#path-keys).
- `[terminal]`: where the [Rex](appendix-a-glossary.md#rex) executable is. Rex is the [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer) that hosts kiki's terminals. See [Terminal keys](#terminal-keys).
- `[timeouts]`: how long kiki waits at each step that has a time limit. See [Timeout keys](#timeout-keys).
- `[cascade]`: `delivery_attempts`, the limit on delivery retries. See [Timeout keys](#timeout-keys).

Deferred [v1.x](appendix-a-glossary.md#v1-x-polish) sections:

- `[github]`: backend selection (initially `gh`, the [GitHub CLI](https://cli.github.com/)) and, once [polling](appendix-a-glossary.md#ext-polling) ships, poll cadence.
- `[autorename]`: [auto-describe](appendix-a-glossary.md#auto-describe) and [auto-rename](appendix-a-glossary.md#auto-rename) triggers and cadence. The [metadata ledger](08-metadata.md) and execution loop ship together with that feature; they are not foundations that the acceptance slice needs.
- `[ui]`: personal-preference keys for the [kiki client](appendix-a-glossary.md#kiki-client), the [overlay TUI](appendix-a-glossary.md#overlay-tui), the optional [`ui` role pane](appendix-a-glossary.md#ui-role-pane), and the `shell` [role pane](appendix-a-glossary.md#role-pane). The few keys that the acceptance-slice kiki client reads ship with it; see [UI keys](#ui-keys).
- `[reopen]`: `catchup_pairs` (default `10`) controls explicitly requested [`kk reopen --catch-up`](06-transcript.md#reopen-catch-up) text.
- `[ai]`: [provider, model, and credential-source settings](08-metadata.md#provider) for provider-backed v1.x features.

### Consent is not configuration

[Transcript-egress consent](appendix-a-glossary.md#provider-egress-consent) is your permission to send [transcript](appendix-a-glossary.md#thread-transcript) content to an AI provider. Remembered transcript-egress consent is [durable](appendix-a-glossary.md#ext-durable) privacy state, not a configuration layer.

- It is keyed in the registered repo's [SQLite](appendix-a-glossary.md#ext-sqlite) [database](13-architecture/schema.md#transcript) by [thread](appendix-a-glossary.md#thread), normalized provider identity, purpose (`catch_up | transcript_mcp`), and [disclosure version](06-transcript.md#provider-egress-consent).
- You can inspect it, grant it for [MCP](appendix-a-glossary.md#ext-mcp) (the [Model Context Protocol](https://modelcontextprotocol.io/)), and revoke it through [`kk privacy consent`](09-commands.md#kk-privacy-consent).
- No plain configuration key can grant it. That holds for every layer: the user config file, repo-local config, committed [TOML](appendix-a-glossary.md#ext-toml), the environment, and [CLI](appendix-a-glossary.md#ext-cli) flags. MCP cannot grant it, and neither can a generic operational approval.
- A grant comes from one of two places:
  - the enrolled foreground presenter, after the provider-specific disclosure. (The presenter is the [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter): the enrolled local program that shows a plan to a person at the keyboard and collects the answer.)
  - an activated [automation policy](appendix-a-glossary.md#automation-policy) rule that names both the purpose and the provider.

The second path exists so that a machine with no human can still use a provider-backed feature. It is deliberately narrow:

- The rule must list the operation as `consent:<purpose>`, for example `consent:catch_up`. A `*` in `operations` never matches a consent operation.
- The rule must also carry `providers`, a list of normalized provider identities. A consent rule without `providers` is invalid. There is no `*` for providers.
- The [canonical](appendix-a-glossary.md#ext-canonical) rule (the rule in one standard form) shown at activation includes the current disclosure version. A disclosure change requires the operator to apply the rule again. Writing it in the file grants nothing. See [The file does nothing until it is activated](#the-file-does-nothing-until-it-is-activated).
- The rule stands in for the human's confirmation of that one grant. The grant is still recorded in the repo database under the same key, and `kk privacy consent` can still inspect and revoke it.

Consent rules ship with the provider-backed features they gate, which are [v1.x](appendix-a-glossary.md#v1-x-polish). [Automation keys](#automation-keys) owns the rule [schema](appendix-a-glossary.md#ext-schema).

## Notification keys

`[notifications]` holds one key per [attention event](appendix-a-glossary.md#attention-event). Each key takes a level: `loud`, `soft`, or `silent`. It also holds two transport keys, `os_provider` and `command`. This chapter owns the key names and what each level does. [Observability](12-observability.md#attention-events) describes the events themselves.

### What each level does

kiki has four places to show an event. A level decides which of them it uses.

| Level    | OS notification                                 | Notification command                 | Toast | Status mark |
| -------- | ----------------------------------------------- | ------------------------------------ | ----- | ----------- |
| `loud`   | yes, unless `os_provider` is `command` or `off` | only when `os_provider` is `command` | yes   | yes         |
| `soft`   | no                                              | no                                   | yes   | yes         |
| `silent` | no                                              | no                                   | no    | yes         |

In this table, "`os_provider` is" means the value after `auto` has been resolved. See [Transport keys](#transport-keys).

- **OS notification and notification command** are the two forms of the configured transport, `os_provider`. At most one of them is used for a `loud` event: the OS notification on a desktop by default, or the notification command when `os_provider = "command"`. With `os_provider = "off"`, neither is sent.
- **Toast** is kiki's own [toast](appendix-a-glossary.md#toast). Every attached [kiki client](appendix-a-glossary.md#kiki-client) draws one, and so does an open [overlay](appendix-a-glossary.md#overlay-tui) once the overlay ships. A toast reaches nobody when no client is attached, and kiki does not keep it for a client that attaches later. kiki sends no toast to [Rex](appendix-a-glossary.md#rex), which has no toast [API](appendix-a-glossary.md#ext-api).
- **Status mark** is the event's [durable](appendix-a-glossary.md#ext-durable) state, shown by `kk ls`, `kk status`, `kk events`, and the [thread sidebar](appendix-a-glossary.md#thread-sidebar). No level turns it off. A level changes how hard kiki tries to get your attention; it never hides state.

### Transport keys

| Key           | Type            | Default | Who can set it                 |
| ------------- | --------------- | ------- | ------------------------------ |
| `os_provider` | string          | `auto`  | any layer                      |
| `command`     | list of strings | empty   | the user config file, and only |

`os_provider` takes `auto`, `notify-rust`, `osascript`, `command`, or `off`. [Observability](12-observability.md#choosing-a-provider) describes each provider.

`auto` picks a provider each time kiki sends a notification. The choice depends on whether the host has a desktop session. A desktop session is a logged-in graphical session where the operating system can draw a notification. A server reached only over [SSH](appendix-a-glossary.md#ext-ssh), a container, and a [CI](appendix-a-glossary.md#ext-ci) runner have none.

| Host                 | `command` is set | `auto` resolves to |
| -------------------- | ---------------- | ------------------ |
| Linux with a desktop | either           | `notify-rust`      |
| macOS with a desktop | either           | `osascript`        |
| no desktop session   | yes              | `command`          |
| no desktop session   | no               | `off`              |

### The `command` provider

The `command` provider hands each `loud` event to a program you choose. It is how a host with no desktop and no attached client tells something outside kiki that a [thread](appendix-a-glossary.md#thread) needs attention. That could be a chat [webhook](appendix-a-glossary.md#ext-webhook) (a web address that accepts messages), a pager, or a log collector. It ships in Stage 2 of the [build sequence](15-build-sequencing.md).

```toml
[notifications]
os_provider = "command"
command     = ["/usr/local/bin/kiki-notify", "--channel", "builds"]
```

- `command` is a list. The first item is the program and the rest are its [arguments](appendix-a-glossary.md#ext-argv). Give the program's full path. [`kkd`](appendix-a-glossary.md#kkd) runs the program directly, not through a [shell](appendix-a-glossary.md#ext-shell).
- `kkd` runs it once for each `loud` event. It writes the event to the program's [standard input](appendix-a-glossary.md#ext-standard-streams) as one [JSON](appendix-a-glossary.md#ext-json) object. This is the same object that [`kk events --json`](09-commands.md#kk-events) prints for that event.
- `kkd` waits for the program for a short time, the [`notification_command`](#timeout-keys) [timeout](appendix-a-glossary.md#ext-timeout). A program still running then is stopped.
- `kkd` never retries. A program that fails, or that is stopped at the timeout, loses that one notification. It does not lose the event: the status mark and the [event stream](appendix-a-glossary.md#ext-event-stream) still carry it.
- The program runs as you, with the same constructed environment `kkd` gives the terminal server (see [Who starts the server](#who-starts-the-server)). It gets no kiki [credential](appendix-a-glossary.md#ext-credential).
- Only the user config file can set `command`, because the key makes `kkd` run a program. A value from repo-local config, the environment, or `--config` is ignored with a warning. `os_provider` itself may still come from any layer; choosing `command` there runs only the program the user config file named.
- If `os_provider` is `command` and `command` is empty, nothing is sent, and `kk config show` warns.

### Event keys

| Key                   | Event                                                                                                                         | Default  | Tier                                                        |
| --------------------- | ----------------------------------------------------------------------------------------------------------------------------- | -------- | ----------------------------------------------------------- |
| `agent_blocked`       | the [agent](appendix-a-glossary.md#ext-agent) is waiting on a permission prompt                                               | `loud`   | [acceptance slice](appendix-a-glossary.md#acceptance-slice) |
| `agent_crashed`       | the [harness](appendix-a-glossary.md#harness) exited or crashed under a live [launcher](appendix-a-glossary.md#pane-launcher) | `loud`   | acceptance slice                                            |
| `cascade_conflicted`  | a [cascade reconciliation](appendix-a-glossary.md#cascade-reconciliation) exposed textual conflicts                           | `loud`   | acceptance slice                                            |
| `lifecycle_failed`    | a lifecycle operation failed (`CreateFailed`, `CloseFailed`, a failed reopen or restart)                                      | `loud`   | acceptance slice                                            |
| `projection_issue`    | a [projection issue](appendix-a-glossary.md#projection-issue) opened on an active [thread](appendix-a-glossary.md#thread)     | `loud`   | acceptance slice                                            |
| `delivery_exhausted`  | an [intent](appendix-a-glossary.md#sync-intent)'s delivery attempts are [exhausted](appendix-a-glossary.md#exhausted-intent)  | `loud`   | acceptance slice                                            |
| `parent_abandoned`    | a follows parent's head or owned revisions were abandoned locally                                                             | `loud`   | acceptance slice                                            |
| `goal_complete`       | the agent reports its goal complete                                                                                           | `soft`   | acceptance slice                                            |
| `agent_silent`        | the agent has been silent past the silence threshold                                                                          | `silent` | [v1.x](appendix-a-glossary.md#v1-x-polish)                  |
| `parent_merged`       | a follows parent's [pull request](appendix-a-glossary.md#ext-pull-request) merged                                             | `loud`   | v1.x                                                        |
| `pr_check_failed`     | a pull-request check failed                                                                                                   | `loud`   | v1.x                                                        |
| `external_force_push` | an external [force-push](appendix-a-glossary.md#ext-force-push) of the thread's branch was seen                               | `loud`   | v1.x                                                        |
| `metadata_written`    | an [auto-rename](appendix-a-glossary.md#auto-rename) or [auto-describe](appendix-a-glossary.md#auto-describe) write completed | `silent` | v1.x                                                        |

Notes:

- `agent_blocked` depends on the [harness adapter](appendix-a-glossary.md#ext-adapter) proving its [permission-prompt signal](13-architecture/harness-adapter.md#the-permission-prompt-signal). For a harness without that proof, permission-prompt detection is v1.x. A crashed agent still shows `blocked` through `agent_crashed`. See [Observability](12-observability.md#attention-events).
- A closed thread's [`CheckpointAbandoned`](appendix-a-glossary.md#checkpointabandoned) issue does not fire `projection_issue`. It is reported on `kk ls --all` and `kk repair` only.
- `goal_complete` at `soft` is a status mark plus a [toast](appendix-a-glossary.md#toast) in each attached [kiki client](appendix-a-glossary.md#kiki-client). With no client attached, only the status mark shows.
- The acceptance-slice events are the ones in the scope ledger in [Orientation](01-orientation.md#v1-contract). `goal_complete` is also in the slice, as a `soft` status mark with a toast. The others are:
  - a blocked or crashed agent;
  - a [conflicted](appendix-a-glossary.md#ext-conflict) cascade;
  - an exhausted delivery;
  - a followed parent abandoned;
  - a failed lifecycle operation;
  - a projection issue.
- v1.x keys are ignored with a warning until their feature ships. The state behind a v1.x event still shows in `kk ls` and `kk status` where the slice already tracks it.
- The silence threshold for `agent_silent` is a separate deferred key.

## Automation keys

`[automation]` holds the rules of the [automation policy](appendix-a-glossary.md#automation-policy). The policy is how kiki runs with no human present.

Many kiki operations need a one-shot approval before they run. Normally a person gives it: they read the plan in a terminal and confirm it. That is a [`HumanApproval`](appendix-a-glossary.md#human-approval). A policy rule can stand in for that person. When an activated rule allows the exact plan, [`kkd`](appendix-a-glossary.md#kkd) issues a [`PolicyApproval`](appendix-a-glossary.md#policy-approval) and the operation goes ahead without a prompt.

This chapter owns the rule [schema](appendix-a-glossary.md#ext-schema): every key, its allowed values, and its default. [Authority](04-authority.md#automation-policy) owns what a rule means: how `kkd` evaluates it, what a [`PolicyApproval`](04-authority.md#policyapproval) is bound to, and what a policy can never do. [Commands](09-commands.md#kk-automation) owns `kk automation`.

Three facts frame everything below:

- **The default is no policy.** With an empty or absent `[automation]` section, kiki asks a human for every approval, and a caller with no terminal is refused.
- **A rule replaces only the human's confirmation.** Every safety check still runs: the plan, its [digest](appendix-a-glossary.md#ext-hash), the [drift](appendix-a-glossary.md#approval-drift) and expiry checks, the [freeze](appendix-a-glossary.md#freeze), the [holder scan](appendix-a-glossary.md#holder), and the [final proof](appendix-a-glossary.md#final-proof). No rule can make kiki run a plan that those checks refuse.
- **Only the user config file counts.** See [Keys that only the user config file can set](#keys-that-only-the-user-config-file-can-set).

The policy engine and `kk automation` are in the [acceptance slice](appendix-a-glossary.md#acceptance-slice), in Stage 1 of the [build sequence](15-build-sequencing.md). kiki's own [end-to-end tests](appendix-a-glossary.md#ext-end-to-end) need [unattended approvals](04-authority.md#unattended-approval).

### The file does nothing until it is activated

Editing `[automation]` changes nothing by itself. [`kkd`](appendix-a-glossary.md#kkd) never reads the section to decide an approval. It decides from a stored copy, and only one command writes that copy:

1. You edit `[automation]` in `~/.config/kiki/config.toml`.
2. You run [`kk automation apply`](09-commands.md#kk-automation-apply). `kkd` reads the section, puts it in a [canonical](appendix-a-glossary.md#ext-canonical) form (one standard way to write it), and computes a [digest](appendix-a-glossary.md#ext-hash) of it.
3. The activation must be approved in one of two ways:
   - a person confirms it in a foreground terminal, where the enrolled [`ApprovalPresenter`](appendix-a-glossary.md#approvalpresenter) shows the full policy and how it differs from the active one; or
   - the caller passes the [Admin](appendix-a-glossary.md#bootstrap-admin-credential) bootstrap [credential](appendix-a-glossary.md#ext-credential) with `--admin-credential-file <path>`. This is the path for a machine that never has a human.
4. `kkd` stores the activated policy. From then on it evaluates that stored copy and nothing else.

A [`PolicyApproval`](appendix-a-glossary.md#policy-approval) can never approve an activation. A policy cannot widen itself.

[`kk automation status`](09-commands.md#kk-automation-status) shows the active policy and says whether the file now differs from it. [`kk automation revoke`](09-commands.md#kk-automation-revoke) clears the active policy. Revoking only removes authority, so it needs no approval, and any credential of this user may run it.

This step is why an [agent](appendix-a-glossary.md#ext-agent) cannot give itself authority by editing a config file. It is hygiene (a habit that prevents accidents), not a security boundary. Kiki's [processes](appendix-a-glossary.md#ext-process) and the agents all run as the same user. Kiki does not claim to stop a hostile process running as that user. [Authority](04-authority.md#activating-a-policy) owns the full activation contract.

### Rule keys

A policy is a list of rules. Each rule is one `[[automation.rule]]` table. The double brackets are [TOML](appendix-a-glossary.md#ext-toml)'s way of writing one entry of a list. `[automation]` has no other keys.

| Key          | Type            | Allowed values                                                                       | Default                               |
| ------------ | --------------- | ------------------------------------------------------------------------------------ | ------------------------------------- |
| `name`       | string          | any non-empty string, unique among the rules                                         | none; required                        |
| `principals` | list of strings | see [`principals`](#principals)                                                      | none; required                        |
| `repos`      | list of strings | repo ids, [canonical](appendix-a-glossary.md#ext-canonical) repo paths, or `*`       | none; required                        |
| `operations` | list of strings | see [`operations`](#operations)                                                      | none; required                        |
| `accept`     | list of strings | [risk labels](appendix-a-glossary.md#risk-label), or `*`. Used by `allow` rules only | empty: the rule accepts no risk label |
| `effect`     | string          | `allow` or [`require-human`](appendix-a-glossary.md#require-human)                   | none; required                        |
| `providers`  | list of strings | normalized provider identities                                                       | empty; required on a consent rule     |

`name` identifies the rule. It appears in every [audit row](appendix-a-glossary.md#ext-audit-log) the rule produces and in the message [`kk`](appendix-a-glossary.md#kk) prints when the rule approves or refuses a plan.

`repos` says which registered repos the rule covers. A repo id is the [UUID](appendix-a-glossary.md#ext-uuid) that [`kk init`](09-commands.md#kk-init) assigned. A canonical repo path is the repo's real path with [symbolic links](appendix-a-glossary.md#ext-symlink) resolved. `kk init` matches its canonical path or `*` before registration. The user-wide [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan requires `repos = ["*"]` because it can stop [agents](appendix-a-glossary.md#ext-agent) across every repo.

`kk automation apply` checks the whole section before it activates anything. It refuses the policy if a rule lacks a required key, repeats a `name`, uses a value outside the allowed set, or has a key this table does not list. The active policy then stays as it was. This is stricter than the general rule that unknown keys only warn. A mistyped key in a rule about authority must not pass silently.

#### `principals`

A [principal](appendix-a-glossary.md#ext-principal) is who is asking. A rule matches a caller when the caller is at least one of the principals it lists.

| Value               | The caller is…                                                                                                                                          |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `credential:<name>` | a [process](appendix-a-glossary.md#ext-process) that presents the [automation credential](appendix-a-glossary.md#automation-credential) called `<name>` |
| `thread:self`       | a thread-scoped caller, such as a [thread](appendix-a-glossary.md#thread)'s [agent](appendix-a-glossary.md#ext-agent), acting on its own thread         |
| `thread:descendant` | a thread-scoped caller acting on a thread that [follows](appendix-a-glossary.md#follows) its own thread, directly or indirectly                         |
| `thread:any`        | a thread-scoped caller acting on any thread in its repo, or creating a thread there                                                                     |
| `registration`      | a caller that holds only the repo's [registration](appendix-a-glossary.md#registrationscoped) [credential](appendix-a-glossary.md#ext-credential)       |
| `*`                 | any caller at all                                                                                                                                       |

An automation credential is a named credential made for scripts. It is created with [`kk automation credential create <name>`](09-commands.md#kk-automation-credential) and kept in `~/.config/kiki/automation/<name>.cred`. kiki never gives it to an agent. An agent uses its thread credential. Rules can match it through a `thread:` principal or the wildcard `*`.

A `thread:` principal covers any holder of the thread's credential. That is the thread's agent, and it is also a person who runs [`kk`](appendix-a-glossary.md#kk) in that thread's [workspace](appendix-a-glossary.md#workspace). kiki cannot tell the two apart, so a `thread:` rule applies to both.

#### `operations`

An operation is the kind of thing being approved. A rule matches a plan when the plan's operation is in the rule's list.

| Value                                           | Approves…                                                                                                                                                                    |
| ----------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `init`                                          | registering a repo with [`kk init`](09-commands.md#kk-init)                                                                                                                  |
| `new`                                           | creating a [thread](appendix-a-glossary.md#thread) with [`kk new`](09-commands.md#kk-new)                                                                                    |
| `reopen`                                        | [`kk reopen`](09-commands.md#kk-reopen)                                                                                                                                      |
| `close`                                         | [`kk close`](09-commands.md#kk-close)                                                                                                                                        |
| `destroy`                                       | [`kk thread destroy`](09-commands.md#kk-thread-destroy)                                                                                                                      |
| `unregister`                                    | [`kk repo unregister`](09-commands.md#repo-registry)                                                                                                                         |
| `detach`                                        | [`kk thread detach`](09-commands.md#kk-thread-detach), where it needs approval                                                                                               |
| `interrupt`                                     | [`kk thread interrupt`](09-commands.md#kk-thread-interrupt)                                                                                                                  |
| `restart`                                       | [`kk thread restart`](09-commands.md#kk-thread-restart), where it needs approval                                                                                             |
| `publish`                                       | [`kk publish`](09-commands.md#kk-publish) ([v1.x](appendix-a-glossary.md#v1-x-polish))                                                                                       |
| `audit-log`                                     | [`kk audit log`](09-commands.md#kk-audit)                                                                                                                                    |
| `sensitive-read`                                | a read of another thread's [transcript](appendix-a-glossary.md#thread-transcript), diff, [PR](appendix-a-glossary.md#ext-pull-request) comments, or detailed audit arguments |
| `snapshot`                                      | prepare one [workspace](appendix-a-glossary.md#workspace) by [recording its fresh tracked edits](09-commands.md#kk-thread-snapshot) in [jj](appendix-a-glossary.md#ext-jj)   |
| `prompt`                                        | [submit a later user turn](09-commands.md#kk-prompt) to the target’s live [agent](appendix-a-glossary.md#ext-agent)                                                          |
| [`thread-op`](appendix-a-glossary.md#thread-op) | any ordinary change to a thread that needs approval only because the caller is not that thread                                                                               |
| `repair:<plan-name>`                            | one named [repair plan](appendix-a-glossary.md#repair-plan), for example `repair:restart-terminal`                                                                           |
| `repair:*`                                      | every repair plan that has a `repair:` name                                                                                                                                  |
| `consent:<purpose>`                             | a transcript-egress consent grant for one purpose (v1.x). Needs `providers`                                                                                                  |
| `*`                                             | every operation above except `consent:<purpose>`                                                                                                                             |

`publish` and `consent:<purpose>` rules arrive with the features they gate. [Consent is not configuration](#consent-is-not-configuration) explains the consent rule.

`thread-op` is one name for many small changes. A thread may [checkpoint](03-threads.md#the-bookmark-is-a-checkpoint) itself, describe itself, or restart its own [harness](appendix-a-glossary.md#harness) after the harness exited, all with no approval. The same change needs an approval when someone else makes it: a script holding an [automation credential](appendix-a-glossary.md#automation-credential), or another thread. `thread-op` is the operation for that case. For a thread-scoped caller the plan carries the `cross-thread` [risk label](appendix-a-glossary.md#risk-label). For an automation credential it carries no label.

Repair plans follow the same split. `repair:<plan-name>` names a plan that needs an approval whoever applies it, such as [`restart-terminal`](appendix-a-glossary.md#restart-terminal) or [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans). A plan that needs no approval in the thread's own context, such as [`restart-agent`](appendix-a-glossary.md#restart-agent) or [`restore-bookmark`](appendix-a-glossary.md#restore-bookmark), has no `repair:` name. When a caller that is not the thread applies it, the operation is `thread-op`. The [repair table](09-commands.md#every-issue-and-its-plan) in Commands shows which plans need which approval, and [Authority](04-authority.md#the-thread-op-operation) owns the rule.

Policy activation, [credential](appendix-a-glossary.md#ext-credential) creation or rotation, and changes to an existing [daemon](appendix-a-glossary.md#ext-daemon) installation need [Admin](appendix-a-glossary.md#bootstrap-admin-credential) or the [enrolled presenter](appendix-a-glossary.md#approvalpresenter). Only Admin can enroll or recover the presenter. None of these setup actions accepts a [policy approval](appendix-a-glossary.md#policy-approval).

#### `accept`

Some plans carry risk. [`kkd`](appendix-a-glossary.md#kkd) works out the risk of each plan before it asks for approval and attaches a [risk label](appendix-a-glossary.md#risk-label) for each kind. For example, a close that would stop running [processes](appendix-a-glossary.md#ext-process) carries `live-processes`, and a plan that would lose [uncommitted](appendix-a-glossary.md#ext-commit) work carries `work-loss`. [Authority](04-authority.md#risk-labels) owns the closed list of labels and what each one means.

`accept` lists the labels an `allow` rule is willing to take on. An `allow` rule matches a plan only if every label on the plan is in the rule's `accept` list. With `accept` left empty, the rule matches only plans that carry no label.

Only `allow` rules use `accept`. A [`require-human`](appendix-a-glossary.md#require-human) rule ignores it. Such a rule matches on `principals`, `repos`, and `operations`, plus the provider for a consent rule. It applies whatever labels the plan carries.

#### `effect`

`effect` says what a matching rule does.

- `allow`: [`kkd`](appendix-a-glossary.md#kkd) approves the plan with a [`PolicyApproval`](appendix-a-glossary.md#policy-approval).
- [`require-human`](appendix-a-glossary.md#require-human): a person must confirm the plan, as if no policy existed.

When several rules match one plan, `require-human` wins over any `allow`. The order of the rules in the file does not matter. When no rule matches, a person must confirm.

So a plan ends in one of three ways:

| Result                                                                               | What `kk` does                                                                                                                                                                                                          |
| ------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| allowed by a rule                                                                    | prints the plan and "approved by rule `<name>`", then runs it. No prompt. [`--confirm`](09-commands.md#the-policy-path) forces the human prompt anyway                                                                  |
| a human is required, and [`kk`](appendix-a-glossary.md#kk) has a foreground terminal | shows the ordinary approval prompt                                                                                                                                                                                      |
| a human is required, and `kk` has no terminal                                        | refuses with [exit code](09-commands.md#exit-codes) 3. The message names the operation, the plan's [risk labels](appendix-a-glossary.md#risk-label), and the reason: no rule matched, or rule `<name>` requires a human |

### A worked example

```toml
[[automation.rule]]
name       = "ci-lifecycle"
principals = ["credential:ci"]
repos      = ["*"]
operations = ["init", "new", "reopen", "close", "repair:restart-terminal"]
accept     = ["live-processes"]
effect     = "allow"

[[automation.rule]]
name       = "people-destroy-threads"
principals = ["*"]
repos      = ["*"]
operations = ["destroy"]
effect     = "require-human"
```

The first rule lets a script holding the `ci` [automation credential](appendix-a-glossary.md#automation-credential) register repos, create [threads](appendix-a-glossary.md#thread), reopen them, close them, and restart a thread's missing terminal, in every repo. The second rule says that destroying a thread always needs a person, whoever asks and whatever the risk. It has no `accept` key, because a [`require-human`](appendix-a-glossary.md#require-human) rule ignores [risk labels](appendix-a-glossary.md#risk-label).

After `kk automation apply`, this is what a script holding the `ci` [credential](appendix-a-glossary.md#ext-credential) sees:

| The script runs…                                                                                                                                  | Labels on the plan            | Result                                                                                                                                                                          |
| ------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kk new fix-login -m "…"`                                                                                                                         | none                          | approved by rule `ci-lifecycle`                                                                                                                                                 |
| `kk close fix-login`, with a [shell](appendix-a-glossary.md#ext-shell) still running                                                              | `live-processes`              | approved by rule `ci-lifecycle`; the [processes](appendix-a-glossary.md#ext-process) are [frozen](appendix-a-glossary.md#freeze), terminated, and verified gone as in any close |
| `kk close fix-login`, with work the close would lose                                                                                              | `live-processes`, `work-loss` | refused, [exit code](appendix-a-glossary.md#ext-exit-code) 3: no rule matched, because `ci-lifecycle` does not accept `work-loss`                                               |
| `kk close fix-login`, and an editor outside the thread's terminals opens the [workspace](appendix-a-glossary.md#workspace) after the approval     | `live-processes`              | approved by the rule, then refused by the final [holder scan](appendix-a-glossary.md#holder) with exit code 4. The files are kept. A rule never overrides a safety proof        |
| `kk thread destroy fix-login`                                                                                                                     | any                           | refused, exit code 3: rule `people-destroy-threads` requires a human                                                                                                            |
| `kk repair`, applying the [`terminate-orphans`](appendix-a-glossary.md#terminate-orphans) plan                                                    | `live-processes`              | refused, exit code 3: no rule matched, because `ci-lifecycle` lists only `repair:restart-terminal`                                                                              |
| `kk repair`, applying the [`restart-agent`](appendix-a-glossary.md#restart-agent) plan to a [harness](appendix-a-glossary.md#harness) that exited | none                          | refused, exit code 3: no rule matched. The script is not the thread, so the operation is [`thread-op`](appendix-a-glossary.md#thread-op), and `ci-lifecycle` does not list it   |

An [agent](appendix-a-glossary.md#ext-agent) in a thread gets nothing from this policy. No rule names a `thread:` [principal](appendix-a-glossary.md#ext-principal), so every approval an agent asks for still needs a person.

### What `*` gives away

Every key that takes a list also takes `*`, and kiki does not stop you from using it everywhere:

```toml
[[automation.rule]]
name       = "everything"
principals = ["*"]
repos      = ["*"]
operations = ["*"]
accept     = ["*"]
effect     = "allow"
```

Once activated, this rule lets any matching local [credential](appendix-a-glossary.md#ext-credential) approve every plan a policy may approve, except [provider consent](#consent-is-not-configuration). Any process running as you can then close and destroy [threads](appendix-a-glossary.md#thread), lose uncommitted work, and stop the whole terminal server, with no person asked. That includes every [agent](appendix-a-glossary.md#ext-agent) and every script an agent starts. The [safety proofs](04-authority.md#policy-replaces-confirmation-never-proof) still run, and consent still needs its own rule. Nothing else stands in the way.

Each `*` gives away one thing:

- `principals = ["*"]` lets every caller use the rule, agents included.
- `repos = ["*"]` covers every repo, including ones registered later.
- `operations = ["*"]` covers every operation except consent, including operations a later kiki version adds.
- `accept = ["*"]` accepts every [risk label](appendix-a-glossary.md#risk-label), including `work-loss` and labels a later kiki version adds.

Prefer a rule that names one credential, the operations a script really runs, and the labels you have decided to accept.

## Timeout keys

Many steps in kiki wait for something, and each wait has a limit. `[timeouts]` names every one of those limits. When another chapter says a step is "bounded" or has a "deadline", it names one of these keys.

| Key                    | Default | Used for                                                                                                                                                                          |
| ---------------------- | ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `launcher_report`      | `10s`   | waiting for role [launchers](appendix-a-glossary.md#pane-launcher) to report                                                                                                      |
| `ready_handshake`      | `60s`   | launch until the [ready handshake](appendix-a-glossary.md#ready-handshake); expiry is [`CreateFailed`](appendix-a-glossary.md#thread-lifecycle-states) (or the restart's failure) |
| `freeze_stabilize`     | `5s`    | the [freeze](appendix-a-glossary.md#freeze) reaching a fixed point (two passes that find the same set of [processes](appendix-a-glossary.md#ext-process))                         |
| `frozen_step`          | `30s`   | any single step while processes are frozen                                                                                                                                        |
| `verified_exit`        | `10s`   | waiting for a terminated process to be gone                                                                                                                                       |
| `hook_connect`         | `1s`    | [`kk-hook`](appendix-a-glossary.md#kk-hook) connecting to [`kkd`](appendix-a-glossary.md#kkd) and being admitted                                                                  |
| `slow_path`            | `30s`   | one reconciliation holding a [tool batch](appendix-a-glossary.md#tool-batch) (the [slow-path bound](appendix-a-glossary.md#slow-path-bound))                                      |
| `frontier_retry`       | `2s`    | [frontier sampler](appendix-a-glossary.md#frontier-sampler) retries                                                                                                               |
| `notification_command` | `5s`    | one run of the [notification command](#the-command-provider); on expiry `kkd` stops the program and does not retry                                                                |

One more limit lives in its own section:

| Key                           | Default | Used for                                                                                                                                               |
| ----------------------------- | ------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `[cascade] delivery_attempts` | `3`     | how many times kiki retries a delivery before the [intent](appendix-a-glossary.md#sync-intent) is [exhausted](appendix-a-glossary.md#exhausted-intent) |

Rules for these keys:

- All of them are user-config keys. They are ignored with a warning in repo-local config.
- They reload live. A new value applies to the next wait that starts; a wait already running keeps the limit it started with.
- Values are durations written as a number and a unit, such as `500ms`, `10s`, or `2m`.
- A `frozen_step` expiry before termination begins takes [verified resume](appendix-a-glossary.md#verified-resume). Once termination has begun, a failure is `CloseFailed` (or the plan's failed state), never a resume.
- On `hook_connect` expiry, the [hook](appendix-a-glossary.md#ext-hook) denies the tool. A missing [barrier marker](appendix-a-glossary.md#barrier-marker) cannot authorize execution.
- Each [harness adapter](appendix-a-glossary.md#ext-adapter) pins the [harness](appendix-a-glossary.md#harness)'s own hook [timeout](appendix-a-glossary.md#ext-timeout) above `slow_path` plus a margin. Raising `slow_path` therefore takes effect for a [thread](appendix-a-glossary.md#thread)'s harness at its next [incarnation](appendix-a-glossary.md#incarnation).

## Path keys

`[paths]` is the central place to relocate kiki's filesystem footprint: the files and directories kiki uses. All keys are optional; defaults are listed below.

| key               | type   | default                             | scope                                                                                                     |
| ----------------- | ------ | ----------------------------------- | --------------------------------------------------------------------------------------------------------- |
| `user_state_dir`  | string | `~/.config/kiki/`                   | structural: [daemon](appendix-a-glossary.md#ext-daemon) restart                                           |
| `user_state_db`   | string | `<user_state_dir>/state.db`         | structural: daemon restart                                                                                |
| `kkd_socket`      | string | `<user_state_dir>/kkd.sock`         | structural: daemon restart                                                                                |
| `repo_state_dir`  | string | `<user_state_dir>/repos/<repo_id>/` | structural: daemon restart                                                                                |
| `rex_dir`         | string | `<user_state_dir>/rex/`             | structural: user config only; [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) |
| `workspaces_root` | string | `<parent-of-repo>/`                 | applies to the next `kk new`                                                                              |

### The MCP socket and audit tables

`kkd_mcp_socket` (default `<user_state_dir>/kkd-mcp.sock`) is the path of the separate [socket](appendix-a-glossary.md#ext-unix-socket) for the deferred [MCP](appendix-a-glossary.md#ext-mcp) [transcript](appendix-a-glossary.md#thread-transcript) surface. The key ships with that surface and is ignored with a warning until then.

There is no `audit_log` path key. The audit record lives in database tables, not in a file:

- [Unregister](09-commands.md#repo-registry) and attempts against a [fenced registration](appendix-a-glossary.md#registration-fence) (one that kiki is removing and has closed to new work) write to `user_audit_log`. Other attempts resolved to a repo write to that repo database's [SQLite](appendix-a-glossary.md#ext-sqlite) [`audit_log`](13-architecture/schema.md#publishing-config-credentials-and-approvals).
- [Bootstrap](04-authority.md#admin), registry-wide, unknown-repo, and pre-resolution attempts (those made before kiki knows which repo is meant) write to the per-user database's SQLite [`user_audit_log`](13-architecture/schema.md#tables).
- Each attempt has exactly one authoritative row; neither table is mirrored to a file.

### `workspaces_root`

`workspaces_root` does not embed `<repo>` or `<slug>`. kiki always [materializes](appendix-a-glossary.md#materialization) the [workspace](appendix-a-glossary.md#workspace) (a [thread](appendix-a-glossary.md#thread)'s own directory of files) as `<workspaces_root>/<repo>-kiki-<slug>/`.

For example, setting `workspaces_root = ~/work/kk-workspaces/` puts every thread's workspace under that directory instead of next to its source repo.

### `repo_state_dir`

`repo_state_dir` defaults to a centralized location under `<user_state_dir>`, keyed by the repo's `<repo_id>`. The `<repo_id>` is a [UUID](https://en.wikipedia.org/wiki/Universally_unique_identifier) assigned at `kk init` and recorded in the per-user [`repos`](13-architecture/schema.md#tables) table.

Per-repo state lives under that directory:

- the per-repo `state.db` containing [audit rows](appendix-a-glossary.md#ext-audit-log);
- the repo-local `config.toml`;
- [`errors/<thread_id>.log`](13-architecture/harness-adapter.md#the-error-log);
- `credentials/` (one file per [thread](appendix-a-glossary.md#thread) plus the repo's [`registration`](appendix-a-glossary.md#registrationscoped) [credential](appendix-a-glossary.md#ext-credential));
- `harness/<thread_id>/` ([launch-scoped](13-architecture/harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) [harness](appendix-a-glossary.md#harness) settings);
- [`recovery/`](appendix-a-glossary.md#recovery-bundle) (data kiki needs to restore files it changed).

The source repo's own filesystem carries no kiki state. The one exception is the deferred optional `<repo>/.kiki.toml` committed config layer, which may live there when a team deliberately adds one.

### `rex_dir`

`rex_dir` is the one directory that holds everything the [dedicated server](appendix-a-glossary.md#dedicated-rex-server) keeps on disk. The dedicated server is the one Rex server kiki runs for itself. [`kkd`](appendix-a-glossary.md#kkd) gives the server three paths under it:

- `<rex_dir>/server.sock`: the server's [socket](appendix-a-glossary.md#ext-unix-socket), which is also its address;
- `<rex_dir>/state/`: the server's state directory;
- `<rex_dir>/init.lua`: the [Rex](appendix-a-glossary.md#rex) configuration file kiki generates (see [The generated Rex configuration file](#the-generated-rex-configuration-file)).

Rex can move all of its state, so kiki shares no directory with the user's other Rex use. What separates kiki's server from the user's own Rex server is a separate server process, socket, state directory, and configuration file.

A Unix socket path has a length limit set by the platform (104 bytes on macOS). Rex exits with an error when the path is too long (measured). So before it starts the server, `kkd` checks that `<rex_dir>/server.sock` fits the limit. If it does not, `kkd` starts nothing and fails with an error that names the limit. Choose a shorter `rex_dir` to fix it.

Kiki does not redirect `XDG_CONFIG_HOME` or `XDG_STATE_HOME`. (These are the [XDG base directory](https://specifications.freedesktop.org/basedir-spec/latest/) variables that tell programs where to keep settings and state.) It has no need to, because the start flags place every Rex file. It also must not: every [pane](appendix-a-glossary.md#ext-pane) inherits the server's environment, so [jj](appendix-a-glossary.md#ext-jj), git, gh, and [shells](appendix-a-glossary.md#ext-shell) in every [thread](appendix-a-glossary.md#thread) would then read their configuration from the wrong place.

## Terminal keys

`[terminal]` selects the terminal runtime kiki drives. Its one key is structural to the [daemon](appendix-a-glossary.md#ext-daemon), so only the user config file counts for it. `KIKI_*` [environment variables](appendix-a-glossary.md#ext-environment-variable) and `--config` flags from the terminal that invoked [`kk`](appendix-a-glossary.md#kk) are ignored for it, with a warning. So is repo-local config. The same holds for `[paths] rex_dir`. (See [Keys that only the user config file can set](#keys-that-only-the-user-config-file-can-set).)

| key       | type   | default         | scope                                                                                                     |
| --------- | ------ | --------------- | --------------------------------------------------------------------------------------------------------- |
| `rex_bin` | string | `rex` on `PATH` | structural: user config only; [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) |

"`rex` on `PATH`" means the `PATH` of the constructed environment described under [Who starts the server](#who-starts-the-server), not the `PATH` of the terminal that invoked `kk`. On macOS, if no `rex` is found there, [`kkd`](appendix-a-glossary.md#kkd) uses the copy inside the [Rex app](appendix-a-glossary.md#rex-app), in `/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/`.

There is no `session` key. [Rex](appendix-a-glossary.md#rex) needs no session name: the server is found by its [socket](appendix-a-glossary.md#ext-unix-socket) under `[paths] rex_dir`.

### Changing a terminal key while a server is running

A change to `rex_bin` or `[paths] rex_dir` cannot take effect immediately, because the server that is running was started with the old values.

- If a [server instance](appendix-a-glossary.md#server-instance) is open, [`kkd`](appendix-a-glossary.md#kkd) does not start a second server. It keeps the old one and keeps using the old values for it.
- `kkd` reports that a change is pending. `kk repair --server` shows it.
- The change takes effect only through the approved [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan, applied with `kk repair --server`. That plan lists every [thread](appendix-a-glossary.md#thread) and process the replacement stops, stops the old server with [verified exit](appendix-a-glossary.md#verified-exit), and starts a new one with the new values.
- If no server instance is open, the new values are used the next time `kkd` starts the server.

### What `rex_bin` means

`rex_bin` is the executable [`kkd`](appendix-a-glossary.md#kkd) uses to start the [dedicated server](appendix-a-glossary.md#dedicated-rex-server). That is its only use. Kiki runs the `rex` program for nothing else, and every `rex` call kiki makes passes `--autostart=false`.

- `kk attach` does not run it. The [kiki client](appendix-a-glossary.md#kiki-client) talks to the server over its [socket](appendix-a-glossary.md#ext-unix-socket).
- Kiki never uses [Rex](appendix-a-glossary.md#rex)'s [autostart](13-architecture/terminal-runtime.md#starting-and-addressing-the-server), `rex server start`, or `rex server install`. Those would start or register a server that `kkd` did not start.

### Who starts the server

Only [`kkd`](appendix-a-glossary.md#kkd) starts the server. But the server must outlive `kkd`, so `kkd` does not run it as a child inside its own service unit. It asks the [service manager](appendix-a-glossary.md#ext-service-manager) to run the server as a unit of its own:

- on macOS, a separate [launchd](https://en.wikipedia.org/wiki/Launchd) job;
- on Linux, a separate transient [systemd](https://en.wikipedia.org/wiki/Systemd) user unit.

launchd and systemd are the system services that keep background programs running. A "transient" unit is one created at run time by a command, with no unit file on disk.

Some hosts have no user service manager. Many containers and [CI](appendix-a-glossary.md#ext-ci) runners are like this. There the operator runs `kkd --foreground` under a supervisor of their own choosing, and `kkd` starts the server as a detached process in its own [session](appendix-a-glossary.md#ext-session). ("Detached" means the process is not tied to `kkd`'s own lifetime or terminal.) On macOS reached over [SSH](appendix-a-glossary.md#ext-ssh) with no graphical login, `kkd` uses launchd's per-user domain, not the [GUI](appendix-a-glossary.md#ext-gui) (graphical) one. Both modes are unproven and sit behind the same gate described next. A platform mode that fails it is unsupported. See [`kk daemon install`](09-commands.md#kk-daemon-install).

A `kkd` crash, restart, or upgrade must not stop the server, because stopping the server ends every [thread](appendix-a-glossary.md#thread)'s [processes](appendix-a-glossary.md#ext-process). This is a proof gate, not an assumption. The test kills `kkd` under each real service manager, and in the `kkd --foreground` mode. It checks that the server and the [agents](appendix-a-glossary.md#ext-agent) keep running (see [Testing](14-testing.md)).

`kkd` starts the server with a constructed environment: the user's login baseline of `HOME`, `USER`, `SHELL`, `PATH`, and locale (language and region settings). It never uses the environment of the terminal that invoked [`kk`](appendix-a-glossary.md#kk).

- That environment holds no `REX_*` variable. Kiki does not redirect the [XDG](appendix-a-glossary.md#ext-xdg) variables (see [Path keys](#path-keys)).
- Every [pane](appendix-a-glossary.md#ext-pane) inherits that environment. [Rex](appendix-a-glossary.md#rex) has no per-terminal environment option. Rex adds `REX_BLOCK`, which names the pane's block, and `REX_BIN_DIR`, and it puts its own directory first on `PATH` (measured).
- A [role pane](appendix-a-glossary.md#role-pane)'s [launcher](appendix-a-glossary.md#pane-launcher) receives the thread's context variables, such as `KIKI_THREAD_ID`, through its [gate](appendix-a-glossary.md#launch-gate), and sets them for the program it starts. For the `shell` and [`ui`](appendix-a-glossary.md#ui-role-pane) panes it also sets `REX_SERVER` to the [dedicated server](appendix-a-glossary.md#dedicated-rex-server)'s address, so a `rex` command typed there reaches kiki's server. For the [harness](appendix-a-glossary.md#harness), every `REX_*` variable is removed.
- `kk attach` never starts a server.
- `kkd` recognises a server it started by Rex's `instance_id` together with the peer identity (which process is at the other end of the socket) on its `Open` [`terminal_servers`](13-architecture/schema.md#tables) row. A running server `kkd` did not start is unverified. `kkd` ends the old row, which ends its bindings and raises [`TerminalMissing`](appendix-a-glossary.md#terminalmissing), and records the new peer as `Unverified`. It [provisions](13-architecture/terminal-runtime.md#provisioning) nothing on an unverified server. The fix is the [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan, and after it [`restart-terminal`](appendix-a-glossary.md#restart-terminal) for each thread.
- An instance change where `kkd` itself started the new server, for example after a server crash, needs only `restart-terminal`. The new server starts empty, because restore is always off.

### Supported Rex versions

Kiki pins a supported [Rex](appendix-a-glossary.md#rex) version range and a supported range of Rex's control [API](appendix-a-glossary.md#ext-api) revision. The candidate is Rex `0.1.0-preview.25` with API revision 24. On every connection to the [dedicated server](appendix-a-glossary.md#dedicated-rex-server), [`kkd`](appendix-a-glossary.md#kkd) does three things:

- it sends its pinned API revision in the opening `hello` message;
- it checks the server's version against the pinned range;
- it checks the API revision the server agreed to in its `welcome` reply.

An unsupported or missing Rex fails terminal lifecycle commands with an error that names the found and required versions. It does not corrupt recorded [thread](appendix-a-glossary.md#thread) state.

Kiki works out what the server can do from the agreed API revision and from the list of methods the server reports. It never tests for a feature by sending a parameter and seeing no error, because Rex accepts unknown parameters silently (measured).

Kiki needs no change to Rex. In particular, [caller-local focus](appendix-a-glossary.md#caller-local-focus) needs no runtime feature: `kk switch` moves only the [kiki client](appendix-a-glossary.md#kiki-client) that issued it.

Rex is closed source and in preview, with no stable release. Kiki cannot fork it. So the pin is narrow, and every measured claim in this book must be measured again when the pinned version changes.

`kkd` never stops a running dedicated server on its own to apply a changed key: stopping it ends every thread's [processes](appendix-a-glossary.md#ext-process). Only the approved [`replace-terminal-server`](appendix-a-glossary.md#replace-terminal-server) plan stops it (see [Changing a terminal key while a server is running](#changing-a-terminal-key-while-a-server-is-running)).

### The generated Rex configuration file

[Rex](appendix-a-glossary.md#rex) reads its configuration from a file written in Lua, a small programming language. Kiki generates the [dedicated server](appendix-a-glossary.md#dedicated-rex-server)'s file, `<rex_dir>/init.lua`, and owns it. [`kkd`](appendix-a-glossary.md#kkd) regenerates it immediately before every server start, so edits to it are overwritten at the next start.

In v1 the file is empty apart from a comment. It defines:

- no key bindings;
- no actions;
- no resume trust rules, so Rex never relaunches a program on kiki's server.

The settings that matter for safety are not in the file. They are flags on the command `kkd` uses to start the server, and they are fixed by kiki and not exposed as kiki keys:

```sh
rex --autostart=false server run \
  --listen unix://<rex_dir>/server.sock \
  --state-dir <rex_dir>/state \
  --config <rex_dir>/init.lua \
  --restore=false \
  --max-sessions 0 --max-blocks 0
```

- `--autostart=false` keeps the `rex` program from starting or reaching any other server.
- `--listen`, `--state-dir`, and `--config` keep the server's [socket](appendix-a-glossary.md#ext-unix-socket), state, and configuration inside `rex_dir`.
- `--restore=false` turns session restore off. The server saves nothing and comes back empty after a restart (measured). Restore is turned off by this flag, not by the file, so a damaged or edited `init.lua` cannot turn it back on.
- `--max-sessions 0` and `--max-blocks 0` remove Rex's default limits on [sessions and blocks](13-architecture/terminal-runtime.md#topology), so the number of [threads](appendix-a-glossary.md#thread) is not capped by them.

Kiki never runs `rex skill setup`, Rex's installer for its own [agent](appendix-a-glossary.md#ext-agent) integration, against a managed [harness](appendix-a-glossary.md#harness)'s settings.

Some Rex preferences are ones kiki does not need to control, such as how a [Rex app](appendix-a-glossary.md#rex-app) looks. They are not kiki configuration keys in v1.

The user's own Rex server and its configuration are never read or changed.

## UI keys

Most of this section is deferred until the [v1.x](appendix-a-glossary.md#v1-x-polish) UI surfaces ship. Each key ships with the surface it configures. The acceptance-slice [kiki client](appendix-a-glossary.md#kiki-client) reads `sidebar`, `sidebar_width`, and `toast_ttl_ms`. [Orientation](01-orientation.md) is the scope ledger for the surfaces themselves.

"Next terminal-group provisioning" below means the next `kk new`, `kk reopen`, or terminal-restart repair. `mouse_enabled` and `theme` apply to kiki's own surfaces: the kiki client's own regions, the [overlay](appendix-a-glossary.md#overlay-tui), and the [`ui` pane](appendix-a-glossary.md#ui-role-pane). They do not change the programs inside [panes](appendix-a-glossary.md#ext-pane).

All `[ui]` keys are personal preference. They are valid in user and per-thread config, but invalid in repo-shared config. If set in repo-shared config, kiki warns and ignores them.

| key                   | type   | default       | hot-reload                           |
| --------------------- | ------ | ------------- | ------------------------------------ |
| `prefix_key`          | string | `"ctrl+g"`    | yes                                  |
| `sidebar`             | bool   | `true`        | yes                                  |
| `sidebar_width`       | int    | `34`          | yes                                  |
| `ui_pane`             | bool   | `false`       | no: next terminal-group provisioning |
| `ui_pane_width`       | int    | `32`          | no: next terminal-group provisioning |
| `shell_pane`          | bool   | `true`        | no: next terminal-group provisioning |
| `shell_pane_position` | string | `"below"`     | no: next terminal-group provisioning |
| `shell_pane_size_pct` | int    | `25`          | no: next terminal-group provisioning |
| `mouse_enabled`       | bool   | `true`        | yes                                  |
| `overlay_min_cols`    | int    | `80`          | no: next overlay open                |
| `toast_ttl_ms`        | int    | `4000`        | yes                                  |
| `theme`               | string | `"soft-dark"` | yes                                  |

### `prefix_key`

`prefix_key` is the key that tells the [kiki client](appendix-a-glossary.md#kiki-client) that the next key is for the client, and not for the program in the [pane](appendix-a-glossary.md#ext-pane). The default is `ctrl+g`. The prefix key also opens the [overlay](appendix-a-glossary.md#overlay-tui) inside the client. [Interface](10-interface/spec.md#keymap) owns the keys that follow it.

### `sidebar` and `sidebar_width`

`sidebar` sets whether a [kiki client](appendix-a-glossary.md#kiki-client) starts with the [thread sidebar](appendix-a-glossary.md#thread-sidebar) shown. `sidebar_width` sets the sidebar's width in columns. See [Interface · Thread sidebar](10-interface/spec.md#thread-sidebar).

### `theme`

`theme` selects the palette (the set of colors). The choices are `soft-dark` (default), `soft-light`, and `high-contrast`. Unknown theme values warn and fall back to `soft-dark`.

### `shell_pane_position`

`shell_pane_position` accepts one of two values:

- `below` (horizontal split below the [agent](appendix-a-glossary.md#ext-agent) [pane](appendix-a-glossary.md#ext-pane), default); or
- `right` (vertical split to the right of the agent pane).

Unknown values warn and fall back to `below`. The `shell` [role pane](appendix-a-glossary.md#role-pane) (see [shell pane](appendix-a-glossary.md#shell-pane)) always lives in the same [window (tab)](appendix-a-glossary.md#ext-tab) as the `agent` pane; on purpose, no setting moves it to a separate window.

### The `ui_pane*` keys

The `ui_pane*` keys replace the former persistent-sidebar keys. The [kiki client](appendix-a-glossary.md#kiki-client)'s [thread sidebar](appendix-a-glossary.md#thread-sidebar) now carries the cross-thread list and attention state. So the [`ui`](appendix-a-glossary.md#ui-role-pane) [role pane](appendix-a-glossary.md#role-pane) exists only for users who want a permanently visible Stack ([follows](appendix-a-glossary.md#follows)) tree.

### When role-pane keys apply

Role-pane keys are `lifecycle` keys. They apply when kiki [provisions](13-architecture/terminal-runtime.md#provisioning) a [terminal group](appendix-a-glossary.md#terminal-group):

- at `kk new`;
- at `kk reopen`;
- when a `kk repair` plan restarts a [thread](appendix-a-glossary.md#thread)'s terminal after a terminal-runtime restart.

[`kk switch`](09-commands.md#kk-switch) performs no terminal mutation. So it never applies these keys and never re-creates a [pane](appendix-a-glossary.md#ext-pane) the user closed. A user who wants another [shell](appendix-a-glossary.md#ext-shell) opens a split, which is a [`user` pane](appendix-a-glossary.md#user-pane).

The full lifecycle, degradation, and authority semantics for the [shell pane](appendix-a-glossary.md#shell-pane) live in [Interface · Shell pane](10-interface/spec.md#shell-pane).

The semantics, wireframes, and degradation rules for these keys live in [Interface](10-interface/spec.md).
