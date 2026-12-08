# Working in kiki

## Read this first

The canonical contract for what this repo is building lives in the reference book under `docs/reference/book/`. Start at `docs/reference/README.md` for navigation, then read in this order based on what you're doing:

- For behavior questions (what does `kk x` do?): `docs/reference/book/02-invariants.md` first, then the relevant chapter in `docs/reference/book/`.
- For structure questions (which module, which SQLite table, how Rex and the harnesses are driven?): `docs/reference/book/13-architecture/`.
- For "why is it this way?": `journal/decisions/README.md` for the numbered decision log and links to earlier book rationale.
- For investigations, supporting evidence, and reproduction tools: `journal/README.md`.
- For what comes after v1: `docs/reference/book/16-roadmap.md`.
- For terminology: `docs/reference/book/appendix-a-glossary.md`.
- For product intent and v1 scope: `docs/reference/book/00-abstract.md`, `docs/reference/book/01-orientation.md`, and `docs/reference/book/appendix-b-user-stories.md`.

The original PRD has been folded into the reference book. Treat the book as the contract.

If something in the code disagrees with the spec or architecture, that is a finding to surface, not silently align with.

## Documentation language

Write **all documentation in clear, high-school-level English**. This applies
to every kind of document here, including guides, README files, reference
chapters, decision records, and plans. It also applies to comments and other
documentation in code. Technical topics follow the same rule.

Use familiar words, direct sentences, and short paragraphs. Aim for 20 words or
fewer in a sentence and stop at 30. Explain unfamiliar terms and spell out
acronyms on first use. Give enough context for a reader
who is new to the project, and use concrete examples when they help. Avoid
unnecessary jargon and complicated wording. Keep technical names and details
precise; make the explanation easier to read without weakening the contract.
Review new and edited documentation for this reading level before handoff.

Link every term, phrase, or idea that needs earlier knowledge to a page that
explains it. Readers often jump straight to one section, so link the first use
in **each section**, not only the first use in the document. Be generous.

- Link kiki's own terms and common industry terms to the
  [glossary](docs/reference/book/appendix-a-glossary.md). If a term has no entry,
  add one. Industry terms go under "Outside terms", with an `ext-` anchor and a
  link to an outside page that you have opened and checked.
- Link an idea that another chapter owns to that chapter's section. Link a
  decision id, such as D-0018, to its record.
- Give a short meaning, about 3 to 8 words, where a page first uses a term.
- Do not put links in headings, code blocks, or quotations. The agent guides
  (this file and `CLAUDE.md`) link only to pages an agent should open.

## What kiki coordinates

kiki (binary `kk`) coordinates jujutsu (jj), Rex terminals, and coding agents
(Claude Code and Codex). V1 serves one developer on their own Macs: a laptop and
two home Macs. Each Mac runs its own kiki and knows nothing of the others. Each
thread is a named line of work: a jj workspace, a Rex session, an agent conversation, and a
chain of revisions. Its `thread_id` never changes.

A child thread sits on its parent's newest finished revision: below `@`, with a
description. When the parent finishes another, kiki saves the child's edits,
moves the child at a safe moment, and tells its agent with a note that may be
repeated. Kiki never blocks a tool call. It never loses an uncommitted edit.

Threads are autonomous by default. An agent may manage the threads it started,
under a cap. `kk close` folds a helper's work into its parent, through checks and
approvals. Kiki notices when work lands on trunk, moves the threads above it, and
moves finished workspaces to a trash folder.

There is no daemon. Every command and hook first catches up with jj and Rex.
`kk watch` is a disposable background loop that does the same. All of kiki's own
state is in one SQLite database, `~/.local/share/kiki/state.db`. Rex owns the
terminals, and Rex.app draws them. Rex ids and replies never prove that a process
ended or that an agent is idle.

Harness and Rex.app behavior in the book comes from reading documentation. It is
unproven until the probe in `docs/reference/book/15-build-sequencing.md` passes.

## Implementation language

Write the application in Rust, in one Cargo package, as the
[architecture](docs/reference/book/13-architecture/crates.md) says. The owner
chose Rust in [D-0025](journal/decisions/0025-replace-the-daemon-with-a-watcher.md)
and confirmed it on 2026-12-07. Do not ask again.

The application lives in `Cargo.toml`, `src/`, and `tests/`. The Bun and
TypeScript files (`package.json`, `tsconfig.json`, and `scripts/`) run only the
documentation site and the repository checks.

## Version control

