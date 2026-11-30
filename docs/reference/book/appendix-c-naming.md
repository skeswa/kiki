# Appendix C: Naming

The tool is named **kiki**. The command is [`kk`](appendix-a-glossary.md#kk).

## Names

This is the exact name of each program, folder, and file that belongs to kiki. [Configuration](11-configuration.md#paths) says which paths you can change.

- Tool and [Rust](appendix-a-glossary.md#ext-rust) package: `kiki`
- Program: [`kk`](appendix-a-glossary.md#kk). It is the only one. The [watcher](appendix-a-glossary.md#watcher) is [`kk watch`](09-commands.md#kk-watch), the [hooks](appendix-a-glossary.md#hook-entry) are `kk hook`, and the [agent launcher](appendix-a-glossary.md#kk-launch) is `kk launch`.
- [User settings](11-configuration.md#where-settings-live): `~/.config/kiki/config.toml`, written in [TOML](appendix-a-glossary.md#ext-toml). Nothing of kiki's is stored inside your repo.
- State folder: `~/.local/share/kiki/`. It holds:
  - the [database](13-architecture/schema.md#one-database), `state.db`;
  - the [locks](13-architecture/crates.md#locks), in `locks/`;
  - the [trash](appendix-a-glossary.md#trash) and the [recovery copies](appendix-a-glossary.md#recovery-copy);
  - the [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server)'s generated settings;
  - the [harness](appendix-a-glossary.md#harness) settings generated for each [thread](appendix-a-glossary.md#thread).
- [Workspace](appendix-a-glossary.md#workspace): `<parent-of-repo>/<repo>-kiki-<slug>/`. A [slug](appendix-a-glossary.md#slug) is the thread's name made safe for a path. For example, thread `auth` of `~/code/app` is in `~/code/app-kiki-auth/`.
- Thread with no name given: `unnamed-<hex>`, such as `unnamed-3f9c`.
- [Bookmark](appendix-a-glossary.md#bookmark): the same as the thread's name.
- Variable that names the thread inside its own terminals: `KIKI_THREAD`. An [environment variable](appendix-a-glossary.md#ext-environment-variable) is a named value that a program hands to the programs it starts.

## Command style

Commands used every day have one short word:

- [`new`](09-commands.md#kk-new), [`switch`](09-commands.md#kk-switch), [`ls`](09-commands.md#kk-ls), [`log`](09-commands.md#kk-log), [`status`](09-commands.md#kk-status)
- [`done`](09-commands.md#kk-done), [`sync`](09-commands.md#kk-sync), [`wait`](09-commands.md#kk-wait), [`prompt`](09-commands.md#kk-prompt)
- [`close`](09-commands.md#kk-close), [`approve`](09-commands.md#kk-approve), [`landed`](09-commands.md#kk-landed), [`reopen`](09-commands.md#kk-reopen), [`restart`](09-commands.md#kk-restart), [`repair`](09-commands.md#kk-repair)

Commands that look after kiki itself are grouped under a second word, as in [`kk repo ls`](09-commands.md#kk-repo), [`kk trash restore`](09-commands.md#kk-trash), and [`kk config show`](09-commands.md#kk-config).

`kk attach` is another name for [`kk switch`](09-commands.md#kk-switch).

Two commands are [hidden](09-commands.md#hidden-commands), because only programs run them: `kk hook` and `kk launch`.

Names should say what a person means. `done` says the work is finished, and `close` says the [thread](appendix-a-glossary.md#thread) is. `landed` is the owner telling kiki a fact.

## Why `kk`

[`kk`](appendix-a-glossary.md#kk) sits beside `jj` on the home row of the keyboard. [jj](appendix-a-glossary.md#ext-jj) is the [version-control](appendix-a-glossary.md#ext-version-control) tool that kiki works with, so the two names go together.

The name also suggests a gathering: one person working with several [agents](appendix-a-glossary.md#ext-agent). Keep that informal tone in the interface and the documentation.
