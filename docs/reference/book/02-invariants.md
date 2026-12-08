# Invariants

An [invariant](appendix-a-glossary.md#ext-invariant) is a promise that always holds. When another chapter disagrees with this one, this one wins. **Must** and **must not** are absolute here.

## No edit is lost

**Kiki must never lose an uncommitted edit.** No setting turns this off. The promise has one limit: **ignored files are deleted when the trash is emptied.** It also has some [untested gaps](#what-is-not-proven-yet).

Before kiki changes a [workspace](appendix-a-glossary.md#workspace)'s files, it [saves](05-cascade.md#saving-before-moving) them. Afterward it [proves](05-cascade.md#proving-nothing-was-lost) what became of each saved file: the same bytes on disk, a clean merge that holds both changes, or a [conflict](appendix-a-glossary.md#ext-conflict) that [jj](appendix-a-glossary.md#ext-jj) recorded.

- If kiki cannot save, it changes nothing.
- If it cannot prove, the [thread](appendix-a-glossary.md#thread) gets the condition [`recovery`](appendix-a-glossary.md#recovery). Kiki keeps the [recovery copy](appendix-a-glossary.md#recovery-copy), tells the [agent](appendix-a-glossary.md#ext-agent) to wait, and notifies the [owner](appendix-a-glossary.md#owner).
- A folder leaves only by being renamed into the [trash](appendix-a-glossary.md#trash), after jj has saved it. If jj cannot, the folder stays.
- Kiki records the folder's files just before that rename. If the folder differs later, kiki keeps it past the 7 days and reports a [late edit](03-threads.md#cleanup-and-trash).

### Unsaved files

A successful [snapshot](appendix-a-glossary.md#ext-snapshot) does not prove that jj saved every file. Measured on jj 0.46.0, jj skips a new file above its size limit (1 MiB by default), prints a warning, and reports success.

So kiki must read that warning. A file that jj did not save and that is not ignored is an **unsaved file**:

- It counts as [unfinished work](appendix-a-glossary.md#unfinished-work).
- Before a move it is copied to the [recovery copy](appendix-a-glossary.md#recovery-copy). After the move it is checked.
- Automatic [cleanup](appendix-a-glossary.md#cleanup), [`kk close`](09-commands.md#kk-close), and a [fold](appendix-a-glossary.md#fold) must refuse while one exists, and name it. You can ignore it, raise jj's limit, or move the file.

### The one limit

A file that your `.gitignore` names, such as `.env`, is not saved by jj. An update must never move or delete it. At cleanup it goes to the [trash](appendix-a-glossary.md#trash) with its folder. It is deleted with that folder [after 7 days](03-threads.md#cleanup-and-trash), or sooner if you empty the trash.

### What is not proven yet

Kiki cannot stop another program from writing during an update. A write in the instant between the save and the move is the hardest to see. It could come from:

- your editor, or another terminal in the [workspace](appendix-a-glossary.md#workspace);
- a [background command](05-cascade.md#safe-moments) or [subagent](appendix-a-glossary.md#ext-subagent) that kiki did not know about;
- the [harness](appendix-a-glossary.md#harness) itself, if it edits a file while its agent runs [`kk sync`](09-commands.md#kk-sync).

When an update starts from an idle or stopped [agent](appendix-a-glossary.md#ext-agent)'s folder, kiki first waits for a [quiet period](11-configuration.md#finishing-and-updating) with no file changes. It cannot do so between steps, when a turn ends, or in `kk sync`, because files have just changed.

**A byte can be lost here.** Measured on jj 0.46.0: when the base changed a file that another program was writing, moving in place lost lines in 56 of 60 runs. The program wrote every 2 ms, far faster than a person types. The [probe](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md) found a way to move that lost none: a [swap move](appendix-a-glossary.md#swap-move). The [owner](appendix-a-glossary.md#owner) chose it in [D-0031](https://github.com/skeswa/kiki/blob/main/journal/decisions/0031-move-files-by-swapping-a-clone.md). It was tested only on clean moves, in one small repository. On a disk that cannot clone, kiki still [moves in place](05-cascade.md#when-the-disk-cannot-clone), says so loudly, and the promise does not hold in these cases there.

### What the promise is about

It covers what **kiki** does to files on disk. An [agent](appendix-a-glossary.md#ext-agent) or a person can still lose work with another tool, such as `rm`. Text in an unsaved editor, or a draft in a prompt box, is not yet a file.

## Identity is stable

Every [thread](appendix-a-glossary.md#thread) has one [`thread_id`](13-architecture/schema.md#threads) that must never change. Its name, [workspace](appendix-a-glossary.md#workspace) path, [bookmark](appendix-a-glossary.md#bookmark), [Rex session](appendix-a-glossary.md#rex-session), and [harness](appendix-a-glossary.md#harness) session may all change.

So nothing may use a bookmark, a path, or a Rex id to decide which thread something is. A bookmark is like a sticky note on a page: useful for finding the page, but anyone can move it.

## Files change only at safe moments

Kiki must change a [thread](appendix-a-glossary.md#thread)'s files only at a [safe moment](05-cascade.md#safe-moments): when no tool of its [agent](appendix-a-glossary.md#ext-agent) is running, as far as kiki can tell. The agent's own [`kk sync`](09-commands.md#kk-sync) does not count. Any unknown means wait.

[jj](appendix-a-glossary.md#ext-jj) may rewrite a thread's [commits](appendix-a-glossary.md#ext-commit) in the repo earlier, because a commit beneath them changed. That touches history and not the files on disk.

A safe moment is a judgment from outside, so kiki does not rely on it alone. Saving and proving must catch a write that kiki did not expect.

A prompt must not enter a half-moved folder. Before any file is touched, the update gives way to a waiting prompt. Once files are moving, the prompt waits (untested; see [Observations](15-build-sequencing.md#observations)).

Trunk updates are stricter. They wait until the thread is [idle](05-cascade.md#idle-agents), unless the owner [chose otherwise](11-configuration.md#finishing-and-updating).

## Catching up is safe to repeat

Every command and every [hook](appendix-a-glossary.md#hook-entry) starts with a [catch-up](13-architecture/op-log-watcher.md#what-catch-up-does). It compares [jj](appendix-a-glossary.md#ext-jj), [Rex](appendix-a-glossary.md#rex), [processes](appendix-a-glossary.md#ext-process), and the [trash](appendix-a-glossary.md#trash) with kiki's database.

Catch-up must be [idempotent](appendix-a-glossary.md#ext-idempotent): running it twice gives the same result as running it once. Two copies at the same time must not harm each other. A catch-up that cannot get a [lock](appendix-a-glossary.md#thread-lock) soon skips that thread and leaves it for the next one.

The [watcher](appendix-a-glossary.md#watcher) must hold no state. Killing it at any moment must lose nothing but promptness.

## One recovery path

An action with several steps must write each step in the [operations journal](appendix-a-glossary.md#operations-journal) before doing it. Each step must be safe to repeat, or possible to undo. [Catch-up](appendix-a-glossary.md#catch-up) then finishes or undoes the action. No other code finishes an interrupted action. [`kk repair`](09-commands.md#kk-repair) is itself such an action.

Example: the Mac loses power while [`kk new`](09-commands.md#kk-new) is making a folder. The next `kk` command finds the unfinished row. It completes the [thread](appendix-a-glossary.md#thread), or it undoes the steps and marks the thread `failed`.

[Locks](13-architecture/crates.md#locks) keep two actions apart while they run. They are not used for recovery, because a program's death frees them.

## Looking changes nothing

A read of [jj](appendix-a-glossary.md#ext-jj) must name one exact [operation](appendix-a-glossary.md#ext-operation) (jj's record of one change) and must not [snapshot](appendix-a-glossary.md#ext-snapshot) the folder it looks at. Commands that only show things, such as [`kk ls`](09-commands.md#kk-ls), must not make changes of their own.

The [catch-up](appendix-a-glossary.md#catch-up) that runs first is not a read. It may finish work that kiki had already begun. If several [operation heads](13-architecture/op-log-watcher.md#several-operation-heads) exist, it may also let one ordinary jj command merge them. It must not change files in a [workspace](appendix-a-glossary.md#workspace), except at a [safe moment](05-cascade.md#safe-moments).

## Kiki never guesses

When kiki cannot prove what is true, it must stop, say why, and offer choices.

- A [merge](appendix-a-glossary.md#ext-merge) or a stranger's [revision](appendix-a-glossary.md#ext-revision) in a thread's [chain](appendix-a-glossary.md#owned-chain) makes the thread [`diverged`](appendix-a-glossary.md#diverged). Kiki stops updating it.
- If someone else moved the [bookmark](appendix-a-glossary.md#bookmark), kiki leaves it there and shows that.
- Kiki must not read [commit](appendix-a-glossary.md#ext-commit) messages to guess that work [landed](07-publishing.md#noticing-a-landing).
- It must not assume an [agent](appendix-a-glossary.md#ext-agent) is idle. Unknown is shown as `working`.

[`kk repair`](09-commands.md#kk-repair) lists the problems and the choices. The [owner](appendix-a-glossary.md#owner) may make any of them. An [autonomous](appendix-a-glossary.md#autonomous) agent may act only for its [descendants](appendix-a-glossary.md#descendant), and only where [nothing is discarded](04-authority.md#what-an-agent-may-do). Before it acts, kiki saves the files and checks that what it showed is still true.

## Outside tools are observed, not trusted

[jj](appendix-a-glossary.md#ext-jj), [Rex](appendix-a-glossary.md#rex), [gh](appendix-a-glossary.md#ext-gh), and the [harnesses](appendix-a-glossary.md#harness) belong to other people. You may use them directly at any time, so kiki looks again instead of relying on what it remembers.

- A Rex id, label, or reply must never prove that a [process](appendix-a-glossary.md#ext-process) ended, that an [agent](appendix-a-glossary.md#ext-agent) is idle, or which [thread](appendix-a-glossary.md#thread) something is.
- A process is known by its id **and** its start time, because ids are reused.
- A lost reply must not cause a second effect. [`kk launch`](appendix-a-glossary.md#kk-launch) claims its attempt in the database, and [only the first claim wins](13-architecture/terminal-runtime.md#launching-an-agent-once).
- [Hooks](13-architecture/harness-adapter.md#hooks-never-block) are for messages and timing, not for safety. Kiki must not block a tool call. The one thing a hook may refuse is a prompt, when files are still being moved near the hook's 120-second timeout (untested). A hook that fails lets the agent continue, and the next one catches up.

## Agents have limits

An [agent](appendix-a-glossary.md#ext-agent) may act only on its own [thread](appendix-a-glossary.md#thread) and, if [autonomous](appendix-a-glossary.md#autonomous), on threads created by it or by its [descendants](appendix-a-glossary.md#descendant)' agents. A thread that the [owner](appendix-a-glossary.md#owner) created on top of one of those is not included. An agent must not act on its parent, on siblings, or on another [repo](appendix-a-glossary.md#ext-repository), and it must not close itself.

- A child must never have more freedom than its parent.
- Only the [owner](appendix-a-glossary.md#owner) may widen a thread's [mode](04-authority.md#modes) or [permission setting](04-authority.md#permission-settings).
- Only the owner may start an agent over the [agent cap](04-authority.md#the-agent-cap). There is one other way over it: a thread that a failed [check](appendix-a-glossary.md#check) sends back becomes live again. Kiki then starts no new agent until the repo is under the cap.
- No mode switches off a safety check.

These rules prevent accidents. They are [not a wall](04-authority.md#limits) against a program that tries to get around them.

## Nothing leaves the machine unless you turn it on

Kiki must not push, open a [pull request](appendix-a-glossary.md#ext-pull-request), or write to GitHub unless the [owner](appendix-a-glossary.md#owner) [turned that on](07-publishing.md#what-kiki-sends-to-github). It must never merge or comment.

There is one exception to the heading above. **One network call is on by default.** If a [thread](appendix-a-glossary.md#thread)'s [bookmark](appendix-a-glossary.md#bookmark) was already pushed, kiki may ask GitHub whether its pull request was merged. It only reads. Setting [`[github] lookup = false`](11-configuration.md#github) turns it off.

Two things are outside this promise. A [harness](appendix-a-glossary.md#harness) sends your prompts to its own AI service. Your own check and notification commands do what you wrote in them.

## Logins belong to the harness

Kiki must not read, copy, renew, or delete a [harness](appendix-a-glossary.md#harness)'s login. This holds for a login in a file and for one in the [Keychain](appendix-a-glossary.md#ext-keychain), the Mac's store for secrets. Kiki has no login of its own.

Kiki may point a harness at the folder that holds a login. It may ask the harness whether it is signed in. You sign in with the harness's own command.

A [thread](appendix-a-glossary.md#thread) may run under any [account](appendix-a-glossary.md#account) that you listed for its harness ([D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md)). Kiki must not move a conversation to an account that you did not list beside the one that started it. A [handoff](13-architecture/harness-adapter.md#at-a-usage-limit) sends the conversation to the same AI service again, under the other account.

## Your words are yours

Kiki must not replace words that a person or an [agent](appendix-a-glossary.md#ext-agent) wrote: names, descriptions, or [pull request](appendix-a-glossary.md#ext-pull-request) text. In [v1](appendix-a-glossary.md#v1) it writes none of its own with AI. If it [drafts text later](08-metadata.md#ownership-of-words), this rule still holds.

## Kiki works with no screen open

Every action must work from a command, with no [TUI](appendix-a-glossary.md#kk-tui), no [Rex.app](appendix-a-glossary.md#rex-app), and nobody watching. Everything the TUI can do must also be a command. With no terminal, [`kk`](appendix-a-glossary.md#kk) must never ask a question. It refuses and [names the flag](09-commands.md#confirmation), if one exists.

Something must still run kiki. After a reboot nothing happens until the next `kk` command, which also starts the [watcher](appendix-a-glossary.md#watcher).

## State is readable without color

Every state must be clear from its words or its [glyph](10-interface/spec.md#glyphs) (a small symbol) alone. Color may repeat a meaning. It must not be the only sign of one.