This is a colocated jj/Git checkout: `.jj/` and `.git/` sit side by side.
Use `jj` for version control. Use `jj git fetch` and `jj git push` for GitHub;
do not use Git write commands such as `add`, `commit`, `checkout`, `stash`,
`rebase`, or `push`. Read-only Git commands are acceptable when a jj equivalent
is awkward, but prefer jj. Never edit VCS metadata by hand.

For a fresh Git clone, run `mise install` and `mise run vcs:init`. That task
preserves the existing checkout, initializes jj if needed, sets the local
`snapshot.max-new-file-size` to `16MiB`, tracks `main@origin`, and sets
`trunk()` to `main@origin`. It can be rerun. Generated artifacts still belong
in the ignore rules. The remote is `origin` at `git@github.com:skeswa/kiki.git`.
Documentation setup and CI do not require initializing jj.

### Separate and describe draft changes

Use small, frequent, well-described jj revisions throughout the work. Each
revision should contain one coherent, reviewable change, with its directly
related tests and documentation. Start a new revision at each completed
logical step; do not wait for an entire task or conversation turn to finish.
Split unrelated changes before the working revision becomes a large bundle.

Describe work when starting it. Inspect `jj status` before editing and preserve
existing work. Start each new revision with `jj new -m '<message>'`; if the
current revision is undescribed, use `jj describe -m '<message>'` immediately,
before making further edits. An undescribed working revision should exist only
briefly during a transition, never as the normal working state.

Keep the description accurate as the work develops. State the intended change
and why it matters, then update the description when the scope or approach
changes. Before moving to the next revision, review `jj diff` and describe the
actual result, including relevant validation or known limits. Avoid generic
descriptions such as `WIP`, `fixes`, or `updates`.

Before a pause or handoff, check that the working revision and any other
revisions created during the task have useful descriptions. If a command leaves
an empty, undescribed working revision, describe it before continuing. When
there is no next task, stay on the completed, described revision rather than
creating a placeholder revision. jj snapshots automatically; there is no staging
step. Creating, describing, and separating these local drafts are ordinary
authorized work and do not require another confirmation.

Finalize with `jj commit`, move `main`, or push only when the user asks.
Published trunk history must only advance: do not force-push, rewrite it, or
bypass immutable-revision checks. Before an authorized push, fetch and confirm
that the proposed `main` is a descendant of the fetched `main@origin`.

| Task                                            | Command                       |
| ----------------------------------------------- | ----------------------------- |
| Inspect work                                    | `jj status` and `jj diff`     |
| Inspect history                                 | `jj log`                      |
| Describe the current draft                      | `jj describe -m '<message>'`  |
| Start a separate draft                          | `jj new -m '<message>'`       |
| Fetch remote changes                            | `jj git fetch`                |
| Finalize and open an empty change, when asked   | `jj commit -m '<message>'`    |
| Advance main to the finished change, when asked | `jj bookmark set main -r @-`  |
| Push main, when asked                           | `jj git push --bookmark main` |

Descriptions use an imperative subject, a blank line, and a plain-language
body explaining why. Use real newlines, not literal `\n` sequences:

```sh
jj describe -m 'Use a shared contributor guide

Keep the journal, formatting, task, and version-control rules in one place
so contributors and agents follow the same workflow.'
```

### Non-interactive agent commands

Always pass `-m` to `describe`, `new`, and `commit` when creating a described
change. Never invoke an editor or interactive selector from an agent session.
For a change that needs splitting, use `jj split <path>... -m '<message>'`;
this puts the named paths in the first change and the remainder in the second.
Inspect and describe both results. For an authorized squash, use
`jj squash --from <rev> --into <rev> -m '<message>'`, or
`--use-destination-message` when keeping the destination description.
Do not pass `-i`, `--interactive`, `--tool`, or `--editor`. Do not abandon,
restore over, or rewrite someone else's work to organize your own changes.

## Track implementation work

