# D-0024: Run threads autonomously by default

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, for autonomy as a choice and then as the default, for the reviewed modes, and for the reach and the cap; source: the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Authority
- Supersedes: the approval model and automation policy in [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md) for v1
- Superseded by: —

## Decision

A thread is **autonomous** unless it is made **guarded**. An autonomous agent may create, prompt, close, and repair threads it started, with nobody asked. A guarded agent may act only on its own thread. Work runs from the owner's shell without approval. Destructive commands show a plan, ask at the terminal, and check the plan again.

The harness starts in a reviewed permission mode: Claude Code `auto`, Codex `--approve-for-me`. An unchecked mode must be named for one thread. At most five agents are live in one repo. Safety checks cannot be switched off.

## Why

The owner asked to let an agent do "whatever it needs with no intervention", and then made that the default. The earlier model had seven credential classes and asked for a card for each `kk new`, for callers that v1 does not have.

## Alternatives and consequences

- **Keep the full approval model.** Ready for build servers, and large.
- **Use unchecked modes by default.** Nothing stops, including a mistake or a hostile web page.

Costs: process ancestry can be escaped. Codex may not be able to finish revisions in its sandbox; the probe decides.

## Links

[Authority](../../docs/reference/book/04-authority.md)
