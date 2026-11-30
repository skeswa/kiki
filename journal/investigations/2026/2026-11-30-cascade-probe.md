# Does updating files between an agent's steps work?

- Date: 2026-11-30
- Type: Investigation
- Topic: Cascade
- Related plan or decision: [D-0022](../../decisions/0022-deliver-repeatable-notes.md) and the [observations](../../../docs/reference/book/15-build-sequencing.md#observations)

## Summary

Mostly yes on Claude Code. The batch hook, the note, and the subagent labels all
behaved as documented. Codex finished ten revisions with nobody there.

Two parts of the design were wrong, and both concern the promise that no edit is lost:

1. **Moving files in place can lose a write.** If the base changes a file while another
   program writes to it, bytes vanish from disk and from jj's visible history.
2. **The recovery step in the book could drop a large file.** A different step recovered
   everything, 20 times out of 20.

A third result needs a choice. An agent that rewrites a whole file with a shell command
undoes the base's change if the note has not reached it.

## Findings

All numbers are measured. The [evidence](../../evidence/cascade-probe/2026-11-30/README.md) has the runs.

| #   | Result                                                                                                                                                                                                                                                                              | Mark                     | Verdict                                                                  |
| --- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------ | ------------------------------------------------------------------------ |
| 1   | `PostToolBatch` fired once, after three parallel tools, 20 of 20                                                                                                                                                                                                                    | 20/20                    | **Pass**                                                                 |
| 2   | With the note, the agent reread the file and used the new value, 10 of 10 (Opus 5 of 5). With no note it used the old value, 5 of 5                                                                                                                                                 | 9/10                     | **Pass** (Claude Code)                                                   |
| 3   | The killed hook lost no edit, and the note came again, 20 of 20. When the killed batch was the last one and nothing gave the note at `Stop`, the agent ended with an old answer, 10 of 10                                                                                           | All                      | **Pass**, if an ungiven note is given at `Stop`                          |
| 4   | Free choice of tool, `Edit`, and `Write`: both lines survived, 30 of 30. `Write` was refused until the agent reread. `Edit` went through with a warning. Rewriting the whole file by shell command, with no note: the base's line was gone, 20 of 20. With the note: kept, 10 of 10 | 10/10                    | **Pass as written; fails for a shell rewrite without the note**          |
| 5   | The batch hook's `tool_calls` showed `run_in_background`, and `Stop` listed the task, 5 of 5. In-place moves lost bytes when nobody noticed the writer; see below                                                                                                                   | No byte lost, or noticed | **Pass for the agent's own commands; fails for writers kiki cannot see** |
| 6   | Every subagent event carried `agent_id`, and no main event did, 5 of 5                                                                                                                                                                                                              | All                      | **Pass**                                                                 |
| 8   | Ten separate `jj commit` commands in order, 80 seconds, nobody there                                                                                                                                                                                                                | 10 in a row              | **Pass** (one run)                                                       |
| 10  | Recovery as the book had it: 0 of 20. With the edits copied over: 20 of 20                                                                                                                                                                                                          | 20/20                    | **Pass with the new step**                                               |

### Moving in place

A program wrote a line to a file every 2 ms while jj moved the workspace. 20 runs each.

| How the program writes           | Base changes the same file | In-place move: runs that lost lines | Swap: runs that lost lines |
| -------------------------------- | -------------------------- | ----------------------------------- | -------------------------- |
| Adds to the end                  | No                         | 0                                   | 0                          |
| Rewrites the file                | No                         | 0                                   | 0                          |
| Writes a new file and renames it | No                         | 0                                   | 0                          |
| Adds to the end                  | Yes                        | **20**                              | 0                          |
| Rewrites the file                | Yes                        | **19**                              | 0                          |
| Writes a new file and renames it | Yes                        | **17**                              | 0 (one judged by hand)     |

The test writes far faster than a person types, so it shows what is possible and not how
often it happens. A hard link to each file before the move kept the lost lines in the first
two cases and not in the third.

**The swap.** Copy the workspace in one call (an APFS clone). Let jj move the copy. Then
exchange each changed file with the live one in a single step (`renamex_np`), and exchange
jj's record of the files. Nothing is written over. A late write waits in the file that was
swapped out, where kiki can see it and put it back. It took about 220 ms for 300 files,
against 140 ms in place. It was tested only on clean moves, on one small repository.

### Recovering a stale workspace

The book said to make the copy that holds the edits the working revision. jj had begun to
track a large file's name, because the new base added a file with that name. `jj edit` then
wrote the base's version over it. Its bytes were in the clean copy, which the next step
abandoned. Kiki would have had them in its recovery copy.

Staying on the clean revision and bringing over each edited path with `jj restore` kept
every file: edited, new, deleted, renamed, binary, executable, linked, ignored, and large.
Both paths of a rename must be listed.

### Other facts

- Subagents ran in the background without `run_in_background`. The main agent's
  `PostToolBatch` came while they still worked. `SubagentStart` and `SubagentStop` came
  for each, so kiki can count them.
- A subagent's report arrived as `UserPromptSubmit`. That event is not always a person.
- A `SubagentStop` still listed the subagent that was stopping.
- `PostToolBatch` input has no list of background tasks. `Stop` input has one.

## Not tested

- **Codex hooks** (2, 3, 4 on Codex). Codex skips a hook that has not been reviewed by a
  person. The only way around that is a flag named dangerous, which the owner had not agreed
  to. The flag and a forged trust record were not used.
- **Interactive sessions.** Claude Code ran with `-p`. A command that a person sends to the
  background by hand, and another program's `Stop` hook, were not tested.
- **Whether a killed update could be half done.** The hook was killed after its change.
- Observations 7 and 9, and the smaller probes.
- Codex's review of each command is not visible in its events. One earlier run said that
  its commits were "approved retries outside the sandbox".

## Interpretation

The planned answer to a failure of 4 is to stop and return to the owner. The written test
passed, and a variant of it failed, so the owner should decide. What is at risk there is
the base's change inside the child's revision. It stays in the parent's own revision. It is
not an uncommitted edit, but it could land as a silent undo.

Recommended, and not yet decided:

1. Move by swapping. It removes the one untested hole in the promise.
2. Give an ungiven note at `Stop` after a crash, and continue the turn for it.
3. When a child's file undoes what its last update brought, say so in a note, and refuse
   `kk done` once. That covers shell rewrites.
4. Count subagents with `SubagentStart` and `SubagentStop`.

The recovery step was corrected in the book, since the old one was measured wrong.
