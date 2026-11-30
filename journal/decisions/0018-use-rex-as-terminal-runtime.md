# D-0018: Host threads in a dedicated Rex server and make kk the terminal client

- Recorded: 2026-11-27
- Decided by: owner, 2026-11-27, for the runtime and for a terminal client; source: the instructions "Instead of herdr, we can use Rex by superlogical as our multiplexer" and, after the investigation, "Please update the docs with the Rex approach and then redesign the client accordingly (should still be a tui)". The agent carrying out those instructions chose the details listed under "Agent choices" below.
- Topic: Terminal runtime ownership and topology
- Supersedes: [D-0004](0004-use-herdr-as-terminal-runtime.md)
- Superseded by: [D-0023](0023-let-rex-app-draw-terminals.md) for the terminal client in v1

## Decision

[Rex](https://www.superlogical.com/rex/docs/installation) is kiki's terminal runtime: the program that runs the
terminals and keeps them alive. [`kkd`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kkd) starts one [dedicated Rex server](../../docs/reference/book/appendix-a-glossary.md#dedicated-rex-server) per
user, with its own [socket](../../docs/reference/book/appendix-a-glossary.md#ext-unix-socket), state directory, and configuration file. Each
[thread](../../docs/reference/book/appendix-a-glossary.md#thread) gets one [Rex session](../../docs/reference/book/appendix-a-glossary.md#rex-session), called a [terminal group](../../docs/reference/book/appendix-a-glossary.md#terminal-group), with [role panes](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#role-pane) for the
[agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent), the [shell](../../docs/reference/book/appendix-a-glossary.md#ext-shell), and an optional kiki UI.

People look at threads through the **[kiki client](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kiki-client)**: a full-screen terminal
UI that `kk attach` opens in any terminal. It draws the terminals from Rex's
data streams, a [thread sidebar](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#thread-sidebar), the [overlay](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#overlay-tui), and approval cards. The [Rex app](../../docs/reference/book/appendix-a-glossary.md#rex-app)
is an optional native viewer. Kiki never needs it.

`kkd` still owns thread identity, the database, [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj) [workspaces](../../docs/reference/book/appendix-a-glossary.md#workspace), approvals,
[harness](../../docs/reference/book/appendix-a-glossary.md#harness) launch and delivery, and every [process](../../docs/reference/book/appendix-a-glossary.md#ext-process) proof. Rex owns the
[PTYs](https://en.wikipedia.org/wiki/Pseudoterminal) and layout. Kiki talks to Rex through its control [API](../../docs/reference/book/appendix-a-glossary.md#ext-api) and links
no Rex code.

### Agent choices

- Run the server with restore off, so a restarted server is empty instead of
  showing old ids with new programs.
- Launch every [role pane](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#role-pane) with no [shell](../../docs/reference/book/appendix-a-glossary.md#ext-shell) and no login wrapper.
- Carry the [provision nonce](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#provision-nonce) in the [launcher](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#pane-launcher)'s arguments, because [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) has no
  per-terminal environment option.
- Keep `kk switch` caller-local by making each [kiki client](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kiki-client) hold its own view
  and by relaying focus requests through [`kkd`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#kkd). No upstream change is needed.
- Treat a role pane moved to another [Rex session](../../docs/reference/book/appendix-a-glossary.md#rex-session) as drift ([`TerminalMoved`](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#terminalmoved)).

## Why

The owner prefers [Rex](../../docs/reference/book/appendix-a-glossary.md#rex)'s multiplexing model and remote support. The
2026-11-27 investigation measured Rex 0.1.0-preview.25 and found that it
closes gaps [Herdr](../../docs/reference/book/appendix-a-glossary.md#ext-herdr) left to kiki. Rex has a server identity, a movable state
directory, one-call provisioning, and a way to turn restore off. A second probe showed
that a terminal client can type, resize, reconnect, and follow a terminal's
output through Rex's [API](../../docs/reference/book/appendix-a-glossary.md#ext-api) without the [Rex app](../../docs/reference/book/appendix-a-glossary.md#rex-app).

Adoption is a contract change, not a validation claim. Every [acceptance gate](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#acceptance-gate)
in the terminal runtime chapter is unproven, and all measurements so far are
from macOS.

## Alternatives and consequences

- **Use the [Rex app](../../docs/reference/book/appendix-a-glossary.md#rex-app) as the only viewer.** Rejected by the owner's instruction
  to keep a terminal UI. It would also drop Linux and SSH-only use for now.
- **Use the user's own Rex server.** Couples kiki's restore and configuration
  policy to unrelated terminals, as D-0004 found for [Herdr](../../docs/reference/book/appendix-a-glossary.md#ext-herdr).

Costs: kiki now builds a terminal client, which it did not need under Herdr.
[Rex](../../docs/reference/book/appendix-a-glossary.md#rex) is closed-source and in preview, so kiki cannot fork it and must
re-measure every claim when the pinned version changes. The public manual
already describes a request key that the tested build does not have.

## Links

- Contract: [Terminal runtime](../../docs/reference/book/13-architecture/terminal-runtime.md), [Interface](../../docs/reference/book/10-interface/spec.md)
- Evidence: [2026-11-27 Rex terminal runtime](../investigations/2026/2026-11-27-rex-terminal-runtime.md)
- Earlier choice: [D-0004](0004-use-herdr-as-terminal-runtime.md)
