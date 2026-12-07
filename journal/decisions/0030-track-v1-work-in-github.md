# D-0030: Track v1 work in GitHub issues, milestones, and a project

- Recorded: 2026-12-07
- Decided by: owner, 2026-12-07; source: "let's use github issues and projects and milestones to track implementation progress". The agent chose the layout below and set it up the same day.
- Topic: Process
- Supersedes: —
- Superseded by: —

## Decision

Progress on [v1](../../docs/reference/book/appendix-a-glossary.md#v1) is tracked on GitHub, in the `skeswa/kiki` repository:

- **One issue for each piece of work:** a [probe](../../docs/reference/book/appendix-a-glossary.md#probe) experiment, a choice the [owner](../../docs/reference/book/appendix-a-glossary.md#owner) must make, a build step, or a stage's gate. Labels say which: `probe`, `decision`, `build`, or `gate`. `needs-owner` marks work that waits on the owner's answer or real use.
- **One milestone for each step of the [build order](../../docs/reference/book/15-build-sequencing.md):** Probe, First commit, and Stages 1 to 4.
- **GitHub's "blocked by" links** record what must finish first. A gate issue is blocked by its stage's last steps.
- **One project, [kiki v1](https://github.com/users/skeswa/projects/7),** shows every issue on one board.

The [reference book](../../docs/reference/README.md) stays the contract. An issue links to the chapter that owns a rule and does not restate it. When a result changes the design, the [decision process](README.md) still applies.

## Why

The build order has about fifty steps, with probes that block later work. A list in a chapter cannot show who is waiting on what, or what is done. GitHub can, and the owner already uses it.

## Links

- [Build sequencing](../../docs/reference/book/15-build-sequencing.md)
- [Issues](https://github.com/skeswa/kiki/issues), [milestones](https://github.com/skeswa/kiki/milestones), and the [project](https://github.com/users/skeswa/projects/7)
