# Metadata evolution

Metadata here means words that describe work: a [thread's](appendix-a-glossary.md#thread) name, its [bookmark](appendix-a-glossary.md#bookmark) name, and the descriptions on its [revisions](appendix-a-glossary.md#ext-revision). A [model](appendix-a-glossary.md#ext-model) could help keep these up to date.

## Status

In [v1](appendix-a-glossary.md#v1), kiki writes no such words with a [model](appendix-a-glossary.md#ext-model). People and [agents](appendix-a-glossary.md#ext-agent) write them, for example with [`kk done -m`](09-commands.md#kk-done). AI help is planned for [after v1](16-roadmap.md#later), and it will be off until you turn it on.

## Ownership of words

**Kiki never overwrites words that a person wrote.** This rule is already [an invariant](02-invariants.md#your-words-are-yours), and it stays when AI help arrives.

Kiki may change a piece of text only when it can prove that it wrote that text last:

1. When kiki writes a description or a name, it saves a [fingerprint](appendix-a-glossary.md#ext-fingerprint) of the exact text.
2. Before it writes again, it compares. If the text is different, someone else changed it.
3. From then on the text belongs to that person, and kiki leaves it alone. Only that person can hand it back.

For example, kiki writes "Add login form". You change it to "Add login form with rate limit". Kiki never edits that description again.

The same rule covers an [agent's](appendix-a-glossary.md#ext-agent) words. When a [squash](appendix-a-glossary.md#ext-squash) joins kiki's text with anyone else's, the result belongs to the other writer. If kiki is unsure, the text is not its own.

## What would come first

1. **The record of who wrote what.** It must exist before anything writes.
2. **Revision descriptions.** The input would be the changed lines and the descriptions beneath them, never the [transcript](06-transcript.md#privacy-rules-that-stay). If the work changes while the [model](appendix-a-glossary.md#ext-model) runs, kiki throws the result away.
3. **Names for unnamed [threads](appendix-a-glossary.md#thread) and [bookmarks](appendix-a-glossary.md#bookmark).** Kiki would not rename a bookmark that a person named or that is already pushed.

Sending changed lines to a model provider needs [your consent first](02-invariants.md#nothing-leaves-the-machine-unless-you-turn-it-on).
