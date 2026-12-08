# Storyboard

This is one made-up week with kiki. It shows how the parts fit together and adds no rules. If it disagrees with another chapter, that chapter is right.

Nothing here is built. What [Claude Code](../appendix-a-glossary.md#claude-code), [Codex](../appendix-a-glossary.md#codex), and [Rex.app](../appendix-a-glossary.md#rex-app) do in this story is documented, not yet tested; see [Observations](../15-build-sequencing.md#observations). Printed output shows the facts kiki reports, in a likely shape.

Mara works alone on one Mac. Her [repo](../appendix-a-glossary.md#ext-repository), `kestrel`, holds a mobile app written in TypeScript. This week she adds offline sync and fixes a login bug. Five [threads](../appendix-a-glossary.md#thread) take part:

| Thread         | Made by        | Sits on                                      | [Agent](../appendix-a-glossary.md#ext-agent) | Mode                                               |
| -------------- | -------------- | -------------------------------------------- | -------------------------------------------- | -------------------------------------------------- |
| `offline-sync` | Mara           | [Trunk](../appendix-a-glossary.md#ext-trunk) | Claude Code                                  | [Autonomous](../appendix-a-glossary.md#autonomous) |
| `sync-store`   | `offline-sync` | `offline-sync`                               | Claude Code                                  | Autonomous                                         |
| `sync-retry`   | `offline-sync` | `offline-sync`                               | Claude Code                                  | Autonomous                                         |
| `sync-screen`  | Mara           | `offline-sync`                               | Codex                                        | Autonomous                                         |
| `fix-login`    | Mara           | Trunk                                        | Claude Code                                  | [Guarded](../appendix-a-glossary.md#guarded)       |

## Act 1: Setting up

### Monday, 09:05

Mara edits [her settings](../11-configuration.md) once. Her laptop gets hot, so she lowers the [agent cap](../appendix-a-glossary.md#agent-cap) from five to four. She turns on the test command as a [check](../appendix-a-glossary.md#check), and allows [pull requests](../appendix-a-glossary.md#ext-pull-request):

```toml
# ~/.config/kiki/config.toml
[limits]
live_agents = 4

[arrive.parent]
checks = ["bun test"]

[arrive.trunk]
checks = ["bun test"]

[github]
prs = true
```

Then she registers the [repo](../appendix-a-glossary.md#ext-repository) with [`kk init`](../09-commands.md#kk-init):

```console
$ cd ~/code/kestrel && kk init
registered  ~/code/kestrel
threads     none yet; start one with: kk new
```

## Act 2: An autonomous parent

### Monday, 09:20

Mara starts two [threads](../appendix-a-glossary.md#thread) with [`kk new`](../09-commands.md#kk-new). The second is [guarded](../appendix-a-glossary.md#guarded): its [agent](../appendix-a-glossary.md#ext-agent) may act only on its own thread, and its [harness](../appendix-a-glossary.md#harness) asks before it does anything risky.

```console
$ kk new offline-sync -m "Read docs/sync-plan.md. Build the sync queue.
  Use helpers for the store and the retry logic."
created  offline-sync  on main c41f9a2
folder   ~/code/kestrel-kiki-offline-sync
agent    claude-code, autonomous, reviewed

$ kk new fix-login --mode guarded -m "Users get logged out after a password reset."
created  fix-login     on main c41f9a2
folder   ~/code/kestrel-kiki-fix-login
agent    claude-code, guarded, ask
```

She looks once with [`kk switch offline-sync`](../09-commands.md#kk-switch), which shows the thread in [Rex.app](../appendix-a-glossary.md#rex-app). Then she closes every window. Both agents keep working, because [the dedicated Rex server](../13-architecture/terminal-runtime.md#the-dedicated-server) holds their [terminals](../appendix-a-glossary.md#ext-terminal).

### Monday, 10:10

The [agent](../appendix-a-glossary.md#ext-agent) in `offline-sync` is eager. It asks for a [helper](../appendix-a-glossary.md#helper) before it has finished anything:

```console
$ kk new sync-store -m "Save the queue to disk."
refused: offline-sync has unfinished work (3 files) and nothing finished.
         A helper would start without those files.
         Run: kk done -m "<what you finished>"
$ echo $?
4
```

A child starts from its parent's [finished tip](../appendix-a-glossary.md#finished-tip), the newest work its parent has described and put below `@`. So the agent finishes its first [revision](../appendix-a-glossary.md#ext-revision) with [`kk done`](../09-commands.md#kk-done) and tries again:

```console
$ kk done -m "Define the sync queue interface"
finished  offline-sync  a18c3e0  Define the sync queue interface
$ kk new sync-store -m "Save the queue to disk. Follow src/queue.ts."
created  sync-store  on offline-sync a18c3e0  (helper)
$ kk new sync-retry -m "Retry with growing delays. Follow src/queue.ts."
created  sync-retry  on offline-sync a18c3e0  (helper)
$ kk new sync-docs -m "Write the user guide."
refused: 4 of 4 agents are live in this repo.
```

The last refusal is [the agent cap](../04-authority.md#the-agent-cap). Only Mara may pass `--over-limit`. The agent writes the guide itself, and its turn ends.

## Act 3: One agent needs Mara

### Monday, 11:40

A notification appears: `fix-login: waiting on a permission prompt`. The [watcher](../appendix-a-glossary.md#watcher) sent it. Mara runs [`kk`](../09-commands.md#kk):

```text
 kestrel   4 threads   4 of 4 agents live              watcher running
─ threads ───────────────────────────────────────────────────────────────
   main  c41f9a2
   ├─ offline-sync   ── ✓  finished                       claude-code
   │  ├─ sync-store  ── ●  working         helper         claude-code
   │  └─ sync-retry  ── ●  working         helper         claude-code
 > └─ fix-login      ── ◐  blocked: permission prompt     claude-code
─ needs you (1) ─────────────────────────────────────────────────────────
   ◐  fix-login      waiting on a permission prompt      1m  enter: show
```

She presses `enter`. [Rex.app](../appendix-a-glossary.md#rex-app) shows `fix-login`, where [Claude Code](../appendix-a-glossary.md#claude-code) asks to run a script against the test server. She allows it there. [Kiki never answers a harness prompt](../04-authority.md#permission-settings).

## Act 4: Two helpers come back

### Monday, 14:05

Both [helpers](../appendix-a-glossary.md#helper) have stopped. Kiki saved each one's last message and its outcome, `done`. Their parent is idle, and none of its helpers is running or [proposed](../appendix-a-glossary.md#proposed). That is one of the [four reasons to wake an agent](../13-architecture/harness-adapter.md#starting-a-turn), so kiki [wakes](../appendix-a-glossary.md#wake) it once for both.

The [agent](../appendix-a-glossary.md#ext-agent) reads the results and looks at the helpers' files. Then it closes both:

```console
$ kk close sync-store
proposed  sync-store  5e0a9b7 into offline-sync
          checks run in the background; it folds at your next safe moment
$ kk close sync-retry
proposed  sync-retry  91d2f04 into offline-sync
          checks run in the background; it folds at your next safe moment
```

[`kk close`](../09-commands.md#kk-close) does not wait. A [fold](../appendix-a-glossary.md#fold) moves the parent's files, so it needs a [safe moment](../appendix-a-glossary.md#safe-moment) of the parent, or the parent agent's own [`kk sync`](../09-commands.md#kk-sync). If the agent waited for the arrival itself, it would hold up that moment, so [`kk wait`](../09-commands.md#kk-wait) refuses that. It may run `kk wait --for ready`, which returns when the [gates](../appendix-a-glossary.md#gate) have passed, and then `kk sync`. This agent goes on reading instead.

For each helper, kiki runs `bun test` in [a separate workspace](../07-publishing.md#checks), at the exact tip that was proposed. The [check](../appendix-a-glossary.md#check) for `sync-store` passes in 41 seconds. At the end of the agent's next batch of [tool calls](../appendix-a-glossary.md#ext-tool-call), kiki folds it, because an agent made that [thread](../appendix-a-glossary.md#thread). Kiki puts the parent's own [unfinished work](../appendix-a-glossary.md#unfinished-work) on top of the helper's tip and moves the parent's [bookmark](../appendix-a-glossary.md#bookmark). A [note](../appendix-a-glossary.md#note) tells the parent. The helper's [terminals](../appendix-a-glossary.md#ext-terminal) end, and its folder goes to the [trash](../appendix-a-glossary.md#trash).

### Monday, 14:12

Now `sync-retry` is behind. It must sit on the new tip of `offline-sync` before its [gates](../appendix-a-glossary.md#gate), so it gets an ordinary [base update](../appendix-a-glossary.md#base-update) and its [check](../appendix-a-glossary.md#check) runs at the new tip. It fails:

```console
$ kk events --thread sync-retry
14:13:20  kiki  base updated    offline-sync a18c3e0 -> 5e0a9b7
14:13:52  kiki  check failed    bun test (attempt 1 of 2)
14:13:52  kiki  active again    retry.test.ts: expected 4000, received 8000
```

The end of the test output [goes to the helper](../07-publishing.md#checks) and [wakes](../appendix-a-glossary.md#wake) it. It had counted the first try twice. It fixes that, runs [`kk done`](../09-commands.md#kk-done), and ends its turn. Kiki proposes the new tip by itself, with no second [`kk close`](../09-commands.md#kk-close).

The checks pass this time. `offline-sync` has ended its turn by then, so kiki [folds](../appendix-a-glossary.md#fold) at once. No [helper](../appendix-a-glossary.md#helper) is running or [proposed](../appendix-a-glossary.md#proposed) any more, so kiki wakes the parent once more, with the result. Mara did nothing for any of this.

## Act 5: A stacked child

### Tuesday, 10:00

Mara wants a screen on top of the sync work, as a separate [pull request](../appendix-a-glossary.md#ext-pull-request). She makes a [stacked child](../appendix-a-glossary.md#stacked-child) and gives it to [Codex](../appendix-a-glossary.md#codex):

```console
$ kk new sync-screen --base offline-sync --harness codex \
    -m "Add a screen that shows what is waiting to sync."
created  sync-screen  on offline-sync 33b7c58
agent    codex, autonomous, reviewed
```

Codex children update [when a turn ends](../05-cascade.md#safe-moments), when they are idle, or when their [agent](../appendix-a-glossary.md#ext-agent) runs [`kk sync`](../09-commands.md#kk-sync). Whether Codex can finish [revisions](../appendix-a-glossary.md#ext-revision) under its reviewed setting is [observation](../appendix-a-glossary.md#observation) 8.

### Tuesday, 11:30

Product renames a status from "pending" to "waiting". Mara tells the parent with [`kk prompt`](../09-commands.md#kk-prompt):

```console
$ kk prompt offline-sync -m 'Rename the status "pending" to "waiting" everywhere.'
```

Its [agent](../appendix-a-glossary.md#ext-agent) changes a [revision](../appendix-a-glossary.md#ext-revision) that is already finished. [jj](../appendix-a-glossary.md#ext-jj) then rewrites the revisions above it, including those of `sync-screen`. The files in that [workspace](../appendix-a-glossary.md#workspace) are now [stale](../appendix-a-glossary.md#ext-stale-workspace): they no longer match the rewritten revision. [Codex](../appendix-a-glossary.md#codex) is in the middle of a turn with three unsaved files, so kiki waits. The tree shows `↻ behind`.

When the turn ends, kiki [saves first](../05-cascade.md#saving-before-moving):

```console
$ kk events --thread sync-screen
11:52:07  kiki  update started   offline-sync 33b7c58 -> 6fa10d2  rewritten
11:52:07  kiki  saved            3 files to a recovery copy
11:52:08  kiki  files updated    src/status.ts src/queue.ts
11:52:08  kiki  proved           3 of 3 saved files are unchanged
11:52:08  kiki  note waiting     for the next prompt
```

Nothing [conflicts](../appendix-a-glossary.md#ext-conflict), so kiki does not [wake](../appendix-a-glossary.md#wake) Codex. The [note](../appendix-a-glossary.md#note) says which files changed and what to read again. Codex gets it with Mara's next [prompt](../appendix-a-glossary.md#ext-prompt) at 13:15.

## Act 6: Parking a thread

### Tuesday, 16:00

The team may replace the login page, so Mara parks `fix-login`. Its [agent](../appendix-a-glossary.md#ext-agent) has finished two [revisions](../appendix-a-glossary.md#ext-revision), but its last edit is still unfinished:

```console
$ kk close fix-login
refused: fix-login has unfinished work (1 file: src/session.ts).
         Run kk done in its folder, or use --unfinished to save it apart.
```

[Closing never drops work](../03-threads.md#closing-a-thread). She reads the edit, likes it, and finishes it herself:

```console
$ cd ~/code/kestrel-kiki-fix-login
$ kk done -m "Keep the session after a reset"
finished  fix-login  e07b1c9  Keep the session after a reset
$ cd ~/code/kestrel && kk close fix-login
  checks for main run first: bun test
  3 finished revisions will be kept, not landed
  bookmark fix-login will be kept
  2 terminals will end; the folder goes to the trash for 7 days
close fix-login? y
proposed  fix-login  e07b1c9 into main; checks run in the background
```

A [root thread](../appendix-a-glossary.md#root-thread) passes [the trunk gates](../07-publishing.md#landing-on-trunk) before it closes. The [check](../appendix-a-glossary.md#check) passes, so kiki keeps the revisions and the [bookmark](../appendix-a-glossary.md#bookmark) for Mara to [land](../appendix-a-glossary.md#land), and [`kk ls`](../09-commands.md#kk-ls) hides the [thread](../appendix-a-glossary.md#thread).

The folder also held `.env.local`, a file that [jj](../appendix-a-glossary.md#ext-jj) ignores. It is in the [trash](../appendix-a-glossary.md#trash) too, and it is deleted with the folder after 7 days. That is the one limit of [kiki's promise](../02-invariants.md#no-edit-is-lost) never to lose an edit.

## Act 7: A conflict while Mara is at lunch

### Wednesday, 12:30

The [agent](../appendix-a-glossary.md#ext-agent) in `offline-sync` finishes a [revision](../appendix-a-glossary.md#ext-revision) that rewrites `statusLabel()` in `src/status.ts`. On Tuesday, `sync-screen` changed the same lines. [Codex](../appendix-a-glossary.md#codex) is idle, so kiki updates it at once.

The update completes with a [conflict](../appendix-a-glossary.md#ext-conflict). Nothing is lost, because [jj](../appendix-a-glossary.md#ext-jj) stores both versions inside the revision. The [condition](../appendix-a-glossary.md#condition) [`conflicted`](../appendix-a-glossary.md#conflicted) appears, and a notification goes out. A conflicted revision is not finished, so nothing above it would receive it.

Conflicts are another reason to [wake an idle agent](../05-cascade.md#idle-agents). Kiki sends the [note](../appendix-a-glossary.md#note) through `codex queue`, and it never types into the [terminal](../appendix-a-glossary.md#ext-terminal) ([D-0027](https://github.com/skeswa/kiki/blob/main/journal/decisions/0027-start-turns-through-the-harness.md)):

```text
[kiki note 118] Your base moved: offline-sync 6fa10d2 -> b2c94ee.
Changed files: src/status.ts, src/queue.ts. Read them again.
Conflict: src/status.ts, in "Add the sync screen".
Fix it in that revision: edit the file, then run
  jj squash --into qpvuntsm
kk done will refuse until that revision has no conflict.
```

### Wednesday, 13:10

Mara returns. The notification is 40 minutes old, and the [attention list](../appendix-a-glossary.md#attention-list) is empty. [Codex](../appendix-a-glossary.md#codex) fixed the [conflict](../appendix-a-glossary.md#ext-conflict) in the [revision](../appendix-a-glossary.md#ext-revision) that held it, then ran its tests.

Had every attempt to [wake](../appendix-a-glossary.md#wake) Codex failed, the list would say so and Mara would step in.

## Act 8: A restart

### Wednesday, 23:30

The Mac installs an update and restarts. Every [terminal](../appendix-a-glossary.md#ext-terminal) ends. Nothing of kiki's runs until the next [`kk`](../09-commands.md#kk) command, and nothing needs to. The [workspaces](../appendix-a-glossary.md#workspace) are folders on disk, and kiki's state is in [its database](../13-architecture/schema.md#one-database).

### Thursday, 08:55

```console
$ kk ls
main  c41f9a2
└─ offline-sync    ──  ·  stopped   claude-code
   └─ sync-screen  ──  ·  stopped   codex
$ jj git fetch
$ kk ls
main  0d96b13
└─ offline-sync    ──  ·  stopped   claude-code
   └─ sync-screen  ──  ·  stopped   codex
$ kk restart --all
restarted  offline-sync  same conversation
restarted  sync-screen   same conversation
```

The first [`kk ls`](../09-commands.md#kk-ls) caught up, saw that the old [processes](../appendix-a-glossary.md#ext-process) were gone, and started the [watcher](../appendix-a-glossary.md#watcher). The fetch brought two new [commits](../appendix-a-glossary.md#ext-commit) on [trunk](../appendix-a-glossary.md#ext-trunk). No [harness](../appendix-a-glossary.md#harness) was running, so [trunk updates](../05-cascade.md#trunk) could happen at once: `offline-sync` moved onto the new trunk, and `sync-screen` moved after it.

Then [`kk restart`](../09-commands.md#kk-restart) resumed both conversations. No [agent](../appendix-a-glossary.md#ext-agent) is [woken](../appendix-a-glossary.md#wake). Each one reads its [note](../appendix-a-glossary.md#note) with its next [prompt](../appendix-a-glossary.md#ext-prompt).

## Act 9: A squash lands

### Thursday, 11:00

Mara has read all of `offline-sync`. She [lands](../appendix-a-glossary.md#land) it by hand, with the tools she always uses:

```console
$ jj git push --bookmark offline-sync
$ gh pr create --head offline-sync --title "Add the offline sync queue"
```

On GitHub, a teammate changes one line, the longest retry delay, and [squashes](../appendix-a-glossary.md#ext-squash) the [pull request](../appendix-a-glossary.md#ext-pull-request) into one [commit](../appendix-a-glossary.md#ext-commit) on `main`. Mara runs `jj git fetch`.

Kiki now asks whether [trunk](../appendix-a-glossary.md#ext-trunk) contains this [thread](../appendix-a-glossary.md#thread)'s work. It tries [each way in order](../07-publishing.md#noticing-a-landing):

1. Is the tip an [ancestor](../appendix-a-glossary.md#ext-ancestor) of trunk? No, because a squash makes a new commit.
2. Does adding the tip to a new trunk commit change anything? Yes, the teammate's line [conflicts](../appendix-a-glossary.md#ext-conflict).
3. The [bookmark](../appendix-a-glossary.md#bookmark) was pushed, so kiki makes one read-only `gh` lookup. A pull request was [merged](../appendix-a-glossary.md#ext-merge), and its last commit is this tip. Landed. This lookup is [the one network call](../07-publishing.md#what-kiki-sends-to-github) that is on by default.

If the lookup had been off, Mara would have run [`kk close offline-sync --landed`](../09-commands.md#kk-close).

`sync-screen` now sits on trunk. Kiki moves only its own four [revisions](../appendix-a-glossary.md#ext-revision) onto the squashed commit, so the old sync revisions do not come along.

### Thursday, 12:05

An hour has passed, and the [thread](../appendix-a-glossary.md#thread) is idle with no children. Kiki [cleans up by itself](../03-threads.md#cleanup-and-trash). It takes one last [snapshot](../appendix-a-glossary.md#ext-snapshot), and finds nothing new and no file that [jj](../appendix-a-glossary.md#ext-jj) could not save. Then it ends the [agent](../appendix-a-glossary.md#ext-agent), and moves the folder to the [trash](../appendix-a-glossary.md#trash):

```console
$ kk trash ls
entry  thread        moved here   deleted    size
t-01   sync-store    Mon 14:07    in 4 days  84 MB
t-02   sync-retry    Mon 14:31    in 4 days  84 MB
t-03   fix-login     Tue 16:04    in 5 days  91 MB
t-04   offline-sync  Thu 12:05    in 7 days  88 MB
```

## Act 10: A pull request from kiki

### Friday, 10:00

Mara lets kiki open the [pull request](../appendix-a-glossary.md#ext-pull-request) for `sync-screen`. It works because she [turned pull requests on](../07-publishing.md#pull-requests), typed `--pr` herself, and the [thread](../appendix-a-glossary.md#thread) now sits on [trunk](../appendix-a-glossary.md#ext-trunk):

```console
$ kk close sync-screen --pr
proposed  sync-screen  7d20b41 into main
          checks run in the background; a pull request opens when they pass
$ kk events --thread sync-screen
10:01:02  kiki  check passed     bun test
10:01:05  kiki  pushed           sync-screen
10:01:08  kiki  opened           pull request 221
```

The tree shows `⇡ proposed`. The [agent](../appendix-a-glossary.md#ext-agent) no longer counts toward the cap. Kiki never [merges](../appendix-a-glossary.md#ext-merge) or comments, so Mara [squashes](../appendix-a-glossary.md#ext-squash) it on GitHub at 11:20 and fetches. This time the merge test is enough: adding the tip to the new [commit](../appendix-a-glossary.md#ext-commit) changes nothing. [Cleanup](../appendix-a-glossary.md#cleanup) follows an hour later.

## Act 11: Back to the parked thread

### Friday, 14:30

The login page stays, so the fix is wanted after all:

```console
$ kk reopen fix-login
reopened  fix-login  at e07b1c9
folder    ~/code/kestrel-kiki-fix-login
restored  .env.local (from the trash)
agent     claude-code, same conversation
```

[`kk reopen`](../09-commands.md#kk-reopen) made a new [workspace](../appendix-a-glossary.md#workspace) at the [thread](../appendix-a-glossary.md#thread)'s [finished tip](../appendix-a-glossary.md#finished-tip), in the same place as before. The ignored file came back because the [trash](../appendix-a-glossary.md#trash) still had it. [Trunk](../appendix-a-glossary.md#ext-trunk) moved while the thread was closed, so a [base update](../appendix-a-glossary.md#base-update) is waiting.

Mara types into [Rex.app](../appendix-a-glossary.md#rex-app): "Add a test for the reset link, then stop." When that turn ends, the thread moves onto the new trunk. The [agent](../appendix-a-glossary.md#ext-agent) reads the [note](../appendix-a-glossary.md#note) with her [prompt](../appendix-a-glossary.md#ext-prompt) after that.

## What the week shows

| Mara did                                                                      | Kiki did                                                                                                                                                                              |
| ----------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Started three [threads](../appendix-a-glossary.md#thread)                     | Made five [workspaces](../appendix-a-glossary.md#workspace), five [terminal groups](../appendix-a-glossary.md#terminal-group), and five [agents](../appendix-a-glossary.md#ext-agent) |
| Answered one permission [prompt](../appendix-a-glossary.md#ext-prompt)        | Refused a [helper](../appendix-a-glossary.md#helper) with no [base](../appendix-a-glossary.md#base) to stand on, and one over the cap                                                 |
| Read the code and decided what to [land](../appendix-a-glossary.md#land)      | [Folded](../appendix-a-glossary.md#fold) two helpers after their [checks](../appendix-a-glossary.md#check)                                                                            |
| Pushed once and [squashed](../appendix-a-glossary.md#ext-squash) once by hand | Moved children after a rewrite, a [conflict](../appendix-a-glossary.md#ext-conflict), and two [trunk](../appendix-a-glossary.md#ext-trunk) changes                                    |
| Ran [`kk restart`](../09-commands.md#kk-restart) once                         | Noticed two landings and [cleaned up](../appendix-a-glossary.md#cleanup) four folders by itself                                                                                       |

She typed no `jj workspace` command. Success for [v1](../appendix-a-glossary.md#v1) is [two such weeks with three or more related agents](../01-orientation.md#what-v1-must-do).

The story depends most on things no one has measured yet. Agents must notice a changed file. A [wake](../appendix-a-glossary.md#wake) must reach an idle session. [Codex](../appendix-a-glossary.md#codex) must finish [revisions](../appendix-a-glossary.md#ext-revision) on its own. The [probe](../15-build-sequencing.md#the-probe) tests these first.
