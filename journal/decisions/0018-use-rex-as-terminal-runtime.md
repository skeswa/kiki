# D-0018: Host threads in a dedicated Rex server and make kk the terminal client

- Recorded: 2026-11-27
- Decided by: owner, 2026-11-27, for the runtime and for a terminal client; source: the instructions "Instead of herdr, we can use Rex by superlogical as our multiplexer" and, after the investigation, "Please update the docs with the Rex approach and then redesign the client accordingly (should still be a tui)". The agent carrying out those instructions chose the details listed under "Agent choices" below.
- Topic: Terminal runtime ownership and topology
- Supersedes: [D-0004](0004-use-herdr-as-terminal-runtime.md)
- Superseded by: —

## Decision

[Rex](https://www.superlogical.com/rex/docs/installation) is kiki's terminal runtime: the program that runs the
terminals and keeps them alive. `kkd` starts one dedicated Rex server per
user, with its own socket, state directory, and configuration file. Each
thread gets one Rex session, called a terminal group, with role panes for the
agent, the shell, and an optional kiki UI.

People look at threads through the **kiki client**: a full-screen terminal
UI that `kk attach` opens in any terminal. It draws the terminals from Rex's
data streams, a thread sidebar, the overlay, and approval cards. The Rex app
is an optional native viewer. Kiki never needs it.

`kkd` still owns thread identity, the database, jj workspaces, approvals,
harness launch and delivery, and every process proof. Rex owns the
[PTYs](https://en.wikipedia.org/wiki/Pseudoterminal) and layout. Kiki talks to Rex through its control API and links
no Rex code.

### Agent choices

- Run the server with restore off, so a restarted server is empty instead of
  showing old ids with new programs.
- Launch every role pane with no shell and no login wrapper.
- Carry the provision nonce in the launcher's arguments, because Rex has no
  per-terminal environment option.
- Keep `kk switch` caller-local by making each kiki client hold its own view
  and by relaying focus requests through `kkd`. No upstream change is needed.
- Treat a role pane moved to another Rex session as drift (`TerminalMoved`).

## Why

The owner prefers Rex's multiplexing model and remote support. The
2026-11-27 investigation measured Rex 0.1.0-preview.25 and found that it
closes gaps Herdr left to kiki: a server identity, a movable state directory,
one-call provisioning, and a way to turn restore off. A second probe showed
that a terminal client can type, resize, reconnect, and follow a terminal's
output through Rex's API without the Rex app.

Adoption is a contract change, not a validation claim. Every acceptance gate
in the terminal runtime chapter is unproven, and all measurements so far are
from macOS.

## Alternatives and consequences

- **Use the Rex app as the only viewer.** Rejected by the owner's instruction
  to keep a terminal UI. It would also drop Linux and SSH-only use for now.
- **Use the user's own Rex server.** Couples kiki's restore and configuration
  policy to unrelated terminals, as D-0004 found for Herdr.

Costs: kiki now builds a terminal client, which it did not need under Herdr.
Rex is closed-source and in preview, so kiki cannot fork it and must
re-measure every claim when the pinned version changes. The public manual
already describes a request key that the tested build does not have.

## Links

- Contract: [Terminal runtime](../../docs/reference/book/13-architecture/terminal-runtime.md), [Interface](../../docs/reference/book/10-interface/spec.md)
- Evidence: [2026-11-27 Rex terminal runtime](../investigations/2026/2026-11-27-rex-terminal-runtime.md)
- Earlier choice: [D-0004](0004-use-herdr-as-terminal-runtime.md)
