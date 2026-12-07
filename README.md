<div align="center">

<br />

<h1>
  💅🏾
  <br />
  kiki
</h1>

<h3>Give every agent its own thread.</h3>

<p>Coordinate several lines of coding work without losing the plot.</p>

<p>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue.svg" /></a>
  <a href="docs/reference/README.md"><img alt="Status: pre-alpha" src="https://img.shields.io/badge/status-pre--alpha-orange" /></a>
  <a href="https://github.com/jj-vcs/jj"><img alt="VCS: jujutsu" src="https://img.shields.io/badge/vcs-jujutsu-purple" /></a>
</p>

</div>

Start an auth refactor. Hand the tests to another coding agent, then investigate an unrelated bug while both agents run. Kiki tracks these lines of work and their dependencies.

kiki ([`kk`](docs/reference/book/appendix-a-glossary.md#kk)) gives each line of work a **[thread](docs/reference/book/appendix-a-glossary.md#thread)**. A thread combines four things:

- a [jj](https://github.com/jj-vcs/jj) [workspace](docs/reference/book/appendix-a-glossary.md#workspace): its own [working directory](docs/reference/book/appendix-a-glossary.md#ext-working-directory) in [Jujutsu](https://docs.jj-vcs.dev/latest/), a [version-control](docs/reference/book/appendix-a-glossary.md#ext-version-control) tool that works with [Git](https://git-scm.com/);
- a [terminal group](docs/reference/book/appendix-a-glossary.md#terminal-group) in [Rex](https://www.superlogical.com/rex/docs/installation), a [terminal multiplexer](https://en.wikipedia.org/wiki/Terminal_multiplexer) (a program that runs many terminals at once);
- an agent session, such as [Claude Code](https://docs.claude.com/en/docs/claude-code/overview) or [Codex](https://github.com/openai/codex);
- a chain of [revisions](docs/reference/book/appendix-a-glossary.md#ext-revision): the saved versions of its work.

A thread can sit on another thread. When the [parent](docs/reference/book/appendix-a-glossary.md#parent-thread) finishes a revision, kiki does three things:

1. It waits for a [safe moment](docs/reference/book/appendix-a-glossary.md#safe-moment), when the child agent is not in the middle of an edit.
2. It saves the child's edits and updates its workspace.
3. It tells the agent what moved.

```sh
kk new auth-refactor
kk new add-tests --base auth-refactor
kk new investigate-login-bug
kk switch add-tests
```

Agents work without supervision by default. They may start helper threads and fold the results back. When your work [lands](docs/reference/book/appendix-a-glossary.md#land) on the main line, kiki moves the threads above it and cleans up.

You keep using `jj`, [`gh`](https://cli.github.com/) (the GitHub command-line tool), and Rex directly. kiki handles the thread bookkeeping around them.

The first promise is that kiki [never loses an uncommitted edit](docs/reference/book/02-invariants.md#no-edit-is-lost).

> [!IMPORTANT]
> kiki is pre-alpha, which means it is not built yet. The design is written, but implementation has not started. Several parts of it wait for a [probe](docs/reference/book/15-build-sequencing.md#the-probe), a set of small experiments. There is nothing to install.

The [reference book](docs/reference/README.md) covers commands, safety rules, architecture, scope, and the roadmap. The [orientation](docs/reference/book/01-orientation.md) is the shortest tour of the planned first release.

The [project journal](journal/README.md) connects investigations, evidence, and the [decision log](journal/decisions/README.md). Start there to learn what has been researched and why a design choice was made.

Read the spec. If a design choice looks wrong or incomplete, [open an issue](https://github.com/skeswa/kiki/issues). Objections can still reshape the implementation at this point.

## Documentation site

[VitePress](https://vitepress.dev/) builds the reference website from Markdown files. The site deploys to GitHub Pages from `main`. [Pull requests](https://docs.github.com/en/pull-requests) run the same strict docs and production-build checks without deploying.

```sh
mise install         # install the pinned tooling
mise run vcs:init    # once per Git clone: initialize colocated jj
mise run setup       # install locked documentation dependencies
mise run dev         # local documentation server
mise run fmt         # format handwritten code and docs
mise run test        # fast tests of the kk program
mise run check       # formatting, lint, tests, links, contract terms, and docs build
mise run preview     # preview the last production build
```

GitHub Pages must use **GitHub Actions** as its publishing source. The project-pages base path defaults to `/kiki/`. Set `VITEPRESS_BASE` and `VITEPRESS_SITE_URL` when moving to a custom domain.

Tasks live in [mise.toml](mise.toml), and `mise tasks` lists them. ([mise](docs/reference/book/appendix-a-glossary.md#ext-mise) is
the tool that installs this project's pinned tools and runs its tasks.) The
existing [Bun](docs/reference/book/appendix-a-glossary.md#ext-bun) scripts hand off to those tasks. Formatting uses pinned Oxfmt,
Taplo, and rustfmt, which comes with the pinned Rust. It works before you install the site's dependencies. Captured evidence
and the dated research reports are excluded from automatic formatting. See
[AGENTS.md](AGENTS.md) for the contributor workflow.

Use [`jj`](docs/reference/book/appendix-a-glossary.md#ext-jj) for [version control](docs/reference/book/appendix-a-glossary.md#ext-version-control). The checkout is
[colocated](https://docs.jj-vcs.dev/latest/git-compatibility/): jj and [Git](docs/reference/book/appendix-a-glossary.md#ext-git)
share the same directory. GitHub remains the remote host, and `main` tracks
`main@origin`. Each logical change gets a described jj [revision](docs/reference/book/appendix-a-glossary.md#ext-revision). The
[VCS guidance](AGENTS.md#version-control) covers draft changes and the
commands for an authorized commit or push.

## License

[MIT](LICENSE) © 2026 Sandile Keswa
