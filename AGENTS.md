# Working in kiki

## Read this first

The canonical contract for what this repo is building lives in the reference book under `docs/reference/book/`. Start at `docs/reference/README.md` for navigation, then read in this order based on what you're doing:

- For behavior questions (what does `kk x` do?): `docs/reference/book/02-invariants.md` first, then the relevant chapter in `docs/reference/book/`.
- For structure questions (which crate, which sqlite table, which gRPC method, how the terminal runtime is driven?): `docs/reference/book/13-architecture/`.
- For "why is it this way?": `journal/decisions/README.md` for the numbered decision log and links to earlier book rationale.
- For investigations, supporting evidence, and reproduction tools: `journal/README.md`.
- For deferred surfaces (v2 MCP substrate, etc.): `docs/reference/book/16-roadmap.md`.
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
(Claude Code and Codex in v1). GitHub CLI (`gh`) support comes later. Each
thread is a named line of work with a managed jj workspace. Its live head is
that workspace's `@`. Its bookmark points to an explicit checkpoint and represents the thread for
publication. Kiki tracks that checkpoint through jj's native rewrite successors.

Each thread has one Rex session, called a terminal group, on a dedicated kiki
Rex server. Rex owns the terminals. Kiki's own client (`kk attach`) is the
terminal UI that people use to see and type into them. Kiki owns thread
identity and decides when an agent is ready or files are safe to delete; Rex
ids, labels, and replies cannot establish those facts.

Threads can follow other threads. Managed sessions reserve the pre-tool hook
boundary exclusively for kiki. During reconciliation, kiki blocks the whole
triggering tool batch: Claude Code's parallel batch or a proven-serial Codex
version's single-call batch. Only a later model turn can acknowledge delivery.
Users can still run `jj`, `gh`, and native Rex operations directly. Ambiguous
external changes to thread projections require repair.

The planned Cargo workspace has four crates:

- `kiki-core`: shared types, traits, protocol definitions, and migrations, with
  no input or output of its own;
- `kkd`: the daemon;
- `kk`: the command line and the terminal UI; and
- `kk-hook`: the small program that harness hooks run.

Local clients
call `kkd` through gRPC over `~/.config/kiki/kkd.sock`. State lives in
`~/.config/kiki/state.db` for the cross-repo registry and
`~/.config/kiki/repos/<repo_id>/state.db` for each repo's runtime. Remote
clients will need a separate transport and authentication contract.

## Implementation language

The [architecture](docs/reference/book/13-architecture/crates.md) calls for
Rust. The current bootstrap is Bun and TypeScript (`package.json`,
`tsconfig.json`, and the placeholder `index.ts`). Before writing application
code, point out this difference to the user and state which language you plan
to use. Do not choose a language without explaining that choice.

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

- Write a very fast end-to-end test first. It runs the real `kk`, `kkd`, gRPC,
  SQLite, and jj, and checks what a user could observe. Fake a part only when
  the real one is slow, needs a network, account, or money, or cannot show the
  case on demand.
- Aim for 1 second per test and 30 seconds for the whole fast suite. Run in
  parallel, and wait for events instead of sleeping.
- Write a unit test only for really complicated logic that fast end-to-end tests
  cannot cover. Say in a comment what makes it hard. Keep at least one
  end-to-end test of the same logic.
- Do not add unit tests for simple code, one test file per module, or a coverage
  percentage.

## Tooling and tasks

Use `mise run <task>` as the task interface. [mise.toml](mise.toml) owns tool
versions and task definitions; `package.json` scripts are compatibility aliases.
`mise install` installs pinned tools and `mise run setup` installs the site's
locked dependencies. `mise tasks` lists the available commands.

| Task                           | Command               |
| ------------------------------ | --------------------- |
| Serve the documentation        | `mise run dev`        |
| Build the documentation        | `mise run build`      |
| Preview the last build         | `mise run preview`    |
| Check links and contract terms | `mise run docs:links` |
| Check and build documentation  | `mise run docs:check` |
| Run all current checks         | `mise run check`      |

These are repository tooling tasks. The application is still pre-implementation;
add Rust build and test tasks when that implementation exists. Put the fast
suite (end-to-end and unit tests) in `mise run check`, and give the live tests a
separate task.

## Formatting

`mise run fmt` is the formatting entry point. Taplo owns TOML; Oxfmt owns
TypeScript, JavaScript, Vue, CSS, JSON, Markdown, and YAML. Both formatters and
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
