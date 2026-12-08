# Commands

[`kk`](appendix-a-glossary.md#kk) is kiki's one program. This chapter says what each command does, who may run it, and what it prints. Other chapters own the ideas: [Threads](03-threads.md), [Authority](04-authority.md), [Cascade](05-cascade.md), and [Arriving](07-publishing.md).

Nothing here is built yet. Commands that touch a [harness](appendix-a-glossary.md#harness) or [Rex.app](appendix-a-glossary.md#rex-app) rely on behavior that is documented, not yet tested; see [Observations](15-build-sequencing.md#observations). Example output shows the plan, not a recording.

Each command names who may run it, in one of these ways:

| Word                                                 | Meaning                                                                                                                                                 |
| ---------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Anyone**                                           | The [owner](appendix-a-glossary.md#owner) or any [agent](appendix-a-glossary.md#ext-agent)                                                              |
| **Own [thread](appendix-a-glossary.md#thread)**      | The owner for any thread; an agent only for its own thread                                                                                              |
| **[Descendants](appendix-a-glossary.md#descendant)** | The owner for any thread; an [autonomous](appendix-a-glossary.md#autonomous) agent for threads that it, or an agent below it, created. Never for itself |
| **Owner**                                            | The owner only                                                                                                                                          |

An agent gets [exit code](appendix-a-glossary.md#ext-exit-code) 3 for anything else. A thread that the owner made on top of a [helper](appendix-a-glossary.md#helper) is outside every agent's reach. [Who is calling](04-authority.md#who-is-calling) explains how kiki tells an agent from the owner.

Every command starts with [catch-up](appendix-a-glossary.md#catch-up), even one that only reads, and starts the [watcher](appendix-a-glossary.md#watcher) if it is missing. Catch-up may finish or undo interrupted work. A command starts only the work it was asked for; the watcher starts whatever else is due. A [workspace](appendix-a-glossary.md#workspace)'s files change only at a [safe moment](appendix-a-glossary.md#safe-moment). [What catch-up does](13-architecture/op-log-watcher.md#what-catch-up-does) has the steps.

## The commands in groups

`kk --help` lists the commands in four groups. The first follows a [thread](appendix-a-glossary.md#thread)'s story: start it, look at it, steer it, and end it.

| Group         | Commands                                                                                                                                                                       |
| ------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Every day     | [`new`](#kk-new), [`ls`](#kk-ls), [`status`](#kk-status), [`prompt`](#kk-prompt), [`switch`](#kk-switch), [`close`](#kk-close), [`inbox`](#kk-inbox), [`approve`](#kk-approve) |
| For agents    | [`done`](#kk-done), [`sync`](#kk-sync), [`wait`](#kk-wait)                                                                                                                     |
| Thread upkeep | [`set`](#kk-set), [`resume`](#kk-resume), [`events`](#kk-events)                                                                                                               |
| Setup         | [`init`](#kk-init), [`repo`](#kk-repo), [`config`](#kk-config), [`account`](#kk-account), [`trash`](#kk-trash)                                                                 |

The owner chose this smaller surface in [D-0038](https://github.com/skeswa/kiki/blob/main/journal/decisions/0038-fold-the-command-surface.md). The help leaves out [`kk watch`](#kk-watch) and the [hidden commands](#hidden-commands), because kiki runs those itself.

## Which thread a command means

Kiki looks in this order and stops at the first answer:

1. the `<thread>` argument: a [thread](appendix-a-glossary.md#thread)'s name, or its `thread_id`;
2. the `KIKI_THREAD` [environment variable](appendix-a-glossary.md#ext-environment-variable), which kiki sets for an [agent](appendix-a-glossary.md#ext-agent);
3. the [workspace](appendix-a-glossary.md#workspace) that holds the current folder;
4. the repo whose main folder holds the current folder, for commands that can work on a whole repo.

Names are looked up in the current repo. If an open and a closed thread share a name, the open one is meant. Use the `thread_id` for a thread in another repo.

Suppose you are in `~/code/shop-kiki-cart/src`. Then [`kk status`](#kk-status) means the thread `cart`. In `~/code/shop`, `kk status` describes the repo.

If a command needs one thread and finds none, it exits with code 2 and suggests [`kk ls`](#kk-ls).

## Naming several threads

Some commands take several [threads](appendix-a-glossary.md#thread) at once: [`kk wait`](#kk-wait), [`kk prompt`](#kk-prompt), [`kk resume`](#kk-resume), and [`kk events`](#kk-events). Each of their words is a **[thread selector](appendix-a-glossary.md#thread-selector)**. Kiki reads a word in this order and stops at the first that fits:

| Word             | Names                                                                                                                                                 |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| `children`       | The open [children](appendix-a-glossary.md#parent-thread) of the current thread                                                                       |
| `cart::`         | The thread `cart` and every open thread below it, parents first. It means what `x::` means in [jj](https://docs.jj-vcs.dev/latest/revsets/#operators) |
| `cart`, or an id | That one thread, as [above](#which-thread-a-command-means)                                                                                            |
| `stopped`        | Every open thread of the current repo that is in that state now. Any word that [`kk wait --for`](#kk-wait) takes works; `closed` names closed threads |

```sh
kk prompt children -m "Finish your revision and stop"
kk wait checkout:: --for finished
kk resume blocked
kk events cart::
```

A selector only names threads. Each command still checks who may act on each thread, and still [asks](#confirmation) before it discards anything.

- A name wins over a state word. So that the two never clash, [`kk new`](#kk-new) refuses a name that is `children` or a state word, with code 2.
- A word that fits nothing is a mistake, with code 2. A word that names no thread right now, such as `children` of a thread with none, names nobody. `kk prompt` and `kk resume` then refuse with code 4, so a script notices.
- With several threads, `kk prompt` and `kk resume` try each one. If any is refused, they list what was done and what was refused, and exit with the first refusal's code.
- [JSON](appendix-a-glossary.md#ext-json) follows what you asked for, not how many threads matched. One thread named by itself prints one object. Any other selector prints a list: `messages` for `kk prompt` and `threads` for `kk resume`.

[`kk close`](#kk-close) takes one thread, or `cart::` for a thread and all below it. No other selector works there, because closing many threads at once is too easy to regret.

## Output for scripts

These rules hold for every command:

- **`--json`** works on every read and on every final result. A command prints one [JSON](appendix-a-glossary.md#ext-json) object on [standard output](appendix-a-glossary.md#ext-standard-streams). [`kk events`](#kk-events) is the exception: it prints one object per line ([JSON Lines](appendix-a-glossary.md#ext-jsonl)).
- **Errors** go to standard error as text. With `--json`, the object on standard output is the error instead:

  ```json
  {
    "error": {
      "code": 4,
      "reason": "agent_cap",
      "message": "5 of 5 agents are live in shop",
      "next": ["kk ls", "kk close <thread>"]
    }
  }
  ```

- **Fields** may be added later. A script should ignore the ones it does not know.
- **Times** use world standard time (UTC), such as `2026-11-30T14:05:00Z`. [Commit](appendix-a-glossary.md#ext-commit) ids are full in JSON and short in text.
- **Color** is never the only sign of a state. [State is readable without color](02-invariants.md#state-is-readable-without-color) has the rule, and [`NO_COLOR`](https://no-color.org/) turns color off.

One [thread](appendix-a-glossary.md#thread) always has the same JSON shape:

```json
{
  "thread_id": "0198c1b2-7a44-7c1e-9f0a-2f1d5f6f3a11",
  "name": "cart-tests",
  "parent": "0198c1a0-11d2-7be0-8a42-90c3f6f0d7aa",
  "created_by": "0198c1a0-11d2-7be0-8a42-90c3f6f0d7aa",
  "lifecycle": "active",
  "arrived_how": null,
  "conditions": ["behind"],
  "agent": "finished",
  "last_hook": "2026-11-30T14:01:20Z",
  "outcome": "done",
  "harness": "claude-code",
  "account": "default",
  "mode": "autonomous",
  "permissions": "reviewed",
  "pinned": false,
  "workspace": "/Users/ana/code/shop-kiki-cart-tests",
  "bookmark": "cart-tests",
  "finished_tip": "5e77a0c1…",
  "synced_base": "c2d81f66…",
  "finished_revisions": 1,
  "unfinished_files": 0,
  "unsaved_files": []
}
```

- `parent` is `null` when the [base](appendix-a-glossary.md#base) is [trunk](appendix-a-glossary.md#ext-trunk).
- `created_by` is `"owner"` or a thread id.
- `lifecycle`, `conditions`, and `agent` use the words in [States](03-threads.md#states).
- `arrived_how` is `"folded"`, `"landed"`, or `null`.
- `unsaved_files` names files that [jj](appendix-a-glossary.md#ext-jj) did not save and does not ignore. Kiki counts them as [unfinished work](appendix-a-glossary.md#unfinished-work); see [Saving before moving](05-cascade.md#saving-before-moving).
- `outcome` is `"done"`, `"blocked"`, `"conflicted"`, or `null` while no turn has ended. [Results from children](13-architecture/harness-adapter.md#results-from-children) says when each applies.
- `account` is the [account](appendix-a-glossary.md#account) that the next launch uses. See [Accounts](13-architecture/harness-adapter.md#accounts).

The examples shorten long commit ids with `…`.

## Exit codes

A program ends with a number, its [exit code](appendix-a-glossary.md#ext-exit-code), that tells a script how it went.

| Code | Meaning                                                                                                                                                                                                    | Example                                                                                                       |
| ---- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| 0    | It worked                                                                                                                                                                                                  | [`kk done`](#kk-done) finished a [revision](appendix-a-glossary.md#ext-revision)                              |
| 1    | The operation failed                                                                                                                                                                                       | The `[done] check` command failed                                                                             |
| 2    | The command was typed wrong, or names something that is not there                                                                                                                                          | [`kk wait cart`](#kk-wait) with no `--for`                                                                    |
| 3    | It needs the [owner](appendix-a-glossary.md#owner) at a [terminal](appendix-a-glossary.md#ext-terminal), or this caller may not do it                                                                      | A [guarded](appendix-a-glossary.md#guarded) [agent](appendix-a-glossary.md#ext-agent) ran [`kk new`](#kk-new) |
| 4    | A condition or a safety rule refused it                                                                                                                                                                    | The [agent cap](appendix-a-glossary.md#agent-cap) is reached                                                  |
| 5    | An outside tool is missing or not answering: [jj](appendix-a-glossary.md#ext-jj), [Rex](appendix-a-glossary.md#rex), [`gh`](appendix-a-glossary.md#ext-gh), or a [harness](appendix-a-glossary.md#harness) | `claude` is not on [`PATH`](appendix-a-glossary.md#ext-environment-variable)                                  |
| 6    | Time ran out                                                                                                                                                                                               | `kk wait --timeout 10m`                                                                                       |

Work that has begun and now waits for something else is a success. For example, [`kk close`](#kk-close) exits with 0 when a [thread](appendix-a-glossary.md#thread) waits for your [approval](appendix-a-glossary.md#approval).

## Confirmation

Four commands can do something you may regret:

- [`kk close`](#kk-close) on unlanded work, when no flag or [gate](appendix-a-glossary.md#gate) setting says what to do with it;
- `kk close <thread>::`, which closes a thread and every thread below it;
- [`kk repo unregister`](#kk-repo);
- [`kk trash empty`](#kk-trash).

Each shows its plan and asks. After you say yes, kiki works out the plan again just before acting. If it changed, kiki stops with code 4 and shows the new one.

```text
$ kk close checkout
checkout has 2 finished revisions that are not on trunk.
  keep    revisions 5e77a0c1, c2d81f66 and bookmark checkout
  end     1 agent, 2 terminals
  trash   ~/code/shop-kiki-checkout (until 2026-12-07), with its ignored files
Close it? [y/N]
```

With no [terminal](appendix-a-glossary.md#ext-terminal), the command refuses with code 3. It names the flag that answers the question, if there is one. There is no `--yes` flag. [Confirming destructive commands](04-authority.md#confirming-destructive-commands) owns the rule.

With no terminal, [`kk`](appendix-a-glossary.md#kk) never asks anything.

## `kk`

[`kk`](appendix-a-glossary.md#kk) with no command opens the [TUI](appendix-a-glossary.md#kk-tui). With no [terminal](appendix-a-glossary.md#ext-terminal), or for an [agent](appendix-a-glossary.md#ext-agent), it prints [`kk ls`](#kk-ls).

**Who:** anyone.

## `kk init`

`kk init` tells kiki to manage the repo in the current folder. Run it in the main folder, not in a [workspace](appendix-a-glossary.md#workspace).

**Who:** [owner](appendix-a-glossary.md#owner).

- [jj](appendix-a-glossary.md#ext-jj) must be installed (code 5) and the folder must be a jj repository (code 4). The message suggests `jj git init --colocate`.
- The repo needs a [trunk](appendix-a-glossary.md#ext-trunk) that is a real [commit](appendix-a-glossary.md#ext-commit). If `trunk()` finds only the empty root, kiki refuses (code 4) and says how to set it.
- It needs no network, no [`gh`](appendix-a-glossary.md#ext-gh), no [harness](appendix-a-glossary.md#harness), and no [Rex](appendix-a-glossary.md#rex). Those matter only when a command uses them.
- It writes nothing in the repo. The record goes in the [state database](13-architecture/schema.md#one-database).
- A second run changes nothing and exits with 0.

```text
$ kk init
shop  ~/code/shop  trunk 4f1c2a90 (main@origin)
Next: kk new -m "what to do"
```

## `kk repo`

`kk repo ls` lists the repos kiki manages. `kk repo unregister` makes kiki forget the current one.

**Who:** [owner](appendix-a-glossary.md#owner).

`kk repo ls` marks a repo whose disk cannot make an [APFS clone](appendix-a-glossary.md#ext-apfs-clone). There, [base updates](appendix-a-glossary.md#base-update) [move files in place](05-cascade.md#when-the-disk-cannot-clone), which is less safe. With `--json`, each repo has `updates_in_place`: `true` once an update has moved files in place there, else `false`.

```text
$ kk repo ls
shop   ~/code/shop        trunk 4f1c2a90  3 open threads
notes  /Volumes/usb/notes trunk 91d0e2b7  1 open thread
       updates move files in place: this disk cannot clone, so they are less safe
```

`unregister` refuses (code 4) while any [thread](appendix-a-glossary.md#thread) is not closed. It then [asks](#confirmation). It forgets the repo and its threads. [Revisions](appendix-a-glossary.md#ext-revision) and [bookmarks](appendix-a-glossary.md#bookmark) stay in [jj](appendix-a-glossary.md#ext-jj). Folders in the [trash](appendix-a-glossary.md#trash) stay for their usual time.

## `kk new`

`kk new` creates a [thread](appendix-a-glossary.md#thread) and starts its [agent](appendix-a-glossary.md#ext-agent). [Creating a thread](03-threads.md#creating-a-thread) has the steps.

```text
kk new [name] [-m <prompt>] [--base <thread>|trunk] [--pin]
       [--harness <name>] [--account <name>] [--mode <mode>]
       [--permissions <setting>] [--over-limit]
```

**Who:** the [owner](appendix-a-glossary.md#owner), and an [autonomous](appendix-a-glossary.md#autonomous) agent. An agent's new thread must sit on its own thread, or on one it may manage.

| Flag            | Meaning                                                                                                                                                                                                                             |
| --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`          | The thread's name and its [bookmark](appendix-a-glossary.md#bookmark). Without it, kiki uses `unnamed-` and some letters and digits. It cannot be `children` or a state word, which [name several threads](#naming-several-threads) |
| `-m`            | The [first prompt](appendix-a-glossary.md#ext-prompt). Without it, the agent starts and waits                                                                                                                                       |
| `--base`        | What the thread sits on. The default is the current thread, or [trunk](appendix-a-glossary.md#ext-trunk) when there is none                                                                                                         |
| `--pin`         | Make it a [pinned thread](appendix-a-glossary.md#pinned-thread), which gets no updates from trunk                                                                                                                                   |
| `--harness`     | `claude-code` or `codex`                                                                                                                                                                                                            |
| `--account`     | The [account](appendix-a-glossary.md#account) to run under. Without it, kiki [chooses one](13-architecture/harness-adapter.md#choosing-an-account)                                                                                  |
| `--mode`        | `autonomous` or `guarded`                                                                                                                                                                                                           |
| `--permissions` | `ask`, `reviewed`, or `unchecked`. Only the owner may name `unchecked`                                                                                                                                                              |
| `--over-limit`  | Start it above the [agent cap](appendix-a-glossary.md#agent-cap). Owner only                                                                                                                                                        |

Defaults come from [Defaults and limits](11-configuration.md#defaults-and-limits). A [child](appendix-a-glossary.md#parent-thread) starts with its parent's mode and [permission setting](appendix-a-glossary.md#permission-setting), and can never be wider.

It refuses with code 4 when:

- an open thread or a bookmark already has the name;
- the repo is at its agent cap;
- the parent has [unfinished work](appendix-a-glossary.md#unfinished-work) and nothing finished. The message names [`kk done`](#kk-done);
- the thread uses [Codex](appendix-a-glossary.md#codex), and its account has no [trust](13-architecture/harness-adapter.md#hook-trust) for kiki's current hooks. The message says `try: kk account trust <name> --harness codex`.

It refuses with code 5 if the [harness](appendix-a-glossary.md#harness) or [Rex](appendix-a-glossary.md#rex) is missing, or if no listed account is signed in on this Mac. If the folder's path is taken, the new folder gets a short suffix. If the agent does not report in, the thread becomes `failed`, kiki undoes what it made, and the command exits with 1.

```text
$ kk new cart-tests -m "Add tests for the cart total"
note: checkout has 3 unfinished files; cart-tests starts without them
cart-tests  on checkout 5e77a0c1  claude-code  autonomous
  ~/code/shop-kiki-cart-tests
Show it: kk switch cart-tests
```

`kk new` never moves what [Rex.app](appendix-a-glossary.md#rex-app) shows. With `--json` it prints the new thread.

## `kk switch`

`kk switch <thread>` shows a [thread](appendix-a-glossary.md#thread)'s [terminals](appendix-a-glossary.md#ext-terminal) in [Rex.app](appendix-a-glossary.md#rex-app), and opens the app if needed. `kk attach` is another name for it. [Showing a thread](13-architecture/terminal-runtime.md#showing-a-thread) says how, and what is not yet tested.

**Who:** [owner](appendix-a-glossary.md#owner).

It changes nothing about the thread. If the app cannot be reached, it exits with 5 and the [agent](appendix-a-glossary.md#ext-agent) keeps working.

## `kk ls`

`kk ls` lists [threads](appendix-a-glossary.md#thread) as a tree, each [child](appendix-a-glossary.md#parent-thread) under its parent.

**Who:** anyone.

- In a managed repo it lists that repo. Elsewhere it lists every repo.
- `--all-repos` lists every repo from anywhere.
- `--all` adds closed threads. It does not change which repos are listed.

```text
$ kk ls
shop  trunk 4f1c2a90  4 of 5 agents live
▸ checkout      ──  ● working    2 finished, 3 files unfinished, last hook 2 min ago
  ├ cart-tests  ↻   ✓ finished   helper, 1 finished, behind
  └ tax-rules   ✗   ◐ blocked    helper, conflicted in src/tax.rs
  docs          ──  ○ idle       pinned
  old-search    ──  · stopped    stale, 1 finished, untouched for 5 weeks
```

Each row holds the name, a [glyph](appendix-a-glossary.md#ext-glyph) for the [base](appendix-a-glossary.md#base), the [agent](appendix-a-glossary.md#ext-agent), and the rest in words. [Glyphs](10-interface/spec.md#glyphs) lists them.

A hung agent shows `working`, because its [process](appendix-a-glossary.md#ext-process) is still there. `last hook` says how long ago it last reported, and kiki never restarts it. With `--json`, `last_hook` holds the time.

[Catch-up](appendix-a-glossary.md#catch-up) reads [jj](appendix-a-glossary.md#ext-jj) and [Rex](appendix-a-glossary.md#rex) first, so a thread whose agent crashed shows `◐ blocked` even if a window is still open. After Rex or the Mac restarts, agents show `· stopped`.

`kk ls` also shows the [repair](03-threads.md#repair) problems that the [watcher](appendix-a-glossary.md#watcher)'s deep checks [saved](13-architecture/schema.md#tables): a missing or doubled terminal, or a [workspace](appendix-a-glossary.md#workspace) that jj no longer knows. It shows when each was checked, as in `terminal missing, checked 14:02`. It does not run those checks itself. [`kk inbox`](#kk-inbox) runs them again before it fixes anything. With `--json`, each thread has `repair_problems`, a list with `kind`, `what`, `found_at`, and `checked_at`.

```json
{
  "repos": [
    {
      "repo_id": "0198c19f-0c31-7d55-b1a4-5f7c0e2b9d10",
      "path": "/Users/ana/code/shop",
      "trunk": "4f1c2a90…",
      "live_agents": 4,
      "live_agents_limit": 5,
      "threads": []
    }
  ]
}
```

`threads` is a flat list of the [thread shape](#output-for-scripts); `parent` gives the tree.

## `kk status`

`kk status [<thread>]` explains one [thread](appendix-a-glossary.md#thread): where it stands, what it waits for, and what you can do.

**Who:** anyone.

It reads an exact [jj operation](appendix-a-glossary.md#ext-operation) and does not touch the files; see [Looking changes nothing](02-invariants.md#looking-changes-nothing). Run `jj st` to see file changes.

```text
$ kk status cart-tests
cart-tests  active, behind     ✓ finished 4 minutes ago
  base      checkout 5e77a0c1 → a1e09d77 waiting: agent has a background task
  work      1 finished revision, tip 77f0be3a, bookmark cart-tests
  agent     claude-code, autonomous, reviewed
  last said "All 12 tests pass. Coupon rounding is covered."
  gates     none
  revisions
    @  9b1c4d20  (empty)
    ●  77f0be3a  Test the cart total with coupons   finished tip
  trunk     4f1c2a90  Upgrade the test runner
```

The `revisions` lines are the thread's own [revisions](appendix-a-glossary.md#ext-revision), newest first. `@` marks the [working revision](appendix-a-glossary.md#working-revision), `●` a [finished revision](appendix-a-glossary.md#finished-revision), and `○` any other. The last line is the newest [trunk](appendix-a-glossary.md#ext-trunk) commit. Use `jj log` to choose revisions in any other way.

With no current thread, it prints the repo's line from [`kk ls`](#kk-ls), the [watcher](appendix-a-glossary.md#watcher)'s state, and the [attention list](appendix-a-glossary.md#attention-list).

The [JSON](appendix-a-glossary.md#ext-json) is the thread shape with these fields added. Any of them may be `null` or empty.

```json
{
  "base": { "thread": "checkout", "commit": "5e77a0c1…" },
  "update": {
    "to": "a1e09d77…",
    "shape": "move",
    "state": "waiting",
    "reason": "background_task"
  },
  "notes_waiting": 1,
  "messages_waiting": 0,
  "last_message": "All 12 tests pass. Coupon rounding is covered.",
  "arrival": null,
  "revisions": [
    {
      "commit": "77f0be3a…",
      "change": "qzvmwktp…",
      "description": "Test the cart total with coupons",
      "working": false,
      "finished": true,
      "empty": false,
      "conflict": false,
      "finished_tip": true
    }
  ],
  "trunk": { "commit": "4f1c2a90…", "description": "Upgrade the test runner" },
  "problems": [
    {
      "kind": "diverged",
      "detail": "merge revision 31b7c0de",
      "choices": []
    }
  ]
}
```

During [`proposed`](appendix-a-glossary.md#proposed), `arrival` holds `target`, `tip`, `state`, `approval`, and the result of each check. `problems` lists what [`kk inbox`](#kk-inbox) would.

## `kk done`

`kk done -m <text>` finishes the [working revision](appendix-a-glossary.md#working-revision): it commits it with that description and moves the [thread](appendix-a-glossary.md#thread)'s [bookmark](appendix-a-glossary.md#bookmark) to it. [Finishing work](03-threads.md#finishing-work) has the rules.

**Who:** own thread.

- If you set `[done] check`, that command runs first. If it fails, nothing is committed, its output is printed, and `kk done` exits with 1.
- It refuses with code 4 when there are no changes, and when the thread is stale, [`diverged`](appendix-a-glossary.md#diverged), or in [`recovery`](appendix-a-glossary.md#recovery). For a stale [workspace](appendix-a-glossary.md#workspace) it names [`kk sync`](#kk-sync).
- It also refuses with code 4 while the working revision or a [revision](appendix-a-glossary.md#ext-revision) beneath it has [conflicts](appendix-a-glossary.md#ext-conflict). Editing files fixes only the working revision. `kk done` prints the command that moves the fix down.
- It refuses once with code 4, reason `undoes_update`, when the [working revision](appendix-a-glossary.md#working-revision) [puts back lines](05-cascade.md#edits-that-undo-an-update) that the last [base update](appendix-a-glossary.md#base-update) replaced. It leaves a [note](appendix-a-glossary.md#note) that names the files. Run `kk done` again if you meant it: it goes ahead, and records the soft event [`base_change_undone`](12-observability.md#attention-events). There is no flag for this.
- If [jj](appendix-a-glossary.md#ext-jj) left a file out, because it is above jj's size limit (1 MiB by default), `kk done` finishes the rest. It names that file, which still counts as [unfinished work](appendix-a-glossary.md#unfinished-work).
- `jj commit` works too. [Catch-up](appendix-a-glossary.md#catch-up) notices it, but `[done] check` does not run.

```text
$ kk done -m "Round coupons to cents"
finished 5e77a0c1  Round coupons to cents
will update: cart-tests, tax-rules
```

```text
$ kk done -m "Fix the tax conflict"
refused: e02b7714 still has a conflict in src/tax.rs
fix the file, then run: jj squash --into e02b7714
```

[Conflicts](05-cascade.md#conflicts) explains why.

```text
$ kk done -m "Rewrite the session loader"
refused: src/session.ts puts back what the last base update replaced
read it again, and redo your edit; or run kk done again if you meant it
```

In [Codex](appendix-a-glossary.md#codex)'s [sandbox](appendix-a-glossary.md#ext-sandbox), committing to a [colocated](appendix-a-glossary.md#ext-colocated-repository) repo failed when measured. [Codex](13-architecture/harness-adapter.md#codex) has the plan, which may make `kk done` leave a request for a [hook](appendix-a-glossary.md#ext-hook) to carry out. Every other [`kk`](appendix-a-glossary.md#kk) command must also write kiki's database from inside that sandbox. [Observation 8](15-build-sequencing.md#observations) tests them all.

## `kk sync`

`kk sync` brings the [thread](appendix-a-glossary.md#thread) up to date with its [base](appendix-a-glossary.md#base) now. An [agent](appendix-a-glossary.md#ext-agent) runs it when [jj](appendix-a-glossary.md#ext-jj) says its [workspace](appendix-a-glossary.md#workspace) is [stale](appendix-a-glossary.md#ext-stale-workspace). Never run `jj workspace update-stale` instead: kiki saves edits first, and jj's own command may remove them from disk.

**Who:** own thread.

It also [folds](appendix-a-glossary.md#fold) any of the thread's [helpers](appendix-a-glossary.md#helper) whose [gates](appendix-a-glossary.md#gate) have passed. It makes the same saves and proofs as any [base update](05-cascade.md#saving-before-moving). If another tool of the same turn is known to be running, it refuses with code 4 and the update waits. It does not fetch from a [remote](appendix-a-glossary.md#ext-remote).

```text
$ kk sync
base checkout 5e77a0c1 → a1e09d77
changed: src/cart.rs, src/money.rs    read these again
conflicts: none
folded: cart-tests 77f0be3a
```

If jj skips a file because the workspace holds an unsaved file with the same name, the output says so and your file stays.

With nothing to do, it says so and exits with 0. It does not wait for checks that are still running.

## `kk wait`

`kk wait` keeps running until [threads](appendix-a-glossary.md#thread) reach a state, so a script does not have to ask again and again.

```text
kk wait [<threads>...] --for <state> [--timeout <time>]
kk wait children [--for <state>] [--timeout <time>]
```

**Who:** anyone.

- `--for` takes any word from [States](03-threads.md#states): an [agent display state](appendix-a-glossary.md#agent-display-states), a lifecycle word, or a [condition](appendix-a-glossary.md#condition). Examples are `finished`, `blocked`, `arrived`, and [`conflicted`](appendix-a-glossary.md#conflicted).
- `<threads>` are [thread selectors](#naming-several-threads). With several threads, it waits for all of them.
- `children` means the current thread's [children](appendix-a-glossary.md#parent-thread). Only this form may leave out `--for`: it then returns when each child's [agent](appendix-a-glossary.md#ext-agent) is `finished`, `blocked`, or `stopped`.
- A thread with a message from [`kk prompt`](#kk-prompt) still waiting does not count as `finished`. So a script can prompt and then wait.
- `ready` is one more word: the thread is [`proposed`](appendix-a-glossary.md#proposed) and its [gates](appendix-a-glossary.md#gate) have passed. It only waits to [arrive](appendix-a-glossary.md#arrive).
- A closed thread that arrived counts as `arrived`.
- If a thread can no longer reach the state, for example because it is `failed`, it exits with 1. Waiting for `ready` also ends with 1 when the gates have failed for the last time.
- `--timeout` takes a time such as `90s`, `10m`, or `1h`. When it runs out, it exits with 6. Without it, there is no limit.

An agent cannot wait for `arrived`, `folded`, or `closed` when that needs its own [safe moment](appendix-a-glossary.md#safe-moment), such as its [helper](appendix-a-glossary.md#helper)'s [fold](appendix-a-glossary.md#fold). The waiting tool call would itself prevent that moment, so `kk wait` refuses with code 4. The agent waits for `ready` and then runs [`kk sync`](#kk-sync), which folds:

```sh
kk close cart-tests && kk wait cart-tests --for ready && kk sync
```

Or it ends its turn, and a [note](appendix-a-glossary.md#note) brings the result.

```text
$ kk wait children
cart-tests  ✓ finished  1 finished revision
tax-rules   ◐ blocked   conflicted in src/tax.rs
```

```json
{
  "reached": true,
  "waited_for": ["finished", "blocked", "stopped"],
  "threads": [
    {
      "name": "cart-tests",
      "agent": "finished",
      "outcome": "done",
      "last_message": "All 12 tests pass. Coupon rounding is covered."
    }
  ]
}
```

Each entry is the thread shape plus `last_message`; the example leaves most fields out. When time runs out, `reached` is `false`.

## `kk prompt`

`kk prompt <threads> -m <text>` gives an [agent](appendix-a-glossary.md#ext-agent) a new message as a [user turn](appendix-a-glossary.md#ext-prompt).

**Who:** [descendants](appendix-a-glossary.md#descendant).

It saves the message and returns. An idle or finished agent is [woken](appendix-a-glossary.md#wake); a working agent gets the message when its turn ends. Kiki never types into a [terminal](appendix-a-glossary.md#ext-terminal). [Starting a turn](13-architecture/harness-adapter.md#starting-a-turn) has the routes, which are documented and not yet tested.

`<threads>` are [thread selectors](#naming-several-threads), so `kk prompt children -m <text>` tells every child at once.

It refuses with code 4 when the [thread](appendix-a-glossary.md#thread) is not `active`, or when its agent is `stopped`. For a stopped agent it names [`kk resume`](#kk-resume).

```text
$ kk prompt cart-tests -m "Also cover an empty cart"
message m-41 saved for cart-tests
```

[`kk events`](#kk-events) shows when it was delivered. If every attempt fails, you get a [notification](12-observability.md#attention-events).

## `kk close`

`kk close <thread>` ends a [thread](appendix-a-glossary.md#thread). What happens to its work depends on the thread. [Closing a thread](03-threads.md#closing-a-thread) and [Arriving](07-publishing.md) own the rules.

```text
kk close <thread>[::] [--fold | --keep] [--pr] [--unfinished]
kk close <thread> --cancel
kk close <thread> --landed [--as <commit>]
```

**Who:** [descendants](appendix-a-glossary.md#descendant). An [agent](appendix-a-glossary.md#ext-agent) can never close its own thread: it stops, and the [owner](appendix-a-glossary.md#owner) or its [parent](appendix-a-glossary.md#parent-thread) closes it.

| The thread has                                                      | What `kk close` does                                                                                                                                                                                                         |
| ------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Work that [landed](appendix-a-glossary.md#land), or no changes ever | [Cleanup](appendix-a-glossary.md#cleanup)                                                                                                                                                                                    |
| [Unfinished work](appendix-a-glossary.md#unfinished-work)           | Refuses (code 4) and names [`kk done`](#kk-done) and `--unfinished`                                                                                                                                                          |
| Finished work and no parent thread                                  | Asks, runs any [gates](appendix-a-glossary.md#gate) for [trunk](appendix-a-glossary.md#ext-trunk), then keeps [revisions](appendix-a-glossary.md#ext-revision) and [bookmark](appendix-a-glossary.md#bookmark) and cleans up |
| The same, with `approval = "pr"` for trunk                          | Proposes to trunk with a [pull request](appendix-a-glossary.md#ext-pull-request), as `--pr` does                                                                                                                             |
| Finished work, made by an agent                                     | [Folds](appendix-a-glossary.md#fold) it into its parent                                                                                                                                                                      |
| Finished work, made by the owner                                    | Asks whether to fold or keep                                                                                                                                                                                                 |

| Flag           | Meaning                                                                                                                                 |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| `--fold`       | Fold into the parent thread                                                                                                             |
| `--keep`       | Do not fold and run no gates. Keep the revisions and the bookmark; children move to this thread's [base](appendix-a-glossary.md#base)   |
| `--pr`         | Propose to trunk through a pull request. Owner only, and only with `[github] prs = true`                                                |
| `--unfinished` | Save unfinished work in [jj](appendix-a-glossary.md#ext-jj) as its own revision, which is never folded                                  |
| `--cancel`     | Drop the wish to [arrive](appendix-a-glossary.md#arrive). A [`proposed`](appendix-a-glossary.md#proposed) thread becomes `active` again |
| `--landed`     | Say that the work is on trunk, when kiki did not notice. Owner only, and it goes with no flag but `--as`                                |

It refuses with code 4 when:

- a child is running, which means it has a live [harness](appendix-a-glossary.md#harness), idle or not, and the thread was not named as `<thread>::`;
- the thread has unsaved files, even with `--unfinished`. The message names them. Add them to `.gitignore`, raise jj's size limit, or move them;
- its agent is `working`. For a hung agent, end it in its terminal first;
- the thread is [`diverged`](appendix-a-glossary.md#diverged), `updating`, or in [`recovery`](appendix-a-glossary.md#recovery), or its work would fold and has [conflicts](appendix-a-glossary.md#ext-conflict);
- `--keep` would leave a child with conflicts. The message names the child;
- `--pr` is used on a thread that has a parent.

An agent also gets code 3 when the owner made a thread on top of the [helper](appendix-a-glossary.md#helper). Only the owner may close that helper.

With `--keep`, children move by ordinary [base updates](appendix-a-glossary.md#base-update), each at its own [safe moment](appendix-a-glossary.md#safe-moment). The thread stays `closing` until all have moved.

Finished work goes through its gates first, unless you pass `--keep`. A [root thread](appendix-a-glossary.md#root-thread) uses the gates for trunk, and then its revisions and bookmark wait for you to land. [Checks](appendix-a-glossary.md#check) run in the background, and [catch-up](appendix-a-glossary.md#catch-up) collects their results; see [Checks](07-publishing.md#checks). `kk close` does what it can at once and does not wait for gates. It exits with 0 as soon as the thread is `proposed`, and says so. With no gates and an idle parent, the fold may happen at once.

If the parent's agent ran it, the fold happens at that agent's next safe moment, or when it runs [`kk sync`](#kk-sync). A [note](appendix-a-glossary.md#note) says whether it folded or failed. The owner can follow with [`kk wait <thread> --for arrived`](#kk-wait).

After a failed check the thread is `active` again and still wants to arrive. When its agent next finishes a tip and ends its turn, kiki proposes it again, up to `check_attempts`. You need no new `kk close`; a new one resets the count.

**A thread and all below it.** `kk close cart::` closes `cart` and every open thread below it, deepest first. It always asks, so it needs a [terminal](appendix-a-glossary.md#ext-terminal), and it is owner only. The `::` is the [thread selector](#naming-several-threads) for a thread and all below it.

An agent closes its helper:

```text
$ kk close cart-tests
proposed  77f0be3a, 1 revision, onto checkout
gates     1 check running: cargo test -p cart
next      end your turn, or wait for ready and run kk sync
```

The owner closes one that has no gates and an idle parent:

```text
$ kk close tax-rules
folded    e02b7714, 2 revisions, into checkout
before    checkout was 5e77a0c1, tax-rules was e02b7714
trash     ~/code/shop-kiki-tax-rules (until 2026-12-07)
```

Kiki records the jj operations of a fold. The `before` line names the old tips, in case you want to undo it with jj. Kiki suggests no undo command until a probe shows that one is safe.

**When kiki missed a landing.** `kk close <thread> --landed` tells kiki that the thread's work is on trunk, when [landing detection](07-publishing.md#noticing-a-landing) missed it. One cause is a [squash](appendix-a-glossary.md#ext-squash) in which a reviewer changed the same line.

`--as <commit>` names the trunk [commit](appendix-a-glossary.md#ext-commit) that holds the work. The default is the newest trunk commit. Kiki refuses with code 4 if the commit is not on trunk, or if the thread's parent has not [landed](appendix-a-glossary.md#land). Kiki then moves the children's own revisions onto it, and cleans up as for any landing. A thread with newer work stays `active`, and that work moves onto trunk.

```text
$ kk close offline-sync --landed
offline-sync  e02b7714 landed as 4f1c2a90
```

## `kk approve`

`kk approve <thread>` says yes to [proposed](appendix-a-glossary.md#proposed) work that waits for a `human` [approval](appendix-a-glossary.md#approval). See [Approval](07-publishing.md#approval).

**Who:** [owner](appendix-a-glossary.md#owner).

- It prints the exact tip and the changed files, and approves that tip only.
- `--reject -m <reason>` says no. The [thread](appendix-a-glossary.md#thread) becomes `active` again, with your reason.
- It refuses with code 4 if the thread is not waiting for you, or if its tip changed.

```text
$ kk approve tax-rules
tax-rules  e02b7714  2 revisions, 4 files, +61 −12
approved; fold waiting for a safe moment of checkout
```

## `kk resume`

`kk resume <thread>` brings an [agent](appendix-a-glossary.md#ext-agent) back in the same conversation. The [thread](appendix-a-glossary.md#thread)'s state says how:

| The thread is                         | What `kk resume` does                                                                                                                      |
| ------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `closed`                              | Reopens it: a new [workspace](appendix-a-glossary.md#workspace) at the same path, then the agent. See [Reopening](03-threads.md#reopening) |
| Open, with a stopped or crashed agent | Starts the agent again in the same workspace. See [Restarting an agent](03-threads.md#restarting-an-agent)                                 |
| Open, with an idle or finished agent  | Ends the agent first, then starts it again. A draft in its [prompt](appendix-a-glossary.md#ext-prompt) box is lost                         |
| Open, with a `working` agent          | Refuses with code 4. To resume a hung agent, first end it in its [terminal](appendix-a-glossary.md#ext-terminal)                           |

```text
kk resume [<threads>...] [--account <name>] [--over-limit]
kk resume --all [--account <name>] [--over-limit]
```

**Who:** [descendants](appendix-a-glossary.md#descendant). `--all` and `--over-limit` are [owner](appendix-a-glossary.md#owner) only.

`<threads>` are [thread selectors](#naming-several-threads). Each thread named is resumed in the way its own state asks for.

For every thread:

- It refuses with code 4 at the [agent cap](appendix-a-glossary.md#agent-cap). The owner may pass `--over-limit`.
- The [JSON](appendix-a-glossary.md#ext-json) has `resumed`, which is `reopened` or `restarted`.

For a closed thread:

- A [landed](appendix-a-glossary.md#land) thread starts at the current [trunk](appendix-a-glossary.md#ext-trunk), so squashed work is not repeated. A [folded](appendix-a-glossary.md#fold) one starts at its [parent](appendix-a-glossary.md#parent-thread)'s tip. Any other starts at its own [finished tip](appendix-a-glossary.md#finished-tip).
- [`kk events`](#kk-events) lists the old [revision](appendix-a-glossary.md#ext-revision) ids.
- Ignored files such as `.env` come back if the folder is still in the [trash](appendix-a-glossary.md#trash).
- It refuses with code 4 if something else is at that path.
- It refuses `--account` with code 2. A reopened thread keeps its [account](appendix-a-glossary.md#account); resume it first, then move it.
- If the agent does not report in, the thread stays closed. The new folder goes to the trash only if it has no edits; otherwise it is kept and [`kk inbox`](#kk-inbox) lists it.

For an open thread:

- `--account` moves the thread to that account and resumes the same conversation there. This is a [handoff](appendix-a-glossary.md#handoff) by hand. Without the flag, the thread keeps its account if that one is [usable](13-architecture/harness-adapter.md#choosing-an-account).
- A turn that a [usage limit](13-architecture/harness-adapter.md#at-a-usage-limit) ended is over. So that agent may be resumed, under the checks for an idle one.

`kk resume --all` resumes every open thread whose agent is stopped or crashed, for example after a reboot. It starts agents until the cap is reached and lists the rest, with code 4 if any are left. It never reopens a closed thread.

## `kk set`

`kk set <thread>` changes a [thread](appendix-a-glossary.md#thread)'s settings.

**Who:** [owner](appendix-a-glossary.md#owner).

| Flag                      | Takes effect                                                                                                                    |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `--mode <mode>`           | At once                                                                                                                         |
| `--permissions <setting>` | At the next [`kk resume`](#kk-resume), because kiki only chooses the mode a [harness](appendix-a-glossary.md#harness) starts in |
| `--pin`, `--no-pin`       | With the next [trunk update](appendix-a-glossary.md#base-update)                                                                |
| `--base trunk`            | At once. It goes alone, with no other flag                                                                                      |

A [child](appendix-a-glossary.md#parent-thread) can never be wider than its parent. So narrowing a parent narrows its [descendants](appendix-a-glossary.md#descendant), and widening a child past its parent is refused with code 4.

`--base trunk` makes a child stop following its parent. Its [base](appendix-a-glossary.md#base) becomes the [trunk](appendix-a-glossary.md#ext-trunk) [commit](appendix-a-glossary.md#ext-commit) it sits on, and it keeps all its [revisions](appendix-a-glossary.md#ext-revision). [Detaching](03-threads.md#detaching) says what that means for revisions that came from the parent.

- `trunk` is the only base it takes; any other is refused with code 2. The [roadmap](16-roadmap.md) lists moving a thread to another parent.
- It refuses with code 4 if the thread already sits on trunk, or is in the middle of an update or a close.

```text
$ kk set cart-tests --base trunk
cart-tests no longer follows checkout; its base is trunk 4f1c2a90
1 revision from checkout is now its own
```

## `kk inbox`

`kk inbox` lists everything that waits for a person, and the choices for each. It is the one place to look when kiki needs you, because [kiki never guesses](02-invariants.md#kiki-never-guesses). It holds two kinds of item:

- **Problems that [repair](03-threads.md#repair) can fix**, each with its choices. That chapter lists the kinds.
- **The rest of the [attention list](appendix-a-glossary.md#attention-list)**: [proposed](appendix-a-glossary.md#proposed) work that waits for your [approval](appendix-a-glossary.md#approval), blocked and crashed [agents](appendix-a-glossary.md#ext-agent), [conflicts](appendix-a-glossary.md#ext-conflict), and failed [checks](appendix-a-glossary.md#check). Only waiting work has choices: `approve` and `reject`. Each other line names the command to run next.

```text
kk inbox
kk inbox <thread> [--choose <choice>] [-m <reason>]
```

**Who:** [descendants](appendix-a-glossary.md#descendant). An agent may take only repair choices that discard nothing; the others are the [owner](appendix-a-glossary.md#owner)'s. Ending one of two [harness](appendix-a-glossary.md#harness) [processes](appendix-a-glossary.md#ext-process) is one of those. `approve` and `reject` are owner only, as [`kk approve`](#kk-approve) is.

- `kk inbox` with no [thread](appendix-a-glossary.md#thread) only lists. It asks Rex and jj itself, and does not rely on what the [watcher saved](03-threads.md#repair). With nothing to list, it prints `nothing waits for you`.
- `kk inbox <thread>` asks which choice to take. With no [terminal](appendix-a-glossary.md#ext-terminal) it lists them and exits with 3.
- `kk inbox <thread> --choose <choice>` takes one without asking.
- `--choose approve` does what `kk approve <thread>` does. `--choose reject` needs `-m <reason>` and does what `kk approve <thread> --reject` does.

A repair is an [operation](13-architecture/op-log-watcher.md#finishing-interrupted-work) like any other. It waits for a [safe moment](appendix-a-glossary.md#safe-moment), saves, and looks again. If what it showed is no longer true, it stops with code 4. A copy that was not chosen stays in the [recovery copies](appendix-a-glossary.md#recovery-copy) for as long as [trash](appendix-a-glossary.md#trash) does.

Some problems belong to no thread: an operation that is stuck, a bad [Rex](appendix-a-glossary.md#rex) server, or a trash entry with a late edit. `kk inbox` lists them, and after a Rex restart it points to [`kk resume --all`](#kk-resume).

```text
$ kk inbox
tax-rules: an update could not prove that src/tax.rs was kept
  restore         put the 3 saved files in a new revision
  keep-a1         use copy 61aa3f02, set e02b7714 aside    owner only
  keep-b7         use copy e02b7714, set 61aa3f02 aside    owner only
cart-tests: its proposed work waits for your approval
  approve         let the work go on    owner only
  reject          send it back, with -m <reason>    owner only
checkout: agent crashed
  kk resume checkout
```

The [JSON](appendix-a-glossary.md#ext-json) has two lists. `problems` holds the repair problems, each with `kind`, `detail`, and `choices`. `waiting` holds the other items in the attention list's shape, each with its own `choices`, which is empty unless work waits for approval.

## `kk events`

`kk events` prints kiki's [event list](appendix-a-glossary.md#event-list): what happened, when, and who did it. See [Events](12-observability.md#events).

**Who:** anyone.

- It shows the current repo. `kk events <threads>` keeps the [threads](appendix-a-glossary.md#thread) that those [selectors](#naming-several-threads) name.
- `--follow` keeps printing new events. Otherwise it prints the stored ones and stops.
- `--since <cursor>` starts just after that event. The [cursor](appendix-a-glossary.md#ext-cursor) is an event's `seq` number. Gaps in the numbers are normal.

```text
$ kk events --since 1041
1042  14:05:11  tax-rules   kiki      conflicted       src/tax.rs
1043  14:05:40  cart-tests  checkout  message_saved    m-41
```

With `--json`, each line is one object:

```json
{
  "seq": 1042,
  "time": "2026-11-30T14:05:11Z",
  "repo_id": "0198c19f-0c31-7d55-b1a4-5f7c0e2b9d10",
  "thread_id": "0198c1b3-5e02-7a90-8d17-c44b1e0a6f25",
  "actor": "kiki",
  "kind": "conflicted",
  "detail": { "paths": ["src/tax.rs"] }
}
```

The example is spread over lines to be easy to read. A real event takes one line.

## `kk trash`

`kk trash` works with folders that [cleanup](appendix-a-glossary.md#cleanup) put away. See [Cleanup and trash](03-threads.md#cleanup-and-trash).

**Who:** [owner](appendix-a-glossary.md#owner).

- `kk trash ls` lists entries, their sizes, and the day each is deleted. An entry that changed after cleanup shows `late edit` and is not deleted by age.
- Ignored files, such as `.env`, go to the [trash](appendix-a-glossary.md#trash) with their folder and are deleted with it.
- `kk trash restore <entry>` moves a folder back to its old path, as a plain folder. It refuses with code 4 if the path is taken. To get a working [thread](appendix-a-glossary.md#thread), use [`kk resume`](#kk-resume).
- `kk trash empty` deletes every entry now, after it [asks](#confirmation). The plan names each entry with a late edit.

```text
$ kk trash ls
ENTRY  THREAD      SIZE    DELETED ON
t-12   cart-tests  212 MB  2026-12-07
```

## `kk watch`

`kk watch` is the [watcher](appendix-a-glossary.md#watcher). You rarely run it: any command starts it in the background. So `kk --help` does not list it. See [The watcher](13-architecture/op-log-watcher.md#the-watcher).

**Who:** anyone for `kk watch` and `--status`; [owner](appendix-a-glossary.md#owner) for `--stop`.

- `kk watch` runs the watcher here. If one is already running, it says so and exits with 0.
- `--status` says whether it runs, and when it last [caught up](appendix-a-glossary.md#catch-up).
- `--stop` stops it. The next [`kk`](appendix-a-glossary.md#kk) command starts it again, except another `--status` or `--stop`.

## `kk config`

`kk config` reads the [configuration](11-configuration.md). Change it with an editor.

**Who:** [owner](appendix-a-glossary.md#owner).

- `kk config get <key>` prints the value used here, such as `kk config get limits.live_agents`.
- `kk config show` prints every key, its value, and where it came from: `default`, `user`, or `repo`. It also lists mistakes in the file.
- `kk config path` prints the file's path.

## `kk account`

`kk account` shows the [accounts](appendix-a-glossary.md#account) that your [harnesses](appendix-a-glossary.md#harness) may run under, starts a harness's own sign-in, and has you trust kiki's [Codex](appendix-a-glossary.md#codex) hooks. [Accounts](13-architecture/harness-adapter.md#accounts) has the rules.

**Who:** [owner](appendix-a-glossary.md#owner).

- `kk account ls` lists the accounts in the [configuration](11-configuration.md#accounts). For each one it asks the harness whether it is signed in on this Mac, and when that login ends. For a Codex account it also says whether kiki's [hooks are trusted](13-architecture/harness-adapter.md#hook-trust) there.
- `kk account trust <name>` has you trust kiki's Codex hooks under one account. `--harness codex` is the only harness that needs it, and the default for this command.
- `kk account login <name>` signs in to one account. `--harness` names the harness; the default is [`[defaults] harness`](11-configuration.md#defaults-and-limits). Words after `--` go to the harness's own command.

```text
$ kk account ls
claude-code
  default  signed in as ana@example.com    until 2027-02-11  2 live  ~/.claude
  second   signed in as ana@work.example   until 2027-01-30  1 live  ~/.local/share/kiki/accounts/claude-code/second
           usage limit seen at 14:02; no new work here until 19:02
codex
  default  signed in                                          0 live  ~/.codex  hooks trusted
  extra    signed in                                          0 live  ~/.local/share/kiki/accounts/codex/extra
           hooks not trusted: kk account trust extra --harness codex
```

`kk account login` does this:

1. It checks that the name is in that harness's `accounts` list. If not, it exits with code 2 and names the key.
2. It makes the [account folder](appendix-a-glossary.md#account-folder) and its links, if they are missing. For `default` it makes nothing.
3. It runs the harness's own command in your [terminal](appendix-a-glossary.md#ext-terminal), pointed at that folder: `claude auth login` or `codex login`. Kiki sees nothing that you type, and stores nothing.
4. It asks the harness who is signed in, and prints the answer.

- It needs a terminal. With none, it exits with code 3.
- **Use a private browser window for a second account.** A browser that is signed in to claude.ai is said to finish as that account without asking (not yet tested). Step 4 shows such a mistake.
- Over [SSH](appendix-a-glossary.md#ext-ssh), as on a home Mac, there is no browser. For Codex, pass its own flag: `kk account login second --harness codex -- --device-auth`. Claude Code is said to keep the login in a file in the [account folder](appendix-a-glossary.md#account-folder) then, because it cannot reach the [Keychain](appendix-a-glossary.md#ext-keychain) (documented, not yet tested).
- A login ends on a fixed date, and using the harness does not move it. `kk account ls` shows the date, so sign in again before then.
- There is no command to sign out or to remove an account. Use the harness's own, such as `claude auth logout`, with the folder that `kk account ls` prints.

With `--json`, `kk account ls` prints one object:

```json
{
  "harnesses": [
    {
      "harness": "claude-code",
      "accounts": [
        {
          "name": "second",
          "folder": "/Users/ana/.local/share/kiki/accounts/claude-code/second",
          "signed_in": true,
          "signed_in_as": "ana@work.example",
          "login_ends": "2027-01-30T17:04:11Z",
          "live_agents": 1,
          "limit_seen": "2026-12-07T14:02:00Z",
          "limit_until": "2026-12-07T19:02:00Z",
          "hooks_trusted": null
        }
      ]
    }
  ]
}
```

`signed_in_as` and `login_ends` are `null` when the harness does not report them. `hooks_trusted` is `true` or `false` for a Codex account, and `null` for a harness that needs no trust.

`kk account trust` does this:

1. It checks that the name is in Codex's `accounts` list, as `login` does.
2. It opens Codex under that account in a [Rex](appendix-a-glossary.md#rex) terminal, with kiki's hooks loaded, and shows it to you.
3. It asks you to run `/hooks` in Codex and trust kiki's hooks. Kiki never answers for you.
4. When kiki receives a `SessionStart` from its hook, it records the trust for this definition and account, ends that Codex, and prints the result.

- It needs a terminal, so it works over [SSH](appendix-a-glossary.md#ext-ssh). With no terminal it exits with code 3.
- Trust once on each Mac, for each Codex account. Trust again after a kiki upgrade that changes the hooks: [`kk new`](#kk-new) then refuses until you do.
- Kiki never uses Codex's flag that skips trust. [Hook trust](13-architecture/harness-adapter.md#hook-trust) explains why.

## Hidden commands

Kiki runs these itself. They are not shown in help, and their flags may change.

- `kk hook <event>` is what a [harness](appendix-a-glossary.md#harness) runs at its [hooks](appendix-a-glossary.md#ext-hook). It [never blocks](13-architecture/harness-adapter.md#hooks-never-block) a tool. It refuses only a prompt that [arrives](appendix-a-glossary.md#arrive) while kiki is moving files for too long.
- `kk hook wait` is the background hook that can start a turn in an idle [Claude Code](appendix-a-glossary.md#claude-code) session.
- `kk launch <thread> <attempt>` runs in the [agent terminal](appendix-a-glossary.md#agent-terminal) and becomes the harness. It also [points the harness at the thread's account](13-architecture/harness-adapter.md#launching-under-an-account). Only the first claim of an attempt starts an [agent](appendix-a-glossary.md#ext-agent); see [Launching an agent once](13-architecture/terminal-runtime.md#launching-an-agent-once). It refuses with code 4 a Codex thread whose account has no [hook trust](13-architecture/harness-adapter.md#hook-trust).
- `kk launch-trust <request>` runs in the Rex terminal that [`kk account trust`](#kk-account) opens. It becomes Codex under that account, with kiki's hooks loaded, so that you can trust them.

## Commands after v1

[V1](appendix-a-glossary.md#v1) has no command for transcripts, comments, descriptions written by a [model](appendix-a-glossary.md#ext-model), policy rules, or [remote](appendix-a-glossary.md#ext-remote) access. The [roadmap](16-roadmap.md) lists them. Kiki never merges a [pull request](appendix-a-glossary.md#ext-pull-request) or shows [CI](appendix-a-glossary.md#ext-ci) results: use [`gh`](appendix-a-glossary.md#ext-gh).