v1 progress lives in GitHub issues, milestones, and the
[kiki v1 project](https://github.com/users/skeswa/projects/7)
([D-0030](journal/decisions/0030-track-v1-work-in-github.md)). Each probe,
owner decision, build step, and stage gate has an issue, in the milestone of its
build step. Use `gh issue list -R skeswa/kiki --milestone '<name>'` to see a
step's work, and check an issue's "blocked by" links before you start it.

- Before starting work, find its issue. If none exists, make one with the right
  milestone and label (`probe`, `decision`, `build`, or `gate`).
- Name the issue in each jj revision description, for example `Part of #27`.
- Post probe results, decisions, and gate checks as issue comments that link to
  the journal entry. The journal and the book stay the record.
- Close an issue only when its work is on `main` and its pass mark is met, or
  when the owner says so.

## Keep the project journal current

- Start at [journal/README.md](journal/README.md) for research and design
  history. The reference book remains the current behavior and scope contract.
- Record consequential choices using the
  [decision process](journal/decisions/README.md) and its template. Give each
  record the next unused ID, identify the actual decider, and update the index
  and affected current docs in the same change. Routine choices belong in the
  revision description.
- Put questions, findings, and dated outcomes in
  [investigations](journal/investigations/README.md). Link the evidence and
  separate measured facts, recommendations, and decided choices.
- Keep reusable research tools indexed, retain compact evidence, and preserve
  recorded bytes. Existing published research and book rationale keep their
  paths; the journal indexes them. See the journal's placement rules.
- A changed decision gets a new record with links in both directions. Do not
  rewrite an earlier record to make a reversal look like the original choice.
- Run `mise run check` after changes; it checks formatting, journal and
  reference links, and the production documentation build.

## Testing

Follow the [testing chapter](docs/reference/book/14-testing.md#end-to-end-first).

- Write a very fast end-to-end test first. It runs the real `kk`, SQLite,
  files, hooks, and jj, and checks what a user could observe. Fake a part only when
  the real one is slow, needs a network, account, or money, or cannot show the
  case on demand.
- Aim for 1 second per test and 30 seconds for the whole fast suite. Run in
  parallel, and wait for events instead of sleeping.
- Write a unit test only for really complicated logic that fast end-to-end tests
  cannot cover. Say in a comment what makes it hard. Keep at least one
  end-to-end test of the same logic.
- Do not add unit tests for simple code, one test file per module, or a coverage
  percentage.
- Each test makes its home folder under `TMPDIR`. A Rex socket path inside it
  must fit in 103 bytes, as macOS allows no more. If `TMPDIR` is long, set
  `KIKI_TEST_TMPDIR` to a short folder, such as `/tmp/kk`, before
  `mise run test`. The tests stop and say so when the path is too long.

## Tooling and tasks

Use `mise run <task>` as the task interface. [mise.toml](mise.toml) owns tool
versions and task definitions; `package.json` scripts are compatibility aliases.
`mise install` installs pinned tools and `mise run setup` installs the site's
locked dependencies. `mise tasks` lists the available commands.

| Task                           | Command               |
| ------------------------------ | --------------------- |
| Build `kk`                     | `mise run build:kk`   |
| Run the fast tests             | `mise run test`       |
| Lint the Rust code             | `mise run lint`       |
| Time a hook against its budget | `mise run bench:hook` |
| Serve the documentation        | `mise run dev`        |
| Build the documentation        | `mise run build`      |
| Preview the last build         | `mise run preview`    |
| Check links and contract terms | `mise run docs:links` |
| Check and build documentation  | `mise run docs:check` |
| Run all current checks         | `mise run check`      |

`mise run check` runs formatting, lint, the fast tests, and the documentation
checks. Keep the fast suite (end-to-end and unit tests) in `mise run test`.
Give the live tests a separate task when the first one exists.

## Formatting

`mise run fmt` is the formatting entry point. Taplo owns TOML; rustfmt owns
Rust; Oxfmt owns TypeScript, JavaScript, Vue, CSS, JSON, Markdown, and YAML. All three formatters and
their runtimes are pinned exactly in `mise.toml`. Formatting requires only
mise, without the site's `node_modules` or an activated shell environment.
Use `mise run fmt:check` for a check without writes; CI runs it through `check`.

Run formatting before handing off handwritten edits. Update formatter pins
deliberately, then reformat and validate. Exclusions live in
[.prettierignore](.prettierignore) and [.taplo.toml](.taplo.toml). Generated
output, dependency files, and fixtures keep their bytes. So do retained evidence,
published probes, and dated research reports. The formatters do not own lockfiles.
Add new captured paths to the exclusions instead of reformatting them.

## Codex stop-time review gate

A stop-time Codex review gate is enabled for this repo (set up via `/codex-jj:setup --enable-review-gate`). Before stop, a fresh Codex review may be required. The plugin lives outside this repo at `/Users/skeswa/repos/skeswa/codex-plugin-cc`.

## PRD and spec review precedent

Spec changes in this repo are expected to survive a Codex review pass. The first PRD's review found three v1-scope contradictions (config layering, Codex harness, `kk reopen`), all resolved before the PRD was folded into the book. When editing the reference book, cross-check against `docs/reference/book/02-invariants.md` and neighboring chapters before publishing.
