# D-0038: Fold `kk`'s commands into fewer verbs

- Recorded: 2026-12-08
- Decided by: owner, 2026-12-08, in a design session with Claude. The owner approved all seven ideas and chose the names `kk inbox` and `cart::`, and to remove old names. Claude chose the details marked "Claude's choice" below.
- Topic: Commands
- Supersedes: —
- Superseded by: —

## Decision

[`kk`](../../docs/reference/book/appendix-a-glossary.md#kk) had 24 commands in one flat list. Six verbs now tell the story: `new`, `ls`, `prompt`, `done`, `close`, and `inbox`. Special cases fold into them:

| Before                                   | After                                                                                                                                                                |
| ---------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `kk log`                                 | [`kk status`](../../docs/reference/book/09-commands.md#kk-status) lists the [revisions](../../docs/reference/book/appendix-a-glossary.md#ext-revision)               |
| `kk detach <thread>`                     | [`kk set <thread> --base trunk`](../../docs/reference/book/09-commands.md#kk-set)                                                                                    |
| `kk reopen`, `kk restart`                | [`kk resume`](../../docs/reference/book/09-commands.md#kk-resume); the [thread](../../docs/reference/book/appendix-a-glossary.md#thread)'s state says which it means |
| `kk landed <thread>`                     | [`kk close <thread> --landed`](../../docs/reference/book/09-commands.md#kk-close)                                                                                    |
| `kk repair`                              | [`kk inbox`](../../docs/reference/book/09-commands.md#kk-inbox), which also lists work that waits for the owner's approval                                           |
| `--children`, `--with-children`, `--all` | One [thread selector](../../docs/reference/book/09-commands.md#naming-several-threads): `cart::`, `children`, or a state word such as `stopped`                      |
| `kk watch` in the help                   | Hidden, like the other commands that kiki runs itself                                                                                                                |
| One flat help list                       | Help in groups: daily use, for agents, thread upkeep, and setup                                                                                                      |

Old names are removed, with no aliases. `kk approve`, `kk sync`, `kk wait`, `kk switch`, and `kk events` stay as they are.

Claude's choices, open to change:

- the name `resume`, and `--landed` as a flag of `kk close`;
- `--base` accepts only `trunk`;
- a state word cannot be a new thread's name;
- `kk close` takes only `cart::`, not the other selectors, because closing many threads at once is too easy to regret;
- `kk events --thread` also becomes a selector;
- `kk ls --all` stays, because `closed` threads are hidden by default; and
- `kk resume --all` stays, because "stopped or crashed" is not one state word.

## Why

The owner found the surface too wide to learn, and asked for a few strong verbs with a clear story. Many commands were one idea under two names. `reopen` and `restart` both bring an [agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent) back in the same conversation. `approve`, `repair`, and `landed` all answer something kiki will not guess. Each command also had its own flag for "several threads".

Nothing is released and the owner is the only user, so removing names costs little now and more later.

## Alternatives and consequences

- **Hidden aliases for old names.** Rejected by the owner: every alias would stay in the book and the tests.
- **`cart+` or shared flags for selectors.** Rejected by the owner: `cart::` matches what `x::` means in [jj](../../docs/reference/book/appendix-a-glossary.md#ext-jj).
- **Merge `kk switch` into `kk resume`.** Rejected: `switch` changes nothing, and `resume` may start an agent.

Cost: a selector can name many threads at once. A command that discards work must still show its plan and [ask](../../docs/reference/book/09-commands.md#confirmation), so that [kiki never guesses](../../docs/reference/book/02-invariants.md#kiki-never-guesses).

## Links

[Commands](../../docs/reference/book/09-commands.md) · [Issue #68](https://github.com/skeswa/kiki/issues/68)
