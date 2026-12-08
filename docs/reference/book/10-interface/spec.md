# Interface specification

This page defines the [TUI](../appendix-a-glossary.md#kk-tui), kiki's small screen in your [terminal](../appendix-a-glossary.md#ext-terminal). Nothing here is built. The wireframes (sketches of the screen) show which facts appear and in what order. Exact spacing is up to the code.

## What the TUI is for

The [TUI](../appendix-a-glossary.md#kk-tui) answers three questions: what is each [agent](../appendix-a-glossary.md#ext-agent) doing, what needs me, and what is waiting for my [approval](../appendix-a-glossary.md#approval)? The [TUI](../appendix-a-glossary.md#kk-tui) (a screen made of text) opens when you run [`kk`](../09-commands.md#kk) in a [terminal](../appendix-a-glossary.md#ext-terminal). With no terminal, `kk` prints what [`kk ls`](../09-commands.md#kk-ls) prints.

Four rules shape it:

- **It is optional.** Agents, updates, and [cleanup](../appendix-a-glossary.md#cleanup) go on while it is closed. Quitting it stops nothing.
- **It has no powers of its own.** Every action is also a [command](../09-commands.md), and runs the same code with the same refusals. If an agent opens the TUI, it may do only [what that agent may do](../04-authority.md#what-an-agent-may-do).
- **It keeps no state.** Like every command, it [catches up](../appendix-a-glossary.md#catch-up) when it opens and before each action. Between actions, it reads kiki's [database](../13-architecture/schema.md#one-database) again about once a second.
- **It shows what is known.** If kiki cannot tell whether an agent is still working, the TUI says [`working`](../appendix-a-glossary.md#agent-display-states). It [never guesses](../02-invariants.md#kiki-never-guesses).

## Layout

The screen has a header, the [thread tree](../appendix-a-glossary.md#thread-tree), the [attention list](../appendix-a-glossary.md#attention-list), details about the selected row, and one line of keys.

```text
 kestrel   4 threads   4 of 5 agents live              watcher running
─ threads ───────────────────────────────────────────────────────────────
   main  c41f9a2
   ├─ offline-sync    ── ●  working                        claude-code
 > │  ├─ sync-retry   ✗  ✓  conflicted: src/queue.ts helper claude-code
 ▸ │  └─ sync-screen  ↻  ●  behind offline-sync            codex
   └─ fix-login       ── ◐  blocked: permission prompt     claude-code
─ needs you (2) ─────────────────────────────────────────────────────────
   ✗  sync-retry   conflict in src/queue.ts            6m   enter: show
   ◐  fix-login    waiting on a permission prompt      2m   enter: show
─ sync-retry ────────────────────────────────────────────────────────────
   base offline-sync (a18c3e0)   2 finished   unfinished, 1 file
   autonomous, reviewed   ~/code/kestrel-kiki-sync-retry
─────────────────────────────────────────────────────────────────────────
 enter show  n new  N child  p prompt  x close  a approve  ? help  q quit
```

- The **header** names the [repo](../appendix-a-glossary.md#ext-repository), counts its [threads](../appendix-a-glossary.md#thread), shows how close you are to the [agent cap](../04-authority.md#the-agent-cap), and says whether the [watcher](../appendix-a-glossary.md#watcher) is running.
- `>` marks the row your keys act on. `▸` marks the current thread, the one you started [`kk`](../09-commands.md#kk) from. They may be the same row.
- The **details** lines show facts that [`kk status`](../09-commands.md#kk-status) prints: the thread's [base](../appendix-a-glossary.md#base), its finished and [unfinished work](../appendix-a-glossary.md#unfinished-work), its mode, its [permission setting](../appendix-a-glossary.md#permission-setting), and its folder. They also show the time since its [agent](../appendix-a-glossary.md#ext-agent)'s last [hook](../appendix-a-glossary.md#ext-hook). A hung agent still says [`working`](../appendix-a-glossary.md#agent-display-states), so that time is your clue.

Inside a repo, the [TUI](../appendix-a-glossary.md#kk-tui) shows that repo. Anywhere else, it shows every registered repo under its own heading, like [`kk ls --all-repos`](../09-commands.md#kk-ls). With no registered repo, it names [`kk init`](../09-commands.md#kk-init) and quits.

## Thread tree

The [thread tree](../appendix-a-glossary.md#thread-tree) lists [threads](../appendix-a-glossary.md#thread) under what they are based on. [Root threads](../appendix-a-glossary.md#root-thread) sit under [trunk](../appendix-a-glossary.md#ext-trunk) (the [repo](../appendix-a-glossary.md#ext-repository)'s main line). A child sits under its [parent thread](../appendix-a-glossary.md#parent-thread). Rows with the same parent keep the order in which they were created, so they do not jump around as [agents](../appendix-a-glossary.md#ext-agent) work.

Each row holds, from left to right:

1. the thread's name;
2. one [glyph](#glyphs) for its place against its [base](../appendix-a-glossary.md#base);
3. one [glyph](../appendix-a-glossary.md#ext-glyph) for its agent, or for its [lifecycle](../03-threads.md#lifecycle) when it is not [`active`](../03-threads.md#lifecycle);
4. words for the most important state;
5. the mark [`helper`](../appendix-a-glossary.md#helper), if an agent created it, and [`pinned`](../appendix-a-glossary.md#pinned-thread), if it ignores trunk updates;
6. its [harness](../appendix-a-glossary.md#harness).

A row has room for one state in words. It shows the first of these that is true, and the details show the rest:

1. a problem that needs [repair](../03-threads.md#repair);
2. [`conflicted`](../appendix-a-glossary.md#conflicted);
3. [`blocked`](../appendix-a-glossary.md#agent-display-states);
4. [`behind`](../appendix-a-glossary.md#behind) or [`updating`](../appendix-a-glossary.md#base-update);
5. [`unfinished, N files`](../appendix-a-glossary.md#unfinished);
6. [`stale`](../03-threads.md#conditions): unlanded and untouched, for 21 days by default;
7. the agent's state.

The tree hides `closed` threads. Press `z` to show them, as [`kk ls --all`](../09-commands.md#kk-ls) does. A thread that kiki failed to create stays visible until you repair it.

## Attention list

The [attention list](../appendix-a-glossary.md#attention-list) names everything that waits for a person, newest first. Each line has a [thread](../appendix-a-glossary.md#thread), the problem in words, its age, and the key that helps.

| What happened                                                                                                                                                             | Shown as                                  | What to do                                                      |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- | --------------------------------------------------------------- |
| The [agent](../appendix-a-glossary.md#ext-agent) crashed                                                                                                                  | `◐ agent crashed`                         | [`kk restart`](../09-commands.md#kk-restart)                    |
| The Mac or [Rex](../appendix-a-glossary.md#rex) restarted                                                                                                                 | `· Rex restarted, 3 stopped`              | `kk restart --all`                                              |
| The [watcher](../appendix-a-glossary.md#watcher)'s last deep check found the terminal missing                                                                             | `! terminal missing, checked 6m ago`      | [`kk repair`](../09-commands.md#kk-repair)                      |
| The watcher's last deep check found two terminals                                                                                                                         | `! two terminals, checked 6m ago`         | `kk repair`                                                     |
| The watcher's last deep check found that jj lost the workspace                                                                                                            | `! jj lost its workspace, checked 6m ago` | `kk repair`                                                     |
| Kiki's Rex server does not answer as it should                                                                                                                            | `! Rex server`                            | `kk repair`                                                     |
| An operation cannot be finished or undone                                                                                                                                 | `! stuck operation`                       | `kk repair`                                                     |
| A trashed folder changed after [cleanup](../appendix-a-glossary.md#cleanup)                                                                                               | `! late edit in trash`                    | [`kk trash restore`](../09-commands.md#kk-trash)                |
| The agent waits on a permission [prompt](../appendix-a-glossary.md#ext-prompt)                                                                                            | `◐ waiting on a permission prompt`        | Answer it in [Rex.app](../appendix-a-glossary.md#rex-app)       |
| A [Codex](../appendix-a-glossary.md#codex) agent did not report in within 10 seconds, so its [hooks](../13-architecture/harness-adapter.md#hook-trust) may not be trusted | `◐ hooks not trusted`                     | [`kk account trust`](../09-commands.md#kk-account)              |
| The agent's turn ended [`blocked`](../13-architecture/harness-adapter.md#results-from-children), or a [wake](../appendix-a-glossary.md#wake) failed every attempt         | `◐ could not continue`                    | [`kk prompt`](../09-commands.md#kk-prompt)                      |
| An update left a [conflict](../appendix-a-glossary.md#ext-conflict)                                                                                                       | `✗ conflict in <file>`                    | Wait for its agent, or help in Rex.app with `jj squash --into`  |
| An update could not prove every edit was kept                                                                                                                             | `! recovery`                              | `kk repair`                                                     |
| Finished work undoes the last [base update](../appendix-a-glossary.md#base-update) on purpose                                                                             | `· base change undone in <file>`          | Read the file. It stays until the work lands, or you dismiss it |
| The thread's history has an odd shape                                                                                                                                     | `! diverged`                              | `kk repair`                                                     |
| A [check](../appendix-a-glossary.md#check) failed for the last time                                                                                                       | `◐ checks failed`                         | Read the output, then `kk prompt`                               |
| Work waits for you                                                                                                                                                        | `⇡ approval wanted`                       | See [Approvals](#approvals)                                     |
| The disk is low                                                                                                                                                           | `! trash 14 GB`                           | `kk trash empty`                                                |

The three lines from the watcher's deep checks come from [saved results](../13-architecture/schema.md#tables), so each says how long ago the watcher looked. A line leaves the list when its cause is gone. There is no "mark as read", so the list always equals what is true now. The one exception is a [base change undone](../05-cascade.md#edits-that-undo-an-update) on purpose, which you may dismiss. How is not designed yet. Good news, such as a [landed](../appendix-a-glossary.md#land) thread, goes to [notifications](../12-observability.md#notifications) and to [`kk events`](../09-commands.md#kk-events).

The list comes from the [attention events](../12-observability.md#attention-events) that also cause notifications. [Waking](../13-architecture/harness-adapter.md#starting-a-turn) and [conflicts](../05-cascade.md#conflicts) belong to their own chapters.

## Approvals

An [approval](../appendix-a-glossary.md#approval) here is your yes or no to one [proposed](../appendix-a-glossary.md#proposed) piece of work. Work reaches this point when its [checks](../appendix-a-glossary.md#check) have passed and its [approval setting](../07-publishing.md#approval) is `human`. Press `a` on the [thread](../appendix-a-glossary.md#thread) to open the card:

```text
╭─ approve sync-screen ──────────────────────────────────────────────────╮
│  into       main                                                       │
│  tip        7d20b41 (recorded)                                         │
│  revisions  3   Add the sync screen                                    │
│                 Show the retry state                                   │
│                 Test the empty screen                                  │
│  changes    9 files  +412 -38                                          │
│  checks     bun test  passed in 41s                                    │
│                                                                        │
│  see it:  jj diff --from 4be19c7 --to 7d20b41                          │
│                                                                        │
│  a approve      r reject with a reason      esc leave it waiting       │
╰────────────────────────────────────────────────────────────────────────╯
```

- `a` runs [`kk approve`](../09-commands.md#kk-approve). `r` asks for one line of text and runs `kk approve <thread> --reject -m <text>`, which returns the thread to [`active`](../03-threads.md#lifecycle) with your reason.
- Only the [owner](../appendix-a-glossary.md#owner) may approve. Approval covers the exact tip on the card. If it has changed, kiki refuses, changes nothing, and draws a new card.
- With the `pr` setting, the decision is made on GitHub. The card shows the [pull request](../appendix-a-glossary.md#ext-pull-request)'s address and has no `a` key.

These are not the [harness](../appendix-a-glossary.md#harness)'s permission [prompts](../appendix-a-glossary.md#ext-prompt). Kiki [never answers those](../04-authority.md#permission-settings); they appear in the [agent](../appendix-a-glossary.md#ext-agent)'s own [terminal](../appendix-a-glossary.md#ext-terminal).

### Confirming a destructive action

Some actions need a [confirmation](../04-authority.md#confirming-destructive-commands), such as `x` on a [thread](../appendix-a-glossary.md#thread) with unlanded work. The [TUI](../appendix-a-glossary.md#kk-tui) shows the plan that the command would print:

```text
╭─ close fix-login ──────────────────────────────────────────────────────╮
│  checks for main run first: bun test                                   │
│  2 finished revisions will be kept, not landed                         │
│  bookmark fix-login will be kept                                       │
│  1 terminal will end; the folder goes to the trash for 7 days          │
│                                                                        │
│  y close it      esc keep working                                      │
╰────────────────────────────────────────────────────────────────────────╯
```

For a thread that you created on top of another thread, the card asks `f fold` or `k keep` instead, like [`kk close --fold`](../09-commands.md#kk-close) and `kk close --keep`. After you press a key, kiki checks the plan again. If it has changed, kiki stops and shows the new plan. `esc` is always safe.

Closing does not wait for [checks](../appendix-a-glossary.md#check). The row shows `⇡` at once, and the checks run in the background. For a [root thread](../appendix-a-glossary.md#root-thread), the [trunk gates](../07-publishing.md#landing-on-trunk) run, and then kiki keeps its [revisions](../appendix-a-glossary.md#ext-revision) and [bookmark](../appendix-a-glossary.md#bookmark) for you to [land](../appendix-a-glossary.md#land). A [fold](../appendix-a-glossary.md#fold) happens at the parent's next [safe moment](../appendix-a-glossary.md#safe-moment), or when the parent's [agent](../appendix-a-glossary.md#ext-agent) runs [`kk sync`](../09-commands.md#kk-sync). After a failed check the thread is [`active`](../03-threads.md#lifecycle) again, and kiki proposes it again when it next finishes. To drop that wish, run `kk close --cancel`.

Closing refuses while the folder holds an [unsaved file](../02-invariants.md#no-edit-is-lost), one that [jj](../appendix-a-glossary.md#ext-jj) would not save, and names it.

## Glyphs

A [glyph](../appendix-a-glossary.md#ext-glyph) is a small symbol that stands for a state. A row has at most two: one for the [thread](../appendix-a-glossary.md#thread)'s place against its [base](../appendix-a-glossary.md#base), and one for its [agent](../appendix-a-glossary.md#ext-agent) or lifecycle.

| Glyph | Meaning                                                                                                                                                     | Column |
| ----- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- | ------ |
| `──`  | In sync with its base                                                                                                                                       | Base   |
| `↻`   | [`behind`](../appendix-a-glossary.md#behind) or [`updating`](../appendix-a-glossary.md#base-update)                                                         | Base   |
| `✗`   | [`conflicted`](../appendix-a-glossary.md#conflicted)                                                                                                        | Base   |
| `!`   | Needs repair: [`diverged`](../appendix-a-glossary.md#diverged), [`recovery`](../appendix-a-glossary.md#recovery), or [`failed`](../03-threads.md#lifecycle) | Either |
| `○`   | Agent [`idle`](../appendix-a-glossary.md#agent-display-states): no turn yet                                                                                 | Agent  |
| `●`   | Agent `working`                                                                                                                                             | Agent  |
| `✓`   | Agent `finished`: its turn ended                                                                                                                            | Agent  |
| `◐`   | Agent `blocked`                                                                                                                                             | Agent  |
| `·`   | Agent `stopped`: no [harness](../appendix-a-glossary.md#harness) is running                                                                                 | Agent  |
| `…`   | `creating` or `closing`                                                                                                                                     | Agent  |
| `⇡`   | [`proposed`](../appendix-a-glossary.md#proposed): its [gates](../appendix-a-glossary.md#gate) are running                                                   | Agent  |
| `⤓`   | [`folded`](../appendix-a-glossary.md#fold) or [`landed`](../appendix-a-glossary.md#land), not yet [cleaned up](../appendix-a-glossary.md#cleanup)           | Agent  |
| `□`   | `closed`                                                                                                                                                    | Agent  |
| `▸`   | The current thread                                                                                                                                          | Margin |
| `>`   | The selected row                                                                                                                                            | Margin |

In the base column, `!` wins over `✗`, and `✗` wins over `↻`. The [lifecycle](../03-threads.md#lifecycle), [conditions](../03-threads.md#conditions), and [agent display](../03-threads.md#agent-display) sections define these states.

[`kk ls`](../09-commands.md#kk-ls) and [`kk status`](../09-commands.md#kk-status) use the same glyphs. Every state must be [readable without color](../02-invariants.md#state-is-readable-without-color), so no two states share a glyph and differ only by color. Wherever `!`, `…`, `↻`, or `⤓` could mean two things, the words on the row say which. Color is a shortcut for your eyes. With [`NO_COLOR`](https://no-color.org/) set, there is none.

## Keys

Keys act on the selected row. Each one is a command you could have typed.

| Key                | What it does                                                                                           | Command                                             |
| ------------------ | ------------------------------------------------------------------------------------------------------ | --------------------------------------------------- |
| `↑` `↓` or `k` `j` | Move                                                                                                   | None                                                |
| `tab`              | Move between the tree and the [attention list](../appendix-a-glossary.md#attention-list)               | None                                                |
| `enter`            | Show the [thread](../appendix-a-glossary.md#thread) in [Rex.app](../appendix-a-glossary.md#rex-app)    | [`kk switch`](../09-commands.md#kk-switch)          |
| `n`                | New thread on [trunk](../appendix-a-glossary.md#ext-trunk)                                             | [`kk new --base trunk`](../09-commands.md#kk-new)   |
| `N`                | New child of the selected thread                                                                       | `kk new --base <thread>`                            |
| `p`                | Send the [agent](../appendix-a-glossary.md#ext-agent) a [prompt](../appendix-a-glossary.md#ext-prompt) | [`kk prompt`](../09-commands.md#kk-prompt)          |
| `a`                | Open the [approval](../appendix-a-glossary.md#approval) card                                           | [`kk approve`](../09-commands.md#kk-approve)        |
| `x`                | Close the thread                                                                                       | [`kk close`](../09-commands.md#kk-close)            |
| `o`                | Reopen a closed thread                                                                                 | [`kk reopen`](../09-commands.md#kk-reopen)          |
| `s`                | Restart a stopped agent                                                                                | [`kk restart`](../09-commands.md#kk-restart)        |
| `f`                | Show repair choices                                                                                    | [`kk repair`](../09-commands.md#kk-repair)          |
| `e`                | Show this thread's events                                                                              | [`kk events --thread`](../09-commands.md#kk-events) |
| `z`                | Show or hide closed threads                                                                            | [`kk ls --all`](../09-commands.md#kk-ls)            |
| `?`                | Show every key and its command                                                                         | None                                                |
| `q`                | Quit                                                                                                   | None                                                |

`n`, `N`, and `p` open a short form at the bottom of the screen. The form for a new thread asks for a name and a first prompt, and both may be empty. If kiki refuses, for example because the [agent cap](../appendix-a-glossary.md#agent-cap) is reached, the form stays open with the reason and your text.

Actions that can be rare or far-reaching have no key. Run them as commands: `kk close --cancel`, [`kk landed`](../09-commands.md#kk-landed), [`kk set`](../09-commands.md#kk-set), [`kk detach`](../09-commands.md#kk-detach), [`kk sync`](../09-commands.md#kk-sync), [`kk repo unregister`](../09-commands.md#kk-repo), and [`kk trash empty`](../09-commands.md#kk-trash).

<a id="showing-a-thread-in-rexapp"></a>

## Showing a thread in Rex.app

[Rex.app](../appendix-a-glossary.md#rex-app) is the Mac program that draws the [terminals](../appendix-a-glossary.md#ext-terminal). When you press `enter`, kiki does what [`kk switch`](../09-commands.md#kk-switch) does:

1. It asks Rex.app to show the [thread](../appendix-a-glossary.md#thread)'s [Rex session](../appendix-a-glossary.md#rex-session), and opens the app if it is closed.
2. The [TUI](../appendix-a-glossary.md#kk-tui) stays where it is, in its own terminal.
3. If the app does not answer, the TUI says so and changes nothing. The [agent](../appendix-a-glossary.md#ext-agent) keeps running, because [the dedicated Rex server](../13-architecture/terminal-runtime.md#the-dedicated-server), not the app, holds its terminal.

Kiki moves a window only when you ask. An update, a [wake](../appendix-a-glossary.md#wake), a notification, or a [cleanup](../appendix-a-glossary.md#cleanup) never brings a window to the front.

A thread with a [`stopped`](../appendix-a-glossary.md#agent-display-states) agent can still be shown, with whatever its terminals last printed. A [`closed`](../03-threads.md#lifecycle) thread has no terminals, so `enter` names [`kk reopen`](../09-commands.md#kk-reopen).

That Rex.app can open kiki's server, and that kiki can move one window, are documented, not yet tested; see [Observations](../15-build-sequencing.md#observations). If it fails, kiki needs its own terminal client ([D-0023](https://github.com/skeswa/kiki/blob/main/journal/decisions/0023-let-rex-app-draw-terminals.md)).

## Narrow terminals

The [TUI](../appendix-a-glossary.md#kk-tui) drops the least useful parts first:

| Width in columns | What changes                                                                        |
| ---------------- | ----------------------------------------------------------------------------------- |
| 80 or more       | Everything above                                                                    |
| 60 to 79         | No [harness](../appendix-a-glossary.md#harness) and no details                      |
| 40 to 59         | Words appear only for a problem; [glyphs](../appendix-a-glossary.md#ext-glyph) stay |
| Under 40         | Only the [attention list](../appendix-a-glossary.md#attention-list)                 |

```text
 kestrel  4/5 live
   main
   ├─ offline-sync     ── ●
 > │  ├─ sync-retry    ✗  ✓ conflicted
 ▸ │  └─ sync-screen   ↻  ●
   └─ fix-login        ── ◐ blocked
─ needs you (2) ────────────────────
   ✗ sync-retry   conflict
   ◐ fix-login    prompt
 ? keys   q quit
```

On a short screen, the attention list keeps its space and the tree scrolls. Names are cut in the middle and keep both ends, so `sync-retry-network` becomes `sync-…network`. When the words are hidden, every state still has its own glyph or its own words in [`kk status`](../09-commands.md#kk-status).

## What the TUI does not do

- It draws no [agent terminal](../appendix-a-glossary.md#agent-terminal) and no [scrollback](../appendix-a-glossary.md#ext-scrollback). [Rex.app](../appendix-a-glossary.md#rex-app) does.
- It shows no file changes. Use `jj diff`, [`kk status`](../09-commands.md#kk-status), or your editor.
- It shows no conversation, no [CI](../appendix-a-glossary.md#ext-ci) results, and no [pull request](../appendix-a-glossary.md#ext-pull-request) comments.
- It answers no [harness](../appendix-a-glossary.md#harness) [prompt](../appendix-a-glossary.md#ext-prompt), and it types into no [terminal](../appendix-a-glossary.md#ext-terminal).
- It edits no settings. Edit the [configuration file](../11-configuration.md#where-settings-live).
- It sends no notifications. The [watcher](../appendix-a-glossary.md#watcher) does that, open [TUI](../appendix-a-glossary.md#kk-tui) or not.
- It does not need a mouse, and it does not use one.
- It does not run on another computer. Viewing over [SSH](../appendix-a-glossary.md#ext-ssh) and kiki's own terminal client come [after v1](../16-roadmap.md#next).
