# Research evidence

Keep compact receipts and measurements under `journal/evidence/<topic>/<run>/`.
Use a dated run name and link each run from its investigation. Record the
command, time, environment, source and executable versions, exit outcome, and
the measurements needed to assess the finding. Include [hashes](../../docs/reference/book/appendix-a-glossary.md#ext-hash) when a claim
depends on exact bytes.

Retained evidence keeps its original bytes, dates, and paths inside captures.
Do not hand-edit or reformat results to fit a later conclusion. A correction
or new run gets a separate record that explains what changed. Keep verbose
logs and disposable outputs in scratch; retain only what supports the finding.
Do not store [credentials](../../docs/reference/book/appendix-a-glossary.md#ext-credential) or private environment files.

## Existing Herdr evidence

These captures remain at their published download paths. The source code that was read and the program that was tested were different
versions. So read the investigation before you conclude that some version
works. A new run must not overwrite these files.

| Recorded | Evidence | Investigation |
| --- | --- | --- |
| 2026-10-30 | [jj semantics and Herdr smoke results](../../docs/public/research/herdr-jj/results.json) | [Herdr and jj](../../docs/research/herdr-jj.md) |
| 2026-10-30 | [Herdr and tmux lifecycle results](../../docs/public/research/herdr-runtime/results.json) | [Terminal runtime](../../docs/research/herdr-terminal-runtime.md) |

The [research tools index](../tools/README.md) links the corresponding probes.

## Runs

| Recorded | Evidence | Investigation |
| --- | --- | --- |
| 2026-11-16 | [jj 0.46.0 revalidation: probe rerun and bookmark, operation-head, and snapshot probes](herdr-jj-revalidation/2026-11-16/README.md) | [2026-11-16 Herdr and jj revalidation](../investigations/2026/2026-11-16-herdr-jj-revalidation.md) |
| 2026-11-17 | [Documentation audit: file inventory and quoted edits](documentation-writing/2026-11-17/audit.md) | [2026-11-17 documentation writing review](../investigations/2026/2026-11-17-documentation-writing-review.md) |
| 2026-11-27 | [Rex 0.1.0-preview.25 runtime probe results and API surface](rex-terminal-runtime/2026-11-27/README.md) | [2026-11-27 Rex terminal runtime](../investigations/2026/2026-11-27-rex-terminal-runtime.md) |
| 2026-11-30 | [jj, Codex sandbox, and startup probes](design-interview/2026-11-30/README.md) | [2026-11-30 design interview](../investigations/2026/2026-11-30-design-interview.md) |
| 2026-11-30 | [Claude Code, Codex, and jj runs for the cascade observations](cascade-probe/2026-11-30/README.md) | [2026-11-30 cascade probe](../investigations/2026/2026-11-30-cascade-probe.md) |
| 2026-12-07 | [Quotes from the Claude Code and Codex documentation about logins and usage limits](harness-accounts/2026-12-07/README.md) | [2026-12-07 harness accounts](../investigations/2026/2026-12-07-harness-accounts.md) |
| 2026-12-07 | [Release `kk hook` with nothing to do: 3 runs of 40, against the 100 ms / 300 ms budget](hook-budget/2026-12-07/README.md) | [2026-12-07 hook time budget](../investigations/2026/2026-12-07-hook-budget.md) |
