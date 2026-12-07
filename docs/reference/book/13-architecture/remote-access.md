# Remote access

This page is a design for [after v1](../appendix-a-glossary.md#after-v1). In [v1](../appendix-a-glossary.md#v1), each Mac runs its own kiki ([D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md)). You use a Mac's [threads](../appendix-a-glossary.md#thread) on that Mac, at its screen or over [SSH](../appendix-a-glossary.md#ext-ssh). No Mac shows another's threads.

The goal: leave a thread running on a build machine, and open it from a laptop. The build machine keeps the files and runs the [agent](../appendix-a-glossary.md#ext-agent). The laptop needs only permission to connect.

**This would need a server.** v1 has no permanent process to answer a request ([D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md)), so remote access must add one on each machine that runs threads. It must keep every [invariant](../02-invariants.md). Two decisions still guide the design: [D-0007](https://github.com/skeswa/kiki/blob/main/journal/decisions/0007-use-portable-user-defined-profiles.md) lets users define profiles, and [D-0008](https://github.com/skeswa/kiki/blob/main/journal/decisions/0008-keep-execution-and-remote-grants-on-the-host.md) keeps work and permissions on the host.

## What belongs to whom

A **host** is a machine that runs [threads](../appendix-a-glossary.md#thread). A **profile** is a named list of hosts that you choose, such as `atlas` for a desktop and a build machine. One host may be in several profiles.

| Owner          | What it keeps                                                                                                                              |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| You            | Each profile's name, permanent id, and list of hosts                                                                                       |
| Viewing device | Its own key for each host, and summaries it was allowed to save                                                                            |
| Host           | Files, [processes](../appendix-a-glossary.md#ext-process), records, [harness](../appendix-a-glossary.md#harness) accounts, and permissions |
| Thread         | Its permanent id, harness settings, and which history the harness may open                                                                 |

A profile keeps its id when it is renamed. Two profiles with the same name have different ids.

Copying a profile to a new device copies its id, name, and host list. It does not copy keys, permissions, accounts, or history. The new device must pair with each host.

In the first remote release, each registered [repo](../appendix-a-glossary.md#ext-repository) belongs to one profile. A parent and its child stay on the same host, so one host can take their [locks](crates.md#locks) in order.

## Finding and resuming work

You could list threads from any folder, for example with `kk --profile atlas ls`. If two [threads](../appendix-a-glossary.md#thread) match a name, kiki shows the host and repo of each and asks. A [Git](../appendix-a-glossary.md#ext-git) address, a display name, or a network address never identifies a thread.

Each window shows one profile at a time. A late reply from another profile is thrown away.

If a host sleeps, the device shows the last summary it was allowed to see, and its time. Changes wait until the host is back. On reconnecting, the host checks permission again, and the device reads the current state. Losing a connection never moves a thread to another machine.

## Harness accounts and conversation history

Creating a thread shows the profile, the host, and the [harness](../appendix-a-glossary.md#harness) account. Signing in on the laptop has no effect on the account that the host uses.

Before an [agent](../appendix-a-glossary.md#ext-agent) starts, the host records its harness settings, the expected account, and which history it may read. It checks all three on every restart and reopen. If the account is different, kiki stops and says which login needs attention.

Two accounts can share one history folder, so a familiar folder proves nothing. To resume a conversation, the host must verify that the same account is signed in. Otherwise it offers an empty session, if the profile allows that login.

Moving old text to a new account is a choice. Kiki must first say what would be sent, and to whom. The [privacy rules](../06-transcript.md#privacy-rules-that-stay) apply.

[D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md) narrows these rules. On one host, a conversation may resume under any [account](harness-adapter.md#accounts) that the owner listed for the harness. Listing the accounts together is the choice. The rules above still hold for an account that is not on that list.

## Connecting and granting access

The first connection to test is [SSH](../appendix-a-glossary.md#ext-ssh) (a secure login to another machine), limited to one kiki command. **Pairing** is the first meeting: the device verifies the host, and the host records the device's key. The host's owner then gives **grants**. Each grant names the actions a device may take and the targets it may use.

Both ends agree on a version before use. If the host's identity changes, they pair again.

### How the host checks a request

For every request the host checks the device, the profile, the action, and the target. It records the device in the [event list](../appendix-a-glossary.md#event-list).

A remote device is not the [owner](../04-authority.md#who-is-calling) just because it connected. A grant to read summaries gives no right to act. Nothing on the host may be exposed by forwarding a local [socket](../appendix-a-glossary.md#ext-unix-socket), because that would skip these checks.

### Summary reads and terminal access

Opening a terminal needs its own grant. Anyone who can type into a terminal can read every file that its user can read. They may also reach every terminal on the [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). Give that grant only to someone you trust with the whole account. Use separate user accounts, or separate machines, to keep profiles apart.

### Approvals and retries

[Destructive commands](../04-authority.md#confirming-destructive-commands) show their plan, ask, and check the plan again, as they do locally. A remote answer stays off until the host can tell that a person gave it.

Suppose you create a [thread](../appendix-a-glossary.md#thread) and the connection drops before the reply. The device retries with the same request id. The host carries out that request once, and returns the first result to an exact retry. It refuses the same id with a different action, target, or arguments.

### When access ends

Every grant has an end time, which the host applies to open connections too. Ending a grant closes what uses it and cancels its waiting requests. Other grants keep working. An action that had already started finishes from its [journal](../appendix-a-glossary.md#operations-journal). Agents are not affected.

Removing a device ends all its grants. If a host is offline, the removal shows as waiting there. Ordinary [SSH](../appendix-a-glossary.md#ext-ssh) logins are managed separately.

## Checks before release

Start with reading summaries. Each kind of access needs these tests on two real hosts before it ships:

| Feature           | What to test                                                                                                                                                  |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Profiles          | Rename one, make a second with the same name, and use equal [thread](../appendix-a-glossary.md#thread) names on two hosts. Each command reaches the right one |
| Reconnecting      | Drop one of two viewers. The [agent](../appendix-a-glossary.md#ext-agent) keeps running, and the viewer later reads fresh state                               |
| Starting an agent | Expire a login, then sign in with the wrong account. The wrong account never receives the old history                                                         |
| Retries           | Drop a reply, then retry twice at once. One effect happens. Change the target, and the retry is refused                                                       |
| Ending access     | End one grant while it is in use. Remove a device while a host is offline                                                                                     |

The [roadmap](../16-roadmap.md#later) lists the steps beyond this.
