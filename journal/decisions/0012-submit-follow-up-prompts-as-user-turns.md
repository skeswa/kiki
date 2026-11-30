# D-0012: Submit follow-up prompts as user turns

- Recorded: 2026-11-18
- Decided by: agent, in response to the owner’s request to address the open headless questions
- Topic: Headless operation
- Supersedes: —
- Superseded by: [D-0027](0027-start-turns-through-the-harness.md), which keeps the rule against typing

## Decision

Include `kk prompt` in the [acceptance slice](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#acceptance-slice) for [Claude Code](../../docs/reference/book/appendix-a-glossary.md#ext-claude-code) and [Codex](../../docs/reference/book/appendix-a-glossary.md#ext-codex). A caller can send literal text to the current [incarnation](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#incarnation) without attaching a viewer. Each submission needs a one-shot approval for that prompt and a [harness receipt](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#delivery-receipt) before kiki reports success. An operator can grant the `prompt` operation to a named [automation credential](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#automation-credential).

## Why

A script needs a way to continue the same conversation after `kk new -m`. Typing through [Herdr](../../docs/reference/book/appendix-a-glossary.md#ext-herdr) could send text to a permission dialog or to a different process after a restart. The [harness](../../docs/reference/book/appendix-a-glossary.md#harness) must allow kiki to address a new user turn explicitly and to identify an earlier submission after a lost reply. This is a requirement for the [adapter](../../docs/reference/book/appendix-a-glossary.md#ext-adapter) proof. Neither harness has passed it in kiki.

The other interface choices in D-0009 stand. A [thread](../../docs/reference/book/appendix-a-glossary.md#thread) rule covers whoever presents that [credential](../../docs/reference/book/appendix-a-glossary.md#ext-credential). A consent rule names the exact purpose and provider. Any authenticated local caller may revoke authority, including an [agent](../../docs/reference/book/appendix-a-glossary.md#ext-agent). This lets the caller interrupt automation but cannot give it more power. The [overlay](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#overlay-tui) requests human confirmation whenever it shows an approval card, even when policy would allow the plan. Scripts use the [CLI](../../docs/reference/book/appendix-a-glossary.md#ext-cli) for unattended approval.

## Links

[Prompt command](../../docs/reference/book/09-commands.md#kk-prompt) · [Harness proof](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/13-architecture/harness-adapter.md#capabilities) · [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md)
