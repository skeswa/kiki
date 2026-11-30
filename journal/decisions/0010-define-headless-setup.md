# D-0010: Define headless setup and installation changes

- Recorded: 2026-11-18
- Decided by: agent, in response to the owner’s request to address the open headless questions
- Topic: Headless operation
- Supersedes: —
- Superseded by: [D-0020](0020-build-v1-for-one-developer.md) for v1

## Decision

First run consists of installing the [daemon](../../docs/reference/book/appendix-a-glossary.md#ext-daemon), optionally enrolling a [presenter](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/appendix-a-glossary.md#approvalpresenter) (a program allowed to ask a person for approval), and approving repo registration. Only a change to an existing [service definition](../../docs/reference/book/appendix-a-glossary.md#ext-service-manager) (the file that tells the operating system how to run the daemon) goes through the daemon’s installation-change method. It records the exact change before restarting. An operator can also supply [Codex](../../docs/reference/book/appendix-a-glossary.md#ext-codex)’s permission arguments in kiki’s user config for every launch of a [thread](../../docs/reference/book/appendix-a-glossary.md#thread).

## Why

A first install has no [daemon](../../docs/reference/book/appendix-a-glossary.md#ext-daemon) to issue a challenge. Once installed, a stopped or unreachable daemon must not turn an upgrade into a fresh bootstrap (a first-time setup). Recording the change lets a restarted daemon finish it. Supplying [Codex](../../docs/reference/book/appendix-a-glossary.md#ext-codex) arguments at launch works with an empty workspace and preserves the generated home that isolates kiki’s [hooks](../../docs/reference/book/appendix-a-glossary.md#ext-hook).

The foreground-supervisor and SSH-only macOS modes remain unverified. Each requires a real survival test in its own environment before support can be claimed.

## Links

[First run](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/09-commands.md#first-run) · [Bootstrap call](../../docs/reference/book/13-architecture/grpc.md#changing-the-daemon-installation) · [Codex settings](https://github.com/skeswa/kiki/blob/0966cf59b6b36f51b90aef5e9da7e3c216e7bf08/docs/reference/book/11-configuration.md#sections) · [D-0009](0009-operate-headless-with-a-configurable-automation-policy.md)
