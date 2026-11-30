# Transcript

A transcript would be a local, searchable record of what you and an [agent](appendix-a-glossary.md#ext-agent) wrote in one [thread](appendix-a-glossary.md#thread). You could use it to find out why a change was made.

## Status

Kiki has no transcript in [v1](appendix-a-glossary.md#v1). It is planned for [after v1](16-roadmap.md#later). Nothing in v1 depends on it.

Until then, your [harness](appendix-a-glossary.md#harness) keeps its own conversation files. [`kk reopen`](09-commands.md#kk-reopen) and [`kk restart`](09-commands.md#kk-restart) resume that same conversation. Kiki does keep two small pieces of text: a child's [last message](03-threads.md#finishing-work), and the [event list](12-observability.md#events), which records actions rather than talk.

## What it would store

For each message, a transcript would store:

- the [thread](appendix-a-glossary.md#thread) it belongs to;
- the [harness](appendix-a-glossary.md#harness) session it came from;
- who wrote it: you, the [agent](appendix-a-glossary.md#ext-agent), or kiki;
- the time and the order;
- the text;
- the jj [change](appendix-a-glossary.md#ext-change) the thread was working on, or "unknown".

A change id names one piece of work, even after that work is rewritten. So a message stays tied to its work through every [base update](05-cascade.md#moving).

If kiki was not watching when a message was written, it would look in jj's [operation log](appendix-a-glossary.md#ext-operation-log) for the right change. It would never guess the change from what the thread holds today.

It would not store tool calls, tool output, or a [model's](appendix-a-glossary.md#ext-model) private reasoning.

## Privacy rules that stay

These rules hold whenever the feature ships:

- **Off until you turn it on.** Like every feature that [sends or keeps more](02-invariants.md#nothing-leaves-the-machine-unless-you-turn-it-on), it starts off.
- **It stays on your machine.** Text goes to a [model](appendix-a-glossary.md#ext-model) provider only after you agree, for one [thread](appendix-a-glossary.md#thread), one provider, and one purpose.
- **It never feeds published text.** Not a [pull request](07-publishing.md#pull-requests), not a revision description, not a [bookmark](appendix-a-glossary.md#bookmark) name. A conversation holds dead ends and quoted secrets that you did not choose to publish.
- **No promise to remove secrets.** Automatic removal misses some and gives false confidence, so kiki does not claim it.
- **An [agent](appendix-a-glossary.md#ext-agent) reads only its own thread's transcript.** It never reads another thread's.
- **Kiki's own messages are marked.** A summary of the past never quotes an earlier summary.
