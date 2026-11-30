# Design interview probes, 2026-11-30

- Investigation: [2026-11-30 design interview](../../../investigations/2026/2026-11-30-design-interview.md)
- Machine: macOS (Darwin 25.5.0)
- Versions: jj 0.46.0, Codex 0.172.0, Claude Code 2.1.332, Bun 1.3.5, gh 2.102.0

| File | What it is |
| --- | --- |
| [jj-results.txt](jj-results.txt) | Output of [jj-probes.sh](../../../tools/design-interview/jj-probes.sh), exit 0. The temporary path on the last line was replaced |
| [jj-untracked-results.txt](jj-untracked-results.txt) | Output of [jj-untracked-files.sh](../../../tools/design-interview/jj-untracked-files.sh), exit 0. Same replacement |

The results below were typed from command output in the interview session. Those
commands were not saved as scripts.

## `jj commit` inside Codex's `workspace-write` sandbox

Each case ran `jj commit` from a second jj workspace in a scratch repository,
through `codex sandbox`, with `exclude_slash_tmp` and `exclude_tmpdir_env_var`
set. No model was called.

| Repository | Extra writable folders | Result |
| --- | --- | --- |
| Colocated | None | Failed: could not open `git_import_export.lock` |
| Colocated | Main `.jj` | Failed: could not write to `.git/objects` |
| Colocated | Main `.jj` and `.git` | Failed: could not lock the index file |
| Colocated | Whole main checkout | Failed: could not write to `.git/objects` |
| Colocated | `danger-full-access` | Worked |
| Not colocated | None | Failed: could not write to the Git object store under `.jj` |
| Not colocated | Main `.jj` | Worked |
| Not colocated | Whole main checkout | Worked |

A first run of the last three rows used the wrong folder. Its results were thrown
away, and the rows above are from the rerun.

## Startup time

20 runs each, in milliseconds. "Cold" spikes are in the maximum.

| Step | Median | Maximum |
| --- | --- | --- |
| `/usr/bin/true` | 1 | 3 |
| Bun script: open SQLite, write a row, read jj's operation heads | 17 | 121 |
| The same, compiled to one file | 17 | 584 |
| `jj op log -n1 --ignore-working-copy`, scratch repository | 12 | 45 |
| The same, kiki's repository | 12 | 18 |
| The same, a larger work repository | 13 | 19 |

Rust was not measured. Neither `cargo` nor `rustc` was on the path.

## Pages read

These were read, not tested, on 2026-11-30:

- [Claude Code hooks reference](https://code.claude.com/docs/en/hooks)
- [Claude Code permission modes](https://code.claude.com/docs/en/permission-modes)
- [Codex hooks](https://developers.openai.com/codex/hooks.md)
- `codex --help`, `codex queue --help`, `claude --help`
