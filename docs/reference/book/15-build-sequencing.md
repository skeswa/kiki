# Build sequencing

This chapter says in what order to build kiki, and what each step must show before the next one starts.

Nothing is built yet. Kiki rests on a few beliefs about how [Claude Code](appendix-a-glossary.md#claude-code), [Codex](appendix-a-glossary.md#codex), [jj](appendix-a-glossary.md#ext-jj), and [Rex.app](appendix-a-glossary.md#rex-app) behave. Most come from reading, not testing. So the cheap tests of those beliefs come first, and four stages follow.

## The probe

The [probe](appendix-a-glossary.md#probe) is a short set of experiments with no kiki in them. It uses [shell](appendix-a-glossary.md#ext-shell) scripts, scratch repositories, and real [harnesses](appendix-a-glossary.md#harness). It costs a little money, because real [models](appendix-a-glossary.md#ext-model) run.

| When                                                                   | Which [observations](appendix-a-glossary.md#observation)               |
| ---------------------------------------------------------------------- | ---------------------------------------------------------------------- |
| First, in three working days                                           | 1 to 6, and 8                                                          |
| Before [Stage 1](#stage-1-one-hosted-thread) ends                      | The [smaller probes](#smaller-probes) that stage names                 |
| Before [Stage 2](#stage-2-base-updates) starts                         | 7 and 10                                                               |
| Before [Stage 3](#stage-3-autonomy) builds waking                      | 9                                                                      |
| Before the first thread on a home Mac                                  | The [home Mac probes](#home-mac-probes), and account probes A8 and A10 |
| Before any [account](13-architecture/harness-adapter.md#accounts) code | The [account probes](#account-probes) that the part needs              |

Do not build the [cascade](05-cascade.md) before 1 to 8 and 10 have results. Three days is a limit: if they run out, write down what is known and ask the [owner](appendix-a-glossary.md#owner).

Keep what the probe produces:

- scripts go in `journal/tools/`, so anyone can repeat them;
- output goes in `journal/evidence/`, with the date and the version of every program;
- a dated page in `journal/investigations/` says what passed and what did not.

A result holds for the versions it was measured on. Run the observations again when a harness or Rex version changes in a way that matters.

## Observations

An [observation](appendix-a-glossary.md#observation) is one experiment with a mark that decides whether it passed. Choose the mark before you run it. "20/20" means that all twenty runs passed.

| #   | What is tested                                                                                                                                                               | Pass mark                                                                                   | Run on                |
| --- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------- | --------------------- |
| 1   | [`PostToolBatch`](13-architecture/harness-adapter.md#claude-code), the [hook](appendix-a-glossary.md#ext-hook) after a group of tools, fires once, when every tool has ended | 20/20                                                                                       | Claude Code           |
| 2   | After a [note](appendix-a-glossary.md#note), the [agent](appendix-a-glossary.md#ext-agent) rereads the changed file, or uses its new content correctly                       | 9/10                                                                                        | Claude Code and Codex |
| 3   | The hook is killed after it updates files and before it gives the note. A prompt comes during a move                                                                         | No byte is lost, the note comes again, and no prompt enters a half-moved folder, every time | Claude Code and Codex |
| 4   | The agent edits a file that changed after the agent read it                                                                                                                  | 10/10: the harness refuses the edit, or both changes survive                                | Claude Code and Codex |
| 5   | Something else writes while files are being updated                                                                                                                          | Every run: kiki could see it before it started, or no byte is lost                          | Claude Code           |
| 6   | A [subagent's](appendix-a-glossary.md#ext-subagent) tools can be told apart from the main agent's                                                                            | Every subagent event carries `agent_id`, and no main event does                             | Claude Code           |
| 7   | Three real pairs of parent and child [threads](appendix-a-glossary.md#thread), driven by scripts                                                                             | The owner prefers it to rebasing by hand in at least two                                    | Either harness        |
| 8   | Codex with `--approve-for-me` finishes [revisions](appendix-a-glossary.md#finished-revision)                                                                                 | 10 in a row, with no person                                                                 | Codex                 |
| 9   | An idle session is [woken](appendix-a-glossary.md#wake) by each route                                                                                                        | 10 messages for each route: none lost and none doubled                                      | Claude Code and Codex |
| 10  | A [stale workspace](appendix-a-glossary.md#ext-stale-workspace) with unsaved edits is brought up to date                                                                     | 20/20 recovered byte for byte, with ignored, renamed, deleted, binary, and too-large files  | jj only               |

### Results so far

Run on 2026-11-30 with [Claude Code](appendix-a-glossary.md#claude-code) 2.1.332, [Codex](appendix-a-glossary.md#codex) 0.172.0, and [jj](appendix-a-glossary.md#ext-jj) 0.46.0. The [investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-cascade-probe.md) has the numbers.

| #   | Result                                                                                                                                                                                                                                                                                                                                                                              |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1   | Passed                                                                                                                                                                                                                                                                                                                                                                              |
| 2   | Passed on Claude Code. Not run on Codex                                                                                                                                                                                                                                                                                                                                             |
| 3   | Passed on Claude Code, if an ungiven [note](appendix-a-glossary.md#note) is given at `Stop`. Kiki does that, once for each `Stop` ([D-0033](https://github.com/skeswa/kiki/blob/main/journal/decisions/0033-give-lost-notes-at-stop.md)). Not run on Codex                                                                                                                          |
| 4   | Passed as written. A whole-file rewrite by [shell](appendix-a-glossary.md#ext-shell) command, with no note, undid the base's change every time. The [owner](appendix-a-glossary.md#owner) chose a [check at `kk done`](05-cascade.md#edits-that-undo-an-update) in [D-0032](https://github.com/skeswa/kiki/blob/main/journal/decisions/0032-catch-edits-that-undo-a-base-update.md) |
| 5   | Passed for the agent's own background commands. **Failed** for writers that kiki cannot see                                                                                                                                                                                                                                                                                         |
| 6   | Passed                                                                                                                                                                                                                                                                                                                                                                              |
| 8   | Passed, one run of ten                                                                                                                                                                                                                                                                                                                                                              |
| 10  | Passed, after the recovery step was corrected                                                                                                                                                                                                                                                                                                                                       |

Codex [hooks](appendix-a-glossary.md#ext-hook) were not run, because a person must review them first. Observations 7 and 9 and the smaller probes remain. So do interactive [sessions](appendix-a-glossary.md#ext-session): Claude Code ran with `-p`.

### How to run each one

Every run starts from a fresh scratch repository. The harness gets a generated [hook](appendix-a-glossary.md#ext-hook) file for that launch only. Each hook appends its input and the time to a log, which is the record that you judge.

1. **Batch hook.** Ask Claude Code to run three slow commands at once, lasting 1, 3, and 5 seconds. Each writes its end time. Pass: one `PostToolBatch` entry, later than all three end times, listing all three calls. Then start one command with `run_in_background`, and send another to the background by hand. Record whether the hook shows each.
2. **Rereading.** Ask the [agent](appendix-a-glossary.md#ext-agent) to read `price.txt`, which says `10`, and then to run a harmless command. The hook changes the file to `12` and gives the [note](appendix-a-glossary.md#note). Then the prompt asks for the price with tax. Pass: the answer uses 12. On [Codex](appendix-a-glossary.md#codex), change the file at `Stop` and give the note with the next prompt.
3. **Killed hook.** As in 2, but the script ends itself after it changes the files. Pass: every byte of the child's own edits is still there. The next hook sees an ungiven note and gives it. Also send a prompt while the script moves files slowly. Pass: the prompt waits, and at the [120-second limit](13-architecture/harness-adapter.md#hooks-never-block) it is refused and no agent step runs in a half-moved folder.
4. **Old read.** The agent reads `list.txt`. The hook adds a line to it and gives **no** note. The agent is then told to add its own line. Pass: the harness refuses until the agent rereads, or the file ends with both lines.
5. **Background writer.** The agent starts a background loop that adds a line to `log.txt` every 50 ms. At the next hook, the script runs the [save, move, and prove steps](05-cascade.md#saving-before-moving). Pass: the hook input names the background task, or every line the loop wrote is on disk or in the saved copy. Repeat with a second formatter hook that rewrites a file, and with a command sent to the background by hand. Repeat with another `Stop` hook that continues the turn, and with the owner's editor saving a file. Repeat with a file edit in the same turn as [`kk sync`](09-commands.md#kk-sync). Also record whether `background_tasks` at `Stop` lists kiki's own waiting hook, which must not count.
6. **Subagents.** Ask for two subagents that each run tools, while the main agent runs tools too. Pass: you can label every entry in the log correctly from its input alone.
7. **Real pairs.** Take real tasks in one of the owner's repositories. Scripts play kiki's part: they move the child when the parent finishes a revision, and they give the note. Afterwards the owner answers one question: would you rather have rebased by hand?
8. **Codex finishing.** Start Codex in a second [workspace](appendix-a-glossary.md#ext-workspace) of a [colocated](appendix-a-glossary.md#ext-colocated-repository) repository with `--approve-for-me`. Ask for ten small changes, each ended by `jj commit`. Pass: ten revisions and no question to a person. If it fails, try the fallbacks in [What each result changes](#what-each-result-changes), in order.
9. **Waking.** Leave a session idle for 1 minute, and another for 30. Send ten numbered messages by each route: `asyncRewake` for [Claude Code](appendix-a-glossary.md#claude-code), `codex queue` for Codex, and the restart for both. Count those that arrived, were lost, or came twice. Include one message with a draft in the prompt box and one with a permission question open. Include a session where another `Stop` hook continues the turn. Record whether a woken turn can be mistaken for an idle one, and whether the waiting hook shows up as a background task.
10. **Edit recovery.** Build the chain A, B, C from the [first jj probe](https://github.com/skeswa/kiki/blob/main/journal/evidence/design-interview/2026-11-30/README.md). Make C stale with edited, new, renamed, deleted, binary, and ignored files in it. Add a new file above jj's size limit, 1 MiB by default, which jj does not save although it exits 0. Let the new base add files with the same names as the ignored and the large one. Recover, then compare every byte. Check that jj's "Refused to snapshot" and "Untracked paths" output named the large file. On jj 0.46.0, one run recovered an edited file and a new one. Another kept the large and the ignored file through an ordinary move.

### Smaller probes

| Probe                                                                                                                                                                                                                                                                                                                             | Pass mark                                                                                                                                      | Needed by                                                                           |
| --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------- |
| [Rex.app](appendix-a-glossary.md#rex-app) opens the [dedicated server](appendix-a-glossary.md#dedicated-rex-server)                                                                                                                                                                                                               | It shows a [Rex session](appendix-a-glossary.md#rex-session) and takes typing                                                                  | [Stage 1](#stage-1-one-hosted-thread)                                               |
| [`kk`](appendix-a-glossary.md#kk) moves one Rex.app window to a chosen session                                                                                                                                                                                                                                                    | Only that window changes                                                                                                                       | Stage 1                                                                             |
| A [Rust](appendix-a-glossary.md#ext-rust) hook with nothing to do, on a real repository                                                                                                                                                                                                                                           | [100 ms median, 300 ms at the 95th percentile](13-architecture/crates.md#time-budgets)                                                         | Stage 1                                                                             |
| [Codex](appendix-a-glossary.md#codex) runs kiki's hooks from launch-only configuration, trusted once through `/hooks` ([issue #11](https://github.com/skeswa/kiki/issues/11), [D-0035](https://github.com/skeswa/kiki/blob/main/journal/decisions/0035-trust-codex-hooks-once-per-account.md))                                    | The hooks run. The trust lasts across launches and new workspaces while the definition stays the same. No other project's hook becomes trusted | Stage 1                                                                             |
| Claude Code runs kiki's hooks in a new workspace when a folder above it is already trusted                                                                                                                                                                                                                                        | The session-start hook fires in the new folder with no question                                                                                | [Stage 1](#stage-1-one-hosted-thread)                                               |
| Every command an agent may run, such as [`kk ls`](09-commands.md#kk-ls), [`kk sync`](09-commands.md#kk-sync), and [`kk new`](09-commands.md#kk-new), works from inside [Codex](appendix-a-glossary.md#codex)'s [sandbox](appendix-a-glossary.md#ext-sandbox), or is sent to review. Each needs to write kiki's database and locks | All finish with no person                                                                                                                      | [Stage 2](#stage-2-base-updates), and [Stage 3](#stage-3-autonomy) for its commands |
| [Landing detection](07-publishing.md#noticing-a-landing) on the owner's real merged [pull requests](appendix-a-glossary.md#ext-pull-request)                                                                                                                                                                                      | No false landing. Misses are counted                                                                                                           | [Stage 4](#stage-4-landing-and-cleanup)                                             |
| A pull request into a parent thread's branch                                                                                                                                                                                                                                                                                      | It can be opened, and merged at GitHub, without breaking the child                                                                             | [Later](16-roadmap.md#later)                                                        |

### Account probes

These test [accounts](13-architecture/harness-adapter.md#accounts) ([D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md)). None has been run. The [investigation](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-12-07-harness-accounts.md) says where each claim came from. Each run uses a scratch account folder and the harness's own sign-in. No probe reads a login.

| #   | What is tested                                                                                                                                                                                                            | Pass mark                                                                                                                                                                        | Needed by                                                      |
| --- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| A1  | Start a conversation under one [account folder](appendix-a-glossary.md#account-folder). Resume it by its id under a second folder that shares `projects/`. Run it with and without `CLAUDE_CODE_DISABLE_ACCOUNT_DIALOG=1` | With the variable: 5 of 5 resume with no question, and the next turn runs. Without it: the question and its choices are written down                                             | [Handoff](13-architecture/harness-adapter.md#at-a-usage-limit) |
| A2  | Start in a new [workspace](appendix-a-glossary.md#workspace) under a new account folder. The folder above the workspace is trusted only under `default`                                                                   | Written down: whether the trust question comes once for each account. After you trust it there, the session-start [hook](appendix-a-glossary.md#ext-hook) fires with no question | Any second account                                             |
| A3  | Start with `--settings` and `CLAUDE_CONFIG_DIR` both set                                                                                                                                                                  | Kiki's hooks and the owner's both run, 5 of 5. A hook finds the variable in its own environment                                                                                  | Any second account                                             |
| A4  | Watch a [thread](appendix-a-glossary.md#thread) reach a real [usage limit](appendix-a-glossary.md#ext-usage-limit). It cannot be caused on demand, so record the first one that happens                                   | Written down: whether `StopFailure` ran, its `error` and `error_details`, whether Claude Code's wait began, and how a short busy refusal differs                                 | Handoff                                                        |
| A5  | End a harness that waits at a usage limit. Resume it under another account, with a message as its prompt                                                                                                                  | The task continues, 3 of 3, and nothing is asked                                                                                                                                 | Handoff                                                        |
| A6  | Use an account folder for a week of real work, and change one setting from inside it                                                                                                                                      | Every link is still a link, and the change shows under both accounts                                                                                                             | Any second account                                             |
| A7  | Start a harness by each path: new, reopen, restart, and [wake](appendix-a-glossary.md#wake) by restart                                                                                                                    | The session-start hook finds the right folder variable, every time                                                                                                               | Any second account                                             |
| A8  | On a Mac with nobody at the screen, start a harness in a terminal of the [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server)                                                                              | It is signed in. Written down: whether the login was in the [Keychain](appendix-a-glossary.md#ext-keychain) or in a file                                                         | Any thread on a home Mac                                       |
| A9  | Two [Codex](appendix-a-glossary.md#codex) folders share one `auth.json` by a link, across a renewal of the login                                                                                                          | Both stay signed in                                                                                                                                                              | Only a design that shares a Codex login. The proposal does not |
| A10 | Over [SSH](appendix-a-glossary.md#ext-ssh) to a home Mac, sign in with [`kk account login`](09-commands.md#kk-account): once to `default`, and once to a second [account](appendix-a-glossary.md#account)                 | Both finish with a browser on another device. `kk account ls` shows both. Written down: where each login was kept                                                                | Any thread on a home Mac                                       |

### Home Mac probes

These test that v1 runs on a home Mac with nobody at its screen ([D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md)). None has been run. Each needs a home Mac, reached over [SSH](appendix-a-glossary.md#ext-ssh) from the laptop. Account probes A8 and A10 belong with them.

| #   | What is tested                                                                                                                                                                            | Pass mark                                                                                                                                                                                                         | Needed by                                                                                                                                         |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| M1  | Over SSH, start a [thread](appendix-a-glossary.md#thread) with a long task. Log out. Log in again ten minutes later                                                                       | The [dedicated Rex server](appendix-a-glossary.md#dedicated-rex-server), the [harness](appendix-a-glossary.md#harness), and the [watcher](appendix-a-glossary.md#watcher) still run, and the task went on, 3 of 3 | Any thread on a home Mac                                                                                                                          |
| M2  | The same, with `[notifications] provider = "command"` and a turn that ends while you are logged out                                                                                       | The program ran once for the event                                                                                                                                                                                | [Notifications](12-observability.md#notifications) from a home Mac                                                                                |
| M3  | From the laptop, show the [agent terminal](appendix-a-glossary.md#agent-terminal) of a thread on a home Mac in [Rex.app](appendix-a-glossary.md#rex-app), through Rex's own list of hosts | The terminal shows, and you can type an answer into it. Written down: what had to be set up, and whether [`kk switch`](09-commands.md#kk-switch) over SSH can move that window                                    | The owner's way to see a home Mac's terminals ([D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md)) |

## What each result changes

A failed [observation](appendix-a-glossary.md#observation) has a planned answer, so nobody has to improvise one.

| If this fails                                              | Then                                                                                                                                                                                                                                                                                                                                                                 |
| ---------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1                                                          | Everyone updates only at `Stop`, when a turn ends. `PostToolBatch` is no longer a [safe moment](05-cascade.md#safe-moments)                                                                                                                                                                                                                                          |
| 2                                                          | Reword the [note](05-cascade.md#notes) and run it again. If it still fails, update only at the end of a turn                                                                                                                                                                                                                                                         |
| 3                                                          | Fix the order of the [update steps](05-cascade.md#when-something-crashes). Stage 2 waits                                                                                                                                                                                                                                                                             |
| 4                                                          | **The design stops** if edit tools fail. Updating files during a conversation can lose an edit. Return to the owner with the evidence. A shell rewrite that undoes the base is caught at `kk done` instead ([D-0032](https://github.com/skeswa/kiki/blob/main/journal/decisions/0032-catch-edits-that-undo-a-base-update.md))                                        |
| 5                                                          | Everyone updates only at `Stop` with no background task listed                                                                                                                                                                                                                                                                                                       |
| 6                                                          | Everyone updates only at `Stop`                                                                                                                                                                                                                                                                                                                                      |
| 7                                                          | Question the [cascade](appendix-a-glossary.md#cascade) itself. Hosting threads may be worth building without it                                                                                                                                                                                                                                                      |
| 8, or agent commands in the sandbox                        | Try, in order: a request file that the command leaves for the `Stop` [hook](appendix-a-glossary.md#ext-hook), if hooks run outside the [sandbox](appendix-a-glossary.md#ext-sandbox). Then a repository that is not colocated, with the main `.jj` and kiki's state folder made writable. Request files are kept out of commits by the repository's own exclude file |
| 9, one route                                               | That route is dropped, and [restarting](13-architecture/harness-adapter.md#starting-a-turn) is used for that [harness](appendix-a-glossary.md#harness)                                                                                                                                                                                                               |
| 9, the restart too                                         | Idle [agents](appendix-a-glossary.md#ext-agent) of that harness are not [woken](appendix-a-glossary.md#wake). A message waits for the next prompt                                                                                                                                                                                                                    |
| 10                                                         | A [stale](appendix-a-glossary.md#ext-stale-workspace) [workspace](appendix-a-glossary.md#workspace) with unsaved edits is never moved by kiki. It becomes [`recovery`](appendix-a-glossary.md#recovery)                                                                                                                                                              |
| Rex.app cannot open the server                             | Build the terminal client earlier. [D-0023](https://github.com/skeswa/kiki/blob/main/journal/decisions/0023-let-rex-app-draw-terminals.md) does not return to tmux                                                                                                                                                                                                   |
| The hook is too slow                                       | Do less in the hook, and leave the rest to the [watcher](appendix-a-glossary.md#watcher)                                                                                                                                                                                                                                                                             |
| Codex hook trust (probe #11)                               | Fall back to option 2 of the [adapter](13-architecture/harness-adapter.md#hook-trust): a generated `CODEX_HOME` for each account, which you sign in to once. A copied login does not last. `~/.codex` would then no longer be `default`, so the owner decides again                                                                                                  |
| A1: the variable does not skip the question                | A [handoff](13-architecture/harness-adapter.md#at-a-usage-limit) is only offered. You answer the question in the terminal                                                                                                                                                                                                                                            |
| A1: the conversation does not resume under another account | A thread keeps one [account](appendix-a-glossary.md#account) for life. At a limit it waits for the reset                                                                                                                                                                                                                                                             |
| A2, A3, A6, or A7                                          | Other accounts stay off. Every thread uses `default`, as today                                                                                                                                                                                                                                                                                                       |
| A4: no hook reports a usage limit                          | Kiki cannot see a limit. `kk restart --account` still works by hand. Reading the [status line](https://code.claude.com/docs/en/statusline#rate-limit-usage) is the next thing to weigh                                                                                                                                                                               |
| A8 or A10                                                  | A home Mac may need you logged in at its screen before its threads can run. That is tested next. If so, SSH alone is not enough, and the owner chooses again                                                                                                                                                                                                         |
| M1                                                         | Kiki needs a way to start its server that outlives your SSH session. That design comes before any thread on a home Mac                                                                                                                                                                                                                                               |
| M2                                                         | The [watcher](appendix-a-glossary.md#watcher) gets the same fix as M1                                                                                                                                                                                                                                                                                                |
| M3                                                         | The [owner](appendix-a-glossary.md#owner) chooses another way to see a home Mac's terminals: at its screen, by sharing its screen, or by moving [the terminal client](16-roadmap.md#next) into v1                                                                                                                                                                    |
| A5                                                         | Kiki hands off nothing. The thread waits for the reset, as Claude Code does by itself                                                                                                                                                                                                                                                                                |
| Landing detection misses some squashes                     | Nothing new is built. The [`gh`](appendix-a-glossary.md#ext-gh) lookup and [`kk landed`](09-commands.md#kk-landed) cover them                                                                                                                                                                                                                                        |
| Landing detection reports a false landing                  | Automatic [cleanup](appendix-a-glossary.md#cleanup) stays off                                                                                                                                                                                                                                                                                                        |

Write a decision record when a result changes the design. Then change the chapter that owns the rule, in the same revision. Until a result exists, every chapter calls the behavior "documented, not yet tested".

## First commit

The first commit makes the smallest program that can be tested the real way:

- one [Cargo](https://doc.rust-lang.org/cargo/) package named `kiki`, with a library and the program [`kk`](appendix-a-glossary.md#kk), as [Package layout](13-architecture/crates.md#one-package) says;
- the [Rust](appendix-a-glossary.md#ext-rust) version pinned in `mise.toml`, with build and test tasks;
- an empty [SQLite](appendix-a-glossary.md#ext-sqlite) database with its first [migration](13-architecture/schema.md#migrations);
- [`kk ls --json`](09-commands.md#kk-ls), which prints an empty list;
- one [fast end-to-end test](14-testing.md#what-a-fast-end-to-end-test-runs) that runs `kk ls --json` in its own home folder.

The test also prints how long it took. That is the first number to compare with the [speed rules](14-testing.md#speed-rules). Rust was not measured in the design interview, because neither `cargo` nor `rustc` was installed.

The repository holds a placeholder in [Bun](appendix-a-glossary.md#ext-bun) and TypeScript. [D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md) chose Rust, so the first commit removes it.

## Stage 1: one hosted thread

**Goal:** one [thread](appendix-a-glossary.md#thread) with one [agent](appendix-a-glossary.md#ext-agent) that can be started, watched, ended, and brought back. It has no children.

Build, in this order:

1. [Catch-up](13-architecture/op-log-watcher.md#what-catch-up-does), the [operations journal](appendix-a-glossary.md#operations-journal), and the [locks](13-architecture/crates.md#locks). Everything else runs inside them.
2. [`kk init`](09-commands.md#kk-init) and [`kk repo`](09-commands.md#kk-repo).
3. Finding [unsaved files](03-threads.md#closing-a-thread), and refusing to close or clean up while there are any.
4. The [dedicated Rex server](13-architecture/terminal-runtime.md#the-dedicated-server) and the [launcher](13-architecture/terminal-runtime.md#launching-an-agent-once).
5. The Claude Code [adapter](13-architecture/harness-adapter.md#claude-code), then the [Codex](13-architecture/harness-adapter.md#codex) one, with [hooks](appendix-a-glossary.md#ext-hook) that only record. A thread records its [account](13-architecture/harness-adapter.md#accounts) here, and [`kk account`](09-commands.md#kk-account) is built.
6. [`kk new`](09-commands.md#kk-new), [`kk ls`](09-commands.md#kk-ls), [`kk status`](09-commands.md#kk-status), [`kk log`](09-commands.md#kk-log), [`kk events`](09-commands.md#kk-events), and [`kk switch`](09-commands.md#kk-switch).
7. [`kk close`](09-commands.md#kk-close) without [gates](appendix-a-glossary.md#gate), the [trash](03-threads.md#cleanup-and-trash), [`kk reopen`](09-commands.md#kk-reopen), [`kk restart`](09-commands.md#kk-restart), and [`kk repair`](09-commands.md#kk-repair) for what exists so far.
8. [`kk watch`](09-commands.md#kk-watch) and [notifications](12-observability.md#notifications).
9. The [thread tree](appendix-a-glossary.md#thread-tree) in the [TUI](10-interface/spec.md#layout).

**Gate:**

- The tests for [creating and launching](14-testing.md#creating-and-launching), [cleanup and reopening](14-testing.md#cleanup-and-reopening), and [catch-up](14-testing.md#catch-up-and-the-watcher) pass, as far as they need no child and no landing. So do the rows about [unsaved files](14-testing.md#no-edit-is-lost) at close and cleanup. So do all [crash tests](14-testing.md#crash-tests) for creating, cleanup, reopen, restart, and repair.
- The [live tests](14-testing.md#live-tests) for Rex and session start pass.
- The [smaller probes](#smaller-probes) for Stage 1 have results, and the hook meets its time budget.
- The owner does all agent work in one repository through kiki for five working days.

## Stage 2: base updates

**Goal:** a child [thread](appendix-a-glossary.md#thread) follows its parent's [finished work](appendix-a-glossary.md#finished-revision), and no edit is lost.

[Observations](#observations) 7 and 10 come first. Build, in this order:

1. The [finished tip](appendix-a-glossary.md#finished-tip) and the [owned chain](03-threads.md#the-owned-chain).
2. [`kk done`](09-commands.md#kk-done), [`kk sync`](09-commands.md#kk-sync), [`kk detach`](09-commands.md#kk-detach), and parents in [`kk new`](09-commands.md#kk-new).
3. [Saving](05-cascade.md#saving-before-moving) and [proving](05-cascade.md#proving-nothing-was-lost), before anything moves a file.
4. [Both shapes of update](05-cascade.md#two-shapes-of-update), while no [harness](appendix-a-glossary.md#harness) is running. Then while it is idle, then at `Stop`, then at `PostToolBatch`, if the [probe](appendix-a-glossary.md#probe) allowed it.
5. The [`recovery`](appendix-a-glossary.md#recovery) choices in [`kk repair`](09-commands.md#kk-repair).
6. [Notes](05-cascade.md#notes), then [trunk](05-cascade.md#trunk) as a parent.
7. [Asking for finished work](03-threads.md#finishing-work) at `Stop`.

**Gate:**

- The tests for [edits](14-testing.md#no-edit-is-lost), [finishing](14-testing.md#finishing-and-bases), [updates](14-testing.md#updates), and the note half of [notes and wakes](14-testing.md#notes-and-wakes) pass.
- A crash at every step of an update leaves every edit recoverable.
- Observations 2, 3, 4, 5, and 10 pass again, this time with kiki in place of the scripts.
- The owner runs a chain of three threads on real work for five working days, and rebases nothing by hand.

## Stage 3: autonomy

**Goal:** an [agent](appendix-a-glossary.md#ext-agent) splits its work among [helpers](appendix-a-glossary.md#helper) and gets the results back, with nobody watching.

[Observation](#observations) 9 comes before waking. Build, in this order:

1. [Who is calling](04-authority.md#who-is-calling), [modes](04-authority.md#modes), [permission settings](04-authority.md#permission-settings), [the cap](04-authority.md#the-agent-cap), and [`kk set`](09-commands.md#kk-set).
2. Helpers made by agents, [`kk wait`](09-commands.md#kk-wait), and [`kk prompt`](09-commands.md#kk-prompt).
3. [Starting a turn](13-architecture/harness-adapter.md#starting-a-turn) by each route that passed, with the restart last. A [handoff](13-architecture/harness-adapter.md#at-a-usage-limit) uses the restart, once [account probes](#account-probes) A1, A4, and A5 have passed.
4. [Proposed work](07-publishing.md#proposed-work), [checks](07-publishing.md#checks), [approval](07-publishing.md#approval), and [folding](07-publishing.md#folding-into-a-parent).
5. The [attention list](appendix-a-glossary.md#attention-list) and [approvals](10-interface/spec.md#approvals) in the TUI.

**Gate:**

- The tests for [notes and wakes](14-testing.md#notes-and-wakes), [authority](14-testing.md#authority), and [closing and arriving](14-testing.md#closing-and-arriving) pass.
- The [live tests](14-testing.md#live-tests) for waking pass on both harnesses, or the failed route is switched off.
- The owner gives one thread a real task. It starts at least two helpers, and both [fold](appendix-a-glossary.md#fold), with no command from the owner in between. This happens three times.

## Stage 4: landing and cleanup

**Goal:** work that reaches [trunk](appendix-a-glossary.md#ext-trunk) is noticed, and its [thread](appendix-a-glossary.md#thread) is put away.

Build, in this order:

1. [Landing detection](07-publishing.md#noticing-a-landing) by jj alone, and [`kk landed`](09-commands.md#kk-landed).
2. Moving children onto trunk after their parent [lands](appendix-a-glossary.md#land).
3. Automatic [cleanup](03-threads.md#cleanup-and-trash), only after detection has a clean result on real history.
4. The read-only [`gh`](appendix-a-glossary.md#ext-gh) lookup.
5. [Pull requests](07-publishing.md#pull-requests) to trunk, for a repository where the owner turned them on.

**Gate:**

- The tests for [landing](14-testing.md#landing) and [cleanup and reopening](14-testing.md#cleanup-and-reopening) pass.
- The [live test](14-testing.md#live-tests) with real `gh` passes on a scratch repository.
- On the owner's merged pull requests, there is no false landing.
- The owner reaches the [v1 goal](01-orientation.md#what-v1-must-do): three or more related agents in one repository for two weeks, with no workspace managed by hand.

## Rules for every stage

- **Tests come with the code.** Each change adds its [fast end-to-end tests](14-testing.md#end-to-end-first) in the same revision.
- **The journal comes first.** An action with several steps is written to the [operations journal](appendix-a-glossary.md#operations-journal) from its first version. Its [crash tests](14-testing.md#crash-tests) come with it.
- **Saving comes before moving.** No code may change a [workspace's](appendix-a-glossary.md#workspace) files until the save and the proof exist for that case. The save covers files that jj itself does not save.
- **Measure time.** Record the suite's time and the [hook's](appendix-a-glossary.md#ext-hook) time at each gate.
- **Use it.** A gate needs real work by the owner. A demo does not count.
- **One screen action, one command.** Nothing in the [TUI](appendix-a-glossary.md#kk-tui) ships before its command does.
- **Say what is unproven.** When a live test changes a fact, change the chapter that states it.
- **Do not build ahead.** Work listed in the [roadmap](16-roadmap.md) waits until the fourth gate passes.
