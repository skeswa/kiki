# Interface

This chapter describes what you see when you use kiki. Nothing is built yet.

You meet kiki in three places:

- **The command line.** Every action is a [command](../09-commands.md). Scripts and [agents](../appendix-a-glossary.md#ext-agent) use the same ones.
- **The [TUI](../appendix-a-glossary.md#kk-tui).** Run [`kk`](../09-commands.md#kk) to see a small screen with the [thread tree](../appendix-a-glossary.md#thread-tree), what needs your attention, and the [approvals](../appendix-a-glossary.md#approval) waiting for you. Every action in it is also a command. Kiki works fully with the TUI closed.
- **[Rex.app](../appendix-a-glossary.md#rex-app).** It draws each [thread](../appendix-a-glossary.md#thread)'s [terminals](../appendix-a-glossary.md#ext-terminal). Kiki asks the app to show a thread and draws no terminals itself ([D-0023](https://github.com/skeswa/kiki/blob/main/journal/decisions/0023-let-rex-app-draw-terminals.md)).

Two pages follow:

1. The [specification](spec.md) defines the TUI: its layout, its symbols, its keys, and its limits.
2. The [storyboard](storyboard.md) follows one developer through a week of work.

[User stories](../appendix-b-user-stories.md) list what people want from these screens. The one list of what [v1](../appendix-a-glossary.md#v1) includes is in [Orientation](../01-orientation.md#what-v1-must-do). Ways to learn what happened while you were away are in [Observability](../12-observability.md).
