# Storyboard

The earlier chapters describe what kiki does one verb at a time. This chapter describes what kiki feels like across one work-week. It follows a single developer through a porting project. The project crosses three repos. It tests every branching, merging, and abandoning pattern that the rest of the book promises to support.

The developer is porting the iOS Kestrel app to Android. Product is still iterating on the spec while the port happens. Two other repos, the user-facing docs and the marketing site, also need attention along the way. The three repos are:

- `kestrel-mobile`: the iOS/Android codebase, where the port lives.
- `kestrel-docs`: the user-facing product documentation.
- `kestrel-www`: the marketing site, where one copyright year is wrong.

A storyboard tells a story as a series of scenes. This one introduces no new commands, flags, [glyphs](../appendix-a-glossary.md#ext-glyph), or screen elements. Every step must follow the chapters that define behavior:

- Each step that depends on a specific rule cites the chapter that defines it.
- Report steps that require behavior outside the specification. Do not add interface behavior to make the example work.

[Transcripts](../appendix-a-glossary.md#thread-transcript) and wireframes in this chapter show the fields the [specification](spec.md) promises, in a plausible terminal shape. Exact spacing, column ordering, and any output text the spec does not fix are only examples. They show what kiki _might_ look like in motion, not what an implementation must print byte-for-byte. Three things do follow the spec: the glyphs, the promised cascade-state words (`in sync`, `pending`, `conflicted`), and the empty-state placeholder. What kiki says to an [agent](../appendix-a-glossary.md#ext-agent) is defined by [Cascade](../05-cascade.md) and is not quoted here.

Acts are time-stamped (`Day · HH:MM — <repo>`) so the order of events is easy to follow. Over the week:

- product changes its mind twice;
- work stacks up;
- a [thread](../appendix-a-glossary.md#thread) is abandoned before it is finished;
- a [cascade](../appendix-a-glossary.md#cascade-reconciliation) conflicts and recovers (a cascade carries a parent thread's change to the threads that follow it);
- a laptop reboots overnight;
- the week closes with a stack of merged [PRs](../appendix-a-glossary.md#ext-pull-request) and a quiet [TUI](../appendix-a-glossary.md#ext-tui).

## Act 1: Bootstrapping

### Mon 09:14, kestrel-mobile, kestrel-docs, kestrel-www

`kestrel-mobile` is already kiki-registered. The developer brought it under kiki's management on an earlier project, and no [threads](../appendix-a-glossary.md#thread) from that work are still active. (A thread is kiki's unit of work: one line of changes with its own files, terminals, and [agent](../appendix-a-glossary.md#ext-agent).)

The two new-to-kiki repos for this week are `kestrel-docs` and `kestrel-www`. The developer runs `kk init` in each. `kk init` is [idempotent](https://en.wikipedia.org/wiki/Idempotence): running it again changes nothing. It never creates a starter thread (see [Commands · `kk init`](../09-commands.md#kk-init)).

Registering a repo needs a one-shot [approval](../appendix-a-glossary.md#human-approval): one that works only once. So the first `kk init` shows an approval card in the terminal where it was typed, and it registers only after the developer presses `enter`:

```console
$ cd ~/code/kestrel-docs && kk init
╭─ Register ~/code/kestrel-docs? ──────────────────────────╮
│                                                          │
│  Adds this repo to kiki as repo 9b0c1d4f.                │
│  Creates ~/.config/kiki/repos/9b0c1d4f/ for its state.   │
│  Writes nothing inside the repository.                   │
│  plan 3c1e77a0 · one use · expires 30s                   │
│                                                          │
│   ⏎  Register      esc  Cancel                           │
╰──────────────────────────────────────────────────────────╯
registered  ~/code/kestrel-docs  (mon 2026-05-04 09:15:10)
threads     0 active, 0 closed
state       ~/.config/kiki/repos/9b0c1d4f/state.db

$ cd ~/code/kestrel-www && kk init          # same card for this repo; after approval:
registered  ~/code/kestrel-www  (mon 2026-05-04 09:15:32)
threads     0 active, 0 closed
state       ~/.config/kiki/repos/2e7a8c5b/state.db
```

The card is drawn by the [`kk`](../appendix-a-glossary.md#kk) process the developer ran. That process is the enrolled [`ApprovalPresenter`](../appendix-a-glossary.md#approvalpresenter), the program allowed to show and confirm an approval. The presenter was enrolled on the earlier project, so `kk init` does not enroll one again here (see [Commands · First run](../09-commands.md#first-run)). Every later approval in this story uses the same card shape. The story draws the card the first time each kind of command runs and says "after approval" afterwards.

This developer has not activated an [automation policy](../appendix-a-glossary.md#automation-policy), so a person confirms every approval in this story. The card is the human path. On a machine with an activated policy, a matching rule approves the same `kk` command with no card (see [Interface · spec](spec.md#approval-without-a-card)).

The developer returns to `kestrel-mobile` and types bare `kk`. The repo is registered and the [TUI](../appendix-a-glossary.md#ext-tui) ships, so the [overlay](../appendix-a-glossary.md#overlay-tui) opens in `NAVIGATE` mode. The overlay is kiki's interactive screen. There are no threads to navigate, so it shows the empty-state placeholder, with `n` and `?` as the only active verbs (see [Interface · spec](spec.md#overlay)).

```text
 kiki · NAVIGATE · kestrel-mobile                                              ?  esc

 STACK                              │  no threads — press `n` to create one
                                    │
                                    │
                                    │
 ACTIVITY                           │
                                    │
                                    │
                                    │
 ─────────────────────────────────────────────────────────────────────────────────────
```

> kkd: [`kkd`](../appendix-a-glossary.md#kkd) is kiki's background [daemon](<https://en.wikipedia.org/wiki/Daemon_(computing)>). `kk init` does two things:
>
> - It adds a row to `~/.config/kiki/state.db` (the cross-repo registry; see [Schema](../13-architecture/schema.md#database-split)) under a new `<repo_id>` [UUID](../appendix-a-glossary.md#ext-uuid), a random id.
> - It then creates `~/.config/kiki/repos/<repo_id>/` for per-repo runtime state. That directory holds:
>   - `state.db`, which includes the [audit](../appendix-a-glossary.md#ext-audit-log) table; the daemon lets rows be added to that table and nothing else;
>   - the repo-local config that lives outside the repository;
>   - per-thread [credentials](../appendix-a-glossary.md#ext-credential);
>   - per-thread error logs.
>
> Nothing is written inside the source repo's filesystem.

## Act 2: The skeleton thread

### Mon 10:42, kestrel-mobile

The first [thread](../appendix-a-glossary.md#thread) will scaffold (build the bare frame of) Android navigation: the gradle module, a top-level `NavHost`, and a Material 3 theme that mirrors the iOS app's tab structure.

Kiki runs its terminals in [Rex](../appendix-a-glossary.md#rex), a [terminal multiplexer](../appendix-a-glossary.md#ext-terminal-multiplexer), and shows them in its own [kiki client](../appendix-a-glossary.md#kiki-client). The client's [thread sidebar](../appendix-a-glossary.md#thread-sidebar) already gives a list of threads. With only one thread, the sidebar is enough, so the developer leaves the optional UI [pane](../appendix-a-glossary.md#ext-pane) off for now (see [Interface · spec](spec.md#ui-pane)).

```console
$ kk new android-skel -m "Scaffold Android navigation: gradle module,
  NavHost, Material 3 theme. Match the iOS app's tab structure but use a
  NavigationBar rather than UITabBarController."
╭─ New thread kestrel-mobile/android-skel? ────────────────╮
│                                                          │
│  base        main                                        │
│  follows     ── no follow                                │
│  workspace   ~/code/kestrel-mobile-kiki-android-skel     │
│  harness     claude-code                                 │
│  prompt      the -m text above (digest 41c0e7b2)         │
│  plan a41c08d3 · one use · expires 30s                   │
│                                                          │
│   ⏎  Spawn      esc  Cancel                              │
╰──────────────────────────────────────────────────────────╯
```

Creating a thread needs a one-shot [approval](../appendix-a-glossary.md#human-approval). This is the first `kk new` of the week, so the card is shown above. It names the [base](../appendix-a-glossary.md#base), the [follows](../appendix-a-glossary.md#follows) choice, the workspace, the harness, and a [digest](../appendix-a-glossary.md#ext-hash) of the [first prompt](../appendix-a-glossary.md#ext-prompt) (see [Interface · spec](spec.md#forms)). The developer presses `enter`.

After approval, `kk new` runs a [durable](../appendix-a-glossary.md#ext-durable) creation [saga](../appendix-a-glossary.md#saga): a multi-step operation that records each step so it can recover after a crash. The saga covers (see [Threads · creation](../03-threads.md#creation)):

- the thread's row in kiki's [database](../13-architecture/schema.md#tables);
- the [jj workspace](../appendix-a-glossary.md#workspace) at `~/code/kestrel-mobile-kiki-android-skel/` (the thread's own copy of the files);
- the first [change](../appendix-a-glossary.md#ext-change) and the saved [live head](../appendix-a-glossary.md#live-head) (where the thread's work now stands);
- the checkpoint [bookmark](../appendix-a-glossary.md#bookmark) (a name for one commit);
- the per-thread [credential](../appendix-a-glossary.md#ext-credential);
- isolated [harness](../appendix-a-glossary.md#harness) settings (the harness is the [agent](../appendix-a-glossary.md#ext-agent) program);
- the [terminal group](../appendix-a-glossary.md#terminal-group).

The terminal group is one [Rex session](../appendix-a-glossary.md#rex-session) on the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server). It has an agent pane and a [shell pane](../appendix-a-glossary.md#shell-pane) in its first tab. Each pane's direct child is the kiki [pane launcher](../appendix-a-glossary.md#pane-launcher). The harness launches last, after its [safe boundary](../appendix-a-glossary.md#safe-boundary) (a moment when kiki may change its files) exists. The terminal group exists on the server whether or not anyone is looking at it.

The developer ran `kk new` in an ordinary terminal that is not a pane of a [kiki client](../appendix-a-glossary.md#kiki-client). So there is no caller client (no view tied to this command) to move. `kk new` succeeds, moves nobody's view, and prints how to reach the thread.

Kiki promises to move no attached client's view while it sets up terminals. Each kiki client keeps its own view, and kiki never asks Rex to change what a Rex session treats as focused. Whether the promise holds with clients attached is still an unproven [acceptance gate](../appendix-a-glossary.md#acceptance-gate) (see [Commands · `kk new`](../09-commands.md#kk-new)).

The developer opens a view:

```console
$ kk attach android-skel
```

`kk attach` opens the kiki client, a full-screen view that [`kk`](../appendix-a-glossary.md#kk) draws in this terminal. It works in two steps (see [Commands · `kk attach`](../09-commands.md#kk-attach)):

1. It asks [`kkd`](../appendix-a-glossary.md#kkd) to ensure the dedicated server is running. `kk attach` never starts a Rex server itself.
2. It then connects to that server as a Rex [client](../appendix-a-glossary.md#ext-client-server), and it registers with `kkd` so that a later `kk switch` can find it.

So this client can only show kiki's server, never a Rex server the developer uses for other work.

This is the developer's terminal for the rest of the week. The thread sidebar is on the left, with one row under the repo's name. The agent pane is on top and the shell pane below it. The bottom line is the [client bar](../appendix-a-glossary.md#client-bar), which names the thread on screen and its state (see [Interface · spec](spec.md#kiki-client)).

```text
 kestrel-mobile                     │ agent · android-skel
 ▸ android-skel    ── ●             │
                                    │ > human
                                    │   Scaffold Android navigation: gradle module,
                                    │   NavHost, Material 3 theme. Match the iOS app's
                                    │   tab structure but use a NavigationBar rather
                                    │   than UITabBarController.
                                    │
                                    │ ● working   4s   esc to interrupt
                                    │
                                    │   reading app/src/main/AndroidManifest.xml ...
                                    │
                                    │─ shell ──────────────────────────────────────────
                                    │ android-skel $ _
                                    │
                                    │
 ──────────────────────────────────────────────────────────────────────────────────────
 kestrel-mobile/android-skel  ── in sync  ● working                          ctrl+g ?
```

The sidebar is kiki's own drawing. Its rows come from `kkd`'s summary of the threads, not from Rex. It is navigation only: `enter` or a click on a row switches this client to that thread, and no other kiki verb has a key there. So nothing done in the sidebar can [spawn](../03-threads.md#creation) a thread, publish, close, or interrupt. Consequential verbs use foreground approval cards, issued by the [daemon](../appendix-a-glossary.md#ext-daemon) and shown in the [overlay](../appendix-a-glossary.md#overlay-tui) (see [Interface · spec](spec.md#thread-sidebar)).

> kkd: each creation step and [compensation](../appendix-a-glossary.md#compensation) (a step that undoes an earlier one) is written to a [journal](../appendix-a-glossary.md#lifecycle-journal). A crash leaves `Creating` or `CreateFailed` for restart recovery (see [lifecycle states](../appendix-a-glossary.md#thread-lifecycle-states)). Kiki does not rely on a [transaction](../appendix-a-glossary.md#ext-transaction) that spans several systems.
>
> Kiki opens the agent launcher's [gate](../appendix-a-glossary.md#launch-gate) only after all of these are ready: the workspace, live head, checkpoint bookmark, credential, isolated [hook](../appendix-a-glossary.md#ext-hook) settings, and terminal group. Only the [ready handshake](../appendix-a-glossary.md#ready-handshake) of that [incarnation](../appendix-a-glossary.md#incarnation) (this one run of the agent program), bound to those settings, activates the thread.
>
> Rex's reply to the create call, the pane appearing, and any program status Rex reports are not evidence of any of it (see [Terminal runtime · provisioning](../13-architecture/terminal-runtime.md#provisioning)).

## Act 3: Branching off for auth

### Mon 14:20, kestrel-mobile

The skeleton thread is partway through wiring the `NavHost` and theme. The auth flow needs a parallel [thread](../appendix-a-glossary.md#thread) to start on. Auth depends on the navigation skeleton: the `login` destination, the back-stack rules. But it doesn't need to wait for the skeleton to finish.

The developer [spawns](../03-threads.md#creation) a child thread that [follows](../appendix-a-glossary.md#follows) the skeleton. Following is a live link from a child thread to a parent thread. It has two results (see [Cascade · classification](../05-cascade.md#classification)):

- When [jj](../appendix-a-glossary.md#ext-jj) itself rewrites the parent's commits, the result ([`NativeRewrite`](../appendix-a-glossary.md#nativerewrite)) will [materialize](../appendix-a-glossary.md#materialization) in `auth` at its boundary. To materialize is to update the files on disk to match what jj recorded.
- When the parent gains a newer commit ([`ParentAdvance`](../appendix-a-glossary.md#parentadvance)), kiki will explicitly advance `auth` onto it there.

```console
$ kk new auth --follows android-skel -m "Implement password login against the
  existing iOS endpoints. The NavHost in android-skel has a `login` destination
  scaffolded; wire onSuccess to pop to the home tab."
```

After approval (the same card as in Act 2, this time naming `android-skel` on its `follows` line), `--follows` records a live edge (a [follows edge](../appendix-a-glossary.md#follows-edge)) from `auth` to `android-skel`.

With a second thread, the stack of threads has a shape to look at. So between threads the developer added `[ui] ui_pane = true` to user config. `auth`'s tab comes up with a narrow UI [pane](../appendix-a-glossary.md#ext-pane) showing the Stack tree beside the [agent](../appendix-a-glossary.md#ext-agent) (see [Configuration](../11-configuration.md#ui-keys)). `android-skel`'s live [terminal group](../appendix-a-glossary.md#terminal-group) is not reshaped. The [thread sidebar](../appendix-a-glossary.md#thread-sidebar) now has two rows, and `auth`'s row carries the follows arrow `←● android-skel`.

The client's prefix key and then `k` now opens the [overlay](../appendix-a-glossary.md#overlay-tui) with both threads in the Stack tree. So does a bare [`kk`](../appendix-a-glossary.md#kk) typed in either thread's [shell pane](../appendix-a-glossary.md#shell-pane) (see [Interface · spec](spec.md#overlay)). The follows arrow `←●` marks the auth thread as a child of `android-skel`. `▸` marks whichever thread the cursor is on.

```text
 kiki · NAVIGATE · kestrel-mobile/auth                                         ?  esc

 STACK                              │  kestrel-mobile/auth
                                    │
 ● main             ──    in        │  bookmark    auth
 │                                  │  cascade     ── in sync
 ●─android-skel     ──    wrk       │  agent       ● working    34s
 │                                  │  pr          —
 ●─auth          ▸  ──    ←●        │  follows     android-skel → main
                                    │  workspace   ~/code/kestrel-mobile-kiki-auth
                                    │
 ACTIVITY                           │  ─ preview ────────────────────────────────────
                                    │
 ● auth           working     34s   │
 ● android-skel   working   3h41m   │
                                    │
 ─────────────────────────────────────────────────────────────────────────────────────
 kestrel-mobile  auth  ── in sync  claude-opus-4-7  ctx ●●●○○ 41%  last op 12s
```

Both threads are working concurrently. The Stack section orders them by `kk log` (parent above child). The Activity section orders the same threads flat by most-recent agent event. `tab` jumps the cursor between the two sections. `enter` switches the developer's own [kiki client](../appendix-a-glossary.md#kiki-client) to whichever thread the cursor is on (see [Interface · keymap](spec.md#keymap)).

The follows [DAG](https://en.wikipedia.org/wiki/Directed_acyclic_graph) (a graph with no loops) is, for now, two hops deep: `main → android-skel → auth`. Each active thread follows its parent's saved [workspace](../appendix-a-glossary.md#workspace) [head](../appendix-a-glossary.md#thread-head). Kiki does not assume that jj moves [bookmarks](../appendix-a-glossary.md#bookmark) forward by itself. jj may evolve (rewrite) several [descendant](../appendix-a-glossary.md#ext-ancestor) commits in one [operation](../appendix-a-glossary.md#ext-operation). Kiki still materializes and explains each affected workspace independently.

## Act 4: Product changes their mind (small)

### Tue 11:00, kestrel-mobile

Overnight, the navigation skeleton settled into a clean shape. Product responded with a small correction: the bottom-bar tab order should put `Library` left of `Discover`, not right.

The change is small enough that the developer makes it directly, without [spawning](../03-threads.md#creation) a [thread](../appendix-a-glossary.md#thread) for it. They switch to `android-skel` and move focus to the [shell pane](../appendix-a-glossary.md#shell-pane) below the [agent](../appendix-a-glossary.md#ext-agent). The shell pane already runs their `$SHELL`, and its [working directory](../appendix-a-glossary.md#ext-working-directory) is already the [jj](../appendix-a-glossary.md#ext-jj) [workspace](../appendix-a-glossary.md#workspace). They amend the relevant revision by hand:

```console
$ cd ~/code/kestrel-mobile-kiki-android-skel
$ jj describe -r @- -m "Scaffold Android navigation: NavHost + Material 3 + bottom NavigationBar (Library, Discover, Profile)"
```

They run `jj` directly. Kiki does not refuse direct `jj` or [`gh`](../appendix-a-glossary.md#ext-gh) operations, or direct [Rex](../appendix-a-glossary.md#rex) use. It watches the [op log](../appendix-a-glossary.md#ext-operation-log) ([jj's operation log](https://docs.jj-vcs.dev/latest/operation-log/)) and reacts to whatever it sees (see [Invariants](../02-invariants.md)).

jj evolves (rewrites) `auth`'s [descendant](../appendix-a-glossary.md#ext-ancestor) commit in shared repository state as part of rewriting the ancestor. But `auth`'s on-disk files stay as they were last [materialized](../appendix-a-glossary.md#materialization) (written to disk).

> kkd: the [op-log watcher](../appendix-a-glossary.md#op-log-watcher) compares the repository as it was before and after the [operation](../appendix-a-glossary.md#ext-operation). `auth` already descends from the evolved `android-skel` base. So the watcher classifies [`NativeRewrite`](../appendix-a-glossary.md#nativerewrite) and stores that exact [base transition](../appendix-a-glossary.md#base-transition) in a [`sync_intent`](../appendix-a-glossary.md#sync-intent), kiki's [durable](../appendix-a-glossary.md#ext-durable) record of one reconciliation. It does not schedule another [rebase](../appendix-a-glossary.md#ext-rebase) for work jj already evolved (see [Cascade · classification](../05-cascade.md#classification)).

A few seconds later, the auth agent finishes the function it was writing and prepares its next [tool batch](../appendix-a-glossary.md#tool-batch) (the [tool calls](../appendix-a-glossary.md#ext-tool-call) an agent sends together). The steps that follow are (see [Cascade · delivery protocol](../05-cascade.md#delivery-protocol)):

1. Kiki's exclusive [`PreToolUse`](../appendix-a-glossary.md#pretooluse) [hook](../appendix-a-glossary.md#ext-hook) (the only one allowed to run at that point) first sets a [durable](../appendix-a-glossary.md#ext-durable) `Block` [barrier](../appendix-a-glossary.md#delivery-barrier) for the entire batch.
2. The hook then probes (checks) the workspace.
3. Because the workspace is provably [stale](../appendix-a-glossary.md#ext-stale-workspace) and clean, the orchestrator (the part of `kkd` that runs the reconciliation) materializes its evolved state. The orchestrator stores the result, payload, anchor, and `Materialized` state.
4. Every call in that tool batch remains blocked.
5. `PostToolBatch` closes the soft-delivery barrier.
6. Only a later [model turn](../appendix-a-glossary.md#model-turn) may acknowledge the [intent](../appendix-a-glossary.md#intent) (confirm that the agent got it).

The [glyph](../appendix-a-glossary.md#ext-glyph) shows in two places: the [overlay](../appendix-a-glossary.md#overlay-tui)'s Stack row, and the [cascade](../appendix-a-glossary.md#cascade-reconciliation) glyph on `auth`'s row in the [thread sidebar](../appendix-a-glossary.md#thread-sidebar). In both, it briefly flips through `↻` (pending) and back to `──` (in sync) once the agent acknowledges.

No [toast](../appendix-a-glossary.md#toast) fires for this cascade. The toast for child threads only fires when at least two child reconciliations [coalesce](../appendix-a-glossary.md#coalescing) (combine into one) (see [Interface · toasts](spec.md#toasts)), and `auth` is the only affected thread.

The agent's view of the change is a single synthetic turn explaining what evolved and which files were materialized. (A synthetic turn is a message kiki writes into the conversation.) The developer's view is a brief glyph flip on one row. Neither has to do anything more. The act is undramatic on purpose. That is what an [ambient coordinator](../appendix-a-glossary.md#ambient-coordinator) looks like when it's working.

## Act 5: Cross-repo interlude: the copyright bump

### Tue 16:45, kestrel-www

In the middle of the auth work, the developer remembers that the marketing site's footer still says "© 2025". They do not interrupt either of the kestrel-mobile [threads](../appendix-a-glossary.md#thread). They open a separate terminal window, change directory, and [spawn](../03-threads.md#creation) a third thread in a different repo:

```console
$ cd ~/code/kestrel-www
$ kk new copyright-2026 -m "Bump copyright year in the footer to 2026.
  The string lives in components/Footer.tsx — replace the literal year
  only, do not touch any other footer copy."
```

After approval, the thread is created. The new thread has no [follows](../appendix-a-glossary.md#follows) link. `kestrel-www` has no other kiki threads, and no parent makes sense. That window is not a [pane](../appendix-a-glossary.md#ext-pane) of a [kiki client](../appendix-a-glossary.md#kiki-client), so again nobody's view moves.

The new thread gets its own [terminal group](../appendix-a-glossary.md#terminal-group) on the same server. The [thread sidebar](../appendix-a-glossary.md#thread-sidebar) in the developer's client now lists three threads under two repo names. The developer moves the cursor to the new row there and presses `enter`. That moves this client only. Then they work from that thread's [shell pane](../appendix-a-glossary.md#shell-pane).

The [agent](../appendix-a-glossary.md#ext-agent) edits one line. A minute later, the developer reviews the diff in the [overlay](../appendix-a-glossary.md#overlay-tui)'s [preview pane](../appendix-a-glossary.md#preview-pane) (`d`), is satisfied, and publishes:

```console
$ kk publish --ready -m "Bump copyright year to 2026"
╭─ Publish kestrel-www/copyright-2026? ────────────────────╮
│                                                          │
│  Places the checkpoint bookmark on the live head         │
│  (1 commit, described).                                  │
│  Pushes bookmark copyright-2026 to origin.               │
│  Opens a PR, ready for review, base main:                │
│  "Bump copyright year to 2026"                           │
│  plan 9e04b6d1 · one use · expires 30s                   │
│                                                          │
│   ⏎  Publish      esc  Cancel                            │
╰──────────────────────────────────────────────────────────╯
```

Publishing is visible outside the machine, so it needs a one-shot [approval](../appendix-a-glossary.md#human-approval). This is the first `kk publish` of the week, so the card is shown above. Before it builds the plan, publish checks that every commit it would push has a description; the agent described its one [commit](../appendix-a-glossary.md#ext-commit), so the check passes. The developer presses `enter`.

`--ready` opens the PR ([pull request](https://docs.github.com/en/pull-requests)) ready for review rather than as a draft (see [Publishing · defaults](../07-publishing.md#defaults)). The base branch resolves to `main` because the thread has no follows [ancestor](../appendix-a-glossary.md#ext-ancestor) (see [Publishing · PR base](../07-publishing.md#defaults)). [CI](../appendix-a-glossary.md#ext-ci) is green (its checks pass) within a minute. Marketing's reviewer approves. The developer merges via `gh pr merge` directly, with [`gh`](../appendix-a-glossary.md#ext-gh) (kiki does not gate that) and closes the thread:

```console
$ kk close
```

`kk close` needs a quiet agent; this one finished minutes ago. The close runs in this order (see [Threads · close](../03-threads.md#close)):

1. [Preflight](../appendix-a-glossary.md#preflight) checks that the [workspace](../appendix-a-glossary.md#workspace) is clean and builds the plan. If preparation is needed, the developer approves a separate workspace [snapshot](../09-commands.md#kk-thread-snapshot) first.
2. Kiki shows the plan in an approval card. The card lists the terminal group's [processes](../appendix-a-glossary.md#ext-process). It says the approval covers every process in that group at freeze time.
3. On the developer's `enter`, kiki [freezes](../appendix-a-glossary.md#freeze) every process in the terminal group: the agent, the [shell](../appendix-a-glossary.md#ext-shell), anything else running in its panes.
4. It repeats its loss check (the [post-freeze recheck](../appendix-a-glossary.md#post-freeze-recheck)) and scans for [holders](../appendix-a-glossary.md#holder) of the workspace outside the [frozen set](../appendix-a-glossary.md#frozen-set).
5. It checkpoints the [bookmark](../appendix-a-glossary.md#bookmark), does each child step (there are none here), and runs its [final proof](../appendix-a-glossary.md#final-proof).
6. Kiki then terminates the frozen processes itself and verifies each exit by OS process identity.
7. Only after that does it ask [Rex](../appendix-a-glossary.md#rex) to close the terminal group, recheck the filesystem, forget the [jj](../appendix-a-glossary.md#ext-jj) workspace, delete the [materialized](../appendix-a-glossary.md#materialization) directory, and mark the thread `Closed`.

Rex's reply to the close request is cleanup, not proof. The [verified exit](../appendix-a-glossary.md#verified-exit) is the proof. If a check had failed before the termination, the same processes would resume. The thread would not become a dead `Active` row.

The developer typed `kk close` in the thread's own shell pane, so that [`kk`](../appendix-a-glossary.md#kk) process ends with the group. `kk ls` shows the result. Kiki does not move the developer's client. It stays where it was and shows that the thread's terminal is gone, until the developer picks another row in the thread sidebar (see [Interface · spec](spec.md#each-client-has-its-own-view)).

Total time on the copyright bump: about twelve minutes. Nothing in `kestrel-mobile` was disturbed. The two `kestrel-mobile` threads remain active. `kestrel-www` now has one closed thread.

## Act 6: The docs thread, started in parallel

### Wed 09:14, kestrel-docs

Wednesday morning, product asks for first-pass documentation of the Android setup story. Beta testers should have something to read alongside the build they are about to receive. The docs live in their own repo. The developer [spawns](../03-threads.md#creation) a [thread](../appendix-a-glossary.md#thread) there:

```console
$ cd ~/code/kestrel-docs
$ kk new android-docs -m "Document the Android app's first-run flow:
  install from Firebase App Distribution, log in (password for now,
  biometric coming soon), grant notification permission, land on the
  Library tab. Match the structure of the iOS first-run page."
```

After approval, the thread is created. `kestrel-docs` has no other kiki threads either, so `android-docs` has no parent and follows nothing.

From any registered repo, `kk ls --all-repos` now lists every active thread across both repos (see [Commands · `kk ls`](../09-commands.md#kk-ls)):

- The exact column shape is up to the renderer. The spec promises a `repo` column when the listing covers more than one repo, and it promises to list active threads.
- The listing the developer sees contains `kestrel-mobile/android-skel`, `kestrel-mobile/auth` (with its follows arrow back to `android-skel`), and `kestrel-docs/android-docs`.
- `--all` would include closed threads, like `copyright-2026`. It is independent of `--all-repos` and is not passed here.

The developer keeps moving between threads with `kk switch`, and sometimes by selecting a row in the [thread sidebar](../appendix-a-glossary.md#thread-sidebar). `kk switch` moves the client that ran it and no other. It does not change any focus state in the [daemon](../appendix-a-glossary.md#ext-daemon) (see [Commands · `kk switch`](../09-commands.md#kk-switch)). This is [caller-local focus](../appendix-a-glossary.md#caller-local-focus).

Later that morning the developer runs `kk attach android-docs` in a second terminal window on another monitor, to keep the docs [agent](../appendix-a-glossary.md#ext-agent) in view. Both clients are now attached to the same server. A `kk switch auth` typed in the first window moves the first window only. The docs view stays where it is.

That needs nothing from [Rex](../appendix-a-glossary.md#rex). Each client keeps its own view. [`kkd`](../appendix-a-glossary.md#kkd) passes the request to the one client that is focused on the [pane](../appendix-a-glossary.md#ext-pane) where the command was typed, and that client moves itself. Had no single client been focused on that pane, `kk switch` would have moved no one and named `kk attach` (see [`NoCallerClient`](../appendix-a-glossary.md#nocallerclient)). The daemon is not "in" any thread; it is watching all of them.

## Act 7: Product changes their mind (big)

### Wed 15:30, kestrel-mobile

Mid-afternoon, product sends a chat message: scrap the password-first auth flow. Sales has been hearing repeated requests for biometric-first login from enterprise pilots. The team wants the Android beta to work that way from day one. Password is now a fallback, not the front door.

The auth [thread](../appendix-a-glossary.md#thread)'s direction is wrong, and not just in the details. Closing it and starting a new one is cleaner than re-prompting the [agent](../appendix-a-glossary.md#ext-agent) and watching it patch its way to a different design.

The `auth` agent is mid-task, and close needs a quiet agent. So the developer first stops it in its own [pane](../appendix-a-glossary.md#ext-pane) with the [harness](../appendix-a-glossary.md#harness)'s `esc`. Then they open the [overlay](../appendix-a-glossary.md#overlay-tui), cursor to `auth` in the Stack, and press `x`. The overlay asks the [daemon](../appendix-a-glossary.md#ext-daemon) for a close [challenge](../04-authority.md#two-phase-foreground-approval), which holds the one exact plan, and shows its approval card (see [Interface · forms](spec.md#forms)):

```text
 kiki · NAVIGATE · kestrel-mobile/auth                                         ?  esc

 STACK                              │  kestrel-mobile/auth
                                    │
 ● main             ──    in        │   ╭─ Close kestrel-mobile/auth? ───────────────╮
 │                                  │   │                                            │
 ●─android-skel     ──    wrk       │   │  Stops every process in the listed         │
 │                                  │   │  terminal group at freeze time: agent,     │
 ●─auth          ▸  ──    ←●        │   │  shell, ui (3 found now).                  │
                                    │   │  Forgets the jj workspace and removes      │
                                    │   │  ~/code/kestrel-mobile-kiki-auth.          │
                                    │   │  Tracked jj revisions are kept.            │
                                    │   │  No PR is open.                            │
                                    │   │                                            │
                                    │   │   ⏎  Close      esc  Cancel                │
                                    │   ╰────────────────────────────────────────────╯
 ACTIVITY                           │
 ─────────────────────────────────────────────────────────────────────────────────────
 kestrel-mobile  auth  ── in sync  claude-opus-4-7  ctx ●●●○○ 41%  last op 12s
```

The developer presses `enter`. `kk close` then does the following, in order:

1. It [freezes](../appendix-a-glossary.md#freeze) and rechecks every [process](../appendix-a-glossary.md#ext-process) in the [terminal group](../appendix-a-glossary.md#terminal-group).
2. It checkpoints the [bookmark](../appendix-a-glossary.md#bookmark) (places it on the thread's [live head](../appendix-a-glossary.md#live-head)) without [snapshotting](../appendix-a-glossary.md#ext-snapshot) or changing the frozen [workspace](../appendix-a-glossary.md#workspace).
3. It terminates the frozen processes with [verified exit](../appendix-a-glossary.md#verified-exit).
4. Then it closes the terminal group, forgets the workspace, and marks the thread `Closed`.

The developer specifically did not run `kk thread destroy`. That command is an irreversible deletion of kiki's thread record. It requires a one-use [human approval](../appendix-a-glossary.md#human-approval). Even so, destroy keeps the [jj](../appendix-a-glossary.md#ext-jj) [revisions](../appendix-a-glossary.md#ext-revision) (see [Threads · destroy](../03-threads.md#destroy)).

Then the developer [spawns](../03-threads.md#creation) the replacement:

```console
$ kk new auth-biometric --follows android-skel -m "Biometric-first login,
  with password as a fallback for devices without enrolled biometrics.
  Use AndroidX Biometric. The login NavHost destination is in
  android-skel; pop to the home tab on success, fall through to the
  password form on biometric failure."
```

After approval, the thread is created. The Stack tree's shape is unchanged: there is still one thread following `android-skel`. But its place in the tree now holds `auth-biometric`. The `auth` thread is gone from the active list. `kk ls --all` would still show it, marked closed (see [Commands · `kk ls`](../09-commands.md#kk-ls)).

## Act 8: A cascade conflict

### Thu 10:08, kestrel-mobile

Thursday morning, the `android-skel` [thread](../appendix-a-glossary.md#thread)'s [agent](../appendix-a-glossary.md#ext-agent) adds a new navigation-refactor revision. It moves the auth-related destinations out of the root `NavHost` into a nested `loginGraph`.

The parent's newest commit is not yet an [ancestor](../appendix-a-glossary.md#ext-ancestor) of `auth-biometric`'s work, so the [op-log watcher](../appendix-a-glossary.md#op-log-watcher) classifies the event as [`ParentAdvance`](../appendix-a-glossary.md#parentadvance). That means the parent gained a new [commit](../appendix-a-glossary.md#ext-commit) that the child does not yet contain. At `auth-biometric`'s next [safe boundary](../appendix-a-glossary.md#safe-boundary), the explicit advance onto that exact parent commit exposes textual [conflicts](../appendix-a-glossary.md#ext-conflict) in the same files the child changed.

The [reconciliation](../appendix-a-glossary.md#cascade-reconciliation)'s result contains [jj conflicts](https://docs.jj-vcs.dev/latest/conflicts/). So `auth-biometric`'s [cascade](../appendix-a-glossary.md#cascade-reconciliation) status reads `conflicted`, and it stays `conflicted` for as long as the result does. Kiki tells the agent about the reconciliation through the delivery protocol, as [Cascade · conflicts and escalation](../05-cascade.md#conflicts-and-escalation) defines.

A [loud](../11-configuration.md#what-each-level-does) notification fires. The cascade [glyph](../appendix-a-glossary.md#ext-glyph) on `auth-biometric`'s row in the [thread sidebar](../appendix-a-glossary.md#thread-sidebar) changes to `✗` in both of the developer's attached clients. The second window has no [overlay](../appendix-a-glossary.md#overlay-tui) open, so it also shows the event as a one-line [toast](../appendix-a-glossary.md#toast) on its [client bar](../appendix-a-glossary.md#client-bar) (see [Interface · spec](spec.md#notifications-outside-the-client)).

The developer happens to have the overlay focused on `android-skel`. From there, `auth-biometric` is a non-current thread, so the conflict appears as a toast. Toasts for cascade conflicts only fire on non-current threads (see [Interface · toasts](spec.md#toasts)). The conflicted thread's row also turns red:

```text
 kiki · NAVIGATE · kestrel-mobile/android-skel      ┌────────────────────────────────┐
                                                    │ ✗ auth-biometric conflicted    │
 STACK                              │               │   tap T to read transcript     │
                                                    └────────────────────────────────┘
 ● main             ──    in        │
 │                                  │
 ●─android-skel  ▸  ──    wrk       │
 │                                  │
 ●─auth-biometric   ✗    ←●         │
                                    │
```

The overlay's [credential](../appendix-a-glossary.md#ext-credential) belongs to `android-skel`, the thread it runs in. So pressing `T` here would first display an exact plan to read a sibling thread and require a one-use foreground approval (see [Authority · Sensitive reads](../04-authority.md#sensitive-reads)). The developer does not request it. After a switch into `auth-biometric`, later reads of that thread are reads of the current thread instead.

The developer cursors to `auth-biometric` and presses `enter`, which moves that client to the thread's agent [pane](../appendix-a-glossary.md#ext-pane). They move focus to the [shell pane](../appendix-a-glossary.md#shell-pane) below the agent. They resolve the conflict by hand, rather than leave it to the agent. [jj](../appendix-a-glossary.md#ext-jj) marks each conflict in the file, which makes the [merge](../appendix-a-glossary.md#ext-merge) manageable; the resolution touches three lines.

```console
$ cd ~/code/kestrel-mobile-kiki-auth-biometric
$ jj resolve
```

> kkd: the [op-log watcher](../appendix-a-glossary.md#op-log-watcher) sees the resolve op (one jj [operation](../appendix-a-glossary.md#ext-operation)) like any other external op. Once a later operation shows the thread's chain free of conflicts, its status leaves `conflicted` (see [Cascade · conflicts and escalation](../05-cascade.md#conflicts-and-escalation)). What the agent is told next is the delivery protocol's business, not the storyboard's.

The cascade glyph on `auth-biometric` returns to `──`. The conflict cost the developer about eight minutes of focused attention and zero corrupted state.

## Act 9: Publishing the stack

### Thu 16:00, kestrel-mobile

By late Thursday, the navigation skeleton is complete and the biometric-first auth flow works [end-to-end](../appendix-a-glossary.md#ext-end-to-end) against staging. The developer wants both [threads](../appendix-a-glossary.md#thread) in front of reviewers as a stack: skeleton at the bottom, auth-biometric on top. From the skeleton thread, they run a downstack publish (this thread and the unpublished threads stacked on it):

```console
$ kk publish --downstack --ready
```

What the flags and the flow do:

- `--downstack` publishes the current thread plus unpublished [descendants](../appendix-a-glossary.md#ext-ancestor), top-down (see [Commands · `kk publish`](../09-commands.md#kk-publish)).
- `--ready` opens both [PRs](../appendix-a-glossary.md#ext-pull-request) ready for review rather than as drafts (see [Publishing · defaults](../07-publishing.md#defaults)).
- After approval of the publish plan (the same card as in Act 5, this time listing both threads), kiki publishes ancestors first, then descendants. Skeleton's PR is created with base `main`. Then auth-biometric's PR is created with base `android-skel`.
- Each PR opens the editor separately with a fixed template that contains no [transcript](../appendix-a-glossary.md#thread-transcript) text, so the developer writes its title and body.
- AI drafting belongs to the later [metadata](../08-metadata.md) stage of work and is not part of this publishing flow (see [Publishing · PR text](../07-publishing.md#pr-text)).

Once both editors close and [`gh`](../appendix-a-glossary.md#ext-gh) returns success, `kk log --wide` shows the stack with notes on PR state, a [CI](../appendix-a-glossary.md#ext-ci) summary, [agent](../appendix-a-glossary.md#ext-agent) state, and last-activity age (see [Commands · `kk log`](../09-commands.md#kk-log)):

```console
$ kk log --wide
● main
│
●─android-skel  ▸  [#142]  ready  ●●●●● ci green  ● working   12m
│   ○  "Move auth destinations into a nested loginGraph"
│   ○  "Scaffold Android navigation: NavHost + Material 3 + bottom NavigationBar (Library, Discover, Profile)"
│
●─auth-biometric  [#143] ●  "Biometric-first auth flow"  ready  ●●●●● ci green  working    34s
```

The log prints parent above child, the same order as the [overlay](../appendix-a-glossary.md#overlay-tui)'s Stack section. The developer ran it from `android-skel`, so that thread is the current one: it is marked `▸` and expanded revision by revision. `auth-biometric` is a descendant off the current line, so it collapses to one summary line, which `--wide` enriches.

Reviewers approve through the day; the skeleton PR merges first. Kiki [polls](../appendix-a-glossary.md#ext-polling) GitHub through `gh` and notices the merge. What follows for `auth-biometric` (see [Cascade · parent merged](../05-cascade.md#parent-merged)):

1. Kiki records a [base transition](../appendix-a-glossary.md#base-transition), in the form of a [`ParentAdvance`](../appendix-a-glossary.md#parentadvance), to the exact merged default-branch commit.
2. At the child's [safe boundary](../appendix-a-glossary.md#safe-boundary) it [rebases](../appendix-a-glossary.md#ext-rebase) and [materializes](../appendix-a-glossary.md#materialization) the child locally.
3. It then stops with a named plan for updating the [remote](../appendix-a-glossary.md#ext-remote). The plan covers the exact [`--force-with-lease`](https://git-scm.com/docs/git-push#Documentation/git-push.txt---force-with-leaserefname) push (one that stops if someone else moved the branch first) and the PR-base change.
4. The developer reviews that plan in the foreground and confirms a one-use approval. That approval is claimed into one operation journal (see [Claiming an approval](../04-authority.md#claiming-an-approval)).
5. Only after the claimed journal completes both remote effects does kiki drop the [follows](../appendix-a-glossary.md#follows) link.

Without approval, the child remains locally reconciled with `remote update pending` visible.

> kkd: the parent-merge work is still recorded in four things: the exact-base [`sync_intent`](../appendix-a-glossary.md#sync-intent), the [follows edge](../appendix-a-glossary.md#follows-edge), the PR link, and the claimed remote-operation journal. The storyboard does not invent a second [cascade](../appendix-a-glossary.md#cascade-reconciliation) lifecycle for this case. The follows link is dropped only after local and approved remote updates succeed.

The `auth-biometric` row in the Stack updates after the parent-merge transition. The follows arrow `←●` disappears, since auth-biometric no longer follows anything. Shortly after, reviewers approve `auth-biometric` and that PR merges too. The week's port has landed on `main` as two clean [commits](../appendix-a-glossary.md#ext-commit).

## Act 10: Closing out

### Fri 09:00, across repos

The laptop installed an update and rebooted overnight. No process survives a reboot: the Rex server, every [agent](../appendix-a-glossary.md#ext-agent), and every [shell](../appendix-a-glossary.md#ext-shell) are gone.

[`kkd`](../appendix-a-glossary.md#kkd) comes back through its user service (a background program that the OS starts for one user). It runs as a [launchd](https://en.wikipedia.org/wiki/Launchd) user agent, not as a child of any terminal. The Rex server is its own [service-manager](../appendix-a-glossary.md#ext-service-manager) unit (a separate service), which `kkd` starts on demand and which outlives `kkd`. The developer opens a terminal and runs `kk attach android-skel`, which asks `kkd` to ensure the [dedicated server](../appendix-a-glossary.md#dedicated-rex-server) is running; `kkd` starts it again.

`kkd` always starts the server with [Rex](../appendix-a-glossary.md#rex)'s session restore turned off. So the new server is empty. No terminal comes back, and no program is started again.

The client still opens. It reports that `android-skel` has no terminal and points to `kk repair`. The [thread sidebar](../appendix-a-glossary.md#thread-sidebar) lists the three [threads](../appendix-a-glossary.md#thread), because its rows come from kiki's state and not from Rex. Each row shows `!` and its lifecycle label where the [cascade](../appendix-a-glossary.md#cascade-reconciliation) and agent [glyphs](../appendix-a-glossary.md#ext-glyph) were (see [Interface · spec](spec.md#degradation)).

```text
 kestrel-mobile                        │
 ▸ android-skel    ! ProjectionDiverged│
   auth-biometric  ! ProjectionDiverged│   no terminal: TerminalMissing
 kestrel-docs                          │   run `kk repair android-skel`
   android-docs    ! ProjectionDiverged│
                                       │
 ──────────────────────────────────────────────────────────────────────────────────────
 kestrel-mobile/android-skel  ── in sync  ! ProjectionDiverged               ctrl+g ?
```

The rows name Thursday's threads. No row shows a running agent, and nothing came back by itself:

- The server restores nothing, and the Rex configuration kiki generates holds no rule that lets Rex start a program again. So no [harness](../appendix-a-glossary.md#harness) was restarted.
- There is no [pane](../appendix-a-glossary.md#ext-pane), no [launcher](../appendix-a-glossary.md#pane-launcher), no [credential](../appendix-a-glossary.md#ext-credential), no launch settings, and no [ready handshake](../appendix-a-glossary.md#ready-handshake).

`kk ls --all-repos` says the same thing. `android-skel`, `auth-biometric`, and `android-docs` are each listed as `ProjectionDiverged` with the reason [`TerminalMissing`](../appendix-a-glossary.md#terminalmissing). None is `Active`. (`ProjectionDiverged` is the [lifecycle state](../appendix-a-glossary.md#thread-lifecycle-states) for a thread whose outside pieces no longer match kiki's records.)

> kkd: the server it now talks to has a different `server_instance_id` (see [server instance](../appendix-a-glossary.md#server-instance)). Every [binding](../appendix-a-glossary.md#terminal-binding) from the old instance is ended, and every [incarnation](../appendix-a-glossary.md#incarnation) is retired without acknowledgement (no pending delivery counts as received).
>
> The [orphan](../appendix-a-glossary.md#orphan) scan finds none of the recorded [process](../appendix-a-glossary.md#ext-process) identities alive (a reboot leaves nothing) and no stray holder of any [workspace](../appendix-a-glossary.md#workspace). The new server is empty, so there is no leftover terminal container to account for either.
>
> No [`OrphanedProcess`](../appendix-a-glossary.md#orphanedprocess) issue is raised. Each thread gets `TerminalMissing` (see [Terminal runtime · runtime changes are reconciliation](../13-architecture/terminal-runtime.md#runtime-changes-are-reconciliation)).

The mobile work has merged, and the docs draft is committed and waiting on product. So the developer does not restart agents just to stop them. `kk repair` diagnoses a thread and names its plans: [`restart-terminal`](../appendix-a-glossary.md#restart-terminal), which restarts the terminal and the agent, or [`close-without-terminal`](../appendix-a-glossary.md#close-without-terminal) (see [Commands · `kk repair`](../09-commands.md#kk-repair)). The developer takes the second, from a second terminal window.

```console
$ kk repair auth-biometric                  # read-only: prints the diagnosis and plan ids
$ kk repair auth-biometric --apply <repair-id>
$ kk repair android-skel --apply <repair-id>
$ cd ~/code/kestrel-docs && kk repair android-docs --apply <repair-id>
```

Each apply shows its approval card first:

- The card lists the terminal containers the plan covers, with the processes in each. Here it lists none: the reboot ended every process, and the new server is empty.
- The card says the approval covers every process in the listed containers at freeze time.
- Kiki would tie a leftover container to the thread only by its own record of an ended binding or by OS evidence, never by a label or an id.
- The [loss inventory](../appendix-a-glossary.md#loss-inventory) already ran in [preflight](../appendix-a-glossary.md#preflight), before the card.

On approval the plan runs in this order (see [Threads · projection divergence and repair](../03-threads.md#projection-divergence-and-repair)):

1. It [freezes](../appendix-a-glossary.md#freeze) the processes in each listed container. Nothing is terminated yet. With no container listed, as here, there is nothing to freeze.
2. It repeats the loss check (the post-freeze recheck), scans for [holders](../appendix-a-glossary.md#holder) of the workspace outside the listed containers, checkpoints exactly as an ordinary close does, and does each child step.
3. It runs the [final proof](../appendix-a-glossary.md#final-proof): each listed container still holds exactly the processes recorded at the freeze.
4. Only then does it terminate those processes itself with [verified exit](../appendix-a-glossary.md#verified-exit) and send the close request for each listed container.
5. It rechecks the filesystem, forgets the [jj](../appendix-a-glossary.md#ext-jj) workspace, and removes the [materialized](../appendix-a-glossary.md#materialization) directory.
6. It transitions the thread to `Closed`.

This is the same order as an ordinary close. If a check fails before the final proof, the frozen processes resume and nothing is lost.

Merged revisions live on `main`. The docs thread's revisions stay under its checkpoint [bookmark](../appendix-a-glossary.md#bookmark). [PRs](../appendix-a-glossary.md#ext-pull-request) remain untouched.

Had a thread still been in flight, the developer would have applied the `restart-terminal` plan instead. Under its own approval, that plan does the following:

- It disposes of any listed leftover containers the same way. Kiki never reuses one.
- It provisions a fresh [terminal group](../appendix-a-glossary.md#terminal-group) with [role panes](../appendix-a-glossary.md#role-pane).
- It starts a new incarnation with a fresh credential, [launch gate](../appendix-a-glossary.md#launch-gate), and ready handshake.
- Only that handshake makes the thread `Active` again.

A final `kk ls --all-repos --all` shows the week as a flat list across the three repos. The `--all` flag includes closed threads, and the `--all-repos` flag widens repo scope. They are independent (see [Commands · `kk ls`](../09-commands.md#kk-ls)).

- `kestrel-mobile/android-skel`: closed
- `kestrel-mobile/auth`: closed (the password-first version, abandoned mid-week)
- `kestrel-mobile/auth-biometric`: closed (the biometric-first replacement, merged)
- `kestrel-docs/android-docs`: closed (not yet published; its revisions are kept under its bookmark)
- `kestrel-www/copyright-2026`: closed

Bare [`kk`](../appendix-a-glossary.md#kk) from `kestrel-mobile` opens the [overlay](../appendix-a-glossary.md#overlay-tui) with no active work remaining. The closed threads are reachable if anything from the week needs revisiting: through `kk ls --all` and `kk reopen <thread>`, or in the overlay by pressing `a` to show closed rows and then `r`.

Five threads were [spawned](../03-threads.md#creation), one was abandoned, three merged, and one was archived with its work kept for later. The follows [DAG](../appendix-a-glossary.md#ext-dag) is empty; no [sync intents](../appendix-a-glossary.md#sync-intent) (pending cascade updates) are unresolved; the [daemon](../appendix-a-glossary.md#ext-daemon) is idle.

## Epilogue

These are the patterns this storyboard demonstrates and the chapters that define them:

- **Branching**: acts 3 and 7. `kk new --follows <parent>` records a live cascade edge plus exact synchronization anchors ([recorded commit ids](../03-threads.md#recorded-anchors); see [Threads · creation](../03-threads.md#creation), [Cascade · classification](../05-cascade.md#classification)).
- **Merging back**: acts 5 and 9 (see [Publishing](../07-publishing.md), [Cascade · parent merged](../05-cascade.md#parent-merged)).
  - Act 5 is a single [thread](../appendix-a-glossary.md#thread) merging direct to `main`.
  - Act 9 is a stacked publish. There the parent merge reconciles the child onto the exact merged `main` commit at its [safe boundary](../appendix-a-glossary.md#safe-boundary).
- **Abandoning**: act 7's `kk close` of the wrong-direction `auth` thread (see [Threads · close](../03-threads.md#close), [Threads · destroy](../03-threads.md#destroy)).
  - Close retains the thread's [transcript](../appendix-a-glossary.md#thread-transcript) and kiki record for possible reuse.
  - Destroy removes the thread record and keeps the [jj](../appendix-a-glossary.md#ext-jj) [revisions](../appendix-a-glossary.md#ext-revision).
- **Cross-repo**: acts 1 (registration), 5 (`kestrel-www` copyright bump), 6 (`kestrel-docs` parallel work). One [daemon](../appendix-a-glossary.md#ext-daemon), per-repo registration, `kk ls --all-repos` for the global view (see [Commands · `kk ls`](../09-commands.md#kk-ls)).
- **Cascade in motion**: acts 4 and 8 (see [Cascade](../05-cascade.md), [Invariants](../02-invariants.md)).
  - Act 4 shows [jj](../appendix-a-glossary.md#ext-jj) itself rewriting an [ancestor](../appendix-a-glossary.md#ext-ancestor), followed by safe [materialization](../appendix-a-glossary.md#materialization).
  - Act 8 shows an explicit parent advance with conflict and human resolution.
  - Both show kiki responding to direct `jj` operations without blocking them.
- **Terminal runtime as [projection](../appendix-a-glossary.md#projection)**: acts 2, 6, and 10 (see [Commands · `kk attach`](../09-commands.md#kk-attach), [Terminal runtime](../13-architecture/terminal-runtime.md), [Invariants](../02-invariants.md#the-terminal-runtime-is-a-projection-not-an-authority)).
  - Acts 2 and 6: `kk attach` opens the [kiki client](../appendix-a-glossary.md#kiki-client); `kk switch` moves only the caller's client.
  - Act 10: after a reboot the Rex server starts empty, and nothing is restored. No thread is `Active` until `kk repair`'s [`restart-terminal`](../appendix-a-glossary.md#restart-terminal) plan restarts it. No [workspace](../appendix-a-glossary.md#workspace) is deleted until the close proofs have run.
- **Stacked publish**: act 9 (see [Commands · `kk publish`](../09-commands.md#kk-publish), [Cascade · parent merged](../05-cascade.md#parent-merged)).
  - `kk publish --downstack` publishes ancestors first.
  - A parent merge then reconciles descendants locally onto the repo default branch.
  - It leaves force-push/PR-base changes behind an exact remote plan that a person approves in the foreground.

If the storyboard appears to require any behavior the rest of the book does not authorize, that is a finding. The storyboard is an example; the specification is normative (it is the rule).
