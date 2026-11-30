# Cascade probe, 2026-11-30

- Investigation: [2026-11-30 cascade probe](../../../investigations/2026/2026-11-30-cascade-probe.md)
- Machine: macOS (Darwin 25.5.0), APFS
- Versions: Claude Code 2.1.332, Codex 0.172.0, jj 0.46.0
- Model: Claude Code `sonnet` unless the file name says otherwise; Codex's default
- Cost: about 10 US dollars of Claude use, as Claude Code reported it. Codex reported tokens only

Tools are in [journal/tools/cascade-probe](../../../tools/cascade-probe/). Claude Code ran as
`claude -p` with launch-only hooks, `--setting-sources project`, and named tools allowed.
Nothing ran in an unchecked permission mode. Codex hooks were not run; see the investigation.

| File | Observation | Result |
| --- | --- | --- |
| claude-obs1.jsonl | 1 | 20 of 20 |
| claude-obs2.jsonl, claude-obs2-opus.jsonl | 2 | 10 of 10, and 5 of 5 on Opus |
| claude-obs2c.jsonl | 2, control with no note | 0 of 5, as expected |
| claude-obs2-network.jsonl | 2, first try | 7 valid runs passed; 3 never reached the API |
| claude-obs3.jsonl, claude-obs3later.jsonl | 3 | 10 of 10 at `Stop`; 10 of 10 at a later batch |
| claude-obs3-no-later-chance.jsonl | 3, first try | Edits kept 10 of 10; the note had no later chance and never came |
| claude-obs4free.jsonl, claude-obs4edit.jsonl, claude-obs4write.jsonl | 4, no note | 10 of 10 each |
| claude-obs4shell.jsonl, claude-obs4shell-neutral.jsonl | 4, whole file rewritten by a shell command, no note | 0 of 10 each |
| claude-obs4shell-note.jsonl | The same, with the note | 10 of 10 |
| claude-obs4shell-not-allowed.jsonl | 4, first try | Not a test: the command was refused |
| claude-obs5.jsonl | 5, noticing a background command | 5 of 5 |
| claude-obs6.jsonl | 6 | 5 of 5 |
| codex-obs8.jsonl | 8 | 10 revisions in a row, 80 seconds |
| codex-obs8-one-command.jsonl | 8, first try | 10 revisions, but in one command |
| jj-races-results.jsonl | 5 and 10, without a model | See the investigation |
| jj-races-stopped.jsonl | 5, stopped run | The script stopped at a case it did not handle |

In `jj-races-results.jsonl`, the row `swap`, `rename`, `base_changes_same_file: true` says that
one line was kept nowhere. The line was then found in the copy's temporary file, which the
script did not read. The script reads it now and was not run again.
