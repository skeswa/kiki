# Appendix C: Naming

The tool is named **kiki**. The command is [`kk`](appendix-a-glossary.md#kk).

## Names

This list gives the exact name of each program, directory, and file that belongs to kiki.

- Tool name: `kiki`
- [CLI](appendix-a-glossary.md#ext-cli) binary: `kk`. A CLI is a command-line interface: a program you run by typing in a terminal. See [`kk`](appendix-a-glossary.md#kk).
- Daemon binary: `kkd`. A [daemon](appendix-a-glossary.md#ext-daemon) is a program that runs in the background. See [`kkd`](appendix-a-glossary.md#kkd).
- Hook sidecar: `kk-hook`. It is the small program that a managed [harness](appendix-a-glossary.md#harness) (the program that runs a [coding agent](appendix-a-glossary.md#ext-agent)) calls at its [hook](appendix-a-glossary.md#ext-hook) points. For the managed [harness adapters](appendix-a-glossary.md#ext-adapter), it handles [exclusive](13-architecture/harness-adapter.md#exclusive-hook-boundary-and-settings-ownership) `PreToolUse` [admission](appendix-a-glossary.md#batch-admission) plus `PostToolBatch` completion reporting. See [`kk-hook`](appendix-a-glossary.md#kk-hook) and [PreToolUse / PostToolBatch hooks](appendix-a-glossary.md#pretooluse-posttoolbatch-hooks).
- User state directory: `~/.config/kiki/`
- [User config](11-configuration.md#precedence): `~/.config/kiki/config.toml`. The file is written in [TOML](https://toml.io/), a simple format for settings.
- [Per-repo state](13-architecture/schema.md#database-split) and repo-local config, both kept outside the repository: `~/.config/kiki/repos/<repo_id>/`. This location is centralized: the source repo's filesystem holds no kiki state.
- [Rex](appendix-a-glossary.md#rex) directory: `~/.config/kiki/rex/` by default, set by [`[paths] rex_dir`](11-configuration.md#path-keys). Rex is the [terminal multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer) that hosts kiki's terminals. This directory belongs to the [dedicated server](appendix-a-glossary.md#dedicated-rex-server) alone. Kiki shares no directory with any other Rex use on the machine.
  - [Generated Rex configuration](11-configuration.md#the-generated-rex-configuration-file): `~/.config/kiki/rex/init.lua`.
  - The dedicated server's [socket](appendix-a-glossary.md#ext-unix-socket): `~/.config/kiki/rex/server.sock`.
  - The dedicated server's state directory: `~/.config/kiki/rex/state/`.
- Repo-shared committed config: `<repo>/.kiki.toml`. This is the only kiki file that lives inside the source repo, and it is there only when the team commits one.

## Command style

Commands used every day should have short, single-word names:

- `init`
- `new`
- `attach`
- `switch`
- `ls`
- `log`
- `status`
- `close`
- `reopen`
- `repair`
- `publish`

Namespaced subcommands such as `thread`, [`config`](11-configuration.md#commands), and [`audit`](09-commands.md#kk-audit) are for management surfaces. A namespaced subcommand is a command grouped under another word, and [`kk thread interrupt`](09-commands.md#kk-thread-interrupt) is one.

One subcommand is hidden and internal: [`kk ui-pane`](09-commands.md#internal-commands). Only the [`ui`](appendix-a-glossary.md#ui-role-pane) [pane launcher](appendix-a-glossary.md#pane-launcher) runs it, to draw the optional UI [pane](appendix-a-glossary.md#ext-pane). People do not type it.

Two commands contain the word "attach", and the two are unrelated:

- [`kk attach`](09-commands.md#kk-attach) opens the [kiki client](appendix-a-glossary.md#kiki-client), a full-screen view of a thread's terminals on kiki's Rex server.
- `kk thread attach` is the namespaced command for the [follows](appendix-a-glossary.md#follows) graph (the links between a [thread](appendix-a-glossary.md#thread) and its parent thread). It is [deferred](09-commands.md#deferred-thread-management-commands).

See [Commands](09-commands.md) for what each command does.

## Why `kk`

[`kk`](appendix-a-glossary.md#kk) sits beside `jj` on the home row of the keyboard. [jj](appendix-a-glossary.md#ext-jj) is the [version-control](appendix-a-glossary.md#ext-version-control) tool that kiki works with. The nearby keys are easy to type, and the paired names reflect how the tools work together.

The name also suggests a gathering: a human engineer working with several [agents](appendix-a-glossary.md#ext-agent) on separate tasks. Keep that informal tone in the interface and documentation.
