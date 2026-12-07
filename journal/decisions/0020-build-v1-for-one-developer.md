# D-0020: Build v1 for one developer on one Mac

- Recorded: 2026-11-30
- Decided by: owner, 2026-11-30, who accepted the agent's recommendation in the [design interview](../investigations/2026/2026-11-30-design-interview.md)
- Topic: Product scope
- Supersedes: the v1 scope in [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md) and [D-0010](0010-define-headless-setup.md), which become designs for after v1
- Superseded by: [D-0029](0029-run-v1-on-three-macs.md), for the words "on one Mac". V1 now runs on the owner's laptop and two home Macs

## Decision

The first version serves one developer, every day, on one Mac. It succeeds when that person runs three or more related agents in one repo for two weeks and stops managing workspaces by hand.

One promise comes from a wider audience: **kiki never loses an uncommitted edit.** [Invariants](../../docs/reference/book/02-invariants.md#no-edit-is-lost) states its limit and what is not yet tested.

Kiki works fully with no screen open and with nobody watching. Every screen action is also a command. Running on a build server, a machine with no login, or Linux comes after v1.

## Why

The earlier scope served three audiences at once: the owner, outside developers, and unattended fleets. It put a policy engine, five ways to run a server, and a second harness in front of the first useful thread. Real use is the only way to learn whether agents cope with files that change under them.

## Alternatives and consequences

- **Outside developers first.** Installation, upgrades, and repair would become essential now.
- **Fleets first.** Policy and audit would become the product.

Cost: the headless setup in D-0009 and D-0010 waits, although the owner asked for it on 2026-11-17.

## Links

[Orientation](../../docs/reference/book/01-orientation.md)
