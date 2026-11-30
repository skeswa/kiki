# D-0027: Start turns through the harness, never by typing

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Harness
- Supersedes: [D-0012](0012-submit-follow-up-prompts-as-user-turns.md); its rule against typing into a terminal stands
- Superseded by: —

## Decision

Kiki starts a turn in an idle agent through the harness's own route: a waiting hook for Claude Code (`asyncRewake`) and `codex queue` for Codex. If a route fails, kiki ends the idle harness and resumes the same conversation with the message as its prompt. It never types into a terminal.

A message counts as delivered when the session's next hook reports a new prompt or turn. While Rex.app shows the terminal, a restart waits up to 10 minutes; the time is configurable.

## Why

Typed text can land in a permission dialog or in a different process. The restart works for both harnesses even if neither native route does.

## Alternatives and consequences

- **Always restart.** One mechanism, and it interrupts the owner each time.
- **Never restart while the owner is looking.** Can stall a tree of agents behind an open window.

Costs: a restart loses a draft in the prompt box. Neither route has been tested.

## Links

[Harness adapter](../../docs/reference/book/13-architecture/harness-adapter.md)
