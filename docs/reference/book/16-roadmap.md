# Roadmap

This chapter explains what comes after the first version, and what each item needs first. The list of what ships in [v1](appendix-a-glossary.md#v1) is only in [Orientation](01-orientation.md#what-v1-must-do).

## Next

These build directly on v1. The order is a guess, and real use should change it.

| Item                                                                   | What it adds                                                       | What it needs first                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| ---------------------------------------------------------------------- | ------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| [Pull requests](appendix-a-glossary.md#ext-pull-request) into a parent | Review on GitHub when a child [folds](appendix-a-glossary.md#fold) | Its own [probe](appendix-a-glossary.md#probe), and a place in the [gates](07-publishing.md)                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| The full terminal client                                               | Kiki draws terminals itself                                        | A way to draw the first screen from [Rex](appendix-a-glossary.md#rex)'s stream, whose format is not documented. It moves into v1 if the [Rex.app probes](13-architecture/terminal-runtime.md#what-is-not-proven-yet) fail                                                                                                                                                                                                                                                                                                                           |
| Viewing over [SSH](appendix-a-glossary.md#ext-ssh)                     | Seeing threads from another machine                                | The terminal client                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                 |
| Hosts with nobody logged in, and Linux                                 | Build servers that run threads                                     | Process and [notification](12-observability.md#notifications) code for Linux, and a way to start at boot. [D-0009](https://github.com/skeswa/kiki/blob/main/journal/decisions/0009-operate-headless-with-a-configurable-automation-policy.md) and [D-0010](https://github.com/skeswa/kiki/blob/main/journal/decisions/0010-define-headless-setup.md) are the earlier designs A [harness](appendix-a-glossary.md#harness) login that works with nobody at the screen is also needed; see the [account probes](15-build-sequencing.md#account-probes) |
| Moving a [thread](appendix-a-glossary.md#thread) to another parent     | More than [`kk detach`](09-commands.md#kk-detach)                  | Rules for [conflicts](appendix-a-glossary.md#ext-conflict) and for children of the moved thread                                                                                                                                                                                                                                                                                                                                                                                                                                                     |

### Open questions

The [design interview](https://github.com/skeswa/kiki/blob/main/journal/investigations/2026/2026-11-30-design-interview.md) did not reach these. Each needs an answer from the [owner](appendix-a-glossary.md#owner). The owner put spending limits, reboots, and a repo folder that moves out of scope for now.

- Can one tree of [threads](appendix-a-glossary.md#thread) span more than one [repo](appendix-a-glossary.md#ext-repository)?
- What else should kiki do about a thread that nobody has touched? v1 lists it as [`stale`](03-threads.md#conditions) after 21 days, set by [`[cleanup] stale_after`](11-configuration.md#cleanup).

## Later

These need a larger change, or depend on an item above.

### Remote access

You could see and open [threads](appendix-a-glossary.md#thread) that run on another machine. This needs a server on that machine, which v1 does not have. [Remote access](13-architecture/remote-access.md) holds the design, guided by [D-0007](https://github.com/skeswa/kiki/blob/main/journal/decisions/0007-use-portable-user-defined-profiles.md) and [D-0008](https://github.com/skeswa/kiki/blob/main/journal/decisions/0008-keep-execution-and-remote-grants-on-the-host.md).

<a id="later-architecture"></a>

Three steps beyond that each need their own design:

- moving a running thread to another machine;
- letting an [agent](appendix-a-glossary.md#ext-agent) start work on another machine;
- running [Rex](appendix-a-glossary.md#rex) on a different machine from the files.

### Policy rules

v1 has two [modes](04-authority.md#modes) and one person. A build server or a team may need rules such as "this script may close landed threads". [D-0009](https://github.com/skeswa/kiki/blob/main/journal/decisions/0009-operate-headless-with-a-configurable-automation-policy.md) is the earlier design. It should be measured against real need before any part of it returns.

### Transcripts

Kiki could store [conversations](06-transcript.md) on your machine, so that you can search them or remind a reopened [agent](appendix-a-glossary.md#ext-agent) what happened. The [privacy rules](06-transcript.md#privacy-rules-that-stay) come first.

### Names and descriptions by AI

Kiki could [draft](08-metadata.md) names and descriptions. It must first record who wrote each word, so that it never replaces [yours](02-invariants.md#your-words-are-yours).

### MCP

[MCP](appendix-a-glossary.md#ext-mcp) is a standard way for an [agent](appendix-a-glossary.md#ext-agent) to call tools. Today agents run [`kk`](appendix-a-glossary.md#kk) commands, and the same [limits](04-authority.md#what-an-agent-may-do) apply to them. An MCP interface must not give an agent more reach than those commands do. Messages between agents would also need limits on loops, depth, and rate.

### Other harnesses and tools

Other [harnesses](appendix-a-glossary.md#harness) can join behind the [`Harness`](13-architecture/harness-adapter.md#what-an-adapter-does) interface. [Pi](appendix-a-glossary.md#ext-pi) is one the [owner](appendix-a-glossary.md#owner) may want. Its folder variable, `PI_CODING_AGENT_DIR`, would fit the proposed [accounts](13-architecture/harness-adapter.md#accounts) with no new structure. Claude models in Pi would need an [API key](appendix-a-glossary.md#ext-api-key), because Anthropic keeps subscription logins for its own apps. Kiki could also use jj's own code library, or GitHub's web [API](appendix-a-glossary.md#ext-api), in place of the command-line tools.

## Not planned

- **Windows.** Nobody has asked, and nothing about [processes](appendix-a-glossary.md#ext-process) or file locks there was studied.
- **[Sandboxing](appendix-a-glossary.md#ext-sandbox).** The [harness](appendix-a-glossary.md#harness) owns that job. See [Workspaces are not a sandbox](03-threads.md#workspaces-are-not-a-sandbox).
- **A fork of [Rex](appendix-a-glossary.md#rex), or its code inside kiki.** Rex is closed source and in preview. Kiki uses it as a separate program. Claims about Rex must be measured again when its version changes.
- **Another [terminal multiplexer](appendix-a-glossary.md#ext-terminal-multiplexer)** (a program that hosts terminals). If [Rex.app](appendix-a-glossary.md#rex-app) cannot do its part, kiki builds the client. It does not return to [tmux](appendix-a-glossary.md#ext-tmux). See [D-0023](https://github.com/skeswa/kiki/blob/main/journal/decisions/0023-let-rex-app-draw-terminals.md).
- **Merging for you.** You land work, or GitHub does.
