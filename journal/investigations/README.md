# Investigations and dated outcomes

Investigations explain a question, what was examined, and what the evidence
showed. Preserve their dates, source versions, and limits. A recommendation
does not establish a decision, and a successful experiment does not establish
that kiki implements the behavior.

Use the [template](TEMPLATE.md) for new records under
`journal/investigations/<year>/YYYY-MM-DD-short-topic.md`. Index each record
here by the question it answers. Link conclusions to their
[evidence](../evidence/README.md), [tools](../tools/README.md), and any resulting
[decision](../decisions/README.md). If later work changes a conclusion, link
the records in both directions while preserving the earlier finding.

## Herdr and jj

The 2026-10-30 investigations predate the journal and retain their published paths.
Their findings remain limited to the versions and environments they examined.
The owner later chose [Herdr](../../docs/reference/book/appendix-a-glossary.md#ext-herdr) as the terminal runtime; see [D-0004](../decisions/0004-use-herdr-as-terminal-runtime.md).
On 2026-11-27 the owner replaced Herdr with [Rex](../../docs/reference/book/appendix-a-glossary.md#rex); see [D-0018](../decisions/0018-use-rex-as-terminal-runtime.md).

| Date       | Question                                                                                                                | Investigation                                                           |
| ---------- | ----------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| 2026-10-30 | Which Herdr foundations can kiki reuse, and how does [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) fit? | [Herdr foundations and jj integration](../../docs/research/herdr-jj.md) |
| 2026-10-30 | Can Herdr replace [tmux](../../docs/reference/book/appendix-a-glossary.md#ext-tmux)'s terminal-hosting role?            | [Herdr terminal runtime](../../docs/research/herdr-terminal-runtime.md) |
| 2026-11-16 | Do those findings hold for the Herdr revision and jj version the redesign targets?                                      | [Herdr and jj revalidation](2026/2026-11-16-herdr-jj-revalidation.md)   |
| 2026-11-27 | Could kiki use Rex instead of Herdr as its terminal runtime?                                                            | [Rex terminal runtime](2026/2026-11-27-rex-terminal-runtime.md)         |

Current behavior and scope remain in the [reference book](../../docs/reference/README.md).

## Documentation

| Date       | Question                                                                                                                                                                         | Outcome                                                                         |
| ---------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------- |
| 2026-11-17 | Which writing patterns needed revision across the docs?                                                                                                                          | [Documentation writing review](2026/2026-11-17-documentation-writing-review.md) |
| 2026-11-18 | Can a script complete the [headless](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#headless) workflow? | [Headless contract review](2026/2026-11-18-headless-contract-review.md)         |
| 2026-11-18 | Which failure cases does the book leave unresolved?                                                                                                                              | [Reference book failure cases](2026/2026-11-18-reference-book-failure-cases.md) |
| 2026-11-30 | Can a high-school reader follow every section?                                                                                                                                   | [Reading level and links](2026/2026-11-30-documentation-reading-level.md)       |
| 2026-11-30 | What should the first version of kiki be?                                                                                                                                        | [Design interview](2026/2026-11-30-design-interview.md)                         |
| 2026-11-30 | Does updating files between an agent's steps work?                                                                                                                               | [Cascade probe](2026/2026-11-30-cascade-probe.md)                               |

## Harness accounts

| Date       | Question                                                               | Investigation                                           |
| ---------- | ---------------------------------------------------------------------- | ------------------------------------------------------- |
| 2026-12-07 | Can threads run under several harness accounts, and move between them? | [Harness accounts](2026/2026-12-07-harness-accounts.md) |

## Speed

| Date       | Question                                                       | Investigation                                         |
| ---------- | -------------------------------------------------------------- | ----------------------------------------------------- |
| 2026-12-07 | Does a Rust `kk hook` with nothing to do meet its time budget? | [Hook time budget](2026/2026-12-07-hook-budget.md)    |
| 2026-12-08 | How long does the fast test suite take after Stage 4?          | [Fast suite time](2026/2026-12-08-fast-suite-time.md) |

## Remote access

- 2026-11-17 — [How can I pick up my threads from another machine and keep accounts separate?](2026/2026-11-17-multi-machine-access.md)
- 2026-11-17 — [What can kiki learn from Rex and T3 Code about remote work?](2026/2026-11-17-rex-t3-remote-access.md)
