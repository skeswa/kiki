# Appendix B: User stories

Each story names something a person wants from kiki and links to the chapter that defines it. The stories explain the rules; they do not add any. [Orientation](01-orientation.md#what-v1-must-do) holds the one list of what [v1](appendix-a-glossary.md#v1) includes.

Nothing is built. "I" is the [owner](appendix-a-glossary.md#owner), one developer on their own Macs, unless a story says otherwise. Numbers may change.

## Never losing work

1. I want kiki never to lose an uncommitted edit, so that I can let it move files while I look away. [No edit is lost](02-invariants.md#no-edit-is-lost) covers kiki's own actions and has one limit: ignored files go to the [trash](appendix-a-glossary.md#trash) with their folder, and are deleted with it after 7 days.
2. I want my edits saved before my files change, and checked byte for byte afterwards, so that a failed update cannot go unnoticed. See [Proving nothing was lost](05-cascade.md#proving-nothing-was-lost).
3. I want a file that [jj](appendix-a-glossary.md#ext-jj) would not save counted as [unfinished work](appendix-a-glossary.md#unfinished-work) and copied before a move, so that a quiet warning cannot cost me that file. A very large new file is an example. Closing, [folding](appendix-a-glossary.md#fold), and automatic [cleanup](appendix-a-glossary.md#cleanup) refuse until it is dealt with.
4. I want an update that cannot prove this to stop, keep a [recovery copy](appendix-a-glossary.md#recovery-copy), and tell me, so that I choose which copy is right. [`kk repair`](09-commands.md#kk-repair) shows the choices.
5. I want a [workspace](appendix-a-glossary.md#workspace) folder moved to trash instead of deleted, so that a wrong cleanup costs me one command. [`kk trash restore`](09-commands.md#kk-trash) brings it back. A folder that changed after cleanup is kept and shown as a late edit.
6. I want to see what kiki does not protect, such as edits that another program destroys, so that I do not trust it too far. See [Limits](04-authority.md#limits).

## Setting up

7. I want one program, [`kk`](09-commands.md#kk), with no [daemon](appendix-a-glossary.md#ext-daemon) to install, so that setting up takes a minute. See [One package](13-architecture/crates.md#one-package).
8. I want [`kk init`](09-commands.md#kk-init) to register one [repo](appendix-a-glossary.md#ext-repository) and create nothing else in it, so that kiki manages only what I chose.
9. I want to install only the tools I use, so that a missing `gh` or [Codex](appendix-a-glossary.md#codex) does not stop local work with [Claude Code](appendix-a-glossary.md#claude-code).
10. I want to unregister a repo and keep all its [revisions](appendix-a-glossary.md#ext-revision), so that leaving is safe. [`kk repo unregister`](09-commands.md#kk-repo) shows its plan first.
11. I want my own [jj](appendix-a-glossary.md#ext-jj), [Rex](appendix-a-glossary.md#rex), Claude Code, and Codex settings left alone, so that work outside kiki does not change. See [What an adapter does](13-architecture/harness-adapter.md#what-an-adapter-does).

## Starting threads

12. I want [`kk new <name> -m <prompt>`](09-commands.md#kk-new) to give me a [workspace](appendix-a-glossary.md#workspace), [terminals](appendix-a-glossary.md#ext-terminal), and a working [agent](appendix-a-glossary.md#ext-agent), so that a new line of work is one command.
13. I want a new [thread](appendix-a-glossary.md#thread) to start from finished work only, so that a child never builds on half-written code. If files are left out, I want to hear how many.
14. I want to pick the [base](appendix-a-glossary.md#base) with `--base`, so that I can stack work on another thread or on [trunk](appendix-a-glossary.md#ext-trunk).
15. I want to pin a thread with `--pin`, so that trunk updates do not move it.
16. I want to choose [Claude Code](appendix-a-glossary.md#claude-code) or [Codex](appendix-a-glossary.md#codex) for each thread, so that each job gets the agent that suits it.
17. I want a thread without a name to work, so that I can start first and name later.
18. I want a failed start to leave nothing running and one clear row, so that I can repair it or try again. See [Creating a thread](03-threads.md#creating-a-thread).
19. I want a lost reply from [Rex](appendix-a-glossary.md#rex) never to start two agents in one workspace, so that they do not fight over files. See [Launching an agent once](13-architecture/terminal-runtime.md#launching-an-agent-once).

## Finishing work

20. As an [agent](appendix-a-glossary.md#ext-agent), I want [`kk done -m <text>`](09-commands.md#kk-done) to finish my [working revision](appendix-a-glossary.md#working-revision), so that my children and my parent can use it. It refuses while my [thread](appendix-a-glossary.md#thread) is [stale](appendix-a-glossary.md#ext-stale-workspace), [conflicted](appendix-a-glossary.md#conflicted), [diverged](appendix-a-glossary.md#diverged), or in recovery.
21. I want a plain `jj commit` to count as finishing too, so that I need no new habit.
22. I want an agent that stops with [unfinished work](appendix-a-glossary.md#unfinished-work) to be asked once to finish it, so that children are not left waiting. [Helpers](appendix-a-glossary.md#helper) are always asked. After 10 minutes the thread shows [`unfinished`](appendix-a-glossary.md#unfinished). See [Finishing work](03-threads.md#finishing-work).
23. I want to see `unfinished, N files` on a thread, so that I know why its children have not moved.
24. I want to add a [check](appendix-a-glossary.md#check) to `kk done`, so that broken work is not offered to children.
25. As a [Codex](appendix-a-glossary.md#codex) agent, I want a way to finish [revisions](appendix-a-glossary.md#ext-revision) from inside my [sandbox](appendix-a-glossary.md#ext-sandbox), so that I need no person. How is [observation 8](15-build-sequencing.md#observations).

## Following a parent

26. I want a child to move onto its parent's new finished work without my help, so that I stop [rebasing](appendix-a-glossary.md#ext-rebase) stacks by hand. This is the [cascade](05-cascade.md).
27. I want files to change only at a [safe moment](appendix-a-glossary.md#safe-moment), so that an [agent](appendix-a-glossary.md#ext-agent) never edits a file that moves under it. See [Safe moments](05-cascade.md#safe-moments).
28. As an agent, I want a short [note](appendix-a-glossary.md#note) that names the changed files, so that I read them again before I go on. See [Notes](05-cascade.md#notes).
29. I want a note repeated until the agent has gone on, so that a crash cannot hide a change from it.
30. I want several waiting updates joined into one, so that a busy parent does not interrupt its children all day.
31. I want a [stale](appendix-a-glossary.md#ext-stale-workspace) [workspace](appendix-a-glossary.md#workspace) treated as normal in a stack, so that [jj](appendix-a-glossary.md#ext-jj)'s own advice never costs me an edit. See [Two shapes of update](05-cascade.md#two-shapes-of-update).
32. As an agent, I want [`kk sync`](09-commands.md#kk-sync) for when jj says my workspace is stale, so that I never have to run a command that can lose files.
33. I want a [conflict](appendix-a-glossary.md#ext-conflict) stored in the [revision](appendix-a-glossary.md#ext-revision), shown, and given to the child's agent, so that work goes on and nothing is thrown away. The note names the revision and `jj squash --into`. See [Conflicts](05-cascade.md#conflicts).
34. I want grandchildren kept away from a [conflicted](appendix-a-glossary.md#conflicted) revision, so that one conflict stays one conflict.
35. I want a [trunk](appendix-a-glossary.md#ext-trunk) that I fetched to reach idle [threads](appendix-a-glossary.md#thread) only, so that my fetch does not disturb running agents. See [Trunk](05-cascade.md#trunk).
36. I want [`kk detach`](09-commands.md#kk-detach) to stop a thread from following its parent and keep its revisions, so that I can go a different way.
37. I want a thread with an odd history marked [`diverged`](appendix-a-glossary.md#diverged) and left alone, so that kiki never guesses what I meant.

## Letting agents work alone

38. I want [threads](appendix-a-glossary.md#thread) to be [autonomous](appendix-a-glossary.md#autonomous) by default, so that a job can run for hours without me. See [Modes](04-authority.md#modes).
39. I want to make one thread [guarded](appendix-a-glossary.md#guarded), so that its [agent](appendix-a-glossary.md#ext-agent) acts only on its own thread and its [harness](appendix-a-glossary.md#harness) asks first.
40. As an autonomous agent, I want to create [helpers](appendix-a-glossary.md#helper), [prompt](appendix-a-glossary.md#ext-prompt) them, wait for them, and close them, so that I can split a big job. I reach the threads that I or my [descendants](appendix-a-glossary.md#descendant)' agents made. A thread the [owner](appendix-a-glossary.md#owner) stacked on my helper is the owner's, and the owner must close that helper. See [What an agent may do](04-authority.md#what-an-agent-may-do).
41. As a parent agent, I want each child's last message, [finished revisions](appendix-a-glossary.md#finished-revision), and outcome, so that I can use the result. See [Notes](05-cascade.md#notes).
42. As a parent agent, I want to be [woken](appendix-a-glossary.md#wake) when none of my helpers is running or [proposed](appendix-a-glossary.md#proposed), so that I can end my turn while I wait. If I stay awake, [`kk wait --for ready`](09-commands.md#kk-wait) tells me when to run [`kk sync`](09-commands.md#kk-sync).
43. I want a child never to have wider powers than its parent, so that helpers cannot become a way around my choice.
44. I want a limit on live agents in a [repo](appendix-a-glossary.md#ext-repository), so that a runaway agent cannot start fifty. See [The agent cap](04-authority.md#the-agent-cap).
45. I want the reviewed [permission settings](appendix-a-glossary.md#permission-setting) by default, and unchecked ones only when I name them for one thread, so that the riskiest choice is never an accident. See [Permission settings](04-authority.md#permission-settings).
46. I want kiki never to answer a harness prompt or type into a [terminal](appendix-a-glossary.md#ext-terminal), so that text cannot go in the wrong place ([D-0027](https://github.com/skeswa/kiki/blob/main/journal/decisions/0027-start-turns-through-the-harness.md)).
47. I want a busy agent left alone, and an open terminal given time before a restart, so that a half-typed message is rarely lost. See [Starting a turn](13-architecture/harness-adapter.md#starting-a-turn).

## Staying in charge

48. I want some actions kept for me, so that no [agent](appendix-a-glossary.md#ext-agent) can change modes, approve work, empty the [trash](appendix-a-glossary.md#trash), or open [pull requests](appendix-a-glossary.md#ext-pull-request) on its own. See [What only the owner may do](04-authority.md#what-only-the-owner-may-do).
49. I want destructive commands to show a plan and check it again after I agree, so that I approve what really happens. See [Confirming destructive commands](04-authority.md#confirming-destructive-commands).
50. I want one list of everything that happened and who did it, so that I can explain a surprise. [`kk events`](09-commands.md#kk-events) shows it.
51. I want kiki to say plainly how its rules can be escaped, so that I know this is no defense against a hostile program.
52. I want settings in my own file and not in the [repo](appendix-a-glossary.md#ext-repository), so that an agent cannot change a [check](appendix-a-glossary.md#check) by editing a file it can reach. See [Why there is no repo file](11-configuration.md#why-there-is-no-repo-file).

## Closing and arriving

53. I want one command, [`kk close`](09-commands.md#kk-close), to end any [thread](appendix-a-glossary.md#thread), so that I need not remember which ending applies.
54. I want work from a [helper](appendix-a-glossary.md#helper) to [fold](appendix-a-glossary.md#fold) into its parent when it is closed, so that split work comes back together. `kk close` returns once the work is [proposed](appendix-a-glossary.md#proposed); the fold waits for the parent's next [safe moment](appendix-a-glossary.md#safe-moment) or its [`kk sync`](09-commands.md#kk-sync). See [Folding into a parent](07-publishing.md#folding-into-a-parent).
55. I want to choose between fold and keep for a thread I made, so that my stacks stay mine.
56. I want closing to refuse while work is unfinished or a child has a live [harness](appendix-a-glossary.md#harness), idle or not, and to name the next step, so that nothing vanishes.
57. I want a thread on [trunk](appendix-a-glossary.md#ext-trunk) to pass its trunk [gates](appendix-a-glossary.md#gate) before it closes, so that kept work is work I can [land](appendix-a-glossary.md#land). Kiki then keeps its [revisions](appendix-a-glossary.md#ext-revision) and [bookmark](appendix-a-glossary.md#bookmark) for me.
58. I want [checks](appendix-a-glossary.md#check) to run at the exact proposed tip, in a separate [workspace](appendix-a-glossary.md#workspace), so that what passed is what [arrives](appendix-a-glossary.md#arrive). See [Checks](07-publishing.md#checks).
59. I want a failed check's output returned to the [agent](appendix-a-glossary.md#ext-agent) that wrote the code, so that it can fix the code without me. Kiki proposes the fixed work again by itself. After the last attempt, I want to be told.
60. I want another agent's review to be a check, so that reviewing needs no special feature.
61. I want to approve work before it arrives, where I asked for that, so that I read it first. [`kk approve`](09-commands.md#kk-approve) takes a yes, or a no with a reason.
62. I want changed work to go through every gate again, so that an old yes cannot cover new code. A clean move onto a new [base](appendix-a-glossary.md#base) repeats only the checks.
63. I want `kk close` to print the parent's old tip and the helper's tip after a fold, so that I can undo it with [jj](appendix-a-glossary.md#ext-jj).

## Landing and cleaning up

64. I want kiki to notice that my work is on [trunk](appendix-a-glossary.md#ext-trunk), even after a [squash](appendix-a-glossary.md#ext-squash), so that I can [land](appendix-a-glossary.md#land) it with my usual tools. See [Noticing a landing](07-publishing.md#noticing-a-landing).
65. I want to tell kiki about a landing it missed, so that one odd squash does not block [cleanup](appendix-a-glossary.md#cleanup). [`kk landed`](09-commands.md#kk-landed) does this.
66. I want only a child's own [revisions](appendix-a-glossary.md#ext-revision) moved to trunk after its parent lands, so that the stack stays clean.
67. I want [pull requests](appendix-a-glossary.md#ext-pull-request) opened only where I turned them on, so that nothing reaches GitHub by surprise. See [Pull requests](07-publishing.md#pull-requests).
68. I want kiki never to [merge](appendix-a-glossary.md#ext-merge) or comment on GitHub, so that those stay my decisions. See [What kiki sends to GitHub](07-publishing.md#what-kiki-sends-to-github).
69. I want landed [threads](appendix-a-glossary.md#thread) cleaned up without me, after a delay I can set, so that my disk does not fill with old [workspaces](appendix-a-glossary.md#workspace).
70. I want my own unlanded work never cleaned up automatically, so that forgetting a thread cannot cost me anything. It is listed as [`stale`](03-threads.md#conditions) after 21 days.
71. I want ignored files, such as `.env`, kept in the [trash](appendix-a-glossary.md#trash) with the folder for 7 days, so that I have time to get a local secret or database back.
72. I want a warning when trash takes too much of a full disk, so that I decide what to empty. Kiki does not empty it early.

## Coming back

73. I want [`kk reopen`](09-commands.md#kk-reopen) to restore a closed [thread](appendix-a-glossary.md#thread)'s files and conversation, so that parking a thread is cheap. A [landed](appendix-a-glossary.md#land) thread reopens on current [trunk](appendix-a-glossary.md#ext-trunk), and a [folded](appendix-a-glossary.md#fold) one on its parent's tip.
74. I want [`kk restart --all`](09-commands.md#kk-restart) after crashes or a reboot to resume the same conversations, so that a bad night costs minutes.
75. I want any [`kk`](09-commands.md#kk) command to finish or undo what a crash interrupted, so that there is no special rescue mode. See [One recovery path](02-invariants.md#one-recovery-path).
76. I want kiki to list problems with their choices, such as a stuck operation or a bad [Rex](appendix-a-glossary.md#rex) server, so that repair is a decision and not detective work. An [agent](appendix-a-glossary.md#ext-agent) may repair only threads beneath its own, and only with choices that discard nothing. See [Repair](03-threads.md#repair).

## Seeing what is going on

77. I want the [TUI](appendix-a-glossary.md#kk-tui) to show a tree of [threads](appendix-a-glossary.md#thread) with their states, so that I can see a whole stack at once. See [Thread tree](10-interface/spec.md#thread-tree).
78. I want one list of what needs me, so that I do not visit every [terminal](appendix-a-glossary.md#ext-terminal) to find out. See [Attention list](10-interface/spec.md#attention-list).
79. I want `enter` to show a thread in [Rex.app](appendix-a-glossary.md#rex-app), so that I reach its [agent](appendix-a-glossary.md#ext-agent) in one key. See [Showing a thread in Rex.app](10-interface/spec.md#showing-a-thread-in-rexapp).
80. I want every TUI action to be a command as well, so that I can work without it and script it. See [Keys](10-interface/spec.md#keys).
81. I want every state readable without color, so that the screen works for everyone and in plain logs.
82. I want to look without changing anything, so that a status command cannot disturb an agent. See [Looking changes nothing](02-invariants.md#looking-changes-nothing).
83. I want [`kk log`](09-commands.md#kk-log) and [`kk status`](09-commands.md#kk-status) to show [revisions](appendix-a-glossary.md#ext-revision), finished work, and files, so that I can judge a thread before I open it. [`kk ls`](09-commands.md#kk-ls) also shows the time since an agent's last [hook](appendix-a-glossary.md#ext-hook), so that I can spot a hung one.
84. I want a notification when an agent needs me, with a level I choose for each event, so that I can leave the room. See [Notifications](12-observability.md#notifications).

## Scripting

85. As a script author, I want [JSON](appendix-a-glossary.md#ext-json) and fixed [exit codes](appendix-a-glossary.md#ext-exit-code), so that a script can tell a refusal from a failure. See [Output for scripts](09-commands.md#output-for-scripts).
86. As a script author, I want [`kk`](09-commands.md#kk) never to [prompt](appendix-a-glossary.md#ext-prompt) without a [terminal](appendix-a-glossary.md#ext-terminal), so that a script cannot hang.
87. As a script author, I want [`kk wait`](09-commands.md#kk-wait) to return when [threads](appendix-a-glossary.md#thread) reach a state, so that I need no loop of my own.
88. As a script author, I want to follow events from a saved place, so that I miss none after a restart. [`kk events --since`](09-commands.md#kk-events) does this.

## Using my own tools

89. I want to run [jj](appendix-a-glossary.md#ext-jj) and `gh` as I always have, so that kiki adds to my habits and does not replace them. Kiki [catches up](13-architecture/op-log-watcher.md#what-catch-up-does) with what I did.
90. I want kiki to leave my descriptions alone, so that the words in my history are mine. See [Your words are yours](02-invariants.md#your-words-are-yours).
91. I want a [bookmark](appendix-a-glossary.md#bookmark) that I moved or renamed to stay as I left it, so that kiki does not fight me. It shows the difference.
92. I want kiki to keep working while nobody watches, so that closing the lid on my [TUI](appendix-a-glossary.md#kk-tui) changes nothing. [`kk watch`](09-commands.md#kk-watch) keeps it [prompt](appendix-a-glossary.md#ext-prompt).
93. I want to kill the [watcher](appendix-a-glossary.md#watcher) and lose only promptness, so that no background [process](appendix-a-glossary.md#ext-process) is precious ([D-0025](https://github.com/skeswa/kiki/blob/main/journal/decisions/0025-replace-the-daemon-with-a-watcher.md)).

## Privacy

94. I want nothing sent off this Mac by kiki unless I turned it on, so that private work stays private. One read-only `gh` lookup is on by default, only for a [thread](appendix-a-glossary.md#thread) whose [bookmark](appendix-a-glossary.md#bookmark) was already pushed. See [Nothing leaves the machine unless you turn it on](02-invariants.md#nothing-leaves-the-machine-unless-you-turn-it-on).
95. I want kiki to have no login of its own and to store no [credentials](appendix-a-glossary.md#ext-credential), so that kiki's own records hold nothing worth stealing. A [harness](appendix-a-glossary.md#harness) may keep its own login file in an [account folder](appendix-a-glossary.md#account-folder) that kiki made. Kiki never opens it.

## Accounts

[D-0028](https://github.com/skeswa/kiki/blob/main/journal/decisions/0028-run-threads-under-accounts.md) answers these three.

96. I want to run a [thread](appendix-a-glossary.md#thread) under any of my [accounts](appendix-a-glossary.md#account) for a harness, so that work spreads over all the quota I pay for. See [Accounts](13-architecture/harness-adapter.md#accounts).
97. I want a thread to move to another account when its account reaches a [usage limit](appendix-a-glossary.md#ext-usage-limit), so that work goes on without me. See [At a usage limit](13-architecture/harness-adapter.md#at-a-usage-limit).
98. I want to sign in with the harness's own command, once on each Mac, so that kiki never handles a login. See [`kk account`](09-commands.md#kk-account).

## Several Macs

[D-0029](https://github.com/skeswa/kiki/blob/main/journal/decisions/0029-run-v1-on-three-macs.md) answers this one.

99. I want kiki on my laptop and on my two home Macs, each with its own [threads](appendix-a-glossary.md#thread) and logins, so that long work runs at home with nobody at the screen. See [What v1 must do](01-orientation.md#host-threads).

## After v1

These are wanted later. The [roadmap](16-roadmap.md) orders them.

100. I want to run kiki on a build server that starts by itself, so that [agents](appendix-a-glossary.md#ext-agent) can work where no person sits.
101. I want kiki's own [terminal](appendix-a-glossary.md#ext-terminal) client, so that I can view [threads](appendix-a-glossary.md#thread) over [SSH](appendix-a-glossary.md#ext-ssh) and without [Rex.app](appendix-a-glossary.md#rex-app).
102. I want to reach my Mac's threads from another device, so that I can answer an agent away from my desk.
103. I want rules that decide more than two modes do, so that a fleet needs fewer exceptions.
104. I want to search an agent's past conversation, so that I can recall why it chose something. See [Transcript](06-transcript.md).
105. I want drafts of names and descriptions, so that I edit words and do not invent them. See [Metadata evolution](08-metadata.md).
106. I want agents to reach kiki through [MCP](appendix-a-glossary.md#ext-mcp), so that they need no [shell](appendix-a-glossary.md#ext-shell) for it.

## Not wanted

Kiki will not [sandbox](appendix-a-glossary.md#ext-sandbox) [agents](appendix-a-glossary.md#ext-agent), run on Windows, or pass chat between agents. See [Out of scope](01-orientation.md#out-of-scope).
