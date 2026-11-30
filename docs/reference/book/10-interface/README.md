# Interface

This chapter covers what a person sees and touches when using kiki.

Kiki's [threads](../appendix-a-glossary.md#thread) run in kiki's [dedicated Rex server](../appendix-a-glossary.md#dedicated-rex-server). [Rex](../appendix-a-glossary.md#rex) is the [terminal multiplexer](../appendix-a-glossary.md#ext-terminal-multiplexer) kiki uses: the program that runs the terminals and keeps them alive. People view the threads through the [kiki client](../appendix-a-glossary.md#kiki-client), a full-screen text interface that [`kk attach`](../09-commands.md#kk-attach) opens in any terminal. The work is split in two:

- Rex runs the terminals and holds their screen state, [scrollback](../appendix-a-glossary.md#ext-scrollback), and layout.
- Kiki draws everything a person sees: the [panes](../appendix-a-glossary.md#ext-pane) and [tabs](../appendix-a-glossary.md#ext-tab) of a thread, the [thread sidebar](../appendix-a-glossary.md#thread-sidebar), the [overlay](../appendix-a-glossary.md#overlay-tui), approval cards, and an optional Stack pane (the [`ui` role pane](../appendix-a-glossary.md#ui-role-pane)).

Some of these surfaces belong to the [acceptance slice](../appendix-a-glossary.md#acceptance-slice) and some are [v1.x polish](../appendix-a-glossary.md#v1-x-polish). Which is which is recorded once, in [Orientation](../01-orientation.md).

The two documents here are the v1 contract for each surface when it ships:

1. [Specification](spec.md) defines the rules for each part of the interface. It covers:
   - the vocabulary;
   - the split between what Rex does and what kiki draws;
   - the kiki client: its thread sidebar, [terminal view](../appendix-a-glossary.md#terminal-view), and [client bar](../appendix-a-glossary.md#client-bar);
   - [glyphs](../appendix-a-glossary.md#ext-glyph) (the small symbols on screen) and wireframes (sketches of each screen);
   - keymaps (which key does what);
   - [toasts](../appendix-a-glossary.md#toast) (short pop-up messages) and notifications;
   - mouse behavior;
   - fallbacks;
   - the configuration the surfaces read.
2. [Storyboard](storyboard.md) follows one developer through a project. The developer ports an iOS app to Android, with a docs repo and a marketing-site fix along the way. The story exercises every branching, merging, and abandoning pattern the rest of the book commits to.

If the storyboard disagrees with the specification, correct the storyboard. The specification is authoritative.

Every command, flag, output string, glyph, and screen element in the storyboard must come from these chapters:

- [Threads](../03-threads.md)
- [Cascade](../05-cascade.md)
- [Publishing](../07-publishing.md)
- [Commands](../09-commands.md)
- [spec.md](spec.md)
- [Terminal runtime](../13-architecture/terminal-runtime.md)
- [Invariants](../02-invariants.md)

Report any step that requires behavior the rest of the book does not authorize. Do not extend the interface to make the example work.
