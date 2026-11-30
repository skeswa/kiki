# Research tools

Keep maintained tools that answer recurring research questions under
`journal/tools/<topic>/`. Give each tool an index entry linking its purpose,
inputs, supported environment, and investigation. One-off scripts belong in
scratch. If a tool becomes part of normal development or product behavior,
move it into the appropriate maintained code rather than growing a parallel
implementation here.

## Existing reproduction probes

The published 2026-10-30 probes retain their original paths. They reproduce
bounded experiments and do not establish kiki's acceptance guarantees. Check
their source and investigation for versions, [side effects](../../docs/reference/book/appendix-a-glossary.md#ext-side-effect), and cleanup before
running them from the repository root.

| Probe                                                                              | Purpose                                                                                                                                                                                                                                                                           | Investigation                                                     |
| ---------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------- |
| [jj semantics](../../docs/public/research/herdr-jj/jj_semantics.py)                | Native evolution, [stale workspaces](../../docs/reference/book/appendix-a-glossary.md#ext-stale-workspace), [bookmarks](../../docs/reference/book/appendix-a-glossary.md#bookmark), and operation views with [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) 0.44.0 | [Herdr and jj](../../docs/research/herdr-jj.md)                   |
| [Herdr smoke](../../docs/public/research/herdr-jj/herdr_smoke.py)                  | Host a jj-only directory in an isolated [Herdr](../../docs/reference/book/appendix-a-glossary.md#ext-herdr) server                                                                                                                                                                | [Herdr and jj](../../docs/research/herdr-jj.md)                   |
| [Herdr lifecycle](../../docs/public/research/herdr-runtime/herdr_runtime_probe.py) | Direct launch, restore, close, and server death                                                                                                                                                                                                                                   | [Terminal runtime](../../docs/research/herdr-terminal-runtime.md) |
| [tmux lifecycle](../../docs/public/research/herdr-runtime/tmux_runtime_probe.py)   | Compare terminal lifecycle behavior                                                                                                                                                                                                                                               | [Terminal runtime](../../docs/research/herdr-terminal-runtime.md) |
| [tmux orphan probe](../../docs/public/research/herdr-runtime/tmux_orphan_probe.py) | Observe HUP-ignoring [fixture](../../docs/reference/book/appendix-a-glossary.md#fixture) [processes](../../docs/reference/book/appendix-a-glossary.md#ext-process) after server exit                                                                                              | [Terminal runtime](../../docs/research/herdr-terminal-runtime.md) |

These probes create disposable repositories or terminal sessions and retain
output in temporary directories. The terminal probes stop their own servers
and fixture processes. Pass an explicit executable with `--herdr` where
required; consult the reports for complete commands. Recorded results are
indexed under [evidence](../evidence/README.md).

## Tools

| Tool                                                                                       | Purpose                                                                                                                                                | Inputs and environment                                                                                                                                 | Investigation                                                                     |
| ------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------- |
| [Rex runtime probe](rex-runtime/rex_runtime_probe.py)                                      | Measure launch, identity, exit, close, restart, and presentation behavior of an isolated Rex server                                                    | `--rex <path>` and `--out <file>`; Python 3 and `perl`; run on macOS with [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) 0.1.0-preview.25 | [Rex terminal runtime](../investigations/2026/2026-11-27-rex-terminal-runtime.md) |
| [Rex stream probe](rex-runtime/rex_stream_probe.py)                                        | Measure the control handshake, event numbering, reconnect, and the terminal data stream, as a terminal client would use them                           | `--rex <path>` and `--out <file>`; Python 3; run on macOS with Rex 0.1.0-preview.25                                                                    | [Rex terminal runtime](../investigations/2026/2026-11-27-rex-terminal-runtime.md) |
| [jj design probes](design-interview/jj-probes.sh)                                          | Repeat the stale-workspace, recovery, and squash-detection probes behind the [design interview](../investigations/2026/2026-11-30-design-interview.md) | `jj` and a POSIX shell; makes folders under the temporary directory and deletes nothing                                                                |
| [jj untracked-file probe](design-interview/jj-untracked-files.sh)                          | What a move does to ignored files and to new files above jj's size limit                                                                               | Same as above                                                                                                                                          |
| [jj race and recovery probe](cascade-probe/jj_races.py)                                    | Observations 5 and 10 without a model: late writes during a move, and stale workspaces with unsaved edits                                              | `jj`, Python 3, macOS with APFS; about 8 minutes for 20 runs                                                                                           |
| [Claude Code probe](cascade-probe/claude_probe.py), with [its hook](cascade-probe/hook.py) | Observations 1 to 6                                                                                                                                    | `claude` signed in; costs money                                                                                                                        |
| [Codex finishing probe](cascade-probe/codex_finish.py)                                     | Observation 8                                                                                                                                          | `codex` signed in, `jj`; costs money                                                                                                                   |

Each Rex probe starts its own servers under a new directory in `/tmp` and
removes them when it ends. The runtime probe reads the status of the user's
default Rex server but sends it nothing else. The stream probe contacts no
other server.
