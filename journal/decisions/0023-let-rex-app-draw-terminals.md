# D-0023: Let Rex.app draw terminals in v1

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Terminal runtime
- Supersedes: the terminal client in [D-0018](0018-use-rex-as-terminal-runtime.md) for v1; the choice of Rex stands
- Superseded by: —

## Decision

Rex still hosts every thread's terminals on a dedicated server. In v1, Rex.app draws them. Kiki's own screen is a small TUI with the thread tree, what needs attention, and approvals. It asks Rex.app to show a thread. The full terminal client comes after v1.

## Why

Drawing terminals needs an emulator in kiki, and it was the largest open terminal risk. Rex.app already does it on the owner's Mac. The tree and the attention list are what nobody else provides.

## Alternatives and consequences

- **Build the full client now.** Works over SSH, and delays daily use.
- **Return to tmux.** Reverses a choice the owner made twice.

Costs: v1 has no view over SSH, and viewing depends on a closed preview app. Opening kiki's server in Rex.app and moving one window are not yet tested.

## Links

[Terminal runtime](../../docs/reference/book/13-architecture/terminal-runtime.md) · [Interface](../../docs/reference/book/10-interface/spec.md)
