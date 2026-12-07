# D-0029: Run v1 on the owner's laptop and two home Macs

- Recorded: 2026-12-07
- Decided by: owner, 2026-12-07, in answer to a question of the [accounts investigation](../investigations/2026/2026-12-07-harness-accounts.md#the-owners-answers): "v1 should be able to run on two of my home macs and my laptop". The agent wrote what follows from it and stated it to the owner, who then answered the two questions below and did not object.
- Topic: Product scope
- Supersedes: the words "on one Mac" in [D-0020](0020-build-v1-for-one-developer.md). The rest of D-0020 stands.
- Superseded by: —

## Decision

The first version must run on three of the owner's Macs: the laptop and two home Macs. It still serves one developer.

The agent reads that as follows:

1. **Each Mac runs its own kiki.** It has its own database, [threads](../../docs/reference/book/appendix-a-glossary.md#thread), [Rex](../../docs/reference/book/appendix-a-glossary.md#rex) server, and [harness](../../docs/reference/book/appendix-a-glossary.md#harness) logins. No Mac knows about another.
2. **A home Mac must work with nobody at its screen.** The owner reaches it over [SSH](../../docs/reference/book/appendix-a-glossary.md#ext-ssh), signs in to the harnesses there, starts threads, and logs out. The threads keep running.
3. **The owner sees a home Mac's terminals in [Rex.app](../../docs/reference/book/appendix-a-glossary.md#rex-app) on the laptop.** The owner called this probable, not final. Rex.app would connect to that Mac's Rex server. Kiki adds nothing for it.
4. **Seeing one Mac's threads from another through kiki stays after v1.** So do build servers, Linux, and starting by itself after a reboot.

## Why

The owner has three Macs and wants long work to run at home. [D-0028](0028-run-threads-under-accounts.md) already keeps each Mac's logins apart, so the accounts design needs no change.

Kiki has no permanent process, and every action is a command. So most of v1 should work over SSH as it is. Three things are not known, and [probes](../../docs/reference/book/15-build-sequencing.md#home-mac-probes) come first:

- whether the Rex server and the agents outlive the SSH session that started them;
- whether a harness can find its login with nobody at the screen; and
- whether Rex.app on the laptop can show an agent's terminal on a home Mac.

## Alternatives and consequences

- **Keep v1 on one Mac.** The home Macs would wait for remote access, which needs a server that v1 does not have.
- **Bring back the headless design of [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md) and [D-0010](0010-define-headless-setup.md).** It adds a [daemon](../../docs/reference/book/appendix-a-glossary.md#ext-daemon) (a program that always runs) and a policy engine, which [D-0025](0025-replace-the-daemon-with-a-watcher.md) removed.

Costs: three probes need a home Mac. One may show that kiki needs a way to keep its server alive. If Rex.app cannot show a home Mac's terminal, the owner must choose another way to answer a harness question there.

## The owner's answers

The owner answered on 2026-12-07.

1. **Is your user logged in at each home Mac's screen, or do you reach them only over SSH?** "assume ssh only"
2. **How do you want to see an agent's terminal on a home Mac?** "Rex.app probably"

## Links

[What v1 must do](../../docs/reference/book/01-orientation.md#what-v1-must-do) · [Home Mac probes](../../docs/reference/book/15-build-sequencing.md#home-mac-probes) · [D-0020](0020-build-v1-for-one-developer.md)
